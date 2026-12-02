# Tetrahedral Renderer

**Exact 3D visibility by walking a tetrahedral mesh: an alternative to the z-buffer.**

![The viewer with a city of 200 boxes and its tet mesh built; the yellow frustum is the tet mesh camera at mesh vertex 7, and Camera Visibility is on](.github/readme/city-tet-camera.png)

Tetrahedral Renderer is a native desktop application written in Rust. It fills the empty space of a 3D scene with a
tetrahedral mesh ("tet mesh") whose faces include the object surfaces. It then finds what a camera sees by walking
that mesh from the eye. The result is the exact visible geometry of every surface, computed in object space before
anything is drawn.

This is research software under active development. It is developed and tested on Windows 11. The design documents
in [`docs/`](docs/) are in Turkish; this README is the English overview.

**Background.** The author's first ideas on this subject go back to the 2000s. The first application was built in
2008, in Visual Basic; a video shows how it worked:
[the 2008 application on YouTube](https://www.youtube.com/watch?v=uglSdkHTXnY). That application is part of an
ancestor project, which began with a 2D application and a 2D physics engine. The ancestor project's code, with the
2008 application and the 2D works, will be published separately.

## Contents

1. [An alternative way to decide visibility](#1-an-alternative-way-to-decide-visibility)
2. [How the tet mesh is built](#2-how-the-tet-mesh-is-built)
3. [Visibility by walking the mesh](#3-visibility-by-walking-the-mesh)
4. [Using the viewer: build a city, look through the tet camera](#4-using-the-viewer-build-a-city-look-through-the-tet-camera)
5. [Intersecting objects: the envelope](#5-intersecting-objects-the-envelope)
6. [Why the exact visibility runs on the CPU](#6-why-the-exact-visibility-runs-on-the-cpu)
7. [Learned visibility (in progress)](#7-learned-visibility-in-progress)
8. [Building from source](#8-building-from-source)
9. [Repository layout and documentation](#9-repository-layout-and-documentation)
10. [License](#10-license)

## 1. An alternative way to decide visibility

A z-buffer decides visibility per pixel. It draws every triangle and keeps, for each pixel, the one nearest to the
eye. The answer exists only after drawing, only at screen resolution, and only as pixels.

This project asks the question in space instead. When the empty space around the objects is filled with
tetrahedra, visibility becomes a question of connectivity: a point is visible when the line segment from the eye to
it reaches it without crossing a surface. The camera's view is found by walking from tetrahedron to tetrahedron,
starting at the eye.

- **Exact.** Every decision is an exact geometric predicate on integer coordinates. There is no depth comparison,
  and the result does not rest on a front-to-back order of the tetrahedra.
- **Geometry, not pixels.** The output lists, for every surface, the polygons visible from the eye.
- **Deterministic.** The same input and seed give a bit-identical mesh and view, whatever the number of threads.

In the viewer the z-buffer only serves as a reference: "Compare with the GPU" checks the exact view against an
object-ID image rendered by the GPU.

## 2. How the tet mesh is built

The core crate [`rust/tetra`](rust/tetra) builds and maintains the mesh. It has no I/O and reads no clock.

- **A cube on an integer grid.** The scene sits inside a transparent cube whose coordinates are integers in
  [0, 2^40]^3. The longest side of the objects' bounding box is mapped to half the cube's edge. Input vertices are
  rounded to multiples of 2^16. The 16 bits below them hold the exact midpoints that added points need. Where even
  that is not deep enough, dyadic points below the grid are used.
- **The first mesh** is the cube's 8 corners and 6 tetrahedra around its main diagonal. The mesh always covers the
  whole cube.
- **Objects** are triangle surfaces, closed or open, that are orientable and do not cut themselves. Scenes come
  from generated cities and mixed bodies, or from glTF binary files (`.glb`). A `.glb` node is split into
  edge-connected parts, and each part becomes an object.
- **Insertion.** An object enters in a fixed order: vertices, edges, facets, marks, ownership.
  - Vertices are inserted with Bowyer–Watson.
  - Edges and facets are then recovered as constraints by local operations.
  - Coplanar neighbouring triangles form one planar facet. The mesh faces on a facet are *marked*: they carry the
    object's identity and are the walls that block sight.
  - When a local attempt with a fixed budget fails, an extra point (Steiner point) is added. There is no
    exponential or NP-hard search.
  - Away from its constraints the mesh aims to be constrained Delaunay.
- **Exact predicates.** `orient3d` and `insphere` first try a floating-point filter with a proven error bound,
  then fall back to exact integer arithmetic (128 bits and wider). Ties of `insphere` are broken by symbolic
  perturbation. No topological decision rests on a plain float comparison.
- **Transactions.** Every change of the mesh first makes a read-only plan and validates it, then writes it. An
  operation is never left half done. An object that cannot be placed rolls the mesh back to its state before
  the object.
- **Incremental scenes.** Adding, removing or moving an object does not rebuild the mesh. The work is
  proportional to the objects that change and to the objects they touch or cut. Objects move only by the motion
  they are given; there is no physics.
- **Touching and intersecting objects.** Where objects touch, the shared face, edge or vertex is a single mesh
  element that all its owners share. Intersections are found exactly, or are handled with an envelope
  ([section 5](#5-intersecting-objects-the-envelope)).
- **Same mesh.** The same input and seed give a bit-identical mesh. Fixed digests in
  [`tools/test/fixtures/`](tools/test/fixtures/) check this.

Example: the viewer's opening city (200 boxes on a floor slab, 201 objects, 2,412 triangles) gives 11,034
tetrahedra and is placed in about 55 ms on the development machine. A city can also be split into *cells*: parallel
worlds along its horizontal axes that step on several cores.

![The tet mesh of a city of 16 boxes: tetrahedra fill the space between the boxes and out to the corners of the cube; a clip plane removes half of the edges](.github/readme/tet-mesh.png)

## 3. Visibility by walking the mesh

**The rule.** An object is a hollow shell. Its surface is a two-sided opaque wall, and its inside is as transparent
as its outside. A line segment from the eye is blocked when it crosses a marked face from one side to the other,
including exactly through an edge or a vertex. Running along a face, or touching it and staying on the same side,
does not block.

The camera's view is found in six steps. The core is in
[`rust/tetra/src/visibility`](rust/tetra/src/visibility).

1. **Locate the eye.** The eye is a mesh vertex or any grid point (the *roaming eye*). A point-location walk finds
   the tetrahedra that contain it. The eye is never written into the mesh.
2. **Flood.** Starting from the eye's tetrahedra, the walk crosses unmarked faces that lead away from the eye,
   inside the view frustum. Each tetrahedron carries a *cone*: the directions through which the eye can reach it.
   The cone is stored as intervals on four axes of the image plane, an octagon. Each face crossed clips the cone
   exactly; comparisons are signs of 2 × 2 determinants in 128-bit integers. A marked face that the flood reaches is
   a *candidate*.
3. **Occlusion.** An exact test per candidate removes the candidates that nearer ones hide completely, before any
   further work is spent on them.
4. **Silhouettes and wedges.** The candidates' silhouette edges are found. From each one a *wedge*, the fan of rays
   from the eye over that edge, is traced through the mesh. It leaves trace lines on the faces behind the edge.
5. **Arrangements.** The traces cut each candidate face into regions, and each region is visible or hidden as a
   whole. Labels spread across the regions. Where a region stays undecided, a *witness ray* walks from the eye to a
   point inside it.
6. **Output.** For every face: its visible polygons and their boundary rings. The result does not depend on the
   triangulation. The same objects meshed with another seed give the same view.

The wedges, the occlusion tests and the arrangements run on a pool of worker threads; the result does not depend
on their number. Measured on the development machine with 10 worker threads:

- the opening city seen from above (545 visible parts): about 66 ms;
- the standard measurement scene (200 boxes sunk into a floor, envelope w = 0.1) from above: 56 ms;
- the same scene with 800 boxes: 260 ms;
- a roaming eye along a recorded path of 300 poses through that scene: at most 43 ms per view.

![Looking through the tet mesh camera from mesh vertex 7: only the visible parts that the walk found are drawn](.github/readme/through-tet-camera.png)

## 4. Using the viewer: build a city, look through the tet camera

Build and start the viewer ([section 8](#8-building-from-source)):

```sh
cd rust
cargo run --release -p tetra-viewer
```

The window opens with a city ready:

- an "apart, floored" city of 200 boxes with its tet mesh built;
- Intersection Gap set to "envelope, w = 0.1";
- only the Camera Visibility layer on;
- looking through the tet camera from mesh vertex 7, towards the centre of the cube.

**The window.**

- The panel on the right has three groups of sections: **View**, **Motion** and **Tools**.
- The panel on the left is **Warnings and Notifications**.
- Both panels slide away with the small tab on their inner edge.
- At the top left of the scene, three buttons choose the window's camera: **Free** (orbit with the mouse),
  **Z-buffer Roam** (a plain z-buffer camera that walks through walls) and **Tet Camera** (look through the tet mesh
  camera).

**Build your own city.**

1. **View → City.** Choose a layout (apart; apart, floored; grounded; sunk; grounded, tiled; sunk, tiled), the
   number of boxes, a seed and the cells, then press **Create City**. A new scene opens *without* its tet mesh, so
   that even a large scene shows quickly. The strip at the top of the right panel counts its objects and triangles.
2. **View → Intersection Gap.** Choose how intersecting objects enter the mesh
   ([section 5](#5-intersecting-objects-the-envelope)). The mode applies when the mesh is built.
3. Press **Build Tet Mesh** at the top of the right panel. The strip then reads "Tet mesh built · N tets", and the
   sections that need the mesh open.
4. **View → Display.** Choose the layers to draw: Tet Edges, Vertices, Object Surfaces and Constraint Edges, Marked
   Faces, Intersection Curves, Camera Visibility, and the cells. A clip plane along x, y or z cuts the cube open;
   **Fit** frames the scene.

**Use the tet mesh camera (View → Camera View).**

- **Kind: Vertex Eye.** The eye stands at a mesh vertex. Choose its number, press **Random**, or pick a measured
  eye (Corner, Roof, Street).
- **Kind: Roaming Eye.** The eye is free and stops in front of surfaces unless **Pass Through Walls** is on.
- **Look.** Set the look with the two angle fields, or press **Look at Centre** or **Align to Free Camera**. The
  view angle and the aspect are set below them.
- **Refresh the Visibility Continuously** takes a new view after every change of the camera or the scene.
- **Look Through Camera** shows the scene from the eye. Only what the camera sees is drawn.
- **Compare with the GPU** checks the view against the GPU's object-ID image.
- **Roaming keys.** W and S move forward and back, A and D sideways, E or Space up, Q or C down, and Shift moves 5
  times faster. Hold the right mouse button to turn the look. While looking through the camera, a left click on the
  scene captures the mouse (Esc releases it) and the wheel changes the speed.

**Other sections.**

- **Motion** moves the selected object with sliders and plays its motion; the mesh is updated incrementally.
- **Motion Sequence** loads the core's motion sequences.
- **Objects** adds `.glb` files and removes objects. It also sets an object as **Solid** and gives it its own
  **Envelope w**.
- **Tools → Scene** opens a `.glb` file as a new scene; a file dropped on the window opens too.
- **Tools → Build** replays the building of a point scene's mesh step by step, **Audit** checks the mesh's rules,
  and **Statistics** shows its counts and the frame times.
- **Tools → Interface** switches the language between English and Türkçe.

The same scenes can be opened from the command line, e.g.
`cargo run --release -p tetra-viewer -- --city 800 --layout sunk --gap e0.1`. The options are listed at the top
of [`rust/tetra-viewer/src/main.rs`](rust/tetra-viewer/src/main.rs).

## 5. Intersecting objects: the envelope

Objects may intersect: a box sunk into a floor, or bodies that pass through each other. The **Intersection Gap**
section chooses how such objects enter the mesh.

- **Off: exact intersections.** The core finds the intersection curves exactly and inserts them into the mesh as
  constraint edges. The result is exact but costly. When a box sunk into a floor moves, a step takes seconds, and
  minutes in a city of 1,600 boxes.
- **Envelope, w (the window's default, w = 0.1).** Of two objects that cut each other, the one loaded later yields.
  That later object leaves the exact arrangement. Its surface enters the mesh as an *open shell*, with a gap where it
  meets the earlier surfaces. The gap opens just enough to keep a distance w (in world units) from the cutting
  surfaces, and it is triangulated from its boundary only. The intersection curve becomes no constraint. A scene
  that loads its ground and walls first keeps them whole. With the envelope, a step of a sunk box takes about 1 ms,
  in cities of 200 and of 1,600 boxes alike.

The section also offers intermediate modes (cut triangles removed, cell levels 1–6); the envelope is the standard
one.

![A box sunk into the floor. Left, gap off: the exact intersection curves become constraints of the mesh. Right, envelope w = 0.1: the box's surface opens a gap along the floor](.github/readme/envelope.png)

**How it stays fast and deterministic.**

- A shell depends only on its object's surface, its *walls* (the nearby surfaces it meets) and w. Shells are
  therefore built in parallel and placed one by one in a fixed order. The mesh stays bit-identical whatever the
  number of threads.
- When an object moves, the shells beside it are updated part by part: only their changed parts leave the mesh
  and are placed again.
- An object whose shell keeps its structure is moved in place.

**The price.** Within w of an intersection, the mesh holds the shell instead of the exact intersection. A gapped
object is seen as an open wall: a line of sight can pass through its gap. Each object can have its own width
(**Objects → Envelope w**). For small open parts such as leaves, the viewer warns when w is too large and
proposes a smaller one.

## 6. Why the exact visibility runs on the CPU

The exact view runs on the CPU's cores, not on the GPU. The reasons are measured, not assumed
([`docs/mimari/zarf-compute.md`](docs/mimari/zarf-compute.md),
[`docs/mimari/paralellik.md`](docs/mimari/paralellik.md)):

- **The work is sequential.** A walk takes its next step from the tetrahedron it has just reached. A flood grows
  from what it has already reached. A mesh write depends on the writes before it. These are long chains of
  dependent, branching steps over irregular memory, the opposite of the wide, uniform work a GPU is built for.
- **Exact arithmetic needs wide integers.** The exact predicates need integers of 128 bits and more. No shader
  backend offers 128-bit integers. On the tested GPU, 64-bit floats exist only on Vulkan, and there they run about
  18 times slower than 32-bit floats.
- **GPU results are not reproducible.** Floating-point results on the GPU differ from the CPU's, and on Direct3D 12
  they also change with the shader compiler. That would break the guarantee that the same input gives a
  bit-identical mesh. A second implementation of the same geometry would also have to be kept in step with the
  first.

The parallel work therefore runs on CPU threads: the view's worker pool, the scene's cells and the envelope's
shells. Even so, an exact view of a large scene takes tens to hundreds of milliseconds. That is too slow to give
every frame of a large, changing scene its exact visible geometry.

## 7. Learned visibility (in progress)

Because the exact walk is too slow for large scenes, its output is used as training data for neural models that
predict visibility on the GPU.

- **Training data.** The viewer exports the tet camera's exact views without a window (`--export-training`,
  `--export-session`), for thousands of camera poses over generated cities and mixed-body scenes. Each view
  labels which surfaces are visible and how much of each.
- **The task.** The model receives the current camera and returns the visible geometry. The device then draws it.
  When a scene is loaded, the model reads it once and writes its own compact *note* of it. At each query it chooses
  which parts of the scene data to read. There is no hand-written culling step: the model learns its own filtering.
- **Training and inference.** Training uses PyTorch ([`tools/train/`](tools/train/)). Inference runs inside the
  viewer as hand-written WGSL compute shaders through wgpu, without a machine-learning runtime. The **AI View**
  section shows the model's view, the exact view, or their difference.
- **Status.** This work is ongoing. The current models reach their accuracy targets on scenes of the sizes they
  were trained on. On very large cities (a million blocks and more) the list of visible faces is still
  incomplete, and solving that is the open problem.

**Trained models are not included in this repository.** Download links will be added here later. Without a model
the AI View has nothing to show; the rest of the application works fully.

## 8. Building from source

Requirements:

- Windows 11, x64 (the only platform tested so far);
- a GPU with Direct3D 12 or Vulkan;
- a recent stable Rust toolchain (edition 2024).

```sh
cd rust
cargo build --release -p tetra-viewer
```

The release build uses link-time optimization and takes a few minutes the first time. The executable is
`rust/target/release/tetra-viewer.exe`. The training tools need Python and PyTorch; the viewer does not.

<details>
<summary>How the images in this README were made</summary>

Each image is a frame that the viewer writes with `--shot` and then exits (1280 × 800, English interface). The
options below follow `cargo run --release -p tetra-viewer --` in `rust/`. The frames were then saved as optimized
PNG files in [`.github/readme/`](.github/readme/).

- `city-tet-camera.png`: `--city 200 --layout apart-floor --gap e0.1 --show surfaces,view --eye 7 --distance 0.62`
- `through-tet-camera.png`: `--city 200 --layout apart-floor --gap e0.1 --show view --eye 7 --through --hide-panels`
- `tet-mesh.png`: `--city 16 --layout apart-floor --show edges,surfaces --clip z:0 --hide-panels --distance 0.8`
- `envelope.png`: two frames, `--city 1 --layout sunk --gap off --show surfaces,curves --hide-panels --distance 0.3`
  and the same with `--gap e0.1 --show surfaces`. Each was cropped to the box's base (x 150–1090, y 330–770),
  and the two were placed side by side with a caption.

</details>

## 9. Repository layout and documentation

| Path | Contents |
|---|---|
| [`rust/tetra`](rust/tetra) | The core: mesh, exact predicates, intersections, envelope, visibility |
| [`rust/tetra-viewer`](rust/tetra-viewer) | The viewer: winit, wgpu, egui; scenes, panels, measurements, AI view |
| [`tools/train`](tools/train) | Training of the visibility models (Python, PyTorch) |
| [`tools/test`](tools/test) | Fixed digests of the mesh and the views; the documents' check |
| [`docs`](docs) | Design documents, rules and decisions (in Turkish) |
| [`arsiv`](arsiv) | Archive of finished tasks and closed findings (in Turkish) |

Start with the map of the documents, [`docs/README.md`](docs/README.md), and the architecture index,
[`docs/mimari/README.md`](docs/mimari/README.md).

## 10. License

The code is released under the [PolyForm Noncommercial License 1.0.0](LICENSE). Research, personal and other
noncommercial use is permitted. Use in commercial projects requires the author's written permission.
