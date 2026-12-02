//! Object placement: vertices and constraint segments (T3.2; docs/test-ve-dogrulama.md "Yüzey", docs/mimari/
//! yuzey-yerlestirme.md "2. Kısıt kenarları"). Every accepted object scene of T3.1 is placed; afterwards every
//! (sub)segment is a protected mesh edge, the facet triangulations still cover their regions, every facet is marked,
//! and L2 has no error (`kisitli-delaunay` is a warning once there are constraints, K6). Facets, marks and owners are
//! checked further in `facets.rs`. Statistics are printed (run with --nocapture).

mod common;

use std::sync::Arc;
use std::time::Instant;

use common::{SEED, line, place_all};
use tetra::audit::{audit_global, errors};
use tetra::grid::{Q, S};
use tetra::mesh::{Mesh, VertexKind, reason};
use tetra::ops::{Inserter, brio_order};
use tetra::predicates::{PlaneFrame, triangle_normal};
use tetra::recover::{Placement, PlacementStats, place_object};
use tetra::rng::Rng;
use tetra::scenes::{ObjectKind, object_scene};
use tetra::surface::{ObjectInput, Surface, prepare_scene};
use tetra::walk::find_edge;

/// Every segment is a protected edge with a recovery step, the facets keep their regions (doubled area along the
/// dominant axis, vertices on the plane), and L2 has no error.
fn check_placed(mesh: &Mesh, surfaces: &[Surface], placements: &[Placement], what: &str) {
    let failures: Vec<String> = errors(&audit_global(mesh)).iter().map(|v| v.text()).collect();
    assert!(failures.is_empty(), "{what}: {failures:#?}");
    let total: usize = surfaces.iter().map(|s| s.segments.len()).sum::<usize>();
    let split: u32 = placements.iter().map(|p| p.stats.edge_steiner).sum();
    assert_eq!(mesh.segments.len(), total + split as usize, "{what}: each split adds one subsegment");
    for (&(a, b), s) in &mesh.segments {
        assert!(s.protected && s.recovery.is_some(), "{what}: segment {} ({a}, {b}) is not placed", s.id);
        assert!(find_edge(mesh, a, b).is_some());
    }
    for (surface, placement) in surfaces.iter().zip(placements) {
        for (k, f) in surface.facets.iter().enumerate() {
            let facet = &mesh.facets[placement.facets[k] as usize];
            assert!(facet.marked, "{what}: facet {k} is not marked");
            let frame = PlaneFrame::from_normal(f.normal).unwrap();
            let area = |tris: &mut dyn Iterator<Item = [tetra::grid::Point; 3]>| -> i128 {
                tris.map(|p| triangle_normal(&p[0], &p[1], &p[2])[frame.dropped_axis()]).sum()
            };
            let region = area(&mut f.triangles.iter().map(|&t| surface.triangles[t as usize].map(|v| surface.vertices[v as usize])));
            let now = area(&mut facet.triangles.iter().map(|t| t.map(|v| *mesh.position(v))));
            assert_eq!(region, now, "{what}: facet {k} changed its region");
            for &v in facet.triangles.iter().flatten() {
                let p = mesh.position(v);
                assert_eq!((0..3).map(|i| f.normal[i] * p[i] as i128).sum::<i128>(), f.offset);
            }
        }
    }
}

fn sum(placements: &[Placement]) -> PlacementStats {
    let mut t = PlacementStats::default();
    for p in placements {
        let s = &p.stats;
        t.vertices += s.vertices;
        t.segments += s.segments;
        t.natural += s.natural;
        t.later += s.later;
        t.by_flip += s.by_flip;
        t.by_flips += s.by_flips;
        t.split += s.split;
        t.edge_steiner += s.edge_steiner;
    }
    t
}

#[test]
fn a_refused_placement_goes_back_without_a_copy_inside_and_outside_a_journal() {
    // T6.2a: the placement rolls back by the undo journal (K9). The same box placed twice is refused the second time
    // (`kisit-cakismasi`): alone it leaves the mesh as before it; inside a running journal it goes back to its mark
    // and the journal still takes everything back.
    let objects = object_scene(ObjectKind::Box, 0, 1);
    let (_, prepared) = prepare_scene(&objects).unwrap();
    let surface = prepared[0].surface.as_ref().unwrap();
    let cube = Mesh::new_cube(SEED);
    let mut mesh = cube.clone();
    let mut ins = Inserter::new(SEED);
    place_object(&mut mesh, &mut ins, 0, surface).unwrap();
    let placed = mesh.clone();
    assert_eq!(place_object(&mut mesh, &mut ins, 1, surface).unwrap_err().rule, "kisit-cakismasi");
    assert!(mesh == placed && mesh.journal.is_none(), "alone: as before the placement");
    let mut mesh = cube.clone();
    mesh.journal_begin();
    place_object(&mut mesh, &mut ins, 0, surface).unwrap();
    let digest = mesh.digest();
    assert_eq!(place_object(&mut mesh, &mut ins, 1, surface).unwrap_err().rule, "kisit-cakismasi");
    assert_eq!(mesh.digest(), digest, "inside a journal: back at the mark");
    assert!(mesh.journal.is_some(), "the caller's journal goes on");
    mesh.journal_undo();
    assert!(mesh == cube, "the caller's journal takes the first placement back too");
    assert!(errors(&audit_global(&placed)).is_empty());
}

#[test]
fn every_accepted_object_scene_places_its_segments() {
    let scenes = [
        (ObjectKind::Icosphere, 0),
        (ObjectKind::RandomConvex, 0),
        (ObjectKind::Box, 0),
        (ObjectKind::CylinderCentredCap, 0),
        (ObjectKind::CylinderFanCap, 0),
        (ObjectKind::Schonhardt, 0),
        (ObjectKind::Slab, 0),
        (ObjectKind::Needle, 0),
        (ObjectKind::NearPair, 200),
        (ObjectKind::NearPair, 20),
        (ObjectKind::NearPair, 5),
        (ObjectKind::InwardBox, 0),
    ];
    for (kind, param) in scenes {
        let objects = object_scene(kind, param, SEED);
        let (mesh, surfaces, placements) = place_all(&objects, 0, SEED);
        check_placed(&mesh, &surfaces, &placements, kind.name());
        for p in &placements {
            assert!(!p.stats.steiner_warning(), "{}: {}", kind.name(), line(&p.stats));
        }
    }
}

#[test]
fn most_missing_edges_of_a_random_convex_hull_come_by_one_flip() {
    // The pre-experiment found 71-83 % of the missing edges recoverable by one 2-3 flip.
    let mut total = PlacementStats::default();
    for (n, seed) in [(200, 1), (200, 2), (200, 3), (500, 4), (1000, 5)] {
        let objects = object_scene(ObjectKind::RandomConvex, n, seed);
        let (mesh, surfaces, placements) = place_all(&objects, 0, seed);
        check_placed(&mesh, &surfaces, &placements, "random convex");
        let s = sum(&placements);
        total.segments += s.segments;
        total.natural += s.natural;
        total.later += s.later;
        total.by_flip += s.by_flip;
        total.by_flips += s.by_flips;
        total.split += s.split;
    }
    let missing = total.segments - total.natural;
    println!(
        "random convex: {} segments, {missing} missing after the vertex step: R1 {} ({:.0} %), R2 {}, split {}, later {}",
        total.segments,
        total.by_flip,
        100.0 * total.by_flip as f64 / missing as f64,
        total.by_flips,
        total.split,
        total.later
    );
    assert!(missing > 0);
    assert!(2 * total.by_flip > missing, "most missing edges come by R1");
}

#[test]
fn recovery_after_skeleton_points_uses_flips_and_splits() {
    // Not the production order (K11): 3,000 points first make many segments missing, which exercises R2 and R3.
    let mut total = PlacementStats::default();
    for seed in [1, 2] {
        let objects = object_scene(ObjectKind::RandomConvex, 200, seed);
        let (mesh, surfaces, placements) = place_all(&objects, 3000, seed);
        check_placed(&mesh, &surfaces, &placements, "random convex after a skeleton");
        let s = sum(&placements);
        total.by_flips += s.by_flips;
        total.split += s.split;
        total.edge_steiner += s.edge_steiner;
    }
    println!("after a skeleton: R2 {}, split {}, edge Steiner points {}", total.by_flips, total.split, total.edge_steiner);
    assert!(total.by_flips + total.split > 0, "the skeleton leaves segments that one flip cannot bring");
}

#[test]
fn placed_segments_survive_ten_thousand_volume_points() {
    let mut objects = object_scene(ObjectKind::NearPair, 5, SEED);
    objects.extend(object_scene(ObjectKind::RandomConvex, 300, SEED).into_iter().map(|mut o| {
        // Moved beside the pair so that the scene holds both.
        o.positions.iter_mut().for_each(|p| p[1] += 3.0);
        o
    }));
    let (mut mesh, surfaces, placements) = place_all(&objects, 0, SEED);
    check_placed(&mesh, &surfaces, &placements, "before the points");
    let segments_before = mesh.segments.clone();
    let mut rng = Rng::new(SEED);
    let points: Vec<_> = (0..10_000).map(|_| [0; 3].map(|_| Q * rng.range(1, S / Q - 1))).collect();
    let mut ins = Inserter::new(SEED);
    let mut refused = 0;
    let start = Instant::now();
    for p in brio_order(&points, SEED) {
        match ins.insert_point(&mut mesh, p, None, VertexKind::VolumeSteiner.flags(), -1, reason::SKELETON) {
            Ok(_) => {}
            Err(e) if e.rule == "kisit-ustu" || e.rule == "ayni-konum" => refused += 1,
            Err(e) => panic!("{e}"),
        }
    }
    println!("10^4 volume points in {:.0} ms, {refused} refused on constraints or vertices", start.elapsed().as_secs_f64() * 1e3);
    assert_eq!(mesh.segments, segments_before, "volume points do not touch segment records");
    check_placed(&mesh, &surfaces, &placements, "after the points");
}

#[test]
fn placement_is_deterministic() {
    for kind in [ObjectKind::RandomConvex, ObjectKind::NearPair, ObjectKind::Schonhardt] {
        let objects = object_scene(kind, 0, SEED);
        let digest = |skeleton| place_all(&objects, skeleton, SEED).0.digest();
        assert_eq!(digest(0), digest(0), "{kind:?}");
        assert_eq!(digest(500), digest(500), "{kind:?} after a skeleton");
    }
}

/// A box with the given half sizes centred at `at`, as `object_scene(Box)` writes it.
fn moved_box(half: [f64; 3], at: [f64; 3]) -> ObjectInput {
    let mut o = object_scene(ObjectKind::Box, 0, SEED).pop().unwrap();
    let base = [1.5, 1.0, 2.0];
    o.positions.iter_mut().for_each(|p| *p = [0, 1, 2].map(|i| p[i] / base[i] * half[i] + at[i]));
    o
}

#[test]
fn touching_and_crossing_objects_are_refused_and_the_mesh_restored() {
    // Without a representation (`place_object`) an object that touches or crosses a placed one is refused (K5); the
    // world places such objects through their representations (T5.2b, T5.10). Crossing: the top edges of a 3 x 2 x 4
    // box and of the same box turned by 90 degrees cross at interior points. Touching: the second box shares the side
    // x = -1.5 or x = 1.5 of the first one.
    for (second, rule) in [
        (moved_box([1.0, 1.5, 2.0], [0.0; 3]), "kisit-cakismasi"),
        (moved_box([0.75, 1.0, 2.0], [-0.75 - 1.5, 0.0, 0.0]), "kisit-cakismasi"),
        (moved_box([1.5, 1.0, 2.0], [-3.0, 0.0, 0.0]), "kisit-cakismasi"),
        (moved_box([0.75, 1.0, 2.0], [0.75 + 1.5, 0.0, 0.0]), "kisit-cakismasi"),
        (moved_box([1.5, 1.0, 2.0], [3.0, 0.0, 0.0]), "kisit-cakismasi"),
    ] {
        let objects = vec![moved_box([1.5, 1.0, 2.0], [0.0; 3]), second];
        let (_, prepared) = prepare_scene(&objects).unwrap();
        let surfaces: Vec<Surface> = prepared.into_iter().map(|p| Arc::unwrap_or_clone(p.surface.unwrap())).collect();
        let mut mesh = Mesh::new_cube(SEED);
        let mut ins = Inserter::new(SEED);
        place_object(&mut mesh, &mut ins, 0, &surfaces[0]).unwrap();
        let before = mesh.clone();
        let e = place_object(&mut mesh, &mut ins, 1, &surfaces[1]).unwrap_err();
        assert_eq!(e.rule, rule, "{e}");
        assert_eq!(mesh, before, "the mesh is back to its state before the refused object");
    }
}

#[test]
fn an_edge_steiner_point_splits_a_protected_segment_and_its_marked_faces() {
    let tetrahedron = ObjectInput {
        name: "tetrahedron".into(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.2, 1.0, 0.0], [0.3, 0.4, 1.0]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
    };
    let (mut mesh, surfaces, placements) = place_all(std::slice::from_ref(&tetrahedron), 0, SEED);
    check_placed(&mesh, &surfaces, &placements, "tetrahedron");
    assert_eq!((placements[0].stats.natural, mesh.segments.len()), (6, 6));
    // Placement marked the four triangles and filled the one tet inside.
    assert_eq!((placements[0].stats.facets_natural, placements[0].stats.inside_tets), (4, 1));
    let clean = |mesh: &Mesh, what: &str| {
        let failures: Vec<String> = errors(&audit_global(mesh)).iter().map(|v| v.text()).collect();
        assert!(failures.is_empty(), "{what}: {failures:#?}");
    };
    clean(&mesh, "marked");
    let marked = |mesh: &Mesh| mesh.active_tets().map(|t| (0..4).filter(|&i| mesh.tet(t).mark(i) >= 0).count()).sum::<usize>() / 2;
    assert_eq!(marked(&mesh), 4);

    // Split every segment once, then the first subsegment again: each split cuts the two marked faces on it in two.
    let mut ins = Inserter::new(SEED);
    let keys: Vec<_> = mesh.segments.keys().copied().collect();
    for (k, &(a, b)) in keys.iter().enumerate() {
        let (m, summary) = ins.split_segment(&mut mesh, a, b, reason::FACET_RECOVERY).unwrap();
        assert_eq!(mesh.log.last().unwrap().kind.name(), "constraint-insert");
        assert!(summary.removed.len() >= 3, "the cavity holds the whole ring");
        clean(&mesh, &format!("split {k}"));
        assert_eq!(marked(&mesh), 4 + 2 * (k + 1));
        assert!(!mesh.segments.contains_key(&(a, b)));
        for (x, y) in [(a, m), (m, b)] {
            let s = &mesh.segments[&(x.min(y), x.max(y))];
            assert!(s.protected && s.depth == 1 && s.parent >= 0);
        }
        assert_eq!(mesh.vertices[m as usize].flags(), VertexKind::EdgeSteiner.flags());
        assert_eq!(mesh.vertices[m as usize].source_index(), reason::FACET_RECOVERY);
    }
    let (&(a, b), _) = mesh.segments.iter().next().unwrap();
    ins.split_segment(&mut mesh, a, b, reason::FACET_RECOVERY).unwrap();
    clean(&mesh, "second split");
    assert_eq!(mesh.segments.values().map(|s| s.depth).max(), Some(2));

    // Volume points keep the marks, the owners and the segments.
    let before = (mesh.segments.clone(), mesh.facets.clone(), marked(&mesh));
    let mut rng = Rng::new(3);
    for _ in 0..2000 {
        let p = [0; 3].map(|_| Q * rng.range(1, S / Q - 1));
        match ins.insert_point(&mut mesh, p, None, VertexKind::VolumeSteiner.flags(), -1, reason::SKELETON) {
            Ok(_) | Err(tetra::error::MeshError { rule: "kisit-ustu" | "ayni-konum", .. }) => {}
            Err(e) => panic!("{e}"),
        }
    }
    clean(&mesh, "after volume points");
    assert_eq!((mesh.segments.clone(), mesh.facets.clone(), marked(&mesh)), before);
}

#[test]
fn split_depth_and_unknown_segments_are_refused() {
    let (mut mesh, _, _) = place_all(&object_scene(ObjectKind::Box, 0, SEED), 0, SEED);
    let mut ins = Inserter::new(SEED);
    let before = mesh.clone();
    assert_eq!(ins.split_segment(&mut mesh, 0, 1, reason::EDGE_RECOVERY).unwrap_err().rule, "kisit-yok");
    assert_eq!(mesh, before);
    // Halve one end of a segment 16 times: the 17th split is past D_EN_ÇOK.
    let (&(mut a, b), _) = mesh.segments.iter().next().unwrap();
    for depth in 1..=16 {
        let (m, _) = ins.split_segment(&mut mesh, a, b, reason::EDGE_RECOVERY).unwrap();
        assert_eq!(mesh.segments[&(m.min(b), m.max(b))].depth, depth);
        a = m;
    }
    let before = mesh.clone();
    assert_eq!(ins.split_segment(&mut mesh, a, b, reason::EDGE_RECOVERY).unwrap_err().rule, "ek-nokta-butcesi");
    assert_eq!(mesh, before);
    assert!(errors(&audit_global(&mesh)).is_empty());
}

#[test]
#[ignore = "large objects; run in release with --ignored --nocapture"]
fn large_objects_in_release() {
    for (kind, param) in [(ObjectKind::RandomConvex, 5000), (ObjectKind::Icosphere, 4), (ObjectKind::CylinderFanCap, 1000)] {
        let objects = object_scene(kind, param, SEED);
        let start = Instant::now();
        let (mesh, surfaces, placements) = place_all(&objects, 0, SEED);
        println!("{} ({param}): {} tets, placed in {:.0} ms", kind.name(), mesh.tet_count(), start.elapsed().as_secs_f64() * 1e3);
        check_placed(&mesh, &surfaces, &placements, kind.name());
    }
}

#[test]
fn splits_go_below_the_grid_when_the_depth_is_unbounded() {
    // T5.17 (docs/mimari/sayisal-model.md "Derin noktalar", K56): with the depth unbounded a split has its midpoint
    // where the grid has none, a deep vertex. One end of a segment of a tetrahedron is halved 90 times: every split is
    // one operation with L1 after it (debug builds), the subsegments stay protected edges, the marked faces stay in
    // their facets and L2 has no error at any depth. The splits past the grid's sixteen levels are deep and each is
    // one bit deeper than the one before. Volume points then go in around them, the journal takes everything back to
    // the digest before, and taking the object out removes every deep vertex.
    let tetrahedron = ObjectInput {
        name: "tetrahedron".into(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.2, 1.0, 0.0], [0.3, 0.4, 1.0]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
    };
    let (mut mesh, _, placements) = place_all(std::slice::from_ref(&tetrahedron), 0, SEED);
    let clean = |mesh: &Mesh, what: &str| {
        let failures: Vec<String> = errors(&audit_global(mesh)).iter().map(|v| v.text()).collect();
        assert!(failures.is_empty(), "{what}: {failures:#?}");
    };
    let mut ins = Inserter::new(SEED);
    let (&(mut a, b), _) = mesh.segments.iter().next().unwrap();
    for _ in 0..16 {
        a = ins.split_segment(&mut mesh, a, b, reason::EDGE_RECOVERY).unwrap().0;
    }
    assert_eq!(ins.split_segment(&mut mesh, a, b, reason::EDGE_RECOVERY).unwrap_err().rule, "ek-nokta-butcesi");
    assert!(mesh.deep.is_empty());
    clean(&mesh, "sixteen levels");
    let (digest, before) = (mesh.digest(), mesh.clone());

    mesh.journal_begin();
    ins.set_unbounded_depth(true);
    let mut exponent = 0;
    for depth in 17..=90u32 {
        let m = ins.split_segment(&mut mesh, a, b, reason::EDGE_RECOVERY).unwrap_or_else(|e| panic!("depth {depth}: {e}")).0;
        assert_eq!(mesh.segments[&(m.min(b), m.max(b))].depth, depth);
        assert!(mesh.segments[&(a.min(m), a.max(m))].protected && find_edge(&mesh, m, b).is_some() && find_edge(&mesh, a, m).is_some());
        let at = mesh.pos(m);
        assert_eq!(at.exponent(), if exponent == 0 { at.exponent() } else { exponent + 1 }, "depth {depth}: one bit deeper");
        exponent = at.exponent();
        assert_eq!(mesh.is_deep(m), exponent > 0);
        if exponent > 0 {
            assert_eq!(at.depth(), 16 + exponent);
            assert!(tetra::predicates::deep::strictly_between(mesh.pos(a), at, mesh.pos(b)), "depth {depth}: the midpoint is on its subsegment");
        }
        if depth % 10 == 0 {
            clean(&mesh, &format!("depth {depth}"));
        }
        a = m;
    }
    assert!(exponent >= 60, "the splits went {exponent} bits below the grid");
    assert_eq!(mesh.deep.len() as u32, exponent, "each deep split made one deep vertex");
    clean(&mesh, "ninety levels");
    // Another segment at the same vertex: its midpoints are grid points again, next to the deep ones.
    let other = mesh.segments.keys().copied().find(|&(x, y)| (x == b || y == b) && x != a && y != a).unwrap();
    ins.split_segment(&mut mesh, other.0, other.1, reason::EDGE_RECOVERY).unwrap();
    // Volume points around the deep vertices: cavities and walks through tets with deep corners.
    let near = mesh.near(a);
    let mut rng = Rng::new(5);
    let mut inserted = 0;
    for _ in 0..600 {
        let p = [0, 1, 2].map(|k| (near[k] + rng.range(-40, 40) * Q / 8).clamp(Q, S - Q));
        match ins.insert_point(&mut mesh, p, None, VertexKind::VolumeSteiner.flags(), -1, reason::SKELETON) {
            Ok(_) => inserted += 1,
            Err(tetra::error::MeshError { rule: "kisit-ustu" | "ayni-konum", .. }) => {}
            Err(e) => panic!("{e}"),
        }
    }
    assert!(inserted > 300, "{inserted} volume points went in");
    clean(&mesh, "volume points around deep vertices");
    assert_ne!(mesh.digest(), digest);

    // The journal takes the deep vertices and their points back.
    let with_deep = mesh.clone();
    mesh.journal_undo();
    assert!(mesh.deep.is_empty() && mesh.digest() == digest && mesh == before, "the mesh before the deep splits");

    // Taking the object out of the mesh with the deep splits removes them (a vertex that cannot go stays as a residual).
    let mut mesh = with_deep;
    mesh.journal_end();
    let mut remover = tetra::ops::Remover::new(SEED);
    let p = &placements[0];
    let out = tetra::unplace::unplace(&mut mesh, &mut remover, &[(0, &p.facets[..], &p.vertices[..])], &|_| false).unwrap();
    clean(&mesh, "the object taken out");
    assert!(mesh.segments.is_empty() && out.kept.is_empty());
    assert_eq!(mesh.deep.len(), out.residuals.iter().filter(|&&v| mesh.is_deep(v)).count(), "only residuals stay deep");
    println!("deep splits to {exponent} bits; taken out with {} residuals, {} of them deep", out.residuals.len(), mesh.deep.len());
}
