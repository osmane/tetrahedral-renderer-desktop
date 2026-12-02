//! The cone flood (T1.9; docs/mimari/konili-taskin.md): the flood of a view (`CameraView::flood`). Every tet the flood
//! takes carries closed convex cones of directions from the eye, an outer bound of the directions of the rays from the
//! eye that reach it; a face is crossed with the cones clipped by the directions to the face, and not crossed if that
//! leaves nothing. The view takes `Cones::DEFAULT`; the frustum flood stays as a measurement and oracle path
//! (`CameraView::set_cones(None)`), and so do the other representations T1.9a compared.
//!
//! Representation (docs/mimari/konili-taskin.md "2."): a direction d with f . d > 0 is a point of the image plane; an
//! axis g gives it the coordinate (g . d) / (f . d), and the planes through the eye on which that is constant form a
//! pencil. A cone is a closed interval per axis: two axes give a rectangle of the image plane, four (with the
//! diagonals) an octagon. Each end is the projection (f . d, g . d) of a frustum corner or of the direction from the
//! eye to a vertex, so ends never compound. Clipping by a face takes, per axis, the exact interval of the face's
//! directions within the cone's interval ("3."); every comparison is the sign of a 2x2 determinant in i128. f has
//! components below 2^20 and a direction between grid points below 2^40, so a projection is below 2^62 and a
//! determinant below 2^125. A vertex or an eye below the grid is not projected: its faces leave the cone whole.
//!
//! Order (docs/mimari/konili-taskin.md "7."): the flood is two sweeps. The first is the frustum flood; it finds, once
//! per face between two of its tets, the eye's side of the face (exact), and so for every tet the faces a cone may
//! leave it through and the tets that feed it (across a face that has the eye strictly on their side). The second
//! carries the cones over the tets of the first in a topological order: a tet is processed once every tet that feeds
//! it was. A face in a plane through the eye is crossed both ways and feeds no one; a tet whose cones grow after it was
//! processed is processed again, and a cycle of feeding tets (a face that is not locally Delaunay) is broken at its
//! first tet. The order changes how often a tet is processed, not the result of `Keep::Tet` and `Keep::Face`.

use std::collections::VecDeque;

use super::camera::Frustum;
use super::opaque;
use crate::mesh::{FACE_VERTICES, Mesh, TetId, VertexId};
use crate::predicates::deep::Pos;

/// The most axes a cone has.
pub const MAX_AXES: usize = 4;

/// What a tet keeps of the cones it is reached with (docs/mimari/konili-taskin.md "4.").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// One cone: the hull of all that reach it.
    Tet,
    /// One cone per face it is reached through and one for the start; the cone leaving through a face is the hull of
    /// their clips.
    Face,
    /// At most k cones (1 to 5): a cone held by none of them is added, those it holds leave; beyond k it is joined to
    /// the one that the join moves the fewest ends of (the first of equal ones).
    Most(u8),
}

/// A cone flood's representation: the axes (2 or 4) and what a tet keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cones {
    pub axes: u8,
    pub keep: Keep,
}

impl Cones {
    /// The representation of the view's flood (T1.9b; docs/mimari/konili-taskin.md "7."): one octagon per tet.
    pub const DEFAULT: Cones = Cones { axes: 4, keep: Keep::Tet };

    /// A short name: what a tet keeps, then 4 or 8 for a rectangle or an octagon.
    pub fn name(&self) -> String {
        let keep = match self.keep {
            Keep::Tet => "tet".to_string(),
            Keep::Face => "face".to_string(),
            Keep::Most(k) => format!("most-{k}"),
        };
        format!("{keep}/{}", 2 * self.axes)
    }

    /// The number of cone slots a tet has.
    fn slots(&self) -> usize {
        match self.keep {
            Keep::Tet => 1,
            Keep::Face => 5,
            Keep::Most(k) => k.clamp(1, 5) as usize,
        }
    }
}

/// Sizes of a cone flood beside its `FloodStats`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConeStats {
    /// Tets the first sweep took (the frustum flood's).
    pub swept: u32,
    /// Processings of tets with a cone in the second sweep, every time again too.
    pub processed: u32,
    /// Tets processed more than once.
    pub again: u32,
    /// Tets the second sweep took before every tet feeding them was processed: the cycles it broke.
    pub forced: u32,
    /// Cones kept at the end.
    pub cones: u32,
    /// Clips left undone because a vertex lies below the grid: the cone passes whole.
    pub unclipped: u32,
    /// True if the flood carried no cones: the workspace was set to the frustum flood, or the eye has no pencils (it
    /// lies below the grid).
    pub plain: bool,
}

/// A direction projected on an axis: (f . d, g . d).
type P2 = (i64, i64);

#[inline]
fn cross2(a: P2, b: P2) -> i128 {
    a.0 as i128 * b.1 as i128 - a.1 as i128 * b.0 as i128
}

/// a ≤ b along an axis, for projections with f . d > 0.
#[inline]
fn le(a: P2, b: P2) -> bool {
    cross2(a, b) >= 0
}

/// a if c, else b, without a jump: the comparisons of a flood fall either way and a jump on them is mispredicted.
#[inline(always)]
fn pick(c: bool, a: P2, b: P2) -> P2 {
    let m = -(c as i64);
    ((a.0 & m) | (b.0 & !m), (a.1 & m) | (b.1 & !m))
}

/// A cone: per axis the closed interval [lo, hi] of the image coordinate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cone([[P2; 2]; MAX_AXES]);

impl Cone {
    const EMPTY: Cone = Cone([[(0, 0); 2]; MAX_AXES]);

    fn holds(&self, o: &Cone, axes: usize) -> bool {
        (0..axes).all(|k| le(self.0[k][0], o.0[k][0]) && le(o.0[k][1], self.0[k][1]))
    }

    /// The ends of self that the hull with o moves.
    fn moved(&self, o: &Cone, axes: usize) -> usize {
        (0..axes).map(|k| !le(self.0[k][0], o.0[k][0]) as usize + !le(o.0[k][1], self.0[k][1]) as usize).sum()
    }

    /// Grows self to the hull with o; true if an end moved.
    fn join(&mut self, o: &Cone, axes: usize) -> bool {
        let mut moved = false;
        for k in 0..axes {
            let [lo, hi] = self.0[k];
            let (keep_lo, keep_hi) = (le(lo, o.0[k][0]), le(o.0[k][1], hi));
            self.0[k] = [pick(keep_lo, lo, o.0[k][0]), pick(keep_hi, hi, o.0[k][1])];
            moved |= !(keep_lo & keep_hi);
        }
        moved
    }
}

/// The interval [lo, hi] of one axis clipped by the directions of a face, given the projections of the directions
/// from the eye to its vertices (docs/mimari/konili-taskin.md "3."): None if they miss it. The face's directions are
/// the cone of the three; its projection is the 2D cone w of their projections. The ends of w ∩ [lo, hi] are among
/// the projections inside [lo, hi] and the ends lo and hi where w holds them. A zero projection adds nothing.
fn clip_axis(lo: P2, hi: P2, w: [P2; 3]) -> Option<[P2; 2]> {
    // r (an end, f . r > 0) lies in w: along a projection with f . d > 0, or between two independent ones.
    let held = |r: P2| {
        w.iter().any(|&p| p.0 > 0 && cross2(p, r) == 0)
            || [(0, 1), (0, 2), (1, 2)].iter().any(|&(i, j)| {
                let s = cross2(w[i], w[j]).signum();
                s != 0 && cross2(w[i], r).signum() * s >= 0 && cross2(r, w[j]).signum() * s >= 0
            })
    };
    let mut ends: Option<[P2; 2]> = None;
    let mut add = |p: P2| match &mut ends {
        None => ends = Some([p, p]),
        Some([a, b]) => {
            if !le(*a, p) {
                *a = p;
            }
            if !le(p, *b) {
                *b = p;
            }
        }
    };
    if held(lo) {
        add(lo);
    }
    if held(hi) {
        add(hi);
    }
    for &p in &w {
        if p.0 > 0 && le(lo, p) && le(p, hi) {
            add(p);
        }
    }
    ends
}

/// The axes of one view and the projections of the vertices it met.
#[derive(Default)]
struct Pencils {
    /// The axis count, f and the axes g.
    axes: usize,
    f: [i64; 3],
    g: [[i64; 3]; MAX_AXES],
    /// The eye on the grid.
    e: [i64; 3],
    /// The frustum's cone: per axis the extreme corners.
    frustum: Cone,
    /// The vertices met, a sparse set: `place[v]` is v's place in `verts` if `verts` holds v there (`place` keeps
    /// stale entries of other floods and is never cleared), and `proj` the projections at that place (`DEEP` first
    /// for a vertex below the grid).
    place: Vec<u32>,
    verts: Vec<VertexId>,
    proj: Vec<[i64; 1 + MAX_AXES]>,
}

/// The first projection of a vertex below the grid: no direction has it (they are below 2^62).
const DEEP: i64 = i64::MIN;

impl Pencils {
    /// The axes of a frustum seen from e (docs/mimari/konili-taskin.md "2."): f the mean of the corners, the axes the
    /// horizontal and vertical of the image (and its diagonals), each halved until its components are below 2^20.
    /// False if e lies below the grid or a corner has f . c ≤ 0.
    fn begin(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, axes: usize) -> bool {
        let Some(e) = e.grid() else { return false };
        let c = frustum.corners();
        let sum = |s: [i64; 4]| [0, 1, 2].map(|k| (0..4).map(|i| s[i] * c[i][k]).sum::<i64>() / 4);
        let (f, right, up) = (sum([1, 1, 1, 1]), sum([-1, -1, 1, 1]), sum([-1, 1, 1, -1]));
        let half = |a: [i64; 3], b: [i64; 3], s: i64| [0, 1, 2].map(|k| (a[k] + s * b[k]) / 2);
        let g = [right, up, half(right, up, 1), half(right, up, -1)];
        let dot = |a: &[i64; 3], b: &[i64; 3]| (0..3).map(|k| a[k] as i128 * b[k] as i128).sum::<i128>();
        if c.iter().any(|c| dot(&f, c) <= 0) {
            return false;
        }
        self.axes = axes.clamp(1, MAX_AXES);
        (self.f, self.g, self.e) = (f, g, *e);
        let corner = |i: usize, k: usize| (dot(&f, &c[i]) as i64, dot(&g[k], &c[i]) as i64);
        for k in 0..MAX_AXES {
            let (mut lo, mut hi) = (corner(0, k), corner(0, k));
            for i in 1..4 {
                let p = corner(i, k);
                if !le(lo, p) {
                    lo = p;
                }
                if !le(p, hi) {
                    hi = p;
                }
            }
            self.frustum.0[k] = [lo, hi];
        }
        if self.place.len() < mesh.vertices.len() {
            self.place.resize(mesh.vertices.len(), 0);
        }
        self.verts.clear();
        self.proj.clear();
        true
    }

    /// The place of v's projections, which are made the first time v is met.
    fn place_of(&mut self, mesh: &Mesh, v: VertexId) -> u32 {
        let at = self.place[v as usize];
        if self.verts.get(at as usize) == Some(&v) {
            return at;
        }
        let out = match mesh.pos(v).grid() {
            Some(p) => self.project(p),
            None => [DEEP; 1 + MAX_AXES],
        };
        let at = self.verts.len() as u32;
        self.place[v as usize] = at;
        self.verts.push(v);
        self.proj.push(out);
        at
    }

    /// The projections of the direction from the eye to grid point p: on f, then on every axis.
    fn project(&self, p: &[i64; 3]) -> [i64; 1 + MAX_AXES] {
        let d = [0, 1, 2].map(|k| p[k] - self.e[k]);
        let dot = |a: &[i64; 3]| (0..3).map(|k| a[k] as i128 * d[k] as i128).sum::<i128>() as i64;
        let mut out = [dot(&self.f); 1 + MAX_AXES];
        for k in 0..MAX_AXES {
            out[1 + k] = dot(&self.g[k]);
        }
        out
    }

    /// The cone clipped by the directions to a face, given the places of its vertices; the cone whole (and
    /// `unclipped` counted) if a vertex of the face lies below the grid.
    fn clip(&self, cone: &Cone, face: [u32; 3], unclipped: &mut u32) -> Option<Cone> {
        let mut out = Cone::EMPTY;
        self.clip_into(cone, face, &mut out, unclipped).then_some(out)
    }

    /// `clip` into `out` (the cone's axes; true if the clip is not empty), without moving cones around.
    #[inline]
    fn clip_into(&self, cone: &Cone, face: [u32; 3], out: &mut Cone, unclipped: &mut u32) -> bool {
        let [a, b, c] = face.map(|at| &self.proj[at as usize]);
        self.clip_projected(cone, [a, b, c], out, unclipped)
    }

    /// `clip_into` given the projections of the face's three points.
    #[inline]
    fn clip_projected(&self, cone: &Cone, [a, b, c]: [&[i64; 1 + MAX_AXES]; 3], out: &mut Cone, unclipped: &mut u32) -> bool {
        if a[0] == DEEP || b[0] == DEEP || c[0] == DEEP {
            *unclipped += 1;
            out.0[..self.axes].copy_from_slice(&cone.0[..self.axes]);
            return true;
        }
        if a[0] > 0 && b[0] > 0 && c[0] > 0 {
            // The face lies in front of the eye: its projection on every axis is the interval between the least and the
            // greatest of the three, and the clip is that interval within [lo, hi] (`clip_axis` gives the same).
            let mut empty = false;
            for k in 0..self.axes {
                let [p, q, r] = [a, b, c].map(|p| (p[0], p[1 + k]));
                let pq = le(p, q);
                let (least, most) = (pick(pq, p, q), pick(pq, q, p));
                let (least, most) = (pick(le(least, r), least, r), pick(le(r, most), most, r));
                let [lo, hi] = cone.0[k];
                let (lo, hi) = (pick(le(lo, least), least, lo), pick(le(most, hi), most, hi));
                empty |= !le(lo, hi);
                out.0[k] = [lo, hi];
            }
            return !empty;
        }
        for k in 0..self.axes {
            let w = [a, b, c].map(|p| (p[0], p[1 + k]));
            match clip_axis(cone.0[k][0], cone.0[k][1], w) {
                Some(x) => out.0[k] = x,
                None => return false,
            }
        }
        true
    }
}

/// The slot of the start cone when a tet keeps a cone per face.
const START: usize = 4;

/// No slot: the tet beyond a face was not swept.
const NONE: u32 = u32::MAX;

/// The eye's side of a face as the first sweep found it, from a tet's side, two bits per face: unknown, strictly on
/// the tet's side, in the face's plane, strictly beyond.
const SIDE_UNKNOWN: u8 = 0;

fn side_bits(side: i32) -> u8 {
    match side.signum() {
        -1 => 1,
        0 => 2,
        _ => 3,
    }
}

/// What the second sweep reads of a tet of the first, in one place (it reads neither the mesh nor its arrays): the
/// tet, the places of its vertices' projections, the slot beyond each face (`NONE` if that tet was not swept or the
/// face lies outside the frustum) and the face's index there (two bits per face), its marked faces, the eye's side of
/// its faces as the first sweep found them (two bits per face), the faces a cone may leave it through (bits 0..4) and
/// those that feed the tet beyond (bits 4..8), the tets feeding it that are not processed yet, its filled cone slots,
/// whether it waits in the queue, and how often it was processed.
#[derive(Clone, Copy)]
struct Slot {
    tet: TetId,
    corners: [u32; 4],
    beyond: [u32; 4],
    times: u32,
    nfaces: u8,
    walls: u8,
    sides: u8,
    out: u8,
    feeders: u8,
    filled: u8,
    pending: bool,
}

/// Reusable workspace of the cone flood: the pencils; per tet of the first sweep a slot, in the order the sweep took
/// them, and its cones (`slots` per tet); the queue of the second sweep and the order the tets got their first cone
/// in.
#[derive(Default)]
pub(crate) struct ConeWork {
    pencils: Pencils,
    cones: Option<Cones>,
    slots: usize,
    /// The swept tets, a sparse set: `index[t]` is t's slot if that slot holds t (`index` keeps stale entries of other
    /// floods and is never cleared).
    index: Vec<u32>,
    swept: Vec<Slot>,
    kept: Vec<Cone>,
    ready: VecDeque<u32>,
    cursor: usize,
    pub(crate) order: Vec<TetId>,
    stats: ConeStats,
    clips: Vec<Cone>,
}

impl ConeWork {
    /// Starts a flood; false if it has no pencils (an eye below the grid, an unusable frustum).
    pub(crate) fn begin(&mut self, mesh: &Mesh, frustum: &Frustum, e: Pos, cones: Cones) -> bool {
        self.stats = ConeStats::default();
        self.cones = Some(cones);
        self.slots = cones.slots();
        if self.index.len() < mesh.tets.len() {
            self.index.resize(mesh.tets.len(), 0);
        }
        self.swept.clear();
        self.kept.clear();
        self.ready.clear();
        self.cursor = 0;
        self.order.clear();
        self.pencils.begin(mesh, frustum, e, cones.axes as usize)
    }

    /// The slot of tet t if the first sweep took it.
    #[inline]
    fn slot(&self, t: TetId) -> Option<usize> {
        let a = self.index[t as usize] as usize;
        (self.swept.get(a).is_some_and(|s| s.tet == t)).then_some(a)
    }

    /// Takes tet t into the first sweep, with no cone; its slot.
    pub(crate) fn sweep(&mut self, mesh: &Mesh, t: TetId) -> usize {
        if let Some(a) = self.slot(t) {
            return a;
        }
        let a = self.swept.len();
        self.index[t as usize] = a as u32;
        let r = mesh.tet(t);
        self.swept.push(Slot {
            tet: t,
            corners: r.vertices().map(|v| self.pencils.place_of(mesh, v)),
            beyond: [NONE; 4],
            times: 0,
            nfaces: (0..4).fold(0, |acc, i| acc | (r.nface(i) as u8) << (2 * i)),
            walls: (0..4).fold(0, |acc, i| acc | (opaque(r.mark(i)).is_some() as u8) << i),
            sides: SIDE_UNKNOWN,
            out: 0,
            feeders: 0,
            filled: 0,
            pending: false,
        });
        self.kept.extend(std::iter::repeat_n(Cone::EMPTY, self.slots));
        a
    }

    /// Takes a tet of the eye's star with the frustum's cone clipped by its face i, opposite the eye; false (and the
    /// tet not taken) if that is empty.
    pub(crate) fn start(&mut self, mesh: &Mesh, t: TetId, i: usize) -> bool {
        let face = mesh.tet(t).face(i).map(|v| self.pencils.place_of(mesh, v));
        let frustum = self.pencils.frustum;
        let Some(cone) = self.pencils.clip(&frustum, face, &mut self.stats.unclipped) else { return false };
        let a = self.sweep(mesh, t);
        self.offer(a, cone, START);
        true
    }

    /// Takes a tet with the frustum's cone whole: a tet that holds the eye without the eye being its vertex, or a tet at
    /// a gate of a cell that is given no cone (docs/mimari/sahne-hucreleri.md "6.4"; the cone outside the tet is not
    /// known there).
    pub(crate) fn start_whole(&mut self, mesh: &Mesh, t: TetId) {
        let frustum = self.pencils.frustum;
        self.start_with(mesh, t, frustum);
    }

    /// Takes a tet with a cone handed over to it: a tet at a gate of a cell, given the hull of the cones of the tets of
    /// the cells before it that it meets on the membrane (T1.9c; docs/mimari/sahne-hucreleri.md "6.4"). The cone is
    /// one of the same view: every cell's flood has the same eye and frustum, hence the same pencils.
    pub(crate) fn start_with(&mut self, mesh: &Mesh, t: TetId, cone: Cone) {
        let a = self.sweep(mesh, t);
        self.offer(a, cone, START);
    }

    /// The hull of the cones tet t holds at the end of the flood; None if it holds none (not taken with a cone).
    pub(crate) fn hull_of(&self, t: TetId) -> Option<Cone> {
        let a = self.slot(t)?;
        let s = &self.swept[a];
        let axes = self.pencils.axes;
        let mut hull: Option<Cone> = None;
        for (k, cone) in self.kept[a * self.slots..(a + 1) * self.slots].iter().enumerate() {
            if s.filled >> k & 1 == 1 {
                match &mut hull {
                    None => hull = Some(*cone),
                    Some(h) => {
                        h.join(cone, axes);
                    }
                }
            }
        }
        hull
    }

    /// The hull of two cones of this flood.
    pub(crate) fn join(&self, a: &mut Cone, b: &Cone) {
        a.join(b, self.pencils.axes);
    }

    /// The cone clipped by the directions to a convex quadrilateral of grid points in one plane (its corners in order,
    /// two of them may coincide): the hull of its clips by the two triangles; None if both are empty (T1.9c, the
    /// rectangle where two tets' boxes meet on a membrane).
    pub(crate) fn clip_to_quad(&mut self, cone: &Cone, quad: [[i64; 3]; 4]) -> Option<Cone> {
        let p = quad.map(|q| self.pencils.project(&q));
        let mut hull: Option<Cone> = None;
        for [i, j, k] in [[0, 1, 2], [0, 2, 3]] {
            let mut out = Cone::EMPTY;
            if self.pencils.clip_projected(cone, [&p[i], &p[j], &p[k]], &mut out, &mut self.stats.unclipped) {
                match &mut hull {
                    None => hull = Some(out),
                    Some(h) => {
                        h.join(&out, self.pencils.axes);
                    }
                }
            }
        }
        hull
    }

    /// The slot of swept tet t (`slot`), for the first sweep.
    #[inline]
    pub(crate) fn swept_slot(&self, t: TetId) -> Option<usize> {
        self.slot(t)
    }

    /// The eye's side of face i of slot a (the sign of `orient3d` of the face as its tet sees it), if the first sweep
    /// found it.
    #[inline]
    pub(crate) fn side(&self, a: usize, i: usize) -> Option<i32> {
        match self.swept[a].sides >> (2 * i) & 3 {
            SIDE_UNKNOWN => None,
            1 => Some(-1),
            2 => Some(0),
            _ => Some(1),
        }
    }

    /// Keeps the eye's side of face i of slot a, whose other side is face j of the tet in slot b if that was swept:
    /// `side` as a's tet sees it. If b is a slot, the face is accounted for both: if `open` (the face is not outside
    /// the frustum) a cone may leave a through it unless the eye is strictly beyond, and b unless the eye is strictly
    /// on a's side; the tet with the eye strictly on its side feeds the other.
    pub(crate) fn face(&mut self, a: usize, i: usize, b: Option<usize>, j: usize, side: i32, open: impl FnOnce() -> bool) {
        self.swept[a].sides |= side_bits(side) << (2 * i);
        let Some(b) = b else { return };
        self.swept[b].sides |= side_bits(-side) << (2 * j);
        if !open() {
            return;
        }
        self.swept[a].beyond[i] = b as u32;
        self.swept[b].beyond[j] = a as u32;
        if side <= 0 {
            self.swept[a].out |= 1 << i;
        }
        if side >= 0 {
            self.swept[b].out |= 1 << j;
        }
        if side < 0 {
            self.swept[a].out |= 16 << i;
            self.swept[b].feeders += 1;
        } else if side > 0 {
            self.swept[b].out |= 16 << j;
            self.swept[a].feeders += 1;
        }
    }

    /// Starts the second sweep: the swept tets that no one feeds wait, in the order they were swept.
    pub(crate) fn ready_up(&mut self) {
        self.stats.swept = self.swept.len() as u32;
        for (a, s) in self.swept.iter_mut().enumerate() {
            if s.feeders == 0 {
                s.pending = true;
                self.ready.push_back(a as u32);
            }
        }
    }

    /// The slot of the next tet of the second sweep, if any: a tet whose feeders were all processed or whose cones
    /// grew after it was processed; when none waits, the first swept tet not processed yet (a cycle of feeding tets).
    pub(crate) fn next(&mut self) -> Option<usize> {
        let a = match self.ready.pop_front() {
            Some(a) => a as usize,
            None => {
                while self.cursor < self.swept.len() && self.swept[self.cursor].times > 0 {
                    self.cursor += 1;
                }
                if self.cursor == self.swept.len() {
                    return None;
                }
                self.stats.forced += 1;
                self.cursor
            }
        };
        let s = &mut self.swept[a];
        s.pending = false;
        s.times += 1;
        if s.filled != 0 {
            self.stats.processed += 1;
        }
        if s.times == 2 {
            self.stats.again += 1;
        }
        Some(a)
    }

    /// The tet of slot a.
    #[inline]
    pub(crate) fn tet(&self, a: usize) -> TetId {
        self.swept[a].tet
    }

    /// True if slot a is being processed for the first time.
    #[inline]
    pub(crate) fn first_time(&self, a: usize) -> bool {
        self.swept[a].times == 1
    }

    /// True if slot a has a cone.
    #[inline]
    pub(crate) fn coned(&self, a: usize) -> bool {
        self.swept[a].filled != 0
    }

    /// The marked faces of slot a (bits 0..4).
    #[inline]
    pub(crate) fn walls(&self, a: usize) -> u8 {
        self.swept[a].walls
    }

    /// The faces a cone may leave slot a through (bits 0..4).
    #[inline]
    pub(crate) fn exits(&self, a: usize) -> u8 {
        self.swept[a].out & 15
    }

    /// Queues slot b if it is not waiting.
    #[inline]
    fn wait(&mut self, b: usize) {
        if !self.swept[b].pending {
            self.swept[b].pending = true;
            self.ready.push_back(b as u32);
        }
    }

    /// The first processing of slot a: every tet it feeds has a feeder less, and waits once it has none.
    pub(crate) fn release(&mut self, a: usize) {
        let Slot { out, beyond, .. } = self.swept[a];
        for (i, &b) in beyond.iter().enumerate() {
            if out >> (4 + i) & 1 == 0 {
                continue;
            }
            let b = b as usize;
            let s = &mut self.swept[b];
            s.feeders -= 1;
            if s.feeders == 0 && s.times == 0 {
                self.wait(b);
            }
        }
    }

    /// The places of the projections of the vertices of face i of slot a.
    #[inline]
    fn face_places(&self, a: usize, i: usize) -> [u32; 3] {
        let corners = &self.swept[a].corners;
        FACE_VERTICES[i].map(|k| corners[k])
    }

    /// The clips of slot a's cones by its face i, in `clips`; for `Keep::Face` their hull alone.
    fn clips_of(&mut self, a: usize, i: usize) {
        self.clips.clear();
        let face = self.face_places(a, i);
        let axes = self.pencils.axes;
        let face_hull = self.cones.is_some_and(|c| c.keep == Keep::Face);
        let filled = self.swept[a].filled;
        for s in 0..self.slots {
            if filled >> s & 1 == 0 {
                continue;
            }
            if let Some(c) = self.pencils.clip(&self.kept[a * self.slots + s], face, &mut self.stats.unclipped) {
                match self.clips.first_mut() {
                    Some(hull) if face_hull => {
                        hull.join(&c, axes);
                    }
                    _ => self.clips.push(c),
                }
            }
        }
    }

    /// True if a cone of slot a meets the directions to its face i.
    pub(crate) fn meets(&mut self, a: usize, i: usize) -> bool {
        if self.slots == 1 {
            let face = self.face_places(a, i);
            let mut c = Cone::EMPTY;
            return self.pencils.clip_into(&self.kept[a], face, &mut c, &mut self.stats.unclipped);
        }
        self.clips_of(a, i);
        !self.clips.is_empty()
    }

    /// Passes slot a's cones through its face i into the slot beyond. A tet whose cones grow after it was processed
    /// waits to be processed again.
    pub(crate) fn pass(&mut self, a: usize, i: usize) {
        let b = self.swept[a].beyond[i] as usize;
        let at = (self.swept[a].nfaces >> (2 * i) & 3) as usize;
        let grew = if self.slots == 1 {
            // One cone per tet: clipped into a cone on the stack and joined from there.
            let face = self.face_places(a, i);
            let mut c = Cone::EMPTY;
            if !self.pencils.clip_into(&self.kept[a], face, &mut c, &mut self.stats.unclipped) {
                return;
            }
            let axes = self.pencils.axes;
            if self.swept[b].filled == 0 {
                self.kept[b] = c;
                self.swept[b].filled = 1;
                self.order.push(self.swept[b].tet);
                true
            } else {
                self.kept[b].join(&c, axes)
            }
        } else {
            self.clips_of(a, i);
            let mut grew = false;
            for k in 0..self.clips.len() {
                let c = self.clips[k];
                grew |= self.offer(b, c, at);
            }
            grew
        };
        if grew && self.swept[b].times > 0 {
            self.wait(b);
        }
    }

    /// Offers a cone to slot i, whose tet is reached through its face `at` (`START` at the start). True if its cones
    /// grew.
    fn offer(&mut self, i: usize, cone: Cone, at: usize) -> bool {
        let axes = self.pencils.axes;
        let slots = self.slots;
        let kept = &mut self.kept[i * slots..(i + 1) * slots];
        let filled = &mut self.swept[i].filled;
        let first = *filled == 0;
        let grew = match self.cones.expect("a cone flood began").keep {
            Keep::Tet => put(kept, filled, 0, &cone, axes),
            Keep::Face => put(kept, filled, at, &cone, axes),
            Keep::Most(_) => {
                if (0..slots).any(|s| *filled >> s & 1 == 1 && kept[s].holds(&cone, axes)) {
                    false
                } else {
                    drop_held(kept, filled, &cone, axes, usize::MAX);
                    match (0..slots).find(|&s| *filled >> s & 1 == 0) {
                        Some(s) => {
                            kept[s] = cone;
                            *filled |= 1 << s;
                        }
                        None => {
                            let s = (0..slots).min_by_key(|&s| kept[s].moved(&cone, axes)).expect("a slot");
                            kept[s].join(&cone, axes);
                            let joined = kept[s];
                            drop_held(kept, filled, &joined, axes, s);
                        }
                    }
                    true
                }
            }
        };
        if first && grew {
            self.order.push(self.swept[i].tet);
        }
        grew
    }

    /// The marked faces of the tets with a cone.
    pub(crate) fn coned_walls(&self) -> u32 {
        self.swept.iter().filter(|s| s.filled != 0).map(|s| s.walls.count_ones()).sum()
    }

    /// The sizes of the flood, with the cones kept.
    pub(crate) fn stats(&self) -> ConeStats {
        ConeStats { cones: self.swept.iter().map(|s| s.filled.count_ones()).sum(), ..self.stats }
    }
}

/// Puts a cone into a slot: it fills an empty slot or grows the slot's cone to their hull. True if the slot changed.
fn put(kept: &mut [Cone], filled: &mut u8, s: usize, cone: &Cone, axes: usize) -> bool {
    if *filled >> s & 1 == 0 {
        kept[s] = *cone;
        *filled |= 1 << s;
        true
    } else {
        kept[s].join(cone, axes)
    }
}

/// Empties the filled slots (but `keep`) whose cones `cone` holds.
fn drop_held(kept: &[Cone], filled: &mut u8, cone: &Cone, axes: usize, keep: usize) {
    for (s, k) in kept.iter().enumerate() {
        if s != keep && *filled >> s & 1 == 1 && cone.holds(k, axes) {
            *filled &= !(1 << s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    /// The directions of a 2D cone of generators sampled by positive combinations.
    fn in_cone(w: &[P2; 3], r: P2) -> bool {
        // r = a w_i + b w_j with a, b ≥ 0 for some pair, or along one (exact rationals by Cramer's rule).
        let along = w.iter().any(|&p| p != (0, 0) && cross2(p, r) == 0 && (p.0 as i128 * r.0 as i128 + p.1 as i128 * r.1 as i128) > 0);
        along
            || [(0, 1), (0, 2), (1, 2)].iter().any(|&(i, j)| {
                let d = cross2(w[i], w[j]);
                d != 0 && {
                    let (a, b) = (cross2(r, w[j]), cross2(w[i], r));
                    a.signum() * d.signum() >= 0 && b.signum() * d.signum() >= 0
                }
            })
    }

    #[test]
    fn an_axis_is_clipped_to_the_extremes_of_the_face_within_it() {
        // Random generators and intervals against a sampled answer: every sampled direction of the face's cone within
        // [lo, hi] lies in the clip, and the clip's ends are such directions.
        let mut rng = Rng::new(5);
        let (mut met, mut missed) = (0, 0);
        for _ in 0..20_000 {
            let mut v = || (rng.range(-8, 8), rng.range(-8, 8));
            let (a, b) = (v(), v());
            let (a, b) = ((a.0.abs() + 1, a.1), (b.0.abs() + 1, b.1));
            let (lo, hi) = if le(a, b) { (a, b) } else { (b, a) };
            let w = [v(), v(), v()];
            let clip = clip_axis(lo, hi, w);
            // Samples: integer directions with x in 1..=16.
            for x in 1..=16 {
                for y in -40..=40 {
                    let r = (x, y);
                    if le(lo, r) && le(r, hi) && in_cone(&w, r) {
                        let [p, q] = clip.unwrap_or_else(|| panic!("{lo:?} {hi:?} {w:?}: {r:?} is in both but the clip is empty"));
                        assert!(le(p, r) && le(r, q), "{lo:?} {hi:?} {w:?}: {r:?} outside the clip [{p:?}, {q:?}]");
                    }
                }
            }
            if let Some([p, q]) = clip {
                assert!(le(lo, p) && le(p, q) && le(q, hi), "{lo:?} {hi:?} {w:?}: [{p:?}, {q:?}]");
                for r in [p, q] {
                    assert!(in_cone(&w, r), "{lo:?} {hi:?} {w:?}: the end {r:?} is not in the face's cone");
                }
                met += 1;
            } else {
                missed += 1;
            }
        }
        assert!(met > 2000 && missed > 2000, "{met} met, {missed} missed");
    }
}
