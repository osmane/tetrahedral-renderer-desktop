//! Object input (T3.1): scene mapping and rounding, welding, dropped triangles, checks, outward orientation, planar
//! facets, constraint edges, vertex table, report. docs/mimari/glb-ice-aktarma.md "Ön işlem", K5, K8, K13, K14.
//!
//! This layer prepares an object with its own topology only; it does not know the mesh (docs/mimari/katmanlar.md).
//! Every decision after the rounding is exact: welding compares grid points, collinearity, coplanarity and the
//! orientation of facet neighbours use `predicates`, the signed volume is summed in 256 bits.

use std::sync::OnceLock;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::error::MeshError;
use crate::grid::{Point, SceneMap};
use crate::intersect::{Aabb, Bvh, meet_properly};
use crate::predicates::{I256, PlaneFrame, orient2d_in_plane, orient3d, orient3d_det, triangle_normal};

/// One object as the glb reader gives it: world positions (f64) and triangles (docs/mimari/glb-ice-aktarma.md
/// "Okuyucu (JS)"). A node's mesh instance is one object.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectInput {
    pub name: String,
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl ObjectInput {
    /// Structural check before any geometry: finite coordinates (`girdi-koordinat`) and indices in range
    /// (`girdi-indis`).
    pub fn validate(&self) -> Result<(), MeshError> {
        if let Some(p) = self.positions.iter().find(|p| p.iter().any(|c| !c.is_finite())) {
            return Err(MeshError::new("girdi-koordinat", format!("{}: position {p:?} is not finite", self.name)));
        }
        let n = self.positions.len() as u32;
        if let Some((t, tri)) = self.triangles.iter().enumerate().find(|(_, tri)| tri.iter().any(|&i| i >= n)) {
            return Err(MeshError::new("girdi-indis", format!("{}: triangle {t} {tri:?} indexes past {n} positions", self.name)));
        }
        Ok(())
    }
}

/// A part of an input (K102, docs/mimari/girdi-parcalari.md): the triangles joined by edges whose ends are at exactly
/// equal positions, an object of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct InputPart {
    /// The part as an object: `<name>/<k>` and the input vertices its triangles use, in input order; an input of one
    /// part keeps its name and every position (the mapping is built from them, K14).
    pub input: ObjectInput,
    /// The input vertex of each vertex of the part.
    pub input_vertices: Vec<u32>,
    /// The input triangle of each triangle of the part, ascending.
    pub input_triangles: Vec<u32>,
    /// Triangles of an open part turned to the orientation of its first triangle (a warning).
    pub turned: u32,
}

/// Splits an input into its parts (K102, docs/mimari/girdi-parcalari.md "1."-"4."). Triangles that share an edge
/// whose two ends are at equal positions (equal f64 values: input vertices at one position are one, -0 is 0) are in
/// one part, however many triangles the edge has and whichever way they run it; a corner joins nothing. Parts come in
/// the order of their first triangle; an input of at most one part is given as it is, apart from an open part's turned
/// triangles. A triangle with two corners at one position has no surface (preparation drops it): it joins through its
/// one edge, if it has one, and is neither counted on edges nor turned.
///
/// An open part (an edge in one triangle) whose every edge is in at most two triangles is turned to the orientation of
/// its first triangle, spreading across its edges; one that cannot be oriented is not turned. A closed part, or one with
/// an edge in three or more triangles, is not touched: preparation meets it with its rules. Fails only as
/// `ObjectInput::validate`. The work is the sort of the edges, in the size of the input.
pub fn split_into_parts(input: &ObjectInput) -> Result<Vec<InputPart>, MeshError> {
    input.validate()?;
    let n = input.triangles.len();
    // Position classes: input vertices at equal positions share one (adding 0 turns -0 into 0).
    let key = |i: u32| input.positions[i as usize].map(|c| (c + 0.0).to_bits());
    let mut order: Vec<u32> = (0..input.positions.len() as u32).collect();
    order.sort_unstable_by_key(|&i| (key(i), i));
    let mut class = vec![0u32; input.positions.len()];
    for (j, w) in order.iter().enumerate() {
        class[*w as usize] = if j > 0 && key(order[j - 1]) == key(*w) { class[order[j - 1] as usize] } else { j as u32 };
    }
    // (edge by position classes ascending, triangle, corner opposite the edge, edge runs from the lower class, the
    // triangle has a surface)
    let mut uses: Vec<([u32; 2], u32, u8, bool, bool)> = Vec::with_capacity(3 * n);
    let mut real = vec![false; n];
    for (t, tri) in input.triangles.iter().enumerate() {
        let c = tri.map(|i| class[i as usize]);
        real[t] = c[0] != c[1] && c[1] != c[2] && c[2] != c[0];
        for k in 0..3 {
            let (a, b) = (c[(k + 1) % 3], c[(k + 2) % 3]);
            if a != b {
                uses.push(([a.min(b), a.max(b)], t as u32, k as u8, a < b, real[t]));
            }
        }
    }
    uses.sort_unstable();

    let mut parent: Vec<u32> = (0..n as u32).collect();
    fn root(parent: &mut [u32], mut x: u32) -> u32 {
        while parent[x as usize] != x {
            parent[x as usize] = parent[parent[x as usize] as usize];
            x = parent[x as usize];
        }
        x
    }
    for group in uses.chunk_by(|x, y| x.0 == y.0) {
        for u in &group[1..] {
            let (r, s) = (root(&mut parent, group[0].1), root(&mut parent, u.1));
            if r != s {
                parent[r.max(s) as usize] = r.min(s);
            }
        }
    }
    // Parts by their first triangle: a root is its part's lowest triangle.
    let mut part_of = vec![0u32; n];
    let mut count = 0u32;
    for t in 0..n {
        let r = root(&mut parent, t as u32) as usize;
        part_of[t] = if r == t {
            count += 1;
            count - 1
        } else {
            part_of[r]
        };
    }

    // Edges of the triangles with a surface: an open part has one in one triangle, a part not to touch one in three or
    // more. Across an edge in two triangles: the neighbour and whether it runs the edge the same way.
    let parts = count as usize;
    let (mut open, mut fixed) = (vec![false; parts], vec![false; parts]);
    let mut across = vec![[(NONE, false); 3]; n];
    for group in uses.chunk_by(|x, y| x.0 == y.0) {
        let mut on = group.iter().filter(|u| u.4);
        let Some(x) = on.next() else { continue };
        let p = part_of[x.1 as usize] as usize;
        match (on.next(), on.next()) {
            (None, _) => open[p] = true,
            (Some(y), None) => {
                across[x.1 as usize][x.2 as usize] = (y.1, x.3 == y.3);
                across[y.1 as usize][y.2 as usize] = (x.1, x.3 == y.3);
            }
            _ => fixed[p] = true,
        }
    }
    // Orientation of an open part from its first triangle with a surface: across an edge the neighbour is turned if the
    // two run it the same way and this one stays, or the other way round. A part that cannot be oriented keeps its own.
    let mut turn = vec![false; n];
    let mut seen = vec![false; n];
    let mut orientable = vec![true; parts];
    let mut stack = Vec::new();
    for t in 0..n {
        let p = part_of[t] as usize;
        if !open[p] || fixed[p] || !real[t] || seen[t] {
            continue;
        }
        seen[t] = true;
        stack.push(t as u32);
        while let Some(s) = stack.pop() {
            for &(u, same) in &across[s as usize] {
                if u == NONE {
                    continue;
                }
                let want = turn[s as usize] ^ same;
                if !seen[u as usize] {
                    seen[u as usize] = true;
                    turn[u as usize] = want;
                    stack.push(u);
                } else if turn[u as usize] != want {
                    orientable[p] = false;
                }
            }
        }
    }
    let turned_triangle = |t: usize| {
        let p = part_of[t] as usize;
        turn[t] && orientable[p]
    };
    let triangle = |t: usize| {
        let tri = input.triangles[t];
        if turned_triangle(t) { [tri[0], tri[2], tri[1]] } else { tri }
    };

    if parts <= 1 {
        let triangles: Vec<[u32; 3]> = (0..n).map(triangle).collect();
        let turned = (0..n).filter(|&t| turned_triangle(t)).count() as u32;
        return Ok(vec![InputPart {
            input: ObjectInput { name: input.name.clone(), positions: input.positions.clone(), triangles },
            input_vertices: (0..input.positions.len() as u32).collect(),
            input_triangles: (0..n as u32).collect(),
            turned,
        }]);
    }
    // The triangles of each part, ascending; its vertices in input order.
    let mut start = vec![0u32; parts + 1];
    for &p in &part_of {
        start[p as usize + 1] += 1;
    }
    for p in 0..parts {
        start[p + 1] += start[p];
    }
    let mut members = vec![0u32; n];
    let mut next = start.clone();
    for (t, &p) in part_of.iter().enumerate() {
        members[next[p as usize] as usize] = t as u32;
        next[p as usize] += 1;
    }
    let mut local = vec![NONE; input.positions.len()];
    let mut out = Vec::with_capacity(parts);
    for p in 0..parts {
        let ts = &members[start[p] as usize..start[p + 1] as usize];
        let mut vertices: Vec<u32> = ts.iter().flat_map(|&t| input.triangles[t as usize]).collect();
        vertices.sort_unstable();
        vertices.dedup();
        for (j, &v) in vertices.iter().enumerate() {
            local[v as usize] = j as u32;
        }
        let triangles = ts.iter().map(|&t| triangle(t as usize).map(|v| local[v as usize])).collect();
        let positions = vertices.iter().map(|&v| input.positions[v as usize]).collect();
        out.push(InputPart {
            input: ObjectInput { name: format!("{}/{p}", input.name), positions, triangles },
            turned: ts.iter().filter(|&&t| turned_triangle(t as usize)).count() as u32,
            input_vertices: vertices,
            input_triangles: ts.to_vec(),
        });
    }
    Ok(out)
}

/// A planar facet of a surface (K8): exactly coplanar, equally facing, edge-connected triangles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceFacet {
    /// Outward integer normal reduced by its gcd.
    pub normal: [i128; 3],
    /// normal . p for the points of the plane.
    pub offset: i128,
    /// The facet's triangles (indices into `Surface::triangles`), ascending: its initial in-plane triangulation.
    pub triangles: Vec<u32>,
}

/// A constraint edge: an edge whose two triangles lie in different facets, or a slit of a representation (one facet on
/// both sides, docs/mimari/kesin-temas.md "5."), or an edge of the open boundary of a surface with a gap (one triangle,
/// docs/mimari/yarik.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceSegment {
    /// Surface vertices, ascending.
    pub vertices: [u32; 2],
    /// The facets on the two sides, ascending (equal for a slit); the second is `OPEN` on the open boundary.
    pub facets: [u32; 2],
}

impl SurfaceSegment {
    /// The second facet of an edge of the open boundary: none.
    pub const OPEN: u32 = u32::MAX;

    /// An edge of the open boundary of a surface with a gap: it has one triangle and one wing.
    pub fn is_open(&self) -> bool {
        self.facets[1] == Self::OPEN
    }
}

/// A prepared, outward oriented surface (docs/mimari/glb-ice-aktarma.md "Ön işlem"): closed, or open (K66, T6.21c;
/// docs/mimari/acik-yuzeyler.md "6."): an edge in one triangle is on its open boundary, a segment with one wing, and
/// the triangle has no neighbour across it (`u32::MAX` in `neighbors` and `opposite`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Surface {
    /// Welded grid vertices in the order the kept triangles first use them.
    pub vertices: Vec<Point>,
    /// The first input vertex that welded into each vertex.
    pub source: Vec<u32>,
    /// The vertex at each input vertex's grid point (`u32::MAX` if no kept triangle uses that point): welded input
    /// vertices share it (docs/mimari/hareket.md "4. Kararlı köşe anahtarı").
    pub vertex_of: Vec<u32>,
    /// Kept triangles, outward (counterclockwise seen from outside).
    pub triangles: Vec<[u32; 3]>,
    /// The input triangle of each kept triangle.
    pub input_triangle: Vec<u32>,
    /// Facet of each triangle.
    pub facet_of: Vec<u32>,
    pub facets: Vec<SurfaceFacet>,
    /// Constraint edges sorted by their vertices.
    pub segments: Vec<SurfaceSegment>,
    /// Vertex table: the triangle across the edge opposite each corner ...
    pub neighbors: Vec<[u32; 3]>,
    /// ... and that triangle's vertex opposite the edge.
    pub opposite: Vec<[u32; 3]>,
    /// Umbrella of vertex v: `umbrellas[umbrella_start[v]..umbrella_start[v + 1]]`, its triangles counterclockwise
    /// seen from outside; at a vertex of the open boundary a fan from the boundary to the boundary. A surface with a
    /// gap (`intersect::gapped`) has none.
    pub umbrella_start: Vec<u32>,
    pub umbrellas: Vec<u32>,
    /// What a wall keeps (`Surface::tree`, `Surface::outline`).
    pub cache: SurfaceCache,
}

/// The most corners of a facet outline that a surface keeps (`Surface::outline`).
pub const OUTLINE_CORNERS: usize = 6;

/// What a surface keeps for its use as a wall of the gap mode (docs/mimari/yarik-zarfi.md "14.3"): the box tree of its
/// triangles and the outlines of its convex facets, each built at its first use and kept while the surface lives. A
/// posed surface is a wall at every change near it, and the work of a change is not the wall's size. A cache of the
/// triangles: surfaces are equal whether it is built or not, and a clone builds its own (a clone may be changed). A
/// surface is not changed after its cache is built.
#[derive(Default)]
pub struct SurfaceCache {
    tree: OnceLock<Bvh>,
    outlines: OnceLock<Vec<Option<Box<[Point]>>>>,
}

impl Clone for SurfaceCache {
    fn clone(&self) -> Self {
        SurfaceCache::default()
    }
}

impl PartialEq for SurfaceCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for SurfaceCache {}

/// The cache is not shown, as it is not compared: a surface prints the same whether it is built or not.
impl std::fmt::Debug for SurfaceCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SurfaceCache")
    }
}

/// The corners of facet f in order around it, if its triangles cover a convex polygon: the convex hull of its
/// vertices, projected in its plane, has the area of its triangles together (exact; the triangles do not overlap).
pub fn convex_outline(s: &Surface, f: usize) -> Option<Vec<Point>> {
    let facet = &s.facets[f];
    let frame = PlaneFrame::from_normal(facet.normal)?;
    let mut points: Vec<([i64; 2], u32)> = facet.triangles.iter().flat_map(|&t| s.triangles[t as usize]).map(|v| (frame.project(&s.vertices[v as usize]), v)).collect();
    let cross = |o: [i64; 2], a: [i64; 2], b: [i64; 2]| (a[0] - o[0]) as i128 * (b[1] - o[1]) as i128 - (a[1] - o[1]) as i128 * (b[0] - o[0]) as i128;
    let triangles: i128 = facet.triangles.iter().map(|&t| s.triangles[t as usize].map(|v| frame.project(&s.vertices[v as usize]))).map(|[a, b, c]| cross(a, b, c).abs()).sum();
    points.sort_unstable();
    points.dedup();
    // Andrew's monotone chain: the lower and the upper hull.
    let mut hull: Vec<([i64; 2], u32)> = Vec::new();
    for pass in 0..2 {
        let start = hull.len();
        let order: Box<dyn Iterator<Item = &([i64; 2], u32)>> = if pass == 0 { Box::new(points.iter()) } else { Box::new(points.iter().rev()) };
        for &q in order {
            while hull.len() >= start + 2 && cross(hull[hull.len() - 2].0, hull[hull.len() - 1].0, q.0) <= 0 {
                hull.pop();
            }
            hull.push(q);
        }
        hull.pop();
    }
    let area: i128 = (1..hull.len().saturating_sub(1)).map(|i| cross(hull[0].0, hull[i].0, hull[i + 1].0)).sum();
    (area == triangles).then(|| hull.iter().map(|&(_, v)| s.vertices[v as usize]).collect())
}

impl Surface {
    /// The box tree of the triangles (item t: triangle t), built at the first call (`SurfaceCache`).
    pub fn tree(&self) -> &Bvh {
        self.cache.tree.get_or_init(|| {
            debug_assert!(self.triangles.iter().flatten().all(|&v| (v as usize) < self.vertices.len()));
            Bvh::new(self.triangles.iter().map(|t| Aabb::of(&t.map(|v| self.vertices[v as usize]))).collect())
        })
    }

    /// The outline of facet f (`convex_outline`) if the facet is convex with at most `OUTLINE_CORNERS` corners; the
    /// outlines of every facet are found at the first call (`SurfaceCache`; the facets' triangles).
    pub fn outline(&self, f: usize) -> Option<&[Point]> {
        let outlines = self.cache.outlines.get_or_init(|| {
            (0..self.facets.len()).map(|f| convex_outline(self, f).filter(|o| o.len() <= OUTLINE_CORNERS).map(Vec::into_boxed_slice)).collect()
        });
        outlines[f].as_deref()
    }

    /// The surface with its arrays cut to what they hold: a prepared surface lives as long as its object and is built
    /// by pushes, which leave up to as much room again unused (T6.6d, docs/mimari/bellek.md "1.").
    fn fitted(mut self) -> Self {
        self.vertices.shrink_to_fit();
        self.source.shrink_to_fit();
        self.vertex_of.shrink_to_fit();
        self.triangles.shrink_to_fit();
        self.input_triangle.shrink_to_fit();
        self.facet_of.shrink_to_fit();
        self.facets.iter_mut().for_each(|f| f.triangles.shrink_to_fit());
        self.facets.shrink_to_fit();
        self.segments.shrink_to_fit();
        self.neighbors.shrink_to_fit();
        self.opposite.shrink_to_fit();
        self.umbrella_start.shrink_to_fit();
        self.umbrellas.shrink_to_fit();
        self
    }

    /// A surface without triangles: the place of an object that is not in the mesh at a step
    /// (docs/mimari/kanitli-yerlestirme.md "9. Tam adım").
    pub fn empty() -> Self {
        Self {
            vertices: Vec::new(),
            source: Vec::new(),
            vertex_of: Vec::new(),
            triangles: Vec::new(),
            input_triangle: Vec::new(),
            facet_of: Vec::new(),
            facets: Vec::new(),
            segments: Vec::new(),
            neighbors: Vec::new(),
            opposite: Vec::new(),
            umbrella_start: vec![0],
            umbrellas: Vec::new(),
            cache: SurfaceCache::default(),
        }
    }

    pub fn umbrella(&self, v: u32) -> &[u32] {
        &self.umbrellas[self.umbrella_start[v as usize] as usize..self.umbrella_start[v as usize + 1] as usize]
    }

    /// Number of undirected edges: each is in two triangles, an edge of the open boundary in one.
    pub fn edge_count(&self) -> usize {
        (3 * self.triangles.len() + self.segments.iter().filter(|s| s.is_open()).count()) / 2
    }

    /// The surface has an open boundary: an edge in one triangle (an open input or a shell with a gap).
    pub fn is_open(&self) -> bool {
        self.segments.iter().any(|s| s.is_open())
    }
}

/// What preparation did to an object (docs/mimari/glb-ice-aktarma.md "Rapor").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub name: String,
    pub input_vertices: u32,
    pub input_triangles: u32,
    /// Vertices of the kept triangles after welding.
    pub welded_vertices: u32,
    /// Triangles dropped because welding repeated a vertex.
    pub dropped_repeated: u32,
    /// Triangles dropped because their vertices are exactly collinear.
    pub dropped_collinear: u32,
    pub facets: u32,
    pub segments: u32,
    /// The surface was inward and every triangle was turned (a warning).
    pub flipped: bool,
    /// The edges of the open boundary: 0 for a closed surface (K66).
    pub open: u32,
    /// The rule the object breaks, if it is rejected (K5).
    pub rejected: Option<MeshError>,
}

/// A prepared object: its report and, unless rejected, its surface. The surface is counted, not copied: a clone of the
/// preparation, the object at its rest pose and the representation of an object nothing cuts hold the same surface in
/// memory (T6.6c, docs/mimari/bellek.md "1.").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub report: Report,
    pub surface: Option<Arc<Surface>>,
}

/// A prepared surface as an arrangement is given it (`intersect`): read as a surface, and kept by the representation
/// of an object that nothing cuts. A plain surface is copied there; a counted one is shared, as the world's are.
pub trait AsSurface {
    fn surface(&self) -> &Surface;
    /// The surface for a representation to keep.
    fn keep(&self) -> Arc<Surface>;
}

impl AsSurface for Surface {
    fn surface(&self) -> &Surface {
        self
    }

    fn keep(&self) -> Arc<Surface> {
        Arc::new(self.clone())
    }
}

impl AsSurface for Arc<Surface> {
    fn surface(&self) -> &Surface {
        self
    }

    fn keep(&self) -> Arc<Surface> {
        Arc::clone(self)
    }
}

/// Prepares every object of a scene: the mapping is built from all positions (K14), then each object on its own; every
/// object is on the Q lattice and touching objects touch exactly (docs/mimari/kesin-temas.md "3."). Fails only for the
/// whole scene (`girdi-koordinat`, `girdi-indis`, `sahne-olcegi`); an object that breaks a surface rule is rejected in its
/// report.
pub fn prepare_scene(objects: &[ObjectInput]) -> Result<(SceneMap, Vec<Prepared>), MeshError> {
    for o in objects {
        o.validate()?;
    }
    let all: Vec<[f64; 3]> = objects.iter().flat_map(|o| o.positions.iter().copied()).collect();
    let map = SceneMap::from_points(&all)?;
    let prepared = objects.iter().map(|o| prepare(&map, o)).collect();
    Ok((map, prepared))
}

/// Prepares one object with a given mapping (steps 1-8 of docs/mimari/glb-ice-aktarma.md "Ön işlem").
pub fn prepare(map: &SceneMap, input: &ObjectInput) -> Prepared {
    let mut report = Report {
        name: input.name.clone(),
        input_vertices: input.positions.len() as u32,
        input_triangles: input.triangles.len() as u32,
        welded_vertices: 0,
        dropped_repeated: 0,
        dropped_collinear: 0,
        facets: 0,
        segments: 0,
        flipped: false,
        open: 0,
        rejected: None,
    };
    match build(map, input, &mut report) {
        Ok(surface) => {
            report.welded_vertices = surface.vertices.len() as u32;
            report.facets = surface.facets.len() as u32;
            report.segments = surface.segments.len() as u32;
            report.open = surface.segments.iter().filter(|s| s.is_open()).count() as u32;
            Prepared { report, surface: Some(Arc::new(surface)) }
        }
        Err(e) => {
            report.rejected = Some(MeshError::new(e.rule, format!("{}: {}", input.name, e.message)));
            Prepared { report, surface: None }
        }
    }
}

fn build(map: &SceneMap, input: &ObjectInput, report: &mut Report) -> Result<Surface, MeshError> {
    input.validate()?;
    // 1-2. Rounding and welding: equal grid points are one vertex.
    let grid: Vec<Point> = input
        .positions
        .iter()
        .map(|&p| map.to_grid(p))
        .collect::<Result<_, _>>()?;
    let mut weld: BTreeMap<Point, u32> = BTreeMap::new();
    let mut welded_of = vec![u32::MAX; grid.len()];
    // 3. Dropped triangles: a repeated vertex after welding, or exactly collinear vertices.
    let mut triangles = Vec::new();
    let mut input_triangle = Vec::new();
    let mut vertices: Vec<Point> = Vec::new();
    let mut source = Vec::new();
    for (t, tri) in input.triangles.iter().enumerate() {
        let p = tri.map(|i| grid[i as usize]);
        if p[0] == p[1] || p[1] == p[2] || p[2] == p[0] {
            report.dropped_repeated += 1;
            continue;
        }
        if triangle_normal(&p[0], &p[1], &p[2]) == [0; 3] {
            report.dropped_collinear += 1;
            continue;
        }
        let mut w = [0u32; 3];
        for k in 0..3 {
            let i = tri[k] as usize;
            if welded_of[i] == u32::MAX {
                welded_of[i] = *weld.entry(grid[i]).or_insert_with(|| {
                    vertices.push(grid[i]);
                    source.push(i as u32);
                    (vertices.len() - 1) as u32
                });
            }
            w[k] = welded_of[i];
        }
        triangles.push(w);
        input_triangle.push(t as u32);
    }
    if triangles.is_empty() {
        return Err(MeshError::new("bos-yuzey", "no triangle is left after welding and dropping"));
    }
    let vertex_of = grid.iter().map(|g| weld.get(g).copied().unwrap_or(u32::MAX)).collect();

    // 4. Checks (K5); messages name input vertices and triangles. An edge in one triangle is on the open boundary
    // (K66): the surface is open.
    let names = Names { source: &source, input_triangle: &input_triangle };
    check_repeated_triangles(&triangles, &names)?;
    let (mut neighbors, mut opposite, open) = edge_pass(&triangles, &names, true)?;
    let (umbrella_start, umbrellas) = umbrella_cycles(vertices.len(), &triangles, &neighbors, &names)?;
    check_connected(&neighbors, &names)?;
    check_self_crossing(&vertices, &triangles, &names)?;

    // 5. Outward orientation: the signed volume of a closed surface against a fixed point must be positive. An open
    // surface has none: its outward side is that of its winding, the front of glTF (docs/mimari/acik-yuzeyler.md "6.").
    let (umbrella_start, umbrellas) = if open {
        (umbrella_start, umbrellas)
    } else {
        let origin: Point = [0; 3];
        let mut volume = I256::ZERO;
        for tri in &triangles {
            let p = tri.map(|i| vertices[i as usize]);
            volume = volume + I256::from_i128(orient3d_det(&origin, &p[0], &p[1], &p[2]));
        }
        match volume.signum() {
            1 => (umbrella_start, umbrellas),
            0 => return Err(MeshError::new("sifir-hacim", "the closed surface encloses zero signed volume")),
            _ => {
                report.flipped = true;
                for tri in &mut triangles {
                    tri.swap(1, 2);
                }
                (neighbors, opposite, _) = edge_pass(&triangles, &names, false)?;
                umbrella_cycles(vertices.len(), &triangles, &neighbors, &names)?
            }
        }
    };

    // 6. Facets (K8) and 7. constraint edges; an edge of the open boundary is one with one wing.
    let (facet_of, facets) = facets(&vertices, &triangles, &neighbors, &opposite);
    let mut segments = Vec::new();
    for (t, tri) in triangles.iter().enumerate() {
        for k in 0..3 {
            let u = neighbors[t][k] as usize;
            if u == NONE as usize {
                let (a, b) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
                segments.push(SurfaceSegment { vertices: [a.min(b), a.max(b)], facets: [facet_of[t], SurfaceSegment::OPEN] });
            } else if u > t && facet_of[u] != facet_of[t] {
                let (a, b) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
                let (f, g) = (facet_of[t], facet_of[u]);
                segments.push(SurfaceSegment { vertices: [a.min(b), a.max(b)], facets: [f.min(g), f.max(g)] });
            }
        }
    }
    segments.sort_unstable_by_key(|s| s.vertices);

    Ok(Surface {
        vertices,
        source,
        vertex_of,
        triangles,
        input_triangle,
        facet_of,
        facets,
        segments,
        neighbors,
        opposite,
        umbrella_start,
        umbrellas,
        cache: SurfaceCache::default(),
    }
    .fitted())
}

/// A surface from given vertices and outward triangles with a given facet grouping, as an object's representation
/// is built (docs/mimari/ic-ice-gecme.md "4. Temsil"): the checks of preparation (no repeated triangle, closed and
/// consistently oriented, edge- and vertex-manifold, connected, positive volume), the vertex table, the facets (the
/// triangles of one group, which must be coplanar; the normal from the group's first triangle) in order of their
/// first triangle, and the constraint edges between facets and along the given slits (edges that stay constraints with
/// one facet on both sides). `source` and `input_triangle` name vertices and triangles in messages and keep their
/// meaning in the surface.
pub fn assemble(
    vertices: Vec<Point>,
    source: Vec<u32>,
    vertex_of: Vec<u32>,
    triangles: Vec<[u32; 3]>,
    input_triangle: Vec<u32>,
    group: &[u32],
    slits: &BTreeSet<[u32; 2]>,
) -> Result<Surface, MeshError> {
    let names = Names { source: &source, input_triangle: &input_triangle };
    check_repeated_triangles(&triangles, &names)?;
    let (neighbors, opposite, _) = edge_pass(&triangles, &names, false)?;
    let (umbrella_start, umbrellas) = umbrella_cycles(vertices.len(), &triangles, &neighbors, &names)?;
    check_connected(&neighbors, &names)?;
    let origin: Point = [0; 3];
    let mut volume = I256::ZERO;
    for tri in &triangles {
        let p = tri.map(|i| vertices[i as usize]);
        volume = volume + I256::from_i128(orient3d_det(&origin, &p[0], &p[1], &p[2]));
    }
    if volume.signum() <= 0 {
        return Err(MeshError::new("sifir-hacim", "the surface does not enclose a positive volume"));
    }
    let pos = |v: u32| &vertices[v as usize];
    let mut id_of_group: BTreeMap<u32, u32> = BTreeMap::new();
    let mut facet_of = Vec::with_capacity(triangles.len());
    let mut facets: Vec<SurfaceFacet> = Vec::new();
    for (t, tri) in triangles.iter().enumerate() {
        let id = *id_of_group.entry(group[t]).or_insert_with(|| {
            let normal = reduce(triangle_normal(pos(tri[0]), pos(tri[1]), pos(tri[2])));
            let offset = (0..3).map(|i| normal[i] * pos(tri[0])[i] as i128).sum();
            facets.push(SurfaceFacet { normal, offset, triangles: Vec::new() });
            (facets.len() - 1) as u32
        });
        debug_assert!(tri.iter().all(|&v| (0..3).map(|i| facets[id as usize].normal[i] * pos(v)[i] as i128).sum::<i128>() == facets[id as usize].offset));
        facet_of.push(id);
        facets[id as usize].triangles.push(t as u32);
    }
    let mut segments = Vec::new();
    for (t, tri) in triangles.iter().enumerate() {
        for k in 0..3 {
            let u = neighbors[t][k] as usize;
            let (a, b) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
            if u > t && (facet_of[u] != facet_of[t] || slits.contains(&[a.min(b), a.max(b)])) {
                let (f, g) = (facet_of[t], facet_of[u]);
                segments.push(SurfaceSegment { vertices: [a.min(b), a.max(b)], facets: [f.min(g), f.max(g)] });
            }
        }
    }
    segments.sort_unstable_by_key(|s| s.vertices);
    Ok(Surface {
        vertices,
        source,
        vertex_of,
        triangles,
        input_triangle,
        facet_of,
        facets,
        segments,
        neighbors,
        opposite,
        umbrella_start,
        umbrellas,
        cache: SurfaceCache::default(),
    }
    .fitted())
}

/// Input numbering for messages: a welded vertex by the first input vertex welded into it, a kept triangle by its
/// input triangle.
struct Names<'a> {
    source: &'a [u32],
    input_triangle: &'a [u32],
}

impl Names<'_> {
    fn edge(&self, e: [u32; 2]) -> String {
        format!("({}, {})", self.source[e[0] as usize], self.source[e[1] as usize])
    }

    fn triangle(&self, t: u32) -> u32 {
        self.input_triangle[t as usize]
    }
}

/// No two triangles on the same vertex triple (`tekrarlanan-ucgen`).
fn check_repeated_triangles(triangles: &[[u32; 3]], names: &Names) -> Result<(), MeshError> {
    let mut keys: Vec<([u32; 3], usize)> = triangles
        .iter()
        .enumerate()
        .map(|(t, tri)| {
            let mut k = *tri;
            k.sort_unstable();
            (k, t)
        })
        .collect();
    keys.sort_unstable();
    match keys.windows(2).find(|w| w[0].0 == w[1].0) {
        Some(w) => Err(MeshError::new(
            "tekrarlanan-ucgen",
            format!("input triangles {} and {} are on the same vertices", names.triangle(w[0].1 as u32), names.triangle(w[1].1 as u32)),
        )),
        None => Ok(()),
    }
}

/// No triangle across an edge of the open boundary (`Surface::neighbors`, `Surface::opposite`).
const NONE: u32 = u32::MAX;

/// Every undirected edge must be in exactly two triangles that use it in opposite directions; with `open`, an edge
/// may be in one triangle (the open boundary, K66). Gives, for each corner, the triangle across the edge opposite it
/// and that triangle's vertex opposite the edge (`NONE` on the open boundary), and whether an edge is in one triangle.
#[allow(clippy::type_complexity)]
fn edge_pass(triangles: &[[u32; 3]], names: &Names, open: bool) -> Result<(Vec<[u32; 3]>, Vec<[u32; 3]>, bool), MeshError> {
    // (sorted edge, triangle, corner opposite the edge, edge runs from the lower vertex)
    let mut uses: Vec<([u32; 2], u32, usize, bool)> = Vec::with_capacity(3 * triangles.len());
    for (t, tri) in triangles.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
            uses.push(([a.min(b), a.max(b)], t as u32, k, a < b));
        }
    }
    uses.sort_unstable();
    let mut neighbors = vec![[NONE; 3]; triangles.len()];
    let mut opposite = vec![[NONE; 3]; triangles.len()];
    let mut boundary = false;
    for group in uses.chunk_by(|x, y| x.0 == y.0) {
        match group {
            [x, y] if x.3 != y.3 => {
                neighbors[x.1 as usize][x.2] = y.1;
                opposite[x.1 as usize][x.2] = triangles[y.1 as usize][y.2];
                neighbors[y.1 as usize][y.2] = x.1;
                opposite[y.1 as usize][y.2] = triangles[x.1 as usize][x.2];
            }
            [x, y] => {
                return Err(MeshError::new(
                    "karisik-yon",
                    format!(
                        "edge {} runs the same way in input triangles {} and {}: the orientation is not consistent",
                        names.edge(x.0),
                        names.triangle(x.1),
                        names.triangle(y.1)
                    ),
                ));
            }
            [_] if open => boundary = true,
            [x] => {
                return Err(MeshError::new(
                    "acik-yuzey",
                    format!("edge {} of input triangle {} is in no other triangle: the surface is open", names.edge(x.0), names.triangle(x.1)),
                ));
            }
            _ => {
                return Err(MeshError::new(
                    "manifold-olmayan-kenar",
                    format!("edge {} is in {} triangles", names.edge(group[0].0), group.len()),
                ));
            }
        }
    }
    Ok((neighbors, opposite, boundary))
}

/// The umbrella of every vertex as one cycle of triangles, or at a vertex of the open boundary one fan from the
/// boundary to the boundary (`sikismis-kose` otherwise). From triangle (v, a, b) the next one counterclockwise is
/// across the edge (b, v), the edge opposite the corner after v; the one before it across (v, a).
fn umbrella_cycles(
    vertex_count: usize,
    triangles: &[[u32; 3]],
    neighbors: &[[u32; 3]],
    names: &Names,
) -> Result<(Vec<u32>, Vec<u32>), MeshError> {
    let mut degree = vec![0u32; vertex_count];
    let mut first = vec![u32::MAX; vertex_count];
    for (t, tri) in triangles.iter().enumerate() {
        for &v in tri {
            degree[v as usize] += 1;
            if first[v as usize] == u32::MAX {
                first[v as usize] = t as u32;
            }
        }
    }
    let mut start = Vec::with_capacity(vertex_count + 1);
    let mut cycle = Vec::with_capacity(3 * triangles.len());
    let corner = |t: u32, v: u32| triangles[t as usize].iter().position(|&x| x == v).unwrap();
    for v in 0..vertex_count as u32 {
        start.push(cycle.len() as u32);
        // At the open boundary the fan starts at its first triangle: back from any until the boundary. A cycle starts
        // at the vertex's first triangle.
        let mut t0 = first[v as usize];
        let mut t = t0;
        for _ in 0..degree[v as usize] {
            let before = neighbors[t as usize][(corner(t, v) + 2) % 3];
            if before == NONE {
                t0 = t;
                break;
            }
            if before == first[v as usize] {
                break;
            }
            t = before;
        }
        let mut t = t0;
        loop {
            cycle.push(t);
            t = neighbors[t as usize][(corner(t, v) + 1) % 3];
            if t == t0 || t == NONE || cycle.len() as u32 - start[v as usize] > degree[v as usize] {
                break;
            }
        }
        let found = cycle.len() as u32 - start[v as usize];
        if found != degree[v as usize] {
            return Err(MeshError::new(
                "sikismis-kose",
                format!(
                    "the {} triangles at input vertex {} form more than one fan (the first has {found})",
                    degree[v as usize],
                    names.source[v as usize]
                ),
            ));
        }
    }
    start.push(cycle.len() as u32);
    Ok((start, cycle))
}

/// The triangles must form one edge-connected surface (`bagli-degil`).
fn check_connected(neighbors: &[[u32; 3]], names: &Names) -> Result<(), MeshError> {
    let mut seen = vec![false; neighbors.len()];
    let mut stack = vec![0u32];
    seen[0] = true;
    let mut count = 1;
    while let Some(t) = stack.pop() {
        for &u in neighbors[t as usize].iter().filter(|&&u| u != NONE) {
            if !seen[u as usize] {
                seen[u as usize] = true;
                count += 1;
                stack.push(u);
            }
        }
    }
    if count == neighbors.len() {
        Ok(())
    } else {
        Err(MeshError::new(
            "bagli-degil",
            format!("only {count} of {} triangles are connected to input triangle {}", neighbors.len(), names.triangle(0)),
        ))
    }
}

/// Surfaces of at most this many triangles are checked pair by pair (`check_self_crossing`); larger ones through a box
/// tree of their triangles.
const FEW_TRIANGLES: usize = 32;

/// No two triangles meet other than at their shared corners and edges (`kendini-kesen`; docs/kurallar-tet-agi.md "2.",
/// "Kapsam"; T1.36): a surface that crosses or touches itself is refused. The pairs whose boxes meet are decided
/// exactly (`intersect::meet_properly`; welded vertices have distinct grid points), found from a box tree of the
/// triangles that lives only for the check (all pairs for a few triangles). The work is the triangles and their near
/// pairs; the first pair in the order of the triangles is named.
fn check_self_crossing(vertices: &[Point], triangles: &[[u32; 3]], names: &Names) -> Result<(), MeshError> {
    let n = triangles.len();
    let corners = |t: usize| triangles[t].map(|v| vertices[v as usize]);
    let boxes: Vec<Aabb> = (0..n).map(|t| Aabb::of(&corners(t))).collect();
    let crossing = |t: usize, u: usize| boxes[t].meets(&boxes[u]) && !meet_properly(&corners(t), &corners(u));
    let refuse = |t: usize, u: usize| {
        let (a, b) = (names.triangle(t as u32), names.triangle(u as u32));
        Err(MeshError::new("kendini-kesen", format!("input triangles {} and {} meet away from their shared corners and edges: the surface crosses itself", a.min(b), a.max(b))))
    };
    if n <= FEW_TRIANGLES {
        for t in 0..n {
            if let Some(u) = (t + 1..n).find(|&u| crossing(t, u)) {
                return refuse(t, u);
            }
        }
        return Ok(());
    }
    let tree = Bvh::new(boxes.clone());
    let mut near = Vec::new();
    for (t, b) in boxes.iter().enumerate() {
        near.clear();
        tree.query(b, &mut near);
        near.sort_unstable();
        if let Some(&u) = near.iter().find(|&&u| u as usize > t && crossing(t, u as usize)) {
            return refuse(t, u as usize);
        }
    }
    Ok(())
}

/// Planar facets (K8): edge neighbours whose fourth vertex is exactly coplanar and whose normals face the same way are
/// joined (union-find). Facet ids follow the lowest triangle of each facet; the normal is that triangle's cross
/// product reduced by its gcd.
fn facets(vertices: &[Point], triangles: &[[u32; 3]], neighbors: &[[u32; 3]], opposite: &[[u32; 3]]) -> (Vec<u32>, Vec<SurfaceFacet>) {
    let n = triangles.len();
    let mut parent: Vec<u32> = (0..n as u32).collect();
    fn root(parent: &mut [u32], mut x: u32) -> u32 {
        while parent[x as usize] != x {
            parent[x as usize] = parent[parent[x as usize] as usize];
            x = parent[x as usize];
        }
        x
    }
    let pos = |v: u32| &vertices[v as usize];
    for (t, tri) in triangles.iter().enumerate() {
        let normal = triangle_normal(pos(tri[0]), pos(tri[1]), pos(tri[2]));
        let frame = PlaneFrame::from_normal(normal).expect("collinear triangles were dropped");
        for k in 0..3 {
            let u = neighbors[t][k];
            if u == NONE || (u as usize) < t {
                continue;
            }
            let w = opposite[t][k];
            let (a, b) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
            // The neighbour holds (b, a, w); it faces the same way if (b, a, w) turns counterclockwise in this plane.
            if orient3d(pos(tri[0]), pos(tri[1]), pos(tri[2]), pos(w)) == 0 && orient2d_in_plane(&frame, pos(b), pos(a), pos(w)) == 1 {
                let (r, s) = (root(&mut parent, t as u32), root(&mut parent, u));
                if r != s {
                    parent[r.max(s) as usize] = r.min(s);
                }
            }
        }
    }
    let mut id_of_root = vec![u32::MAX; n];
    let mut facet_of = vec![0u32; n];
    let mut facets: Vec<SurfaceFacet> = Vec::new();
    for (t, tri) in triangles.iter().enumerate() {
        let r = root(&mut parent, t as u32) as usize;
        if id_of_root[r] == u32::MAX {
            id_of_root[r] = facets.len() as u32;
            let normal = reduce(triangle_normal(pos(tri[0]), pos(tri[1]), pos(tri[2])));
            let p = pos(tri[0]);
            let offset = (0..3).map(|i| normal[i] * p[i] as i128).sum();
            facets.push(SurfaceFacet { normal, offset, triangles: Vec::new() });
        }
        facet_of[t] = id_of_root[r];
        facets[id_of_root[r] as usize].triangles.push(t as u32);
    }
    (facet_of, facets)
}

/// The vector divided by the gcd of its components.
fn reduce(n: [i128; 3]) -> [i128; 3] {
    let gcd = |mut a: u128, mut b: u128| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let g = gcd(gcd(n[0].unsigned_abs(), n[1].unsigned_abs()), n[2].unsigned_abs()) as i128;
    if g == 0 { n } else { n.map(|c| c / g) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The unit cube with outward triangles: 8 corners k = (x, y, z) bits, two triangles per side.
    fn cube(name: &str) -> ObjectInput {
        let positions = (0..8).map(|k| [(k & 1) as f64, (k >> 1 & 1) as f64, (k >> 2 & 1) as f64]).collect();
        // Sides as counterclockwise quads seen from outside: -x, +x, -y, +y, -z, +z.
        let quads = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
        let triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        ObjectInput { name: name.into(), positions, triangles }
    }

    fn prepared(o: &ObjectInput) -> Prepared {
        let (_, mut all) = prepare_scene(std::slice::from_ref(o)).unwrap();
        all.pop().unwrap()
    }

    fn rejected(o: &ObjectInput) -> &'static str {
        prepared(o).report.rejected.expect("rejected").rule
    }

    #[test]
    fn a_cube_has_six_facets_and_twelve_constraint_edges() {
        let p = prepared(&cube("cube"));
        let s = p.surface.unwrap();
        assert_eq!((s.vertices.len(), s.triangles.len(), s.facets.len(), s.segments.len()), (8, 12, 6, 12));
        assert!(!p.report.flipped);
        assert_eq!(p.report.rejected, None);
        // Every facet holds two triangles and its normal is a unit axis vector pointing outward.
        for f in &s.facets {
            assert_eq!(f.triangles.len(), 2);
            assert_eq!(f.normal.iter().map(|c| c.abs()).sum::<i128>(), 1);
            let p = s.vertices[s.triangles[f.triangles[0] as usize][0] as usize];
            assert_eq!(f.offset, (0..3).map(|i| f.normal[i] * p[i] as i128).sum::<i128>());
        }
        // The vertex table: neighbours are mutual, umbrellas are cycles through every incident triangle.
        for (t, tri) in s.triangles.iter().enumerate() {
            for k in 0..3 {
                let u = s.neighbors[t][k] as usize;
                assert!(s.neighbors[u].contains(&(t as u32)));
                assert!(!tri.contains(&s.opposite[t][k]) && s.triangles[u].contains(&s.opposite[t][k]));
            }
        }
        for v in 0..8 {
            let umbrella = s.umbrella(v);
            assert!(umbrella.len() >= 3);
            for w in umbrella.windows(2) {
                let shared = s.triangles[w[0] as usize].iter().filter(|x| s.triangles[w[1] as usize].contains(x)).count();
                assert_eq!(shared, 2, "consecutive umbrella triangles share an edge");
            }
        }
        assert_eq!(s.umbrella_start.len(), 9);
        assert_eq!(s.umbrellas.len(), 36);
    }

    #[test]
    fn an_inward_surface_is_turned_with_a_warning() {
        let mut o = cube("inward");
        for t in &mut o.triangles {
            t.swap(0, 1);
        }
        let p = prepared(&o);
        assert!(p.report.flipped);
        let (s, c) = (p.surface.unwrap(), prepared(&cube("cube")).surface.unwrap());
        assert_eq!((s.facets.len(), s.segments.len()), (6, 12));
        // Each turned triangle runs like the outward cube's, up to a rotation of its corners.
        let at = |s: &Surface, t: &[u32; 3]| t.map(|v| s.vertices[v as usize]);
        for (a, b) in s.triangles.iter().zip(&c.triangles) {
            let (a, b) = (at(&s, a), at(&c, b));
            assert!((0..3).any(|r| [a[r], a[(r + 1) % 3], a[(r + 2) % 3]] == b), "{a:?} {b:?}");
        }
    }

    #[test]
    fn every_broken_surface_is_rejected_by_its_rule() {
        let mut mixed = cube("mixed");
        mixed.triangles[3].swap(0, 1);
        assert_eq!(rejected(&mixed), "karisik-yon");

        // Two cubes sharing the edge x = y = 1: four triangles on it.
        let mut edge = cube("edge");
        let other = cube("");
        let base = edge.positions.len() as u32;
        edge.positions.extend(other.positions.iter().map(|p| [p[0] + 1.0, p[1] + 1.0, p[2]]));
        edge.triangles.extend(other.triangles.iter().map(|t| t.map(|i| i + base)));
        assert_eq!(rejected(&edge), "manifold-olmayan-kenar");

        // Two cubes sharing the corner (1, 1, 1): two fans at one vertex.
        let mut pinched = cube("pinched");
        pinched.positions.extend(other.positions.iter().map(|p| [p[0] + 1.0, p[1] + 1.0, p[2] + 1.0]));
        pinched.triangles.extend(other.triangles.iter().map(|t| t.map(|i| i + base)));
        assert_eq!(rejected(&pinched), "sikismis-kose");

        let mut apart = cube("apart");
        apart.positions.extend(other.positions.iter().map(|p| [p[0] + 3.0, p[1], p[2]]));
        apart.triangles.extend(other.triangles.iter().map(|t| t.map(|i| i + base)));
        assert_eq!(rejected(&apart), "bagli-degil");

        let mut twice = cube("twice");
        twice.triangles.push(twice.triangles[0]);
        assert_eq!(rejected(&twice), "tekrarlanan-ucgen");

        let flat = ObjectInput { name: "flat".into(), positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], triangles: vec![[0, 1, 2]] };
        let p = prepared(&flat);
        assert_eq!((p.report.rejected.unwrap().rule, p.report.dropped_collinear), ("bos-yuzey", 1));

        // A cube and the same cube turned inside out on the same vertices: every triangle is there twice.
        let mut doubled = cube("doubled");
        doubled.triangles.extend(cube("").triangles.iter().map(|t| [t[0], t[2], t[1]]));
        assert_eq!(rejected(&doubled), "tekrarlanan-ucgen");
    }

    #[test]
    fn rejection_messages_name_the_object() {
        let mut mixed = cube("lid");
        mixed.triangles[3].swap(0, 1);
        let e = prepared(&mixed).report.rejected.unwrap();
        assert_eq!(e.message, "lid: edge (1, 7) runs the same way in input triangles 2 and 3: the orientation is not consistent");
    }

    /// A square in z = 0 on corners (0, 0), (1, 0), (1, 1), (0, 1), counterclockwise seen from +z.
    fn square(name: &str) -> ObjectInput {
        let positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        ObjectInput { name: name.into(), positions, triangles: vec![[0, 1, 2], [0, 2, 3]] }
    }

    /// Every umbrella holds each triangle at its vertex once, its consecutive triangles share an edge, and at a vertex
    /// of the open boundary it runs from the boundary to the boundary.
    fn check_umbrellas(s: &Surface) {
        for v in 0..s.vertices.len() as u32 {
            let umbrella = s.umbrella(v);
            assert_eq!(umbrella.len(), s.triangles.iter().filter(|t| t.contains(&v)).count(), "vertex {v}");
            for w in umbrella.windows(2) {
                let shared = s.triangles[w[0] as usize].iter().filter(|x| s.triangles[w[1] as usize].contains(x)).count();
                assert_eq!(shared, 2, "vertex {v}: consecutive umbrella triangles share an edge");
            }
            let on_boundary = s.segments.iter().any(|g| g.is_open() && g.vertices.contains(&v));
            let (first, last) = (umbrella[0] as usize, *umbrella.last().unwrap() as usize);
            let k = |t: usize| s.triangles[t].iter().position(|&x| x == v).unwrap();
            assert_eq!(s.neighbors[first][(k(first) + 2) % 3] == NONE, on_boundary, "vertex {v}: the fan's first triangle");
            assert_eq!(s.neighbors[last][(k(last) + 1) % 3] == NONE, on_boundary, "vertex {v}: the fan's last triangle");
        }
    }

    #[test]
    fn an_open_surface_is_prepared_with_its_open_boundary() {
        // K66 (docs/mimari/acik-yuzeyler.md "6."): a box without its last triangle, a square, a square seen from the
        // other side and a square with a square hole are open surfaces. The open boundary is a segment with one wing;
        // no triangle is turned and no volume is asked.
        let mut lid = cube("lid");
        lid.triangles.pop();
        let p = prepared(&lid);
        assert_eq!((p.report.rejected.clone(), p.report.open, p.report.flipped), (None, 3, false));
        let s = p.surface.unwrap();
        assert!(s.is_open());
        assert_eq!((s.facets.len(), s.segments.len(), s.segments.iter().filter(|g| g.is_open()).count()), (6, 13, 3));
        check_umbrellas(&s);
        let p = prepared(&square("square"));
        let s = p.surface.unwrap();
        assert_eq!((p.report.open, s.facets.len(), s.segments.len()), (4, 1, 4));
        assert_eq!(s.facets[0].normal, [0, 0, 1], "the front of the winding is the outward side");
        assert!(s.segments.iter().all(|g| g.is_open() && g.facets == [0, SurfaceSegment::OPEN]));
        check_umbrellas(&s);
        let mut back = square("back");
        back.triangles.iter_mut().for_each(|t| t.swap(1, 2));
        let p = prepared(&back);
        assert!(!p.report.flipped);
        assert_eq!(p.surface.unwrap().facets[0].normal, [0, 0, -1]);
        // A square ring: outer corners 0-3, inner corners 4-7; eight triangles, two boundary loops.
        let mut positions = square("").positions;
        positions.extend([[0.25, 0.25, 0.0], [0.75, 0.25, 0.0], [0.75, 0.75, 0.0], [0.25, 0.75, 0.0]]);
        let triangles = (0..4u32).flat_map(|i| [[i, (i + 1) % 4, 4 + (i + 1) % 4], [i, 4 + (i + 1) % 4, 4 + i]]).collect();
        let p = prepared(&ObjectInput { name: "ring".into(), positions, triangles });
        let s = p.surface.unwrap();
        assert_eq!((p.report.rejected.clone(), p.report.open, s.facets.len()), (None, 8, 1));
        check_umbrellas(&s);
        // The other rules hold for an open surface too.
        let with = |positions: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>| ObjectInput { name: "open".into(), positions, triangles };
        let fan = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.5], [0.0, -1.0, 0.5]];
        assert_eq!(rejected(&with(fan.clone(), vec![[0, 1, 2], [0, 3, 4]])), "sikismis-kose", "two fans at a vertex");
        assert_eq!(rejected(&with(fan.clone(), vec![[0, 1, 2], [0, 1, 3]])), "karisik-yon");
        assert_eq!(rejected(&with(fan, vec![[0, 1, 2], [1, 0, 3], [1, 0, 4]])), "manifold-olmayan-kenar");
        let mut apart = square("apart");
        apart.positions.extend([[3.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 1.0, 0.0]]);
        apart.triangles.push([4, 5, 6]);
        assert_eq!(rejected(&apart), "bagli-degil");
        let mut twice = square("twice");
        twice.triangles.push([1, 2, 0]);
        assert_eq!(rejected(&twice), "tekrarlanan-ucgen");
        // A closed surface still needs a volume, and a representation stays closed.
        let s = prepared(&square("square")).surface.unwrap();
        let assembled = assemble(s.vertices.clone(), s.source.clone(), s.vertex_of.clone(), s.triangles.clone(), s.input_triangle.clone(), &[0, 0], &BTreeSet::new());
        assert_eq!(assembled.unwrap_err().rule, "acik-yuzey");
    }

    #[test]
    fn invalid_input_fails_the_scene() {
        let mut o = cube("bad");
        o.triangles.push([0, 1, 8]);
        assert_eq!(prepare_scene(&[o]).unwrap_err().rule, "girdi-indis");
        let mut o = cube("nan");
        o.positions[2][1] = f64::NAN;
        assert_eq!(prepare_scene(&[o]).unwrap_err().rule, "girdi-koordinat");
    }

    #[test]
    fn welding_joins_split_vertices_and_drops_repeated_triangles() {
        // The cube with every triangle on its own three copies of its corners, as a glTF exporter splitting normals
        // writes it, plus a triangle that collapses on one corner.
        let c = cube("split");
        let mut o = ObjectInput { name: "split".into(), positions: Vec::new(), triangles: Vec::new() };
        for t in &c.triangles {
            let base = o.positions.len() as u32;
            o.positions.extend(t.iter().map(|&i| c.positions[i as usize]));
            o.triangles.push([base, base + 1, base + 2]);
        }
        let base = o.positions.len() as u32;
        o.positions.extend([[0.0; 3], [0.0; 3], [1.0, 1.0, 1.0]]);
        o.triangles.push([base, base + 1, base + 2]);
        let p = prepared(&o);
        assert_eq!((p.report.input_vertices, p.report.welded_vertices, p.report.dropped_repeated), (39, 8, 1));
        let s = p.surface.unwrap();
        assert_eq!(s.facets.len(), 6);
        // Every copy of a corner finds the welded vertex at its grid point, the collapsed triangle's corners too.
        for v in &s.vertex_of {
            assert_eq!(s.vertex_of[s.source[*v as usize] as usize], *v);
        }
        assert_eq!((s.vertex_of[36], s.vertex_of[37]), (s.vertex_of[0], s.vertex_of[0]));
    }

    /// Two objects as one input: b's vertices after a's.
    fn joined(name: &str, a: &ObjectInput, b: &ObjectInput) -> ObjectInput {
        let base = a.positions.len() as u32;
        let positions = a.positions.iter().chain(&b.positions).copied().collect();
        let triangles = a.triangles.iter().copied().chain(b.triangles.iter().map(|t| t.map(|i| i + base))).collect();
        ObjectInput { name: name.into(), positions, triangles }
    }

    fn shifted(mut o: ObjectInput, d: [f64; 3]) -> ObjectInput {
        o.positions.iter_mut().for_each(|p| (0..3).for_each(|i| p[i] += d[i]));
        o
    }

    /// Positions bit for bit: -0 and 0 differ.
    fn bits(o: &ObjectInput) -> Vec<[u64; 3]> {
        o.positions.iter().map(|p| p.map(f64::to_bits)).collect()
    }

    #[test]
    fn boxes_sharing_a_corner_are_two_closed_parts() {
        let input = joined("pinched", &cube(""), &shifted(cube(""), [1.0, 1.0, 1.0]));
        assert_eq!(rejected(&input), "sikismis-kose");
        let parts = split_into_parts(&input).unwrap();
        assert_eq!(parts.iter().map(|p| p.input.name.as_str()).collect::<Vec<_>>(), ["pinched/0", "pinched/1"]);
        assert_eq!(parts[0].input, cube("pinched/0"));
        assert_eq!(parts[1].input, shifted(cube("pinched/1"), [1.0, 1.0, 1.0]));
        assert_eq!((&parts[1].input_vertices, &parts[1].input_triangles), (&(8..16).collect(), &(12..24).collect()));
        assert!(parts.iter().all(|p| p.turned == 0));
        let objects: Vec<ObjectInput> = parts.iter().map(|p| p.input.clone()).collect();
        let (_, prepared) = prepare_scene(&objects).unwrap();
        assert!(prepared.iter().all(|p| p.report.rejected.is_none() && !p.report.flipped));
    }

    #[test]
    fn a_broken_part_is_not_touched() {
        // Two boxes sharing the edge x = y = 1 (four triangles on it), a box with one triangle the wrong way, a fan
        // with an edge in three triangles and a Möbius band (5 triangles (i, i + 1, i + 2)): one part each, as it is.
        let edge = joined("edge", &cube(""), &shifted(cube(""), [1.0, 1.0, 0.0]));
        let mut mixed = cube("mixed");
        mixed.triangles[3].swap(0, 1);
        let fan = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.5], [0.0, -1.0, 0.5]];
        let three = ObjectInput { name: "three".into(), positions: fan, triangles: vec![[0, 1, 2], [1, 0, 3], [1, 0, 4]] };
        let band = vec![[2.0, 0.0, 0.0], [1.0, 2.0, 1.0], [-1.0, 2.0, 0.0], [-2.0, 0.0, 1.0], [0.0, -2.0, 0.0]];
        let band = ObjectInput { name: "band".into(), positions: band, triangles: (0..5).map(|i| [i, (i + 1) % 5, (i + 2) % 5]).collect() };
        for (input, rule) in [(&edge, "manifold-olmayan-kenar"), (&mixed, "karisik-yon"), (&three, "manifold-olmayan-kenar"), (&band, "karisik-yon")] {
            let parts = split_into_parts(input).unwrap();
            assert_eq!(parts.len(), 1, "{}", input.name);
            assert_eq!((&parts[0].input, parts[0].turned), (input, 0), "{}", input.name);
            assert_eq!(rejected(&parts[0].input), rule, "{}", input.name);
        }
    }

    #[test]
    fn an_open_part_is_turned_to_its_first_triangle() {
        // Two squares on the edge x = 1 of z = 0, the second wound the other way on its own copies of the edge's
        // corners (one written -0): both run the edge the same way.
        let mut quads = square("quads");
        quads.positions.extend([[1.0, -0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 1.0, 0.0], [1.0, 1.0, 0.0]]);
        quads.triangles.extend([[4, 6, 5], [4, 7, 6]]);
        assert_eq!(rejected(&quads), "karisik-yon");
        let parts = split_into_parts(&quads).unwrap();
        assert_eq!(parts.len(), 1);
        let part = &parts[0];
        assert_eq!((part.input.name.as_str(), part.turned, bits(&part.input)), ("quads", 2, bits(&quads)));
        assert_eq!(part.input.triangles, [[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]]);
        let p = prepared(&part.input);
        assert_eq!((p.report.rejected, p.report.open, p.report.facets, p.report.flipped), (None, 6, 1, false));
        // Beside a box the squares are a part of their own: its vertices in input order, its triangles turned.
        let above = shifted(quads, [0.0, 0.0, 3.0]);
        let input = joined("both", &cube(""), &above);
        let parts = split_into_parts(&input).unwrap();
        assert_eq!((parts.len(), parts[0].turned, parts[1].turned), (2, 0, 2));
        assert_eq!((parts[1].input.name.as_str(), bits(&parts[1].input), &parts[1].input.triangles), ("both/1", bits(&above), &part.input.triangles));
        assert_eq!((&parts[1].input_vertices, &parts[1].input_triangles), (&(8..16).collect(), &(12..16).collect()));
    }

    #[test]
    fn a_triangle_without_a_surface_joins_through_its_edge() {
        // A square with its second triangle the wrong way, a triangle collapsed on the square's edge (0, 2) and one
        // collapsed apart. The first is in the square's part and stops no turning; the second is a part of its own,
        // and preparation finds no surface in it.
        let mut o = square("s");
        o.triangles[1] = [0, 3, 2];
        o.positions.extend([[0.0; 3], [9.0, 9.0, 9.0]]);
        o.triangles.extend([[4, 0, 2], [5, 5, 5]]);
        let parts = split_into_parts(&o).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!((&parts[0].input_triangles, parts[0].turned, &parts[0].input.triangles), (&vec![0, 1, 2], 1, &vec![[0, 1, 2], [0, 2, 3], [4, 0, 2]]));
        assert_eq!((&parts[1].input.positions, &parts[1].input.triangles, parts[1].turned), (&vec![[9.0; 3]], &vec![[0, 0, 0]], 0));
        let (_, prepared) = prepare_scene(&parts.iter().map(|p| p.input.clone()).collect::<Vec<_>>()).unwrap();
        let r = &prepared[0].report;
        assert_eq!((r.rejected.clone(), r.dropped_repeated, r.open), (None, 1, 4));
        assert_eq!(prepared[1].report.rejected.as_ref().map(|e| e.rule), Some("bos-yuzey"));
    }

    #[test]
    fn an_input_of_one_part_is_given_as_it_is() {
        // Every position is kept, one no triangle uses too: the mapping is built from them (K14).
        let mut o = cube("cube");
        o.positions.push([5.0, -0.0, 5.0]);
        let parts = split_into_parts(&o).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!((parts[0].input.name.as_str(), bits(&parts[0].input), &parts[0].input.triangles), ("cube", bits(&o), &o.triangles));
        assert_eq!((&parts[0].input_vertices, &parts[0].input_triangles, parts[0].turned), (&(0..9).collect(), &(0..12).collect(), 0));
        let empty = ObjectInput { name: "empty".into(), positions: vec![[1.0; 3]], triangles: Vec::new() };
        assert_eq!(split_into_parts(&empty).unwrap().into_iter().map(|p| p.input).collect::<Vec<_>>(), [empty]);
        let mut bad = cube("bad");
        bad.triangles.push([0, 1, 8]);
        assert_eq!(split_into_parts(&bad).unwrap_err().rule, "girdi-indis");
    }

    #[test]
    fn splitting_is_the_same_every_time() {
        let mut quads = square("");
        quads.positions.extend([[1.0, -0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 1.0, 0.0], [1.0, 1.0, 0.0]]);
        quads.triangles.extend([[4, 6, 5], [4, 7, 6]]);
        let boxes = joined("", &cube(""), &shifted(cube(""), [1.0, 1.0, 1.0]));
        let input = joined("mixed", &shifted(quads, [0.0, 0.0, 3.0]), &boxes);
        let (a, b) = (split_into_parts(&input).unwrap(), split_into_parts(&input.clone()).unwrap());
        assert_eq!(a.len(), 3);
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "f64 debug output tells every bit apart");
    }

    #[test]
    fn a_surface_that_crosses_itself_is_refused() {
        // An open strip of three squares: the floor A, the wall B on its edge x = 1, and C from B's top edge slanting
        // down through A (T1.36). A and C share no corner.
        let positions = vec![
            [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0],
            [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.4, 0.25, -0.5], [0.4, 0.75, -0.5],
        ];
        let triangles = vec![[0, 1, 2], [0, 2, 3], [2, 1, 4], [2, 4, 5], [5, 4, 6], [5, 6, 7]];
        let strip = ObjectInput { name: "strip".into(), positions, triangles };
        let e = prepared(&strip).report.rejected.unwrap();
        assert_eq!(e.rule, "kendini-kesen");
        assert!(e.message.starts_with("strip: input triangles 0 and 4 meet away from their shared corners and edges"), "{}", e.message);
        // Folded the other way, C stays above A: the strip is accepted. So is an open book of two squares.
        let mut above = strip.clone();
        above.positions[6] = [0.4, 0.25, 0.5];
        above.positions[7] = [0.4, 0.75, 0.5];
        assert_eq!(prepared(&above).report.rejected, None);
        // A closed one: the cube with its corner (1, 1, 1) pushed through its bottom face; the triangles at that corner
        // and those of the bottom share a corner at most.
        let mut dented = cube("dented");
        dented.positions[7] = [0.5, 0.5, -0.5];
        assert_eq!(rejected(&dented), "kendini-kesen");
        // Past `FEW_TRIANGLES` the pairs come from a box tree: the ball of 320 triangles with a corner pulled through
        // to the other side.
        let ball = crate::scenes::object_scene(crate::scenes::ObjectKind::BallThroughWall, 0, 1).remove(1);
        assert!(ball.triangles.len() > FEW_TRIANGLES);
        assert_eq!(prepared(&ball).report.rejected, None);
        let mut pierced = ball.clone();
        let (lo, hi) = pierced.positions.iter().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi), p| ([0, 1, 2].map(|i| lo[i].min(p[i])), [0, 1, 2].map(|i| hi[i].max(p[i]))));
        let centre = [0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0);
        let p = pierced.positions[0];
        pierced.positions[0] = [0, 1, 2].map(|i| centre[i] - 1.5 * (p[i] - centre[i]));
        assert_eq!(rejected(&pierced), "kendini-kesen");
    }

    #[test]
    fn reduce_divides_by_the_gcd() {
        assert_eq!(reduce([0, 0, -12]), [0, 0, -1]);
        assert_eq!(reduce([6, -9, 15]), [2, -3, 5]);
        assert_eq!(reduce([0, 0, 0]), [0, 0, 0]);
    }
}
