//! Walks: point location (T1.3), vertex stars, edge rings, edge and face search, the segment walk (T2.1).
//! docs/mimari/yuruyus.md. Every decision is an exact orient3d, and the order of collinear points an exact dot product
//! sign (`predicates::dot_sign`); no f64 value decides. Walks do not change the mesh. A vertex or a walked point may
//! lie below the grid (`predicates::deep`): the predicates are those on positions.

use crate::error::MeshError;
use crate::grid::{Point, in_cube};
use crate::mesh::{FACE_VERTICES, Marks, MeshRead, Neighbor, TetId, VertexId};
use crate::predicates::deep::{Pos, dot_sign, orient3d};
use crate::rng::Rng;

/// Where a point lies in its closed tet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocKind {
    /// Strictly inside.
    Inside,
    /// On face i (opposite v[i]), strictly inside the face.
    Face(usize),
    /// On the edge between v[a] and v[b], strictly inside the edge.
    Edge(usize, usize),
    /// At vertex v[i].
    Vertex(usize),
}

/// A closed tet containing the point and the point's position in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    pub tet: TetId,
    pub kind: LocKind,
}

/// Position kind from the faces of a tet whose planes hold the point (the point is on the inner side of the others).
fn kind_from_zeros(zeros: &[usize]) -> LocKind {
    match zeros {
        [] => LocKind::Inside,
        [i] => LocKind::Face(*i),
        [i, j] => {
            let mut rest = (0..4).filter(|k| k != i && k != j);
            LocKind::Edge(rest.next().unwrap(), rest.next().unwrap())
        }
        [i, j, k] => LocKind::Vertex((0..4).find(|m| m != i && m != j && m != k).unwrap()),
        _ => unreachable!("a positive tet has no point on all four face planes"),
    }
}

/// Position of p in the closed tet t, or None if p is strictly outside one of its faces.
pub fn classify<'a, M: MeshRead>(mesh: &M, t: TetId, p: impl Into<Pos<'a>>) -> Option<LocKind> {
    let p = p.into();
    let r = mesh.tet(t);
    let mut zeros = [0usize; 4];
    let mut n = 0;
    for i in 0..4 {
        let f = r.face(i).map(|v| mesh.pos(v));
        match orient3d(f[0], f[1], f[2], p) {
            1 => return None,
            0 => {
                zeros[n] = i;
                n += 1;
            }
            _ => {}
        }
    }
    Some(kind_from_zeros(&zeros[..n]))
}

/// Locates p by a randomized visibility walk from `hint` (Devillers, Pion, Teillaud 2002): in the current tet the
/// faces are tested in cyclic order from a random start, and the walk crosses the first face that has p strictly on
/// its outer side. `rng` gives the start indices. Fails with `cerceve-disi` if the walk would leave the cube and
/// with `yuruyus-siniri` after more steps than there are tets.
pub fn locate<'a, M: MeshRead>(mesh: &M, p: impl Into<Pos<'a>>, hint: TetId, rng: &mut Rng) -> Result<Location, MeshError> {
    let p = p.into();
    let mut t = hint;
    let limit = mesh.tet_count() + 1;
    for _ in 0..limit {
        let r = mesh.tet(t);
        let start = rng.below(4) as usize;
        let mut zero = [false; 4];
        let mut crossed = false;
        for k in 0..4 {
            let i = (start + k) % 4;
            let f = r.face(i).map(|v| mesh.pos(v));
            match orient3d(f[0], f[1], f[2], p) {
                1 => {
                    match r.neighbor(i) {
                        Neighbor::Tet(u) => t = u,
                        Neighbor::Frame(side) => {
                            return Err(MeshError::new("cerceve-disi", format!("{p} is outside the cube (side {side})")));
                        }
                    }
                    crossed = true;
                    break;
                }
                0 => zero[i] = true,
                _ => {}
            }
        }
        if !crossed {
            let zeros: Vec<usize> = (0..4).filter(|&i| zero[i]).collect();
            return Ok(Location { tet: t, kind: kind_from_zeros(&zeros) });
        }
    }
    Err(MeshError::new("yuruyus-siniri", format!("locating {p} took more than {limit} steps")))
}

/// The tets around edge (a, b) in ring order, starting at `start` (which contains the edge). For an edge on the cube
/// boundary the ring is an open chain and the result runs from one frame face to the other.
pub fn edge_ring<M: MeshRead>(mesh: &M, start: TetId, a: VertexId, b: VertexId) -> Vec<TetId> {
    let mut ring = Vec::new();
    edge_ring_into(mesh, start, a, b, &mut ring);
    ring
}

/// `edge_ring` into a reused vector (cleared first).
pub fn edge_ring_into<M: MeshRead>(mesh: &M, start: TetId, a: VertexId, b: VertexId, ring: &mut Vec<TetId>) {
    ring.clear();
    ring.push(start);
    // The two faces of a tet that contain the edge are the faces opposite the two other vertices.
    let edge_faces = |t: TetId| -> [usize; 2] {
        let r = mesh.tet(t);
        let mut faces = (0..4).filter(|&i| r.vertex(i) != a && r.vertex(i) != b);
        [faces.next().unwrap(), faces.next().unwrap()]
    };
    // Rotates from `start` through `first_face`, appending; true if the ring closed.
    let rotate = |first_face: usize, ring: &mut Vec<TetId>| -> bool {
        let (mut t, mut i) = (start, first_face);
        loop {
            match mesh.tet(t).neighbor(i) {
                Neighbor::Frame(_) => return false,
                Neighbor::Tet(u) => {
                    if u == start {
                        return true;
                    }
                    let entered = mesh.tet(t).nface(i);
                    let [f, g] = edge_faces(u);
                    i = if f == entered { g } else { f };
                    t = u;
                    ring.push(t);
                }
            }
        }
    };
    let [f, g] = edge_faces(start);
    if !rotate(f, ring) {
        // Open chain: [start, f1..fk] then [g1..gm] from the other direction; reversing all and then the tail of
        // length k + 1 gives [gm..g1, start, f1..fk].
        let forward = ring.len();
        rotate(g, ring);
        ring.reverse();
        let n = ring.len();
        ring[n - forward..].reverse();
    }
}

/// One end of a walked segment: a mesh vertex or a grid point in the closed cube.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endpoint {
    Vertex(VertexId),
    Point(Point),
}

impl From<VertexId> for Endpoint {
    fn from(v: VertexId) -> Self {
        Endpoint::Vertex(v)
    }
}

/// A mesh element the segment passes through (docs/mimari/yuruyus.md "Ziyaretçi sözleşmesi"). The events of a walk
/// are the elements whose relative interiors meet the closed segment, in order from a to b; `tet` is a tet that
/// contains the element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkEvent {
    /// The segment runs through the interior of `tet`.
    Tet { tet: TetId },
    /// The segment meets the interior of face `face` of `tet` in one point (it crosses the face, or touches it with an
    /// end), or `along` it (it lies in the face's plane). `mark` is the face's mark.
    Face { tet: TetId, face: usize, mark: i32, along: bool },
    /// The segment meets the interior of edge (edge[0], edge[1]) in one point, or `along` it, from edge[0] towards
    /// edge[1].
    Edge { tet: TetId, edge: [VertexId; 2], along: bool },
    /// The segment passes through vertex v (the ends included when they are vertices).
    Vertex { tet: TetId, v: VertexId },
}

/// The visitor's answer to an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visit {
    Continue,
    Stop,
}

/// How a walk ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkEnd {
    /// The event of b's element was the last one.
    Reached,
    /// The visitor returned `Stop`.
    Stopped,
}

/// Result of a walk: its end and the number of events given to the visitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkResult {
    pub end: WalkEnd,
    pub events: u32,
}

/// Walk states: the element holding the current point of the segment. Point states (`At*`) hold a single point of the
/// segment; `last` marks b's own element. Open states hold a piece of positive length.
#[derive(Clone, Copy, Debug)]
enum State {
    AtVertex { tet: TetId, v: VertexId },
    AtEdge { tet: TetId, edge: [VertexId; 2], last: bool },
    /// The segment goes on into `next` (a tet on one side of the face).
    AtFace { tet: TetId, face: usize, next: TetId, last: bool },
    InTet { tet: TetId },
    AlongFace { tet: TetId, face: usize },
    AlongEdge { tet: TetId, edge: [VertexId; 2] },
}

fn inconsistent(what: String) -> MeshError {
    MeshError::new("yuruyus-tutarsiz", what)
}

/// Reused work area of the walks (docs/kod-kurallari.md "Sıcak yolda ayırma yok"): stamped marks and a queue for star
/// searches, a ring buffer, and the seeded stream that point location takes its start indices from.
#[derive(Clone, Debug)]
pub struct Walker {
    marks: Marks,
    queue: Vec<TetId>,
    ring: Vec<TetId>,
    rng: Rng,
}

impl Walker {
    pub fn new(seed: u64) -> Self {
        Self { marks: Marks::default(), queue: Vec::new(), ring: Vec::new(), rng: Rng::new(seed ^ 0x3a1c_0000_0000) }
    }

    /// The random stream as `new(seed)` starts it; the work areas are kept (a unit of the mesh's writing, T1.22 of
    /// this repository: its walks do not depend on the units before it).
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed ^ 0x3a1c_0000_0000);
    }

    /// The tets containing vertex v, unordered (docs/mimari/yuruyus.md "Yıldız ve halka"): a stamped breadth-first
    /// search from the vertex's hint through the faces that contain v. Valid until the next call on this walker.
    pub fn vertex_star<M: MeshRead>(&mut self, mesh: &M, v: VertexId) -> &[TetId] {
        let start = mesh.vertex(v).raw_tet() as TetId;
        self.search_star(mesh, v, start, |_| None::<()>);
        &self.queue
    }

    /// Breadth-first search of v's star from `start` until `test` returns a value. The visited tets stay in `queue`.
    fn search_star<R, M: MeshRead>(&mut self, mesh: &M, v: VertexId, start: TetId, mut test: impl FnMut(TetId) -> Option<R>) -> Option<R> {
        self.marks.begin(mesh.tet_slots());
        self.queue.clear();
        self.queue.push(start);
        self.marks.set(start);
        let mut next = 0;
        while next < self.queue.len() {
            let t = self.queue[next];
            next += 1;
            if let Some(found) = test(t) {
                return Some(found);
            }
            let r = mesh.tet(t);
            for i in 0..4 {
                if r.vertex(i) == v {
                    continue;
                }
                if let Neighbor::Tet(u) = r.neighbor(i)
                    && !self.marks.get(u)
                {
                    self.marks.set(u);
                    self.queue.push(u);
                }
            }
        }
        None
    }

    /// A tet containing edge (a, b): a tet of a's star that contains b (docs/mimari/yuruyus.md "Yıldız ve halka").
    pub fn find_edge<M: MeshRead>(&mut self, mesh: &M, a: VertexId, b: VertexId) -> Option<TetId> {
        let start = vertex_hint(mesh, a)?;
        if a == b || b as usize >= mesh.vertex_slots() {
            return None;
        }
        self.search_star(mesh, a, start, |t| mesh.tet(t).index_of(b).map(|_| t))
    }

    /// A tet and the index of its face (a, b, c): the tet of ab's ring that contains c.
    pub fn find_face<M: MeshRead>(&mut self, mesh: &M, a: VertexId, b: VertexId, c: VertexId) -> Option<(TetId, usize)> {
        if c == a || c == b {
            return None;
        }
        let t = self.find_edge(mesh, a, b)?;
        edge_ring_into(mesh, t, a, b, &mut self.ring);
        self.ring.iter().find_map(|&u| {
            let r = mesh.tet(u);
            r.index_of(c)?;
            Some((u, (0..4).find(|&i| ![a, b, c].contains(&r.vertex(i))).unwrap()))
        })
    }

    /// Walks the segment from a to b (docs/mimari/yuruyus.md "Tet yürüyüşü") and gives `visit` the elements it passes
    /// through, in order. Fails with `kose-yok` for an unknown vertex, `cerceve-disi` for a point outside the closed
    /// cube, `yuruyus-siniri` past the step limit (more steps than the mesh has elements) and `yuruyus-tutarsiz` when
    /// the mesh breaks the contract (no tet of a star or ring takes the direction).
    pub fn walk_segment<M: MeshRead>(
        &mut self,
        mesh: &M,
        a: Endpoint,
        b: Endpoint,
        mut visit: impl FnMut(&WalkEvent) -> Visit,
    ) -> Result<WalkResult, MeshError> {
        let pa = endpoint_position(mesh, &a)?;
        let pb = endpoint_position(mesh, &b)?;
        let mut state = self.start(mesh, a, pa, pb)?;
        // Each element meets the segment in one connected piece, so a walk has at most as many steps as the mesh has
        // vertices, edges, faces and tets (E <= 6T, F <= 4T).
        let limit = 11 * mesh.tet_count() + mesh.vertex_slots() + 1;
        for step in 0..limit {
            let (event, next) = self.step(mesh, state, pa, pb)?;
            let events = step as u32 + 1;
            if visit(&event) == Visit::Stop {
                return Ok(WalkResult { end: WalkEnd::Stopped, events });
            }
            match next {
                Some(s) => state = s,
                None => return Ok(WalkResult { end: WalkEnd::Reached, events }),
            }
        }
        Err(MeshError::new("yuruyus-siniri", format!("walking {pa} -> {pb} took more than {limit} steps")))
    }

    /// The state holding a: a vertex, or the element `locate` finds; on a face or an edge the direction decides
    /// whether the segment starts along it.
    fn start<M: MeshRead>(&mut self, mesh: &M, a: Endpoint, pa: Pos, pb: Pos) -> Result<State, MeshError> {
        let loc = match a {
            Endpoint::Vertex(v) => return Ok(State::AtVertex { tet: vertex_hint(mesh, v).unwrap(), v }),
            Endpoint::Point(p) => {
                let hint = vertex_hint(mesh, 0).ok_or_else(|| inconsistent("cube corner 0 has no tet".into()))?;
                locate(mesh, &p, hint, &mut self.rng)?
            }
        };
        let (t, r) = (loc.tet, mesh.tet(loc.tet));
        let same = pa == pb;
        Ok(match loc.kind {
            LocKind::Inside => State::InTet { tet: t },
            LocKind::Vertex(k) => State::AtVertex { tet: t, v: r.vertex(k) },
            LocKind::Face(i) if same => State::AtFace { tet: t, face: i, next: t, last: true },
            LocKind::Face(i) => match face_side(mesh, t, i, pb) {
                0 => State::AlongFace { tet: t, face: i },
                s if s < 0 => State::AtFace { tet: t, face: i, next: t, last: false },
                _ => State::AtFace { tet: t, face: i, next: neighbor_tet(mesh, t, i)?, last: false },
            },
            LocKind::Edge(i, j) => {
                let edge = [r.vertex(i), r.vertex(j)];
                // b is on the edge's line when it lies in the planes of both faces containing the edge.
                let mut others = (0..4).filter(|&k| k != i && k != j);
                let (k, l) = (others.next().unwrap(), others.next().unwrap());
                if same || face_side(mesh, t, k, pb) != 0 || face_side(mesh, t, l, pb) != 0 {
                    State::AtEdge { tet: t, edge, last: same }
                } else if dot_sign(pa, pb, mesh.pos(edge[0]), mesh.pos(edge[1])) > 0 {
                    State::AlongEdge { tet: t, edge }
                } else {
                    State::AlongEdge { tet: t, edge: [edge[1], edge[0]] }
                }
            }
        })
    }

    /// The event of a state and the state after it (None once b's element is reached).
    fn step<M: MeshRead>(&mut self, mesh: &M, state: State, pa: Pos, pb: Pos) -> Result<(WalkEvent, Option<State>), MeshError> {
        Ok(match state {
            State::AtVertex { tet, v } => {
                let event = WalkEvent::Vertex { tet, v };
                if mesh.pos(v) == pb { (event, None) } else { (event, Some(self.leave_vertex(mesh, tet, v, pb)?)) }
            }
            State::AtEdge { tet, edge, last } => {
                let event = WalkEvent::Edge { tet, edge, along: false };
                if last { (event, None) } else { (event, Some(self.leave_edge(mesh, tet, edge, pb)?)) }
            }
            State::AtFace { tet, face, next, last } => {
                let event = WalkEvent::Face { tet, face, mark: mesh.tet(tet).mark(face), along: false };
                (event, if last { None } else { Some(State::InTet { tet: next }) })
            }
            State::InTet { tet } => {
                let event = WalkEvent::Tet { tet };
                let next = match classify(mesh, tet, pb) {
                    Some(LocKind::Inside) => None,
                    Some(kind) => Some(final_state(mesh, tet, kind)),
                    None => Some(exit_tet(mesh, tet, pa, pb)?),
                };
                (event, next)
            }
            State::AlongFace { tet, face } => {
                let event = WalkEvent::Face { tet, face, mark: mesh.tet(tet).mark(face), along: true };
                let next = match classify(mesh, tet, pb) {
                    Some(LocKind::Face(i)) if i == face => None,
                    Some(kind @ (LocKind::Edge(..) | LocKind::Vertex(_))) => Some(final_state(mesh, tet, kind)),
                    Some(kind) => return Err(inconsistent(format!("walking along face {face} of tet {tet}: b is at {kind:?}"))),
                    None => Some(exit_face(mesh, tet, face, pa, pb)?),
                };
                (event, next)
            }
            State::AlongEdge { tet, edge } => {
                let event = WalkEvent::Edge { tet, edge, along: true };
                let next = match classify(mesh, tet, pb) {
                    Some(LocKind::Edge(..)) => None,
                    Some(LocKind::Vertex(k)) if mesh.tet(tet).vertex(k) == edge[1] => Some(State::AtVertex { tet, v: edge[1] }),
                    Some(kind) => return Err(inconsistent(format!("walking along edge {edge:?} in tet {tet}: b is at {kind:?}"))),
                    None => Some(State::AtVertex { tet, v: edge[1] }),
                };
                (event, next)
            }
        })
    }

    /// The open element the segment enters after vertex v: the tet of v's star whose closed solid angle at v holds the
    /// direction to b, tested against its three faces at v. On one of them the segment runs along that face, on two
    /// along their common edge.
    fn leave_vertex<M: MeshRead>(&mut self, mesh: &M, start: TetId, v: VertexId, pb: Pos) -> Result<State, MeshError> {
        let found = self.search_star(mesh, v, start, |t| {
            let r = mesh.tet(t);
            let k = r.index_of(v).unwrap();
            let mut zeros = [0usize; 3];
            let mut n = 0;
            for j in (0..4).filter(|&j| j != k) {
                match face_side(mesh, t, j, pb) {
                    1 => return None,
                    0 => {
                        zeros[n] = j;
                        n += 1;
                    }
                    _ => {}
                }
            }
            Some(match zeros[..n] {
                [] => State::InTet { tet: t },
                [j] => State::AlongFace { tet: t, face: j },
                [i, j] => {
                    let m = (0..4).find(|&m| m != k && m != i && m != j).unwrap();
                    State::AlongEdge { tet: t, edge: [v, r.vertex(m)] }
                }
                _ => unreachable!("b differs from v, so it is not on three planes through v"),
            })
        });
        found.ok_or_else(|| inconsistent(format!("no tet of the star of vertex {v} takes the direction to {pb}")))
    }

    /// The open element the segment enters after crossing edge e at an inner point: the tet of e's ring whose closed
    /// wedge holds the direction to b, tested against its two faces at e. On one of them the segment runs along it.
    fn leave_edge<M: MeshRead>(&mut self, mesh: &M, start: TetId, e: [VertexId; 2], pb: Pos) -> Result<State, MeshError> {
        edge_ring_into(mesh, start, e[0], e[1], &mut self.ring);
        for &t in &self.ring {
            let r = mesh.tet(t);
            let mut faces = (0..4).filter(|&i| r.vertex(i) != e[0] && r.vertex(i) != e[1]);
            let (f, g) = (faces.next().unwrap(), faces.next().unwrap());
            let (sf, sg) = (face_side(mesh, t, f, pb), face_side(mesh, t, g, pb));
            if sf > 0 || sg > 0 {
                continue;
            }
            return match (sf, sg) {
                (0, 0) => Err(inconsistent(format!("crossing edge {e:?}: b is on the edge's line"))),
                (0, _) => Ok(State::AlongFace { tet: t, face: f }),
                (_, 0) => Ok(State::AlongFace { tet: t, face: g }),
                _ => Ok(State::InTet { tet: t }),
            };
        }
        Err(inconsistent(format!("no tet of the ring of edge {e:?} takes the direction to {pb}")))
    }
}

/// Exit of the segment's line from the interior of tet t, by the Plücker signs s(p, q) = orient3d(a, b, p, q) of its
/// edges (Platis and Theoharis 2003): the line leaves through the closed face whose outward edges all have s >= 0;
/// one zero puts the exit on that edge, two on their common vertex.
fn exit_tet<M: MeshRead>(mesh: &M, t: TetId, pa: Pos, pb: Pos) -> Result<State, MeshError> {
    let r = mesh.tet(t);
    let p = r.vertices().map(|v| mesh.pos(v));
    let mut s = [[0i32; 4]; 4];
    for i in 0..4 {
        for j in i + 1..4 {
            s[i][j] = orient3d(pa, pb, p[i], p[j]);
            s[j][i] = -s[i][j];
        }
    }
    for (face, f) in FACE_VERTICES.iter().enumerate() {
        let edges = [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])];
        let signs = edges.map(|(x, y)| s[x][y]);
        if signs.iter().any(|&x| x < 0) || signs.iter().all(|&x| x == 0) {
            continue;
        }
        let zeros: Vec<usize> = (0..3).filter(|&k| signs[k] == 0).collect();
        return Ok(match zeros[..] {
            [] => State::AtFace { tet: t, face, next: neighbor_tet(mesh, t, face)?, last: false },
            [k] => State::AtEdge { tet: t, edge: [r.vertex(edges[k].0), r.vertex(edges[k].1)], last: false },
            // Edges k and k + 1 (cyclically) share the vertex at the end of edge k (or the start of edge k + 1).
            [0, 1] => State::AtVertex { tet: t, v: r.vertex(edges[0].1) },
            [1, 2] => State::AtVertex { tet: t, v: r.vertex(edges[1].1) },
            [0, 2] => State::AtVertex { tet: t, v: r.vertex(edges[2].1) },
            _ => unreachable!(),
        });
    }
    Err(inconsistent(format!("the segment {pa} -> {pb} has no exit from tet {t}")))
}

/// Exit of the segment from the interior of face i of tet t when it lies in the face's plane. With the apex w = v[i],
/// σ(x) = orient3d(a, b, w, x) is positive for face vertices left of the segment seen from outside the tet, where the
/// outward order (x0, x1, x2) runs counterclockwise. The segment leaves through edge (x, y) with σ(x) < 0 < σ(y), or
/// through vertex x with σ(prev) < 0 = σ(x) < σ(next).
fn exit_face<M: MeshRead>(mesh: &M, t: TetId, i: usize, pa: Pos, pb: Pos) -> Result<State, MeshError> {
    let r = mesh.tet(t);
    let w = mesh.pos(r.vertex(i));
    let f = r.face(i);
    let sigma = f.map(|x| orient3d(pa, pb, w, mesh.pos(x)));
    for k in 0..3 {
        let (prev, next) = ((k + 2) % 3, (k + 1) % 3);
        if sigma[k] < 0 && sigma[next] > 0 {
            return Ok(State::AtEdge { tet: t, edge: [f[k], f[next]], last: false });
        }
        if sigma[k] == 0 && sigma[prev] < 0 && sigma[next] > 0 {
            return Ok(State::AtVertex { tet: t, v: f[k] });
        }
    }
    Err(inconsistent(format!("the segment {pa} -> {pb} has no exit from face {i} of tet {t}")))
}

/// The point state of b on the boundary of tet t.
fn final_state<M: MeshRead>(mesh: &M, t: TetId, kind: LocKind) -> State {
    let r = mesh.tet(t);
    match kind {
        LocKind::Face(i) => State::AtFace { tet: t, face: i, next: t, last: true },
        LocKind::Edge(i, j) => State::AtEdge { tet: t, edge: [r.vertex(i), r.vertex(j)], last: true },
        LocKind::Vertex(k) => State::AtVertex { tet: t, v: r.vertex(k) },
        LocKind::Inside => unreachable!("b inside the tet ends the walk there"),
    }
}

/// orient3d of face i of t (outward) with p: < 0 on the tet's side.
fn face_side<M: MeshRead>(mesh: &M, t: TetId, i: usize, p: Pos) -> i32 {
    let f = mesh.tet(t).face(i).map(|v| mesh.pos(v));
    orient3d(f[0], f[1], f[2], p)
}

/// The tet across face i of t; the segment never crosses a cube face because both ends are in the closed cube.
fn neighbor_tet<M: MeshRead>(mesh: &M, t: TetId, i: usize) -> Result<TetId, MeshError> {
    match mesh.tet(t).neighbor(i) {
        Neighbor::Tet(u) => Ok(u),
        Neighbor::Frame(side) => Err(inconsistent(format!("the walk would leave the cube through side {side} at tet {t}"))),
    }
}

/// The hint tet of vertex v, if v exists and has one.
fn vertex_hint<M: MeshRead>(mesh: &M, v: VertexId) -> Option<TetId> {
    let raw = mesh.vertex_get(v)?.raw_tet();
    (raw >= 0 && (raw as usize) < mesh.tet_slots() && mesh.tet(raw as TetId).is_active()).then_some(raw as TetId)
}

fn endpoint_position<'a, M: MeshRead>(mesh: &'a M, e: &'a Endpoint) -> Result<Pos<'a>, MeshError> {
    match e {
        Endpoint::Vertex(v) => match vertex_hint(mesh, *v) {
            Some(_) => Ok(mesh.pos(*v)),
            None => Err(MeshError::new("kose-yok", format!("vertex {v} is not in the mesh"))),
        },
        Endpoint::Point(p) if in_cube(p) => Ok(Pos::Grid(p)),
        Endpoint::Point(p) => Err(MeshError::new("cerceve-disi", format!("{p:?} is outside the cube"))),
    }
}

/// `Walker::walk_segment` with a fresh walker seeded by the mesh's seed.
pub fn walk_segment<M: MeshRead>(mesh: &M, a: Endpoint, b: Endpoint, visit: impl FnMut(&WalkEvent) -> Visit) -> Result<WalkResult, MeshError> {
    Walker::new(mesh.seed()).walk_segment(mesh, a, b, visit)
}

/// `Walker::vertex_star` into a new vector.
pub fn vertex_star<M: MeshRead>(mesh: &M, v: VertexId) -> Vec<TetId> {
    Walker::new(mesh.seed()).vertex_star(mesh, v).to_vec()
}

/// `Walker::find_edge` with a fresh walker.
pub fn find_edge<M: MeshRead>(mesh: &M, a: VertexId, b: VertexId) -> Option<TetId> {
    Walker::new(mesh.seed()).find_edge(mesh, a, b)
}

/// `Walker::find_face` with a fresh walker.
pub fn find_face<M: MeshRead>(mesh: &M, a: VertexId, b: VertexId, c: VertexId) -> Option<(TetId, usize)> {
    Walker::new(mesh.seed()).find_face(mesh, a, b, c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;
    use crate::grid::S;

    #[test]
    fn locate_finds_every_location_kind_in_the_cube() {
        let mesh = Mesh::new_cube(1);
        let mut rng = Rng::new(3);
        let find = |p: Point, rng: &mut Rng| locate(&mesh, &p, 0, rng).unwrap();
        // Near the cube centre but off the diagonal and the inner faces: inside one tet.
        assert_eq!(find([S / 2 + 3, S / 2 + 1, S / 2 - 7], &mut rng).kind, LocKind::Inside);
        // On the main diagonal 0-7: an edge of all six tets.
        let at = find([S / 3, S / 3, S / 3], &mut rng);
        assert!(matches!(at.kind, LocKind::Edge(..)), "{at:?}");
        // On the inner face x = y (between two Kuhn tets), off the diagonal.
        let at = find([S / 2, S / 2, S / 4], &mut rng);
        assert!(matches!(at.kind, LocKind::Face(_)), "{at:?}");
        // At corner 5.
        let at = find(crate::mesh::cube_corner(5), &mut rng);
        assert_eq!(at.kind, LocKind::Vertex(mesh.tet(at.tet).index_of(5).unwrap()));
    }

    #[test]
    fn every_start_reaches_the_same_tet() {
        let mesh = Mesh::new_cube(1);
        let p = [S / 5, S / 3, S / 2 + 11];
        let mut rng = Rng::new(9);
        let found: Vec<TetId> = mesh.active_tets().map(|t| locate(&mesh, &p, t, &mut rng).unwrap().tet).collect();
        assert!(found.windows(2).all(|w| w[0] == w[1]), "{found:?}");
    }

    #[test]
    fn stars_of_cube_corners() {
        let mesh = Mesh::new_cube(1);
        assert_eq!(vertex_star(&mesh, 0).len(), 6);
        assert_eq!(vertex_star(&mesh, 7).len(), 6);
        // Corner 1 is in the two tets whose axis order starts with x.
        assert_eq!(vertex_star(&mesh, 1).len(), 2);
    }

    #[test]
    fn the_diagonal_ring_is_closed_and_cube_edges_are_chains() {
        let mesh = Mesh::new_cube(1);
        let ring = edge_ring(&mesh, 0, 0, 7);
        assert_eq!(ring.len(), 6);
        for (a, b) in [(0, 1), (0, 3), (1, 3), (3, 7), (0, 6)] {
            let containing: Vec<TetId> =
                mesh.active_tets().filter(|&u| mesh.tet(u).index_of(a).is_some() && mesh.tet(u).index_of(b).is_some()).collect();
            for &t in &containing {
                let chain = edge_ring(&mesh, t, a, b);
                let mut sorted = chain.clone();
                sorted.sort_unstable();
                assert_eq!(sorted, containing, "edge ({a}, {b}) from tet {t}");
                // Consecutive tets of the chain share a face containing the edge; the ends touch the cube.
                for w in chain.windows(2) {
                    let shared = mesh.tet(w[0]).vertices().iter().filter(|v| mesh.tet(w[1]).index_of(**v).is_some()).count();
                    assert_eq!(shared, 3, "{chain:?}");
                }
            }
        }
    }

    #[test]
    fn find_edge_and_face() {
        let mesh = Mesh::new_cube(1);
        let t = find_edge(&mesh, 0, 7).unwrap();
        assert!(mesh.tet(t).index_of(0).is_some() && mesh.tet(t).index_of(7).is_some());
        // 1 and 6 are opposite corners of a cube face pair: not an edge of the Kuhn mesh.
        assert_eq!(find_edge(&mesh, 1, 6), None);
        assert_eq!(find_edge(&mesh, 3, 3), None);
        assert_eq!(find_edge(&mesh, 3, 99), None);
        let (u, i) = find_face(&mesh, 0, 7, 1).unwrap();
        let mut f = mesh.tet(u).face(i);
        f.sort_unstable();
        assert_eq!(f, [0, 1, 7]);
        assert_eq!(find_face(&mesh, 0, 1, 6), None);
    }

    fn walk_events(mesh: &Mesh, a: Endpoint, b: Endpoint) -> Vec<WalkEvent> {
        let mut events = Vec::new();
        let result = walk_segment(mesh, a, b, |e| {
            events.push(*e);
            Visit::Continue
        })
        .unwrap();
        assert_eq!(result, WalkResult { end: WalkEnd::Reached, events: events.len() as u32 });
        events
    }

    #[test]
    fn walking_a_mesh_edge_gives_its_two_ends() {
        let mesh = Mesh::new_cube(1);
        let events = walk_events(&mesh, Endpoint::Vertex(0), Endpoint::Vertex(7));
        assert!(matches!(events[..], [
            WalkEvent::Vertex { v: 0, .. },
            WalkEvent::Edge { edge: [0, 7], along: true, .. },
            WalkEvent::Vertex { v: 7, .. }
        ]), "{events:?}");
    }

    #[test]
    fn a_face_diagonal_of_the_cube_crosses_the_main_diagonal() {
        // 1 = (S, 0, 0) to 6 = (0, S, S) passes through the cube centre, the midpoint of the edge 0-7, and lies in the
        // plane y = z, which holds the faces (0, 1, 7) and (0, 6, 7).
        let mesh = Mesh::new_cube(1);
        let events = walk_events(&mesh, Endpoint::Vertex(1), Endpoint::Vertex(6));
        let kinds: Vec<&str> = events.iter().map(|e| match e {
            WalkEvent::Vertex { .. } => "vertex",
            WalkEvent::Edge { along: false, .. } => "edge",
            WalkEvent::Face { along: true, .. } => "along-face",
            other => panic!("{other:?}"),
        }).collect();
        assert_eq!(kinds, ["vertex", "along-face", "edge", "along-face", "vertex"]);
        assert!(matches!(events[2], WalkEvent::Edge { edge: [0, 7] | [7, 0], .. }));
    }

    #[test]
    fn point_ends_and_degenerate_starts() {
        let mesh = Mesh::new_cube(1);
        let centre = [S / 2; 3];
        // From the middle of the diagonal 0-7 along it to corner 7.
        let events = walk_events(&mesh, Endpoint::Point(centre), Endpoint::Vertex(7));
        assert!(matches!(events[..], [WalkEvent::Edge { edge: [_, 7], along: true, .. }, WalkEvent::Vertex { v: 7, .. }]), "{events:?}");
        // The same point twice: only its own element.
        let events = walk_events(&mesh, Endpoint::Point(centre), Endpoint::Point(centre));
        assert!(matches!(events[..], [WalkEvent::Edge { along: false, .. }]), "{events:?}");
        let inner = [S / 2 + 3, S / 2 + 1, S / 2 - 7];
        assert!(matches!(walk_events(&mesh, Endpoint::Point(inner), Endpoint::Point(inner))[..], [WalkEvent::Tet { .. }]));
        // A point on a cube face to the opposite face: starts by touching the cube face, ends on the other.
        let events = walk_events(&mesh, Endpoint::Point([S / 3, S / 7, 0]), Endpoint::Point([S / 3, S / 7, S]));
        assert!(matches!(events.first(), Some(WalkEvent::Face { along: false, .. })));
        assert!(matches!(events.last(), Some(WalkEvent::Face { along: false, .. })));
        // Along a cube face.
        let events = walk_events(&mesh, Endpoint::Point([S / 3, S / 7, 0]), Endpoint::Point([S / 2, S / 9, 0]));
        assert!(events.iter().all(|e| matches!(e, WalkEvent::Face { along: true, .. } | WalkEvent::Edge { along: false, .. })), "{events:?}");
    }

    #[test]
    fn invalid_ends_and_stopping() {
        let mesh = Mesh::new_cube(1);
        let err = walk_segment(&mesh, Endpoint::Vertex(8), Endpoint::Vertex(0), |_| Visit::Continue).unwrap_err();
        assert_eq!(err.rule, "kose-yok");
        let err = walk_segment(&mesh, Endpoint::Vertex(0), Endpoint::Point([S + 1, 0, 0]), |_| Visit::Continue).unwrap_err();
        assert_eq!(err.rule, "cerceve-disi");
        let mut seen = 0;
        let result = walk_segment(&mesh, Endpoint::Vertex(1), Endpoint::Vertex(6), |_| {
            seen += 1;
            if seen == 2 { Visit::Stop } else { Visit::Continue }
        })
        .unwrap();
        assert_eq!(result, WalkResult { end: WalkEnd::Stopped, events: 2 });
    }
}
