//! The drawing triangles of a shell (T6.23c, K72; docs/mimari/yarik-zarfi.md "14.5"). The envelope triangulates the
//! kept part of a facet as a whole: a kept triangle may span several input triangles, and its `input_triangle` names
//! the one that holds its centroid. For drawing (a texture is laid per input triangle) each kept triangle is clipped
//! by the input triangles of its facet: the pieces lie each in one input triangle and together cover the kept
//! triangle exactly. They go into the surface packet only; the mesh holds the kept triangles.
//!
//! - *A piece* is the convex polygon T ∩ t of a kept triangle T and a triangle t of the whole surface in T's facet:
//!   T is cut by the three edge lines of t (Sutherland–Hodgman, closed half-planes), the corners of a straight run are
//!   dropped and the polygon is fanned from its first corner. A kept triangle inside the triangle that holds its
//!   centroid is its own piece: every kept triangle of a facet the envelope does not cut is.
//! - *Corners* are corners of T or of t (grid points) or the crossing of an edge of T with an edge line of t: a point
//!   with rational coordinates, num / den with |num| < 2^122 and 0 < den < 2^82 (`Ratio`), built from the two edges'
//!   ends in ascending order, so that one crossing has one record. Every side test is exact (`deep::Int`).

use std::collections::BTreeMap;

use super::bvh::Aabb;
use super::gap::corners;
use crate::grid::Point;
use crate::predicates::deep::Int;
use crate::predicates::{PlaneFrame, orient2d_in_plane};
use crate::surface::Surface;

/// A point with rational coordinates: num / den, den > 0. A grid point has den 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ratio {
    pub num: [i128; 3],
    pub den: i128,
}

impl Ratio {
    /// A grid point.
    pub fn grid(p: &Point) -> Self {
        Ratio { num: p.map(|x| x as i128), den: 1 }
    }

    /// The coordinates in f64 (grid units), for drawing.
    pub fn to_f64(&self) -> [f64; 3] {
        self.num.map(|x| x as f64 / self.den as f64)
    }
}

/// A triangle of a shell's drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawnTriangle {
    /// Its corners: below the shell's vertex count a vertex of the shell, from it on a point of `Drawn::points`
    /// (counted after the shell's vertices).
    pub vertices: [u32; 3],
    /// The kept triangle of the shell it lies in.
    pub kept: u32,
    /// The triangle of the whole surface it lies in.
    pub whole: u32,
}

/// The drawing of a shell (`drawn`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    /// The corners of the pieces that are no vertices of the shell: the whole surface's vertices inside a kept
    /// triangle and the crossings, in the order the pieces first use them.
    pub points: Vec<Ratio>,
    /// The pieces, kept triangle by kept triangle, each fanned; positively oriented in their facets.
    pub triangles: Vec<DrawnTriangle>,
}

/// A corner of a piece: a grid point, or the crossing of the line through an edge of the kept triangle (its ends
/// ascending) with the line through an edge of the whole triangle (its ends ascending).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Corner {
    Grid(Point),
    Cross([Point; 2], [Point; 2]),
}

/// The line an edge of a piece runs on: an edge of the kept triangle (its ends), or edge k of the whole triangle
/// (from its corner k to corner k + 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Support {
    Kept(Point, Point),
    Whole(usize),
}

/// The axes a frame keeps, in its order, and the sign of the second (`PlaneFrame::project`).
fn axes(frame: &PlaneFrame) -> (usize, usize, i128) {
    let drop = frame.dropped_axis();
    let (i, j) = match drop {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    (i, j, frame.axis()[drop].signum())
}

/// The crossing of the line ab with the line cd in a facet's plane, ab and cd not parallel: a + λ (b − a) with
/// λ = cross(d − c, c − a) / cross(d − c, b − a) in the frame (the projection keeps ratios along a line of the plane).
fn crossing(frame: &PlaneFrame, [a, b]: [Point; 2], [c, d]: [Point; 2]) -> Ratio {
    let (i, j, s) = axes(frame);
    let cross = |u: [i128; 3], v: [i128; 3]| u[i] * v[j] * s - u[j] * v[i] * s;
    let sub = |p: &Point, q: &Point| [0, 1, 2].map(|k| (p[k] - q[k]) as i128);
    let (mut m, mut n) = (cross(sub(&d, &c), sub(&b, &a)), cross(sub(&d, &c), sub(&c, &a)));
    debug_assert!(m != 0, "the lines are parallel");
    if m < 0 {
        (m, n) = (-m, -n);
    }
    Ratio { num: [0, 1, 2].map(|k| a[k] as i128 * m + n * (b[k] - a[k]) as i128), den: m }
}

/// The side of the point r of the line ab in a facet's plane: +1 on the left (inside a positive triangle), 0 on it.
fn side_of(frame: &PlaneFrame, a: &Point, b: &Point, r: &Ratio) -> i32 {
    if r.den == 1 {
        return orient2d_in_plane(frame, a, b, &r.num.map(|x| x as i64));
    }
    let (i, j, s) = axes(frame);
    let e = [(b[i] - a[i]) as i128, (b[j] - a[j]) as i128 * s];
    let g = [r.num[i] - a[i] as i128 * r.den, (r.num[j] - a[j] as i128 * r.den) * s];
    let det = Int::from_i128(e[0]).mul(&Int::from_i128(g[1])).sub(&Int::from_i128(e[1]).mul(&Int::from_i128(g[0])));
    det.signum()
}

/// The point of a corner.
fn point_of(frame: &PlaneFrame, c: &Corner) -> Ratio {
    match c {
        Corner::Grid(p) => Ratio::grid(p),
        Corner::Cross(ab, cd) => crossing(frame, *ab, *cd),
    }
}

/// The ends of a line, ascending.
fn ascending(a: Point, b: Point) -> [Point; 2] {
    if a <= b { [a, b] } else { [b, a] }
}

/// Whether two supports lie on one line.
fn same_line(frame: &PlaneFrame, x: Support, y: Support, t: &[Point; 3]) -> bool {
    let ends = |s: Support| match s {
        Support::Kept(a, b) => (a, b),
        Support::Whole(k) => (t[k], t[(k + 1) % 3]),
    };
    let ((a, b), (c, d)) = (ends(x), ends(y));
    orient2d_in_plane(frame, &a, &b, &c) == 0 && orient2d_in_plane(frame, &a, &b, &d) == 0
}

/// The piece T ∩ t of the kept triangle `kept` and the whole triangle `t`, positive, in the same facet: its corners
/// in order, none of them inside a straight run; None if it has no area.
fn piece(frame: &PlaneFrame, kept: &[Point; 3], t: &[Point; 3]) -> Option<Vec<Corner>> {
    let mut corners: Vec<Corner> = kept.iter().map(|&p| Corner::Grid(p)).collect();
    let mut supports: Vec<Support> = (0..3).map(|k| Support::Kept(kept[k], kept[(k + 1) % 3])).collect();
    for e in 0..3 {
        let (a, b) = (t[e], t[(e + 1) % 3]);
        let sides: Vec<i32> = corners.iter().map(|c| side_of(frame, &a, &b, &point_of(frame, c))).collect();
        if !sides.iter().any(|&s| s > 0) {
            // A convex polygon with area keeps some area in a closed half-plane only with a corner strictly inside.
            return None;
        }
        if sides.iter().all(|&s| s >= 0) {
            continue;
        }
        let n = corners.len();
        let (mut out, mut out_supports) = (Vec::with_capacity(n + 1), Vec::with_capacity(n + 1));
        for k in 0..n {
            let (sp, sq, along) = (sides[k], sides[(k + 1) % n], supports[k]);
            if sp >= 0 {
                out.push(corners[k]);
                out_supports.push(if sp == 0 && sq < 0 { Support::Whole(e) } else { along });
            }
            if (sp > 0 && sq < 0) || (sp < 0 && sq > 0) {
                let x = match along {
                    Support::Kept(p, q) => Corner::Cross(ascending(p, q), ascending(a, b)),
                    // Two edge lines of t meet at their common corner.
                    Support::Whole(f) => Corner::Grid(if (f + 1) % 3 == e { t[e] } else { t[f] }),
                };
                out.push(x);
                out_supports.push(if sp > 0 { Support::Whole(e) } else { along });
            }
        }
        (corners, supports) = (out, out_supports);
    }
    // The corners inside a straight run: the edges before and after them lie on one line.
    let mut k = 0;
    while k < corners.len() && corners.len() > 3 {
        let before = (k + corners.len() - 1) % corners.len();
        if same_line(frame, supports[before], supports[k], t) {
            corners.remove(k);
            supports.remove(k);
            k = 0;
        } else {
            k += 1;
        }
    }
    Some(corners)
}

/// Whether the closed triangle t holds the points (grid points in its facet; t positive).
fn holds(frame: &PlaneFrame, t: &[Point; 3], points: &[Point; 3]) -> bool {
    points.iter().all(|p| (0..3).all(|k| orient2d_in_plane(frame, &t[k], &t[(k + 1) % 3], p) >= 0))
}

/// The drawing of a shell (module docs): `whole` is the posed surface the shell was built from (its triangles named
/// by the shell's `input_triangle`).
pub fn drawn(whole: &Surface, shell: &Surface) -> Drawn {
    let mut out = Drawn::default();
    let of_input: BTreeMap<u32, u32> = whole.input_triangle.iter().enumerate().map(|(t, &i)| (i, t as u32)).collect();
    let nv = shell.vertices.len() as u32;
    let mut vertex_at: Option<BTreeMap<Point, u32>> = None;
    let mut ids: BTreeMap<Corner, u32> = BTreeMap::new();
    let mut found: Vec<u32> = Vec::new();
    for t in 0..shell.triangles.len() {
        let u = of_input[&shell.input_triangle[t]];
        let f = whole.facet_of[u as usize];
        let frame = PlaneFrame::from_normal(whole.facets[f as usize].normal).expect("a facet has a normal");
        let kept = corners(shell, t);
        if holds(&frame, &corners(whole, u as usize), &kept) {
            out.triangles.push(DrawnTriangle { vertices: shell.triangles[t], kept: t as u32, whole: u });
            continue;
        }
        let at = vertex_at.get_or_insert_with(|| shell.vertices.iter().enumerate().map(|(v, &p)| (p, v as u32)).collect());
        found.clear();
        whole.tree().query(&Aabb::of(&kept), &mut found);
        found.retain(|&c| whole.facet_of[c as usize] == f);
        found.sort_unstable();
        for &c in &found {
            let Some(polygon) = piece(&frame, &kept, &corners(whole, c as usize)) else { continue };
            let id: Vec<u32> = polygon
                .iter()
                .map(|corner| match corner {
                    Corner::Grid(p) if at.contains_key(p) => at[p],
                    _ => *ids.entry(*corner).or_insert_with(|| {
                        out.points.push(point_of(&frame, corner));
                        nv + out.points.len() as u32 - 1
                    }),
                })
                .collect();
            for k in 1..id.len() - 1 {
                out.triangles.push(DrawnTriangle { vertices: [id[0], id[k], id[k + 1]], kept: t as u32, whole: c });
            }
        }
    }
    out
}

/// Twice the area of a triangle with rational corners in a frame, as a fraction (numerator, denominator > 0).
fn area2(frame: &PlaneFrame, p: [Ratio; 3]) -> (Int, Int) {
    let (i, j, s) = axes(frame);
    let n = p.map(|r| [Int::from_i128(r.num[i]), Int::from_i128(r.num[j] * s)]);
    let cross = |a: usize, b: usize| n[a][0].mul(&n[b][1]).sub(&n[a][1].mul(&n[b][0]));
    let d = p.map(|r| Int::from_i128(r.den));
    // cross(p0, p1) + cross(p1, p2) + cross(p2, p0) over the product of the denominators.
    let num = cross(0, 1).mul(&d[2]).add(&cross(1, 2).mul(&d[0])).add(&cross(2, 0).mul(&d[1]));
    (num, d[0].mul(&d[1]).mul(&d[2]))
}

/// The exact check of a shell's drawing (T6.23c's acceptance): every piece is positive and lies in its kept triangle
/// and in its whole triangle, which is in the kept triangle's facet; the pieces of a kept triangle add up to its area.
/// Since the whole triangles of a facet do not overlap, the pieces in an input triangle then add up to the kept area
/// in it.
pub fn check_drawn(whole: &Surface, shell: &Surface, d: &Drawn) -> Result<(), String> {
    let of_input: BTreeMap<u32, u32> = whole.input_triangle.iter().enumerate().map(|(t, &i)| (i, t as u32)).collect();
    let nv = shell.vertices.len();
    let point = |v: u32| if (v as usize) < nv { Ratio::grid(&shell.vertices[v as usize]) } else { d.points[v as usize - nv] };
    let mut sums: BTreeMap<u32, (Int, Int)> = BTreeMap::new();
    for (k, tri) in d.triangles.iter().enumerate() {
        let t = tri.kept as usize;
        let f = whole.facet_of[of_input[&shell.input_triangle[t]] as usize];
        if whole.facet_of[tri.whole as usize] != f {
            return Err(format!("piece {k}: whole triangle {} is not in the facet of kept triangle {t}", tri.whole));
        }
        let frame = PlaneFrame::from_normal(whole.facets[f as usize].normal).expect("a facet has a normal");
        let p = tri.vertices.map(point);
        let (kept, w) = (corners(shell, t), corners(whole, tri.whole as usize));
        for (name, outline) in [("kept", kept), ("whole", w)] {
            if !p.iter().all(|r| (0..3).all(|e| side_of(&frame, &outline[e], &outline[(e + 1) % 3], r) >= 0)) {
                return Err(format!("piece {k}: a corner is outside its {name} triangle"));
            }
        }
        let (num, den) = area2(&frame, p);
        if num.signum() <= 0 {
            return Err(format!("piece {k} is not positive"));
        }
        let sum = sums.entry(tri.kept).or_insert((Int::from_i64(0), Int::from_i64(1)));
        *sum = (sum.0.mul(&den).add(&num.mul(&sum.1)), sum.1.mul(&den));
    }
    for t in 0..shell.triangles.len() {
        let f = whole.facet_of[of_input[&shell.input_triangle[t]] as usize];
        let frame = PlaneFrame::from_normal(whole.facets[f as usize].normal).expect("a facet has a normal");
        let (num, den) = area2(&frame, corners(shell, t).map(|p| Ratio::grid(&p)));
        let Some((s, sd)) = sums.get(&(t as u32)) else { return Err(format!("kept triangle {t} has no piece")) };
        if s.mul(&den) != num.mul(sd) {
            return Err(format!("the pieces of kept triangle {t} do not add up to its area"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::SceneMap;
    use crate::intersect::{Envelope, enveloped};
    use crate::rng::Rng;
    use crate::surface::{ObjectInput, prepare};

    /// A box from lo to hi turned by `turn` radians about z and then x (world units), prepared in a fixed mapping.
    fn cuboid(lo: [f64; 3], hi: [f64; 3], turn: f64) -> Surface {
        let map = SceneMap::from_points(&[[-8.0; 3], [8.0; 3]]).unwrap();
        let (c, s) = (turn.cos(), turn.sin());
        let positions = (0..8)
            .map(|k| {
                let p = [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] });
                let q = [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]];
                [q[0], c * q[1] - s * q[2], s * q[1] + c * q[2]]
            })
            .collect();
        let quads = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
        let triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        let prepared = prepare(&map, &ObjectInput { name: "box".into(), positions, triangles });
        std::sync::Arc::unwrap_or_clone(prepared.surface.expect("a box is a valid surface"))
    }

    /// The longest edge of a surface along z, in grid units.
    fn height(s: &Surface) -> i64 {
        s.vertices.iter().map(|p| p[2]).max().unwrap() - s.vertices.iter().map(|p| p[2]).min().unwrap()
    }

    #[test]
    fn the_pieces_of_a_sunk_box_add_up() {
        // A box sunk into the top of another: the kept part of each side is triangulated as a whole and its triangles
        // run across the side's diagonal; their pieces lie in the input triangles and add up to them exactly.
        let wall = cuboid([-2.0; 3], [2.0; 3], 0.0);
        let whole = cuboid([-1.0, -1.0, 1.0], [1.0, 1.0, 4.0], 0.0);
        for d in [2, 4, 6] {
            let e = Envelope { per_facet: true, ..Envelope::new(height(&whole) >> d) };
            let shell = enveloped(&whole, &[&wall], &e).surface;
            let drawing = drawn(&whole, &shell);
            check_drawn(&whole, &shell, &drawing).unwrap_or_else(|m| panic!("level {d}: {m}"));
            assert!(drawing.triangles.len() > shell.triangles.len(), "level {d}: a kept triangle is cut");
            assert!(drawing.triangles.iter().all(|t| whole.input_triangle[t.whole as usize] < 12));
            // The check sees a missing piece and a piece named with the wrong input triangle.
            let k = drawing.triangles.iter().position(|t| t.vertices.iter().any(|&v| v as usize >= shell.vertices.len())).expect("a piece with a crossing");
            let mut missing = drawing.clone();
            missing.triangles.remove(k);
            assert!(check_drawn(&whole, &shell, &missing).is_err());
            let mut renamed = drawing.clone();
            let other = (0..whole.triangles.len() as u32).find(|&u| u != renamed.triangles[k].whole && whole.facet_of[u as usize] == whole.facet_of[renamed.triangles[k].whole as usize]).unwrap();
            renamed.triangles[k].whole = other;
            assert!(check_drawn(&whole, &shell, &renamed).is_err());
        }
        // Each input triangle alone: every kept triangle lies in one, and is its own piece.
        let e = Envelope { per_facet: false, ..Envelope::new(height(&whole) >> 4) };
        let shell = enveloped(&whole, &[&wall], &e).surface;
        let drawing = drawn(&whole, &shell);
        assert!(drawing.points.is_empty() && drawing.triangles.len() == shell.triangles.len());
        assert!(drawing.triangles.iter().enumerate().all(|(t, d)| d.vertices == shell.triangles[t]));
        check_drawn(&whole, &shell, &drawing).unwrap();
    }

    #[test]
    fn random_turned_boxes_cut_into_pieces_that_add_up() {
        // Turned boxes crossing a turned box (rounding may break its sides into several facets) at random widths.
        let mut rng = Rng::new(5);
        let mut unit = || rng.below(1000) as f64 / 1000.0;
        let mut cut = 0;
        for round in 0..60 {
            let whole = cuboid([-1.0, -1.5, -2.0], [1.0 + unit(), 1.5, 2.0], 0.3 * unit());
            let lo = [unit() * 2.0 - 2.5, unit() * 2.0 - 2.5, unit() * 3.0 - 3.5];
            let hi = [lo[0] + 1.0 + 2.0 * unit(), lo[1] + 1.0 + 2.0 * unit(), lo[2] + 1.0 + 2.0 * unit()];
            let wall = cuboid(lo, hi, unit());
            let e = Envelope { per_facet: true, ..Envelope::new(height(&whole) >> (2 + round % 5)) };
            let shell = enveloped(&whole, &[&wall], &e).surface;
            let drawing = drawn(&whole, &shell);
            check_drawn(&whole, &shell, &drawing).unwrap_or_else(|m| panic!("round {round}: {m}"));
            cut += (drawing.triangles.len() > shell.triangles.len()) as u32;
        }
        assert!(cut > 20, "{cut} shells with a cut kept triangle");
    }
}
