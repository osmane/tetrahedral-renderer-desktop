//! The viewer's side of the core (docs/mimari/kabuk.md "4.", "5."): a session owns the world and the workspace of its
//! camera views, and carries out the requests of the panels one by one, in the order they come. The order of the
//! requests is the call sequence, so the same requests give the same mesh (K4). Every request is one method of
//! `tetra::world::World`, called directly: there is no C interface and no text in between (K6).
//!
//! A session lives on the core thread; the requests are plain data and cross threads. The wedges of its camera views
//! are traced on its view threads (`pool.rs`), which read the mesh in place (T1.1b); the cells of a split scene carry
//! out their orders on the same threads (T1.8a), and the worlds build the shells of their changes on them (T1.17).
//!
//! A scene may be split into cells (T1.7a; docs/mimari/hucreli-oturum.md): after `Request::NewSectors` the requests go
//! to the ledger of the cells (`sectors.rs`) and the world of the session stays empty, until a new world. The cells
//! carry the loads, the steps, the update mode and the gap mode with the envelope and its own widths (T1.14), and a
//! view is taken through their membranes (T1.7c); a request they do not carry is refused (`hucre-kapsam`) and changes
//! nothing.

use std::collections::BTreeMap;

use tetra::error::MeshError;
use tetra::grid::Point;
use tetra::mesh::Mesh;
use tetra::recover::Placement;
use tetra::scenes::{City, CityLayout, SceneKind, city_scene, scene_points};
use tetra::sectors::{Balance, Ledger, Split};
use tetra::surface::ObjectInput;
use tetra::visibility::{self, Camera, Frustum, PartView, SectorView, SectorViewStats, ViewPhase, ViewStats};
use tetra::world::{GapEnvelope, Pose, UpdateMode, World};

use crate::pool::ViewThreads;
use crate::sectors::Sectors;

/// What a panel asks of the core. The comments name the call of the source project's C interface that the fixtures
/// were written with (docs/test-ve-dogrulama.md "3.").
#[derive(Clone, Debug)]
pub enum Request {
    /// A new world holding the cube's initial mesh (world_new).
    NewWorld { seed: u64 },
    /// How the next steps are carried out (world_set_mode).
    SetMode(UpdateMode),
    /// Fixes the world's mapping by a box in world units (world_set_frame).
    SetFrame { lo: [f64; 3], hi: [f64; 3] },
    /// Adds one object at rest (world_add_object).
    AddObject(ObjectInput),
    /// Loads the objects of a scene in one call (world_add_objects).
    AddObjects(Vec<ObjectInput>),
    /// Removes an object (world_remove_object).
    RemoveObject(u32),
    /// Removes every object: the cube with the scene points again (world_clear_objects).
    ClearObjects,
    /// Marks objects solid or hollow (world_set_solid; kaynak:docs/mimari/yarik-zarfi.md "14.5").
    SetSolid { objects: Vec<u32>, solid: bool },
    /// An object's own width of the envelope in world units, or the mode's with none (world_set_gap_width).
    SetGapWidth { object: u32, width: Option<f64> },
    /// A point scene built on the base, all its points (world_scene and world_build(-1)).
    PointScene { kind: SceneKind, size: u32, extra: u32 },
    /// The mesh built again from the base with the first scene points in BRIO order, all with none (world_build).
    Build(Option<usize>),
    /// The next scene points processed without rebuilding (world_step).
    Advance(usize),
    /// Random valid flips of the mesh from the world's seed and its operation count (world_flips): the next rebuild
    /// drops them.
    Flips(u32),
    /// One step: the poses of the objects that move (world_set_poses).
    SetPoses(Vec<(u32, Pose)>),
    /// What a tet mesh camera sees (world_camera_view).
    View(ViewSpec),
    /// The gap mode (world_set_gap_mode; kaynak:docs/mimari/yarik.md "14."): off without a level; with one, the level of
    /// the gap's boundary, or with a width in world units too the envelope of the walls at that width.
    SetGap { level: Option<u32>, width: Option<f64> },
    /// The hook of the measurements and the tests (world_fail_next_step): at the next step or object change the
    /// placement of the object fails once it is made, at the first rung of its component, at the second, or both.
    FailNextStep { object: u32, first: bool, second: bool },
    /// A new scene split into cells (T1.7a; no call of the C interface): the ledger of the world box `frame` cut by
    /// `split`, with the entry and the exit distance in world units (`tetra::sectors::Ledger::new`), and every cell a
    /// new world of the seed; the split changes with the steps by `balance` (T1.8b). The world of the session is a new
    /// empty one of the seed.
    NewSectors { seed: u64, frame: ([f64; 3], [f64; 3]), split: Split, entry: f64, exit: f64, balance: Balance },
    /// The hook of the tests and of `--panic-test-cell` (K12): a unit of cell c panics on a thread of the pool, and the
    /// core thread after it.
    PanicInCell(u32),
}

impl Request {
    /// The request in a line, for the record of a panic: as it is, an object by its name and sizes.
    pub fn brief(&self) -> String {
        match self {
            Request::AddObject(o) => format!("AddObject({}: {} vertices, {} triangles)", o.name, o.positions.len(), o.triangles.len()),
            Request::AddObjects(objects) => format!("AddObjects({} objects)", objects.len()),
            other => format!("{other:?}"),
        }
    }
}

/// A tet mesh camera as the panels give it: the eye, the look and up directions, the vertical angle in radians and the
/// width to height ratio (`Frustum::from_view`). The eye is a vertex by its number (in a scene of cells by the cells'
/// numbering, `Sectors::vertex`) or a free eye's grid point (docs/mimari/gezer-kamera.md "2."; K57).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewSpec {
    pub eye: visibility::Eye,
    pub look: [f64; 3],
    pub up: [f64; 3],
    pub angle: f64,
    pub aspect: f64,
}

/// What a request did.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    World,
    Mode,
    Frame,
    /// The id of the added object.
    Object(u32),
    /// The ids of the loaded objects, and the refused ones: their place among the inputs and the core's message.
    Objects { accepted: Vec<u32>, refused: Vec<(usize, String)> },
    Removed,
    Cleared,
    Solid,
    Width,
    /// The scene points processed.
    Points(usize),
    /// The flips done.
    Flips(u32),
    /// The new step count.
    Step(u32),
    View(ViewStats),
    /// The view of a scene of cells, through the membranes (T1.7c).
    CellsView(SectorViewStats),
    Gap,
    Hook,
}

/// The last view of a session: the camera as it was asked for, the camera the core built of it, and its sizes.
#[derive(Clone, Copy, Debug)]
pub struct Viewed {
    pub spec: ViewSpec,
    pub camera: Camera,
    pub stats: ViewStats,
}

/// The last view of a scene of cells (T1.7c; docs/mimari/sahne-hucreleri.md "6."): the camera as it was asked for, the
/// cell whose vertex its eye is and the eye's grid point, the frustum the core built, and the view's sizes.
#[derive(Clone, Copy, Debug)]
pub struct CellsViewed {
    pub spec: ViewSpec,
    pub cell: usize,
    pub eye: Point,
    pub frustum: Frustum,
    pub stats: SectorViewStats,
}

/// A new world of the seed that builds its shells on `threads` (T1.17). It runs the units of its mesh's writing on the
/// mesh itself: on layers they run again nearly all (T1.22c; docs/mimari/ag-yazimi.md "3.6"; `set_write_work`).
fn world_on(seed: u64, threads: &ViewThreads) -> World {
    let mut world = World::new(seed);
    world.set_shell_work(Some(threads.shell_work()));
    world
}

/// A glb node in the scene (K102; docs/mimari/girdi-parcalari.md "5."): its name, the object each of its parts became
/// (none for a refused part) and how many parts were turned to one orientation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeGroup {
    pub name: String,
    pub objects: Vec<Option<u32>>,
    pub turned: usize,
}

/// The nodes of a glb load as groups (K102): each node with the ids its parts' objects took, none for a refused part,
/// and its colour. The inputs that are not refused take the `accepted` ids in order; `refused` are the places of the
/// others among the inputs, ascending. The mesh's load (`Session::add_glb`) and the scene before its mesh
/// (`bare::Bare`) number the groups so.
pub fn node_groups(groups: Vec<crate::glb::Group>, accepted: &[u32], refused: &[usize]) -> Vec<(NodeGroup, Option<[u8; 3]>)> {
    let (mut ids, mut refused) = (accepted.iter().copied(), refused.iter().copied().peekable());
    groups
        .into_iter()
        .map(|g| {
            let objects: Vec<Option<u32>> = (g.first..g.first + g.parts.len()).map(|k| if refused.next_if_eq(&k).is_some() { None } else { ids.next() }).collect();
            (NodeGroup { turned: g.turned(), name: g.name, objects }, g.base_color)
        })
        .collect()
}

/// The world with the workspace, the threads and the last camera of its views; the cells of a split scene with the
/// workspace and the last camera of their views.
pub struct Session {
    world: World,
    surface_colors: BTreeMap<u32, [u8; 3]>,
    groups: Vec<NodeGroup>,
    /// The group of each object of a glb group, by id (`u32::MAX` for none).
    group_of: Vec<u32>,
    parts: PartView,
    viewed: Option<Viewed>,
    threads: ViewThreads,
    sectors: Option<Sectors>,
    through: SectorView,
    cells_viewed: Option<CellsViewed>,
}

impl Session {
    /// A session whose views are taken on the calling thread alone.
    pub fn new(seed: u64) -> Self {
        Self::with_view_threads(seed, 1)
    }

    /// A session whose views trace their wedges on `threads` threads, the calling thread one of them; its worlds build
    /// their shells on them too.
    pub fn with_view_threads(seed: u64, threads: usize) -> Self {
        let threads = ViewThreads::new(threads);
        Self {
            world: world_on(seed, &threads),
            surface_colors: BTreeMap::new(),
            groups: Vec::new(),
            group_of: Vec::new(),
            parts: PartView::new(seed),
            viewed: None,
            threads,
            sectors: None,
            through: SectorView::new(seed),
            cells_viewed: None,
        }
    }

    /// The cells of a scene split into them; none for a single world.
    pub fn sectors(&self) -> Option<&Sectors> {
        self.sectors.as_ref()
    }

    /// The threads of the views, with the times of the last view's parallel phases.
    pub fn view_threads(&self) -> &ViewThreads {
        &self.threads
    }

    /// The views trace their wedges on `threads` threads from now on, and the worlds build their shells on them.
    pub fn set_view_threads(&mut self, threads: usize) {
        if threads != self.threads.threads() {
            self.threads = ViewThreads::new(threads);
            self.world.set_shell_work(Some(self.threads.shell_work()));
            if let Some(cells) = &mut self.sectors {
                cells.set_shell_work(Some(self.threads.shell_work()));
            }
        }
    }

    /// The world of the session; an empty one while the scene is split into cells (`sectors`).
    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn surface_colors(&self) -> &BTreeMap<u32, [u8; 3]> {
        &self.surface_colors
    }

    /// The glb nodes of the scene as groups, in the order they were loaded (K102).
    pub fn groups(&self) -> &[NodeGroup] {
        &self.groups
    }

    /// The glb group an object is a part of (its place in `groups`).
    pub fn group_of(&self, object: u32) -> Option<u32> {
        self.group_of.get(object as usize).copied().filter(|&g| g != u32::MAX)
    }

    /// Loads the parts of a file's nodes in one request (`glb::Glb::parts`, K102), then keeps each node as a group of
    /// the objects its parts became and gives them the node's colour.
    pub fn add_glb(&mut self, parts: crate::glb::Parts) -> Result<Done, MeshError> {
        let crate::glb::Parts { inputs, groups, .. } = parts;
        let result = self.handle(Request::AddObjects(inputs));
        if let Ok(Done::Objects { accepted, refused }) = &result {
            let refused: Vec<usize> = refused.iter().map(|r| r.0).collect();
            for (g, color) in node_groups(groups, accepted, &refused) {
                if let Some(color) = color {
                    self.surface_colors.extend(g.objects.iter().flatten().map(|&id| (id, color)));
                }
                let group = self.groups.len() as u32;
                for &id in g.objects.iter().flatten() {
                    if self.group_of.len() <= id as usize {
                        self.group_of.resize(id as usize + 1, u32::MAX);
                    }
                    self.group_of[id as usize] = group;
                }
                self.groups.push(g);
            }
        }
        result
    }

    /// Whether the single world runs the units of its mesh's writing on layers on the view threads (T1.22c;
    /// `World::set_write_work`) or on its mesh itself (a new session): the measurement's switch. The mesh is the same
    /// either way.
    pub fn set_write_work(&mut self, on: bool) {
        self.world.set_write_work(if on { self.threads.write_work() } else { None });
    }

    /// Tells the stages of the next changes of the single world to `probe` (`World::set_probe`; the measurement of the
    /// envelope's step, T1.13): a new world has none.
    pub fn set_probe(&mut self, probe: Option<tetra::world::Probe>) {
        self.world.set_probe(probe);
    }

    /// Tells the units of the gap mode's writing of the single world to `probe` (`World::set_unit_probe`; the
    /// measurement of the shells beside a step, T1.26): a new world has none.
    pub fn set_unit_probe(&mut self, probe: Option<tetra::world::UnitProbe>) {
        self.world.set_unit_probe(probe);
    }

    /// The workspace of the camera views: the last view's parts, cells and traces.
    pub fn parts(&self) -> &PartView {
        &self.parts
    }

    /// The last view; none after a request that changed the mesh, and after a view that was refused.
    pub fn viewed(&self) -> Option<&Viewed> {
        self.viewed.as_ref()
    }

    /// The workspace of the views of a scene of cells: the last one's cells, traces and parts (T1.7c).
    pub fn through(&self) -> &SectorView {
        &self.through
    }

    /// The last view of a scene of cells; none as `viewed`.
    pub fn cells_viewed(&self) -> Option<&CellsViewed> {
        self.cells_viewed.as_ref()
    }

    /// The camera packet of the last view (`tetra::inspect::camera_packet`; kaynak:docs/mimari/goruntuleyici.md
    /// "Kamera paketi"): what the source project's viewer draws a view from, and the oracle of the views
    /// (tools/test/fixtures/kamera.txt).
    pub fn camera_packet(&self) -> Option<Vec<u32>> {
        let viewed = self.viewed.as_ref()?;
        let mut packet = Vec::new();
        tetra::inspect::camera_packet(&self.world, &self.parts, &viewed.camera, &viewed.stats, &mut packet);
        Some(packet)
    }

    /// Carries out one request. A refused request leaves the world as the core leaves it: unchanged.
    pub fn handle(&mut self, request: Request) -> Result<Done, MeshError> {
        (self.viewed, self.cells_viewed) = (None, None);
        if self.sectors.is_some() && !matches!(request, Request::NewWorld { .. } | Request::NewSectors { .. } | Request::ClearObjects) {
            return self.handle_in_cells(request);
        }
        match request {
            Request::NewWorld { seed } => {
                // The threads of the views stay; the cells go.
                self.sectors = None;
                self.surface_colors.clear();
                self.groups.clear();
                self.group_of.clear();
                (self.world, self.parts) = (world_on(seed, &self.threads), PartView::new(seed));
                Ok(Done::World)
            }
            Request::NewSectors { seed, frame, split, entry, exit, balance } => {
                let mut ledger = Ledger::new(frame, &split, entry, exit)?;
                ledger.set_balance(balance);
                (self.world, self.parts, self.through) = (world_on(seed, &self.threads), PartView::new(seed), SectorView::new(seed));
                self.sectors = Some(Sectors::new(seed, ledger, Some(self.threads.shell_work())));
                self.surface_colors.clear();
                self.groups.clear();
                self.group_of.clear();
                Ok(Done::World)
            }
            Request::PanicInCell(_) => Err(MeshError::new("hucre-kapsam", "the scene is not split into cells".to_string())),
            Request::SetMode(mode) => {
                self.world.set_mode(mode);
                Ok(Done::Mode)
            }
            Request::SetFrame { lo, hi } => self.world.set_frame(lo, hi).map(|()| Done::Frame),
            Request::AddObject(input) => self.world.add_object(input).map(Done::Object),
            Request::AddObjects(inputs) => {
                let (mut accepted, mut refused) = (Vec::new(), Vec::new());
                for (k, result) in self.world.add_objects(inputs).into_iter().enumerate() {
                    match result {
                        Ok(id) => accepted.push(id),
                        Err(e) => refused.push((k, e.to_string())),
                    }
                }
                Ok(Done::Objects { accepted, refused })
            }
            Request::RemoveObject(object) => {
                self.world.remove_object(object)?;
                self.surface_colors.remove(&object);
                Ok(Done::Removed)
            }
            Request::ClearObjects => {
                // The cells go with their objects: the world of the session is an empty one of their seed.
                if self.sectors.take().is_none() {
                    self.world.clear_objects();
                }
                self.surface_colors.clear();
                self.groups.clear();
                self.group_of.clear();
                Ok(Done::Cleared)
            }
            Request::SetSolid { objects, solid } => self.world.set_solid(&objects, solid).map(|()| Done::Solid),
            Request::SetGapWidth { object, width } => self.world.set_gap_width(object, width).map(|()| Done::Width),
            Request::PointScene { kind, size, extra } => {
                let points = scene_points(kind, size, extra, self.world.seed())?;
                self.world.set_scene(points)?;
                self.world.build(None).map(Done::Points)
            }
            Request::Build(limit) => self.world.build(limit).map(Done::Points),
            Request::Advance(count) => self.world.advance(count).map(Done::Points),
            Request::Flips(count) => {
                let seed = self.world.seed();
                let mesh = self.world.mesh_mut();
                let mut rng = tetra::rng::Rng::new(seed ^ (mesh.op_seq << 20));
                tetra::scenes::random_flips(mesh, &mut rng, count).map(Done::Flips)
            }
            Request::SetPoses(poses) => self.world.set_poses(&poses).map(Done::Step),
            Request::SetGap { level, width } => self.world.set_gap_mode(level, width.map(GapEnvelope::new)).map(|()| Done::Gap),
            Request::FailNextStep { object, first, second } => {
                self.world.fail_next_step(object, first, second);
                Ok(Done::Hook)
            }
            Request::View(spec) => self.view_until(spec, ViewPhase::Rings).map(Done::View),
        }
    }

    /// A request in a scene of cells: the loads, the steps, the update mode, the gap mode with the envelope or off and
    /// the own widths go to the ledger and the cells (T1.14; the envelope is the gap mode of the cells, K32); a view is
    /// taken through the membranes; the measurement's hook goes to the cells that hold its object; the rest, the gap's
    /// levels among it, is refused (`hucre-kapsam`) and changes nothing.
    fn handle_in_cells(&mut self, request: Request) -> Result<Done, MeshError> {
        if let Request::View(spec) = request {
            return self.cells_view(spec).map(Done::CellsView);
        }
        let cells = self.sectors.as_mut().expect("a scene of cells");
        match request {
            Request::SetMode(mode) => {
                self.world.set_mode(mode);
                cells.set_mode(mode);
                Ok(Done::Mode)
            }
            Request::AddObject(input) => cells.add_objects(vec![input], self.threads.pool())?.remove(0).map(Done::Object),
            Request::AddObjects(inputs) => {
                let (mut accepted, mut refused) = (Vec::new(), Vec::new());
                for (k, result) in cells.add_objects(inputs, self.threads.pool())?.into_iter().enumerate() {
                    match result {
                        Ok(id) => accepted.push(id),
                        Err(e) => refused.push((k, e.to_string())),
                    }
                }
                Ok(Done::Objects { accepted, refused })
            }
            Request::SetPoses(poses) => cells.set_poses(&poses, self.threads.pool()).map(Done::Step),
            Request::SetGap { level: None, .. } => cells.set_gap(None, self.threads.pool()).map(|()| Done::Gap),
            Request::SetGap { level: Some(0), width: Some(width) } => cells.set_gap(Some(width), self.threads.pool()).map(|()| Done::Gap),
            Request::SetGapWidth { object, width } => cells.set_gap_width(object, width, self.threads.pool()).map(|()| Done::Width),
            Request::SetGap { .. } => Err(MeshError::new("hucre-kapsam", "a scene of cells takes the envelope as its gap mode, not a level of the gap (K32)".to_string())),
            Request::FailNextStep { object, first, second } => {
                cells.fail_next_step(object, first, second);
                Ok(Done::Hook)
            }
            Request::PanicInCell(c) if (c as usize) < cells.cells() => cells.panic_in(c, self.threads.pool()),
            other => Err(MeshError::new("hucre-kapsam", format!("a scene of cells does not carry {}", other.brief()))),
        }
    }

    /// The view of a camera cut after a phase (`PartView::view_until`): the measurement times the phases by the
    /// differences. Its wedges and arrangements are done on the view threads. Only a whole view (`ViewPhase::Rings`) is
    /// kept as the last view. A scene of cells takes its view through the membranes (`Request::View`), whole.
    pub fn view_until(&mut self, spec: ViewSpec, last: ViewPhase) -> Result<ViewStats, MeshError> {
        (self.viewed, self.cells_viewed) = (None, None);
        if self.sectors.is_some() {
            return Err(MeshError::new("hucre-kapsam", "a scene of cells takes its view whole, through the membranes".to_string()));
        }
        let frustum = Frustum::from_view(spec.look, spec.up, spec.angle, spec.aspect)?;
        let camera = Camera { eye: spec.eye, frustum };
        let stats = self.parts.view_with(self.world.mesh(), &camera, last, &mut self.threads)?;
        if last == ViewPhase::Rings {
            self.viewed = Some(Viewed { spec, camera, stats });
        }
        Ok(stats)
    }

    /// The view of a scene of cells through the membranes (T1.7c; `SectorView::view_with`): its eye is the vertex the
    /// cells' numbering names (`Sectors::vertex`), seen from its grid point, or a free eye's grid point in the cell that
    /// holds it (`Ledger::cell_of`); its wedges and arrangements are done on the view threads. A number past the cells'
    /// vertices and a free slot are `kose-yok`; a deep vertex is refused (`kamera-gecersiz`: the view through the
    /// membranes takes a grid point, docs/mimari/sahne-hucreleri.md "6.2").
    fn cells_view(&mut self, spec: ViewSpec) -> Result<SectorViewStats, MeshError> {
        self.cells_viewed = None;
        let cells = self.sectors.as_ref().expect("a scene of cells");
        let (c, eye) = match spec.eye {
            visibility::Eye::Point(p) => (cells.ledger().cell_of(&p) as usize, p),
            visibility::Eye::Vertex(n) => {
                let gone = || MeshError::new("kose-yok", format!("vertex {n} is not in the meshes of the cells"));
                let (c, v) = cells.vertex(n).ok_or_else(gone)?;
                let mesh = cells.worlds()[c].mesh();
                if mesh.vertices[v as usize].is_free() {
                    return Err(gone());
                }
                if mesh.is_deep(v) {
                    return Err(MeshError::new("kamera-gecersiz", format!("vertex {n} is deep: the view through the membranes takes a grid point")));
                }
                (c, *mesh.position(v))
            }
        };
        let frustum = Frustum::from_view(spec.look, spec.up, spec.angle, spec.aspect)?;
        let stats = self.through.view_with(cells.ledger(), &cells.meshes(), &eye, &frustum, &mut self.threads)?;
        self.cells_viewed = Some(CellsViewed { spec, cell: c, eye, frustum, stats });
        Ok(stats)
    }
}

/// The vertical axis of a city in the world: the generator builds it with z up; the viewer's vertical is y.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Up {
    /// As the generator gives it (the measurements of the source project).
    Z,
    /// (x, y, z) -> (x, z, -y): a whole input transform, a rotation about x. The mapping, the rounding and the
    /// decisions stay in the core.
    Y,
}

impl Up {
    /// The index of the vertical axis.
    pub fn axis(self) -> usize {
        match self {
            Up::Z => 2,
            Up::Y => 1,
        }
    }

    /// A direction of the generator's frame in the world's.
    pub fn turn(self, v: [f64; 3]) -> [f64; 3] {
        match self {
            Up::Z => v,
            Up::Y => [v[0], v[2], -v[1]],
        }
    }
}

/// A layout of a city in the panels' words.
pub fn layout_name(layout: CityLayout) -> &'static str {
    match layout {
        CityLayout::Apart => t!("apart", "ayrık"),
        CityLayout::ApartFloor => t!("apart, floored", "ayrık, zeminli"),
        CityLayout::Grounded => t!("grounded", "zeminli"),
        CityLayout::Sunk => t!("sunk", "gömülü"),
        CityLayout::GroundedTiles => t!("grounded, tiled", "zeminli, karolu"),
        CityLayout::SunkTiles => t!("sunk, tiled", "gömülü, karolu"),
    }
}

/// The objects of a city (`tetra::scenes::city_scene`) with the vertical axis the caller draws with.
pub fn city_objects(city: &City, up: Up) -> Vec<ObjectInput> {
    let mut objects = city_scene(city);
    if up == Up::Y {
        for p in objects.iter_mut().flat_map(|o| &mut o.positions) {
            *p = up.turn(*p);
        }
    }
    objects
}

/// The requests that load a city as a new scene: a new world of the city's seed and its objects in one call (the
/// local mode; the City panel).
pub fn city_requests(city: &City, up: Up) -> Vec<Request> {
    vec![Request::NewWorld { seed: city.seed }, Request::AddObjects(city_objects(city, up))]
}

/// The entry and the exit distance of the cells in world units (`tetra::sectors::Ledger::new`): those of the oracle
/// and the measurements of the ledger, for parcels 10 wide with streets at least 1 wide
/// (docs/mimari/sahne-hucreleri.md "9.").
pub const CELL_ENTRY: f64 = 0.5;
pub const CELL_EXIT: f64 = 2.0;

/// The cells a city is split into along the two horizontal axes of its generator (its x, then its y: the world's x and
/// z with y up), in equal slabs of the box of its objects (the City panel; T1.7a). 1 x 1 is the single world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells(pub [usize; 2]);

impl Cells {
    pub const SINGLE: Cells = Cells([1, 1]);
    /// The City panel's choices: 1, 2, 4, 6 and 12 cells, the partitions of the measurements of the cells
    /// (docs/mimari/sahne-hucreleri.md "9.").
    pub const CHOICES: [Cells; 5] = [Cells([1, 1]), Cells([2, 1]), Cells([2, 2]), Cells([3, 2]), Cells([4, 3])];

    pub fn count(self) -> usize {
        self.0[0] * self.0[1]
    }

    /// The choice in the panel's words.
    pub fn name(self) -> String {
        match self.count() {
            1 => t!("1 (single world)", "1 (tek dünya)").into(),
            n => format!("{n} ({}×{})", self.0[0], self.0[1]),
        }
    }

    /// The membranes of the cells in the box `frame` of a city whose vertical is `up`.
    pub fn split(self, frame: ([f64; 3], [f64; 3]), up: Up) -> Split {
        let [a, b] = self.0;
        let n = match up {
            Up::Z => [a, b, 1],
            Up::Y => [a, 1, b],
        };
        Split::even(frame.0, frame.1, n)
    }
}

/// The box of the objects' rest positions: the world box a city's cells are given (the mapping a single world builds
/// of the same objects, K14).
pub fn frame_of(objects: &[ObjectInput]) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in objects.iter().flat_map(|o| &o.positions) {
        for k in 0..3 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    (lo, hi)
}

/// The requests that load a city as a new scene in cells: those of a single world for one cell (`city_requests`);
/// otherwise a new scene of cells split in the box of its objects, with the entry and the exit distance of the cells
/// and the viewer's balance (`Balance::STEPS`, T1.8b), and its objects in one call.
pub fn city_requests_in(city: &City, up: Up, cells: Cells) -> Vec<Request> {
    if cells.count() == 1 {
        return city_requests(city, up);
    }
    let objects = city_objects(city, up);
    let frame = frame_of(&objects);
    vec![Request::NewSectors { seed: city.seed, frame, split: cells.split(frame, up), entry: CELL_ENTRY, exit: CELL_EXIT, balance: Balance::STEPS }, Request::AddObjects(objects)]
}

/// The id of the object on the middle parcel of a city, found by its name (a refused object shifts the ids after it).
pub fn middle_object(world: &World, city: &City) -> Option<u32> {
    middle_among(world.objects(), |o| world.is_removed(o), city)
}

/// The object on the middle parcel of a city among objects by id, those `removed` left out (`middle_object`).
pub fn middle_among(objects: &[ObjectInput], removed: impl Fn(u32) -> bool, city: &City) -> Option<u32> {
    middle_named(objects.len(), |o| (!removed(o)).then(|| objects[o as usize].name.as_str()), city)
}

/// The object on the middle parcel of a city among `n` objects by id, each by its name (none for one left out): the
/// last one of a box or a ball on that parcel.
pub fn middle_named<'a>(n: usize, name: impl Fn(u32) -> Option<&'a str>, city: &City) -> Option<u32> {
    let suffix = format!("-{}", city.middle());
    (0..n as u32).rev().find(|&o| name(o).is_some_and(|name| (name.starts_with("box-") || name.starts_with("ball-")) && name.ends_with(&suffix)))
}

/// Step k of the moved object of the measurements (rust/tetra/tests/scale.rs `step`): the quaternion of a small turn
/// about the vertical, which the pose normalises, and a translation of 0.02 per step along x. It stays inside its
/// parcel's margin.
pub fn measured_step(object: u32, k: u32, up: Up) -> Vec<(u32, Pose)> {
    let turn = k as f64 / 400.0;
    let q = match up {
        Up::Z => [0.0, 0.0, turn, 1.0],
        Up::Y => [0.0, turn, 0.0, 1.0],
    };
    vec![(object, Pose { q, t: [0.02 * k as f64, 0.0, 0.0] })]
}

/// The eyes of the view measurements (docs/mimari/olcum-tabani.md "3."; rust/tetra/tests/scale.rs `eyes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eye {
    /// Cube corner 0, looking at the cube's centre: it sees the whole city.
    Corner,
    /// A roof corner of the middle object, looking over the city.
    Roof,
    /// Its corner at street level, looking along the street: most of the city is hidden.
    Street,
    /// Cube corner 7, opposite corner 0, looking at the cube's centre: above the city whichever axis is vertical, it
    /// sees the roofs and the ground between them (T1.4a; docs/bulgular/B-2.md).
    Above,
}

impl Eye {
    pub const ALL: [Eye; 4] = [Eye::Corner, Eye::Roof, Eye::Street, Eye::Above];

    pub fn name(self) -> &'static str {
        match self {
            Eye::Corner => "corner",
            Eye::Roof => "roof",
            Eye::Street => "street",
            Eye::Above => "above",
        }
    }
}

/// The camera of one of the measurement's eyes in a city: a vertical angle of 45 degrees and an aspect of 16:9. None
/// if the eye is on the middle object and that is not in the mesh.
pub fn eye_view(world: &World, city: &City, eye: Eye, up: Up) -> Option<ViewSpec> {
    let placements = world.placements();
    let middle = middle_object(world, city).and_then(|o| placements.get(o as usize));
    let floor = world.objects().iter().position(|o| o.name == "floor").and_then(|f| placements.get(f));
    eye_in(world.mesh(), middle, floor, eye, up, |v| v)
}

/// The camera of one of the measurement's eyes in a city loaded into cells (T1.7c): the cube's corners are those of
/// cell 0, the middle object's corners those of its home, where its placement is the single world's. The eye is named
/// by the cells' numbering (`Sectors::vertex`). None as `eye_view`.
pub fn cells_eye_view(cells: &Sectors, city: &City, eye: Eye, up: Up) -> Option<ViewSpec> {
    let ledger = cells.ledger();
    let objects = ledger.objects();
    let Some(middle) = middle_among(objects, |_| false, city) else {
        return eye_in(cells.worlds()[0].mesh(), None, None, eye, up, |v| v);
    };
    let home = ledger.home(middle).unwrap_or(0);
    let world = &cells.worlds()[home as usize];
    let placement = |o: u32| ledger.local(o, home).and_then(|l| world.placements().get(l as usize));
    let floor = objects.iter().position(|o| o.name == "floor").and_then(|f| placement(f as u32));
    let first = cells.first_vertex(home as usize);
    match eye {
        Eye::Corner | Eye::Above => eye_in(cells.worlds()[0].mesh(), None, None, eye, up, |v| v),
        Eye::Roof | Eye::Street => eye_in(world.mesh(), placement(middle), floor, eye, up, |v| first + v),
    }
}

/// The camera of one of the measurement's eyes from a mesh: `middle` and `floor` are the placements of the city's
/// middle object and of its floor in the mesh, if it has them; `number` names a vertex of the mesh as the caller does.
fn eye_in(mesh: &Mesh, middle: Option<&Placement>, floor: Option<&Placement>, eye: Eye, up: Up, number: impl Fn(u32) -> u32) -> Option<ViewSpec> {
    let (look, vertex) = match eye {
        Eye::Corner => ([1.0, 1.0, 1.0], 0),
        Eye::Above => ([-1.0, -1.0, -1.0], 7),
        Eye::Roof => (up.turn([1.0, 1.0, -0.25]), corner_of_middle(mesh, middle?, floor, up, true)?),
        Eye::Street => (up.turn([1.0, 0.3, 0.05]), corner_of_middle(mesh, middle?, floor, up, false)?),
    };
    Some(ViewSpec { eye: visibility::Eye::Vertex(number(vertex)), look, up: up.turn([0.0, 0.0, 1.0]), angle: std::f64::consts::PI / 4.0, aspect: 16.0 / 9.0 })
}

/// A corner of the middle object: its top corner (`top`) or its lowest corner that is not below the ground (the
/// floor's top where there is a floor), the one farthest along the two horizontal axes of the generator (x + y).
fn corner_of_middle(mesh: &Mesh, middle: &Placement, floor: Option<&Placement>, up: Up, top: bool) -> Option<u32> {
    let height = |v: u32| mesh.position(v)[up.axis()];
    let along = |v: u32| {
        let p = mesh.position(v);
        match up {
            Up::Z => p[0] + p[1],
            Up::Y => p[0] - p[2],
        }
    };
    let ground = floor.and_then(|p| p.vertices.iter().map(|&v| height(v)).max()).unwrap_or(i64::MIN);
    let corners = middle.vertices.iter().copied().filter(|&v| height(v) >= ground);
    corners.max_by_key(|&v| (if top { height(v) } else { -height(v) }, along(v)))
}
