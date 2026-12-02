//! Native desktop viewer of the tetra core (docs/mimari/kabuk.md): the core is linked as a Rust dependency and called
//! directly.
//!
//! - `session`: the viewer's side of the core, the requests of the panels; `worker`: the core thread that owns it;
//!   `pool`: the threads that trace the wedges of its camera views; `sectors`: the cells of a split scene and their
//!   threads; `bare`: the scene before its tet mesh, which a button builds (T1.38).
//! - `camera`: the tet mesh camera the core thread follows across the changes of the mesh; `oracle`: the GPU oracle
//!   of its view.
//! - `draw`: the draw data the core thread fills; `gpu`: the buffers that take it and the frame.
//! - `app`: the window and its loop; `panels`: the panels; `orbit`: the free camera; `roam`: the keys and the mouse
//!   that move the roaming tet mesh camera.
//! - `motion`: the Motion panel's poses, play and words; `log`: the warnings and notifications.
//! - `measure`: the core timed without a window; `labels`: the label record of the tet mesh camera (Faz 3); `paths`:
//!   the drawing paths of Faz 3 timed with its labels; `stream`: the streaming simulation of Faz 3; `dataset`: the
//!   training data of its model; `infer`: the face model on the GPU; `reader`: the reading model on the GPU (T3.4r2,
//!   K123); `order`: its load preprocessing on threads (T3.4t1); `levels`: the reading model of many levels on the GPU (T3.4t3); `ai`: the AI view of the model in the window (T3.4e);
//!   `png`: a frame written to a file; `record`: the record of a panic.
//! - `glb`: the glb reader, which takes the bytes of a file; `json`: the JSON reader under it; `objects`: the words of a
//!   scene's objects (the glb load, the Objects panel); `stats`: the words of the Audit and Statistics panels; `widgets`:
//!   the panels' number field; `settings`: how the panels were left, kept between runs; `lang`: the language of the
//!   interface and its macros `t!` and `tf!` (K136), declared first so that every module has them.

#[macro_use]
pub mod lang;

pub mod ai;
pub mod app;
pub mod bare;
pub mod camera;
pub mod dataset;
pub mod draw;
pub mod glb;
pub mod identity;
pub mod gpu;
pub mod infer;
pub mod json;
pub mod labels;
pub mod levels;
pub mod log;
pub mod measure;
pub mod motion;
pub mod objects;
pub mod oracle;
pub mod order;
pub mod orbit;
pub mod panels;
pub mod paths;
pub mod png;
#[allow(unsafe_code, reason = "K14: the pool lends its workers a job with its lifetime erased; the only unsafe of the viewer")]
pub mod pool;
pub mod reader;
pub mod record;
pub mod roam;
pub mod sectors;
pub mod session;
pub mod settings;
pub mod stats;
pub mod stream;
pub mod widgets;
pub mod worker;
