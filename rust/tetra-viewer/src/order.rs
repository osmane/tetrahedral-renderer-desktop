//! The reading model's load preprocessing on the viewer's side (T3.4t1; docs/mimari/okuyan-model-olcek.md "3.1"): the
//! core's units of work on threads (`Threads`), the reading order of the recorded training data written beside its
//! arrays (`write_orders`), and the preprocessing of a large city without its mesh timed (`measure_report`). The order,
//! the groups and the unit are the core's (`tetra::reading`); nothing is decided here.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use tetra::grid::SceneMap;
use tetra::reading::{Bounds, Reading, Serial, Shape, Spread, read_order, side};
use tetra::scenes::{City, CityLayout};
use tetra::surface::prepare;

use crate::dataset::{Array, npy};
use crate::infer::read_npy;

/// The core's units of work on `n` threads, the calling thread waiting: a thread takes the next unit while there is
/// one, and the results are put back in the units' order. One thread runs them on the calling thread.
pub struct Threads(pub usize);

impl Spread for Threads {
    fn map<R: Send>(&mut self, units: usize, work: &(impl Fn(usize) -> R + Sync)) -> Vec<R> {
        let n = self.0.min(units);
        if n <= 1 {
            return (0..units).map(work).collect();
        }
        let next = AtomicUsize::new(0);
        let parts: Vec<Vec<(usize, R)>> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..n)
                .map(|_| {
                    s.spawn(|| {
                        let mut done = Vec::new();
                        loop {
                            let u = next.fetch_add(1, Ordering::Relaxed);
                            if u >= units {
                                break done;
                            }
                            done.push((u, work(u)));
                        }
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().expect("a unit of the reading order ends")).collect()
        });
        let mut slots: Vec<Option<R>> = (0..units).map(|_| None).collect();
        for (u, r) in parts.into_iter().flatten() {
            slots[u] = Some(r);
        }
        slots.into_iter().map(|r| r.expect("every unit ran")).collect()
    }
}

/// The bytes of a reading: its faces, triangles, boxes and unit, for the comparison of two runs and the hash.
pub fn reading_bytes(r: &Reading) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 * (r.faces.len() + r.triangles.len()) + 24 * r.levels.iter().map(Vec::len).sum::<usize>() + 28);
    out.extend(r.faces.iter().flat_map(|f| f.to_le_bytes()));
    out.extend(r.triangles.iter().flat_map(|t| t.to_le_bytes()));
    for level in &r.levels {
        out.extend(level.iter().flatten().flat_map(|x| x.to_le_bytes()));
    }
    out.extend(r.unit.to_le_bytes());
    out.extend(r.bounds.iter().flat_map(|x| x.to_le_bytes()));
    out
}

/// The arrays a directory of training data gets beside its own (`dataset::arrays`), every scene's with the standard
/// shape:
/// - `read_faces.npy` (i4, a face each): every scene's faces in reading order, by their numbers in the scene, where
///   `scene_faces` puts that scene's faces;
/// - `read_unit.npy` (f4, a scene each);
/// - `read_boxes.npy` (f4, a group each, 6 numbers: least corner, greatest): every scene's levels, the leaf level
///   first, scene after scene;
/// - `read_levels.npy` (i8): where each level's boxes start in `read_boxes`, and the end;
/// - `read_scene_levels.npy` (i8): where each scene's levels start in `read_levels`, and the end;
/// - `read_shape.npy` (i8, 3 numbers): the leaf group's triangles, a group's members and the top's most groups.
pub struct Orders {
    pub files: Vec<(&'static str, Array)>,
    pub scenes: usize,
    pub faces: usize,
    pub triangles: usize,
    pub groups: usize,
    /// Whether one thread gave every scene's reading byte for byte as `threads` did.
    pub same: bool,
}

/// The reading orders of a directory's scenes on `threads` threads, and again on one to compare.
pub fn orders_of(dir: &Path, threads: usize) -> Result<Orders, String> {
    let read = |name: &str| read_npy(&dir.join(name));
    let triangles = read("triangles.npy")?.f32s()?;
    let face_triangles = read("face_triangles.npy")?.i64s()?;
    let scene_faces = read("scene_faces.npy")?.i64s()?;
    let corners: &[[f32; 3]] = triangles.as_chunks::<3>().0;
    let shape = Shape::STANDARD;
    let (mut read_faces, mut units, mut boxes) = (Vec::<i32>::new(), Vec::<f32>::new(), Vec::<f32>::new());
    let (mut levels, mut scene_levels) = (vec![0i64], vec![0i64]);
    let mut same = true;
    for s in 0..scene_faces.len().saturating_sub(1) {
        let (f0, f1) = (scene_faces[s] as usize, scene_faces[s + 1] as usize);
        let (t0, t1) = (face_triangles[f0] as usize, face_triangles[f1] as usize);
        let starts: Vec<u32> = face_triangles[f0..=f1].iter().map(|&t| (t as usize - t0) as u32).collect();
        let scene = &corners[3 * t0..3 * t1];
        let r = read_order(scene, &starts, shape, &mut Threads(threads)).map_err(|e| format!("{}: scene {s}: {e}", dir.display()))?;
        same &= reading_bytes(&read_order(scene, &starts, shape, &mut Serial).map_err(|e| e.to_string())?) == reading_bytes(&r);
        read_faces.extend(r.faces.iter().map(|&f| f as i32));
        units.push(r.unit);
        for level in &r.levels {
            boxes.extend(level.iter().flatten());
            levels.push((boxes.len() / 6) as i64);
        }
        scene_levels.push((levels.len() - 1) as i64);
    }
    let le32 = |x: &[f32]| x.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let groups = boxes.len() / 6;
    let files = vec![
        ("read_faces.npy", Array { descr: "<i4", shape: vec![read_faces.len()], bytes: read_faces.iter().flat_map(|v| v.to_le_bytes()).collect() }),
        ("read_unit.npy", Array { descr: "<f4", shape: vec![units.len()], bytes: le32(&units) }),
        ("read_boxes.npy", Array { descr: "<f4", shape: vec![groups, 6], bytes: le32(&boxes) }),
        ("read_levels.npy", Array { descr: "<i8", shape: vec![levels.len()], bytes: levels.iter().flat_map(|v| v.to_le_bytes()).collect() }),
        ("read_scene_levels.npy", Array { descr: "<i8", shape: vec![scene_levels.len()], bytes: scene_levels.iter().flat_map(|v| v.to_le_bytes()).collect() }),
        ("read_shape.npy", Array { descr: "<i8", shape: vec![3], bytes: [shape.leaf, shape.members, shape.top].iter().flat_map(|&v| (v as i64).to_le_bytes()).collect() }),
    ];
    Ok(Orders { files, scenes: units.len(), faces: read_faces.len(), triangles: corners.len() / 3, groups, same })
}

/// The reading orders of a directory written beside its arrays; its row: the scenes, faces, triangles and groups,
/// whether one thread gave the same, the files' bytes and their FNV-1a 64 hash (each file's name, then its bytes).
pub fn write_orders(dir: &Path, threads: usize) -> Result<String, String> {
    let at = Instant::now();
    let orders = orders_of(dir, threads)?;
    let ms = at.elapsed().as_secs_f64() * 1e3;
    let mut all = Vec::new();
    for (name, a) in &orders.files {
        let bytes = npy(a);
        std::fs::write(dir.join(name), &bytes).map_err(|e| format!("{}: {e}", dir.join(name).display()))?;
        all.extend_from_slice(name.as_bytes());
        all.extend_from_slice(&bytes);
    }
    Ok(format!(
        "{} | {} | {} | {} | {} | {} | {} | {:016x} | {ms:.0}",
        dir.display(),
        orders.scenes,
        orders.faces,
        orders.triangles,
        orders.groups,
        if orders.same { "yes" } else { "NO" },
        all.len(),
        crate::labels::fnv64(&all)
    ))
}

/// The header of `write_orders`' rows.
pub const ORDERS_HEADER: &str = "directory | scenes | faces | triangles | groups | same on 1 thread | bytes | fnv-1a 64 | ms (both runs)";

/// The faces of a city without its mesh as the window's scene gives them (y up, `session::city_objects`;
/// `bare::prepare_load`, `infer::scene_faces`):
/// three corners a triangle in display coordinates and each face's first triangle. The objects are prepared on
/// `threads` threads, a run of them at a time, and only their faces are kept: a city of millions of blocks fits.
pub fn city_faces(blocks: u32, threads: usize) -> Result<(Vec<[f32; 3]>, Vec<u32>), String> {
    city_faces_of(blocks, threads).map(|(c, s, _)| (c, s))
}

/// A city's faces without its mesh: three corners a triangle, each face's first triangle (and the end), each face's
/// object.
pub type CityFaces = (Vec<[f32; 3]>, Vec<u32>, Vec<u32>);

/// `city_faces` with each face's object.
pub fn city_faces_of(blocks: u32, threads: usize) -> Result<CityFaces, String> {
    let city = City::boxes(CityLayout::ApartFloor, blocks, 1);
    let inputs = crate::session::city_objects(&city, crate::session::Up::Y);
    let map = {
        let points: Vec<[f64; 3]> = inputs.iter().flat_map(|o| o.positions.iter().copied()).collect();
        SceneMap::from_points(&points).map_err(|e| e.to_string())?
    };
    let (mut corners, mut starts, mut face_object) = (Vec::<[f32; 3]>::new(), vec![0u32], Vec::<u32>::new());
    let mut object = 0u32;
    const RUN: usize = 1 << 16;
    let mut inputs = inputs.into_iter();
    loop {
        let run: Vec<_> = inputs.by_ref().take(RUN).collect();
        if run.is_empty() {
            break;
        }
        let parts = Threads(threads).map(run.len().div_ceil(1024), &|u| {
            let (mut corners, mut sizes) = (Vec::<[f32; 3]>::new(), Vec::<(u32, bool)>::new());
            for input in &run[u * 1024..((u + 1) * 1024).min(run.len())] {
                let prepared = prepare(&map, input);
                let Some(s) = prepared.surface.as_deref() else { return Err(format!("{}: refused", input.name)) };
                let mut by_facet: Vec<Vec<usize>> = vec![Vec::new(); s.facets.len()];
                for (t, &f) in s.facet_of.iter().enumerate() {
                    if let Some(list) = by_facet.get_mut(f as usize) {
                        list.push(t);
                    }
                }
                for (k, list) in by_facet.iter().enumerate() {
                    for &t in list {
                        for v in s.triangles[t] {
                            corners.push(crate::camera::display_of(&s.vertices[v as usize]).map(|c| c as f32));
                        }
                    }
                    sizes.push((list.len() as u32, k + 1 == by_facet.len()));
                }
            }
            Ok((corners, sizes))
        });
        for part in parts {
            let (c, sizes) = part?;
            corners.extend(c);
            for (n, end) in sizes {
                starts.push(starts.last().expect("a start") + n);
                face_object.push(object);
                object += end as u32;
            }
        }
    }
    Ok((corners, starts, face_object))
}

/// The sides of a level's groups over the unit: the median and the largest, and the groups more than 4 times the
/// level's median.
fn level_row(level: &[Bounds], unit: f32) -> String {
    let mut sides: Vec<f32> = level.iter().map(side).collect();
    sides.sort_by(f32::total_cmp);
    let median = sides[(sides.len() - 1) / 2];
    let large = sides.iter().filter(|&&s| s > 4.0 * median).count();
    format!("{} ({:.1}, {:.0}, {large})", level.len(), median / unit, sides[sides.len() - 1] / unit)
}

/// The preprocessing of the apart city on a floor (seed 1) of each size, without its mesh (T3.4t1): the time on one
/// thread and on `threads`, whether the two readings are the same byte for byte, the levels and the unit. A row a size.
pub fn measure_report(sizes: &[u32], threads: usize) -> Result<(), String> {
    println!("T3.4t1: the reading model's load preprocessing (tetra::reading, {:?}); the apart city on a floor, seed 1, without its mesh", Shape::STANDARD);
    println!("blocks | triangles | faces | faces s | 1 thread ms | {threads} threads ms | ns a triangle ({threads}) | same | unit | levels: groups (median side / unit, largest / unit, groups over 4 medians)");
    for &blocks in sizes {
        let at = Instant::now();
        let (corners, starts) = city_faces(blocks, threads)?;
        let built = at.elapsed().as_secs_f64();
        let time = |spread: &mut dyn FnMut() -> Result<Reading, String>| -> Result<(Reading, f64), String> {
            let at = Instant::now();
            let r = spread()?;
            Ok((r, at.elapsed().as_secs_f64() * 1e3))
        };
        let (one, one_ms) = time(&mut || read_order(&corners, &starts, Shape::STANDARD, &mut Threads(1)).map_err(|e| e.to_string()))?;
        let one_bytes = reading_bytes(&one);
        drop(one);
        let (many, many_ms) = time(&mut || read_order(&corners, &starts, Shape::STANDARD, &mut Threads(threads)).map_err(|e| e.to_string()))?;
        let same = reading_bytes(&many) == one_bytes;
        let triangles = corners.len() / 3;
        let levels: Vec<String> = many.levels.iter().map(|l| level_row(l, many.unit)).collect();
        println!(
            "{blocks} | {triangles} | {} | {built:.1} | {one_ms:.0} | {many_ms:.0} | {:.1} | {} | {:.4} | {}",
            starts.len() - 1,
            many_ms * 1e6 / triangles as f64,
            if same { "yes" } else { "NO" },
            many.unit,
            levels.join("; ")
        );
    }
    Ok(())
}
