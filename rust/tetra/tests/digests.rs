//! Determinism across builds and platforms (docs/test-ve-dogrulama.md "Belirlenimcilik"): the mesh digests of a few
//! scenes are pinned in tools/test/fixtures/ag-ozetleri.txt, which tools/test/packet.test.js checks against the Wasm
//! build. A deliberate change of the mesh layout or of insertion updates the file (run this test with --nocapture).

use tetra::mesh::Mesh;
use tetra::ops::{Inserter, brio_order};
use tetra::scenes::{SceneKind, scene_points};

const FIXTURE: &str = include_str!("../../../tools/test/fixtures/ag-ozetleri.txt");

/// What world_scene + world_build do in tetra-wasm.
fn digest(kind: u32, size: u32, extra: u32, seed: u64) -> String {
    let kind = SceneKind::from_code(kind).unwrap();
    let points = brio_order(&scene_points(kind, size, extra, seed).unwrap(), seed);
    let mut mesh = Mesh::new_cube(seed);
    mesh.check_level = 0;
    Inserter::new(seed).insert_points(&mut mesh, &points, 0).unwrap();
    format!("{:016x}", mesh.digest())
}

#[test]
fn native_digests_match_the_fixture() {
    let mut lines = 0;
    let mut mismatches = Vec::new();
    for line in FIXTURE.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let [kind, size, extra, seed] = [0, 1, 2, 3].map(|i| f[i].parse::<u64>().unwrap());
        let actual = digest(kind as u32, size as u32, extra as u32, seed);
        println!("{kind} {size} {extra} {seed} {actual}");
        if f[4] != actual {
            mismatches.push(format!("{line} -> {actual}"));
        }
        lines += 1;
    }
    assert!(lines >= 3);
    assert!(mismatches.is_empty(), "digests differ: {mismatches:#?}");
}
