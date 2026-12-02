//! Facet recovery, marks and owners (T3.3; docs/test-ve-dogrulama.md "Parça kurtarma ve aitlik", docs/mimari/
//! yuzey-yerlestirme.md "3. Parçalar", "4. İşaret ve aitlik", docs/mimari/aitlik.md). Every accepted object scene of
//! T3.1 is placed with its facets marked and its inside filled: L2 has no error (`kisit-parca`, `isaret-parca`, `sahip`
//! among its rules), and for convex objects an independent exact test (the tet's centroid strictly inside every facet
//! plane) gives each tet's owner set. Statistics are printed (run with --nocapture).

mod common;

use std::sync::Arc;
use std::collections::BTreeSet;

use common::{SEED, line, place_all};
use tetra::audit::{audit_global, errors};
use tetra::grid::{Q, S};
use tetra::mesh::{Mesh, Neighbor, VertexId, VertexKind, face_key, reason};
use tetra::ops::{Inserter, brio_order};
use tetra::predicates::I256;
use tetra::recover::{Placement, PlacementStats, place_object};
use tetra::rng::Rng;
use tetra::scenes::{ObjectKind, SceneKind, object_scene, scene_points};
use tetra::surface::{ObjectInput, Surface, prepare_scene};

fn assert_clean(mesh: &Mesh, what: &str) {
    let failures: Vec<String> = errors(&audit_global(mesh)).iter().map(|v| v.text()).collect();
    assert!(failures.is_empty(), "{what}: {failures:#?}");
}

/// True if the centroid of tet t lies strictly inside the convex object whose facets are `facets` of the mesh:
/// normal . (4 c) < 4 offset for every facet (exact, in 256 bits), after a bounding box test.
fn centroid_inside(mesh: &Mesh, placement: &Placement, surface: &Surface, t: u32) -> bool {
    let c4: [i128; 3] = mesh.tet(t).vertices().iter().fold([0; 3], |acc, &v| {
        let p = mesh.position(v);
        [acc[0] + p[0] as i128, acc[1] + p[1] as i128, acc[2] + p[2] as i128]
    });
    let in_box = (0..3).all(|k| {
        let (lo, hi) = surface.vertices.iter().fold((i64::MAX, i64::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
        4 * lo as i128 <= c4[k] && c4[k] <= 4 * hi as i128
    });
    in_box
        && (0..surface.facets.len()).all(|k| {
            let f = &mesh.facets[placement.facets[k] as usize];
            let v = (0..3).fold(I256::ZERO, |acc, i| acc + I256::mul_i128(f.normal[i], c4[i])) - I256::mul_i128(f.offset, 4);
            v.signum() < 0
        })
}

/// Every tet's owner set is the set of the (convex) objects that hold its centroid.
fn check_convex_owners(mesh: &Mesh, surfaces: &[Surface], placements: &[Placement], what: &str) {
    let mut counts = vec![0u32; placements.len() + 1];
    for t in mesh.active_tets() {
        let expected: Vec<u32> =
            placements.iter().zip(surfaces).filter(|(p, s)| centroid_inside(mesh, p, s, t)).map(|(p, _)| p.object).collect();
        let own = &mesh.owner_sets[mesh.tet(t).owner() as usize];
        assert_eq!(own, &expected, "{what}: tet {t}");
        counts[expected.first().map_or(0, |&o| o as usize + 1)] += 1;
    }
    for (p, &n) in placements.iter().zip(&counts[1..]) {
        assert_eq!(p.stats.inside_tets, n, "{what}: object {} filled {} tets, {n} are inside", p.object, p.stats.inside_tets);
    }
}

/// The marked faces as (sorted triple, facet).
fn marked_faces(mesh: &Mesh) -> BTreeSet<([VertexId; 3], i32)> {
    let mut faces = BTreeSet::new();
    for t in mesh.active_tets() {
        for i in 0..4 {
            if mesh.tet(t).mark(i) >= 0 {
                faces.insert((face_key(mesh.tet(t).face(i)), mesh.tet(t).mark(i)));
            }
        }
    }
    faces
}

fn add(total: &mut PlacementStats, s: &PlacementStats) {
    total.facets += s.facets;
    total.facets_natural += s.facets_natural;
    total.facets_by_flips += s.facets_by_flips;
    total.facets_split += s.facets_split;
    total.f1 += s.f1;
    total.f2 += s.f2;
    total.edge_steiner += s.edge_steiner;
    total.facet_steiner += s.facet_steiner;
    total.vertices += s.vertices;
}

#[test]
fn every_accepted_object_scene_is_marked_and_filled() {
    let scenes = [
        (ObjectKind::Icosphere, 0, true),
        (ObjectKind::RandomConvex, 0, true),
        (ObjectKind::Box, 0, true),
        (ObjectKind::CylinderCentredCap, 0, true),
        (ObjectKind::CylinderFanCap, 0, true),
        (ObjectKind::Schonhardt, 0, false),
        (ObjectKind::Slab, 0, true),
        (ObjectKind::Needle, 0, true),
        (ObjectKind::NearPair, 200, true),
        (ObjectKind::NearPair, 20, true),
        (ObjectKind::NearPair, 5, true),
        (ObjectKind::InwardBox, 0, true),
    ];
    let mut total = PlacementStats::default();
    for (kind, param, convex) in scenes {
        let objects = object_scene(kind, param, SEED);
        let (mesh, surfaces, placements) = place_all(&objects, 0, SEED);
        assert_clean(&mesh, kind.name());
        assert!(mesh.facets.iter().all(|f| f.marked), "{}", kind.name());
        if convex {
            check_convex_owners(&mesh, &surfaces, &placements, kind.name());
        }
        for p in &placements {
            assert!(p.stats.inside_tets > 0 && !p.stats.steiner_warning(), "{}: {}", kind.name(), line(&p.stats));
            assert_eq!(p.stats.facets, p.stats.facets_natural + p.stats.facets_by_flips + p.stats.facets_split);
            add(&mut total, &p.stats);
        }
    }
    println!(
        "all scenes: {} facets, {} ({:.1} %) covered after the segment step, {} by F1 ({} flips), {} by F2 ({} points: {} edge, {} facet Steiner)",
        total.facets,
        total.facets_natural,
        100.0 * total.facets_natural as f64 / total.facets as f64,
        total.facets_by_flips,
        total.f1,
        total.facets_split,
        total.f2,
        total.f2 - total.facet_steiner,
        total.facet_steiner
    );
}

#[test]
fn two_objects_0005_apart_fill_with_separate_owners() {
    let objects = object_scene(ObjectKind::NearPair, 5, SEED);
    let (mesh, surfaces, placements) = place_all(&objects, 0, SEED);
    assert_clean(&mesh, "near pair 0.005");
    assert_eq!(mesh.owner_sets, vec![vec![], vec![0], vec![1]]);
    check_convex_owners(&mesh, &surfaces, &placements, "near pair 0.005");
    // Tets that touch both objects lie in the gap: none of them is owned.
    let touches = |t: u32, k: usize| mesh.tet(t).vertices().iter().any(|v| placements[k].vertices.contains(v));
    let between: Vec<u32> = mesh.active_tets().filter(|&t| touches(t, 0) && touches(t, 1)).collect();
    assert!(!between.is_empty());
    assert!(between.iter().all(|&t| mesh.tet(t).owner() == 0), "a tet between the objects is owned");
    println!("near pair 0.005: {} tets between the objects, all without an owner", between.len());
}

#[test]
fn marks_and_owners_survive_ten_thousand_skeleton_points() {
    let mut objects = object_scene(ObjectKind::NearPair, 5, SEED);
    objects.extend(object_scene(ObjectKind::RandomConvex, 300, SEED).into_iter().map(|mut o| {
        o.positions.iter_mut().for_each(|p| p[1] += 3.0);
        o
    }));
    let (mut mesh, surfaces, placements) = place_all(&objects, 0, SEED);
    check_convex_owners(&mesh, &surfaces, &placements, "before the points");
    let (marks, sets, facets) = (marked_faces(&mesh), mesh.owner_sets.clone(), mesh.facets.clone());
    let mut rng = Rng::new(SEED);
    let points: Vec<_> = (0..10_000).map(|_| [0; 3].map(|_| Q * rng.range(1, S / Q - 1))).collect();
    let mut ins = Inserter::new(SEED);
    for p in brio_order(&points, SEED) {
        match ins.insert_point(&mut mesh, p, None, VertexKind::VolumeSteiner.flags(), -1, reason::SKELETON) {
            Ok(_) | Err(tetra::error::MeshError { rule: "kisit-ustu" | "ayni-konum", .. }) => {}
            Err(e) => panic!("{e}"),
        }
    }
    assert_clean(&mesh, "after the points");
    assert_eq!(marked_faces(&mesh), marks, "the marked faces are the same");
    assert_eq!((&mesh.owner_sets, &mesh.facets), (&sets, &facets));
    // The objects hold more tets now, still exactly the ones inside them.
    let filled: Vec<Placement> = placements
        .iter()
        .zip(&surfaces)
        .map(|(p, s)| {
            let mut p = p.clone();
            p.stats.inside_tets = mesh.active_tets().filter(|&t| centroid_inside(&mesh, &p, s, t)).count() as u32;
            p
        })
        .collect();
    check_convex_owners(&mesh, &surfaces, &filled, "after the points");
}

#[test]
fn delaunay_warnings_after_marking_are_reported() {
    // T3.2 measured 1,627 warnings with 2,000 scene points around a placed cylinder whose facets were not marked yet;
    // marked faces are constraints and are not tested (docs/mimari/ag-sozlesmesi.md "Bütün ağ").
    for (kind, param) in [(ObjectKind::CylinderFanCap, 0), (ObjectKind::CylinderCentredCap, 0), (ObjectKind::Icosphere, 0), (ObjectKind::Box, 0)] {
        let objects = object_scene(kind, param, SEED);
        let (mut mesh, _, _) = place_all(&objects, 0, SEED);
        let mut ins = Inserter::new(SEED);
        let mut skipped = 0;
        for p in brio_order(&scene_points(SceneKind::Random, 2000, 0, SEED).unwrap(), SEED) {
            match ins.insert_point(&mut mesh, p, None, VertexKind::VolumeSteiner.flags(), -1, reason::SKELETON) {
                Ok(_) => {}
                Err(e) if e.rule == "kisit-ustu" || e.rule == "ayni-konum" => skipped += 1,
                Err(e) => panic!("{e}"),
            }
        }
        let violations = audit_global(&mesh);
        assert!(errors(&violations).is_empty(), "{}: {:?}", kind.name(), errors(&violations));
        let warnings = violations.iter().filter(|v| v.rule == "kisitli-delaunay").count();
        let faces = mesh.active_tets().count() * 2;
        println!("{} + 2,000 points ({skipped} skipped): {warnings} kisitli-delaunay warnings (~{faces} faces)", kind.name());
    }
}

#[test]
fn facet_recovery_after_skeleton_points_uses_flips_and_steiner_points() {
    // Not the production order (K11): points first leave facets crossed by mesh edges, which exercises F1 and F2.
    let mut total = PlacementStats::default();
    for (kind, param, skeleton, seed) in [(ObjectKind::RandomConvex, 200, 3000, 1), (ObjectKind::Schonhardt, 0, 500, SEED), (ObjectKind::Slab, 0, 1000, 3)] {
        let objects = object_scene(kind, param, seed);
        let (mesh, _, placements) = place_all(&objects, skeleton, seed);
        assert_clean(&mesh, kind.name());
        for p in &placements {
            add(&mut total, &p.stats);
        }
        // Facet Steiner points lie in their facet's plane.
        for (v, record) in mesh.vertices.iter().enumerate() {
            if (record.flags() >> 1) & 3 == VertexKind::FacetSteiner as i32 {
                let f = &mesh.facets[record.source() as usize];
                let p = mesh.position(v as VertexId);
                assert_eq!((0..3).map(|k| f.normal[k] * p[k] as i128).sum::<i128>(), f.offset);
                assert_eq!(record.source_index(), reason::FACET_RECOVERY);
            }
        }
    }
    println!(
        "after a skeleton: {} facets, natural {}, F1 {} ({} flips), F2 {} ({} points, {} facet Steiner)",
        total.facets, total.facets_natural, total.facets_by_flips, total.f1, total.facets_split, total.f2, total.facet_steiner
    );
    assert!(total.facets_by_flips > 0 && total.facets_split > 0 && total.facet_steiner > 0);
}

/// A box with the given half sizes centred at `at`.
fn moved_box(half: [f64; 3], at: [f64; 3]) -> ObjectInput {
    let mut o = object_scene(ObjectKind::Box, 0, SEED).pop().unwrap();
    let base = [1.5, 1.0, 2.0];
    o.positions.iter_mut().for_each(|p| *p = [0, 1, 2].map(|i| p[i] / base[i] * half[i] + at[i]));
    o
}

#[test]
fn an_object_through_a_facet_is_refused_and_the_mesh_restored() {
    // A tall thin box through the middle of a wide slab: no segment of one meets a segment of the other, but the
    // post's vertical segments pierce the slab's top and bottom facets.
    let post = moved_box([0.2, 0.3, 2.0], [0.1, 0.05, 0.0]);
    let slab = moved_box([1.5, 1.4, 0.1], [0.0; 3]);
    for objects in [vec![post.clone(), slab.clone()], vec![slab, post]] {
        let (_, prepared) = prepare_scene(&objects).unwrap();
        let surfaces: Vec<Surface> = prepared.into_iter().map(|p| Arc::unwrap_or_clone(p.surface.unwrap())).collect();
        let mut mesh = Mesh::new_cube(SEED);
        let mut ins = Inserter::new(SEED);
        place_object(&mut mesh, &mut ins, 0, &surfaces[0]).unwrap();
        let before = mesh.clone();
        let e = place_object(&mut mesh, &mut ins, 1, &surfaces[1]).unwrap_err();
        assert_eq!(e.rule, "kisit-cakismasi", "{e}");
        assert_eq!(mesh, before, "the mesh is back to its state before the refused object");
        println!("{}", e.message);
    }
}

#[test]
fn nested_objects_fill_across_each_others_walls() {
    // A box inside a bigger one, without touching (K16 lifts the first scope's refusal, docs/mimari/aitlik.md
    // "Doldurma"): the filling crosses the other object's walls and the inner box's inside holds both objects.
    let outer = moved_box([1.5, 1.5, 1.5], [0.0; 3]);
    let inner = moved_box([0.5, 0.6, 0.7], [0.1, 0.0, -0.2]);
    for (objects, crossed, outside) in [(vec![outer.clone(), inner.clone()], vec![], vec![0]), (vec![inner, outer], vec![0], vec![])] {
        let (mesh, surfaces, placements) = place_all(&objects, 0, SEED);
        assert_clean(&mesh, "nested boxes");
        assert_eq!((&placements[1].crossed, &placements[1].outside), (&crossed, &outside));
        let inner_object = if outside.is_empty() { 0 } else { 1 };
        for t in mesh.active_tets() {
            let mut expected = Vec::new();
            for (o, (p, s)) in placements.iter().zip(&surfaces).enumerate() {
                if centroid_inside(&mesh, p, s, t) {
                    expected.push(o as u32);
                }
            }
            assert_eq!(mesh.owner_sets[mesh.tet(t).owner() as usize], expected, "tet {t}");
        }
        let both = mesh.active_tets().filter(|&t| mesh.owner_sets[mesh.tet(t).owner() as usize] == [0, 1]).count() as u32;
        assert_eq!(both, placements[inner_object].stats.inside_tets, "the inner box's inside holds both objects");
    }
}

#[test]
fn facet_steiner_points_go_only_into_unmarked_facets() {
    let (mut mesh, _, placements) = place_all(&object_scene(ObjectKind::Box, 0, SEED), 0, SEED);
    let mut ins = Inserter::new(SEED);
    let before = mesh.clone();
    let f = placements[0].facets[0];
    let [a, b, _] = mesh.facets[f as usize].triangles[0];
    let e = ins.split_facet_edge(&mut mesh, f, a, b, reason::FACET_RECOVERY).unwrap_err();
    assert_eq!(e.rule, "kisit-yok", "{e}");
    assert_eq!(mesh, before);
    // A marked face's tets: one inside the box, one outside.
    let (t, i) = mesh.active_tets().flat_map(|t| (0..4).map(move |i| (t, i))).find(|&(t, i)| mesh.tet(t).mark(i) >= 0).unwrap();
    let Neighbor::Tet(u) = mesh.tet(t).neighbor(i) else { panic!() };
    let mut owners = [mesh.tet(t).owner(), mesh.tet(u).owner()];
    owners.sort_unstable();
    assert_eq!(owners, [0, 1]);
}
