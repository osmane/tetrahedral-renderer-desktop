//! The streaming simulation of T3.6 (docs/mimari/akis-ve-pop-in.md "3."): on a record of the tet mesh camera it gives
//! the same rows on any number of threads (K4), every policy runs on every segment and parameter, and the streaming
//! path runs along the streets in its four segments. The pixel counts are made up from the record's parts (100 a
//! visible object), and so are the visibility model's lists (a face a visible object; T3.4d): the GPU's count and
//! lists are the measurement's (`--count-pixels`, `--model-sets`), not the test's.

use tetra::scenes::{City, CityLayout, PARCEL};
use tetra_viewer::labels::{self, CameraPath};
use tetra_viewer::measure::{STREAM_SPEED, load_with, stream_poses};
use tetra_viewer::motion::Gap;
use tetra_viewer::session::Up;
use tetra_viewer::stream::{self, Policy};

#[test]
fn the_simulation_of_a_record_is_the_same_on_any_number_of_threads() {
    let city = City::boxes(CityLayout::ApartFloor, 16, 1);
    let mut bytes = Vec::new();
    labels::export(&city, Gap::Envelope(0.01), &CameraPath::Walk { per: 4 }, 2, false, &mut bytes).expect("the export");
    let text = std::str::from_utf8(&bytes).expect("text");
    let record = labels::read(text).expect("the record reads back");
    let pixels: Vec<Vec<(u32, u32)>> = record
        .frames
        .iter()
        .map(|f| {
            let mut objects: Vec<u32> = f.parts.iter().map(|p| p.object).collect();
            objects.sort_unstable();
            objects.dedup();
            objects.into_iter().map(|o| (o, 100)).collect()
        })
        .collect();
    // Through the pixel file, as the command reads it.
    let hash = labels::fnv64(text.as_bytes());
    let pixels = stream::read_pixels(&stream::pixels_text(hash, &pixels), hash, record.frames.len()).expect("the pixel file reads back");
    let lists: Vec<Vec<(u32, u32)>> = pixels.iter().map(|f| f.iter().map(|&(o, _)| (o, 1)).collect()).collect();
    let (_, lists) = stream::read_model_sets(&stream::model_sets_text(hash, "made up", None, &lists), hash, record.frames.len()).expect("the model's file reads back");
    let policies: Vec<Policy> = Policy::ALL.iter().chain(&Policy::MODEL).copied().collect();
    let simulate = |threads| stream::simulate_with(&record, &pixels, &lists, &policies, &stream::BUDGETS, &stream::BANDWIDTHS, &stream::LATENCIES, threads);
    let (segments, rows) = simulate(1);
    assert_eq!(segments.iter().map(|s| s.frames.len()).collect::<Vec<_>>(), [4; 4]);
    let runs = policies.len() * stream::BUDGETS.len() * stream::BANDWIDTHS.len() * stream::LATENCIES.len();
    let live = segments.iter().filter(|s| s.largest > 0).count();
    assert!(live >= 3, "{live} segments see an object");
    assert_eq!(rows.len(), live * runs);
    assert_eq!(simulate(4), (segments.clone(), rows.clone()), "four threads");
    assert!(segments.iter().all(|s| s.unparted == 0), "the pixels are the parts'");
    for r in &rows {
        let o = &r.outcome;
        assert!(o.popin <= o.pixels && o.wasted <= o.loaded && o.popin_frames as usize <= segments[r.segment].frames.len());
        assert!(o.peak as f64 <= r.budget * segments[r.segment].largest as f64 + 0.5, "the budget holds");
    }
    // With the whole window ahead known, a budget of every set and the channel loading the largest in four frames
    // without a wait, V32 never pops in.
    for r in rows.iter().filter(|r| r.policy == Policy::Visible(32) && r.budget == 32.0 && r.bandwidth == 4 && r.latency == 0) {
        assert_eq!(r.outcome.popin, 0, "{}", segments[r.segment].name);
    }
    assert!(stream::rows_text(&record, &segments, &rows).lines().count() == rows.len() + 1);
}

#[test]
fn the_streaming_path_runs_along_the_streets() {
    let city = City::boxes(CityLayout::ApartFloor, 100, 1);
    let (session, _, _) = load_with(&city, Up::Y, Gap::Envelope(0.01));
    let poses = stream_poses(&session, &city).expect("a city of 10 x 10 parcels");
    let count = |name: &str| poses.iter().filter(|p| p.0 == name).count();
    assert_eq!([count("street"), count("corner"), count("past-buildings"), count("fast-turn")], [240, 110, 160, 60]);
    // A frame's step is STREAM_SPEED in the generator's units, the eye's height stays, the turns stand still.
    let map = session.world().map().expect("a mapping");
    let unit = {
        let a = map.to_grid(Up::Y.turn([0.0, 0.0, 1.5])).expect("in the grid");
        let b = map.to_grid(Up::Y.turn([PARCEL, 0.0, 1.5])).expect("in the grid");
        (b[0] - a[0]) as f64 / tetra::grid::S as f64 / PARCEL
    };
    for w in poses.windows(2) {
        let d = [0, 1, 2].map(|k| w[1].1[k] - w[0].1[k]);
        assert!(d[1].abs() < 1e-12, "the height stays");
        let step = d[0].hypot(d[2]) / unit;
        assert!(step < 1e-9 || (step - STREAM_SPEED).abs() < 1e-6, "a step of {step}");
    }
    let turn: Vec<f64> = poses.iter().filter(|p| p.0 == "fast-turn").map(|p| p.2).collect();
    assert!((turn[59] - turn[0] - 354.0).abs() < 1e-9, "six degrees a frame");
    // A city under 10 x 10 parcels has no streaming path.
    let small = City::boxes(CityLayout::ApartFloor, 81, 1);
    let (session, _, _) = load_with(&small, Up::Y, Gap::Envelope(0.01));
    assert!(stream_poses(&session, &small).is_none());
}
