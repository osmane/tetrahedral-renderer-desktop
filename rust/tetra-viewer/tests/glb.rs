//! The glb reader (T0.7a; `src/glb.rs`, kaynak:docs/mimari/glb-ice-aktarma.md "Okuyucu"), as the source project's
//! kaynak:tools/test/glb.test.js tests its reader: every fixture of tools/test/fixtures/glb/ gives what its index.json
//! expects of it (accepted, turned, open, refused by its rule, refused by the reader), the objects read are those of
//! the core scenes the files were written from (kaynak:tools/fixtures.js) rounded to f32, and the reader applies node
//! transforms and primitive modes and refuses what kaynak K15 rules out.

mod common;

use std::path::PathBuf;

use common::{glb_of, square_glb};
use tetra::audit::{audit, errors};
use tetra::scenes::{MotionKind, ObjectKind, motion_scene, object_scene};
use tetra::surface::ObjectInput;
use tetra::world::World;
use tetra_viewer::glb::{self, Glb, PrimitiveSource, Sample};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/test/fixtures/glb")
}

fn fixtures() -> Vec<Sample> {
    glb::samples(&std::fs::read_to_string(dir().join("index.json")).expect("index.json")).expect("the sample list")
}

fn read(name: &str) -> Result<Glb, String> {
    glb::read(&std::fs::read(dir().join(format!("{name}.glb"))).expect("the fixture"))
}

#[test]
fn opaque_base_color_reaches_the_surface_packet_by_object_id() {
    use tetra_viewer::draw::{Fill, TRIANGLE_WORDS, mesh_draw};
    use tetra_viewer::session::{Done, Request, Session};

    let primitive = r#"[{"attributes":{"POSITION":0},"indices":1,"mode":6,"material":0}]"#;
    let material = r#","materials":[{"pbrMetallicRoughness":{"baseColorFactor":[1,0.25,0.5,1]}}]"#;
    let parsed = glb::read(&square_glb(primitive, &[0, 1, 2, 3], material)).unwrap();
    let color = parsed.objects[0].base_color.unwrap();
    assert_eq!(color, [255, 137, 188]);

    let mut scene = read("box").unwrap();
    let mut refused = scene.objects[0].clone();
    refused.triangles.clear();
    refused.base_color = Some([0, 0, 0]);
    scene.objects[0].base_color = Some(color);
    scene.objects.insert(0, refused);
    let mut session = Session::new(1);
    let Done::Objects { accepted, refused } = session.add_glb(scene.parts()).unwrap() else { panic!("expected placement") };
    assert_eq!(refused[0].0, 0);
    assert_eq!(accepted.len(), 1);
    let object = accepted[0];
    let before = session.world().mesh().digest();
    let mut draw = mesh_draw(session.world(), Fill::ALL);
    draw.apply_surface_colors(session.surface_colors());
    let triangles = &draw.surface[draw.triangles.clone()];
    assert!(!triangles.is_empty());
    let packed = u32::from_le_bytes([255, 137, 188, 255]);
    assert!(triangles.as_chunks::<TRIANGLE_WORDS>().0.iter().all(|t| t[3] == object && t[5] == packed));
    assert_eq!(session.world().mesh().digest(), before);
    session.handle(Request::RemoveObject(object)).unwrap();
    assert!(session.surface_colors().is_empty());
}

#[test]
fn surface_shader_validates_without_a_gpu() {
    use wgpu::naga::{front::wgsl, valid::{Capabilities, ValidationFlags, Validator}};
    let source = include_str!("../src/shaders/scene.wgsl");
    let shader = wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&shader).unwrap();
}

/// The core scene a fixture was written from (kaynak:tools/fixtures.js `FIXTURES`): an object scene of seed 1, or the
/// objects of the sliding box motion scene at rest.
fn scene_of(name: &str) -> Vec<ObjectInput> {
    let (kind, param) = match name {
        "touching-boxes" => return motion_scene(MotionKind::SlidingBox, 1).objects,
        "near-pair-0.2" => (ObjectKind::NearPair, 200),
        "near-pair-0.02" => (ObjectKind::NearPair, 20),
        "near-pair-0.005" => (ObjectKind::NearPair, 5),
        "box-in-a-hierarchy" | "draco-box" => (ObjectKind::Box, 0),
        name => (*ObjectKind::ALL.iter().find(|k| k.name() == name).unwrap_or_else(|| panic!("no scene {name}")), 0),
    };
    object_scene(kind, param, 1)
}

/// The objects an open fixture places with a gap while the mode is off (kaynak:tools/fixtures.js `gapped`).
fn gapped(name: &str) -> Vec<u32> {
    match name {
        "boxes-on-a-plane" => vec![0, 1, 2],
        _ => vec![0],
    }
}

#[test]
fn the_index_lists_every_fixture() {
    let samples = fixtures();
    assert_eq!(samples.len(), 23);
    let mut files: Vec<String> = std::fs::read_dir(dir()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|f| f.ends_with(".glb")).collect();
    files.sort();
    let mut listed: Vec<String> = samples.iter().map(|s| s.file.clone()).collect();
    listed.sort();
    assert_eq!(files, listed);
    assert!(samples.iter().all(|s| s.file == format!("{}.glb", s.name)));
    assert_eq!(samples[11].label(), "inward-box (flipped)");
    assert_eq!(samples[0].label(), "icosphere");
}

#[test]
fn the_objects_read_are_the_core_scenes_rounded_to_f32() {
    for f in fixtures() {
        let read = read(&f.name);
        if f.expect == "reader" {
            let e = read.expect_err(&f.name);
            assert!(e.contains("KHR_draco_mesh_compression: Draco compression is not supported"), "{}: {e}", f.name);
            continue;
        }
        let Glb { objects, warnings } = read.unwrap_or_else(|e| panic!("{}: {e}", f.name));
        assert!(warnings.is_empty(), "{}: {warnings:?}", f.name);
        let scene = scene_of(&f.name);
        assert_eq!(objects.len(), scene.len(), "{}", f.name);
        for (k, (o, s)) in objects.iter().zip(&scene).enumerate() {
            assert_eq!(o.name, s.name, "{}", f.name);
            assert_eq!(o.triangles, s.triangles, "{}: {}", f.name, o.name);
            assert_eq!(o.source.primitives, [PrimitiveSource { primitive: 0, first_vertex: 0, vertices: s.positions.len() as u32 }]);
            assert_eq!((o.source.node, o.source.mesh), (k as u32, k as u32));
            let rounded = s.positions.iter().map(|p| p.map(|c| c as f32 as f64));
            if f.name == "box-in-a-hierarchy" {
                // Turned by 90 degrees about z, scaled by 2, moved by (10, 0, 0), under a parent moved by (0, -5, 1).
                for (p, q) in rounded.zip(&o.positions) {
                    let want = [-2.0 * p[1] + 10.0, 2.0 * p[0] - 5.0, 2.0 * p[2] + 1.0];
                    assert!((0..3).all(|i| (q[i] - want[i]).abs() < 1e-12), "{q:?} {want:?}");
                }
            } else {
                assert!(rounded.eq(o.positions.iter().copied()), "{}: {}", f.name, o.name);
            }
        }
    }
}

#[test]
fn every_fixture_is_prepared_and_placed_as_expected_and_a_refused_one_leaves_the_mesh() {
    for f in fixtures().into_iter().filter(|f| f.expect != "reader") {
        let mut world = World::new(1);
        let digest = world.mesh().digest();
        // As the panels load a file: its nodes split into their parts (K102).
        let objects = read(&f.name).unwrap().parts().inputs;
        let name = f.name.as_str();
        match f.expect.as_str() {
            expect @ ("accepted" | "flipped" | "open") => {
                let ids: Vec<u32> = world.add_objects(objects).into_iter().map(|r| r.unwrap_or_else(|e| panic!("{name}: {e}"))).collect();
                // The reports after the last object: adding one places again the representations of those it touches.
                let reports: Vec<_> = ids.iter().map(|&o| (&world.prepared()[o as usize].report, &world.placements()[o as usize].stats)).collect();
                for (r, p) in &reports {
                    assert_eq!(r.rejected, None, "{name}");
                    assert_eq!(r.flipped, expect == "flipped", "{name}");
                    assert!(p.facets > 0, "{name}: {p:?}");
                }
                if expect == "open" {
                    // Open input (kaynak K66): the open objects and those an open one before them meets are in the mesh
                    // with a gap, the mode off.
                    assert!(reports.iter().any(|(r, _)| r.open > 0), "{name}");
                    assert_eq!((world.gap(), world.gapped()), (None, gapped(name)), "{name}");
                } else {
                    // A segment or facet that touching objects share is one mesh element: their representations are
                    // split where they touch, with more segments and facets than the input.
                    let touching = reports.iter().any(|(_, p)| p.shared_points + p.shared_segments + p.shared_facets > 0);
                    for (r, p) in &reports {
                        assert!(!p.steiner_warning(), "{name}: {p:?}");
                        assert!(if touching { p.segments >= r.segments && p.facets >= r.facets } else { p.segments == r.segments && p.facets == r.facets }, "{name}");
                        assert_eq!(p.natural + p.later + p.by_flip + p.by_flips + p.split + p.shared_segments, p.segments, "{name}: every edge has an outcome");
                        assert_eq!(p.facets_natural + p.facets_by_flips + p.facets_split + p.shared_facets, p.facets, "{name}: every facet has an outcome");
                        assert!(p.inside_tets > 0, "{name}: the inside is filled");
                    }
                    assert!(world.unmeshed().is_empty(), "{name}");
                }
                let violations = audit(world.mesh(), 2);
                assert!(errors(&violations).is_empty(), "{name}: L2 has no error: {violations:?}");
            }
            rule => {
                let first = objects[0].name.clone();
                let e = world.add_object(objects.into_iter().next().unwrap()).expect_err(name);
                assert!(e.to_string().starts_with(&format!("{rule}: {first}: ")), "{name}: {e}");
                assert_eq!(world.mesh().digest(), digest, "{name}: a refused object leaves the mesh");
            }
        }
    }
}

/// The positions bit for bit: -0 and 0 differ.
fn bits(o: &ObjectInput) -> Vec<[u64; 3]> {
    o.positions.iter().map(|p| p.map(f64::to_bits)).collect()
}

/// A fixture's nodes split into their parts (K102; docs/mimari/girdi-parcalari.md "6."): every node is one part and the
/// core's input as the reader gives it, bit for bit, so its mesh is the same; only corner-sharing-boxes is split, into
/// two boxes that touch at a corner.
#[test]
fn a_node_of_one_part_is_the_object_read() {
    for f in fixtures().into_iter().filter(|f| f.expect != "reader") {
        let glb = read(&f.name).unwrap();
        let (inputs, parts) = (glb.clone().inputs(), glb.parts());
        assert_eq!(parts.groups.len(), inputs.len(), "{}", f.name);
        if f.name == "corner-sharing-boxes" {
            let names: Vec<&str> = parts.inputs.iter().map(|o| o.name.as_str()).collect();
            assert_eq!(names, ["corner-sharing-boxes/0", "corner-sharing-boxes/1"]);
            assert_eq!((parts.groups[0].parts.len(), parts.groups[0].turned()), (2, 0));
            assert_eq!(parts.inputs.iter().map(|o| o.triangles.len()).collect::<Vec<_>>(), [12, 12]);
            continue;
        }
        assert_eq!(parts.inputs.len(), inputs.len(), "{}", f.name);
        for (k, (part, input)) in parts.inputs.iter().zip(&inputs).enumerate() {
            assert_eq!((&part.name, &part.triangles, bits(part)), (&input.name, &input.triangles, bits(input)), "{}", f.name);
            assert_eq!((parts.groups[k].first, parts.groups[k].parts.len(), parts.groups[k].turned()), (k, 1, 0), "{}", f.name);
        }
    }
}

/// The leaves of B-19's tree (tools/test/fixtures/parcalar/yapraklar.glb: the first 100 quads of its `foliage-1`, one
/// node) are 96 parts (docs/mimari/girdi-parcalari.md "7."): 4 of them had a leaflet the other way, 8 triangles. Loaded
/// as the panels load them, every part is accepted and in the mesh with the gap off and with the envelope at w = 0.01;
/// the node is one group of them in the node's colour.
#[test]
fn the_leaves_of_one_node_are_loaded_as_its_parts() {
    use tetra_viewer::motion::Gap;
    use tetra_viewer::session::{Done, NodeGroup, Request, Session};

    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/test/fixtures/parcalar/yapraklar.glb");
    let glb = glb::read(&std::fs::read(file).unwrap()).unwrap();
    let base_color = glb.objects[0].base_color;
    let parts = glb.parts();
    assert_eq!((parts.groups.len(), parts.inputs.len(), parts.groups[0].turned()), (1, 96, 4));
    assert_eq!(parts.groups[0].parts.iter().map(|p| p.turned).sum::<u32>(), 8);
    assert_eq!((parts.inputs[0].name.as_str(), parts.inputs[95].name.as_str()), ("foliage-1/0", "foliage-1/95"));
    for gap in [Gap::Off, Gap::Envelope(0.01)] {
        let mut session = Session::new(1);
        let (level, width) = gap.mode();
        session.handle(Request::SetGap { level, width }).unwrap();
        let Done::Objects { accepted, refused } = session.add_glb(parts.clone()).unwrap() else { panic!("expected placement") };
        assert_eq!((accepted.len(), refused.len()), (96, 0), "{}: {refused:?}", gap.name());
        assert!(session.world().unmeshed().is_empty(), "{}: {:?}", gap.name(), session.world().unmeshed());
        assert_eq!(session.groups(), [NodeGroup { name: "foliage-1".into(), objects: (0..96).map(Some).collect(), turned: 4 }]);
        assert_eq!(session.surface_colors().len(), if base_color.is_some() { 96 } else { 0 });
    }
}

/// The hashes of the objects read (`glb::object_hash`), a line per object: `objectHash` of the source project's reader
/// gives the same lines for the same files (docs/test-ve-dogrulama.md "4.").
#[test]
#[ignore = "prints the hashes to compare with the source project's reader"]
fn the_hashes_of_the_objects_read() {
    for f in fixtures() {
        match read(&f.name) {
            Ok(glb) => glb.objects.iter().for_each(|o| println!("{} {} {}", f.file, o.name, glb::object_hash(o))),
            Err(e) => println!("{} refused: {e}", f.file),
        }
    }
}

#[test]
fn box_cylinders_and_icosphere_vertices_facets_and_constraint_edges() {
    let counts = |name: &str| {
        let mut world = World::new(1);
        let o = world.add_object(read(name).unwrap().inputs().remove(0)).unwrap();
        let r = &world.prepared()[o as usize].report;
        [r.welded_vertices, r.facets, r.segments]
    };
    assert_eq!(counts("box"), [8, 6, 12]);
    assert_eq!(counts("box-in-a-hierarchy"), [8, 6, 12]);
    assert_eq!(counts("cylinder-centred-cap"), [34, 18, 48]);
    assert_eq!(counts("cylinder-fan-cap"), [32, 18, 48]);
    assert_eq!(counts("icosphere"), [162, 320, 480]);
}

#[test]
fn the_reader_turns_strips_and_fans_into_triangles_reads_small_indices_and_skips_lines_with_a_warning() {
    let indices = [0, 1, 2, 3];
    let strip = glb::read(&square_glb(r#"[{"attributes":{"POSITION":0},"mode":5}]"#, &indices, "")).unwrap();
    assert_eq!(strip.objects[0].name, "square");
    assert_eq!(strip.objects[0].triangles, [[0, 1, 2], [2, 1, 3]]);
    let fan = glb::read(&square_glb(r#"[{"attributes":{"POSITION":0},"indices":1,"mode":6}]"#, &indices, "")).unwrap();
    assert_eq!(fan.objects[0].triangles, [[0, 1, 2], [0, 2, 3]]);
    // Two u16 indices (0, 1) make no triangle; u16 bytes (0, 1, 2, 3) would be 256 and 770, past the vertices.
    let short = glb::read(&square_glb(r#"[{"attributes":{"POSITION":0},"indices":2}]"#, &[0, 0, 1, 0], "")).unwrap();
    assert!(short.objects[0].triangles.is_empty());
    let e = glb::read(&square_glb(r#"[{"attributes":{"POSITION":0},"indices":2}]"#, &indices, "")).unwrap_err();
    assert!(e.contains("index 256 is past 4 vertices"), "{e}");
    let lines = glb::read(&square_glb(r#"[{"attributes":{"POSITION":0},"mode":1},{"attributes":{"POSITION":0}}]"#, &indices, "")).unwrap();
    assert_eq!(lines.warnings, ["square: primitive 0: mode 1 (lines) is skipped"]);
    assert_eq!(lines.objects[0].triangles, [[0, 1, 2]]);
    assert_eq!(lines.objects[0].source.primitives, [PrimitiveSource { primitive: 1, first_vertex: 0, vertices: 4 }]);
    // Two primitives of one mesh are one object: the second's vertices follow the first's.
    let two = glb::read(&square_glb(r#"[{"attributes":{"POSITION":0},"indices":1,"mode":6},{"attributes":{}},{"attributes":{"POSITION":0},"indices":1}]"#, &indices, "")).unwrap();
    assert_eq!(two.warnings, ["square: primitive 1: no POSITION attribute, skipped"]);
    assert_eq!(two.objects[0].triangles, [[0, 1, 2], [0, 2, 3], [4, 5, 6]]);
    assert_eq!(two.objects[0].positions.len(), 8);
    assert_eq!(two.objects[0].source.primitives[1], PrimitiveSource { primitive: 2, first_vertex: 4, vertices: 4 });
}

#[test]
fn the_reader_applies_node_transforms() {
    let objects = read("box-in-a-hierarchy").unwrap().objects;
    // Corner (-1.5, -1, -2) turned by 90 degrees about z, scaled by 2, moved by (10, 0, 0) and then by (0, -5, 1).
    let corner = objects[0].positions[0];
    assert!([12.0, -8.0, -3.0].iter().zip(corner).all(|(c, x)| (c - x).abs() < 1e-12), "{corner:?}");
    // The nodes no node holds are the roots of a file without a scene; a node of a mesh is named by its mesh then.
    let rootless = square_glb(r#"[{"attributes":{"POSITION":0}}]"#, &[], r#","scenes":[],"nodes":[{"mesh":0,"translation":[1,0,0]},{"children":[0],"translation":[0,2,0]}]"#);
    let glb = glb::read(&rootless).unwrap();
    assert_eq!(glb.objects.len(), 1);
    assert_eq!((glb.objects[0].name.as_str(), glb.objects[0].positions[3]), ("square", [2.0, 3.0, 0.0]));
    let cycle = square_glb(r#"[{"attributes":{"POSITION":0}}]"#, &[], r#","nodes":[{"mesh":0,"children":[1]},{"children":[0]}]"#);
    assert!(glb::read(&cycle).unwrap_err().contains("node 0 is its own ancestor"));
}

#[test]
fn the_reader_refuses_compressed_quantized_sparse_and_external_data() {
    let triangles = r#"[{"attributes":{"POSITION":0}}]"#;
    let refused = |bytes: Vec<u8>, what: &str| {
        let e = glb::read(&bytes).unwrap_err();
        assert!(e.contains(what), "{e}");
    };
    refused(square_glb(triangles, &[], r#","extensionsUsed":["EXT_meshopt_compression"]"#), "meshopt compression is not supported");
    refused(square_glb(triangles, &[], r#","extensionsRequired":["KHR_mesh_quantization"]"#), "quantized vertices is not supported");
    refused(square_glb(r#"[{"attributes":{"POSITION":0},"extensions":{"KHR_draco_mesh_compression":{}}}]"#, &[], ""), "square: primitive 0: KHR_draco_mesh_compression (Draco compression) is not supported");
    refused(square_glb(r#"[{"attributes":{"POSITION":1}}]"#, &[0; 12], ""), "POSITION must be FLOAT VEC3");
    refused(square_glb(triangles, &[], r#","accessors":[{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","normalized":true}]"#), "POSITION must be FLOAT VEC3");
    refused(square_glb(triangles, &[], r#","accessors":[{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","sparse":{"count":1}}]"#), "sparse accessors are not supported");
    refused(square_glb(triangles, &[], r#","accessors":[{"bufferView":0,"componentType":5126,"count":5,"type":"VEC3"}]"#), "accessor 0 runs past its buffer view");
    refused(glb_of(r#"{"buffers":[{"byteLength":48,"uri":"mesh.bin"}],"bufferViews":[{"buffer":0,"byteLength":48}]}"#, &[]), "external file mesh.bin");
    refused(vec![0; 32], "not a glb file");
    let mut cut = square_glb(triangles, &[], "");
    cut.truncate(cut.len() - 4);
    refused(cut, "glb is truncated");
    let mut old = square_glb(triangles, &[], "");
    old[4] = 1;
    refused(old, "glb version 1 is not supported");
}

#[test]
fn a_buffer_of_base64_data_is_read() {
    // The square's positions in a data: address, without a binary chunk.
    let bytes: Vec<u8> = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0].iter().flat_map(|c| c.to_le_bytes()).collect();
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for group in bytes.chunks(3) {
        let bits = group.iter().fold(0u32, |b, &x| b << 8 | x as u32) << (8 * (3 - group.len()));
        for k in 0..=group.len() {
            text.push(DIGITS[(bits >> (18 - 6 * k) & 63) as usize] as char);
        }
    }
    let json = format!(
        r#"{{"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"tri"}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],"bufferViews":[{{"buffer":0,"byteLength":36}}],"buffers":[{{"byteLength":36,"uri":"data:application/octet-stream;base64,{text}"}}]}}"#
    );
    let glb = glb::read(&glb_of(&json, &[])).unwrap();
    assert_eq!(glb.objects[0].name, "tri");
    assert_eq!(glb.objects[0].positions, [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    assert_eq!(glb.objects[0].triangles, [[0, 1, 2]]);
}
