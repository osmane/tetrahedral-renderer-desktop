//! The draw data the core thread hands to the drawing thread (docs/mimari/kabuk.md "6."): arrays in the layout the
//! GPU buffers take, so the drawing thread only copies them. The viewer reads the mesh and the objects'
//! representations itself and writes only the arrays of the layers that are on (`Fill`).
//!
//! The oracle of every array is the core's packet of the source project's viewer (`tetra::inspect::draw_packet`,
//! `surface_packet`): tests/worker.rs holds the two equal. Positions are the core's display transform
//! (`tetra::grid::to_display`); nothing geometric is decided here (K6). Colours are the viewer's.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use tetra::grid::{Point, S, to_display, to_display_f64};
use tetra::inspect::{self, camera_header};
use tetra::intersect::{Drawn, drawn};
use tetra::mesh::{Mesh, Neighbor, VertexId};
use tetra::predicates::deep::Pos;
use tetra::sectors::{GONE, GridSplit};
use tetra::surface::Surface;
use tetra::visibility::{owner_sides, seen_owner};
use tetra::world::World;

use crate::pool::Pool;
use crate::sectors::Sectors;
use crate::session::{CellsViewed, Session, ViewSpec};

/// The u32 words of a record of each array.
pub const EDGE_WORDS: usize = 3;
pub const MARKED_WORDS: usize = 5;
pub const SEGMENT_WORDS: usize = 3;
pub const TRIANGLE_WORDS: usize = 6;
pub const SURFACE_SEGMENT_WORDS: usize = 3;

/// The arrays a frame of the core fills: those of the layers that are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fill {
    /// The mesh's edges with their degrees.
    pub edges: bool,
    /// The marked faces with their facets and objects.
    pub marked: bool,
    /// The constraint (sub)segments in the mesh with their status.
    pub segments: bool,
    /// The vertices' flags.
    pub vertices: bool,
    /// The objects' representations at their poses: triangles, constraint edges, and the objects out of the mesh.
    pub surfaces: bool,
    /// The faces of the visibility model (T3.4c2; `infer::scene_faces_of`), of a single world only.
    pub model: bool,
}

impl Fill {
    /// The arrays of every layer of the mesh and the surfaces; the model's faces are not among them.
    pub const ALL: Fill = Fill { edges: true, marked: true, segments: true, vertices: true, surfaces: true, model: false };
    pub const NONE: Fill = Fill { edges: false, marked: false, segments: false, vertices: false, surfaces: false, model: false };

    /// Whether an array of the mesh (which all name its vertices) is filled.
    fn mesh(&self) -> bool {
        self.edges || self.marked || self.segments || self.vertices
    }
}

/// The mesh and the objects' surfaces as buffer contents. Positions are f32 x 3 (as bits) per vertex; a record names
/// its vertices by their ids. An array that was not asked for is empty.
#[derive(PartialEq)]
pub struct MeshDraw {
    pub fill: Fill,
    /// The words of the mesh's arrays.
    pub mesh: Vec<u32>,
    pub positions: Range<usize>,
    /// (a, b, degree): the number of tets around the edge.
    pub edges: Range<usize>,
    /// (three vertices, facet, object).
    pub marked: Range<usize>,
    /// (a, b, status): `tetra::inspect::segment_status`.
    pub segments: Range<usize>,
    /// The flags of each vertex (`VertexRecord::flags`; all bits set for a free slot).
    pub flags: Range<usize>,
    /// The words of the surfaces' arrays.
    pub surface: Vec<u32>,
    /// The vertices of the representations, then those of the objects out of the mesh.
    pub surface_positions: Range<usize>,
    /// (three vertices, object, rest facet): a facet several objects share once, from its first owner.
    pub triangles: Range<usize>,
    /// (a, b, object): the constraint edges of the representations.
    pub surface_segments: Range<usize>,
    /// (three vertices, object, rest facet or `u32::MAX`): the triangles of the objects out of the mesh.
    pub unmeshed: Range<usize>,
    /// (a, b): the creases of the objects out of the mesh (`creases`).
    pub creases: Range<usize>,
    pub tet_count: usize,
    /// The subsegments of intersection curves among the segments.
    pub curves: usize,
    /// The mesh's version when the data was filled.
    pub mesh_version: u64,
    /// The cells of a split scene as tinted glass (`cells_glass`): every cell's sub-box, its six faces as triangles in
    /// the cell's colour. Empty for a single world. Filled whatever the layers: a few dozen boxes at most.
    pub glass: Vec<ColorVertex>,
    /// The membranes' outlines: the edges of the cells' sub-boxes that are not edges of the cube, once each, as lines.
    pub membranes: Vec<ColorVertex>,
    /// The faces of the visibility model as its training data has them, if asked and the scene is one world.
    pub model: Option<crate::infer::SceneFaces>,
}

impl MeshDraw {
    /// Set the optional sRGB material word on surface records by their global object ID.
    pub fn apply_surface_colors(&mut self, colors: &BTreeMap<u32, [u8; 3]>) {
        if colors.is_empty() {
            return;
        }
        for range in [self.triangles.clone(), self.unmeshed.clone()] {
            for triangle in self.surface[range].as_chunks_mut::<TRIANGLE_WORDS>().0 {
                triangle[5] = colors.get(&triangle[3]).map_or(0, |&[r, g, b]| u32::from_le_bytes([r, g, b, 255]));
            }
        }
    }

    pub fn edge_count(&self) -> usize {
        self.edges.len() / EDGE_WORDS
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len() / TRIANGLE_WORDS
    }

    /// The bytes the GPU buffers take of this data.
    pub fn buffer_bytes(&self) -> usize {
        4 * (self.mesh.len() + self.surface.len())
    }
}

/// Fills the draw data of a world: the arrays asked for.
pub fn mesh_draw(world: &World, fill: Fill) -> MeshDraw {
    let m = world.mesh();
    let mut mesh = Vec::new();
    if fill.mesh() {
        mesh.reserve(3 * m.positions.len());
        for v in 0..m.positions.len() as VertexId {
            mesh.extend(display_position(m, v).map(f32::to_bits));
        }
    }
    let positions = 0..mesh.len();
    let edges = array(&mut mesh, fill.edges, |out| edges(m, out));
    let marked = array(&mut mesh, fill.marked, |out| marked(m, out));
    let mut curves = 0;
    let segments = array(&mut mesh, fill.segments, |out| {
        for (&(a, b), s) in &m.segments {
            let status = inspect::segment_status(m, a, b, s);
            curves += (status & 8 != 0) as usize;
            out.extend([a, b, status]);
        }
    });
    let flags = array(&mut mesh, fill.vertices, |out| out.extend(m.vertices.iter().map(|v| v.flags() as u32)));

    let mut surface = Vec::new();
    let (mut surface_positions, mut triangles, mut surface_segments, mut unmeshed, mut creases) = (0..0, 0..0, 0..0, 0..0, 0..0);
    if fill.surfaces {
        [surface_positions, triangles, surface_segments, unmeshed, creases] = surfaces(&Source::single(world), &mut surface);
    }
    MeshDraw {
        fill,
        mesh,
        positions,
        edges,
        marked,
        segments,
        flags,
        surface,
        surface_positions,
        triangles,
        surface_segments,
        unmeshed,
        creases,
        tet_count: m.tet_count(),
        curves,
        mesh_version: m.mesh_version,
        glass: Vec::new(),
        membranes: Vec::new(),
        model: fill.model.then(|| crate::infer::scene_faces_of(world)),
    }
}

/// The draw data of a scene before its tet mesh (T1.38; docs/mimari/agsiz-sahne.md "5."), in the layout of `mesh_draw`:
/// no array of the mesh, and the objects' prepared surfaces at rest as the surfaces' arrays (each triangle with its
/// facet, which is its rest facet; the constraint edges), with the glb nodes' colours. A facet two objects share is
/// drawn by both: without the mesh there is no arrangement to tell it. The model's faces are those surfaces' too.
pub fn bare_draw(bare: &crate::bare::Bare, fill: Fill) -> MeshDraw {
    let mut surface = Vec::new();
    let (mut surface_positions, mut triangles, mut surface_segments) = (0..0, 0..0, 0..0);
    if fill.surfaces {
        for s in bare.surfaces() {
            for p in &s.vertices {
                surface.extend(to_display(p).map(f32::to_bits));
            }
        }
        surface_positions = 0..surface.len();
        let mut base = 0u32;
        for (o, s) in bare.surfaces().enumerate() {
            for (tri, &facet) in s.triangles.iter().zip(&s.facet_of) {
                surface.extend([tri[0] + base, tri[1] + base, tri[2] + base, o as u32, facet, 0]);
            }
            base += s.vertices.len() as u32;
        }
        triangles = surface_positions.end..surface.len();
        base = 0;
        for (o, s) in bare.surfaces().enumerate() {
            for segment in &s.segments {
                surface.extend([segment.vertices[0] + base, segment.vertices[1] + base, o as u32]);
            }
            base += s.vertices.len() as u32;
        }
        surface_segments = triangles.end..surface.len();
    }
    let end = surface.len();
    let mut draw = MeshDraw {
        fill,
        mesh: Vec::new(),
        positions: 0..0,
        edges: 0..0,
        marked: 0..0,
        segments: 0..0,
        flags: 0..0,
        surface,
        surface_positions,
        triangles,
        surface_segments,
        unmeshed: end..end,
        creases: end..end,
        tet_count: 0,
        curves: 0,
        mesh_version: bare.version,
        glass: Vec::new(),
        membranes: Vec::new(),
        model: fill.model.then(|| crate::infer::scene_faces(bare.surfaces())),
    };
    draw.apply_surface_colors(bare.colors());
    draw
}

/// The draw data of a scene of cells (T1.7b; docs/mimari/hucreli-oturum.md "6."), in the layout of `mesh_draw`: the
/// drawing thread and the graphics card take it as they take a single world's. Every cell is filled on this thread and
/// nothing is kept: the oracle of `sectors_draw_on`, which gives the same words.
pub fn sectors_draw(cells: &Sectors, fill: Fill) -> MeshDraw {
    sectors_draw_on(cells, fill, None, &mut KeptPieces::default())
}

/// A cell's share of the mesh's arrays (T1.15b; `cell_piece`): the arrays in the cell's own vertex numbers, before
/// the cells are put one after another.
#[derive(Default)]
struct CellPiece {
    vertices: u32,
    curves: usize,
    positions: Vec<u32>,
    edges: Vec<u32>,
    marked: Vec<u32>,
    segments: Vec<u32>,
    flags: Vec<u32>,
}

/// What a cell's piece is filled from (T1.15c): its world (`Sectors::stamp`) and its mesh's version, its sub-box, the
/// arrays asked for, the global id of each of its local ids and whether the cell is that object's home.
#[derive(Clone, PartialEq)]
struct PieceKey {
    stamp: u64,
    version: u64,
    sub_box: (Point, Point),
    fill: Fill,
    ids: Vec<u32>,
    homes: Vec<bool>,
}

/// The cells' pieces of the draw data kept between fills (T1.15c; docs/mimari/hucreli-oturum.md "6."): a cell whose
/// key has not changed since its piece was filled is not filled again. The core thread keeps one for its scene.
#[derive(Default)]
pub struct KeptPieces {
    pieces: Vec<Option<(PieceKey, CellPiece)>>,
    /// The cells the last fill filled.
    pub filled: usize,
}

/// The draw data of a scene of cells, as `sectors_draw` gives it (T1.15; docs/mimari/hucreli-oturum.md "6."):
/// - The mesh's arrays are the cells' one after another: a cell's vertex ids are moved by the vertices of the cells
///   before it. The vertices' flags are every cell's.
/// - A cell draws the edges of the tets whose centroid its sub-box holds (`GridSplit::cell_of_tet`): a place is drawn
///   once, by one mesh. Each edge has its degree in the cell's mesh.
/// - The marked faces and the constraint segments of an object come from the mesh of its home: objects by their global
///   ids, facets by the numbers of the home's mesh.
/// - The surfaces are the single world's (`surfaces`): every object once, from the world of its home.
/// - The cells' glass and the membranes' outlines (`cells_glass`; T1.12), whatever the layers.
///
/// Each cell's piece (`cell_piece`) and the surfaces are units on the threads of `pool` (K26), the largest first; a
/// piece whose key `kept` holds is not filled again (T1.15c). The pieces are put together on this thread in cell order:
/// the words do not depend on the threads, their number or what was kept (K4).
pub fn sectors_draw_on(cells: &Sectors, fill: Fill, pool: Option<&Pool>, kept: &mut KeptPieces) -> MeshDraw {
    let ledger = cells.ledger();
    let split = ledger.grid_split();
    let worlds = cells.worlds();
    let keys: Vec<PieceKey> = (0..worlds.len())
        .map(|c| {
            let ids = ledger.ids(c as u32).to_vec();
            let homes = ids.iter().map(|&o| o != GONE && ledger.home(o) == Some(c as u32)).collect();
            PieceKey { stamp: cells.stamp(c), version: worlds[c].mesh().mesh_version, sub_box: split.sub_box(c as u32), fill, ids, homes }
        })
        .collect();
    kept.pieces.resize_with(worlds.len(), || None);
    let stale: Vec<usize> = (0..worlds.len()).filter(|&c| kept.pieces[c].as_ref().is_none_or(|(key, _)| *key != keys[c])).collect();
    kept.filled = stale.len();
    // The units: the stale cells, then the surfaces; done largest first (the tets of a cell's mesh, the surfaces first).
    enum Unit {
        Cell(CellPiece),
        Surfaces(Vec<u32>, [Range<usize>; 5]),
    }
    let units = stale.len() + fill.surfaces as usize;
    let unit = |i: usize| match stale.get(i) {
        Some(&c) => Unit::Cell(cell_piece(cells, c, fill, &keys[c].homes)),
        None => {
            let mut surface = Vec::new();
            let ranges = surfaces(&Source::cells(cells), &mut surface);
            Unit::Surfaces(surface, ranges)
        }
    };
    let done: Vec<Unit> = match pool {
        Some(pool) if units > 1 && pool.threads() > 1 => {
            let mut order: Vec<usize> = (0..units).collect();
            order.sort_by_key(|&i| (std::cmp::Reverse(stale.get(i).map_or(usize::MAX, |&c| worlds[c].mesh().tet_count())), i));
            pool.map(&order, &|_, i| unit(i))
        }
        _ => (0..units).map(unit).collect(),
    };
    let mut surface = Vec::new();
    let (mut surface_positions, mut triangles, mut surface_segments, mut unmeshed, mut creases) = (0..0, 0..0, 0..0, 0..0, 0..0);
    for (i, u) in done.into_iter().enumerate() {
        match u {
            Unit::Cell(piece) => {
                let c = stale[i];
                kept.pieces[c] = Some((keys[c].clone(), piece));
            }
            Unit::Surfaces(words, ranges) => {
                surface = words;
                [surface_positions, triangles, surface_segments, unmeshed, creases] = ranges;
            }
        }
    }
    let pieces: Vec<&CellPiece> = kept.pieces.iter().map(|p| &p.as_ref().expect("every cell's piece is filled").1).collect();
    let mut bases = Vec::with_capacity(pieces.len());
    let mut base = 0u32;
    for p in &pieces {
        bases.push(base);
        base += p.vertices;
    }
    let words: usize = pieces.iter().map(|p| p.positions.len() + p.edges.len() + p.marked.len() + p.segments.len() + p.flags.len()).sum();
    let mut mesh = Vec::with_capacity(words);
    let positions = array(&mut mesh, true, |out| pieces.iter().for_each(|p| out.extend_from_slice(&p.positions)));
    let edges = array(&mut mesh, true, |out| {
        for (p, &v) in pieces.iter().zip(&bases) {
            out.extend(p.edges.as_chunks::<EDGE_WORDS>().0.iter().flat_map(|e| [e[0] + v, e[1] + v, e[2]]));
        }
    });
    let marked = array(&mut mesh, true, |out| {
        for (p, &v) in pieces.iter().zip(&bases) {
            out.extend(p.marked.as_chunks::<MARKED_WORDS>().0.iter().flat_map(|f| [f[0] + v, f[1] + v, f[2] + v, f[3], f[4]]));
        }
    });
    let segments = array(&mut mesh, true, |out| {
        for (p, &v) in pieces.iter().zip(&bases) {
            out.extend(p.segments.as_chunks::<SEGMENT_WORDS>().0.iter().flat_map(|s| [s[0] + v, s[1] + v, s[2]]));
        }
    });
    let flags = array(&mut mesh, true, |out| pieces.iter().for_each(|p| out.extend_from_slice(&p.flags)));
    let curves = pieces.iter().map(|p| p.curves).sum();
    let (glass, membranes) = cells_glass(split);
    MeshDraw {
        fill,
        mesh,
        positions,
        edges,
        marked,
        segments,
        flags,
        surface,
        surface_positions,
        triangles,
        surface_segments,
        unmeshed,
        creases,
        tet_count: cells.tets(),
        curves,
        mesh_version: cells.version(),
        glass,
        membranes,
        model: None,
    }
}

/// Cell c's piece of the mesh's arrays (T1.15b): the arrays `fill` asks for, of its mesh, in its own numbers. `homes`
/// tells of each local id whether c is the object's home.
/// - The tet's cell is found once (`GridSplit::cell_of_tet`) for its edges.
/// - An edge is a word: the smaller vertex id (below 2^31) in bits 33 and up, the larger in bits 1 to 32, bit 0 set for
///   an edge of a tet drawn. Sorted, an edge's words follow each other, those of the tets drawn last.
fn cell_piece(cells: &Sectors, c: usize, fill: Fill, homes: &[bool]) -> CellPiece {
    let (ledger, m) = (cells.ledger(), cells.worlds()[c].mesh());
    let (split, ids) = (ledger.grid_split(), ledger.ids(c as u32));
    // The object of a facet, by global id, if c is its home: c draws its faces and segments.
    let homed = |facet: u32| {
        let local = m.facets.get(facet as usize).map(|f| f.object())? as usize;
        homes[local].then_some(ids[local])
    };
    let mut p = CellPiece { vertices: m.positions.len() as u32, ..CellPiece::default() };
    if fill.mesh() {
        p.positions.reserve(3 * m.positions.len());
        for v in 0..m.positions.len() as VertexId {
            p.positions.extend(display_position(m, v).map(f32::to_bits));
        }
    }
    if fill.edges {
        assert!(m.positions.len() < 1 << 31, "an edge's word holds the smaller vertex id in 31 bits");
        let mut keys: Vec<u64> = Vec::with_capacity(6 * m.tet_count());
        for t in m.active_tets() {
            let (v, here) = (m.tet(t).vertices(), split.cell_of_tet(m, t) == c as u32);
            for i in 0..4 {
                for j in i + 1..4 {
                    keys.push((v[i].min(v[j]) as u64) << 33 | (v[i].max(v[j]) as u64) << 1 | here as u64);
                }
            }
        }
        keys.sort_unstable();
        for run in keys.chunk_by(|x, y| x >> 1 == y >> 1) {
            let last = run[run.len() - 1];
            if last & 1 == 1 {
                p.edges.extend([(last >> 33) as u32, (last >> 1) as u32, run.len() as u32]);
            }
        }
    }
    if fill.marked {
        let mut faces = Vec::new();
        marked(m, &mut faces);
        for f in faces.as_chunks::<MARKED_WORDS>().0 {
            if let Some(o) = homed(f[3]) {
                p.marked.extend([f[0], f[1], f[2], f[3], o]);
            }
        }
    }
    if fill.segments {
        for (&(a, b), s) in &m.segments {
            if s.wings.first().and_then(|&f| homed(f)).is_some() {
                let status = inspect::segment_status(m, a, b, s);
                p.curves += (status & 8 != 0) as usize;
                p.segments.extend([a, b, status]);
            }
        }
    }
    if fill.vertices {
        p.flags.extend(m.vertices.iter().map(|v| v.flags() as u32));
    }
    p
}

/// The alpha of a face of a cell's glass: a few faces over each other still let the scene through.
pub const GLASS_ALPHA: u8 = 34;
/// The colour of the membranes' outlines.
pub const MEMBRANE_COLOR: [u8; 4] = [226, 232, 240, 160];

/// The colour of cell c's glass (RGBA bytes, as the screen takes them): hues of cells that follow each other stay
/// apart.
pub fn cell_glass_color(c: u32) -> [u8; 4] {
    let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    let [r, g, b] = encode(hsl((c as f32 * GOLDEN + 0.55).fract(), 0.9, 0.5));
    [byte(r), byte(g), byte(b), GLASS_ALPHA]
}

/// The cells of a split as the "Hücreler" layer draws them (T1.12; docs/mimari/hucreli-oturum.md "10."): every
/// cell's closed sub-box on the grid (`GridSplit::sub_box`; the outer ones reach the cube's faces) as glass, 36 vertices
/// a cell in the order of the cells, and the edges of the sub-boxes that are not edges of the cube as lines, each once
/// (neighbouring cells share theirs: the split is a product of slabs). Only the display transform is done here (K6).
pub fn cells_glass(split: &GridSplit) -> (Vec<ColorVertex>, Vec<ColorVertex>) {
    let mut glass = Vec::with_capacity(36 * split.cells());
    let mut edges = BTreeSet::new();
    for c in 0..split.cells() as u32 {
        let (lo, hi) = split.sub_box(c);
        let color = cell_glass_color(c);
        // Corner i of the box: bit k of i takes the high side on axis k.
        let corner = |i: usize| -> Point { [0, 1, 2].map(|k| if i >> k & 1 == 1 { hi[k] } else { lo[k] }) };
        // A face turns counter-clockwise seen from outside the box: the glass draws the faces that face the camera.
        for k in 0..3 {
            let (u, v) = (1 << ((k + 1) % 3), 1 << ((k + 2) % 3));
            for side in [0, 1 << k] {
                let quad = if side == 0 { [side, side | v, side | u | v, side | u] } else { [side, side | u, side | u | v, side | v] };
                glass.extend([0, 1, 2, 0, 2, 3].map(|j| ColorVertex { position: to_display(&corner(quad[j])), color }));
            }
        }
        for i in 0..8 {
            for k in (0..3).filter(|&k| i >> k & 1 == 0) {
                let (a, b) = (corner(i), corner(i | 1 << k));
                let on_cube_edge = (0..3).filter(|&j| j != k).all(|j| a[j] == 0 || a[j] == S);
                if !on_cube_edge {
                    edges.insert((a, b));
                }
            }
        }
    }
    let membranes = edges.into_iter().flat_map(|(a, b)| [a, b]).map(|p| ColorVertex { position: to_display(&p), color: MEMBRANE_COLOR }).collect();
    (glass, membranes)
}

/// The display position of a vertex as the draw packet places it: a deep vertex at the grid point of its cell.
pub fn display_position(m: &Mesh, v: VertexId) -> [f32; 3] {
    let p: Point = if m.is_deep(v) && m.has_position(v) { m.near(v) } else { m.positions[v as usize] };
    to_display(&p)
}

/// Appends an array to the words if it is asked for; the range it takes.
fn array(words: &mut Vec<u32>, wanted: bool, fill: impl FnOnce(&mut Vec<u32>)) -> Range<usize> {
    let start = words.len();
    if wanted {
        fill(words);
    }
    start..words.len()
}

/// Every edge of the active tets once, sorted, with the number of tets around it.
fn edges(m: &Mesh, out: &mut Vec<u32>) {
    let mut keys: Vec<u64> = Vec::with_capacity(6 * m.tet_count());
    for t in m.active_tets() {
        let v = m.tet(t).vertices();
        for i in 0..4 {
            for j in i + 1..4 {
                keys.push((v[i].min(v[j]) as u64) << 32 | v[i].max(v[j]) as u64);
            }
        }
    }
    keys.sort_unstable();
    let mut k = 0;
    while k < keys.len() {
        let degree = keys[k..].iter().take_while(|&&key| key == keys[k]).count();
        out.extend([(keys[k] >> 32) as u32, keys[k] as u32, degree as u32]);
        k += degree;
    }
}

/// The marked faces, each once, with the outward vertices of the first tet that holds it.
fn marked(m: &Mesh, out: &mut Vec<u32>) {
    for t in m.active_tets() {
        let r = m.tet(t);
        for i in 0..4 {
            let Neighbor::Tet(across) = r.neighbor(i) else { continue };
            // The tet across comes first if its slot is the lower one and it holds the mark too.
            if r.mark(i) < 0 || (across < t && m.tet(across).mark(r.nface(i)) >= 0) {
                continue;
            }
            let facet = r.mark(i) as u32;
            let object = m.facets.get(facet as usize).map_or(u32::MAX, |f| f.object());
            out.extend(r.face(i));
            out.extend([facet, object]);
        }
    }
}

/// Where the surfaces' arrays read the objects: the worlds, the global id of each local id of each, and for each
/// object (by global id) the world that draws it with its id there; the objects with a gap and those out of the mesh,
/// by global id, ascending. A single world draws its own objects; a scene of cells draws each object from its home
/// (docs/mimari/hucreli-oturum.md "6.").
struct Source<'a> {
    worlds: Vec<&'a World>,
    ids: Vec<Vec<u32>>,
    at: Vec<(usize, u32)>,
    gapped: BTreeSet<u32>,
    unmeshed: Vec<u32>,
}

impl<'a> Source<'a> {
    fn single(world: &'a World) -> Self {
        let n = world.arrangement().representations.len() as u32;
        Self {
            worlds: vec![world],
            ids: vec![(0..n).collect()],
            at: (0..n).map(|o| (0, o)).collect(),
            gapped: world.gapped().into_iter().collect(),
            unmeshed: world.unmeshed().iter().map(|u| u.object).collect(),
        }
    }

    fn cells(cells: &'a Sectors) -> Self {
        let ledger = cells.ledger();
        let worlds: Vec<&World> = cells.worlds().iter().collect();
        let ids: Vec<Vec<u32>> = (0..worlds.len() as u32).map(|c| ledger.ids(c).to_vec()).collect();
        let at = (0..ledger.objects().len() as u32)
            .map(|o| {
                let home = ledger.home(o).expect("a loaded object has a home");
                (home as usize, ledger.local(o, home).expect("the home holds the object"))
            })
            .collect();
        Self { worlds, ids, at, gapped: ledger.gapped().iter().copied().collect(), unmeshed: ledger.unmeshed().iter().map(|u| u.object).collect() }
    }

    /// The world that draws object o, and its id there.
    fn object(&self, o: u32) -> (&'a World, u32) {
        let (w, l) = self.at[o as usize];
        (self.worlds[w], l)
    }
}

/// The objects' representations at their poses, with the rest facet a moving object keeps its colours by, their
/// constraint edges, and the objects out of the mesh with their triangles at their poses (as the surface packet gives
/// them). Returns the ranges of the positions, the triangles, the constraint edges, the triangles out of the mesh and
/// their creases. Objects are written by their global ids, each from the world that draws it (`Source`).
///
/// The surface of an object with a gap is its shell (`World::representation`), drawn by its pieces (T0.6c): the core
/// clips the shell's triangles by the input triangles (`tetra::intersect::drawn`; a kept facet is triangulated as a
/// whole and may spread over several of them), and each piece lies in one. Their corners that are no vertices of the
/// shell follow its vertices.
fn surfaces(src: &Source, out: &mut Vec<u32>) -> [Range<usize>; 5] {
    let objects = src.at.len() as u32;
    // The first owner of each shared facet draws it; a world gives the shared facets of the objects it draws.
    let mut drawer: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for (w, world) in src.worlds.iter().enumerate() {
        let global = |l: u32| src.ids[w][l as usize];
        for shared in &world.arrangement().shared_facets {
            let first = global(shared.owners[0].0);
            for &(object, facet, _) in &shared.owners {
                let o = global(object);
                if src.at[o as usize].0 == w {
                    drawer.insert((o, facet), first);
                }
            }
        }
    }
    let drawings: Vec<Option<(Drawn, &Surface)>> = (0..objects)
        .map(|o| {
            let (world, l) = src.object(o);
            let whole = world.prepared().get(l as usize).and_then(|p| p.surface.as_deref()).filter(|_| src.gapped.contains(&o))?;
            Some((drawn(whole, world.representation(l)), whole))
        })
        .collect();
    let mut bases = Vec::with_capacity(objects as usize);
    let mut base = 0u32;
    for o in 0..objects {
        let (world, l) = src.object(o);
        let s = world.representation(l);
        bases.push(base);
        base += s.vertices.len() as u32;
        for p in &s.vertices {
            out.extend(to_display(p).map(f32::to_bits));
        }
        for r in drawings[o as usize].iter().flat_map(|(d, _)| &d.points) {
            out.extend(to_display_f64(r.to_f64()).map(f32::to_bits));
            base += 1;
        }
    }
    // The objects out of the mesh: the prepared surface at the pose, or the input triangles with each vertex rounded
    // on its own for an object that preparation rejected at its pose.
    let mut out_of_mesh: Vec<[u32; 5]> = Vec::new();
    for &object in &src.unmeshed {
        let (world, l) = src.object(object);
        let o = l as usize;
        let rest_of = |input: u32| world.origins().get(o).and_then(|g| g.get(input as usize)).map_or(u32::MAX, |g| g[1]);
        match world.prepared()[o].surface.as_ref() {
            Some(s) => {
                out_of_mesh.extend(s.triangles.iter().zip(&s.input_triangle).map(|(t, &input)| [t[0] + base, t[1] + base, t[2] + base, object, rest_of(input)]));
                base += s.vertices.len() as u32;
                for p in &s.vertices {
                    out.extend(to_display(p).map(f32::to_bits));
                }
            }
            None => {
                let input = &world.objects()[o];
                let posed = world.poses()[o].apply(&input.positions, world.centre(l));
                let Some(Ok(points)) = world.map().map(|map| posed.iter().map(|p| map.to_grid(*p)).collect::<Result<Vec<_>, _>>()) else { continue };
                out_of_mesh.extend(input.triangles.iter().enumerate().map(|(t, v)| [v[0] + base, v[1] + base, v[2] + base, object, rest_of(t as u32)]));
                base += points.len() as u32;
                for p in &points {
                    out.extend(to_display(p).map(f32::to_bits));
                }
            }
        }
    }
    let positions = 0..out.len();
    for o in 0..objects {
        let (world, l) = src.object(o);
        let (s, b) = (world.representation(l), bases[o as usize]);
        // (corners, facet, input triangle) of every triangle drawn: the shell's pieces, or the representation's own.
        let triangles: Vec<([u32; 3], u32, u32)> = match &drawings[o as usize] {
            Some((d, whole)) => d.triangles.iter().map(|p| (p.vertices, s.facet_of[p.kept as usize], whole.input_triangle[p.whole as usize])).collect(),
            None => s.triangles.iter().enumerate().map(|(t, tri)| (*tri, s.facet_of[t], s.input_triangle[t])).collect(),
        };
        let rest = rest_facets(world, l, s.facets.len(), &triangles);
        for (tri, facet, _) in triangles {
            if drawer.get(&(o, facet)).is_some_and(|&first| first != o) {
                continue;
            }
            out.extend([tri[0] + b, tri[1] + b, tri[2] + b, o, rest[facet as usize], 0]);
        }
    }
    let triangles = positions.end..out.len();
    for o in 0..objects {
        let (world, l) = src.object(o);
        let (s, b) = (world.representation(l), bases[o as usize]);
        for segment in &s.segments {
            out.extend([segment.vertices[0] + b, segment.vertices[1] + b, o]);
        }
    }
    let segments = triangles.end..out.len();
    out.extend(out_of_mesh.iter().flat_map(|record| record.iter().copied().chain([0])));
    let unmeshed = segments.end..out.len();
    let lines = creases(&out[positions.clone()], &out_of_mesh);
    out.extend(lines);
    [positions, triangles, segments, unmeshed.clone(), unmeshed.end..out.len()]
}

/// The creases of the objects out of the mesh, as the source project's viewer draws them (its edges geometry at one
/// degree): an edge with one triangle, or between two triangles whose planes are more than a degree apart. A choice of
/// what to draw, made on the display positions; it decides nothing about the mesh (K6).
fn creases(positions: &[u32], triangles: &[[u32; 5]]) -> Vec<u32> {
    let at = |v: u32| -> [f64; 3] { [0, 1, 2].map(|k| f32::from_bits(positions[3 * v as usize + k]) as f64) };
    let normals: Vec<Option<[f64; 3]>> = triangles
        .iter()
        .map(|t| {
            let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
            let (u, v) = ([0, 1, 2].map(|k| b[k] - a[k]), [0, 1, 2].map(|k| c[k] - a[k]));
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            (length > 0.0).then(|| n.map(|c| c / length))
        })
        .collect();
    let mut sides: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (t, triangle) in triangles.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (triangle[k], triangle[(k + 1) % 3]);
            sides.entry((a.min(b), a.max(b))).or_default().push(t);
        }
    }
    let smooth = (1.0f64).to_radians().cos();
    let mut lines = Vec::new();
    for ((a, b), triangles) in sides {
        let flat = match triangles[..] {
            [s, t] => matches!((normals[s], normals[t]), (Some(m), Some(n)) if m[0] * n[0] + m[1] * n[1] + m[2] * n[2] > smooth),
            _ => false,
        };
        if !flat {
            lines.extend([a, b]);
        }
    }
    lines
}

/// A linear colour as the screen takes it (the sRGB transfer; shaders/scene.wgsl `encode`).
pub fn encode(color: [f32; 3]) -> [f32; 3] {
    color.map(|c| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
    })
}

/// A colour from its hue, saturation and lightness (each 0 to 1), as the source project's viewer computes it.
pub fn hsl(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let channel = |n: f32| {
        let k = (n + hue.rem_euclid(1.0) * 12.0) % 12.0;
        lightness - chroma / 2.0 * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [channel(0.0), channel(8.0), channel(4.0)]
}

/// The golden ratio's fraction: hues of ids that follow each other stay apart.
pub const GOLDEN: f32 = 0.618_034;

/// The hue of a facet of an object, shared by the surfaces and the camera view (shaders/scene.wgsl `facet_hue`).
pub fn facet_hue(object: u32, facet: u32) -> f32 {
    (object as f32 * 0.31 + facet as f32 * GOLDEN).fract()
}

/// A vertex with its colour, for the layers drawn from plain vertex buffers.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ColorVertex {
    pub position: [f32; 3],
    pub color: [u8; 4],
}

/// The camera a view was taken with, in display coordinates (display directions are grid directions): where the
/// window's camera stands while it looks through the tet mesh camera, and where the GPU oracle's does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewCamera {
    pub eye: [f32; 3],
    pub look: [f32; 3],
    pub up: [f32; 3],
    /// The vertical angle in radians.
    pub angle: f32,
    pub aspect: f32,
}

/// The sizes of a view that its result line gives besides the core's statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewCounts {
    /// The visible parts, and those of them seen from inside their object (K26).
    pub parts: usize,
    pub inner: usize,
    pub rings: usize,
    pub cells: usize,
    pub traces: usize,
    pub silhouettes: usize,
}

/// What a tet mesh camera sees, for drawing. The default is a view that was dropped: nothing to draw.
#[derive(Default)]
pub struct ViewDraw {
    /// The visible cells as triangles, in their facets' colours.
    pub cells: Vec<ColorVertex>,
    /// The lines drawn over everything: the outlines of the visible parts, the traces and the silhouettes.
    pub lines: Vec<ColorVertex>,
    /// The frustum: the corner rays from the eye and the loop of their ends on the cube. Not drawn while the window
    /// looks through the camera, and neither is the eye.
    pub frustum: Vec<ColorVertex>,
    /// The camera of the view; none when there is no view.
    pub camera: Option<ViewCamera>,
    pub counts: ViewCounts,
    /// The faces the view sees, in the order of the visibility model's faces, with the share of the screen each covers
    /// (`worker`'s `view_faces`): only while the AI view asks for the model's faces (T3.4e2).
    pub faces: Option<Vec<(u32, f32)>>,
}

pub const RING_COLOR: [u8; 4] = [255, 255, 255, 255];
pub const TRACE_COLOR: [u8; 4] = [255, 92, 138, 255];
pub const SILHOUETTE_COLOR: [u8; 4] = [125, 249, 255, 255];
/// The colour of the frustum and of the eye.
pub const FRUSTUM_COLOR: [u8; 4] = [255, 224, 102, 255];

/// The draw data of the session's last view, read from its camera packet as the source project's viewer reads it
/// (`tetra::inspect::camera_packet`: the core computes the corners in display coordinates); none without a view. A
/// cell is a convex polygon: a fan of triangles. The colour of a cell is its facet's hue, brighter (darker and greyer
/// when the facet is seen from inside, K26). A silhouette names its two vertices: they are placed as the mesh's draw
/// data places them. A scene of cells draws its view through the membranes (`cells_view_draw`).
pub fn view_draw(session: &Session) -> Option<ViewDraw> {
    if let Some(cells) = session.sectors() {
        return cells_view_draw(session, cells);
    }
    let viewed = session.viewed()?;
    let packet = session.camera_packet()?;
    let h = &packet[..];
    let corner = |list: usize, i: usize| -> [f32; 3] {
        let at = h[list] as usize + 3 * i;
        [0, 1, 2].map(|k| f32::from_bits(h[at + k]))
    };
    let mut draw = ViewDraw::default();
    let parts = h[h[camera_header::PART_LIST] as usize..][..6 * h[camera_header::PARTS] as usize].chunks(6);
    draw.counts = ViewCounts {
        parts: h[camera_header::PARTS] as usize,
        inner: parts.filter(|part| part[4] != 0).count(),
        rings: h[camera_header::RINGS] as usize,
        cells: h[camera_header::CELLS] as usize,
        traces: h[camera_header::TRACES] as usize,
        silhouettes: h[camera_header::SILHOUETTES] as usize,
    };
    let mut first = 0;
    // The rest facets of each object seen, once.
    let mut rests: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for c in 0..h[camera_header::CELLS] as usize {
        let at = h[camera_header::CELL_LIST] as usize + 4 * c;
        let [object, facet, corners, inner] = [0, 1, 2, 3].map(|k| h[at + k]);
        let rest = rests.entry(object).or_insert_with(|| own_rest_facets(session.world(), object));
        let color = cell_color(object, rest.get(facet as usize).copied().unwrap_or(facet), inner != 0);
        for k in 1..(corners as usize).saturating_sub(1) {
            for i in [0, k, k + 1] {
                draw.cells.push(ColorVertex { position: corner(camera_header::CELL_CORNER_LIST, first + i), color });
            }
        }
        first += corners as usize;
    }
    let mut first = 0;
    for r in 0..h[camera_header::RINGS] as usize {
        let corners = h[h[camera_header::RING_LIST] as usize + r] as usize;
        for i in 0..corners {
            for k in [i, (i + 1) % corners] {
                draw.lines.push(ColorVertex { position: corner(camera_header::RING_CORNER_LIST, first + k), color: RING_COLOR });
            }
        }
        first += corners;
    }
    // A trace: its facet, then its two ends.
    for t in 0..h[camera_header::TRACES] as usize {
        let at = h[camera_header::TRACE_LIST] as usize + 7 * t + 1;
        for end in 0..2 {
            draw.lines.push(ColorVertex { position: [0, 1, 2].map(|k| f32::from_bits(h[at + 3 * end + k])), color: TRACE_COLOR });
        }
    }
    let mesh = session.world().mesh();
    for &v in &h[h[camera_header::SILHOUETTE_LIST] as usize..][..2 * h[camera_header::SILHOUETTES] as usize] {
        draw.lines.push(ColorVertex { position: display_position(mesh, v), color: SILHOUETTE_COLOR });
    }
    // The frustum: the eye, then where the four corner rays leave the cube.
    let frustum: [[f32; 3]; 5] = [0, 1, 2, 3, 4].map(|i| corner(camera_header::FRUSTUM, i));
    for k in 1..5 {
        for position in [frustum[0], frustum[k], frustum[k], frustum[1 + k % 4]] {
            draw.frustum.push(ColorVertex { position, color: FRUSTUM_COLOR });
        }
    }
    draw.camera = Some(view_camera(&viewed.spec, h));
    Some(draw)
}

/// The colour of a visible cell: its facet's hue, brighter (darker and greyer when it is seen from inside, K26).
fn cell_color(object: u32, rest: u32, inner: bool) -> [u8; 4] {
    let hue = facet_hue(object, rest);
    let [r, g, b] = encode(if inner { hsl(hue, 0.35, 0.35) } else { hsl(hue, 0.8, 0.6) });
    [r, g, b, 1.0].map(|c| (c * 255.0).round() as u8)
}

/// The draw data of the last view of a scene of cells (T1.7c; docs/mimari/hucreli-oturum.md "7."), in the form of a
/// single world's (`view_draw`), read from the core's view through the membranes (`tetra::visibility::SectorView`):
/// - a visible cell is a facet record of its home's mesh: its seen owner is found there (`owner_sides`) and named by its
///   global id, its facet within the object by the object's placement there; its colour is the single world's;
/// - the outlines of the visible parts, the traces (each in its home's mesh) and the silhouettes (their ends are
///   vertices of their home's mesh, placed as the draw data places them);
/// - the frustum from the eye's grid point (`tetra::inspect::frustum_ends`, as the camera packet draws it).
///
/// The core computes every position; nothing here decides what is seen (K6).
pub fn cells_view_draw(session: &Session, cells: &Sectors) -> Option<ViewDraw> {
    let viewed = session.cells_viewed()?;
    let view = session.through();
    let worlds = cells.worlds();
    let parts = view.parts();
    let seen = seen_cells(session, cells);
    let mut draw = ViewDraw {
        counts: ViewCounts {
            parts: parts.len(),
            inner: parts.iter().filter(|p| seen_owner(&p.owners).1).count(),
            rings: parts.iter().map(|p| p.rings.len()).sum(),
            cells: seen.len(),
            traces: view.traces().len(),
            silhouettes: view.flood().silhouettes().len(),
        },
        ..ViewDraw::default()
    };
    // The rest facets of each object seen, once, by global id: its representation is the same in every cell that
    // holds it.
    let mut rests: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for c in &seen {
        let rest = rests.entry(c.object).or_insert_with(|| own_rest_facets(&worlds[c.home], c.local));
        let color = cell_color(c.object, rest.get(c.facet as usize).copied().unwrap_or(c.facet), c.inner);
        for k in 1..c.corners.len().saturating_sub(1) {
            for at in [0, k, k + 1] {
                draw.cells.push(ColorVertex { position: c.corners[at], color });
            }
        }
    }
    for ring in parts.iter().flat_map(|p| &p.rings) {
        let n = ring.len();
        for i in 0..n {
            for k in [i, (i + 1) % n] {
                draw.lines.push(ColorVertex { position: to_display_f64(ring[k].position), color: RING_COLOR });
            }
        }
    }
    for (_, t) in view.traces() {
        for end in t.ends {
            draw.lines.push(ColorVertex { position: to_display_f64(end), color: TRACE_COLOR });
        }
    }
    for s in view.flood().silhouettes() {
        let mesh = worlds[s.home as usize].mesh();
        for v in s.silhouette.ends {
            draw.lines.push(ColorVertex { position: display_position(mesh, v), color: SILHOUETTE_COLOR });
        }
    }
    // The frustum: the eye, then where the four corner rays leave the cube.
    let e = viewed.eye.map(|x| x as f64);
    let ends = inspect::frustum_ends(&e, &viewed.frustum).map(to_display_f64);
    let camera = cells_view_camera(viewed);
    for k in 0..4 {
        for position in [camera.eye, ends[k], ends[k], ends[(k + 1) % 4]] {
            draw.frustum.push(ColorVertex { position, color: FRUSTUM_COLOR });
        }
    }
    draw.camera = Some(camera);
    Some(draw)
}

/// A visible cell of a view through the membranes, as the camera packet names a single world's: the global id of its
/// seen owner, its facet within that object (its index in the object's placement) and whether it is seen from inside;
/// the home whose mesh holds it and the object's local id there; its corners in display coordinates.
pub struct SeenCell {
    pub object: u32,
    pub facet: u32,
    pub inner: bool,
    pub home: usize,
    pub local: u32,
    pub corners: Vec<[f32; 3]>,
}

/// The visible cells of the last view of a scene of cells, by facet id (in the core's order within a facet), whatever
/// the cells' homes: a cell is a facet record of its home's mesh, and its seen owner is found there (`owner_sides`,
/// `seen_owner`). The cells are drawn in this order without writing depth: where the free camera sees two overlap, the
/// later one shows. A single world draws them in its mesh's order (the camera packet's).
pub fn seen_cells(session: &Session, cells: &Sectors) -> Vec<SeenCell> {
    let Some(viewed) = session.cells_viewed() else { return Vec::new() };
    let view = session.through();
    let eye = Pos::Grid(&viewed.eye);
    let mut order: Vec<(usize, &tetra::visibility::Cell, u32)> = view.cells().iter().zip(view.homes()).enumerate().filter(|(_, (c, _))| c.visible).map(|(i, (c, &h))| (i, c, h)).collect();
    order.sort_by_key(|&(i, c, h)| (view.flood().facet_ids(h)[c.facet as usize], i));
    // The facet within its object of each facet record of an object's placement, by (home, local id).
    let mut within: BTreeMap<(usize, u32), BTreeMap<u32, u32>> = BTreeMap::new();
    let mut seen = Vec::new();
    for (_, c, h) in order {
        let (h, world) = (h as usize, &cells.worlds()[h as usize]);
        let (local, inner) = seen_owner(&owner_sides(world.mesh(), c.facet, eye));
        let facets = within.entry((h, local)).or_insert_with(|| world.placements()[local as usize].facets.iter().enumerate().map(|(k, &f)| (f, k as u32)).collect());
        let facet = facets.get(&c.facet).copied().unwrap_or(c.facet);
        let object = cells.ledger().ids(h as u32)[local as usize];
        seen.push(SeenCell { object, facet, inner, home: h, local, corners: c.corners.iter().map(|&p| to_display_f64(p)).collect() });
    }
    seen
}

/// The camera of a view of a scene of cells in display coordinates: the directions it was asked with, and its eye's
/// grid point.
pub fn cells_view_camera(viewed: &CellsViewed) -> ViewCamera {
    let spec = &viewed.spec;
    ViewCamera { eye: to_display(&viewed.eye), look: spec.look.map(|c| c as f32), up: spec.up.map(|c| c as f32), angle: spec.angle as f32, aspect: spec.aspect as f32 }
}

/// The camera of a view in display coordinates: the directions it was asked with, and its eye where the packet of
/// the view puts it.
pub fn view_camera(spec: &ViewSpec, packet: &[u32]) -> ViewCamera {
    let at = packet[camera_header::FRUSTUM] as usize;
    ViewCamera { eye: [0, 1, 2].map(|k| f32::from_bits(packet[at + k])), look: spec.look.map(|c| c as f32), up: spec.up.map(|c| c as f32), angle: spec.angle as f32, aspect: spec.aspect as f32 }
}

/// The rest facet of each facet of an object's representation at its pose: that of the facet's first triangle drawn
/// (`triangles`: corners, facet, input triangle), or the facet itself if that triangle was dropped at rest. A moving
/// object keeps its colours by it.
fn rest_facets(world: &World, object: u32, facets: usize, triangles: &[([u32; 3], u32, u32)]) -> Vec<u32> {
    let origins = world.origins().get(object as usize);
    let mut rest = vec![u32::MAX; facets];
    let mut seen = vec![false; facets];
    for &(_, facet, input) in triangles {
        if !std::mem::replace(&mut seen[facet as usize], true) {
            let own = origins.and_then(|g| g.get(input as usize)).map_or(facet, |g| g[1]);
            rest[facet as usize] = if own == u32::MAX { facet } else { own };
        }
    }
    rest
}

/// The rest facets of an object's representation by its own triangles (the colours of the camera view's cells).
fn own_rest_facets(world: &World, object: u32) -> Vec<u32> {
    let s = world.representation(object);
    let triangles: Vec<([u32; 3], u32, u32)> = s.triangles.iter().enumerate().map(|(t, tri)| (*tri, s.facet_of[t], s.input_triangle[t])).collect();
    rest_facets(world, object, s.facets.len(), &triangles)
}

/// The cube's twelve edges as lines.
pub fn cube_lines() -> Vec<ColorVertex> {
    const COLOR: [u8; 4] = [143, 163, 191, 255];
    let corner = |i: usize| [0, 1, 2].map(|k| if i >> k & 1 == 1 { 0.5 } else { -0.5f32 });
    let mut lines = Vec::new();
    for i in 0..8 {
        for k in 0..3 {
            if i >> k & 1 == 0 {
                lines.push(ColorVertex { position: corner(i), color: COLOR });
                lines.push(ColorVertex { position: corner(i | 1 << k), color: COLOR });
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 2e-3)
    }

    #[test]
    fn colours_follow_the_viewers_rule() {
        // The values Three.js gives for the same hue, saturation and lightness.
        assert!(close(hsl(0.0, 1.0, 0.5), [1.0, 0.0, 0.0]));
        assert!(close(hsl(1.0 / 3.0, 1.0, 0.5), [0.0, 1.0, 0.0]));
        assert!(close(hsl(0.66, 0.6, 0.55), [0.28, 0.3016, 0.82]), "{:?}", hsl(0.66, 0.6, 0.55));
        assert!(close(hsl(0.3, 0.0, 0.55), [0.55; 3]));
    }
}
