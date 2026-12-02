//! The tet mesh camera of the Camera view panel (kaynak:docs/mimari/goruntuleyici.md "Paneller"; docs/mimari/kabuk.md
//! "5."): an eye at a vertex of the mesh and a frustum. The panels choose its inputs and nothing more: the eye's
//! number, where it looks (at the cube's centre, or along two angles given by hand), its vertical angle and its
//! aspect. The core thread holds the eye by its key across the changes of the mesh, aims a camera that looks at the
//! centre from where its eye is now, and tells the panels what the camera has become. The frustum itself is built by
//! the core (`Frustum::from_view`); nothing here decides what is seen (K6).
//!
//! In a scene of cells (T1.7c) the eye is a vertex of a cell's mesh, named by the cells' numbering (`Sectors::vertex`):
//! it is held by its key in its cell, and found again in another cell that holds its object when the object leaves.
//!
//! A free eye (T1.32b; docs/mimari/gezer-kamera.md "4."; K57) is a grid point the mesh does not hold: the camera that
//! roams. The panels give it as a display position or move it by a display displacement from where it is; the core
//! turns a position into a grid point (`grid::from_display`). A move stops before the surfaces it meets and slides
//! along them unless it passes through walls (T1.32c; `Visibility::step_eye`); in a scene of cells it passes. It
//! stays where it is when the mesh changes.

use tetra::grid::{Point, S, from_display};
use tetra::mesh::VertexId;
use tetra::scenes::{City, CityLayout};
use tetra::visibility::{self, Visibility};
use tetra::world::{HeldVertex, VertexKey, World};

use crate::draw::display_position;
use crate::sectors::Sectors;
use crate::session::{Eye, Up, ViewSpec, cells_eye_view, eye_view};

/// The eye the panels ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EyeAsk {
    /// A vertex of the mesh by its number.
    Vertex(u32),
    /// A vertex in use, picked by this number: the panels' random draw.
    Random(u64),
    /// A free eye at a display position (the cube is [-0.5, 0.5]^3), as the core rounds it to the grid.
    Point([f64; 3]),
    /// A free eye moved by a display displacement from where the camera's eye is now: a free eye's grid point, or a
    /// vertex eye's position (a zero move frees the eye where it stands). It stops before a surface it meets and slides
    /// along it, unless it passes through walls. The panels' roaming.
    Move { by: [f64; 3], through_walls: bool },
}

/// Where the camera looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    /// At the cube's centre from wherever the eye is: aimed anew when the eye or the mesh changes.
    Centre,
    /// Along two angles in degrees, given by hand: `yaw` turns the look about the vertical (y) axis, 0 along -z and 90
    /// along +x; `pitch` raises it above the horizontal plane. The camera has no roll.
    Angles { yaw: f64, pitch: f64 },
}

/// The camera the panels ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CameraAsk {
    /// As the panel describes it; the vertical angle is in degrees, the aspect is width to height.
    Panel { eye: EyeAsk, aim: Aim, angle: f64, aspect: f64 },
    /// One of the measurement's cameras in the loaded city (`session::eye_view`), as the measurement builds it.
    Measured(Eye),
}

impl CameraAsk {
    /// The camera the panel starts with, as the source project's viewer does: cube corner 0 looking at the centre.
    pub const START: CameraAsk = CameraAsk::Panel { eye: EyeAsk::Vertex(0), aim: Aim::Centre, angle: 60.0, aspect: 1.78 };
}

/// The camera as it is now, for the panels to show: the eye's number today (a free eye keeps the number it was freed
/// from), a free eye's display position, the two angles of its look (aimed by the core thread while it looks at the
/// centre), the vertical angle in degrees and the aspect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraState {
    pub eye: u32,
    pub free: Option<[f64; 3]>,
    /// The last move of the free eye met a surface.
    pub at_wall: bool,
    pub yaw: f64,
    pub pitch: f64,
    pub centred: bool,
    pub angle: f64,
    pub aspect: f64,
}

/// The display position of a grid point in f64 (`grid::to_display` without the f32): a display transform.
pub fn display_of(p: &Point) -> [f64; 3] {
    p.map(|c| c as f64 / S as f64 - 0.5)
}

/// The look and up directions of two angles in degrees, as the source project's panel computes them.
pub fn look_of(yaw: f64, pitch: f64) -> ([f64; 3], [f64; 3]) {
    let ((sy, cy), (sp, cp)) = (yaw.to_radians().sin_cos(), pitch.to_radians().sin_cos());
    ([cp * sy, sp, -cp * cy], [-sp * sy, cp, sp * cy])
}

/// The two angles, in tenths of a degree, of a look along `d`; none for a direction without a length.
pub fn angles_of(d: [f64; 3]) -> Option<(f64, f64)> {
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let tenths = |radians: f64| (radians.to_degrees() * 10.0).round() / 10.0;
    (length > 0.0).then(|| (tenths(d[0].atan2(-d[2])), tenths((d[1] / length).clamp(-1.0, 1.0).asin())))
}

/// What a camera's eye is a vertex of: the single world, or the cells of a split scene.
#[derive(Clone, Copy)]
pub enum Scene<'a> {
    World(&'a World),
    Cells(&'a Sectors),
}

impl Scene<'_> {
    /// The vertices in use, by number: in a scene of cells those that are the eye of their own cell (a grid point in
    /// its closed sub-box, the smaller cell on a membrane: `Ledger::cell_of`), as a view through the membranes takes
    /// its eye.
    fn used(&self) -> Vec<u32> {
        match self {
            Scene::World(world) => (0..world.mesh().vertices.len() as u32).filter(|&v| !world.mesh().vertices[v as usize].is_free()).collect(),
            Scene::Cells(cells) => {
                let mut used = Vec::new();
                for (c, w) in cells.worlds().iter().enumerate() {
                    let (m, first) = (w.mesh(), cells.first_vertex(c));
                    let own = |v: VertexId| !m.vertices[v as usize].is_free() && !m.is_deep(v) && cells.ledger().cell_of(m.position(v)) == c as u32;
                    used.extend((0..m.vertices.len() as u32).filter(|&v| own(v)).map(|v| first + v));
                }
                used
            }
        }
    }

    /// Whether number n names a vertex in use.
    fn names(&self, n: u32) -> bool {
        match self {
            Scene::World(world) => world.mesh().vertices.get(n as usize).is_some_and(|v| !v.is_free()),
            Scene::Cells(cells) => cells.vertex(n).is_some_and(|(c, v)| !cells.worlds()[c].mesh().vertices[v as usize].is_free()),
        }
    }

    /// Holds the vertex number n names by its key.
    fn hold(&self, n: u32) -> Held {
        match self {
            Scene::World(world) => Held::World(world.hold(n)),
            Scene::Cells(cells) => match cells.vertex(n) {
                Some((c, v)) => {
                    let world = &cells.worlds()[c];
                    let ids = cells.ledger().ids(c as u32);
                    let key = world.vertex_key(v).map(|k| match k {
                        VertexKey::Input { object, vertex } => VertexKey::Input { object: ids[object as usize], vertex },
                        k => k,
                    });
                    Held::Cell { at: Some((c, world.hold(v))), key }
                }
                None => Held::Cell { at: None, key: None },
            },
        }
    }

    /// The number of a held vertex today. In a scene of cells it is looked for in its cell first; an input vertex of
    /// an object that left the cell is found in the first cell that holds the object now.
    fn resolve(&self, held: &mut Held, number: u32) -> Result<u32, String> {
        let gone = || format!("kose-yok: vertex {number} is not in the meshes of the cells");
        match (self, held) {
            (Scene::World(world), Held::World(held)) => world.resolve(held).map_err(|e| e.to_string()),
            (Scene::Cells(cells), Held::Cell { at, key }) => {
                if let Some((c, held)) = at
                    && let Ok(v) = cells.worlds()[*c].resolve(held)
                {
                    return Ok(cells.first_vertex(*c) + v);
                }
                let Some(VertexKey::Input { object, vertex }) = *key else { return Err(gone()) };
                for &(c, local) in cells.ledger().held(object) {
                    let world = &cells.worlds()[c as usize];
                    if let Some(v) = world.vertex_by_key(VertexKey::Input { object: local, vertex }) {
                        *at = Some((c as usize, world.hold(v)));
                        return Ok(cells.first_vertex(c as usize) + v);
                    }
                }
                Err(gone())
            }
            _ => Err(gone()),
        }
    }

    /// The display position of the vertex number n names, as the draw data places it.
    fn display(&self, n: u32) -> Option<[f32; 3]> {
        match self {
            Scene::World(world) => Some(display_position(world.mesh(), n)),
            Scene::Cells(cells) => cells.vertex(n).map(|(c, v)| display_position(cells.worlds()[c].mesh(), v)),
        }
    }

    /// The grid point at the vertex number n names (the grid point below a deep vertex), if it names one in use.
    fn grid_point(&self, n: u32) -> Option<Point> {
        let (mesh, v) = match self {
            Scene::World(world) => (world.mesh(), n),
            Scene::Cells(cells) => cells.vertex(n).map(|(c, v)| (cells.worlds()[c].mesh(), v))?,
        };
        mesh.vertices.get(v as usize).filter(|r| !r.is_free()).map(|_| mesh.pos(v).near())
    }
}

/// An eye held across the changes of the mesh: a vertex of the world, or of a cell's mesh (none for a number past the
/// cells' vertices) with its key by global ids.
#[derive(Clone, Copy, Debug)]
enum Held {
    World(HeldVertex),
    Cell { at: Option<(usize, HeldVertex)>, key: Option<VertexKey> },
}

/// How a camera that is being followed looks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Centre,
    Angles,
    /// Directions given whole (a measurement's camera); the angles shown are theirs, rounded.
    Given { look: [f64; 3], up: [f64; 3] },
}

/// A camera followed across the changes of the mesh.
#[derive(Clone, Copy, Debug)]
pub struct Tracked {
    /// The eye's number as it was last known, and the vertex held by its key.
    number: u32,
    held: Held,
    look: Look,
    /// The two angles shown: given by hand, or where the camera was last aimed.
    angles: (f64, f64),
    /// The vertical angle in degrees as the panels show it, and in radians as the core takes it.
    angle: f64,
    radians: f64,
    aspect: f64,
    /// The world the eye is held in, by the count of the worlds built.
    epoch: u64,
    /// A free eye's grid point; the eye is then not a vertex. Whether its last move met a surface.
    free: Option<Point>,
    at_wall: bool,
}

impl Tracked {
    /// The camera an ask describes in the scene as it is; a move starts from the camera `before`. A measurement's eye
    /// that the scene does not have is told in words.
    pub fn new(scene: Scene, city: Option<&City>, epoch: u64, ask: CameraAsk, before: Option<&Tracked>) -> Result<Self, String> {
        match ask {
            CameraAsk::Panel { eye, aim, angle, aspect } => {
                let mut at_wall = false;
                let (number, free) = match eye {
                    EyeAsk::Vertex(v) => (v, None),
                    EyeAsk::Random(draw) => {
                        // A vertex in use: free slots are skipped.
                        let used = scene.used();
                        (*used.get((draw % used.len().max(1) as u64) as usize).ok_or(t!("no eye: the mesh has no vertex", "göz yok: ağda köşe yok"))?, None)
                    }
                    EyeAsk::Point(at) => (before.map_or(0, |b| b.number), Some(from_display(at))),
                    EyeAsk::Move { by, through_walls } => {
                        let before = before.ok_or(t!("no eye: no camera to move", "göz yok: taşınacak kamera yok"))?;
                        let from = match before.free {
                            Some(p) => p,
                            None => scene.grid_point(before.number).ok_or_else(|| format!("kose-yok: vertex {} is not in the mesh", before.number))?,
                        };
                        let at = display_of(&from);
                        let to = from_display([0, 1, 2].map(|k| at[k] + by[k]));
                        // The walls stop it in a single world (T1.32c); a scene of cells has no walk through its
                        // cells for it yet.
                        let to = match scene {
                            Scene::World(world) if !through_walls && to != from => {
                                let step = Visibility::new(epoch).step_eye(world.mesh(), from, to).map_err(|e| e.to_string())?;
                                at_wall = step.stopped;
                                step.at
                            }
                            _ => to,
                        };
                        (before.number, Some(to))
                    }
                };
                let (look, angles) = match aim {
                    Aim::Centre => (Look::Centre, (0.0, 0.0)),
                    Aim::Angles { yaw, pitch } => (Look::Angles, (yaw, pitch)),
                };
                Ok(Self { number, held: scene.hold(number), look, angles, angle, radians: angle.to_radians(), aspect, epoch, free, at_wall })
            }
            CameraAsk::Measured(eye) => {
                // Without a city only the cameras at cube corners can be built: they need no object.
                let spec = match (scene, city) {
                    (Scene::World(world), Some(city)) => eye_view(world, city, eye, Up::Y),
                    (Scene::Cells(cells), Some(city)) => cells_eye_view(cells, city, eye, Up::Y),
                    (Scene::World(world), None) if matches!(eye, Eye::Corner | Eye::Above) => eye_view(world, &City::boxes(CityLayout::Apart, 0, 1), eye, Up::Y),
                    (_, None) => return Err(t!("no eye: no city loaded", "göz yok: şehir yüklü değil").into()),
                };
                let spec = spec.ok_or(if city.is_some() { t!("no eye: the middle object is not in the mesh", "göz yok: ortadaki nesne ağda değil") } else { t!("no eye", "göz yok") })?;
                let visibility::Eye::Vertex(number) = spec.eye else { unreachable!("a measurement's eye is a vertex") };
                Ok(Self {
                    number,
                    held: scene.hold(number),
                    look: Look::Given { look: spec.look, up: spec.up },
                    angles: angles_of(spec.look).unwrap_or((0.0, 0.0)),
                    angle: (spec.angle.to_degrees() * 10.0).round() / 10.0,
                    radians: spec.angle,
                    aspect: spec.aspect,
                    epoch,
                    free: None,
                    at_wall: false,
                })
            }
        }
    }

    /// Follows the mesh. In another scene the eye is the vertex of the same number; in the same scene it is found
    /// again by its key, and a camera that looks at the centre is aimed from where its eye is now. A free eye stays at
    /// its grid point. Returns the camera as it is, and the view to ask the core for, or why there is none.
    pub fn settle(&mut self, scene: Scene, epoch: u64) -> (CameraState, Result<ViewSpec, String>) {
        if self.epoch != epoch {
            (self.held, self.epoch) = (scene.hold(self.number), epoch);
        }
        if let Some(p) = self.free {
            let at = display_of(&p);
            if self.look == Look::Centre {
                self.angles = angles_of(at.map(|c| -c)).unwrap_or(self.angles);
            }
            let (look, up) = match self.look {
                Look::Given { look, up } => (look, up),
                _ => look_of(self.angles.0, self.angles.1),
            };
            let state = CameraState { eye: self.number, free: Some(at), at_wall: self.at_wall, yaw: self.angles.0, pitch: self.angles.1, centred: self.look == Look::Centre, angle: self.angle, aspect: self.aspect };
            return (state, Ok(ViewSpec { eye: visibility::Eye::Point(p), look, up, angle: self.radians, aspect: self.aspect }));
        }
        // A number that names no vertex in use has no key to be found by; the words are the core's for such an eye.
        let keyless = match self.held {
            Held::World(held) => held.key.is_none(),
            Held::Cell { key, .. } => key.is_none(),
        };
        let eye = if keyless && !scene.names(self.number) {
            Err(format!("kose-yok: vertex {} is not in the mesh", self.number))
        } else {
            scene.resolve(&mut self.held, self.number)
        };
        if let Ok(eye) = eye {
            self.number = eye;
            // Aimed from the eye's display position, as the source project's panel aims: display directions are grid
            // directions.
            if self.look == Look::Centre
                && let Some(at) = scene.display(eye)
            {
                self.angles = angles_of(at.map(|c| -(c as f64))).unwrap_or(self.angles);
            }
        }
        let (look, up) = match self.look {
            Look::Given { look, up } => (look, up),
            _ => look_of(self.angles.0, self.angles.1),
        };
        let state = CameraState { eye: self.number, free: None, at_wall: false, yaw: self.angles.0, pitch: self.angles.1, centred: self.look == Look::Centre, angle: self.angle, aspect: self.aspect };
        (state, eye.map(|eye| ViewSpec { eye: visibility::Eye::Vertex(eye), look, up, angle: self.radians, aspect: self.aspect }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-12)
    }

    #[test]
    fn the_two_angles_mean_what_they_mean_in_the_source_projects_panel() {
        // (0, 0) looks along -z with y up; a yaw of 90 looks along +x; the pitch raises the look.
        let (look, up) = look_of(0.0, 0.0);
        assert!(close(look, [0.0, 0.0, -1.0]) && close(up, [0.0, 1.0, 0.0]), "{look:?} {up:?}");
        let (look, up) = look_of(90.0, 0.0);
        assert!(close(look, [1.0, 0.0, 0.0]) && close(up, [0.0, 1.0, 0.0]), "{look:?} {up:?}");
        let (look, up) = look_of(0.0, 90.0);
        assert!(close(look, [0.0, 1.0, 0.0]) && close(up, [0.0, 0.0, 1.0]), "{look:?} {up:?}");
        // No roll: up is at right angles to the look and never points down.
        for (yaw, pitch) in [(33.3, -12.0), (-170.0, 80.0), (135.0, 35.3)] {
            let (look, up) = look_of(yaw, pitch);
            assert!((look[0] * up[0] + look[1] * up[1] + look[2] * up[2]).abs() < 1e-12 && up[1] >= 0.0);
            assert_eq!(angles_of(look), Some((yaw, pitch)), "the angles of a look are the angles it was built from");
        }
    }

    #[test]
    fn a_look_is_aimed_in_tenths_of_a_degree() {
        // From cube corner 0 to the centre.
        assert_eq!(angles_of([0.5, 0.5, 0.5]), Some((135.0, 35.3)));
        assert_eq!(angles_of([0.0, 0.0, -2.0]), Some((0.0, 0.0)));
        assert_eq!(angles_of([0.0, -3.0, 0.0]).map(|a| a.1), Some(-90.0));
        assert_eq!(angles_of([0.0; 3]), None);
    }
}
