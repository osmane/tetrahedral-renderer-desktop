//! The reading model's load preprocessing (T3.4t1; K132; docs/mimari/okuyan-model-olcek.md "3.1"). Once a scene is
//! loaded its faces are put in an order that keeps near faces near: a face's key is the Morton code of the centre of its
//! box in the cube on the scene's box (the cube's side is the box's longest side), `AXIS_BITS` bits an axis, and the
//! faces are sorted by the key's digits (radix), stably: faces with the same key keep the scene's order. A face's
//! triangles stay side by side, in the scene's order. The triangles in that order are the reading array. Its runs of
//! `Shape::leaf` triangles are the leaf groups; the runs of `Shape::members` groups of a level are the groups of the level
//! above, until a level has at most `Shape::top` groups. Each group has the axis-aligned box of its triangles, found from
//! the bottom up. A group's unit is its box's longest side; the scene's unit is the median of the leaf groups' units: it
//! does not grow with the scene, a block is as many units in a city of 100 blocks as in one of 10 million.
//!
//! It orders and measures; it decides nothing about what is seen (K132). Its work is O(n) in the triangles. The scene's
//! own arrays are only read: the reading order is the model's (`Reading::faces`, `Reading::triangles`), the faces and
//! triangles keep their numbers.
//!
//! Pure as the rest of the core: the units of work go to the caller (`Spread`), on its threads or not. The result does
//! not depend on how they are run (K4): the sort is stable, a box is a minimum and a maximum (a negative zero is read as
//! zero), the median is selected exactly.

use crate::error::MeshError;

/// The bits of a coordinate in a face's key: three of them make a key of 63 bits.
pub const AXIS_BITS: u32 = 21;
/// The faces a unit of work keys or orders.
const FACES_A_UNIT: usize = 1 << 16;
/// The groups a unit of work boxes.
const GROUPS_A_UNIT: usize = 1 << 14;
/// The groups a unit of work counts for the median: its counts are a large array.
const SIDES_A_UNIT: usize = 1 << 18;
/// A digit of the sort and its buckets: 8 passes over a key of 63 bits.
const DIGIT: u32 = 8;
const BUCKETS: usize = 1 << DIGIT;
const PASSES: u32 = (3 * AXIS_BITS).div_ceil(DIGIT);

/// How the reading array is cut into groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// The triangles of a leaf group.
    pub leaf: usize,
    /// The groups of a level in a group of the level above.
    pub members: usize,
    /// The most groups of the top level: the levels go on until one has at most this many.
    pub top: usize,
}

impl Shape {
    /// The window's and the measurement's groups (okuyan-model-olcek.md "3.1").
    pub const STANDARD: Shape = Shape { leaf: 16, members: 16, top: 256 };
}

/// An axis-aligned box: its least corner, then its greatest.
pub type Bounds = [f32; 6];

/// The box of nothing: every corner grows it.
pub const EMPTY: Bounds = [f32::INFINITY, f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];

/// A scene's reading order, its groups and its unit.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// The scene's faces in reading order, by their numbers in the scene.
    pub faces: Vec<u32>,
    /// The scene's triangle at each place of the reading array: the triangles of `faces`, each face's in its order.
    pub triangles: Vec<u32>,
    /// The groups' boxes, a level each: the leaf groups first (group g holds the reading array's triangles from
    /// g × leaf), the top level last. None for a scene without triangles.
    pub levels: Vec<Vec<Bounds>>,
    /// The median of the leaf groups' units (`side`); the scene box's longest side if that is 0, and 1 if that is 0.
    pub unit: f32,
    /// The scene's box: every corner of its triangles; zeros for a scene without triangles.
    pub bounds: Bounds,
}

/// Who runs the units of work: the caller, on its threads or not.
pub trait Spread {
    /// `work` of the units 0..units, its results in the units' order.
    fn map<R: Send>(&mut self, units: usize, work: &(impl Fn(usize) -> R + Sync)) -> Vec<R>;
}

/// Every unit on the calling thread, in order.
pub struct Serial;

impl Spread for Serial {
    fn map<R: Send>(&mut self, units: usize, work: &(impl Fn(usize) -> R + Sync)) -> Vec<R> {
        (0..units).map(work).collect()
    }
}

/// A box's unit: its longest side.
pub fn side(b: &Bounds) -> f32 {
    (b[3] - b[0]).max(b[4] - b[1]).max(b[5] - b[2])
}

/// `b` grown to hold the point `p` (its first three numbers).
fn grow(b: &mut Bounds, p: &[f32]) {
    for k in 0..3 {
        // A negative zero is read as zero: the minimum of the two zeros would depend on their order.
        let x = p[k] + 0.0;
        b[k] = b[k].min(x);
        b[k + 3] = b[k + 3].max(x);
    }
}

/// `b` grown to hold the box `c`.
fn join(b: &mut Bounds, c: &Bounds) {
    for k in 0..3 {
        b[k] = b[k].min(c[k]);
        b[k + 3] = b[k + 3].max(c[k + 3]);
    }
}

/// The bits of a coordinate spread to every third bit.
fn spread3(x: u64) -> u64 {
    let mut x = x & ((1 << AXIS_BITS) - 1);
    x = (x | x << 32) & 0x1f00000000ffff;
    x = (x | x << 16) & 0x1f0000ff0000ff;
    x = (x | x << 8) & 0x100f00f00f00f00f;
    x = (x | x << 4) & 0x10c30c30c30c30c3;
    (x | x << 2) & 0x1249249249249249
}

/// The cube a face's centre is keyed in: the scene box's least corner and the cells an axis over its longest side.
#[derive(Clone, Copy)]
struct Cube {
    least: [f64; 3],
    scale: f64,
}

impl Cube {
    fn of(bounds: &Bounds) -> Cube {
        let side = (0..3).map(|k| bounds[k + 3] as f64 - bounds[k] as f64).fold(0.0, f64::max);
        let scale = if side > 0.0 { (1u64 << AXIS_BITS) as f64 / side } else { 0.0 };
        Cube { least: [0, 1, 2].map(|k| bounds[k] as f64), scale }
    }

    /// The Morton code of a face's box's centre (x in the lowest bit); 0 for a face without triangles.
    fn key(&self, b: &Bounds) -> u64 {
        if b[0] > b[3] {
            return 0;
        }
        let most = ((1u64 << AXIS_BITS) - 1) as f64;
        let q = [0, 1, 2].map(|k| {
            let centre = (b[k] as f64 + b[k + 3] as f64) * 0.5;
            ((centre - self.least[k]) * self.scale).floor().clamp(0.0, most) as u64
        });
        spread3(q[0]) | spread3(q[1]) << 1 | spread3(q[2]) << 2
    }
}

/// The faces of one bucketing pass of the sort: grouped by the pass's digit, each digit's in the order they came.
struct Bucketed {
    items: Vec<(u64, u32)>,
    /// Where each digit's faces start in `items`, and the end.
    starts: Vec<usize>,
}

impl Bucketed {
    fn digit(&self, d: usize) -> &[(u64, u32)] {
        &self.items[self.starts[d]..self.starts[d + 1]]
    }
}

/// The faces of `source`, its slices in order, grouped stably by their digit of pass `pass`.
fn bucket<'a>(source: impl Iterator<Item = &'a [(u64, u32)]> + Clone, pass: u32) -> Bucketed {
    let shift = pass * DIGIT;
    let mut counts = [0usize; BUCKETS];
    for slice in source.clone() {
        for item in slice {
            counts[(item.0 >> shift) as usize & (BUCKETS - 1)] += 1;
        }
    }
    let mut starts = Vec::with_capacity(BUCKETS + 1);
    let mut at = 0;
    for c in counts {
        starts.push(at);
        at += c;
    }
    starts.push(at);
    let mut items = vec![(0u64, 0u32); at];
    let mut next: Vec<usize> = starts[..BUCKETS].to_vec();
    for slice in source {
        for &item in slice {
            let d = (item.0 >> shift) as usize & (BUCKETS - 1);
            items[next[d]] = item;
            next[d] += 1;
        }
    }
    Bucketed { items, starts }
}

/// The faces in the order of their keys, stably: a least-significant-digit radix sort. A pass's units are the digits of
/// the pass before, each reading that digit's faces of every unit before in order, so the order before is kept among
/// equal digits and nothing is copied between passes.
fn sort(keyed: Vec<Vec<(u64, u32)>>, spread: &mut impl Spread) -> Vec<u32> {
    let mut passes = spread.map(keyed.len(), &|u| bucket(std::iter::once(keyed[u].as_slice()), 0));
    drop(keyed);
    for pass in 1..PASSES {
        let before = passes;
        passes = spread.map(BUCKETS, &|d| bucket(before.iter().map(|b| b.digit(d)), pass));
    }
    let parts = spread.map(BUCKETS, &|d| passes.iter().flat_map(|b| b.digit(d).iter().map(|item| item.1)).collect::<Vec<u32>>());
    parts.concat()
}

/// The exact lower median of the units of the boxes (the value of rank (n − 1) / 2), by the bits of the units: a
/// non-negative f32 orders as its bits do. Two counting passes over 16 bits each; none for no boxes.
fn median_side(boxes: &[Bounds], spread: &mut impl Spread) -> Option<f32> {
    if boxes.is_empty() {
        return None;
    }
    let mut rank = (boxes.len() - 1) / 2;
    let high = pick(&count_sides(boxes, None, spread), &mut rank);
    let low = pick(&count_sides(boxes, Some(high), spread), &mut rank);
    Some(f32::from_bits(high << 16 | low))
}

/// How many of the boxes' units have each value of their high 16 bits; with `high`, of their low 16 bits among those
/// whose high bits are `high`.
fn count_sides(boxes: &[Bounds], high: Option<u32>, spread: &mut impl Spread) -> Vec<usize> {
    let parts = spread.map(boxes.len().div_ceil(SIDES_A_UNIT), &|u| {
        let mut c = vec![0u32; 1 << 16];
        for b in &boxes[u * SIDES_A_UNIT..((u + 1) * SIDES_A_UNIT).min(boxes.len())] {
            let bits = side(b).to_bits();
            match high {
                None => c[(bits >> 16) as usize] += 1,
                Some(h) if bits >> 16 == h => c[(bits & 0xffff) as usize] += 1,
                Some(_) => {}
            }
        }
        c
    });
    let mut total = vec![0usize; 1 << 16];
    for part in parts {
        for (t, c) in total.iter_mut().zip(part) {
            *t += c as usize;
        }
    }
    total
}

/// The value whose count holds the rank, the rank left within it.
fn pick(counts: &[usize], rank: &mut usize) -> u32 {
    for (value, &c) in counts.iter().enumerate() {
        if *rank < c {
            return value as u32;
        }
        *rank -= c;
    }
    unreachable!("the rank is below the count")
}

/// The groups of the level above `below`: its runs of `members` boxes, joined.
fn level_above(below: &[Bounds], members: usize, spread: &mut impl Spread) -> Vec<Bounds> {
    let groups = below.len().div_ceil(members);
    let parts = spread.map(groups.div_ceil(GROUPS_A_UNIT), &|u| {
        (u * GROUPS_A_UNIT..((u + 1) * GROUPS_A_UNIT).min(groups))
            .map(|g| {
                let mut b = EMPTY;
                for c in &below[g * members..((g + 1) * members).min(below.len())] {
                    join(&mut b, c);
                }
                b
            })
            .collect::<Vec<Bounds>>()
    });
    parts.concat()
}

/// The reading order of a scene's faces, its groups and its unit (the module's head). `corners`: three a triangle, the
/// scene's triangles in its order, each corner's first three numbers its coordinates (`W` ≥ 3: a corner may carry more).
/// `face_triangles`: where each face's triangles start in the scene's triangles, and their end (from 0, never falling).
/// `okuma-girdisi` for arrays that do not fit together, a coordinate that is not finite or a shape without groups.
pub fn read_order<const W: usize>(corners: &[[f32; W]], face_triangles: &[u32], shape: Shape, spread: &mut impl Spread) -> Result<Reading, MeshError> {
    let wrong = |m: String| Err(MeshError::new("okuma-girdisi", m));
    if W < 3 {
        return wrong(format!("a corner has {W} numbers: three are wanted"));
    }
    if shape.leaf == 0 || shape.members < 2 || shape.top == 0 {
        return wrong(format!("the shape {shape:?}: a leaf group of at least one triangle, at least two members and a top of at least one group are wanted"));
    }
    let (Some(&first), Some(&end)) = (face_triangles.first(), face_triangles.last()) else {
        return wrong("the faces' starts have no end".into());
    };
    if first != 0 || face_triangles.windows(2).any(|w| w[1] < w[0]) || end as usize * 3 != corners.len() {
        return wrong(format!("the faces' starts run from {first} to {end} over {} corners: from 0, never falling, to a third of the corners are wanted", corners.len()));
    }
    let faces = face_triangles.len() - 1;
    if faces >= u32::MAX as usize {
        return wrong(format!("{faces} faces"));
    }
    let face_units = faces.div_ceil(FACES_A_UNIT);
    let unit_faces = |u: usize| u * FACES_A_UNIT..((u + 1) * FACES_A_UNIT).min(faces);
    let face_box = |f: usize| {
        let mut b = EMPTY;
        for corner in &corners[3 * face_triangles[f] as usize..3 * face_triangles[f + 1] as usize] {
            grow(&mut b, corner);
        }
        b
    };
    // The scene's box, and whether every coordinate is finite.
    let boxes = spread.map(face_units, &|u| {
        let range = unit_faces(u);
        let mut b = EMPTY;
        let corners = &corners[3 * face_triangles[range.start] as usize..3 * face_triangles[range.end] as usize];
        let finite = corners.iter().all(|c| c[..3].iter().all(|x| x.is_finite()));
        for corner in corners {
            grow(&mut b, corner);
        }
        (b, finite)
    });
    if boxes.iter().any(|&(_, finite)| !finite) {
        return wrong("a coordinate is not finite".into());
    }
    if end == 0 {
        return Ok(Reading { faces: (0..faces as u32).collect(), triangles: Vec::new(), levels: Vec::new(), unit: 1.0, bounds: [0.0; 6] });
    }
    let mut bounds = EMPTY;
    for (b, _) in &boxes {
        join(&mut bounds, b);
    }
    let cube = Cube::of(&bounds);
    let keyed = spread.map(face_units, &|u| unit_faces(u).map(|f| (cube.key(&face_box(f)), f as u32)).collect::<Vec<_>>());
    let order = sort(keyed, spread);
    // The triangles in reading order.
    let parts = spread.map(face_units, &|u| {
        let range = unit_faces(u);
        order[range].iter().flat_map(|&f| face_triangles[f as usize]..face_triangles[f as usize + 1]).collect::<Vec<u32>>()
    });
    let triangles = parts.concat();
    // The leaf groups' boxes, then the levels above.
    let leaves = triangles.len().div_ceil(shape.leaf);
    let parts = spread.map(leaves.div_ceil(GROUPS_A_UNIT), &|u| {
        (u * GROUPS_A_UNIT..((u + 1) * GROUPS_A_UNIT).min(leaves))
            .map(|g| {
                let mut b = EMPTY;
                for &t in &triangles[g * shape.leaf..((g + 1) * shape.leaf).min(triangles.len())] {
                    for corner in &corners[3 * t as usize..3 * t as usize + 3] {
                        grow(&mut b, corner);
                    }
                }
                b
            })
            .collect::<Vec<Bounds>>()
    });
    let mut levels = vec![parts.concat()];
    while levels.last().is_some_and(|l| l.len() > shape.top) {
        let above = level_above(levels.last().expect("a level"), shape.members, spread);
        levels.push(above);
    }
    let unit = Some(median_side(&levels[0], spread).unwrap_or(0.0)).filter(|&u| u > 0.0).or(Some(side(&bounds)).filter(|&u| u > 0.0)).unwrap_or(1.0);
    Ok(Reading { faces: order, triangles, levels, unit, bounds })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small random number generator for the tests (xorshift).
    struct Xs(u64);

    impl Xs {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn unit(&mut self) -> f32 {
            (self.next() >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    /// A scene of `faces` faces of 1 to 4 triangles, each face's triangles near a random point; some faces share a
    /// point, so keys repeat. Corners carry a fourth number, as the viewer's do.
    fn scene(faces: usize, seed: u64) -> (Vec<[f32; 4]>, Vec<u32>) {
        let mut rng = Xs(seed | 1);
        let (mut corners, mut starts) = (Vec::new(), vec![0u32]);
        let mut last = [0.0f32; 3];
        for f in 0..faces {
            let centre = if f % 7 == 3 { last } else { [rng.unit() * 100.0 - 50.0, rng.unit() * 3.0, rng.unit() * 80.0] };
            last = centre;
            let triangles = 1 + rng.next() % 4;
            for _ in 0..3 * triangles {
                corners.push([centre[0] + rng.unit(), centre[1] + rng.unit(), centre[2] - rng.unit(), 7.0]);
            }
            starts.push((corners.len() / 3) as u32);
        }
        (corners, starts)
    }

    /// The reading by plain means: keys by face, a stable comparison sort, boxes and the median by sorting.
    fn plain(corners: &[[f32; 4]], starts: &[u32], shape: Shape) -> Reading {
        let mut bounds = EMPTY;
        for c in corners {
            grow(&mut bounds, c);
        }
        let cube = Cube::of(&bounds);
        let faces = starts.len() - 1;
        let mut order: Vec<(u64, u32)> = (0..faces)
            .map(|f| {
                let mut b = EMPTY;
                for c in &corners[3 * starts[f] as usize..3 * starts[f + 1] as usize] {
                    grow(&mut b, c);
                }
                (cube.key(&b), f as u32)
            })
            .collect();
        order.sort_by_key(|&(k, _)| k);
        let triangles: Vec<u32> = order.iter().flat_map(|&(_, f)| starts[f as usize]..starts[f as usize + 1]).collect();
        let mut levels: Vec<Vec<Bounds>> = vec![triangles
            .chunks(shape.leaf)
            .map(|run| {
                let mut b = EMPTY;
                for &t in run {
                    for c in &corners[3 * t as usize..3 * t as usize + 3] {
                        grow(&mut b, c);
                    }
                }
                b
            })
            .collect()];
        while levels.last().unwrap().len() > shape.top {
            let above = levels.last().unwrap().chunks(shape.members).map(|run| run.iter().fold(EMPTY, |mut b, c| { join(&mut b, c); b })).collect();
            levels.push(above);
        }
        let mut sides: Vec<f32> = levels[0].iter().map(side).collect();
        sides.sort_by(f32::total_cmp);
        let unit = sides[(sides.len() - 1) / 2];
        Reading { faces: order.into_iter().map(|(_, f)| f).collect(), triangles, levels, unit, bounds }
    }

    /// Every unit on its own thread, started from the last: the result must not change.
    struct Backwards;

    impl Spread for Backwards {
        fn map<R: Send>(&mut self, units: usize, work: &(impl Fn(usize) -> R + Sync)) -> Vec<R> {
            std::thread::scope(|s| {
                let handles: Vec<_> = (0..units).rev().map(|u| s.spawn(move || work(u))).collect();
                let mut results: Vec<R> = handles.into_iter().map(|h| h.join().expect("a unit ends")).collect();
                results.reverse();
                results
            })
        }
    }

    #[test]
    fn the_keys_interleave_the_axes() {
        assert_eq!(spread3(0b111), 0b1001001);
        assert_eq!(spread3((1 << AXIS_BITS) - 1), 0x1249249249249249);
        let cube = Cube { least: [0.0; 3], scale: 1.0 };
        assert_eq!(cube.key(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), 0b001);
        assert_eq!(cube.key(&[0.0, 1.0, 0.0, 0.0, 1.0, 0.0]), 0b010);
        assert_eq!(cube.key(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]), 0b100);
        assert_eq!(cube.key(&EMPTY), 0);
    }

    #[test]
    fn a_small_scene_reads_as_by_plain_means() {
        for (faces, seed) in [(1, 3), (2, 5), (40, 7), (1000, 11)] {
            let (corners, starts) = scene(faces, seed);
            for shape in [Shape::STANDARD, Shape { leaf: 4, members: 2, top: 3 }, Shape { leaf: 1, members: 3, top: 1 }] {
                let got = read_order(&corners, &starts, shape, &mut Serial).unwrap();
                assert_eq!(got, plain(&corners, &starts, shape), "{faces} faces, {shape:?}");
                assert!(got.levels.last().unwrap().len() <= shape.top);
            }
        }
    }

    #[test]
    fn many_units_read_as_by_plain_means_on_any_threads() {
        // More faces than a unit keys and more groups than a unit boxes.
        let (corners, starts) = scene(150_000, 13);
        let shape = Shape { leaf: 2, members: 4, top: 64 };
        let serial = read_order(&corners, &starts, shape, &mut Serial).unwrap();
        assert_eq!(serial, plain(&corners, &starts, shape));
        assert_eq!(read_order(&corners, &starts, shape, &mut Backwards).unwrap(), serial);
        assert!(serial.levels.len() >= 4);
    }

    #[test]
    fn equal_keys_keep_the_scenes_order_and_empty_faces_come_first() {
        // Faces 0, 2 and 3 at the same place, face 1 elsewhere, face 4 without triangles.
        let tri = |x: f32| [[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 1.0, 0.0]];
        let corners: Vec<[f32; 3]> = [tri(5.0), tri(0.0), tri(5.0), tri(5.0)].concat();
        let starts = [0, 1, 2, 3, 4, 4];
        let r = read_order(&corners, &starts, Shape::STANDARD, &mut Serial).unwrap();
        assert_eq!(r.faces, vec![4, 1, 0, 2, 3]);
        assert_eq!(r.triangles, vec![1, 0, 2, 3]);
        assert_eq!(r.levels, vec![vec![[0.0, 0.0, 0.0, 6.0, 1.0, 0.0]]]);
        assert_eq!(r.unit, 6.0);
    }

    #[test]
    fn the_unit_does_not_grow_with_the_scene() {
        // The same block, repeated on a grid of k × k: the unit is the block's whatever k is.
        let block = |x: f32, z: f32| -> Vec<[f32; 3]> { (0..16).flat_map(|t| [[x, 0.0, z], [x + 1.0, t as f32 * 0.1, z], [x, 0.0, z + 1.0]]).collect() };
        let mut units = Vec::new();
        for k in [3, 30] {
            let corners: Vec<[f32; 3]> = (0..k * k).flat_map(|i| block((i % k) as f32 * 4.0, (i / k) as f32 * 4.0)).collect();
            let starts: Vec<u32> = (0..=k * k).map(|i| 16 * i as u32).collect();
            units.push(read_order(&corners, &starts, Shape::STANDARD, &mut Serial).unwrap().unit);
        }
        assert_eq!(units, vec![1.5, 1.5]);
    }

    #[test]
    fn wrong_arrays_are_refused() {
        let corners = [[0.0f32; 3]; 6];
        for starts in [&[][..], &[1, 2][..], &[0, 2, 1][..], &[0, 1][..]] {
            assert_eq!(read_order(&corners, starts, Shape::STANDARD, &mut Serial).unwrap_err().rule, "okuma-girdisi");
        }
        let mut bad = corners;
        bad[4][1] = f32::NAN;
        assert_eq!(read_order(&bad, &[0, 2], Shape::STANDARD, &mut Serial).unwrap_err().rule, "okuma-girdisi");
        assert_eq!(read_order(&corners, &[0, 2], Shape { leaf: 16, members: 1, top: 4 }, &mut Serial).unwrap_err().rule, "okuma-girdisi");
        let two: [[f32; 2]; 3] = [[0.0; 2]; 3];
        assert_eq!(read_order(&two, &[0, 1], Shape::STANDARD, &mut Serial).unwrap_err().rule, "okuma-girdisi");
        let empty = read_order::<3>(&[], &[0, 0], Shape::STANDARD, &mut Serial).unwrap();
        assert_eq!((empty.faces, empty.levels.len(), empty.unit), (vec![0], 0, 1.0));
    }
}
