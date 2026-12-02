//! Native desktop viewer of the tetra core (docs/mimari/kabuk.md).
//!
//! Usage: tetra-viewer [options]                   the window
//!        tetra-viewer --measure-core [boxes...] [--view-threads <n>] [scene]
//!                                                 the core without a window (default 200 800 1600; the views on 1, 2,
//!                                                 4, 6, 10 and 12 view threads, or on n alone); then the
//!                                                 measurement of the cells while the gap is off
//!        tetra-viewer --measure-draw [boxes...] [scene]
//!                                                 the filling of the draw data alone
//!        tetra-viewer --measure-cells [boxes...] [scene]
//!                                                 the city in each of the City panel's cells alone (default 1600 for
//!                                                 the apart city, else 200): the load, a box's step, 200 boxes' step
//!                                                 in one frame, the draw data; the cells refuse a gap that is on
//!        tetra-viewer --measure-envelope [boxes...] [--layout <name>] [--widths <w,...>] [--cells-at <boxes,...>]
//!                     [--no-cities] [--no-clutter] [--no-cells]
//!                                                 the base measurement of the envelope (T1.13; default 200 800 1600,
//!                                                 w 0.03,0.1,0.3, cells at 200): cities and the general overlap scene
//!                                                 in a single world, the city in 1, 4 and 12 cells; each part may be
//!                                                 left out
//!        tetra-viewer --measure-shells [--view-threads <n>]
//!                                                 the measurement of T1.17: the standard scene and the general
//!                                                 overlap scene in a single world and 4 cells, on n threads (default
//!                                                 the window's): a body's step, k bodies' frame, its shells' stages
//!        tetra-viewer --measure-plans                the measurement of T1.19: the standard scene's 200 boxes stepping
//!                                                 together on one thread, the mesh operations' plans and writes
//!        tetra-viewer --measure-view [boxes...] [--view-threads <n>] [--no-clutter] [scene]
//!                                                 the measurement of T1.25a: the camera views of the city (default
//!                                                 200 800 1600) from the four eyes and of the general overlap scene
//!                                                 from the cube's corners, on n threads (default 10) by their phases
//!                                                 and on one thread by their parts (the core's probe)
//!        tetra-viewer --measure-writes [--view-threads <n>]
//!                                                 the measurement of T1.22c: the standard scene's 200 boxes stepping
//!                                                 together, the units of the mesh's writing on the mesh and on
//!                                                 layers on n threads (default the window's), with their conflicts
//!        tetra-viewer --measure-neighbours         the measurement of T1.26a: the motions that rewrite the shells
//!                                                 beside them (the standard scene's "Oynat" and 10 passing boxes,
//!                                                 the general overlap scene's walk of 10 and 50 bodies), the shells'
//!                                                 removals and placements by the core's unit probe, their facets;
//!                                                 the same motions in 2 x 2 cells (T1.26b)
//!        tetra-viewer --measure-limits [boxes...] [scene]
//!                                                 the limits of a large city (T1.31; default the apart city without
//!                                                 the gap, 1600 6400 25600 102400): the load, the mesh, a few boxes'
//!                                                 steps, the window's draw data and its largest array; a load over
//!                                                 300 s ends the list
//!        tetra-viewer --measure-walk [boxes...] [--view-threads <n>] [scene]
//!                                                 the recorded walk of the roaming camera (T1.32b; default 200, 10
//!                                                 view threads): 300 free eyes along a street, up over the city, into
//!                                                 the middle box and out of it, the view of each
//!        tetra-viewer --export-labels <file> [boxes] [--seed <n>] [--path walk|stream|roam|streets|<poses.txt>]
//!                     [--per <n>]
//!                     [--cells] [--clutter]
//!                     [--view-threads <n>] [--layout <name>] [--gap <mode>]
//!                                                 the label record of the tet mesh camera (T3.1;
//!                                                 docs/mimari/etiket-kaydi.md): default the apart city on a floor of
//!                                                 100 boxes, seed 1, the envelope at w = 0.01, the recorded walk with
//!                                                 its eyes stopping at the walls (--per poses a segment, default 75),
//!                                                 10 view threads; stream is the streaming path along the streets
//!                                                 (T3.6, 570 poses); a file of poses has a line x y z yaw pitch
//!                                                 [segment] a pose. --cells writes the visible cells too (the draw
//!                                                 data of B and C, not training data; K68). roam is the path of the
//!                                                 training data (T3.4a): a walk and random poses from the seed, --per
//!                                                 a half (default 150); streets the street-level walk of the stream
//!                                                 model's big city (T3.4f6, K85), --per its poses (default 300).
//!                                                 --clutter takes the general overlap scene of
//!                                                 the training data instead of the city (boxes are then its small
//!                                                 bodies, default 32). Prints the times, the file's hash and the inputs
//!                                                 of A, B and C read back from it
//!        tetra-viewer --export-training <dir> [--kinds city,clutter,bigcity] [--train <n>|<kind>=<n>,…] [--test <n>]
//!                     [--poses <n>] [--view-threads <n>]
//!                                                 the training data of the model (T3.4a, K75, K77;
//!                                                 docs/mimari/model.md "1."): n training scenes of each kind or of
//!                                                 the kinds named (default the kinds city and clutter;
//!                                                 city=8,clutter=32,bigcity=8) and n test scenes of each (default 2):
//!                                                 the apart city on a floor of 100 boxes and the general overlap scene
//!                                                 of 32 small bodies, each seen along its roam, and the stream model's
//!                                                 big city (K85), the apart city on a floor of 1,600 boxes, seeds from
//!                                                 101, seen along its streets; n poses a scene (default 300) on n view
//!                                                 threads (default 10); the records under <dir>/records, the arrays of
//!                                                 each split under <dir>/train and <dir>/test
//!        tetra-viewer --export-session <dir> <k>|test|score [--cells <cell>,…] [--scenes <n>] [--poses <n>]
//!                     [--concave <n>] [--view-threads <n>]
//!                                                 the data of a set of the session training (T3.4j, K87;
//!                                                 docs/mimari/oturumlu-egitim.md): session k's new scenes (arrays under
//!                                                 <dir>/train and, a quarter, <dir>/fresh), the fixed test (<dir>/test)
//!                                                 or the scenes that only score (<dir>/score), the seeds from the set
//!                                                 and the cell. Cells: city<boxes> (the apart city on a floor) and
//!                                                 clutter[<bodies>] (the general overlap scene, a quarter of its small
//!                                                 bodies concave or --concave of them); default city100, city300,
//!                                                 city500, city1600 and clutter, 8 scenes of a city and 32 of the
//!                                                 clutter with 600 poses in a session, 2 of each with 300 in the test;
//!                                                 the scoring has city6400, city25600 (one each, along its streets)
//!                                                 and clutter200 (two), 300 poses. A scene is seen along the mix of
//!                                                 K87: the streets, the low flight, from afar and the roam. --scenes
//!                                                 and --poses make a smaller set. Prints each scene's row, each
//!                                                 split's arrays and the queries' times by cell and kind of pose
//!        tetra-viewer --measure-paths <record> [--runs <n>] [--backend dx12|vulkan]
//!                                                 the drawing paths of Faz 3 with the record's perfect labels (T3.2a;
//!                                                 docs/mimari/hiz-payi.md): every frame drawn off the screen at
//!                                                 1920 x 1080 by the classic path, A, B and the lower bound of C, timed
//!                                                 on the GPU (the median of n runs, default 7) and compared with the
//!                                                 teacher's image
//!        tetra-viewer --count-pixels <record> <pixels> [--backend dx12|vulkan]
//!                                                 the pixels of each object in the teacher's image of every frame of
//!                                                 the record (T3.6; docs/mimari/akis-ve-pop-in.md), written to a file
//!                                                 bound to the record
//!        tetra-viewer --simulate-stream <record> <pixels> [--out <rows.tsv>] [--threads <n>] [--bandwidth <frames>]
//!                     [--latency <frames>] [--model <sets>]
//!                                                 the streaming simulation of T3.6: the policies Z0-Z3, V<k> and T<d>
//!                                                 on every segment of the record's path by budget, bandwidth and
//!                                                 latency; prints the pop-in by budget at one bandwidth and latency
//!                                                 (default 16 and 2) and the pay of perfect visibility at all, and
//!                                                 writes every run's row to the file; --model adds the policies
//!                                                 M<d>+8 of the model's lists (--model-sets; T3.4d), those of its d
//!                                                 alone if the lists are of predicted poses
//!        tetra-viewer --reader-parity <export dir> [--verbose] [--stages] [--spread <ms>] [--backend dx12|vulkan]
//!                                                 the reading model on the GPU (T3.4r2, K123;
//!                                                 docs/mimari/okuyan-model-cikarim.md "5."): the test views
//!                                                 tools/train/reader.py --export answered with PyTorch, asked again in
//!                                                 WGSL; by cell the views whose reads and lists are the same, the
//!                                                 largest logit difference and the GPU time (every view with
//!                                                 --verbose; the first view of each cell by dispatch with --stages).
//!                                                 --spread asks each view as a window's frames do (K124): a part
//!                                                 of the query a submission, each within that many ms on the GPU
//!        tetra-viewer --infer <split dir> <export dir> [--runs <n>] [--all] [--view <k>] [--backend dx12|vulkan]
//!                     [--dump <dir>] [--dump-features]
//!                                                 the visibility model on the GPU (T3.4c; docs/mimari/model.md "3."):
//!                                                 the views the training tool exported (tools/train/visibility.py
//!                                                 --export) queried in WGSL and compared with PyTorch's candidates,
//!                                                 features, scores and lists; each view timed n times back to back
//!                                                 (default 5), the median kept. --all queries every view of the split
//!                                                 and reports the GPU's lists only (accuracy, sizes, times); --view
//!                                                 prints view k's measure at every tier, as the AI view's line gives it
//!                                                 (T3.4e2); --dump writes the GPU's candidates and scores of every view
//!                                                 queried (and their features with --dump-features) as numpy arrays:
//!                                                 the scorer of the hard examples and the lists of equal length
//!                                                 (T3.4j; K96, K98)
//!        tetra-viewer --levels-parity <export dir> [--verbose] [--backend dx12|vulkan]
//!                                                 the reading model of many levels on the GPU (T3.4t3;
//!                                                 docs/mimari/okuyan-model-cikarim.md "9."): the test views
//!                                                 tools/train/reader.py --export answered with PyTorch, asked again;
//!                                                 by cell the views whose reads, openings and lists are the same, the
//!                                                 largest logit difference and the query's time
//!        tetra-viewer --levels-measure <export dir> [blocks|glb file...] [--threads <n>] [--backend dx12|vulkan]
//!                                                 the same model on the apart city on a floor without its mesh
//!                                                 (default 40000 100000 1000000 10000000 blocks; T3.4t4) or a glb
//!                                                 file: the load, and by pose the query's time, rows, reads, openings
//!                                                 and list, and the z-buffer's identity image's measure
//!        tetra-viewer --levels-zcheck <export dir> <dir>[,<dir>...] [--cells <cell>,...] [--every <n>] [--backend ...]
//!                                                 the z-buffer's identity image beside the tet mesh camera (K135): on
//!                                                 recorded scenes of the cells (default city6400,city25600), every
//!                                                 n-th view (default 10), K73's correct area and the listed share of
//!                                                 the pixels by cell
//!        tetra-viewer --record-arrays <record> <dir>  the arrays of the training data from one label record
//!        tetra-viewer --reading-order <dir>[,<dir>...] [--threads <n>]
//!                                                 the reading model's load preprocessing of directories of training
//!                                                 data (T3.4t1; docs/mimari/okuyan-model-olcek.md "3.1"): every
//!                                                 scene's reading order, groups' boxes and unit written beside its
//!                                                 arrays (read_*.npy) on n threads (default the window's), each
//!                                                 scene's again on one thread to compare; a row a directory
//!        tetra-viewer --measure-order [blocks...] [--threads <n>]
//!                                                 the same preprocessing of the apart city on a floor without its
//!                                                 mesh (default 100000 1000000 10000000 blocks) timed on one thread
//!                                                 and on n (default 10), the two readings compared
//!        tetra-viewer --edit-views <record> <edits> <dir> [--jobs <n>] [--view-threads <n>]
//!                                                 frames of a city's record seen again with objects left out (T3.4g2,
//!                                                 T3.4g3): an edit a line of a name, a frame and the places of the
//!                                                 objects left out; the scene's mapping must stay. The arrays of the
//!                                                 edited scenes, one frame each, and a row an edit: the tet camera's
//!                                                 visible objects before and after, those that came and left;
//!                                                 n edits at once (default as many as the cores), each view on n
//!                                                 threads (default 1)
//!        tetra-viewer --record-pose <record> <frame>  the window's options that load a record's scene (a city or the
//!                                                 general overlap scene) and set the camera of one of its frames (a
//!                                                 shot at a training view; T3.4e2)
//!        tetra-viewer --model-sets <record> <export> <file> [--threshold <t>] [--weighted | --weight <w>] [--predict <d>]
//!                     [--backend dx12|vulkan]
//!                                                 the visibility model's list of every frame of a record, as objects
//!                                                 and the faces listed of each (--weighted: the sum of score x box
//!                                                 share; --weight faces|area|chance|peak, T3.4d2); of the stream's
//!                                                 model (T3.4f) its objects and their expected visible area
//!                                                 (--weight expected, the default, or box: score x box share), for
//!                                                 --simulate-stream --model (T3.4d). --predict queries the model at
//!                                                 the poses predicted for M<d>+8 instead of the path's (T3.4d4): each
//!                                                 from the two poses known d + 8 frames before it, at a constant
//!                                                 velocity; prints the prediction's error by segment
//!
//! The scene of a measurement: --layout <name> (default sunk) and --gap <mode> (default e0.1): the standard scene
//! (K32; docs/mimari/zarf-hizi.md "2."), the gap given before the objects; --layout apart --gap off gives the rows of
//! the measurements before it.
//!
//! Options of the window:
//!   --city <boxes>            load a city at the start
//!   --seed <n>                its seed (default 1)
//!   --clutter <bodies>        load the general overlap scene of the training data instead, with this many small
//!                             bodies and the seed --seed, as the Scene panel loads it (T3.4e3; with --shot too)
//!   --concave <n>             with --clutter: n of its small bodies are concave (default 0; the session training's
//!                             scenes have a quarter of them concave, T3.4j)
//!   --layout <name>           its layout: apart (default), grounded, sunk, grounded-tiles, sunk-tiles, apart-floor
//!   --cells <n>               the cells it is loaded into, as the City panel chooses them: 1 (default), 2, 4, 6, 12
//!   --points <n>              random scene points built on it (with --shot)
//!   --glb <file.glb>          open a glb file at the start as the scene; with --city, or with --measure-frame, its
//!                             objects are added to the city (with --shot too)
//!   --show <layers>           the layers that are on at the start, by commas: surfaces, edges, marked,
//!                             constraints, curves, vertices, view, cells (default: all but cells)
//!   --model <dir>             the export of the reading model (tools/train/reader.py --export; T3.4r2, K123): the
//!                             AI view's model at the start, as its panel loads one (docs/mimari/yapay-zeka-gorusu.md)
//!   --ai-view <mode>          the AI view's mode at the start: off (default), model (the faces the model lists for
//!                             the tet mesh camera instead of the layers), exact (the faces the last view sees), diff
//!   --ai-threshold <t>        the AI view's threshold instead of the model's first tier's (or its own, without tiers)
//!   --no-training-frame       looking through the camera, the AI view keeps the scene's aspect instead of 16:9
//!   --ai-budget <ms>          the model's view spreads a long query over frames, each taking this much of it on the
//!                             GPU at most, and draws the last list that ended meanwhile (K124; a person's window does
//!                             so with 8 ms; a script's frames wait for their queries unless this is given)
//!   --ai-wait                 a frame waits for its query, as a script's does (the panel's "Sorguyu bekle")
//!   --load-model <dir>        with --shot: after the scene is loaded, the AI view's panel loads this model (again
//!                             for each; T3.4e)
//!   --edge-color degree       the edges by their degree
//!   --marked-color object     the marked faces by their object
//!   --clip <axis>:<place>     the clip plane: x, y or z, and its place from -0.5 to 0.5
//!   --distance <factor>       the camera's distance, 1 fits the cube (default)
//!   --shot <file.png>         the script that loads the scene, writes a frame of it and exits
//!   --no-mesh                 the scene opens without its tet mesh, as a person's window opens it (T1.38; with
//!                             --shot, a frame of the scene before its mesh); a script builds it at once otherwise
//!   --zbuffer                 the window's camera is the roaming z-buffer camera (T1.38b), where the free camera is
//!   --zbuffer-at <x>,<y>,<z>  its place in display coordinates instead, looking along --zbuffer-look <yaw>,<pitch>
//!   --out-of-mesh             with --shot: a step leaves the middle object out of the mesh (the tests' hook)
//!   --gap <mode>              the Gap section's mode at the start: off, 0 (the cut triangles left out), 1 to 6
//!                             (a cell level), or e<width> (the envelope, e.g. e0.03); without it a person's window
//!                             opens with e0.1 and a script with off (K101)
//!   --eye <vertex>            with --shot: the eye of the tet mesh camera, a vertex; its view is taken
//!   --eye-at <x>,<y>,<z>      with --shot, instead: a free eye at a display position (the cube is [-0.5, 0.5]^3),
//!                             as the Camera view panel's roaming puts it (T1.32b)
//!   --measured-eye <name>     with --shot, instead: one of the measurement's cameras: corner, roof, street, above
//!   --look <yaw>,<pitch>      the camera's look by hand, in degrees (default: at the cube's centre)
//!   --view-angle <degrees>    the camera's vertical angle (default 60)
//!   --view-aspect <ratio>     the camera's width to height ratio (default 1.78)
//!   --through                 the window looks through the camera
//!   --compare                 the view is compared with the GPU and the line is printed
//!   --live                    with --shot: the view follows the changes, as it does when a person runs the window
//!   --time-frames <n>         with --shot: n frames' intervals, then n frames' model pass on the GPU (with the AI
//!                             view on, its model asked every frame), printed before the frame is written (T3.4c2);
//!                             with --ai-budget the model is asked again as each answer ends, and the answers' frames
//!                             and times are printed instead of the pass (K124)
//!   --backend dx12|vulkan     the graphics API under wgpu (default: wgpu chooses)
//!   --no-vsync                present without waiting for the display
//!   --hide-panels             the two panels start hidden, as their tabs hide them: the scene has the window to itself
//!   --group <name>            the group of sections the panels start at: view, motion or tools (or gorus, hareket,
//!                             araclar; with --shot, to see a section of another group than the first)
//!   --language en|tr          the language of the interface (K136): a script's window is English without it, a
//!                             person's is as the panels were left
//!   --view-threads <n>        the threads the camera views trace their wedges on, the core thread one of them
//!                             (default: the logical processors but two)
//!   --measure-frame <boxes>   the script that measures the frame in a city, then exits (no vsync but in its last phase);
//!                             the city is the standard scene unless --layout and --gap say otherwise
//!   --measure-sequence <name> the script that measures the frame while a motion sequence of the core plays to its end
//!                             (pass-between, ..., box-in-box; no vsync), then exits
//!   --panic-test              the script that makes the core thread panic
//!   --panic-test-cell         the script that makes the thread of a cell panic, in a city of two cells
//!   --panic-test-main         a panic of the main thread, before the window opens
//!   --capture <file.png>      write the last frame of a script to a file
//!   --gpu-buffer-limit <MB>   the largest buffer of the draw data, below the card's own (T1.31): an array over it is
//!                             not drawn and the log tells it

use tetra_viewer::app::{self, Options, Script, ShotView};
use tetra_viewer::session::{Cells, Eye};
use tetra::scenes::{CityLayout, MotionKind};
use tetra_viewer::gpu::{Backend, Layers, Look};
use tetra_viewer::motion::Gap;
use tetra_viewer::measure::Setup;
use tetra_viewer::labels::{self, CameraPath, SceneSource};
use tetra_viewer::{dataset, infer, measure, order, paths, pool, record, stream};

/// A gap mode of the command line: off, a cell level 0 to 6, or e<width> for the envelope.
fn gap_of(mode: &str) -> Option<Gap> {
    match mode.strip_prefix('e') {
        _ if mode == "off" => Some(Gap::Off),
        Some(width) => width.parse().ok().filter(|&w: &f64| w > 0.0).map(Gap::Envelope),
        None => mode.parse().ok().filter(|&d| d <= 6).map(Gap::Level),
    }
}

/// A layout of the command line by its name.
fn layout_of(name: &str) -> Option<CityLayout> {
    CityLayout::EVERY.iter().copied().find(|l| l.name() == name)
}

/// A list of numbers separated by commas.
fn list_of<T: std::str::FromStr>(text: &str) -> Option<Vec<T>> {
    text.split(',').map(|x| x.trim().parse().ok()).collect()
}

/// The measurements without a window: their sizes, scene and options (the usage at the top).
fn measure(mode: &str, args: &[String]) -> Result<(), String> {
    // The limits are those of the city the City panel starts with, unless the command line says otherwise.
    let start = if mode == "--measure-limits" { Setup { layout: CityLayout::Apart, gap: Gap::Off } } else { Setup::STANDARD };
    let (mut setup, mut sizes) = (start, Vec::new());
    let (mut counts, mut widths, mut cells_at, mut clutter, mut cities) = (measure::VIEW_THREADS.to_vec(), measure::WIDTHS.to_vec(), vec![200], true, true);
    let mut threads = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().unwrap_or_default();
        match arg.as_str() {
            "--view-threads" => {
                counts = value().parse().ok().filter(|&n| n >= 1).into_iter().collect();
                threads = counts.first().copied();
            }
            "--layout" => setup.layout = layout_of(&value()).ok_or("unknown layout")?,
            "--gap" => setup.gap = gap_of(&value()).ok_or("a gap mode is off, 0 to 6 or e<width>")?,
            "--widths" => widths = list_of(&value()).ok_or("--widths takes widths separated by commas")?,
            "--cells-at" => cells_at = list_of(&value()).ok_or("--cells-at takes box counts separated by commas")?,
            "--no-clutter" => clutter = false,
            "--no-cells" => cells_at.clear(),
            "--no-cities" => cities = false,
            n => sizes.push(n.parse().map_err(|_| format!("unknown option {n}"))?),
        }
    }
    if sizes.is_empty() {
        sizes = match mode {
            "--measure-cells" if setup.layout == CityLayout::Apart => vec![1600],
            "--measure-cells" => vec![200],
            "--measure-limits" => vec![1600, 6400, 25600, 102400],
            "--measure-walk" => vec![200],
            _ => vec![200, 800, 1600],
        };
    }
    match mode {
        "--measure-core" => measure::core_report(setup, &sizes, &counts),
        "--measure-cells" => measure::cells_report(setup, &sizes),
        "--measure-envelope" => measure::envelope_report(setup.layout, if cities { &sizes } else { &[] }, &widths, &cells_at, clutter),
        "--measure-shells" => measure::shells_report(threads.unwrap_or_else(pool::default_threads)),
        "--measure-plans" => measure::plans_report(),
        "--measure-writes" => measure::writes_report(threads.unwrap_or_else(pool::default_threads)),
        "--measure-view" => measure::view_parts_report(setup, &sizes, threads.unwrap_or(10), clutter),
        "--measure-neighbours" => measure::neighbours_report(),
        "--measure-limits" => measure::limits_report(setup, &sizes),
        "--measure-walk" => measure::walk_report(setup, &sizes, threads.unwrap_or(10)),
        _ => measure::draw_report(setup, &sizes),
    }
    Ok(())
}

/// A script without a window that takes the command line after its option.
type Headless = fn(&[String]) -> Result<(), String>;

/// The label record of the tet mesh camera (T3.1; the usage at the top): the record is written, read back and reported.
fn export_labels(args: &[String]) -> Result<(), String> {
    let mut args = args.iter();
    let file = args.next().filter(|f| !f.starts_with("--")).ok_or("--export-labels takes the record's file first")?.clone();
    let (mut layout, mut gap, mut boxes, mut seed, mut threads, mut path) = (CityLayout::ApartFloor, Gap::Envelope(0.01), None, 1, 10, CameraPath::WALK);
    let (mut per, mut cells, mut clutter) = (None, false, false);
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().unwrap_or_default();
        match arg.as_str() {
            "--layout" => layout = layout_of(&value()).ok_or("unknown layout")?,
            "--gap" => gap = gap_of(&value()).ok_or("a gap mode is off, 0 to 6 or e<width>")?,
            "--seed" => seed = value().parse().map_err(|_| "--seed takes a number")?,
            "--view-threads" => threads = value().parse().ok().filter(|&n| n >= 1).ok_or("--view-threads takes a count")?,
            "--per" => per = Some(value().parse().ok().filter(|&n| n >= 1).ok_or("--per takes a count")?),
            "--cells" => cells = true,
            "--clutter" => clutter = true,
            "--path" => {
                let p = value();
                path = if p == "walk" {
                    CameraPath::WALK
                } else if p == "stream" {
                    CameraPath::Stream
                } else if p == "roam" {
                    CameraPath::Roam { poses: 300 }
                } else if p == "streets" {
                    CameraPath::Streets { poses: 300 }
                } else {
                    let text = std::fs::read_to_string(&p).map_err(|e| format!("{p}: {e}"))?;
                    let name = std::path::Path::new(&p).file_stem().map_or("poses".into(), |s| s.to_string_lossy().replace(char::is_whitespace, "-"));
                    CameraPath::Poses { name, poses: labels::path_of_text(&text).map_err(|e| format!("{p}: {e}"))? }
                };
            }
            n => boxes = Some(n.parse().map_err(|_| format!("unknown option {n}"))?),
        }
    }
    match (per, &path) {
        (Some(per), CameraPath::Walk { .. }) => path = CameraPath::Walk { per },
        (Some(per), CameraPath::Roam { .. }) => path = CameraPath::Roam { poses: 2 * per },
        (Some(per), CameraPath::Streets { .. }) => path = CameraPath::Streets { poses: per },
        _ => {}
    }
    let source = if clutter {
        SceneSource::Clutter { bodies: boxes.unwrap_or(labels::CLUTTER_BODIES), concave: 0, seed }
    } else {
        SceneSource::City(tetra::scenes::City::boxes(layout, boxes.unwrap_or(100), seed))
    };
    let created = std::fs::File::create(&file).map_err(|e| format!("{file}: {e}"))?;
    let mut out = std::io::BufWriter::new(created);
    let timing = labels::export(source, gap, &path, threads, cells, &mut out).map_err(|e| format!("{file}: {e}"))?;
    drop(out);
    let bytes = std::fs::read(&file).map_err(|e| format!("{file}: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|e| format!("{file}: {e}"))?;
    let record = labels::read(&text).map_err(|e| format!("{file} does not read back: {e}"))?;
    labels::print_report(&file, threads, &timing, &record, labels::fnv64(text.as_bytes()));
    Ok(())
}

/// The training data of the model (T3.4a; the usage at the top): every scene's record under <dir>/records, then the
/// arrays of the training and of the test scenes under <dir>/train and <dir>/test.
fn export_training(args: &[String]) -> Result<(), String> {
    let mut args = args.iter();
    let dir = args.next().filter(|f| !f.starts_with("--")).ok_or("--export-training takes the directory first")?.clone();
    let mut plan = dataset::Plan::default();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().unwrap_or_default();
        let count = |v: String, what: &str| v.parse::<u64>().ok().filter(|&n| n >= 1).ok_or(format!("{what} takes a count"));
        match arg.as_str() {
            "--kinds" => plan.kinds = value().split(',').map(|w| dataset::Kind::of(w).ok_or(format!("unknown kind {w}"))).collect::<Result<_, _>>()?,
            "--train" => {
                let v = value();
                if !v.contains('=') {
                    plan.train = [count(v, "--train")?; 3];
                } else {
                    for word in v.split(',') {
                        let (kind, n) = word.split_once('=').ok_or("--train takes <n> or <kind>=<n>,…")?;
                        let kind = dataset::Kind::of(kind).ok_or(format!("unknown kind {kind}"))?;
                        plan.train[kind.index()] = count(n.to_string(), "--train")?;
                    }
                }
            }
            "--test" => plan.test = count(value(), "--test")?,
            "--poses" => plan.poses = count(value(), "--poses")? as usize,
            "--view-threads" => plan.threads = count(value(), "--view-threads")? as usize,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let dir = std::path::PathBuf::from(dir);
    let records = dir.join("records");
    std::fs::create_dir_all(&records).map_err(|e| format!("{}: {e}", records.display()))?;
    let start = std::time::Instant::now();
    println!("{}", dataset::SCENE_HEADER);
    for split in dataset::SPLITS {
        let mut read = Vec::new();
        for (name, source) in plan.scenes(split) {
            let (bytes, timing) = plan.record(source).map_err(|e| format!("{name}: {e}"))?;
            let file = records.join(format!("{name}.txt"));
            std::fs::write(&file, &bytes).map_err(|e| format!("{}: {e}", file.display()))?;
            let hash = labels::fnv64(&bytes);
            let text = String::from_utf8(bytes).map_err(|e| format!("{name}: {e}"))?;
            let record = labels::read(&text).map_err(|e| format!("{name} does not read back: {e}"))?;
            println!("{}", dataset::scene_row(split, &name, &record, &timing, hash));
            read.push((name, record));
        }
        let t = std::time::Instant::now();
        let data = dataset::arrays(&read)?;
        let out = dir.join(split);
        let (bytes, hash) = dataset::write_dir(&data, &out).map_err(|e| format!("{}: {e}", out.display()))?;
        println!("{}", dataset::split_row(split, &data.counts, bytes, hash, t.elapsed().as_secs_f64() * 1e3));
    }
    println!("all | {:.1} s   ({} view threads)", start.elapsed().as_secs_f64(), plan.threads);
    Ok(())
}

/// The data of a set of the session training (T3.4j; the usage at the top): every scene's record under <dir>/records,
/// then the arrays of each of the set's splits under <dir>/<split>.
fn export_session(args: &[String]) -> Result<(), String> {
    use dataset::{Cell, Set};
    let mut args = args.iter();
    let dir = args.next().filter(|f| !f.starts_with("--")).ok_or("--export-session takes the directory first")?.clone();
    let set = match args.next().map(String::as_str) {
        Some("test") => Set::Test,
        Some("score") => Set::Score,
        Some(k) => Set::Session(k.parse().ok().filter(|k| (1..900).contains(k)).ok_or("--export-session takes a session from 1 to 899, test or score")?),
        None => return Err("--export-session takes a session from 1 to 899, test or score".into()),
    };
    let mut plan = dataset::SessionPlan::new(set);
    let mut concave = None;
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().unwrap_or_default();
        let count = |v: String, what: &str| v.parse::<u64>().ok().filter(|&n| n >= 1).ok_or(format!("{what} takes a count"));
        match arg.as_str() {
            "--cells" => plan.cells = value().split(',').map(|w| Cell::of(w).ok_or(format!("unknown cell {w}"))).collect::<Result<_, _>>()?,
            "--scenes" => plan.scenes = Some(count(value(), "--scenes")?),
            "--poses" => plan.poses = Some(count(value(), "--poses")? as usize),
            "--concave" => concave = Some(value().parse::<u32>().map_err(|_| "--concave takes a count")?),
            "--view-threads" => plan.threads = count(value(), "--view-threads")? as usize,
            other => return Err(format!("unknown option {other}")),
        }
    }
    if let Some(n) = concave {
        for cell in &mut plan.cells {
            if let Cell::Clutter { bodies, concave } = cell {
                *concave = n.min(*bodies);
            }
        }
    }
    let dir = std::path::PathBuf::from(dir);
    let records = dir.join("records");
    std::fs::create_dir_all(&records).map_err(|e| format!("{}: {e}", records.display()))?;
    let start = std::time::Instant::now();
    // The queries' times by cell and kind of pose, in the order they come.
    let mut times: Vec<((String, u8), Vec<f64>)> = Vec::new();
    println!("{}", dataset::SCENE_HEADER);
    for split in plan.splits() {
        let mut read = Vec::new();
        for (name, source) in plan.scenes(split) {
            let (bytes, timing) = plan.record(source).map_err(|e| format!("{name}: {e}"))?;
            let file = records.join(format!("{name}.txt"));
            std::fs::write(&file, &bytes).map_err(|e| format!("{}: {e}", file.display()))?;
            let hash = labels::fnv64(&bytes);
            let text = String::from_utf8(bytes).map_err(|e| format!("{name}: {e}"))?;
            let record = labels::read(&text).map_err(|e| format!("{name} does not read back: {e}"))?;
            println!("{}", dataset::scene_row(split, &name, &record, &timing, hash));
            let cell = name.split('-').next().unwrap_or("").to_string();
            for (frame, &ms) in record.frames.iter().zip(&timing.queries) {
                let key = (cell.clone(), dataset::pose_kind(&frame.segment));
                match times.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, list)) => list.push(ms),
                    None => times.push((key, vec![ms])),
                }
            }
            read.push((name, record));
        }
        let t = std::time::Instant::now();
        let data = dataset::arrays(&read)?;
        let out = dir.join(split);
        let (bytes, hash) = dataset::write_dir(&data, &out).map_err(|e| format!("{}: {e}", out.display()))?;
        println!("{}", dataset::split_row(split, &data.counts, bytes, hash, t.elapsed().as_secs_f64() * 1e3));
    }
    println!("cell | kind of pose | views | query ms: median | 95% | longest | sum s");
    for ((cell, kind), list) in &times {
        let sorted = labels::sorted(list.iter().copied());
        println!(
            "{cell} | {} | {} | {:.1} | {:.1} | {:.1} | {:.1}",
            dataset::POSE_KINDS[*kind as usize],
            sorted.len(),
            labels::quantile(&sorted, 0.5),
            labels::quantile(&sorted, 0.95),
            sorted.last().copied().unwrap_or(f64::NAN),
            sorted.iter().sum::<f64>() / 1e3
        );
    }
    println!("all | {:.1} s   ({} view threads)", start.elapsed().as_secs_f64(), plan.threads);
    Ok(())
}

/// The drawing paths timed with a record's perfect labels (T3.2a; the usage at the top).
fn measure_paths(args: &[String]) -> Result<(), String> {
    let mut args = args.iter();
    let file = args.next().filter(|f| !f.starts_with("--")).ok_or("--measure-paths takes the record's file first")?.clone();
    let (mut runs, mut backend) = (7, None);
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().unwrap_or_default();
        match arg.as_str() {
            "--runs" => runs = value().parse().ok().filter(|&n| n >= 1).ok_or("--runs takes a count")?,
            "--backend" => {
                backend = match value().as_str() {
                    "dx12" => Some(Backend::Dx12),
                    "vulkan" => Some(Backend::Vulkan),
                    other => return Err(format!("unknown backend {other}")),
                }
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
    let record = labels::read(&text).map_err(|e| format!("{file}: {e}"))?;
    if !record.cells {
        return Err(format!("{file} has no cells: B and C are drawn from them (export it with --cells)"));
    }
    let bench = paths::Bench::new(backend)?;
    let results = paths::measure(&bench, &record, runs, 30)?;
    paths::print_report(&file, &bench, &record, &results, runs);
    Ok(())
}

/// The backend of a headless GPU script: `dx12` or `vulkan`.
fn backend_of(word: &str) -> Result<Option<Backend>, String> {
    match word {
        "dx12" => Ok(Some(Backend::Dx12)),
        "vulkan" => Ok(Some(Backend::Vulkan)),
        other => Err(format!("unknown backend {other}")),
    }
}

/// The record and its hash, from a file.
fn record_file(file: &str) -> Result<(labels::Record, u64), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let record = labels::read(&text).map_err(|e| format!("{file}: {e}"))?;
    Ok((record, labels::fnv64(text.as_bytes())))
}

/// The pixels of each object in the teacher's images of a record (T3.6; the usage at the top).
fn count_pixels(args: &[String]) -> Result<(), String> {
    let (Some(file), Some(out)) = (args.first(), args.get(1)) else { return Err("--count-pixels takes the record's file and the pixel file".into()) };
    let mut backend = None;
    let mut rest = args[2..].iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--backend" => backend = backend_of(rest.next().map_or("", String::as_str))?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let (record, hash) = record_file(file)?;
    let bench = paths::Bench::new(backend)?;
    let t = std::time::Instant::now();
    let pixels = paths::object_pixels(&bench, &record)?;
    std::fs::write(out, stream::pixels_text(hash, &pixels)).map_err(|e| format!("{out}: {e}"))?;
    println!("record | frames | adapter | ms | pixel file");
    println!("{file} | {} | {} | {:.0} | {out}", record.frames.len(), bench.adapter, t.elapsed().as_secs_f64() * 1e3);
    Ok(())
}

/// The visibility model's parity and time on the GPU (T3.4c; the usage at the top).
fn infer_parity(args: &[String]) -> Result<(), String> {
    let (Some(data), Some(export)) = (args.first(), args.get(1)) else { return Err("--infer takes the split's directory and the export's".into()) };
    let (mut backend, mut runs, mut all, mut view) = (None, 5, false, None);
    let (mut dump, mut dump_features) = (None, false);
    let mut rest = args[2..].iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--backend" => backend = backend_of(rest.next().map_or("", String::as_str))?,
            "--runs" => runs = rest.next().and_then(|v| v.parse().ok()).filter(|&n| n >= 1).ok_or("--runs takes a count")?,
            "--all" => all = true,
            "--view" => view = Some(rest.next().and_then(|v| v.parse().ok()).ok_or("--view takes a view's number")?),
            "--dump" => dump = Some(std::path::PathBuf::from(rest.next().filter(|d| !d.starts_with("--")).ok_or("--dump takes a directory")?)),
            "--dump-features" => dump_features = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    infer::parity_report(std::path::Path::new(data), std::path::Path::new(export), backend, runs, all, view, dump.as_deref().map(|d| (d, dump_features)))
}

/// The reading model's parity on the GPU (T3.4r2; the usage at the top).
fn reader_parity(args: &[String]) -> Result<(), String> {
    let Some(export) = args.first() else { return Err("--reader-parity takes the export's directory".into()) };
    let (mut backend, mut verbose, mut stages, mut spread) = (None, false, false, None);
    let mut rest = args[1..].iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--backend" => backend = backend_of(rest.next().map_or("", String::as_str))?,
            "--verbose" => verbose = true,
            "--stages" => stages = true,
            "--spread" => spread = Some(rest.next().and_then(|ms| ms.parse::<f64>().ok()).filter(|ms| *ms > 0.0).ok_or("--spread takes the milliseconds a submission may take on the GPU")?),
            other => return Err(format!("unknown option {other}")),
        }
    }
    tetra_viewer::reader::parity_report(std::path::Path::new(export), backend, verbose, stages, spread)
}

/// The visibility model's lists of a record's frames, for the streaming simulation (T3.4d; the usage at the top).
fn model_sets(args: &[String]) -> Result<(), String> {
    let (Some(file), Some(export), Some(out)) = (args.first(), args.get(1), args.get(2)) else { return Err("--model-sets takes the record's file, the model's export and the output file".into()) };
    let (mut backend, mut threshold, mut weight, mut predict) = (None, None, infer::Weight::Faces, None);
    let mut rest = args[3..].iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--backend" => backend = backend_of(rest.next().map_or("", String::as_str))?,
            "--threshold" => threshold = Some(rest.next().and_then(|v| v.parse::<f32>().ok()).ok_or("--threshold takes a number")?),
            "--weighted" => weight = infer::Weight::Area,
            "--weight" => weight = rest.next().and_then(|w| infer::Weight::of(w)).ok_or("--weight takes faces, area, chance or peak; expected or box for the stream's model")?,
            "--predict" => predict = Some(rest.next().and_then(|v| v.parse::<usize>().ok()).filter(|&d| d >= 1).ok_or("--predict takes a cadence of frames")?),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let (record, hash) = record_file(file)?;
    let predicted = predict.map(|d| stream::predicted_cameras(&record, d));
    if let Some(cameras) = &predicted {
        prediction_report(&record, cameras);
    }
    let views: Option<Vec<stream::View>> = predicted.as_ref().map(|c| c.iter().map(|p| p.view).collect());
    let t = std::time::Instant::now();
    let (sets, mut times, adapter) = infer::model_sets(&record, std::path::Path::new(export), threshold, weight, views.as_deref(), backend)?;
    std::fs::write(out, stream::model_sets_text(hash, export, predict, &sets)).map_err(|e| format!("{out}: {e}"))?;
    times.sort_by(f64::total_cmp);
    let at = |q: f64| times.get(((times.len().max(1) - 1) as f64 * q).round() as usize).copied().unwrap_or(f64::NAN);
    println!("record | frames | adapter | objects a frame | GPU ms: median | 95% | longest | s | file");
    println!("{file} | {} | {adapter} | {:.1} | {:.2} | {:.2} | {:.2} | {:.1} | {out}", sets.len(), sets.iter().map(Vec::len).sum::<usize>() as f64 / sets.len().max(1) as f64, at(0.5), at(0.95), at(1.0), t.elapsed().as_secs_f64());
    Ok(())
}

/// The error of the predicted poses (T3.4d4) by segment and over the path: the eye's distance in the generator's units
/// and the angle between the looks in degrees, their medians, 95 % and largest.
fn prediction_report(record: &labels::Record, cameras: &[stream::Predicted]) {
    let mut segments: Vec<(&str, Vec<&stream::Predicted>)> = Vec::new();
    for (f, p) in record.frames.iter().zip(cameras) {
        match segments.last_mut() {
            Some((name, ps)) if *name == f.segment => ps.push(p),
            _ => segments.push((&f.segment, vec![p])),
        }
    }
    segments.push(("all", cameras.iter().collect()));
    let at = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let q = |q: f64| v.get(((v.len().max(1) - 1) as f64 * q).round() as usize).copied().unwrap_or(f64::NAN);
        format!("{:.3} | {:.3} | {:.3}", q(0.5), q(0.95), q(1.0))
    };
    println!("prediction | frames | eye's error (units): median | 95% | largest | look's error (degrees): median | 95% | largest");
    for (name, ps) in segments {
        println!("{name} | {} | {} | {}", ps.len(), at(ps.iter().map(|p| p.distance).collect()), at(ps.iter().map(|p| p.angle).collect()));
    }
}

/// The arrays of the training data from one record (the usage at the top).
fn record_arrays(args: &[String]) -> Result<(), String> {
    let (Some(file), Some(dir)) = (args.first(), args.get(1)) else { return Err("--record-arrays takes the record's file and a directory".into()) };
    let (record, _) = record_file(file)?;
    let name = std::path::Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or("record").replace(char::is_whitespace, "-");
    let data = dataset::arrays(&[(name, record)])?;
    let (bytes, hash) = dataset::write_dir(&data, std::path::Path::new(dir)).map_err(|e| format!("{dir}: {e}"))?;
    println!("{}", dataset::split_row("record", &data.counts, bytes, hash, 0.0));
    Ok(())
}

/// Frames of a city's record seen again with objects left out (T3.4g2, T3.4g3; the usage at the top). An edit is a
/// line `<name> <frame> <place>...`, the places of the objects left out in the record (0 is the floor); lines from `#`
/// on are skipped. Each edit is a scene of its own with that one frame; their arrays go to the directory. A row an
/// edit: the tet camera's visible objects before and after, by their places in the record, and those that came or
/// left. An edit without places takes the frame again in the whole city: its parts must be the record's. The edits run
/// on `--jobs` threads at once, each its own session with `--view-threads`; the rows and arrays keep the edits' order.
fn edit_views(args: &[String]) -> Result<(), String> {
    let (Some(file), Some(edits), Some(dir)) = (args.first(), args.get(1), args.get(2)) else { return Err("--edit-views takes the record's file, the edits' file and a directory".into()) };
    let (mut threads, mut jobs) = (1, pool::default_threads());
    let mut rest = args[3..].iter();
    while let Some(flag) = rest.next() {
        let mut count = |what: &str| rest.next().and_then(|v| v.parse::<usize>().ok()).filter(|&n| n >= 1).ok_or(format!("{what} takes a count"));
        match flag.as_str() {
            "--view-threads" => threads = count("--view-threads")?,
            "--jobs" => jobs = count("--jobs")?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let (record, _) = record_file(file)?;
    let [layout, boxes, seed, gap] = &record.scene;
    let layout = layout_of(layout).ok_or(format!("{file}: the scene {layout} is not a city"))?;
    let city = tetra::scenes::City::boxes(layout, boxes.parse().map_err(|_| format!("{file}: the boxes {boxes}"))?, seed.parse().map_err(|_| format!("{file}: the seed {seed}"))?);
    let gap = gap_of(gap).ok_or(format!("{file}: the gap {gap}"))?;
    let text = std::fs::read_to_string(edits).map_err(|e| format!("{edits}: {e}"))?;
    // The objects a frame sees, by their places: those whose parts cover some of the screen (the training's label).
    let seen = |frame: &labels::FrameRecord, places: &dyn Fn(u32) -> u32| -> std::collections::BTreeSet<u32> {
        let mut area: std::collections::BTreeMap<u32, f64> = std::collections::BTreeMap::new();
        for part in &frame.parts {
            *area.entry(places(part.object)).or_default() += dataset::screen_area(frame, &part.rings);
        }
        area.into_iter().filter(|&(_, a)| a > 0.0).map(|(o, _)| o).collect()
    };
    let mut list = Vec::new();
    for line in text.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (name, f) = (words[0].to_string(), words.get(1).and_then(|w| w.parse::<usize>().ok()).ok_or(format!("{edits}: the line {line}"))?);
        let mut removed: Vec<u32> = words[2..].iter().map(|w| w.parse().map_err(|_| format!("{edits}: the place {w}"))).collect::<Result<_, _>>()?;
        removed.sort_unstable();
        removed.dedup();
        record.frames.get(f).ok_or(format!("{file} has {} frames, not {f}", record.frames.len()))?;
        list.push((name, f, removed));
    }
    // Each edit's record, made and read back on the jobs' threads, the next edit to whoever is free.
    let next = std::sync::atomic::AtomicUsize::new(0);
    type Made = Result<(labels::Record, labels::Timing), String>;
    let done: std::sync::Mutex<Vec<Option<Made>>> = std::sync::Mutex::new((0..list.len()).map(|_| None).collect());
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(list.len()) {
            scope.spawn(|| {
                loop {
                    let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((name, f, removed)) = list.get(k) else { break };
                    let mut bytes = Vec::new();
                    let made = labels::export_edited(&city, gap, removed, record.map, &[&record.frames[*f]], threads, &mut bytes)
                        .map_err(|e| format!("{name}: {e}"))
                        .and_then(|timing| Ok((labels::read(&String::from_utf8(bytes).map_err(|e| e.to_string())?).map_err(|e| format!("{name}: {e}"))?, timing)));
                    done.lock().expect("no job panics: a panic ends the process (K12)")[k] = Some(made);
                }
            });
        }
    });
    let mut records = Vec::new();
    println!("edit | frame | left out | objects | load ms | view ms | visible before | after | came | left | parts as the record's");
    for ((name, f, removed), made) in list.into_iter().zip(done.into_inner().expect("the jobs are done")) {
        let (edited, timing) = made.ok_or(format!("{name} was not made"))??;
        let frame = &record.frames[f];
        let again = &edited.frames[0];
        // An object's place in the record from its place in the edited scene: the kept ones in their order.
        let kept: Vec<u32> = (0..record.objects.len() as u32).filter(|o| removed.binary_search(o).is_err()).collect();
        let (before, after) = (seen(frame, &|o| o), seen(again, &|o| kept[o as usize]));
        let same = match removed.is_empty() {
            false => "-",
            true if again.parts == frame.parts && again.unknown == frame.unknown && again.frustum == frame.frustum => "yes",
            true => "no",
        };
        println!("{name} | {f} | {} | {} | {:.0} | {:.1} | {} | {} | {} | {} | {same}", removed.len(), kept.len(), timing.load, timing.queries[0], before.len(), after.len(), after.difference(&before).count(), before.difference(&after).count());
        records.push((name, edited));
    }
    let data = dataset::arrays(&records)?;
    let (bytes, hash) = dataset::write_dir(&data, std::path::Path::new(dir)).map_err(|e| format!("{dir}: {e}"))?;
    println!("{}", dataset::split_row("edited", &data.counts, bytes, hash, 0.0));
    Ok(())
}

/// The streaming simulation of T3.6 (the usage at the top).
fn simulate_stream(args: &[String]) -> Result<(), String> {
    let (Some(file), Some(pixel_file)) = (args.first(), args.get(1)) else { return Err("--simulate-stream takes the record's file and the pixel file".into()) };
    let (mut out, mut threads, mut bandwidth, mut latency, mut model) = (None, pool::default_threads(), 16, 2, None);
    let mut rest = args[2..].iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().unwrap_or_default();
        match arg.as_str() {
            "--out" => out = Some(value()),
            "--model" => model = Some(value()),
            "--threads" => threads = value().parse().ok().filter(|&n| n >= 1).ok_or("--threads takes a count")?,
            "--bandwidth" => bandwidth = value().parse().ok().filter(|b| stream::BANDWIDTHS.contains(b)).ok_or("--bandwidth is one of 4, 16, 64")?,
            "--latency" => latency = value().parse().ok().filter(|l| stream::LATENCIES.contains(l)).ok_or("--latency is one of 0, 2, 6")?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let (record, hash) = record_file(file)?;
    let text = std::fs::read_to_string(pixel_file).map_err(|e| format!("{pixel_file}: {e}"))?;
    let pixels = stream::read_pixels(&text, hash, record.frames.len()).map_err(|e| format!("{pixel_file}: {e}"))?;
    // The model's lists add its policies (T3.4d).
    let (predicted, policies) = match &model {
        Some(sets) => {
            let text = std::fs::read_to_string(sets).map_err(|e| format!("{sets}: {e}"))?;
            let (cadence, lists) = stream::read_model_sets(&text, hash, record.frames.len()).map_err(|e| format!("{sets}: {e}"))?;
            // Lists of predicted poses are of one cadence (`stream::predicted_cameras`).
            let model = stream::Policy::MODEL.iter().filter(|p| cadence.is_none_or(|d| p.model_cadence() == Some(d)));
            let policies: Vec<stream::Policy> = stream::Policy::ALL.iter().chain(model).copied().collect();
            if policies.len() == stream::Policy::ALL.len() {
                return Err(format!("{sets}: no model policy queries every {} frames", cadence.unwrap_or(0)));
            }
            (lists, policies)
        }
        None => (Vec::new(), stream::Policy::ALL.to_vec()),
    };
    let t = std::time::Instant::now();
    let (segments, rows) = stream::simulate_with(&record, &pixels, &predicted, &policies, &stream::BUDGETS, &stream::BANDWIDTHS, &stream::LATENCIES, threads);
    let ms = t.elapsed().as_secs_f64() * 1e3;
    stream::print_report(file, &record, &segments, &rows, bandwidth, latency);
    println!("runs | threads | ms");
    println!("{} | {threads} | {ms:.0}", rows.len());
    if let Some(out) = out {
        std::fs::write(&out, stream::rows_text(&record, &segments, &rows)).map_err(|e| format!("{out}: {e}"))?;
    }
    Ok(())
}

/// The window's options for a frame of a city's label record (T3.4e2; the usage at the top): the scene's words, the
/// eye's grid point as a display position (it rounds back to the point) and the look's two angles in degrees, which
/// give the record's look again to the last bits (`camera::look_of`).
fn record_pose(args: &[String]) -> Result<(), String> {
    let (Some(file), Some(n)) = (args.first(), args.get(1).and_then(|n| n.parse::<usize>().ok())) else { return Err("--record-pose takes a record and a frame's number".into()) };
    let record = labels::read(&std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?)?;
    let frame = record.frames.get(n).ok_or(format!("{file} has {} frames", record.frames.len()))?;
    let [layout, boxes, seed, gap] = &record.scene;
    let scene = match (layout.as_str(), layout_of(layout)) {
        ("clutter", _) if record.concave > 0 => format!("--clutter {boxes} --concave {} --seed {seed}", record.concave),
        ("clutter", _) => format!("--clutter {boxes} --seed {seed}"),
        (_, Some(_)) => format!("--city {boxes} --layout {layout} --seed {seed}"),
        _ => return Err(format!("{file}: the scene {layout} is neither a city nor the general overlap scene")),
    };
    let eye = tetra_viewer::camera::display_of(&frame.eye);
    let l = frame.look;
    let (yaw, pitch) = (l[0].atan2(-l[2]).to_degrees(), l[1].atan2(l[0].hypot(l[2])).to_degrees());
    // The panel takes degrees: a whole number of them if it gives the record's angle back.
    let angle = Some(frame.angle.to_degrees().round()).filter(|d| d.to_radians() == frame.angle).unwrap_or(frame.angle.to_degrees());
    println!("{scene} --gap {gap} --eye-at {},{},{} --look {yaw},{pitch} --view-angle {angle} --view-aspect {}", eye[0], eye[1], eye[2], frame.aspect);
    Ok(())
}

/// The reading orders of directories of training data (T3.4t1; the usage at the top).
fn reading_order(args: &[String]) -> Result<(), String> {
    let (mut dirs, mut threads) = (Vec::new(), pool::default_threads());
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--threads" => threads = rest.next().and_then(|v| v.parse().ok()).filter(|&n| n >= 1).ok_or("--threads takes a count")?,
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            list => dirs.extend(list.split(',').map(String::from)),
        }
    }
    if dirs.is_empty() {
        return Err("--reading-order takes directories".into());
    }
    println!("{}", order::ORDERS_HEADER);
    for dir in dirs {
        println!("{}", order::write_orders(std::path::Path::new(&dir), threads)?);
    }
    Ok(())
}

/// The reading model's load preprocessing of large cities without their mesh, timed (T3.4t1; the usage at the top).
fn measure_order(args: &[String]) -> Result<(), String> {
    let (mut sizes, mut threads) = (Vec::new(), 10);
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--threads" => threads = rest.next().and_then(|v| v.parse().ok()).filter(|&n| n >= 1).ok_or("--threads takes a count")?,
            size => sizes.push(size.parse::<u32>().map_err(|_| format!("{size} is not a count of blocks"))?),
        }
    }
    if sizes.is_empty() {
        sizes = vec![100_000, 1_000_000, 10_000_000];
    }
    order::measure_report(&sizes, threads)
}

/// The reading model of many levels against PyTorch (T3.4t3; the usage at the top).
fn levels_parity(args: &[String]) -> Result<(), String> {
    let export = args.first().filter(|a| !a.starts_with("--")).ok_or("--levels-parity takes the export's directory")?;
    let (mut verbose, mut backend) = (false, None);
    let mut rest = args[1..].iter();
    while let Some(flag) = rest.next() {
        match flag.as_str() {
            "--verbose" => verbose = true,
            "--backend" => backend = backend_of(rest.next().map_or("", String::as_str))?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    tetra_viewer::levels::parity_report(std::path::Path::new(export), backend, verbose)
}

/// The reading model of many levels on large cities without their mesh (T3.4t4; the usage at the top).
fn levels_measure(args: &[String]) -> Result<(), String> {
    let export = args.first().filter(|a| !a.starts_with("--")).ok_or("--levels-measure takes the export's directory")?;
    let (mut sizes, mut threads, mut backend) = (Vec::new(), pool::default_threads(), None);
    let mut rest = args[1..].iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--threads" => threads = rest.next().and_then(|v| v.parse().ok()).filter(|&n| n >= 1).ok_or("--threads takes a count")?,
            "--backend" => backend = backend_of(rest.next().map_or("", String::as_str))?,
            scene => sizes.push(scene.to_string()),
        }
    }
    if sizes.is_empty() {
        sizes = ["40000", "100000", "1000000", "10000000"].map(String::from).to_vec();
    }
    tetra_viewer::levels::measure_report(std::path::Path::new(export), &sizes, threads, backend)
}

/// The z-buffer's measure beside the tet mesh camera's (K135; the usage at the top).
fn levels_zcheck(args: &[String]) -> Result<(), String> {
    let (Some(export), Some(dirs)) = (args.first(), args.get(1)) else { return Err("--levels-zcheck takes the export's directory and directories of recorded scenes".into()) };
    let (mut cells, mut every, mut backend) = (vec!["city6400".to_string(), "city25600".to_string()], 10usize, None);
    let mut rest = args[2..].iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--cells" => cells = rest.next().ok_or("--cells takes cells")?.split(',').map(String::from).collect(),
            "--every" => every = rest.next().and_then(|v| v.parse().ok()).filter(|&n| n >= 1).ok_or("--every takes a count")?,
            "--backend" => backend = backend_of(rest.next().map_or("", String::as_str))?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let dirs: Vec<std::path::PathBuf> = dirs.split(',').map(std::path::PathBuf::from).collect();
    tetra_viewer::levels::zbuffer_check(std::path::Path::new(export), &dirs, &cells, every, backend)
}

fn main() {
    // A panic ends the process (K12); it leaves a record first.
    record::install();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let script: Option<Headless> = match args.first().map(String::as_str) {
        Some("--export-labels") => Some(export_labels),
        Some("--export-training") => Some(export_training),
        Some("--export-session") => Some(export_session),
        Some("--measure-paths") => Some(measure_paths),
        Some("--count-pixels") => Some(count_pixels),
        Some("--simulate-stream") => Some(simulate_stream),
        Some("--infer") => Some(infer_parity),
        Some("--reader-parity") => Some(reader_parity),
        Some("--levels-parity") => Some(levels_parity),
        Some("--levels-measure") => Some(levels_measure),
        Some("--levels-zcheck") => Some(levels_zcheck),
        Some("--record-arrays") => Some(record_arrays),
        Some("--reading-order") => Some(reading_order),
        Some("--measure-order") => Some(measure_order),
        Some("--model-sets") => Some(model_sets),
        Some("--record-pose") => Some(record_pose),
        Some("--edit-views") => Some(edit_views),
        _ => None,
    };
    if let Some(script) = script {
        if let Err(e) = script(&args[1..]) {
            eprintln!("tetra-viewer: {e}");
            std::process::exit(2);
        }
        return;
    }
    if let Some(mode @ ("--measure-core" | "--measure-draw" | "--measure-cells" | "--measure-envelope" | "--measure-shells" | "--measure-plans" | "--measure-writes" | "--measure-view" | "--measure-neighbours" | "--measure-limits" | "--measure-walk")) = args.first().map(String::as_str) {
        if let Err(e) = measure(mode, &args[1..]) {
            eprintln!("tetra-viewer: {e}");
            std::process::exit(2);
        }
        return;
    }
    // The layout and the gap as given: a measurement of the frame takes the standard scene for those not given.
    let (mut layout, mut gap) = (None, None);
    let mut options = Options {
        backend: None,
        vsync: true,
        boxes: None,
        layout: CityLayout::Apart,
        points: 0,
        layers: None,
        look: Look::default(),
        distance: 1.0,
        out_of_mesh: false,
        view: ShotView::default(),
        script: None,
        capture: None,
        view_threads: None,
        gap: None,
        glb: None,
        cells: Cells::SINGLE,
        buffer_limit: None,
        model: None,
        ai_mode: tetra_viewer::ai::Mode::Off,
        ai_frame: true,
        load_models: Vec::new(),
        seed: 1,
        ai_threshold: None,
        ai_budget: None,
        ai_wait: false,
        clutter: None,
        concave: 0,
        hide_panels: false,
        group: None,
        language: None,
        no_mesh: false,
        zbuffer: false,
        zbuffer_at: None,
        zbuffer_look: None,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_default();
        match arg.as_str() {
            "--city" => options.boxes = value().parse().ok(),
            "--seed" => options.seed = value().parse().unwrap_or(1),
            "--clutter" => options.clutter = value().parse().ok(),
            "--concave" => options.concave = value().parse().unwrap_or(0),
            "--layout" => {
                let name = value();
                match layout_of(&name) {
                    Some(l) => layout = Some(l),
                    None => return eprintln!("unknown layout {name}"),
                }
            }
            "--cells" => {
                let n: usize = value().parse().unwrap_or(0);
                match Cells::CHOICES.iter().find(|c| c.count() == n) {
                    Some(&cells) => options.cells = cells,
                    None => return eprintln!("--cells takes 1, 2, 4, 6 or 12"),
                }
            }
            "--points" => options.points = value().parse().unwrap_or(0),
            "--glb" => options.glb = Some(value().into()),
            "--show" => {
                let names = value();
                let on = |name: &str| names.split(',').any(|n| n == name);
                options.layers = Some(Layers {
                    surfaces: on("surfaces"),
                    edges: on("edges"),
                    marked: on("marked"),
                    constraints: on("constraints"),
                    curves: on("curves"),
                    vertices: on("vertices"),
                    view: on("view"),
                    cells: on("cells"),
                });
            }
            "--edge-color" => options.look.edge_degree = value() == "degree",
            "--marked-color" => options.look.marked_object = value() == "object",
            "--clip" => {
                let clip = value();
                let axis = ["x", "y", "z"].iter().position(|a| clip.starts_with(a));
                options.look.clip = axis.zip(clip.get(2..).and_then(|at| at.parse().ok()));
            }
            "--distance" => options.distance = value().parse().unwrap_or(1.0),
            "--out-of-mesh" => options.out_of_mesh = true,
            "--gap" => {
                let mode = value();
                gap = gap_of(&mode);
                if gap.is_none() {
                    return eprintln!("a gap mode is off, 0 to 6 or e<width>: {mode}");
                }
            }
            "--eye" => options.view.eye = value().parse().ok(),
            "--eye-at" => {
                let at = value();
                let parts: Vec<f64> = at.split(',').filter_map(|x| x.parse().ok()).collect();
                match parts[..] {
                    [x, y, z] => options.view.eye_at = Some([x, y, z]),
                    _ => return eprintln!("a free eye is a display position, three numbers as in 0.1,-0.02,0.3: {at}"),
                }
            }
            "--measured-eye" => {
                let name = value();
                match Eye::ALL.iter().find(|eye| eye.name() == name) {
                    Some(&eye) => options.view.measured = Some(eye),
                    None => return eprintln!("unknown eye {name}"),
                }
            }
            "--look" => {
                let angles = value();
                options.view.look = angles.split_once(',').and_then(|(yaw, pitch)| yaw.parse().ok().zip(pitch.parse().ok()));
                if options.view.look.is_none() {
                    return eprintln!("a look is two angles in degrees, as in 30,-10: {angles}");
                }
            }
            "--view-angle" => options.view.angle = value().parse().unwrap_or(60.0),
            "--view-aspect" => options.view.aspect = value().parse().unwrap_or(1.78),
            "--through" => options.view.through = true,
            "--compare" => options.view.compare = true,
            "--live" => options.view.live = true,
            "--time-frames" => options.view.time_frames = value().parse().unwrap_or(0),
            "--shot" => {
                options.script = Some(Script::Shot);
                options.capture = Some(value().into());
            }
            "--backend" => {
                options.backend = match value().as_str() {
                    "dx12" => Some(Backend::Dx12),
                    "vulkan" => Some(Backend::Vulkan),
                    other => return eprintln!("unknown backend {other}"),
                }
            }
            "--no-vsync" => options.vsync = false,
            "--hide-panels" => options.hide_panels = true,
            "--no-mesh" => options.no_mesh = true,
            "--zbuffer" => options.zbuffer = true,
            "--zbuffer-at" => {
                let at: Vec<f64> = value().split(',').filter_map(|c| c.trim().parse().ok()).collect();
                let [x, y, z] = at[..] else { return eprintln!("--zbuffer-at takes x,y,z") };
                (options.zbuffer, options.zbuffer_at) = (true, Some([x, y, z]));
            }
            "--zbuffer-look" => {
                let look: Vec<f64> = value().split(',').filter_map(|c| c.trim().parse().ok()).collect();
                let [yaw, pitch] = look[..] else { return eprintln!("--zbuffer-look takes yaw,pitch") };
                options.zbuffer_look = Some((yaw, pitch));
            }
            "--group" => options.group = Some(value()),
            "--language" => {
                let key = value();
                let Some(language) = tetra_viewer::lang::Lang::of_key(&key) else { return eprintln!("--language takes en or tr: {key}") };
                options.language = Some(language);
            }
            "--view-threads" => options.view_threads = value().parse().ok().filter(|&n| n >= 1),
            "--model" => options.model = Some(value().into()),
            "--ai-view" => {
                let name = value();
                match tetra_viewer::ai::Mode::CHOICES.iter().find(|m| m.word() == name) {
                    Some(&mode) => options.ai_mode = mode,
                    None => return eprintln!("the AI view's mode is off or model: {name}"),
                }
            }
            "--no-training-frame" => options.ai_frame = false,
            "--ai-threshold" => options.ai_threshold = value().parse().ok(),
            "--ai-budget" => {
                let ms = value();
                match ms.parse::<f32>() {
                    Ok(budget) if budget > 0.0 => options.ai_budget = Some(budget),
                    _ => return eprintln!("--ai-budget takes the milliseconds of a query a frame may take: {ms}"),
                }
            }
            "--ai-wait" => options.ai_wait = true,
            "--load-model" => options.load_models.push(value().into()),
            "--gpu-buffer-limit" => {
                let mb = value();
                match mb.parse::<f64>() {
                    Ok(mb) if mb > 0.0 => options.buffer_limit = Some((mb * 1e6) as u64),
                    _ => return eprintln!("--gpu-buffer-limit takes megabytes: {mb}"),
                }
            }
            "--measure-frame" => {
                options.script = Some(Script::Frame { boxes: value().parse().unwrap_or(1600).clamp(1, tetra_viewer::panels::MAX_BOXES) });
                options.vsync = false;
            }
            "--measure-sequence" => {
                let name = value();
                match MotionKind::ALL.iter().find(|k| k.name() == name) {
                    Some(&kind) => options.script = Some(Script::Sequence { kind }),
                    None => return eprintln!("unknown sequence {name}"),
                }
                options.vsync = false;
            }
            "--panic-test" => options.script = Some(Script::Panic { cell: false }),
            "--panic-test-cell" => options.script = Some(Script::Panic { cell: true }),
            "--panic-test-main" => panic!("the panic asked for on the main thread"),
            "--capture" => options.capture = Some(value().into()),
            other => return eprintln!("unknown option {other}; the options are at the top of rust/tetra-viewer/src/main.rs"),
        }
    }
    if matches!(options.script, Some(Script::Frame { .. })) {
        (layout, gap) = (layout.or(Some(Setup::STANDARD.layout)), gap.or(Some(Setup::STANDARD.gap)));
    }
    options.layout = layout.unwrap_or(CityLayout::Apart);
    options.gap = gap;
    if let Err(e) = app::run(options) {
        eprintln!("tetra-viewer: {e}");
        std::process::exit(1);
    }
}
