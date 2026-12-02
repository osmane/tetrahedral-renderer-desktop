//! Mesh-free oracles shared by the visibility, camera and motion tests (docs/mimari/gorunurluk.md "5. Doğrulama",
//! docs/mimari/gorunen-yuzeyler.md "8. Doğrulama"): the sight rule of K26 for convex objects with disjoint insides
//! (touching ones too, K34) by exact clipping against facet planes, and exact ray casting from an eye against every glb
//! triangle.

use std::collections::BTreeSet;

use tetra::grid::Point;
use tetra::mesh::{Mesh, VertexId, VertexKind};
use tetra::predicates::deep::Pos;
use tetra::predicates::{I256, triangle_normal};
use tetra::recover::Placement;
use tetra::rng::Rng;
use tetra::surface::Surface;
use tetra::visibility::{Frustum, PartView};

/// A fraction num / den with den > 0.
pub type Fraction = (i128, i128);

/// A convex object as the planes of its facets: normal . p - offset < 0 inside.
pub struct Convex {
    planes: Vec<([i128; 3], i128)>,
}

impl Convex {
    pub fn of(mesh: &Mesh, placement: &Placement, surface: &Surface) -> Self {
        debug_assert_eq!(placement.facets.len(), surface.facets.len());
        // A shared facet's plane is its first owner's: an owner facing the other way has it negated.
        let plane = |f: u32| {
            let x = &mesh.facets[f as usize];
            let same = x.owners.iter().find(|&&(o, _)| o == placement.object).is_none_or(|&(_, same)| same);
            if same { (x.normal, x.offset) } else { (x.normal.map(|c| -c), -x.offset) }
        };
        Self { planes: placement.facets.iter().map(|&f| plane(f)).collect() }
    }

    pub fn values<'a>(&'a self, p: &'a Point) -> impl Iterator<Item = i128> + 'a {
        self.planes.iter().map(move |(n, d)| (0..3).map(|k| n[k] * p[k] as i128).sum::<i128>() - d)
    }

    pub fn inside(&self, p: &Point) -> bool {
        self.values(p).all(|v| v < 0)
    }

    /// Is p in the closed object?
    pub fn holds(&self, p: &Point) -> bool {
        self.values(p).all(|v| v <= 0)
    }

    /// The open parameter interval (t0, t1) of the segment ab whose points are strictly inside: the t in (0, 1) where
    /// every plane value sa + t (sb - sa) is negative. None if it is empty.
    pub fn interior(&self, a: &Point, b: &Point) -> Option<(Fraction, Fraction)> {
        negative_part(self.values(a).zip(self.values(b)))
    }

    /// Does the open segment ab run through the inside of a face this object shares with `other` (K34)? Then a plane of
    /// each holds the segment, the two opposite, and on some part of it every other plane of the two is negative. Such a
    /// point has the insides of both objects all around it: it is in no region's closure but theirs.
    pub fn through_contact(&self, other: &Convex, a: &Point, b: &Point) -> bool {
        let value = |(n, d): &([i128; 3], i128), p: &Point| (0..3).map(|k| n[k] * p[k] as i128).sum::<i128>() - d;
        let holding = |c: &Convex| -> Vec<([i128; 3], i128)> { c.planes.iter().filter(|q| value(q, a) == 0 && value(q, b) == 0).copied().collect() };
        let theirs = holding(other);
        for mine in holding(self) {
            let opposite = (mine.0.map(|x| -x), -mine.1);
            if !theirs.contains(&opposite) {
                continue;
            }
            let rest = self.planes.iter().filter(|q| **q != mine).chain(other.planes.iter().filter(|q| **q != opposite));
            if negative_part(rest.map(|q| (value(q, a), value(q, b)))).is_some() {
                return true;
            }
        }
        false
    }
}

/// The open parameter interval (t0, t1) in (0, 1) where every plane value sa + t (sb - sa), given at the ends as
/// (sa, sb), is negative. None if it is empty.
fn negative_part(values: impl Iterator<Item = (i128, i128)>) -> Option<(Fraction, Fraction)> {
    let (mut lo, mut hi) = ((0i128, 1i128), (1i128, 1i128));
    let less = |x: Fraction, y: Fraction| (I256::mul_i128(x.0, y.1) - I256::mul_i128(y.0, x.1)).signum() < 0;
    for (sa, sb) in values {
        match (sa < 0, sb < 0) {
            (true, true) => {}
            (false, false) => return None,
            // Inside at a, leaving at t = -sa / (sb - sa).
            (true, false) => {
                let t = (-sa, sb - sa);
                if less(t, hi) {
                    hi = t;
                }
            }
            // Entering at t = sa / (sa - sb).
            (false, true) => {
                let t = (sa, sa - sb);
                if less(lo, t) {
                    lo = t;
                }
            }
        }
    }
    less(lo, hi).then_some((lo, hi))
}

/// The rule of K26 for convex objects with disjoint insides, without the mesh (K34): the sight is clear iff the
/// closure of one region holds it. That is a closed object holding both ends, or the outside: the sight meets no
/// object's open inside and runs through no face two objects share (in the plane of a contact, a sight from one
/// object's facet along the shared facet to the other's facet is cut). Without contacts this is: it crosses no surface.
pub fn oracle(objects: &[Convex], a: &Point, b: &Point) -> bool {
    if objects.iter().any(|c| c.holds(a) && c.holds(b)) {
        return true;
    }
    objects.iter().all(|c| c.interior(a, b).is_none())
        && !objects.iter().enumerate().any(|(i, x)| objects[i + 1..].iter().any(|y| x.through_contact(y, a, b)))
}

/// Random pairs: half over all vertices, half over the vertices on or inside objects (where the rule decides).
pub fn pairs(mesh: &Mesh, objects: &[Convex], count: usize, seed: u64) -> Vec<(VertexId, VertexId)> {
    let all: Vec<VertexId> = (0..mesh.vertices.len() as VertexId).collect();
    let near: Vec<VertexId> = all
        .iter()
        .copied()
        .filter(|&v| {
            let r = &mesh.vertices[v as usize];
            !r.is_cube_corner() && (r.flags() >> 1 & 3 != VertexKind::VolumeSteiner as i32 || objects.iter().any(|c| c.inside(mesh.position(v))))
        })
        .collect();
    let mut rng = Rng::new(seed);
    let mut pick = |pool: &[VertexId]| pool[rng.below(pool.len() as u64) as usize];
    (0..count)
        .map(|k| if k % 2 == 0 { (pick(&all), pick(&all)) } else { (pick(&near), pick(&near)) })
        .filter(|(a, b)| a != b)
        .collect()
}

pub type V3 = [i128; 3];

pub fn sub(p: &Point, e: &Point) -> V3 {
    [0, 1, 2].map(|k| (p[k] - e[k]) as i128)
}

pub fn cross(a: &V3, b: &V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn dot(a: &V3, b: &V3) -> i128 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// A glb triangle seen from the eye e: with A, B, C its corners relative to e, the ray e + t d (t > 0) meets the
/// triangle iff d . (A x B), d . (B x C) and d . (C x A) all have the sign of det = A . (B x C) or are zero (zero: on
/// an edge or a corner). Then t = det / (d . n) with n the outward normal, and det > 0 means e is on the inner side.
pub struct Tri {
    ab: V3,
    bc: V3,
    ca: V3,
    det: i128,
    facet: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ray {
    /// The first triangle hit is visible, from either side (K26): its mesh facet.
    Hit(u32),
    /// Nothing is hit in this direction.
    Nothing,
    /// The direction lies on a boundary (an edge, a corner, a plane through the eye): not counted.
    Boundary,
}

/// Exact ray casting from one eye against every triangle of every surface; the mesh is not used.
pub struct RayCaster {
    tris: Vec<Tri>,
    /// Normals of the triangles whose plane holds the eye: a direction in such a plane is a boundary direction.
    planes_through_eye: Vec<V3>,
}

impl RayCaster {
    pub fn new(e: &Point, surfaces: &[Surface], placements: &[Placement]) -> Self {
        let mut caster = Self { tris: Vec::new(), planes_through_eye: Vec::new() };
        for (s, p) in surfaces.iter().zip(placements) {
            for (k, t) in s.triangles.iter().enumerate() {
                let [a, b, c] = t.map(|v| s.vertices[v as usize]);
                let (ra, rb, rc) = (sub(&a, e), sub(&b, e), sub(&c, e));
                let det = dot(&ra, &cross(&rb, &rc));
                if det == 0 {
                    caster.planes_through_eye.push(triangle_normal(&a, &b, &c));
                    continue;
                }
                caster.tris.push(Tri { ab: cross(&ra, &rb), bc: cross(&rb, &rc), ca: cross(&rc, &ra), det, facet: p.facets[s.facet_of[k] as usize] });
            }
        }
        caster
    }

    pub fn cast(&self, d: &[i64; 3]) -> Ray {
        let d = d.map(|x| x as i128);
        if self.planes_through_eye.iter().any(|n| dot(n, &d) == 0) {
            return Ray::Boundary;
        }
        // The first hit as t = num / den (both positive), the triangle, and whether it is an edge or corner hit.
        let mut best: Option<(i128, i128, usize, bool)> = None;
        let mut tie = false;
        for (k, t) in self.tris.iter().enumerate() {
            let sign = t.det.signum();
            let s = [dot(&d, &t.ab), dot(&d, &t.bc), dot(&d, &t.ca)];
            if s.iter().any(|x| x.signum() == -sign) {
                continue;
            }
            let (num, den) = (t.det.abs(), (s[0] + s[1] + s[2]).abs());
            let closer = match best {
                None => -1,
                Some((bn, bd, _, _)) => (I256::mul_i128(num, bd) - I256::mul_i128(bn, den)).signum(),
            };
            if closer < 0 {
                best = Some((num, den, k, s.contains(&0)));
                tie = false;
            } else if closer == 0 {
                // A triangle several representations hold (a shared facet, docs/mimari/kesin-temas.md "5.") is one hit.
                let (_, _, j, edge) = best.unwrap();
                if self.tris[j].facet != t.facet || edge != s.contains(&0) {
                    tie = true;
                }
            }
        }
        match best {
            None => Ray::Nothing,
            Some((_, _, _, true)) => Ray::Boundary,
            Some(_) if tie => Ray::Boundary,
            Some((_, _, k, false)) => Ray::Hit(self.tris[k].facet),
        }
    }
}

/// `RayCaster` from an eye below the grid: the eye is c / 2^k, every vector from it is taken times 2^k and the same
/// tests run in the oracle's big integers (`common::big`).
pub struct DeepCaster {
    /// Per triangle: A x B, B x C, C x A and A . (B x C) for the corners from the eye, and its mesh facet.
    tris: Vec<([super::big::BigV; 3], super::big::Big, u32)>,
    planes_through_eye: Vec<V3>,
}

impl DeepCaster {
    pub fn new(e: Pos, surfaces: &[Surface], placements: &[Placement]) -> Self {
        use super::big::{cross, dot, scaled};
        let k = e.exponent();
        let eye = scaled(e, k);
        let from_eye = |p: &Point| {
            let p = scaled(Pos::Grid(p), k);
            [0, 1, 2].map(|i| p[i].sub(&eye[i]))
        };
        let mut caster = Self { tris: Vec::new(), planes_through_eye: Vec::new() };
        for (s, p) in surfaces.iter().zip(placements) {
            for (j, t) in s.triangles.iter().enumerate() {
                let [a, b, c] = t.map(|v| s.vertices[v as usize]);
                let (ra, rb, rc) = (from_eye(&a), from_eye(&b), from_eye(&c));
                let det = dot(&ra, &cross(&rb, &rc));
                if det.sign() == 0 {
                    caster.planes_through_eye.push(triangle_normal(&a, &b, &c));
                    continue;
                }
                caster.tris.push(([cross(&ra, &rb), cross(&rb, &rc), cross(&rc, &ra)], det, p.facets[s.facet_of[j] as usize]));
            }
        }
        caster
    }

    pub fn cast(&self, d: &[i64; 3]) -> Ray {
        use super::big::{Big, bigv, dot as big_dot};
        let wide = d.map(|x| x as i128);
        if self.planes_through_eye.iter().any(|n| dot(n, &wide) == 0) {
            return Ray::Boundary;
        }
        let d = bigv(&wide);
        let abs = |x: &Big| if x.sign() < 0 { x.negated() } else { x.clone() };
        let mut best: Option<(Big, Big, usize, bool)> = None;
        let mut tie = false;
        for (j, (edges, det, facet)) in self.tris.iter().enumerate() {
            let s = [big_dot(&d, &edges[0]), big_dot(&d, &edges[1]), big_dot(&d, &edges[2])];
            if s.iter().any(|x| x.sign() == -det.sign()) {
                continue;
            }
            let (num, den) = (abs(det), abs(&s[0].add(&s[1]).add(&s[2])));
            let on_edge = s.iter().any(|x| x.sign() == 0);
            let closer = match &best {
                None => -1,
                Some((bn, bd, _, _)) => num.mul(bd).sub(&bn.mul(&den)).sign(),
            };
            if closer < 0 {
                best = Some((num, den, j, on_edge));
                tie = false;
            } else if closer == 0 {
                let (_, _, i, edge) = best.as_ref().unwrap();
                if self.tris[*i].2 != *facet || *edge != on_edge {
                    tie = true;
                }
            }
        }
        match best {
            None => Ray::Nothing,
            Some((_, _, _, true)) => Ray::Boundary,
            Some(_) if tie => Ray::Boundary,
            Some((_, _, j, false)) => Ray::Hit(self.tris[j].2),
        }
    }
}

/// Ray casting from an eye at a position: the grid's caster, or the deep one for an eye below the grid.
pub enum Caster {
    Grid(RayCaster),
    Deep(DeepCaster),
}

impl Caster {
    pub fn at(e: Pos, surfaces: &[Surface], placements: &[Placement]) -> Self {
        match e {
            Pos::Grid(p) => Caster::Grid(RayCaster::new(p, surfaces, placements)),
            deep => Caster::Deep(DeepCaster::new(deep, surfaces, placements)),
        }
    }

    pub fn cast(&self, d: &[i64; 3]) -> Ray {
        match self {
            Caster::Grid(c) => c.cast(d),
            Caster::Deep(c) => c.cast(d),
        }
    }
}

/// `count` random small integer directions strictly inside the frustum: the box of the corners scaled to about 2^12,
/// sampled and kept when inside.
pub fn directions(frustum: &Frustum, count: usize, rng: &mut Rng) -> Vec<[i64; 3]> {
    let c = frustum.corners();
    let lo = [0, 1, 2].map(|k| c.iter().map(|c| c[k] >> 8).min().unwrap());
    let hi = [0, 1, 2].map(|k| c.iter().map(|c| c[k] >> 8).max().unwrap());
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let d = [0, 1, 2].map(|k| rng.range(lo[k], hi[k]));
        if frustum.contains(&d) {
            out.push(d);
        }
    }
    out
}

pub fn seen_in(view: &PartView, d: &[i64; 3]) -> Option<BTreeSet<u32>> {
    let d = d.map(|x| x as i128);
    let mut seen = BTreeSet::new();
    for c in view.cells() {
        let signs: Vec<(i32, i32)> = c.planes.iter().map(|(q, s)| (q.dot_sign_grid(&d), *s)).collect();
        let closed = signs.iter().all(|&(x, s)| x == s || x == 0);
        if closed && signs.iter().any(|&(x, _)| x == 0) {
            return None;
        }
        if closed && c.visible {
            seen.insert(c.facet);
        }
    }
    Some(seen)
}
