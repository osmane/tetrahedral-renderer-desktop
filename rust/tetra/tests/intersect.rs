//! Intersections of object surfaces (T5.2a): the arrangement against an independent rational oracle, the
//! representations, refinement, degenerate contacts, the object shift and the implicit predicates.
//! docs/mimari/ic-ice-gecme.md "10. Doğrulama", arsiv/gorevler/T5.2.md (T5.2a).
//!
//! The oracle knows neither the mesh nor the path of `intersect`: it takes every triangle pair of different objects
//! whose boxes meet and cuts it with rational big integers (Cramer's rule on the edge and the triangle), finds the
//! triple points by cutting each crossing segment with the triangles of a third object that cross both of its
//! triangles, and orders the points of every segment by their rational parameters.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use common::big::{Big, BigV, bigv, cross, dot};
use common::crossing::{C, HEX, crossing_scenes, grid_a, grid_box, grid_surface, near_coincidence, surfaces_of, touching_pairs};
use common::stall;
use tetra::grid::{Point, Q, S};
use tetra::intersect::{Arrangement, GRIDS, PointKind, Prepared, TriKey, components, intersect, intersect_component, intersect_parts, object_boxes};
use tetra::predicates::deep::Place;
use tetra::predicates::{I256, Lpi, Plane, Tpi, orient3d, triangle_normal};
use tetra::rng::Rng;
use tetra::surface::Surface;

// ---------------------------------------------------------------------------------------------------------------
// Rational oracle.

fn bp(p: &Point) -> BigV {
    bigv(&p.map(|c| c as i128))
}

fn vsub(a: &BigV, b: &BigV) -> BigV {
    [0, 1, 2].map(|k| a[k].sub(&b[k]))
}

fn vadd(a: &BigV, b: &BigV) -> BigV {
    [0, 1, 2].map(|k| a[k].add(&b[k]))
}

fn vscale(a: &BigV, s: &Big) -> BigV {
    [0, 1, 2].map(|k| a[k].mul(s))
}

fn vneg(a: &BigV) -> BigV {
    [0, 1, 2].map(|k| a[k].negated())
}

/// Cramer's rule for c0 x + c1 y + c2 z = r: (det, [x, y, z] times det), signs turned so that det >= 0.
fn cramer(c: [&BigV; 3], r: &BigV) -> (Big, [Big; 3]) {
    let det = dot(c[0], &cross(c[1], c[2]));
    let x = [dot(r, &cross(c[1], c[2])), dot(c[0], &cross(r, c[2])), dot(c[0], &cross(c[1], r))];
    if det.sign() < 0 { (det.negated(), x.map(|v| v.negated())) } else { (det, x) }
}

/// A rational point n / d, d > 0.
#[derive(Clone, Debug)]
struct RPoint {
    n: BigV,
    d: Big,
}

/// 0 < a / d < 1 and the closed version, for d > 0.
fn open_unit(a: &Big, d: &Big) -> (bool, bool) {
    (a.sign() > 0 && d.sub(a).sign() > 0, a.sign() >= 0 && d.sub(a).sign() >= 0)
}

/// Solves s dir - b e1 - g e2 = u0 m - x0 for the triangle (u0, u1, u2), e_i = u_i - u0: the segment x0 / m ->
/// (x0 + dir) / m in a system scaled by m. The segment pierces the open triangle iff 0 < s < 1 and b, g > 0 with
/// b + g < m (b and g are the barycentric weights times m). Returns s as (numerator, denominator) or None; panics on a
/// boundary case, which no scene of these tests has.
fn pierce_param(x0: &BigV, dir: &BigV, m: &Big, tri: &[Point; 3]) -> Option<(Big, Big)> {
    let (rhs_scale, tri_scale) = (m, m);
    let [u0, u1, u2] = tri.map(|p| bp(&p));
    let (e1, e2) = (vsub(&u1, &u0), vsub(&u2, &u0));
    let r = vsub(&vscale(&u0, rhs_scale), x0);
    let (det, [s, b, g]) = cramer([dir, &vneg(&e1), &vneg(&e2)], &r);
    if det.sign() == 0 {
        return None;
    }
    // b and g are scaled by tri_scale: b = b' / tri_scale.
    let dt = det.mul(tri_scale);
    let (s_open, s_closed) = open_unit(&s, &det);
    let (bg_open, bg_closed) = open_unit(&b.add(&g), &dt);
    let inside_open = b.sign() > 0 && g.sign() > 0 && bg_open;
    let inside_closed = b.sign() >= 0 && g.sign() >= 0 && bg_closed;
    assert!(!(s_closed && inside_closed) || (s_open && inside_open), "a boundary contact in an oracle scene");
    (s_open && inside_open).then_some((s, det))
}

/// The open edge (p, q) pierces the open triangle: the rational point.
fn pierce(p: &Point, q: &Point, tri: &[Point; 3]) -> Option<RPoint> {
    let (a, b) = (bp(p), bp(q));
    let dir = vsub(&b, &a);
    let one = Big::from_i128(1);
    let (s, det) = pierce_param(&a, &dir, &one, tri)?;
    Some(RPoint { n: vadd(&vscale(&a, &det), &vscale(&dir, &s)), d: det })
}

#[derive(Default)]
struct Oracle {
    points: BTreeMap<PointKind, RPoint>,
    links: BTreeSet<([u32; 2], [PointKind; 2])>,
    segments: usize,
}

fn tri_of(s: &Surface, t: u32) -> [Point; 3] {
    s.triangles[t as usize].map(|v| s.vertices[v as usize])
}

fn boxes_meet(a: &[Point; 3], b: &[Point; 3]) -> bool {
    (0..3).all(|k| {
        let (alo, ahi) = (a.iter().map(|p| p[k]).min().unwrap(), a.iter().map(|p| p[k]).max().unwrap());
        let (blo, bhi) = (b.iter().map(|p| p[k]).min().unwrap(), b.iter().map(|p| p[k]).max().unwrap());
        alo <= bhi && blo <= ahi
    })
}

fn oracle(surfaces: &[&Surface]) -> Oracle {
    let mut o = Oracle::default();
    // Every crossing pair: its two ends.
    let mut segments: BTreeMap<[TriKey; 2], [(PointKind, RPoint); 2]> = BTreeMap::new();
    for a in 0..surfaces.len() as u32 {
        for b in a + 1..surfaces.len() as u32 {
            let (sa, sb) = (surfaces[a as usize], surfaces[b as usize]);
            for t in 0..sa.triangles.len() as u32 {
                let tt = tri_of(sa, t);
                for u in 0..sb.triangles.len() as u32 {
                    let tu = tri_of(sb, u);
                    if !boxes_meet(&tt, &tu) {
                        continue;
                    }
                    let mut ends = Vec::new();
                    for (eo, es, et, to, tri, other) in [(a, sa, t, b, u, &tu), (b, sb, u, a, t, &tt)] {
                        let v = es.triangles[et as usize];
                        for k in 0..3 {
                            let (x, y) = (v[k].min(v[(k + 1) % 3]), v[k].max(v[(k + 1) % 3]));
                            if let Some(p) = pierce(&es.vertices[x as usize], &es.vertices[y as usize], other) {
                                ends.push((PointKind::EdgeTriangle { edge_object: eo, edge: [x, y], tri_object: to, triangle: tri }, p));
                            }
                        }
                    }
                    match ends.len() {
                        0 => {}
                        2 => {
                            let [e0, e1]: [(PointKind, RPoint); 2] = ends.try_into().unwrap();
                            segments.insert([(a, t), (b, u)], [e0, e1]);
                        }
                        n => panic!("{n} ends of a crossing"),
                    }
                }
            }
        }
    }
    o.segments = segments.len();
    for ends in segments.values() {
        for (k, p) in ends {
            o.points.entry(*k).or_insert_with(|| p.clone());
        }
    }
    // Triple points along each segment: the triangles of a third object crossing both of its triangles.
    let mut by_tri: BTreeMap<TriKey, BTreeSet<TriKey>> = BTreeMap::new();
    for [x, y] in segments.keys() {
        by_tri.entry(*x).or_default().insert(*y);
        by_tri.entry(*y).or_default().insert(*x);
    }
    for (&[ta, tb], ends) in &segments {
        let (x1, x2) = (&ends[0].1, &ends[1].1);
        // x1 + s (x2 - x1): w = (n2 d1 - n1 d2) / (d1 d2); scaled by d1 d2 the system is s w' - b' e1 - g' e2 = v0 d1 d2 - n1 d2.
        let d12 = x1.d.mul(&x2.d);
        let w = vsub(&vscale(&x2.n, &x1.d), &vscale(&x1.n, &x2.d));
        let x0 = vscale(&x1.n, &x2.d);
        let mut along: Vec<(Big, Big, PointKind)> = Vec::new();
        for &tc in by_tri[&ta].intersection(&by_tri[&tb]) {
            if tc.0 == ta.0 || tc.0 == tb.0 {
                continue;
            }
            let tri = tri_of(surfaces[tc.0 as usize], tc.1);
            if let Some((s, det)) = pierce_param(&x0, &w, &d12, &tri) {
                let mut key = [ta, tb, tc];
                key.sort_unstable();
                let kind = PointKind::Triple { triangles: key };
                // The point: x1 + (s / det) w / d12 = (n1 d2 det + s w) / (d12 det).
                let p = RPoint { n: vadd(&vscale(&x0, &det), &vscale(&w, &s)), d: d12.mul(&det) };
                o.points.entry(kind).or_insert(p);
                along.push((s, det, kind));
            }
        }
        along.sort_by(|x, y| Big::fraction_cmp(&x.0, &x.1, &y.0, &y.1));
        let mut chain = vec![ends[0].0];
        chain.extend(along.iter().map(|x| x.2));
        chain.push(ends[1].0);
        for w in chain.windows(2) {
            let mut pair = [w[0], w[1]];
            pair.sort_unstable();
            o.links.insert(([ta.0, tb.0], pair));
        }
    }
    o
}

/// The arrangement equals the oracle's: the same points (which edge pierces which triangle, the triple points), the
/// same links between consecutive points, closed curves and rounded points within 2^(k - 1) of the exact ones.
fn check_arrangement(surfaces: &[&Surface], arr: &Arrangement, what: &str) {
    let o = oracle(surfaces);
    let kinds: BTreeSet<PointKind> = arr.points.iter().map(|p| p.kind).collect();
    let expected: BTreeSet<PointKind> = o.points.keys().copied().collect();
    assert_eq!(kinds, expected, "{what}: the intersection points");
    let mut links = BTreeSet::new();
    for c in &arr.curves {
        let n = c.points.len();
        assert!(n >= 3 && c.points.iter().collect::<BTreeSet<_>>().len() == n, "{what}: a closed curve visits its points once");
        for i in 0..n {
            let mut pair = [arr.points[c.points[i] as usize].kind, arr.points[c.points[(i + 1) % n] as usize].kind];
            pair.sort_unstable();
            links.insert((c.objects, pair));
        }
    }
    assert_eq!(links, o.links, "{what}: the links of the curves");
    let half = Big::from_i128(1 << arr.k);
    for p in &arr.points {
        let x = &o.points[&p.kind];
        for k in 0..3 {
            // |2 (x' d - n)| <= 2^k d
            let off = Big::from_i128(p.position[k] as i128).mul(&x.d).sub(&x.n[k]);
            let off2 = off.add(&off);
            let bound = half.mul(&x.d);
            assert!(bound.sub(&off2).sign() >= 0 && bound.add(&off2).sign() >= 0, "{what}: {:?} is rounded too far", p.kind);
        }
    }
    let triples = arr.points.iter().filter(|p| matches!(p.kind, PointKind::Triple { .. })).count();
    println!("{what}: {} segments, {} points ({triples} triple), {} curves, k = {}", o.segments, arr.points.len(), arr.curves.len(), arr.k);
}

/// Each representation is a valid prepared surface (closed, oriented, manifold: `assemble` checks it) with the object's
/// Euler characteristic; uncut triangles and the object's vertices are as they were; the facets are K8's, never across a curve piece; every bent triangle is a facet of
/// its own; item 3 of the audit equals the brute force on every grid.
fn check_representations(surfaces: &[&Surface], arr: &Arrangement, what: &str) {
    let euler = |s: &Surface| s.vertices.len() as i64 - s.edge_count() as i64 + s.triangles.len() as i64;
    for (o, (s, r)) in surfaces.iter().zip(&arr.representations).enumerate() {
        let rs = &r.surface;
        assert_eq!(euler(rs), euler(s), "{what}: object {o}: Euler characteristic");
        assert_eq!(&rs.vertices[..s.vertices.len()], &s.vertices[..], "{what}: object {o}: own vertices");
        for (v, &p) in r.point_of.iter().enumerate() {
            if p != u32::MAX {
                assert_eq!(rs.vertices[v], arr.points[p as usize].position);
            }
        }
        for (i, &f) in r.from.iter().enumerate() {
            if r.cut.binary_search(&f).is_err() {
                assert_eq!(rs.triangles[i], s.triangles[f as usize], "{what}: object {o}: an uncut triangle changed");
            }
        }
        // K8 on the representation (T5.9): across a curve piece two facets; across any other edge one facet iff the
        // two triangles are exactly coplanar and face one way.
        let curve = stall::curve_pieces(arr, o);
        for (t, tri) in rs.triangles.iter().enumerate() {
            for k in 0..3 {
                let u = rs.neighbors[t][k] as usize;
                let (a, b) = (tri[(k + 1) % 3], tri[(k + 2) % 3]);
                let same = rs.facet_of[t] == rs.facet_of[u];
                if curve.contains(&(a.min(b), a.max(b))) {
                    assert!(!same, "{what}: object {o}: a curve piece inside a facet");
                    continue;
                }
                let p = tri.map(|v| rs.vertices[v as usize]);
                let q = rs.triangles[u].map(|v| rs.vertices[v as usize]);
                let (n, m) = (triangle_normal(&p[0], &p[1], &p[2]), triangle_normal(&q[0], &q[1], &q[2]));
                let facing = (0..3).fold(I256::ZERO, |acc, i| acc + I256::mul_i128(n[i], m[i])).signum() > 0;
                let coplanar = orient3d(&p[0], &p[1], &p[2], &rs.vertices[rs.opposite[t][k] as usize]) == 0;
                assert_eq!(same, coplanar && facing, "{what}: object {o}: triangles {t} and {u} break K8");
            }
        }
    }
    let prepared = Prepared::new(surfaces).unwrap();
    for k in GRIDS {
        if let Ok(d) = prepared.draft(k) {
            assert_eq!(d.improper_pairs(false), d.improper_pairs(true), "{what}: k = {k}: item 3 equals the brute force");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Scenes.

#[test]
fn arrangements_and_representations_match_the_oracle() {
    for (name, objects) in crossing_scenes() {
        let owned = surfaces_of(&objects);
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let start = Instant::now();
        let arr = intersect(&surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        let ms = start.elapsed().as_secs_f64() * 1e3;
        assert_eq!(arr.k, 8, "{name}: the first grid holds");
        check_arrangement(&surfaces, &arr, &name);
        check_representations(&surfaces, &arr, &name);
        assert_eq!(intersect(&surfaces).unwrap(), arr, "{name}: deterministic");
        if name == "nested boxes" {
            assert!(arr.curves.is_empty() && arr.points.is_empty(), "nested boxes have no curves");
        } else {
            assert!(!arr.curves.is_empty(), "{name}: the objects cross");
        }
        if name == "three icospheres" {
            assert!(arr.points.iter().any(|p| matches!(p.kind, PointKind::Triple { .. })), "triple points");
        }
        println!("{name}: intersect in {ms:.1} ms");
    }
}

#[test]
fn the_best_triangulation_oracle_tiles_every_sub_polygon() {
    // The oracle of the needle measurement (T5.6, `common::stall`; T5.9's acceptance, K32): on every sub-polygon
    // without an island, the triangulation it returns is positive in the projection and tiles the polygon (equal
    // doubled area); the representation's own worst triangle reaches at least 1/4 of the oracle's and is no avoidable
    // needle.
    let (mut polygons, mut holed, mut lowest) = (0, 0, f64::INFINITY);
    let area2 = |p: &[[i64; 2]]| -> i128 {
        (0..p.len()).map(|i| p[i][0] as i128 * p[(i + 1) % p.len()][1] as i128 - p[(i + 1) % p.len()][0] as i128 * p[i][1] as i128).sum()
    };
    let mut scenes = crossing_scenes();
    scenes.extend(touching_pairs().into_iter().step_by(7));
    for (name, objects) in scenes {
        let owned = surfaces_of(&objects);
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let arr = intersect(&surfaces).unwrap();
        for k in 0..owned.len() {
            let pos = &arr.representations[k].surface.vertices;
            for sp in stall::sub_polygons(&arr, k) {
                if sp.holed {
                    holed += 1;
                    continue;
                }
                polygons += 1;
                let frame = stall::frame_of(&owned[k], sp.tri);
                let (best, tris) = stall::best_triangulation(&sp.boundary, pos, &frame).unwrap_or_else(|| panic!("{name}: a sub-polygon has no triangulation"));
                assert_eq!(tris.len(), sp.boundary.len() - 2, "{name}");
                let projected: Vec<[i64; 2]> = sp.boundary.iter().map(|&v| frame.project(&pos[v as usize])).collect();
                let mut total = 0;
                for t in &tris {
                    let a = area2(&t.map(|v| frame.project(&pos[v as usize])));
                    assert!(a > 0, "{name}: a triangle of the oracle is not positive");
                    total += a;
                }
                assert_eq!(total, area2(&projected), "{name}: the oracle's triangles tile the sub-polygon");
                let (worst, oracle) = stall::needle(&arr, &owned, k, &sp);
                assert_eq!(oracle, Some(best));
                // The same triangle's ratio may differ in the last bits with its corners in another order.
                assert!(best >= worst * (1.0 - 1e-12), "{name}: the oracle is worse than the representation ({best} < {worst})");
                assert!(worst >= best / 4.0, "{name}: the worst bent triangle {worst:e} is below 1/4 of the oracle's {best:e}");
                lowest = lowest.min(worst / best);
            }
        }
    }
    println!("{polygons} sub-polygons checked, {holed} with an island skipped; worst / best down to {lowest:.2}");
    assert!(polygons > 500 && holed > 0);
}

// ---------------------------------------------------------------------------------------------------------------
// Surfaces built on grid points.

#[test]
fn a_near_coincidence_refines_to_k4() {
    let owned = near_coincidence();
    let surfaces: Vec<&Surface> = owned.iter().collect();
    let arr = intersect(&surfaces).unwrap();
    assert_eq!(arr.k, 4, "the curve passes 64 units from a corner");
    let prepared = Prepared::new(&surfaces).unwrap();
    assert!(prepared.draft(8).is_err() || !prepared.draft(8).unwrap().improper_pairs(false).is_empty(), "k = 8 fails the audit");
    check_arrangement(&surfaces, &arr, "near coincidence");
    check_representations(&surfaces, &arr, "near coincidence");
}

#[test]
fn contacts_take_the_contact_path() {
    // The contacts that the path without contacts cannot build (T5.10, docs/mimari/kesin-temas.md "1."): each scene
    // is represented on the contact path, on the first grid; only the coplanar one shares a facet. The contacts
    // themselves are checked against the oracle in tests/contact.rs.
    let (x1, y0, z1) = (C + 8 * Q, C - 8 * Q, C + 8 * Q);
    let tet = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
    let cases: Vec<(&str, Vec<Surface>, bool)> = vec![
        (
            "a vertex on a face",
            vec![grid_a(), grid_surface("b", &[[x1, C + 2 * Q, C - 3 * Q], [x1 + 4 * Q, C - 4 * Q, C - 4 * Q], [x1 + 4 * Q, C + 4 * Q, C - 4 * Q], [x1 + 4 * Q, C, C + 4 * Q]], &tet, [0; 3])],
            false,
        ),
        (
            "crossing edges",
            // B's edge in the plane y = C + Q runs through A's edge (x, z) = (x1, z1).
            vec![
                grid_a(),
                grid_surface(
                    "b",
                    &[[x1 + 2 * Q, C + Q, z1 - 2 * Q], [x1 - 2 * Q, C + Q, z1 + 2 * Q], [x1 + 3 * Q, C - 3 * Q, z1 + 3 * Q], [x1 + 3 * Q, C + 4 * Q, z1 + 3 * Q]],
                    &tet,
                    [0; 3],
                ),
            ],
            false,
        ),
        (
            "coplanar overlapping triangles",
            {
                // B on A's top, its bottom face first so that the coplanar pair is met first.
                let mut tris = HEX.to_vec();
                tris.rotate_left(8);
                vec![grid_a(), grid_surface("b", &grid_box([C - 3 * Q, C - 2 * Q, z1], [C + 2 * Q, C + 4 * Q, z1 + 4 * Q]), &tris, [0; 3])]
            },
            true,
        ),
        (
            "two intersection points at one point of an edge",
            {
                // A's edge (y, z) = (y0, z1) is crossed at X = (C, y0, z1) by B's side x = C and by C's face x + y + z = C + y0 + z1.
                let x = [C, y0, z1];
                let off = |d: [i64; 3]| [0, 1, 2].map(|k| x[k] + d[k] * Q);
                let b = grid_box([C, y0 - 2 * Q, z1 - Q], [C + 5 * Q, y0 + 3 * Q, z1 + 4 * Q]);
                let c = [off([-3, -3, 6]), off([3, -3, 0]), off([0, 3, -3]), off([3, -3, 5])];
                vec![grid_a(), grid_surface("b", &b, &HEX, [0; 3]), grid_surface("c", &c, &tet, [0; 3])]
            },
            false,
        ),
    ];
    for (what, owned, shares) in cases {
        let surfaces: Vec<&Surface> = owned.iter().collect();
        assert!(Prepared::new(&surfaces).unwrap().has_contact(), "{what}");
        let arr = intersect(&surfaces).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(arr.k, 8, "{what}");
        assert_eq!(!arr.shared_facets.is_empty(), shares, "{what}: shared facets");
        println!("{what}: {} points, {} curves, {} shared facets, {} shared edges", arr.points.len(), arr.curves.len(), arr.shared_facets.len(), arr.shared_edges.len());
    }
}

/// FNV-1a 64 over a text.
fn fnv(h: &mut u64, text: &str) {
    for b in text.bytes() {
        *h = (*h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
}

/// The digest of the scenes without contacts.
const PINNED: u64 = 0x52a1_e318_d542_e5e6;

#[test]
fn scenes_without_contacts_keep_their_representations() {
    // The crossing scenes and the near coincidence have no contact: their arrangements and representations come from
    // the path without contacts and are pinned. Renewed in T5.10c: without the object shift the objects past the first
    // stand where they are given. Renewed in T6.25a for the surface's cache in the text (T6.23b; it prints alike built
    // or not): without it the digest was the earlier pin, 0x9ed8_d656_aa9d_767b.
    let mut scenes: Vec<(String, Vec<Surface>)> = crossing_scenes().into_iter().map(|(n, o)| (n, surfaces_of(&o))).collect();
    scenes.push(("near coincidence".into(), near_coincidence().to_vec()));
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for (name, owned) in &scenes {
        let surfaces: Vec<&Surface> = owned.iter().collect();
        assert!(!Prepared::new(&surfaces).unwrap().has_contact(), "{name}: no contact");
        let arr = intersect(&surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(arr.shared_facets.is_empty() && arr.curves.iter().all(|c| c.closed), "{name}");
        fnv(&mut h, &format!("{name} {} {:?}", arr.k, arr.points));
        for c in &arr.curves {
            fnv(&mut h, &format!("{:?} {:?}", c.objects, c.points));
        }
        for r in &arr.representations {
            fnv(&mut h, &format!("{:?} {:?} {:?} {:?}", r.surface, r.point_of, r.from, r.cut));
        }
    }
    println!("{} scenes: digest {h:#018x}", scenes.len());
    assert_eq!(h, PINNED, "the representations of scenes without contacts changed");
}

#[test]
fn touching_pairs_are_exact_contacts() {
    // Every touching pair of boxes touches exactly on the Q lattice (K33, T5.10c): the contact path builds it with
    // the coarsest grid, without curves.
    let pairs = touching_pairs();
    assert_eq!(pairs.len(), 77);
    let mut shared = 0;
    for (what, objects) in &pairs {
        let owned = surfaces_of(objects);
        let surfaces: Vec<&Surface> = owned.iter().collect();
        assert!(Prepared::new(&surfaces).unwrap().has_contact(), "{what}");
        let arr = intersect(&surfaces).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert!(arr.k == 8 && arr.curves.is_empty(), "{what}");
        shared += !arr.shared_facets.is_empty() as u32;
    }
    println!("{} touching pairs, {shared} with a shared facet", pairs.len());
}

// ---------------------------------------------------------------------------------------------------------------
// Implicit predicates.

fn big_plane(t: &[Point; 3]) -> (BigV, Big) {
    let [a, b, c] = t.map(|p| bp(&p));
    let n = cross(&vsub(&b, &a), &vsub(&c, &a));
    let e = dot(&n, &a);
    (n, e)
}

/// The oracle's side of the LPI (p, q) x plane(t) with respect to plane(c).
fn big_lpi_side(p: &Point, q: &Point, t: &[Point; 3], c: &[Point; 3]) -> i32 {
    let (nt, et) = big_plane(t);
    let (a, b) = (bp(p), bp(q));
    let (gp, gq) = (dot(&nt, &a).sub(&et), dot(&nt, &b).sub(&et));
    let den = gp.sub(&gq);
    let x = vadd(&vscale(&a, &den), &vscale(&vsub(&b, &a), &gp));
    let (nc, ec) = big_plane(c);
    dot(&nc, &x).sub(&ec.mul(&den)).sign() * den.sign()
}

fn big_tpi_side(planes: &[[Point; 3]; 3], c: &[Point; 3]) -> i32 {
    let [(n1, e1), (n2, e2), (n3, e3)] = planes.each_ref().map(big_plane);
    let delta = dot(&n1, &cross(&n2, &n3));
    let x = vadd(&vadd(&vscale(&cross(&n2, &n3), &e1), &vscale(&cross(&n3, &n1), &e2)), &vscale(&cross(&n1, &n2), &e3));
    let (nc, ec) = big_plane(c);
    dot(&nc, &x).sub(&ec.mul(&delta)).sign() * delta.sign()
}

fn plane(t: &[Point; 3]) -> Plane {
    Plane::of(&t[0], &t[1], &t[2]).unwrap()
}

fn random_point(rng: &mut Rng) -> Point {
    [0; 3].map(|_| rng.range(0, S + 1))
}

fn random_triangle(rng: &mut Rng) -> [Point; 3] {
    loop {
        let t = [random_point(rng), random_point(rng), random_point(rng)];
        if triangle_normal(&t[0], &t[1], &t[2]) != [0; 3] {
            return t;
        }
    }
}

/// A triangle with corner x and the other corners at random offsets (in the domain).
fn triangle_at(rng: &mut Rng, x: &Point, reach: i64) -> [Point; 3] {
    loop {
        let off = |rng: &mut Rng| x.map(|c| (c + rng.range(-reach, reach + 1)).clamp(0, S));
        let t = [*x, off(rng), off(rng)];
        if triangle_normal(&t[0], &t[1], &t[2]) != [0; 3] {
            return t;
        }
    }
}

#[test]
fn implicit_predicates_match_big_integers() {
    let mut rng = Rng::new(0x1a7e);
    let (mut lpi_filtered, mut tpi_filtered, mut cases) = (0, 0, 0);
    for _ in 0..10_000 {
        let (p, q, t, c) = (random_point(&mut rng), random_point(&mut rng), random_triangle(&mut rng), random_triangle(&mut rng));
        let Some(x) = Lpi::new(&p, &q, &plane(&t)) else { continue };
        let expected = big_lpi_side(&p, &q, &t, &c);
        assert_eq!(x.side_exact(&plane(&c)), expected);
        assert_eq!(x.side(&plane(&c)), expected);
        if let Some(s) = x.side_filter(&plane(&c)) {
            assert_eq!(s, expected);
            lpi_filtered += 1;
        }
        let planes = [random_triangle(&mut rng), random_triangle(&mut rng), random_triangle(&mut rng)];
        let Some(y) = Tpi::new(planes.map(|t| plane(&t))) else { continue };
        let expected = big_tpi_side(&planes, &c);
        assert_eq!(y.side_exact(&plane(&c)), expected);
        assert_eq!(y.side(&plane(&c)), expected);
        if let Some(s) = y.side_filter(&plane(&c)) {
            assert_eq!(s, expected);
            tpi_filtered += 1;
        }
        cases += 1;
    }
    println!("filters decide {lpi_filtered} LPI and {tpi_filtered} TPI of {cases} random cases");
    assert!(lpi_filtered * 100 > 99 * cases && tpi_filtered * 100 > 99 * cases);
    // Constructed zeros: the implicit point is a grid point x; planes through x give 0, planes moved by one unit the
    // side of x.
    for i in 0..10_000 {
        let reach = if i % 2 == 0 { 1 << 20 } else { 1 << 38 };
        let x = [0; 3].map(|_| rng.range(reach + 1, S - reach - 1));
        let w = [0; 3].map(|_| rng.range(-reach / 2, reach / 2));
        let (p, q) = ([0, 1, 2].map(|k| x[k] - w[k]), [0, 1, 2].map(|k| x[k] + w[k]));
        let through = triangle_at(&mut rng, &x, reach);
        let moved = through.map(|v| [v[0] + 1, v[1], v[2]]);
        let t = triangle_at(&mut rng, &x, reach);
        if let Some(l) = Lpi::new(&p, &q, &plane(&t)) {
            assert_eq!(l.side(&plane(&through)), 0);
            assert_eq!(l.side_exact(&plane(&through)), 0);
            assert_eq!(l.side(&plane(&moved)), big_lpi_side(&p, &q, &t, &moved));
            assert_eq!(l.round(0), x);
        }
        let planes = [t, triangle_at(&mut rng, &x, reach), triangle_at(&mut rng, &x, reach)];
        if let Some(y) = Tpi::new(planes.map(|t| plane(&t))) {
            assert_eq!(y.side(&plane(&through)), 0);
            assert_eq!(y.side_exact(&plane(&through)), 0);
            assert_eq!(y.side(&plane(&moved)), big_tpi_side(&planes, &moved));
            assert_eq!(y.round(0), x);
        }
    }
}


/// The exact coordinates of an LPI and of a TPI as big fractions (numerators over one denominator), by the formulas of
/// `predicates::implicit`, in the oracle's integers.
fn big_lpi(p: &Point, q: &Point, t: &[Point; 3]) -> ([Big; 3], Big) {
    let g = |x: &Point| Big::from_i128(tetra::predicates::orient3d_det(&t[0], &t[1], &t[2], x));
    let (gp, gq) = (g(p), g(q));
    let num = [0, 1, 2].map(|i| Big::from_i128(q[i] as i128).mul(&gp).sub(&Big::from_i128(p[i] as i128).mul(&gq)));
    (num, gp.sub(&gq))
}

fn big_tpi(planes: &[[Point; 3]; 3]) -> ([Big; 3], Big) {
    let n: Vec<BigV> = planes.iter().map(|t| common::big::bigv(&triangle_normal(&t[0], &t[1], &t[2]))).collect();
    let e: Vec<Big> = planes.iter().zip(&n).map(|(t, n)| common::big::dot(n, &common::big::bigv(&t[0].map(|c| c as i128)))).collect();
    let crosses = [common::big::cross(&n[1], &n[2]), common::big::cross(&n[2], &n[0]), common::big::cross(&n[0], &n[1])];
    let den = common::big::dot(&n[0], &crosses[0]);
    let num = [0, 1, 2].map(|i| (0..3).fold(Big::zero(), |acc, j| acc.add(&crosses[j][i].mul(&e[j]))));
    (num, den)
}

/// The place is the nearest multiple of 2^-bits to num / den on every axis, ties away from zero: twice the distance
/// |c den - num 2^bits| is at most |den|, and at exactly half the place is the one farther from zero.
fn nearest(place: &Place, (num, den): &([Big; 3], Big), bits: u32, what: &str) {
    let abs = |x: Big| if x.sign() < 0 { x.negated() } else { x };
    let c = common::big::scaled(place.pos(), bits);
    for i in 0..3 {
        let exact = num[i].mul(&common::big::pow2(bits));
        let twice = abs(c[i].mul(den).sub(&exact)).mul(&Big::from_i128(2));
        let room = abs(den.clone()).sub(&twice).sign();
        assert!(room >= 0, "{what}: axis {i} is farther than half a unit");
        if room == 0 {
            assert!(abs(c[i].mul(den)).sub(&abs(exact)).sign() > 0, "{what}: axis {i}, a tie goes away from zero");
        }
    }
}

#[test]
fn implicit_points_round_below_the_grid() {
    // T5.17c1: an LPI and a TPI rounded to the grid 2^-bits, for bits from 0 to 200, against the exact coordinates in
    // the oracle's integers; at 0 bits the point is `round(0)`, and a point whose exact place is a grid point is
    // that point at every depth.
    let mut rng = Rng::new(0x517c);
    let (mut deep, mut ties) = (0, 0);
    for round in 0..3_000 {
        let bits = [0, 1, 7, 8, 16, 40, 64, 100, 200][round % 9];
        let (p, q, t) = (random_point(&mut rng), random_point(&mut rng), random_triangle(&mut rng));
        if let Some(x) = Lpi::new(&p, &q, &plane(&t)) {
            // An LPI between far points may lie outside the cube: only its coordinates are rounded here.
            let place = x.round_below(bits);
            nearest(&place, &big_lpi(&p, &q, &t), bits, &format!("LPI, {bits} bits"));
            deep += place.pos().is_deep() as u32;
            if bits == 0 && x.round(0).iter().all(|c| c.unsigned_abs() < 1 << 61) {
                assert_eq!(place, Place::Grid(x.round(0)));
            }
        }
        let planes = [random_triangle(&mut rng), random_triangle(&mut rng), random_triangle(&mut rng)];
        if let Some(y) = Tpi::new(planes.map(|t| plane(&t))) {
            let place = y.round_below(bits);
            nearest(&place, &big_tpi(&planes), bits, &format!("TPI, {bits} bits"));
            deep += place.pos().is_deep() as u32;
        }
        // A point whose exact place is a grid point: the midpoint m of two points of the doubled lattice an odd
        // step apart, met by a plane through m across their line. Every depth gives m.
        let a = random_point(&mut rng).map(|c| c / 4);
        let d = [2 * rng.range(1, 1000) + 1, -(2 * rng.range(1, 1000) + 1), 2 * rng.range(0, 1000) + 1];
        let (a2, b2) = (a.map(|c| 2 * c), [0, 1, 2].map(|k| 2 * (a[k] + d[k])));
        let m = [0, 1, 2].map(|k| a2[k] + d[k]);
        let across = [m, [m[0] + 2 * d[1], m[1] - 2 * d[0], m[2]], [m[0], m[1] + 2 * d[2], m[2] - 2 * d[1]]];
        let inside = |x: &Point| x.iter().all(|c| (0..=S).contains(c));
        if [a2, b2].iter().chain(&across).all(inside)
            && let Some(x) = Lpi::new(&a2, &b2, &plane(&across))
        {
            assert_eq!(x.round_below(bits), Place::Grid(m));
            ties += 1;
        }
    }
    println!("{deep} rounded points below the grid, {ties} exact midpoints");
    assert!(deep > 3_000 && ties > 100, "{deep} deep, {ties} midpoints");
}

// ---------------------------------------------------------------------------------------------------------------
// Sharing components (T6.3c, K48).

/// A prepared surface moved by d (a multiple of Q keeps it on the lattice, and rounding commutes with it).
fn shifted(s: &Surface, d: Point) -> Surface {
    let mut s = s.clone();
    for v in &mut s.vertices {
        (0..3).for_each(|k| v[k] += d[k]);
    }
    for f in &mut s.facets {
        f.offset += (0..3).map(|k| f.normal[k] * d[k] as i128).sum::<i128>();
    }
    s
}

#[test]
fn components_are_intersected_alone() {
    // One component: the scene's own arrangement; every object alone: its own surface on the first grid.
    for (name, objects) in crossing_scenes().into_iter().chain(touching_pairs()) {
        let owned = surfaces_of(&objects);
        let surfaces: Vec<&Surface> = owned.iter().collect();
        let boxes = object_boxes(&surfaces);
        let all = |_: u32| true;
        assert_eq!(components(&boxes, 0..surfaces.len() as u32, &all), vec![(0..surfaces.len() as u32).collect::<Vec<_>>()], "{name}");
        assert_eq!(intersect_parts(&surfaces).unwrap(), intersect(&surfaces).unwrap(), "{name}");
        for (o, s) in surfaces.iter().enumerate() {
            let alone = intersect_component(&surfaces, &[o as u32]).unwrap();
            assert_eq!(alone, intersect(&[*s]).unwrap(), "{name}: object {o} alone");
        }
        // Counted surfaces give the same arrangement, and the representation of an object nothing cuts is the
        // surface given itself, not a copy of it (T6.6c).
        let counted: Vec<Arc<Surface>> = owned.iter().cloned().map(Arc::new).collect();
        let refs: Vec<&Arc<Surface>> = counted.iter().collect();
        let arr = intersect(&refs).unwrap();
        assert_eq!(arr, intersect(&surfaces).unwrap(), "{name}: counted surfaces");
        for (o, rep) in arr.representations.iter().enumerate() {
            assert_eq!(Arc::ptr_eq(&rep.surface, &counted[o]), rep.cut.is_empty(), "{name}: object {o} shares its surface if nothing cuts it");
            let alone = intersect_component(&refs, &[o as u32]).unwrap();
            assert!(Arc::ptr_eq(&alone.representations[0].surface, &counted[o]), "{name}: object {o} alone is its surface");
        }
    }
    // A mixed scene: a crossing scene in the middle of the cube, a touching pair near a corner and the near
    // coincidence (k = 4) near the opposite corner. Each component keeps its own path and grid.
    let (name, objects) = crossing_scenes().into_iter().find(|(n, _)| n == "cylinder through a box").unwrap();
    let middle = surfaces_of(&objects);
    let corner = |p: Point| p.map(|c| c - C);
    let pair = [
        grid_surface("p", &grid_box([C; 3], [C + 8 * Q; 3]), &HEX, corner([1 << 28; 3])),
        grid_surface("q", &grid_box([C + 8 * Q, C + 2 * Q, C + 2 * Q], [C + 12 * Q, C + 6 * Q, C + 6 * Q]), &HEX, corner([1 << 28; 3])),
    ];
    let near = near_coincidence().map(|s| shifted(&s, [(S / 2) - (1 << 28); 3]));
    let owned: Vec<Surface> = middle.iter().chain(&pair).chain(&near).cloned().collect();
    let surfaces: Vec<&Surface> = owned.iter().collect();
    let boxes = object_boxes(&surfaces);
    let all = |_: u32| true;
    let parts = components(&boxes, 0..surfaces.len() as u32, &all);
    assert_eq!(parts, vec![vec![0, 1], vec![2, 3], vec![4, 5]], "{name}: three components");
    let arr = intersect_parts(&surfaces).unwrap();
    assert_eq!(arr.k, 4, "the finest grid of the components");
    let mut points = 0;
    for part in &parts {
        let alone: Vec<&Surface> = part.iter().map(|&o| surfaces[o as usize]).collect();
        let own = intersect(&alone).unwrap();
        points += own.points.len();
        for (i, &o) in part.iter().enumerate() {
            assert_eq!(arr.representations[o as usize].surface, own.representations[i].surface, "object {o}: its component's representation");
            assert_eq!(arr.representations[o as usize].cut, own.representations[i].cut, "object {o}");
        }
        assert_eq!(arr.curves.iter().filter(|c| part.contains(&c.objects[0])).count(), own.curves.len(), "{part:?}: the curves");
        assert_eq!(arr.shared_facets.iter().filter(|f| part.contains(&f.owners[0].0)).count(), own.shared_facets.len(), "{part:?}: the shared facets");
    }
    assert_eq!(arr.points.len(), points, "the components' points");
    assert!(arr.points.windows(2).all(|w| w[0].kind < w[1].kind), "the points by their kinds");
    for (o, rep) in arr.representations.iter().enumerate() {
        for &p in rep.point_of.iter().filter(|&&p| p != u32::MAX) {
            assert!(arr.points[p as usize].kind.objects().contains(&(o as u32)) || matches!(arr.points[p as usize].kind, PointKind::Vertex { .. }), "object {o}: point {p}");
        }
    }
    assert!(!arr.shared_facets.is_empty() && !arr.curves.is_empty(), "the pair touches, the cylinder crosses");
    // The whole scene as one takes the contact path and the finest grid everywhere: the crossing changes.
    let whole = intersect(&surfaces).unwrap();
    assert_eq!(whole.k, 4);
    assert!((0..2).any(|o| whole.representations[o].surface != arr.representations[o].surface), "the whole scene's path and grid reach the cylinder");
    assert_eq!(intersect_parts(&surfaces).unwrap(), arr, "deterministic");
}
