//! What the tests of the core thread and of the glb reader share: waiting for the core thread's results, glb files
//! built for a test.
#![allow(dead_code)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tetra_viewer::session::Session;
use tetra_viewer::worker::{Command, Update, Worker};

/// Takes the core thread's results until `ready` holds for what has been gathered.
pub fn gather(worker: &Worker, ready: impl Fn(&Update) -> bool) -> Update {
    let start = Instant::now();
    let mut all = Update::default();
    loop {
        let update = worker.take();
        all.mesh = update.mesh.or(all.mesh);
        all.view = update.view.or(all.view);
        all.oracle = update.oracle.or(all.oracle);
        all.names = update.names.or(all.names);
        all.groups = update.groups.or(all.groups);
        all.list = update.list.or(all.list);
        all.audit = update.audit.or(all.audit);
        all.poses = update.poses.or(all.poses);
        if update.log_restart {
            (all.log_restart, all.log) = (true, Vec::new());
        }
        all.log.extend(update.log);
        all.samples.step.extend(update.samples.step);
        all.status = update.status;
        if ready(&all) {
            return all;
        }
        assert!(start.elapsed() < Duration::from_secs(120), "the core thread did not finish: {:?}", all.status);
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Waits until the core thread has carried out everything sent.
pub fn settle(worker: &Worker) -> Update {
    gather(worker, |all| all.status.done == worker.sent && all.status.busy.is_none())
}

pub fn digest(worker: &mut Worker) -> String {
    worker.send(Command::Digest);
    format!("{:016x}", settle(worker).status.digest.expect("the digest was asked for"))
}

/// A glb of a glTF JSON text and its binary chunk, padded as the specification asks.
pub fn glb_of(json: &str, bin: &[u8]) -> Vec<u8> {
    let pad = |bytes: &[u8], fill: u8| {
        let mut out = bytes.to_vec();
        out.resize(bytes.len().div_ceil(4) * 4, fill);
        out
    };
    let json = pad(json.as_bytes(), b' ');
    let data = pad(bin, 0);
    let length = 20 + json.len() + if data.is_empty() { 0 } else { 8 + data.len() };
    let mut out = Vec::with_capacity(length);
    for word in [0x4654_6c67, 2, length as u32, json.len() as u32, 0x4e4f_534a] {
        out.extend_from_slice(&u32::to_le_bytes(word));
    }
    out.extend_from_slice(&json);
    if !data.is_empty() {
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004e_4942_u32.to_le_bytes());
        out.extend_from_slice(&data);
    }
    out
}

/// The top corner of an object (the farthest along x, then the one nearest along z) in the single world, and the same
/// vertex in the cells by its grid point: the first cell that holds the object and has it.
pub fn top_corner(split: &Session, single: &Session, object: u32) -> (u32, u32) {
    let world = single.world();
    let mesh = world.mesh();
    let v = *world.placements()[object as usize].vertices.iter().max_by_key(|&&v| (mesh.position(v)[1], mesh.position(v)[0], -mesh.position(v)[2])).unwrap();
    let p = *mesh.position(v);
    let cells = split.sectors().unwrap();
    for &(c, l) in cells.ledger().held(object) {
        let m = cells.worlds()[c as usize].mesh();
        if let Some(&w) = cells.worlds()[c as usize].placements()[l as usize].vertices.iter().find(|&&w| *m.position(w) == p) {
            return (cells.first_vertex(c as usize) + w, v);
        }
    }
    panic!("the cells hold the top corner of object {object}");
}

/// The four positions of a unit square (FLOAT VEC3) followed by `indices` bytes, its mesh's primitives as given; the
/// members of `extra` come after the others and replace those they name (a key given twice reads as its last value).
pub fn square_glb(primitives: &str, indices: &[u8], extra: &str) -> Vec<u8> {
    let mut bin: Vec<u8> = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0].iter().flat_map(|c| c.to_le_bytes()).collect();
    bin.extend_from_slice(indices);
    let json = format!(
        concat!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],"meshes":[{{"name":"square","primitives":{}}}],"#,
            r#""accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},{{"bufferView":1,"componentType":5121,"count":4,"type":"SCALAR"}},{{"bufferView":1,"componentType":5123,"count":2,"type":"SCALAR"}}],"#,
            r#""bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":{}}}],"buffers":[{{"byteLength":{}}}]{}}}"#
        ),
        primitives,
        indices.len().max(4),
        bin.len(),
        extra
    );
    glb_of(&json, &bin)
}

/// The folder of the glb fixtures, and a fixture's file.
pub fn glb_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/test/fixtures/glb")
}

pub fn glb_file(name: &str) -> PathBuf {
    glb_dir().join(format!("{name}.glb"))
}
