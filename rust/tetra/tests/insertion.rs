//! Bowyer-Watson insertion on the point scenes (T1.3; docs/test-ve-dogrulama.md "Test kümeleri", "Ekleme").
//! Every operation runs L1 (check_level 1, also in release); every scene ends with a clean L2.
//! `cargo test --release -- --ignored` adds 10^5 random points and reports the build time.

use std::time::Instant;

use tetra::audit::audit_global;
use tetra::inspect::interior_edge_mean_degree;
use tetra::mesh::Mesh;
use tetra::ops::{Inserter, brio_order};
use tetra::scenes::{SceneKind, scene_points};

/// Builds a scene: the cube, then the scene's points in BRIO order.
fn build(kind: SceneKind, n: u32, extra: u32, seed: u64, check_level: u8) -> Mesh {
    let points = brio_order(&scene_points(kind, n, extra, seed).unwrap(), seed);
    let mut mesh = Mesh::new_cube(seed);
    mesh.check_level = check_level;
    let mut inserter = Inserter::new(seed);
    inserter.insert_points(&mut mesh, &points, 0).unwrap();
    assert_eq!(mesh.vertices.len(), 8 + points.len());
    mesh
}

fn assert_clean(mesh: &Mesh, what: &str) {
    let violations = audit_global(mesh);
    let first: Vec<String> = violations.iter().take(5).map(|v| v.text()).collect();
    assert!(violations.is_empty(), "{what}: {} violations, first {first:#?}", violations.len());
}

#[test]
fn ten_thousand_random_points() {
    let mesh = build(SceneKind::Random, 10_000, 0, 1, 1);
    assert_clean(&mesh, "random 10^4");
}

#[test]
fn twenty_cubed_grid_points() {
    let mesh = build(SceneKind::Grid, 20, 0, 2, 1);
    assert_eq!(mesh.vertices.len(), 8 + 8000);
    assert_clean(&mesh, "grid 20^3");
}

#[test]
fn points_on_a_sphere() {
    assert_clean(&build(SceneKind::Sphere, 2_000, 0, 3, 1), "sphere 2000");
    let exact = build(SceneKind::ExactSphere, 65, 0, 3, 1);
    println!("exact sphere r = 65: {} points", exact.vertices.len() - 8);
    assert_clean(&exact, "exact integer sphere");
}

#[test]
fn points_on_a_plane_and_a_line() {
    assert_clean(&build(SceneKind::Plane, 2_000, 10, 4, 1), "plane 2000 + 10");
    assert_clean(&build(SceneKind::Plane, 500, 0, 5, 1), "plane 500 only");
    assert_clean(&build(SceneKind::Line, 500, 0, 6, 1), "line 500");
}

#[test]
fn the_same_seed_builds_the_same_mesh() {
    let a = build(SceneKind::Random, 2_000, 0, 11, 0);
    let b = build(SceneKind::Random, 2_000, 0, 11, 0);
    assert_eq!(a.digest(), b.digest());
    assert_eq!(a, b);
    let c = build(SceneKind::Random, 2_000, 0, 12, 0);
    assert_ne!(a.digest(), c.digest());
}

#[test]
fn interior_edge_degree_matches_the_pre_experiment() {
    let mesh = build(SceneKind::Random, 20_000, 0, 7, 0);
    let mean = interior_edge_mean_degree(&mesh);
    println!("2 * 10^4 random points: interior edge mean degree {mean:.4}");
    assert!((5.1..=5.4).contains(&mean), "{mean}");
}

#[test]
#[ignore = "long: cargo test --release -- --ignored"]
fn hundred_thousand_random_points_in_release() {
    let points = brio_order(&scene_points(SceneKind::Random, 100_000, 0, 9).unwrap(), 9);
    let mut mesh = Mesh::new_cube(9);
    mesh.check_level = 0;
    let started = Instant::now();
    Inserter::new(9).insert_points(&mut mesh, &points, 0).unwrap();
    let elapsed = started.elapsed();
    println!(
        "10^5 random points: {} vertices, {} tets, build {:.3} s ({:.2} us per point), interior edge mean degree {:.4}",
        mesh.vertices.len(),
        mesh.tet_count(),
        elapsed.as_secs_f64(),
        elapsed.as_secs_f64() * 1e6 / points.len() as f64,
        interior_edge_mean_degree(&mesh)
    );
    let started = Instant::now();
    assert_clean(&mesh, "random 10^5");
    println!("L2 audit: {:.3} s", started.elapsed().as_secs_f64());
}
