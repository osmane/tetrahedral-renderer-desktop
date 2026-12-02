//! Taking objects out of the mesh (T5.3b1; docs/mimari/yerel-guncelleme.md "3. Çıkarma", "11. Doğrulama").

mod common;

use std::collections::BTreeSet;

use common::crossing::{crossing_scenes, touching_pairs, world_of};
use common::placed::holders;
use tetra::audit::{audit_global, errors};
use tetra::mesh::{Mesh, VertexId};
use tetra::ops::Remover;
use tetra::surface::Surface;
use tetra::unplace::{Unplaced, unplace};
use tetra::world::{VertexKey, World};

/// The marked faces (sorted vertex triples) whose facet has an owner outside `removed`.
fn marked_faces(mesh: &Mesh, removed: &[u32]) -> BTreeSet<[VertexId; 3]> {
    let mut faces = BTreeSet::new();
    for t in mesh.active_tets() {
        let r = mesh.tet(t);
        for i in 0..4 {
            let Ok(m) = usize::try_from(r.mark(i)) else { continue };
            if mesh.facets[m].owners.iter().any(|(o, _)| !removed.contains(o)) {
                let mut f = r.face(i);
                f.sort_unstable();
                faces.insert(f);
            }
        }
    }
    faces
}

/// Takes `removed` out of a copy of the world's mesh and checks it: L2 clean, the other objects' marked faces as
/// before, every tet's owner set the objects that stay whose representation holds its centroid (ray parity), no record
/// naming a removed object.
fn take_out(name: &str, world: &World, removed: &[u32]) -> Unplaced {
    let what = format!("{name}, without {removed:?}");
    let mut mesh = world.mesh().clone();
    mesh.check_level = 1;
    let before = marked_faces(&mesh, removed);
    let placements = world.placements();
    let objects: Vec<(u32, &[u32], &[VertexId])> =
        removed.iter().map(|&o| (o, &placements[o as usize].facets[..], &placements[o as usize].vertices[..])).collect();
    let scene: BTreeSet<VertexId> = (0..world.scene_len() as u32).filter_map(|i| world.vertex_by_key(VertexKey::ScenePoint(i))).collect();
    let out = unplace(&mut mesh, &mut Remover::new(world.seed()), &objects, &|v| scene.contains(&v)).unwrap_or_else(|e| panic!("{what}: {e}"));
    let audit = audit_global(&mesh);
    assert!(errors(&audit).is_empty(), "{what}: {:?}", errors(&audit));
    assert!(before == marked_faces(&mesh, &[]), "{what}: the marked faces of the other objects changed");
    for (f, facet) in mesh.facets.iter().enumerate() {
        assert!(facet.owners.iter().all(|(o, _)| !removed.contains(o)), "{what}: facet {f} still names a removed object");
    }
    for v in 0..mesh.vertices.len() as VertexId {
        assert!(mesh.vertex_objects(v).iter().all(|o| !removed.contains(o)), "{what}: vertex {v} still names a removed object");
    }
    let stay: Vec<u32> = (0..world.objects().len() as u32).filter(|o| !removed.contains(o)).collect();
    let surfaces: Vec<&Surface> = stay.iter().map(|&o| world.representation(o)).collect();
    for t in mesh.active_tets() {
        let v = mesh.tet(t).vertices().map(|k| *mesh.position(k));
        let p = [0, 1, 2].map(|k| v.iter().map(|q| q[k]).sum::<i64>());
        let held = holders(&p, &surfaces).unwrap_or_else(|| panic!("{what}: no clean axis from tet {t}"));
        let expected: Vec<u32> = held.iter().map(|&k| stay[k as usize]).collect();
        assert_eq!(mesh.owner_sets[mesh.tet(t).owner() as usize], expected, "{what}: owners of tet {t}");
    }
    println!(
        "{what}: {} tets out, {} vertices removed ({} by flips, {} by a cone), {} kept, {} residuals",
        out.tets,
        out.by_fill + out.by_flips + out.by_cone,
        out.by_flips,
        out.by_cone,
        out.kept.len(),
        out.residuals.len()
    );
    out
}

fn every_removal(name: &str, world: &World) -> usize {
    let n = world.objects().len() as u32;
    let mut residuals = 0;
    for o in 0..n {
        residuals += take_out(name, world, &[o]).residuals.len();
    }
    let all: Vec<u32> = (0..n).collect();
    let out = take_out(name, world, &all);
    assert!(out.kept.is_empty(), "{name}: vertices kept with every object out: {:?}", out.kept);
    residuals + out.residuals.len()
}

#[test]
fn crossing_and_nested_objects_leave_cleanly() {
    let mut residuals = 0;
    for (name, objects) in crossing_scenes() {
        residuals += every_removal(&name, &world_of(&objects, 300, 91));
    }
    println!("residuals over the crossing scenes: {residuals}");
}

#[test]
fn touching_objects_leave_cleanly() {
    let mut residuals = 0;
    for (name, objects) in touching_pairs().into_iter().step_by(7) {
        residuals += every_removal(&name, &world_of(&objects, 300, 92));
    }
    println!("residuals over the touching pairs: {residuals}");
}
