//! Vertex removal, free lists and the undo journal (T5.3a; docs/mimari/yerel-guncelleme.md "4. Köşe silme", "7. Geri
//! alma ve son çare", "11. Doğrulama").

mod common;

use std::collections::BTreeSet;
use std::time::Instant;

use tetra::audit::{audit_global, errors};
use tetra::grid::Point;
use tetra::mesh::{Mesh, VertexId, VertexKind};
use tetra::ops::{Inserter, Removal, Remover, brio_order, flip23, free_vertex_problem, remove_edge};
use tetra::recover::place_object;
use tetra::rng::Rng;
use tetra::scenes::{ObjectKind, object_scene, random_flips};
use tetra::surface::prepare_scene;
use tetra::walk::vertex_star;

fn delaunay(points: &[Point], seed: u64) -> Mesh {
    let mut mesh = Mesh::new_cube(seed);
    mesh.check_level = 1;
    Inserter::new(seed).insert_points(&mut mesh, &brio_order(points, seed), 0).unwrap();
    mesh
}

/// The tets as sorted position quadruples: the shape of the mesh without vertex ids.
fn tets_by_position(mesh: &Mesh) -> Vec<[Point; 4]> {
    let mut set: Vec<[Point; 4]> = mesh
        .active_tets()
        .map(|t| {
            let mut p = mesh.tet(t).vertices().map(|v| *mesh.position(v));
            p.sort_unstable();
            p
        })
        .collect();
    set.sort_unstable();
    set
}

/// How the removals went: by the fill, by flips (with the number of flips), by the cone (without a flip: `cone_at_once`),
/// and the failures with their messages; `stalled` of them stopped because no edge could be removed.
#[derive(Default, Debug)]
struct Tally {
    fill: u32,
    flipped: u32,
    flips: u32,
    cone: u32,
    cone_at_once: u32,
    failed: Vec<String>,
    stalled: u32,
}

impl Tally {
    fn line(&self) -> String {
        let n = self.fill + self.flipped + self.cone + self.failed.len() as u32;
        format!(
            "{n} removals: fill {}, flips {} ({} flips), cone {} ({} without a flip), residual {} ({} stalled; {:.2}% removed)",
            self.fill,
            self.flipped,
            self.flips,
            self.cone,
            self.cone_at_once,
            self.failed.len(),
            self.stalled,
            100.0 * (self.fill + self.flipped + self.cone) as f64 / n as f64
        )
    }
}

/// Up to `count` free vertices in a seeded random order.
fn free_vertices(mesh: &Mesh, count: usize, seed: u64) -> Vec<VertexId> {
    let mut free: Vec<VertexId> = (0..mesh.vertices.len() as VertexId)
        .filter(|&v| !mesh.vertices[v as usize].is_free() && free_vertex_problem(mesh, v, &vertex_star(mesh, v)).is_none())
        .collect();
    Rng::new(seed).shuffle(&mut free);
    free.truncate(count);
    free
}

/// Removes the vertices in order. A stalled failure is tried again at once: the same star fails the same way and
/// changes nothing (what `unplace` relies on when it does not try it again, T6.25b).
fn remove_all(mesh: &mut Mesh, vertices: &[VertexId], seed: u64) -> Tally {
    let mut remover = Remover::new(seed);
    let mut tally = Tally::default();
    for &v in vertices {
        match remover.remove(mesh, v) {
            Ok(Removal::Fill) => tally.fill += 1,
            Ok(Removal::Flips(k)) => {
                tally.flipped += 1;
                tally.flips += k;
            }
            Ok(Removal::Cone(k)) => {
                tally.cone += 1;
                tally.cone_at_once += u32::from(k == 0);
                tally.flips += k;
            }
            Err(e) => {
                assert_eq!(e.rule, "silme-basarisiz", "vertex {v}: {e}");
                if remover.stalled() {
                    tally.stalled += 1;
                    let (digest, link) = (mesh.digest(), remover.link_key(mesh, v));
                    let again = remover.remove(mesh, v);
                    let failed_at_once = again.as_ref().is_err_and(|a| a.rule == "silme-basarisiz" && a.message.ends_with("after 0 flips"));
                    assert!(failed_at_once && remover.stalled(), "vertex {v}: {e}, then {again:?}");
                    assert!(mesh.digest() == digest && remover.link_key(mesh, v) == link, "vertex {v}: the stalled retry changed the mesh");
                }
                tally.failed.push(e.to_string());
            }
        }
    }
    tally
}

fn assert_clean(mesh: &Mesh, what: &str) {
    let audit = audit_global(mesh);
    assert!(errors(&audit).is_empty(), "{what}: {:?}", errors(&audit));
}

/// L2 clean but for `kisitli-delaunay`: random flips leave a mesh without constraints that is not Delaunay.
fn assert_clean_but_delaunay(mesh: &Mesh, what: &str) {
    let rules: BTreeSet<&str> = errors(&audit_global(mesh)).iter().map(|v| v.rule).filter(|&r| r != "kisitli-delaunay").collect();
    assert!(rules.is_empty(), "{what}: {rules:?}");
}

#[test]
fn removals_from_a_delaunay_mesh_give_the_delaunay_mesh_of_the_rest() {
    let points = common::random_points(10_000, 41);
    let mut mesh = delaunay(&points, 41);
    let chosen = free_vertices(&mesh, 1_000, 42);
    assert_eq!(chosen.len(), 1_000);
    let tally = remove_all(&mut mesh, &chosen, 43);
    println!("Delaunay mesh, 10^4 points: {}", tally.line());
    for f in &tally.failed {
        println!("  {f}");
    }
    assert_clean(&mesh, "after the removals");
    assert!(tally.failed.len() <= 1, "removal rate below 99.9%: {}", tally.line());
    assert_eq!(mesh.free_vertices.len(), 1_000 - tally.failed.len());
    if tally.failed.is_empty() {
        let gone: BTreeSet<Point> = chosen.iter().map(|&v| points_of(&points, &mesh, v)).collect();
        let rest: Vec<Point> = points.iter().copied().filter(|p| !gone.contains(p)).collect();
        assert_eq!(tets_by_position(&mesh), tets_by_position(&delaunay(&rest, 41)), "not the Delaunay mesh of the remaining points");
    }
}

/// The input point of vertex v (removed now): vertices 8.. were inserted in the BRIO order of `points`.
fn points_of(points: &[Point], _mesh: &Mesh, v: VertexId) -> Point {
    brio_order(points, 41)[v as usize - 8]
}

#[test]
fn removals_after_a_flip_storm() {
    let mut mesh = delaunay(&common::random_points(10_000, 51), 51);
    let flipped = random_flips(&mut mesh, &mut Rng::new(52), 10_000).unwrap();
    assert_eq!(flipped, 10_000);
    let chosen = free_vertices(&mesh, 1_000, 53);
    let tally = remove_all(&mut mesh, &chosen, 54);
    println!("after 10^4 random flips: {}", tally.line());
    for f in &tally.failed {
        println!("  {f}");
    }
    assert_clean_but_delaunay(&mesh, "after the removals");
    // T6.25b: the residuals are stalled ones (no edge left to remove), and a stalled retry changes nothing.
    assert!(tally.stalled > 0 && tally.stalled as usize == tally.failed.len(), "{}", tally.line());
}

/// The marked faces (sorted vertex triple and mark) and the segment records: what removals must not change.
fn constraints(mesh: &Mesh) -> (BTreeSet<([VertexId; 3], i32)>, String) {
    let mut faces = BTreeSet::new();
    for t in mesh.active_tets() {
        let r = mesh.tet(t);
        for i in 0..4 {
            if r.mark(i) >= 0 {
                let mut f = r.face(i);
                f.sort_unstable();
                faces.insert((f, r.mark(i)));
            }
        }
    }
    (faces, format!("{:?}", mesh.segments))
}

#[test]
fn removals_of_the_free_vertices_of_a_scene_with_objects() {
    let objects = object_scene(ObjectKind::NearPair, 0, 61);
    let (mut mesh, _, _) = common::scene(&objects, &common::random_points(2_000, 62), 61);
    mesh.check_level = 1;
    let before = constraints(&mesh);
    let chosen = free_vertices(&mesh, 1_000, 63);
    let tally = remove_all(&mut mesh, &chosen, 64);
    println!("objects and 2,000 scene points, {} free vertices chosen: {}", chosen.len(), tally.line());
    assert!(chosen.len() >= 1_000, "{} free vertices", chosen.len());
    assert_clean(&mesh, "after the removals");
    assert!(before == constraints(&mesh), "the marked faces or the segments changed");
}

/// One random operation of the undo test: an insertion, a flip, an edge removal or a vertex removal.
fn random_op(mesh: &mut Mesh, rng: &mut Rng, ins: &mut Inserter, remover: &mut Remover) {
    match rng.below(4) {
        0 => {
            let p = common::random_points(1, rng.next_u64())[0];
            let _ = ins.insert_point(mesh, p, None, VertexKind::VolumeSteiner.flags(), -1, tetra::mesh::reason::SKELETON);
        }
        1 => {
            let t = mesh.active_tets().nth(rng.below(mesh.tet_count() as u64) as usize).unwrap();
            let _ = flip23(mesh, t, rng.below(4) as usize);
        }
        2 => {
            let t = mesh.active_tets().nth(rng.below(mesh.tet_count() as u64) as usize).unwrap();
            let v = mesh.tet(t).vertices();
            let _ = remove_edge(mesh, t, v[0], v[1 + rng.below(3) as usize]);
        }
        _ => {
            let t = mesh.active_tets().nth(rng.below(mesh.tet_count() as u64) as usize).unwrap();
            let v = mesh.tet(t).vertex(rng.below(4) as usize);
            let _ = remover.remove(mesh, v);
        }
    }
}

#[test]
fn the_journal_undoes_operation_sequences_bit_for_bit() {
    // Two objects apart: the second is placed inside the journal.
    let objects = object_scene(ObjectKind::NearPair, 0, 71);
    assert_eq!(objects.len(), 2);
    let (_, prepared) = prepare_scene(&objects).unwrap();
    let surfaces: Vec<_> = prepared.into_iter().map(|p| p.surface.unwrap()).collect();
    let mut rng = Rng::new(72);
    let mut ins = Inserter::new(72);
    let mut remover = Remover::new(72);
    let mut mesh = delaunay(&common::random_points(300, 73), 73);
    place_object(&mut mesh, &mut ins, 0, &surfaces[0]).unwrap();
    for round in 0..3 {
        let before = mesh.clone();
        mesh.journal_begin();
        let mut ops = 0;
        while ops < 1_000 {
            if ops == 500 && round == 1 {
                // Registers, marks and fills: the constraint records, the marks and the owner sets.
                place_object(&mut mesh, &mut ins, 1, &surfaces[1]).unwrap();
            }
            random_op(&mut mesh, &mut rng, &mut ins, &mut remover);
            ops += 1;
        }
        let changed = mesh.clone();
        assert_ne!(changed.digest(), before.digest());
        assert_clean_but_delaunay(&mesh, "before the undo");
        mesh.journal_undo();
        assert_eq!(mesh.digest(), before.digest(), "round {round}");
        assert!(mesh == before, "round {round}: the records differ after the undo");
        // Kept this time: the next round starts from the changed mesh.
        mesh = changed;
        mesh.journal_end();
    }
    println!("{} free vertex slots, {} free tet slots at the end", mesh.free_vertices.len(), mesh.free.len());
}

#[test]
#[ignore = "release timing; run with --release --ignored --nocapture"]
fn removal_time() {
    let mut mesh = delaunay(&common::random_points(16_000, 81), 81);
    mesh.check_level = 0;
    let tets = mesh.tet_count();
    let chosen = free_vertices(&mesh, 4_000, 82);
    let mut remover = Remover::new(83);
    let start = Instant::now();
    let mut tally = Tally::default();
    for &v in &chosen {
        match remover.remove(&mut mesh, v) {
            Ok(Removal::Fill) => tally.fill += 1,
            Ok(Removal::Flips(k)) => {
                tally.flipped += 1;
                tally.flips += k;
            }
            Ok(Removal::Cone(k)) => {
                tally.cone += 1;
                tally.flips += k;
            }
            Err(e) => tally.failed.push(e.to_string()),
        }
    }
    let us = start.elapsed().as_secs_f64() * 1e6 / chosen.len() as f64;
    println!("{tets} tets: {}; {us:.2} us per removal", tally.line());
    let mut storm = delaunay(&common::random_points(16_000, 84), 84);
    storm.check_level = 0;
    random_flips(&mut storm, &mut Rng::new(85), 16_000).unwrap();
    let chosen = free_vertices(&storm, 4_000, 86);
    let start = Instant::now();
    let tally = remove_all(&mut storm, &chosen, 87);
    let us = start.elapsed().as_secs_f64() * 1e6 / chosen.len() as f64;
    println!("after random flips: {}; {us:.2} us per removal", tally.line());
}
