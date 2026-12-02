//! The sight rule of K26 on the representations of crossing objects (T5.2c; docs/mimari/ic-ice-gecme.md "8.",
//! docs/mimari/gorunurluk.md "2."), independent of the mesh and of the walk. Near a point on several surfaces that
//! cross transversally every combination of their sides is a region, so the rule "the open pieces share a region"
//! splits by object: the open segment ab is cut iff for some object it has points strictly inside and points strictly
//! outside that object's representation (a closed surface). Running along a face or an edge, touching a surface and
//! staying on one side, and an end on a surface do not cut. Touching objects (K34) are not decided here; their oracle
//! is the convex one (`common::oracle`).
//!
//! Exact. Fast path: a segment that crosses the open inside of a triangle with strict signs is cut; one that meets no
//! triangle's closure in its open part is clear of that surface. Otherwise (through an edge or a vertex, or in a
//! triangle's plane) the breakpoints where the segment meets the surface are found as fractions, every open piece
//! between two of them that does not run along a face is sampled at a rational point, and the point's side is found by
//! exact ray parity in big integers (along an axis, or an oblique direction when every axis ray meets an edge).

use std::cmp::Ordering;

use tetra::grid::Point;
use tetra::predicates::deep::{self, Pos};
use tetra::predicates::{I256, orient3d, orient3d_det};
use tetra::surface::Surface;

use super::big::{Big, BigV, bigv, cross, dot};

/// A fraction num / den with den > 0, of the segment's parameter t (a at 0, b at 1).
type Frac = (i128, i128);

fn frac(num: i128, den: i128) -> Frac {
    if den < 0 { (-num, -den) } else { (num, den) }
}

fn frac_cmp(x: &Frac, y: &Frac) -> Ordering {
    (I256::mul_i128(x.0, y.1) - I256::mul_i128(y.0, x.1)).signum().cmp(&0)
}

/// A surface with the boxes of its triangles.
struct Shell<'a> {
    surface: &'a Surface,
    boxes: Vec<(Point, Point)>,
}

/// What the fast path finds for one surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fast {
    Cut,
    Clear,
    Degenerate,
}

/// The oracle over the representations of a scene; counts the pairs that took the exact path.
pub struct SurfaceSight<'a> {
    shells: Vec<Shell<'a>>,
    pub slow: u32,
}

impl<'a> SurfaceSight<'a> {
    pub fn new(surfaces: &[&'a Surface]) -> Self {
        let shells = surfaces
            .iter()
            .map(|&surface| {
                let boxes = surface
                    .triangles
                    .iter()
                    .map(|t| {
                        let p = t.map(|k| surface.vertices[k as usize]);
                        ([0, 1, 2].map(|k| p.iter().map(|x| x[k]).min().unwrap()), [0, 1, 2].map(|k| p.iter().map(|x| x[k]).max().unwrap()))
                    })
                    .collect();
                Shell { surface, boxes }
            })
            .collect();
        Self { shells, slow: 0 }
    }

    /// Whether a sees b (the rule is symmetric).
    pub fn visible(&mut self, a: &Point, b: &Point) -> bool {
        if a == b {
            return true;
        }
        let fast: Vec<Fast> = self.shells.iter().map(|s| s.fast(a, b)).collect();
        if fast.contains(&Fast::Cut) {
            return false;
        }
        let mut visible = true;
        for (s, f) in self.shells.iter().zip(fast) {
            if f == Fast::Degenerate {
                self.slow += 1;
                if s.slow(a, b) {
                    visible = false;
                    break;
                }
            }
        }
        visible
    }
}

impl SurfaceSight<'_> {
    /// `visible` for positions, an end below the grid among them (a Steiner point of the deep rung): the fast path
    /// alone, by the predicates on positions. None where it does not decide (the segment runs through an edge or a
    /// vertex of a surface, or in a triangle's plane): the exact path takes grid points only.
    pub fn visible_at(&mut self, a: Pos, b: Pos) -> Option<bool> {
        if let (Pos::Grid(a), Pos::Grid(b)) = (a, b) {
            return Some(self.visible(a, b));
        }
        let (pa, pb) = (a.near(), b.near());
        let (lo, hi) = ([0, 1, 2].map(|k| pa[k].min(pb[k])), [0, 1, 2].map(|k| pa[k].max(pb[k]) + 1));
        let mut degenerate = false;
        for shell in &self.shells {
            let s = shell.surface;
            for (t, (l, h)) in s.triangles.iter().zip(&shell.boxes) {
                if (0..3).any(|k| l[k] > hi[k] || lo[k] > h[k]) {
                    continue;
                }
                let [p, q, r] = t.map(|v| s.vertices[v as usize]);
                let (sa, sb) = (deep::orient3d(&p, &q, &r, a), deep::orient3d(&p, &q, &r, b));
                if sa == 0 && sb == 0 {
                    degenerate = true;
                    continue;
                }
                if sa == sb || sa == 0 || sb == 0 {
                    continue;
                }
                let e = [deep::orient3d(a, b, &p, &q), deep::orient3d(a, b, &q, &r), deep::orient3d(a, b, &r, &p)];
                if e.iter().all(|&s| s > 0) || e.iter().all(|&s| s < 0) {
                    return Some(false);
                }
                if e.iter().all(|&s| s >= 0) || e.iter().all(|&s| s <= 0) {
                    degenerate = true;
                }
            }
        }
        (!degenerate).then_some(true)
    }
}

impl Shell<'_> {
    /// The triangles whose box meets the segment's box.
    fn near(&self, a: &Point, b: &Point) -> impl Iterator<Item = [Point; 3]> + '_ {
        let lo = [0, 1, 2].map(|k| a[k].min(b[k]));
        let hi = [0, 1, 2].map(|k| a[k].max(b[k]));
        let s = self.surface;
        s.triangles
            .iter()
            .zip(&self.boxes)
            .filter(move |(_, (l, h))| (0..3).all(|k| l[k] <= hi[k] && lo[k] <= h[k]))
            .map(move |(t, _)| t.map(|v| s.vertices[v as usize]))
    }

    fn fast(&self, a: &Point, b: &Point) -> Fast {
        let mut degenerate = false;
        for [p, q, r] in self.near(a, b) {
            let (sa, sb) = (orient3d(&p, &q, &r, a), orient3d(&p, &q, &r, b));
            if sa == 0 && sb == 0 {
                degenerate = true;
                continue;
            }
            // Same side, or one end in the plane: the open segment does not meet the triangle.
            if sa == sb || sa == 0 || sb == 0 {
                continue;
            }
            let e = [orient3d(a, b, &p, &q), orient3d(a, b, &q, &r), orient3d(a, b, &r, &p)];
            if e.iter().all(|&s| s > 0) || e.iter().all(|&s| s < 0) {
                return Fast::Cut;
            }
            if e.iter().all(|&s| s >= 0) || e.iter().all(|&s| s <= 0) {
                degenerate = true;
            }
        }
        if degenerate { Fast::Degenerate } else { Fast::Clear }
    }

    /// The exact path: whether the open segment has points strictly inside and strictly outside the surface.
    fn slow(&self, a: &Point, b: &Point) -> bool {
        let mut cuts: Vec<Frac> = vec![(0, 1), (1, 1)];
        let mut along: Vec<(Frac, Frac)> = Vec::new();
        for [p, q, r] in self.near(a, b) {
            let (sa, sb) = (orient3d_det(&p, &q, &r, a), orient3d_det(&p, &q, &r, b));
            if sa == 0 && sb == 0 {
                if let Some((lo, hi)) = in_plane(&[p, q, r], a, b) {
                    cuts.extend([lo, hi]);
                    along.push((lo, hi));
                }
                continue;
            }
            if sa.signum() == sb.signum() || sa == 0 || sb == 0 {
                continue;
            }
            let e = [orient3d(a, b, &p, &q), orient3d(a, b, &q, &r), orient3d(a, b, &r, &p)];
            if e.iter().all(|&s| s >= 0) || e.iter().all(|&s| s <= 0) {
                cuts.push(frac(sa, sa - sb));
            }
        }
        cuts.retain(|t| frac_cmp(t, &(0, 1)) != Ordering::Less && frac_cmp(t, &(1, 1)) != Ordering::Greater);
        cuts.sort_by(frac_cmp);
        cuts.dedup_by(|x, y| frac_cmp(x, y) == Ordering::Equal);
        let (mut inside, mut outside) = (false, false);
        for w in cuts.windows(2) {
            let (lo, hi) = (&w[0], &w[1]);
            // A piece along a face is on the surface: no side.
            if along.iter().any(|(l, h)| frac_cmp(l, lo) != Ordering::Greater && frac_cmp(hi, h) != Ordering::Greater) {
                continue;
            }
            let side = [(1, 1), (1, 2), (2, 1), (1, 3), (3, 1)]
                .iter()
                .find_map(|&(x, y)| self.parity(a, b, &between(lo, hi, x, y)))
                .unwrap_or_else(|| panic!("no sample with a clean ray: {a:?} -> {b:?}, piece {lo:?} .. {hi:?} of {cuts:?}"));
            if side {
                inside = true;
            } else {
                outside = true;
            }
            if inside && outside {
                return true;
            }
        }
        false
    }

    /// Exact ray parity of the point a + t (b - a), t = n / d, along an axis whose ray meets no edge or vertex of the
    /// surface's projection: true inside. None if every axis does.
    fn parity(&self, a: &Point, b: &Point, (n, d): &(Big, Big)) -> Option<bool> {
        // The point is w / d with w = a d + (b - a) n.
        let w: [Big; 3] = [0, 1, 2].map(|k| Big::from_i128(a[k] as i128).mul(d).add(&Big::from_i128((b[k] - a[k]) as i128).mul(n)));
        let approx = [0, 1, 2].map(|k| w[k].to_f64() / d.to_f64());
        let s = self.surface;
        'axis: for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut crossings = 0;
            for (t, (lo, hi)) in s.triangles.iter().zip(&self.boxes) {
                // Boxes in f64 with a margin of one grid unit (the approximation errs far less).
                let outside = |k: usize| approx[k] < lo[k] as f64 - 1.0 || approx[k] > hi[k] as f64 + 1.0;
                if outside(u) || outside(v) {
                    continue;
                }
                let x = t.map(|k| s.vertices[k as usize]);
                // The point relative to vertex i, scaled by d.
                let rel = |i: usize, k: usize| w[k].sub(&Big::from_i128(x[i][k] as i128).mul(d));
                let side = |i: usize, j: usize| {
                    let (eu, ev) = ((x[j][u] - x[i][u]) as i128, (x[j][v] - x[i][v]) as i128);
                    Big::from_i128(eu).mul(&rel(i, v)).sub(&Big::from_i128(ev).mul(&rel(i, u))).sign()
                };
                let s3 = [side(0, 1), side(1, 2), side(2, 0)];
                if s3.iter().all(|&x| x > 0) || s3.iter().all(|&x| x < 0) {
                    let e = |i: usize, j: usize| [0, 1, 2].map(|k| (x[j][k] - x[i][k]) as i128);
                    let (e1, e2) = (e(0, 1), e(0, 2));
                    let normal = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                    let f = (0..3).fold(Big::zero(), |acc, k| acc.add(&Big::from_i128(normal[k]).mul(&rel(0, k)))).sign();
                    assert!(f != 0, "a sample on the surface");
                    if f * (normal[axis].signum() as i32) < 0 {
                        crossings += 1;
                    }
                } else if s3.iter().all(|&x| x >= 0) || s3.iter().all(|&x| x <= 0) {
                    continue 'axis;
                }
            }
            return Some(crossings % 2 == 1);
        }
        // Every axis ray runs in a plane of the surface's edges (a sample on a box edge that crosses the other object):
        // oblique rays, as `placed::holders` does.
        OBLIQUE.iter().find_map(|dir| self.oblique_parity(&w, d, dir))
    }

    /// Ray parity of the point w / d along an oblique direction: a triangle (p, q, r) is crossed iff the triple products
    /// of (p - x, q - x, dir), (q - x, r - x, dir) and (r - x, p - x, dir) have one strict sign and its plane is ahead.
    /// None if the ray meets an edge or a vertex, or lies in a triangle's plane.
    fn oblique_parity(&self, w: &[Big; 3], d: &Big, dir: &[i128; 3]) -> Option<bool> {
        let s = self.surface;
        let dv = bigv(dir);
        let mut crossings = 0;
        for t in &s.triangles {
            let x = t.map(|k| s.vertices[k as usize]);
            // Each vertex relative to the point, scaled by d.
            let r: [BigV; 3] = x.map(|q| [0, 1, 2].map(|k| Big::from_i128(q[k] as i128).mul(d).sub(&w[k])));
            let s3 = [0, 1, 2].map(|i| dot(&cross(&r[i], &r[(i + 1) % 3]), &dv).sign());
            if s3.iter().all(|&x| x > 0) || s3.iter().all(|&x| x < 0) {
                let e = |i: usize, j: usize| [0, 1, 2].map(|k| (x[j][k] - x[i][k]) as i128);
                let (e1, e2) = (e(0, 1), e(0, 2));
                let normal = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                let ahead = dot(&bigv(&normal), &r[0]).sign();
                assert!(ahead != 0, "a sample on the surface");
                if ahead == dot(&bigv(&normal), &dv).sign() {
                    crossings += 1;
                }
            } else if s3.iter().all(|&x| x >= 0) || s3.iter().all(|&x| x <= 0) {
                return None;
            }
        }
        Some(crossings % 2 == 1)
    }
}

/// Ray directions with no axis or face diagonal among them (as `placed::holders`).
const OBLIQUE: [[i128; 3]; 4] = [[3, 5, 7], [-5, 7, 11], [7, -11, 13], [11, 13, -17]];

/// The point (x lo + y hi) / (x + y) strictly between two distinct fractions, as a big fraction.
fn between(lo: &Frac, hi: &Frac, x: i128, y: i128) -> (Big, Big) {
    let (ln, ld) = (Big::from_i128(lo.0), Big::from_i128(lo.1));
    let (hn, hd) = (Big::from_i128(hi.0), Big::from_i128(hi.1));
    let n = Big::from_i128(x).mul(&ln).mul(&hd).add(&Big::from_i128(y).mul(&hn).mul(&ld));
    let d = Big::from_i128(x + y).mul(&ld).mul(&hd);
    (n, d)
}

/// The closed parameter interval where the segment, in the plane of triangle t, lies in the triangle's closure: the
/// three edge sides, projected along the dominant axis of the normal, are linear in t and must agree with the normal
/// or be zero. None if it misses the triangle.
fn in_plane(t: &[Point; 3], a: &Point, b: &Point) -> Option<(Frac, Frac)> {
    let d = |p: &Point, q: &Point| [0, 1, 2].map(|k| (q[k] - p[k]) as i128);
    let (e1, e2) = (d(&t[0], &t[1]), d(&t[0], &t[2]));
    let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
    let axis = (0..3).max_by_key(|&k| n[k].unsigned_abs()).unwrap();
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let side = |p: &Point, q: &Point, x: &Point| {
        let (pq, px) = (d(p, q), d(p, x));
        (pq[u] * px[v] - pq[v] * px[u]) * n[axis].signum()
    };
    let (mut lo, mut hi): (Frac, Frac) = ((0, 1), (1, 1));
    for (p, q) in [(&t[0], &t[1]), (&t[1], &t[2]), (&t[2], &t[0])] {
        // side(t) = sa + t (sb - sa) >= 0.
        let (sa, sb) = (side(p, q, a), side(p, q, b));
        match (sa >= 0, sb >= 0) {
            (true, true) => {}
            (false, false) => return None,
            // Enters at t = sa / (sa - sb).
            (false, true) => lo = max_frac(lo, frac(sa, sa - sb)),
            (true, false) => hi = min_frac(hi, frac(sa, sa - sb)),
        }
    }
    (frac_cmp(&lo, &hi) != Ordering::Greater).then_some((lo, hi))
}

fn max_frac(x: Frac, y: Frac) -> Frac {
    if frac_cmp(&x, &y) == Ordering::Less { y } else { x }
}

fn min_frac(x: Frac, y: Frac) -> Frac {
    if frac_cmp(&x, &y) == Ordering::Greater { y } else { x }
}
