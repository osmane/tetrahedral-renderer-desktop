//! The scene before its tet mesh (T1.38; docs/mimari/agsiz-sahne.md): in a person's window a new scene opens without
//! the mesh. Its objects are prepared by the core with the mapping the mesh will be built with, drawn, listed and looked
//! at; the button "Build Tet Mesh" builds the mesh by the calls the loads make today, in the order the scene was opened
//! and added to (`worker.rs`). Nothing geometric is decided here (K6): the mapping and the surfaces are the core's
//! (`SceneMap::from_points`, `surface::prepare`, the steps of `prepare_scene`); this module keeps their results and
//! the order of the loads.

use std::collections::BTreeMap;

use tetra::error::MeshError;
use tetra::grid::SceneMap;
use tetra::scenes::City;
use tetra::surface::{ObjectInput, Prepared, Surface, prepare};

use crate::glb::Parts;
use crate::labels::SceneSource;
use crate::session::{NodeGroup, node_groups};

/// How the scene was opened: what the button loads first, by the calls of today's load (`worker.rs`).
#[derive(Clone, Debug, PartialEq)]
pub enum Load {
    /// A glb file opened (the Scene panel's sample or path, a file dropped on the window): its name, and why it was not
    /// read if it was not.
    Glb { label: String, unread: Option<String> },
    /// A city (the City panel), loaded into the cells chosen when the mesh is built.
    City(City),
    /// The general overlap scene of the training data (the Scene panel; T3.4e3).
    Clutter { bodies: u32, concave: u32, seed: u64 },
}

/// The objects of one load: the first load's (a glb file's parts, a city's or the overlap scene's objects) or a glb
/// file's added since (the Objects panel).
#[derive(Clone, Debug)]
pub struct Batch {
    pub label: String,
    pub parts: Parts,
}

/// An object preparation kept: its batch, its place among the batch's inputs and its preparation.
#[derive(Clone, Debug)]
struct Kept {
    batch: usize,
    input: usize,
    prepared: Prepared,
}

/// A scene without its tet mesh: the loads in their order, the mapping, and each input's preparation.
#[derive(Clone, Debug)]
pub struct Bare {
    pub load: Load,
    /// The first load's objects, then those of every file added.
    batches: Vec<Batch>,
    map: Option<SceneMap>,
    /// The objects preparation kept, by the ids the mesh gives them: the loads in their order, each in its inputs'.
    objects: Vec<Kept>,
    /// The inputs preparation refused: their batch, their place among its inputs and the core's error.
    refused: Vec<(usize, usize, MeshError)>,
    groups: Vec<NodeGroup>,
    colors: BTreeMap<u32, [u8; 3]>,
    /// The changes since the scene was opened: an addition is one.
    pub version: u64,
    /// The longest side of the box of every open object kept, in world units, ascending (the envelope's warning).
    open_sizes: Vec<f64>,
}

/// The envelope's warning of a scene before its mesh (T1.38d; docs/mimari/agsiz-sahne.md "8."): its open objects, those
/// of them small beside the envelope's width, and the width suggested.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Envelope {
    pub open: usize,
    pub small: usize,
    pub suggest: Option<f64>,
}

impl Envelope {
    /// Whether the warning holds: more than half of the open objects are small.
    pub fn warns(&self) -> bool {
        self.open > 0 && 2 * self.small > self.open
    }
}

/// An open object is small beside the envelope of width w if the longest side of its box is at most this many w: it
/// may lie whole inside the envelope of an object it touches and stay out of the mesh (`yarik-bos`). T1.35 measured
/// such leaves at most 2.06 w (w = 0.01) and 1.53 w (w = 0.1) from the leaves before them (girdi-parcalari.md "7.").
pub const SMALL_WIDTHS: f64 = 2.0;
/// The width suggested is the longest side of the open objects' box at this quantile over 2√3 (a point that far from
/// a touching wall can still be cut, girdi-parcalari.md "7."), rounded down to one significant digit: for the leaves
/// it is 0.01, where T1.35 found none of the sample's leaves out of the mesh and 26 of 4,000 of the tree's.
pub const SUGGEST_QUANTILE: f64 = 0.1;

/// What a load or an addition gave: the objects kept and the inputs refused (their place and the core's error).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Taken {
    pub kept: usize,
    pub refused: Vec<(usize, String)>,
}

impl Bare {
    /// A scene opened by `load` with the objects of its first batch: they are prepared as a world without a mapping
    /// prepares a load (`prepare_load`). What the preparation kept and refused comes with it.
    pub fn new(load: Load, first: Batch) -> (Self, Taken) {
        let mut bare = Self { load, batches: Vec::new(), map: None, objects: Vec::new(), refused: Vec::new(), groups: Vec::new(), colors: BTreeMap::new(), version: 0, open_sizes: Vec::new() };
        let taken = bare.take(first);
        (bare, taken)
    }

    /// The objects of a glb file added (the Objects panel): prepared with the scene's mapping, as a world with its
    /// mapping prepares them; an object outside the cube is refused (`cerceve-disi`). A scene that has no mapping yet
    /// (nothing kept so far) takes it from them.
    pub fn add(&mut self, added: Batch) -> Taken {
        self.version += 1;
        self.take(added)
    }

    fn take(&mut self, batch: Batch) -> Taken {
        let b = self.batches.len();
        let (map, results) = prepare_load(self.map, &batch.parts.inputs);
        self.map = map;
        let first = self.objects.len() as u32;
        let mut done = Taken::default();
        for (k, result) in results.into_iter().enumerate() {
            match result {
                Ok(prepared) => self.objects.push(Kept { batch: b, input: k, prepared }),
                Err(e) => {
                    done.refused.push((k, e.to_string()));
                    self.refused.push((b, k, e));
                }
            }
        }
        done.kept = self.objects.len() - first as usize;
        // The open objects' sizes, for the envelope's warning.
        for kept in &self.objects[first as usize..] {
            if kept.prepared.report.open > 0 {
                let positions = &batch.parts.inputs[kept.input].positions;
                let side = (0..3).map(|k| positions.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max) - positions.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min)).fold(0.0, f64::max);
                self.open_sizes.push(side);
            }
        }
        self.open_sizes.sort_by(f64::total_cmp);
        let accepted: Vec<u32> = (first..self.objects.len() as u32).collect();
        let refused: Vec<usize> = done.refused.iter().map(|r| r.0).collect();
        for (group, color) in node_groups(batch.parts.groups.clone(), &accepted, &refused) {
            if let Some(color) = color {
                self.colors.extend(group.objects.iter().flatten().map(|&id| (id, color)));
            }
            self.groups.push(group);
        }
        self.batches.push(batch);
        done
    }

    /// The loads in their order, the first one's objects first: what the button builds the mesh from.
    pub fn into_batches(self) -> (Load, Vec<Batch>) {
        (self.load, self.batches)
    }

    pub fn batches(&self) -> &[Batch] {
        &self.batches
    }

    /// The mapping the mesh will be built with; none while no object was kept.
    pub fn map(&self) -> Option<&SceneMap> {
        self.map.as_ref()
    }

    /// The objects kept, by id.
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// The input of object o.
    pub fn input(&self, o: u32) -> &ObjectInput {
        let kept = &self.objects[o as usize];
        &self.batches[kept.batch].parts.inputs[kept.input]
    }

    /// The preparation of object o: its report and surface.
    pub fn prepared(&self, o: u32) -> &Prepared {
        &self.objects[o as usize].prepared
    }

    /// The surfaces of the objects, by id.
    pub fn surfaces(&self) -> impl Iterator<Item = &Surface> + '_ {
        self.objects.iter().map(|k| k.prepared.surface.as_deref().expect("a kept object has its surface"))
    }

    /// The names of the objects, by id.
    pub fn names(&self) -> Vec<String> {
        (0..self.len() as u32).map(|o| self.input(o).name.clone()).collect()
    }

    /// The inputs refused, in the order they came: their name and the core's error.
    pub fn refused(&self) -> impl Iterator<Item = (&str, &MeshError)> + '_ {
        self.refused.iter().map(|(b, k, e)| (self.batches[*b].parts.inputs[*k].name.as_str(), e))
    }

    /// The glb nodes of the scene as groups, in the order they were loaded (K102).
    pub fn groups(&self) -> &[NodeGroup] {
        &self.groups
    }

    /// The glb group an object is a part of (its place in `groups`).
    pub fn group_of(&self, object: u32) -> Option<u32> {
        self.groups.iter().position(|g| g.objects.contains(&Some(object))).map(|g| g as u32)
    }

    /// The colours of the glb nodes' objects, by id.
    pub fn colors(&self) -> &BTreeMap<u32, [u8; 3]> {
        &self.colors
    }

    /// The glb nodes of the scene.
    pub fn nodes(&self) -> usize {
        self.batches.iter().map(|b| b.parts.groups.len()).sum()
    }

    /// The inputs of the scene: those kept and those refused.
    pub fn inputs(&self) -> usize {
        self.batches.iter().map(|b| b.parts.inputs.len()).sum()
    }

    /// The input triangles of the objects kept: what the mesh's objects will count (`Status::triangles`).
    pub fn triangles(&self) -> usize {
        (0..self.len() as u32).map(|o| self.input(o).triangles.len()).sum()
    }

    /// The envelope's warning for a width w in world units (`Envelope`).
    pub fn envelope(&self, w: f64) -> Envelope {
        let open = self.open_sizes.len();
        let small = self.open_sizes.partition_point(|&side| side <= SMALL_WIDTHS * w);
        let suggest = self.open_sizes.get(((open as f64 - 1.0) * SUGGEST_QUANTILE).round() as usize).map(|&side| floor_digit(side / (2.0 * 3f64.sqrt()))).filter(|&s| s > 0.0);
        Envelope { open, small, suggest }
    }

    /// Whether a display position is inside one of the objects at rest (`labels::inside_among`), in the world
    /// coordinates of the scene's mapping: where the AI view's z-buffer camera stands (T1.38c). False without a mapping.
    pub fn inside(&self, at: [f64; 3]) -> bool {
        let Some(map) = &self.map else { return false };
        let s = tetra::grid::S as f64;
        let q = [0, 1, 2].map(|k| at[k] * s / map.scale + map.center[k]);
        let objects = (0..self.len() as u32).map(|o| {
            let input = self.input(o);
            (std::borrow::Cow::Borrowed(input.positions.as_slice()), input.triangles.as_slice())
        });
        crate::labels::inside_among(objects, q)
    }

    /// The scene as the training data names it, a city or the general overlap scene, and whether files were added to
    /// it since (the AI view's line; T3.4e3).
    pub fn source(&self) -> Option<(SceneSource, bool)> {
        let source = match self.load {
            Load::City(city) => SceneSource::City(city),
            Load::Clutter { bodies, concave, seed } => SceneSource::Clutter { bodies, concave, seed },
            Load::Glb { .. } => return None,
        };
        Some((source, self.batches.len() > 1))
    }
}

/// A positive number rounded down to one significant digit (0.0125 is 0.01, 0.37 is 0.3); none without a size.
fn floor_digit(x: f64) -> f64 {
    if !(x > 0.0 && x.is_finite()) {
        return 0.0;
    }
    let unit = 10f64.powf(x.log10().floor());
    let digit = (x / unit).floor().max(1.0);
    // A decimal written as it reads: 0.01 and not 0.010000000000000002.
    format!("{:.12e}", digit * unit).parse().unwrap_or(digit * unit)
}

/// The objects of a load prepared as `World::add_objects` prepares them before it places them (docs/mimari/agsiz-sahne.md
/// "3."): an input that is not well formed is refused alone (`ObjectInput::validate`). With the scene's mapping every
/// object is prepared with it. Without one the mapping is that of every input still in (K14), built again without those
/// preparation rejects until none is; the same mapping gives the same preparation, so it is prepared again only when the
/// mapping changes. A load with nothing kept leaves the scene without a mapping. The error of a refused input names it,
/// as the world's does.
pub fn prepare_load(map: Option<SceneMap>, inputs: &[ObjectInput]) -> (Option<SceneMap>, Vec<Result<Prepared, MeshError>>) {
    let named = |o: &ObjectInput, e: &MeshError| {
        let message = if e.message.starts_with(&format!("{}: ", o.name)) { e.message.clone() } else { format!("{}: {}", o.name, e.message) };
        MeshError::new(e.rule, message)
    };
    let mut results: Vec<Option<Result<Prepared, MeshError>>> = inputs.iter().map(|o| o.validate().err().map(|e| Err(named(o, &e)))).collect();
    if let Some(map) = map {
        for (k, o) in inputs.iter().enumerate() {
            if results[k].is_some() {
                continue;
            }
            let prepared = prepare(&map, o);
            results[k] = Some(match &prepared.report.rejected {
                Some(e) => Err(named(o, e)),
                None => Ok(prepared),
            });
        }
        return (Some(map), results.into_iter().map(|r| r.expect("every input has a result")).collect());
    }
    let mut prepared: Vec<Option<(SceneMap, Prepared)>> = vec![None; inputs.len()];
    loop {
        let kept: Vec<usize> = (0..inputs.len()).filter(|&k| results[k].is_none()).collect();
        let Some(&last) = kept.last() else { break (None, results.into_iter().map(|r| r.expect("every input has a result")).collect()) };
        let points: Vec<[f64; 3]> = kept.iter().flat_map(|&k| inputs[k].positions.iter().copied()).collect();
        let map = match SceneMap::from_points(&points) {
            Ok(map) => map,
            // Only a scene without extent fails as a whole (`sahne-olcegi`): the last input goes.
            Err(e) => {
                results[last] = Some(Err(named(&inputs[last], &e)));
                continue;
            }
        };
        let mut rejected = false;
        for &k in &kept {
            if prepared[k].as_ref().is_none_or(|(m, _)| *m != map) {
                prepared[k] = Some((map, prepare(&map, &inputs[k])));
            }
            if let Some(e) = prepared[k].as_ref().and_then(|(_, p)| p.report.rejected.as_ref()) {
                results[k] = Some(Err(named(&inputs[k], e)));
                rejected = true;
            }
        }
        if !rejected {
            for k in kept {
                results[k] = Some(Ok(prepared[k].take().expect("prepared").1));
            }
            break (Some(map), results.into_iter().map(|r| r.expect("every input has a result")).collect());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tetra::scenes::{ObjectKind, object_scene};
    use tetra::world::World;

    fn boxes(n: usize) -> Vec<ObjectInput> {
        (0..n)
            .map(|k| {
                let mut o = object_scene(ObjectKind::Box, 0, 1).remove(0);
                o.name = format!("box-{k}");
                o.positions.iter_mut().for_each(|p| p[0] += 4.0 * k as f64);
                o
            })
            .collect()
    }

    /// A load prepared without the mesh has the mapping and the surfaces a world gives the same inputs, those its
    /// preparation refuses left out (a malformed one, one without a surface at the edge of the box); an addition is
    /// prepared with that mapping, and one outside the cube is refused as the world refuses it.
    #[test]
    fn a_load_is_prepared_with_the_mapping_of_the_world() {
        let mut inputs = boxes(3);
        let mut bad = inputs[0].clone();
        bad.name = "bad".into();
        bad.triangles.push([0, 1, 99]);
        // A box whose triangles are all dropped, far along x: without it the box of the scene is smaller.
        let mut flat = inputs[0].clone();
        flat.name = "flat".into();
        flat.positions.iter_mut().for_each(|p| *p = [40.0, 0.0, 0.0]);
        inputs.insert(1, bad);
        inputs.push(flat);
        let mut world = World::new(1);
        let results = world.add_objects(inputs.clone());
        let (map, prepared) = prepare_load(None, &inputs);
        assert_eq!(map.as_ref(), world.map());
        let refused: Vec<String> = results.iter().filter_map(|r| r.as_ref().err().map(|e| e.to_string())).collect();
        let ours: Vec<String> = prepared.iter().filter_map(|r| r.as_ref().err().map(|e| e.to_string())).collect();
        assert_eq!(ours, refused);
        let kept: Vec<&Prepared> = prepared.iter().filter_map(|r| r.as_ref().ok()).collect();
        assert_eq!(kept.len(), world.objects().len());
        for (o, p) in kept.iter().enumerate() {
            assert_eq!(p.surface, world.prepared()[o].surface, "object {o}");
            assert_eq!(p.surface.as_deref(), Some(world.representation(o as u32)), "object {o}");
        }
        // An addition: one inside, one outside the cube.
        let mut added = boxes(2);
        added[0].positions.iter_mut().for_each(|p| p[2] += 2.0);
        added[1].positions.iter_mut().for_each(|p| p[2] += 1e6);
        let results = world.add_objects(added.clone());
        let (_, prepared) = prepare_load(map, &added);
        assert!(prepared[0].is_ok() && results[0].is_ok());
        assert_eq!(prepared[0].as_ref().unwrap().surface, world.prepared()[world.objects().len() - 1].surface);
        assert_eq!(prepared[1].as_ref().unwrap_err().to_string(), results[1].as_ref().unwrap_err().to_string());
        assert_eq!(prepared[1].as_ref().unwrap_err().rule, "cerceve-disi");
    }

    /// The envelope's warning holds for more than half of the open objects small; the width suggested is written as it
    /// reads.
    #[test]
    fn the_envelopes_warning_and_its_width() {
        assert_eq!([0.0125, 0.37, 7.0, 12.5, 0.01].map(floor_digit), [0.01, 0.3, 7.0, 10.0, 0.01]);
        assert_eq!(floor_digit(0.0), 0.0);
        assert!(Envelope { open: 3, small: 2, suggest: None }.warns());
        assert!(!Envelope { open: 4, small: 2, suggest: None }.warns() && !Envelope::default().warns());
    }

    /// A scene's ids and groups follow its loads: refused parts have no id, an added file's objects come after.
    #[test]
    fn the_objects_of_the_loads_take_the_ids_in_order() {
        let first = Parts { inputs: boxes(3), ..Parts::default() };
        let (mut bare, taken) = Bare::new(Load::Clutter { bodies: 3, concave: 0, seed: 1 }, Batch { label: "first".into(), parts: first });
        assert_eq!((taken.kept, bare.len(), bare.inputs(), bare.version), (3, 3, 3, 0));
        let mut added = boxes(2);
        added[1].triangles.push([0, 1, 99]);
        let done = bare.add(Batch { label: "added".into(), parts: Parts { inputs: added, ..Parts::default() } });
        assert_eq!((done.kept, done.refused.len(), done.refused[0].0), (1, 1, 1));
        assert_eq!((bare.len(), bare.inputs(), bare.version), (4, 5, 1));
        assert_eq!(bare.names(), ["box-0", "box-1", "box-2", "box-0"]);
        assert_eq!(bare.refused().map(|(name, e)| (name.to_string(), e.rule)).collect::<Vec<_>>(), [("box-1".to_string(), "girdi-indis")]);
        assert_eq!(bare.triangles(), 4 * 12);
        assert_eq!(bare.surfaces().count(), 4);
        assert_eq!(bare.source().map(|s| s.1), Some(true));
    }
}
