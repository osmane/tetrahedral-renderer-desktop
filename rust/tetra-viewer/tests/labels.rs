//! The label record of the tet mesh camera (T3.1; docs/mimari/etiket-kaydi.md "6."): the same city and path give the
//! same bytes on any number of view threads (K4); the record reads back; every part is bound to a facet of the scene
//! and its source triangles; its rings and its visible cells bound the same area, and a part is whole iff that area is
//! its facet's. The areas are an oracle of the test alone (f64, independent of the record's keys). The record of the
//! training data has no cells (K68) and is otherwise the same.

use tetra::scenes::{City, CityLayout};
use tetra_viewer::labels::{self, CameraPath, PathPose, Record};
use tetra_viewer::motion::Gap;

/// The record of a path through a city on `threads` view threads, the envelope at w = 0.01 (K63), with the visible
/// cells (the area oracle reads them).
fn record_of(city: &City, path: &CameraPath, threads: usize) -> (Vec<u8>, labels::Timing) {
    record_with(city, path, threads, true)
}

fn record_with(city: &City, path: &CameraPath, threads: usize, cells: bool) -> (Vec<u8>, labels::Timing) {
    let mut out = Vec::new();
    let timing = labels::export(city, Gap::Envelope(0.01), path, threads, cells, &mut out).expect("the export");
    (out, timing)
}

fn sub(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Twice the signed area of a polygon along the unit normal n.
fn area2(polygon: &[[f64; 3]], n: &[f64; 3]) -> f64 {
    let o = polygon[0];
    (1..polygon.len().saturating_sub(1)).map(|k| dot(&cross(&sub(&polygon[k], &o), &sub(&polygon[k + 1], &o)), n)).sum()
}

/// The unit normal of a facet of the record and twice its area.
fn facet_area2(record: &Record, object: u32, facet: u32) -> ([f64; 3], f64) {
    let (normal, _) = record.objects[object as usize].facets[facet as usize];
    let n = normal.map(|c| c as f64);
    let length = dot(&n, &n).sqrt();
    let n = n.map(|c| c / length);
    let area = record.facet_triangles(object, facet).map(|(t, _)| area2(&t.map(|p| p.map(|c| c as f64)), &n)).sum();
    (n, area)
}

#[test]
fn the_record_is_the_same_on_any_number_of_view_threads_and_reads_back() {
    let city = City::boxes(CityLayout::ApartFloor, 16, 1);
    let path = CameraPath::Walk { per: 3 };
    let (bytes, timing) = record_of(&city, &path, 1);
    assert_eq!(timing.queries.len(), 12);
    assert_eq!(timing.bytes, bytes.len() as u64);
    assert_eq!(record_of(&city, &path, 3).0, bytes, "three view threads");
    assert_eq!(record_of(&city, &path, 1).0, bytes, "a second run");
    let record = labels::read(std::str::from_utf8(&bytes).expect("text")).expect("the record reads back");
    assert_eq!(record.scene, ["apart-floor", "16", "1", "e0.01"].map(String::from));
    assert_eq!((record.path.as_str(), record.frames.len(), record.objects.len()), ("walk", 12, 17));
    let [whole, partial] = check(&record);
    assert!(whole > 0 && partial > 0, "{whole} whole and {partial} partial parts");
    // The record of the training data: the same but the cells, which make it larger.
    let (training, _) = record_with(&city, &path, 2, false);
    let mut bare = labels::read(std::str::from_utf8(&training).expect("text")).expect("it reads back");
    assert!(!bare.cells && record.cells && training.len() < bytes.len());
    bare.cells = true;
    let mut celled = record.clone();
    celled.frames.iter_mut().flat_map(|f| &mut f.parts).for_each(|p| p.cells.clear());
    assert_eq!(bare, celled);
}

/// The checks of a record of an apart city on a floor (docs/mimari/etiket-kaydi.md "6."): no view failed and no cell is
/// unresolved; every part names a facet of its object, which owns it, and the facet's source triangles; its rings and
/// its cells bound the same area, whole iff that area is the facet's; the inputs of A, B and C count the parts. Returns
/// the whole and the partial parts.
fn check(record: &Record) -> [usize; 2] {
    assert_eq!(record.objects[0].name, "floor");
    assert!(record.objects.iter().all(|o| o.triangles.len() == 12 && o.kept.len() == 12 && o.facets.len() == 6), "boxes and the floor");
    let (mut whole, mut partial) = (0, 0);
    for (n, frame) in record.frames.iter().enumerate() {
        assert!(frame.failed.is_none() && frame.frustum.is_some(), "frame {n}");
        assert!(frame.unknown.is_empty(), "frame {n}: unresolved cells");
        for part in &frame.parts {
            let at = format!("frame {n}, object {} facet {}", part.object, part.facet);
            let object = &record.objects[part.object as usize];
            assert!((part.facet as usize) < object.facets.len(), "{at}");
            assert!(part.owners.contains(&(part.object, part.facet, part.inside)), "{at}: the seen owner is an owner");
            assert!(!part.rings.is_empty() && !part.cells.is_empty(), "{at}");
            // Bound to the facet's source triangles.
            let sources: Vec<u32> = record.facet_triangles(part.object, part.facet).map(|(_, input)| input).collect();
            assert!(!sources.is_empty() && sources.iter().all(|&t| (t as usize) < object.triangles.len()), "{at}");
            // The rings and the cells bound the same area; whole iff it is the facet's.
            let (normal, facet) = facet_area2(record, part.object, part.facet);
            let cells: f64 = part.cells.iter().map(|c| area2(c, &normal).abs()).sum();
            let rings: f64 = part.rings.iter().map(|r| area2(&r.iter().map(|c| c.position).collect::<Vec<_>>(), &normal)).sum::<f64>().abs();
            let close = |a: f64, b: f64| (a - b).abs() <= 1e-9 * facet.abs();
            assert!(close(cells, rings), "{at}: cells {cells}, rings {rings}");
            assert!(cells <= facet.abs() * (1.0 + 1e-9), "{at}");
            assert_eq!(part.whole, close(cells, facet.abs()), "{at}: whole, cells {cells} of {facet}");
            if part.whole {
                assert_eq!(part.rings.len(), 1, "{at}");
                whole += 1;
            } else {
                partial += 1;
            }
        }
        // The inputs of A, B and C (docs/mimari/etiket-kaydi.md "4.").
        let i = labels::inputs(record, frame);
        assert_eq!((i.a_facets, i.b_parts, i.c_whole + i.c_partial), (frame.parts.len(), frame.parts.len(), frame.parts.len()));
        assert_eq!(i.a_triangles, 2 * i.a_facets, "the facets of boxes are quads");
        assert_eq!(i.b_triangles, frame.parts.iter().map(|p| labels::fan_triangles(&p.cells)).sum::<usize>());
    }
    [whole, partial]
}

/// The first record of Faz 3 (T3.1): the apart city on a floor of 100 boxes, seed 1, the recorded walk of 300 poses on
/// 10 view threads; the same bytes on 1 view thread. Release only (~3 s).
#[test]
#[ignore = "the first record; release, --ignored"]
fn the_record_of_the_first_scene() {
    let city = City::boxes(CityLayout::ApartFloor, 100, 1);
    let (bytes, timing) = record_of(&city, &CameraPath::WALK, 10);
    assert_eq!(record_of(&city, &CameraPath::WALK, 1).0, bytes, "one view thread");
    let record = labels::read(std::str::from_utf8(&bytes).expect("text")).expect("the record reads back");
    assert_eq!((record.frames.len(), record.objects.len(), timing.failed), (300, 101, 0));
    let [whole, partial] = check(&record);
    println!("{} bytes, fnv-1a 64 {:016x}; {whole} whole and {partial} partial parts", bytes.len(), labels::fnv64(&bytes));
}

#[test]
fn a_path_of_poses_is_recorded_as_given_and_its_eyes_stop_at_the_walls() {
    // From above the city looking down, then down through it to the floor: the eye stops above a roof or the floor.
    let city = City::boxes(CityLayout::ApartFloor, 9, 2);
    let pose = |y: f64| PathPose { segment: "down".into(), at: [0.0, y, 0.0], yaw: 0.0, pitch: -89.0 };
    let path = CameraPath::Poses { name: "down".into(), poses: vec![pose(0.45), pose(-0.45)] };
    let (bytes, timing) = record_of(&city, &path, 2);
    let record = labels::read(std::str::from_utf8(&bytes).expect("text")).expect("the record reads back");
    assert_eq!((record.path.as_str(), record.frames.len(), timing.steps.len()), ("down", 2, 1));
    let [above, below] = [&record.frames[0], &record.frames[1]];
    assert_eq!(above.eye, tetra::grid::from_display([0.0, 0.45, 0.0]));
    assert!(below.eye[1] > tetra::grid::from_display([0.0, -0.45, 0.0])[1], "the step stopped at a surface");
    assert!(above.parts.len() > below.parts.len() && !below.parts.is_empty());
}

/// The objects a frame sees by their places in its scene: those whose parts cover some of the screen.
fn seen_objects(frame: &labels::FrameRecord) -> std::collections::BTreeSet<u32> {
    let mut area = std::collections::BTreeMap::new();
    for part in &frame.parts {
        *area.entry(part.object).or_insert(0.0) += tetra_viewer::dataset::screen_area(frame, &part.rings);
    }
    area.into_iter().filter(|&(_, a)| a > 0.0).map(|(o, _)| o).collect()
}

#[test]
fn an_edited_city_is_seen_from_the_records_eyes_and_its_hidden_objects_leave_the_view_as_it_was() {
    // T3.4g2: a frame of a city's record taken again with objects left out (`labels::export_edited`).
    let city = City::boxes(CityLayout::ApartFloor, 16, 1);
    let (bytes, _) = record_with(&city, &CameraPath::Walk { per: 3 }, 2, false);
    let record = labels::read(std::str::from_utf8(&bytes).expect("text")).expect("the record reads back");
    let edit = |removed: &[u32], frame: &labels::FrameRecord, threads: usize| {
        let mut out = Vec::new();
        labels::export_edited(&city, Gap::Envelope(0.01), removed, record.map, &[frame], threads, &mut out).map(|_| out)
    };
    // The objects that reach the scene's box stay: the floor and the tallest box (its top is the box's).
    let top = |o: &labels::ObjectRecord| o.positions.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    let tallest = (1..record.objects.len()).max_by(|&a, &b| top(&record.objects[a]).total_cmp(&top(&record.objects[b]))).expect("boxes") as u32;
    let (frame, hidden) = record
        .frames
        .iter()
        .map(|f| (f, (1..record.objects.len() as u32).filter(|o| *o != tallest && !seen_objects(f).contains(o)).collect::<Vec<_>>()))
        .max_by_key(|(_, h)| h.len())
        .expect("frames");
    assert!(hidden.len() >= 2, "a frame hides boxes: {hidden:?}");
    // Nothing left out: the frame as the record has it.
    let again = labels::read(std::str::from_utf8(&edit(&[], frame, 1).expect("the whole city")).expect("text")).expect("it reads back");
    assert_eq!((again.frames[0].eye, &again.frames[0].parts, again.frames[0].frustum), (frame.eye, &frame.parts, frame.frustum));
    // The hidden boxes left out: the same objects are seen, by their places in the record, on any number of threads.
    let bytes = edit(&hidden, frame, 1).expect("the edit");
    assert_eq!(edit(&hidden, frame, 3).expect("the edit"), bytes, "three view threads");
    let edited = labels::read(std::str::from_utf8(&bytes).expect("text")).expect("it reads back");
    assert_eq!(edited.objects.len(), record.objects.len() - hidden.len());
    let kept: Vec<u32> = (0..record.objects.len() as u32).filter(|o| !hidden.contains(o)).collect();
    let seen: std::collections::BTreeSet<u32> = seen_objects(&edited.frames[0]).into_iter().map(|o| kept[o as usize]).collect();
    assert_eq!(seen, seen_objects(frame));
    // The tallest box sets the scene's box: without it the mapping moves and the edit fails.
    let refused = edit(&[tallest], frame, 1).expect_err("the mapping moves");
    assert!(refused.to_string().contains("mapping"), "{refused}");
}
