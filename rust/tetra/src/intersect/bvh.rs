//! Bounding box tree of triangles (docs/mimari/ic-ice-gecme.md "3. Kaba eleme"): integer boxes, median splits along
//! the longest axis of the centres, O(n log n) to build. A query collects the items whose closed box meets a closed box,
//! in tree order; the tree depends only on the boxes, so the order is deterministic.

use crate::grid::Point;

/// A closed integer box: lo <= hi on every axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aabb {
    pub lo: Point,
    pub hi: Point,
}

impl Aabb {
    pub fn of(points: &[Point]) -> Self {
        let mut b = Self { lo: [i64::MAX; 3], hi: [i64::MIN; 3] };
        for p in points {
            b.add(p);
        }
        b
    }

    pub fn add(&mut self, p: &Point) {
        self.lo = [0, 1, 2].map(|k| self.lo[k].min(p[k]));
        self.hi = [0, 1, 2].map(|k| self.hi[k].max(p[k]));
    }

    /// The smallest box holding both.
    pub fn join(&self, other: &Self) -> Self {
        Self { lo: [0, 1, 2].map(|k| self.lo[k].min(other.lo[k])), hi: [0, 1, 2].map(|k| self.hi[k].max(other.hi[k])) }
    }

    /// The closed boxes share a point (touching counts).
    pub fn meets(&self, other: &Self) -> bool {
        (0..3).all(|k| self.lo[k] <= other.hi[k] && other.lo[k] <= self.hi[k])
    }

    /// Twice the centre on an axis.
    fn centre2(&self, k: usize) -> i64 {
        self.lo[k] + self.hi[k]
    }
}

const LEAF: usize = 4;

#[derive(Clone, Debug)]
struct Node {
    bounds: Aabb,
    /// A leaf holds `items[start..start + len]`; an inner node (len 0) has two children.
    start: u32,
    len: u32,
    left: u32,
    right: u32,
}

/// The tree over items 0..n with the given boxes.
#[derive(Clone, Debug, Default)]
pub struct Bvh {
    nodes: Vec<Node>,
    items: Vec<u32>,
    boxes: Vec<Aabb>,
}

impl Bvh {
    pub fn new(boxes: Vec<Aabb>) -> Self {
        let mut tree = Self { nodes: Vec::new(), items: (0..boxes.len() as u32).collect(), boxes };
        if !tree.boxes.is_empty() {
            tree.build(0, tree.items.len());
        }
        tree
    }

    /// The box of all the items, None without items.
    pub fn bounds(&self) -> Option<&Aabb> {
        self.nodes.first().map(|n| &n.bounds)
    }

    pub fn item_box(&self, item: u32) -> &Aabb {
        &self.boxes[item as usize]
    }

    fn build(&mut self, start: usize, end: usize) -> u32 {
        let bounds = self.items[start..end].iter().fold(self.boxes[self.items[start] as usize], |b, &i| b.join(&self.boxes[i as usize]));
        let id = self.nodes.len() as u32;
        self.nodes.push(Node { bounds, start: start as u32, len: (end - start) as u32, left: 0, right: 0 });
        if end - start <= LEAF {
            return id;
        }
        // The longest axis of the centres; median by (centre, item) so that equal centres split deterministically.
        let mut lo = [i64::MAX; 3];
        let mut hi = [i64::MIN; 3];
        for &i in &self.items[start..end] {
            for k in 0..3 {
                let c = self.boxes[i as usize].centre2(k);
                lo[k] = lo[k].min(c);
                hi[k] = hi[k].max(c);
            }
        }
        let axis = (0..3).max_by_key(|&k| (hi[k] - lo[k], std::cmp::Reverse(k))).unwrap();
        let boxes = &self.boxes;
        self.items[start..end].sort_unstable_by_key(|&i| (boxes[i as usize].centre2(axis), i));
        let mid = start + (end - start) / 2;
        let left = self.build(start, mid);
        let right = self.build(mid, end);
        let node = &mut self.nodes[id as usize];
        node.len = 0;
        node.left = left;
        node.right = right;
        id
    }

    /// Appends to `out` every item whose box meets `query`.
    pub fn query(&self, query: &Aabb, out: &mut Vec<u32>) {
        self.visit(|b| b.meets(query), out);
    }

    /// Appends to `out`, in tree order, every item whose box `keep` keeps, entering only the nodes whose boxes it keeps:
    /// `keep` must keep a box that holds a box it keeps.
    pub fn visit(&self, mut keep: impl FnMut(&Aabb) -> bool, out: &mut Vec<u32>) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![0u32];
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n as usize];
            if !keep(&node.bounds) {
                continue;
            }
            if node.len > 0 {
                for &i in &self.items[node.start as usize..(node.start + node.len) as usize] {
                    if keep(&self.boxes[i as usize]) {
                        out.push(i);
                    }
                }
            } else {
                stack.push(node.right);
                stack.push(node.left);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn queries_find_exactly_the_boxes_that_meet() {
        let mut rng = Rng::new(9);
        let boxes: Vec<Aabb> = (0..500)
            .map(|_| {
                let lo = [0; 3].map(|_| rng.range(0, 1000));
                let hi = [0, 1, 2].map(|k| lo[k] + rng.range(0, 60));
                Aabb { lo, hi }
            })
            .collect();
        let tree = Bvh::new(boxes.clone());
        for _ in 0..300 {
            let lo = [0; 3].map(|_| rng.range(0, 1000));
            let q = Aabb { lo, hi: [0, 1, 2].map(|k| lo[k] + rng.range(0, 100)) };
            let mut found = Vec::new();
            tree.query(&q, &mut found);
            found.sort_unstable();
            let expected: Vec<u32> = (0..boxes.len() as u32).filter(|&i| boxes[i as usize].meets(&q)).collect();
            assert_eq!(found, expected);
        }
        // Touching boxes meet.
        let a = Aabb { lo: [0, 0, 0], hi: [1, 1, 1] };
        assert!(a.meets(&Aabb { lo: [1, 1, 1], hi: [2, 2, 2] }));
        assert!(!a.meets(&Aabb { lo: [2, 0, 0], hi: [3, 1, 1] }));
        let mut none = Vec::new();
        Bvh::new(Vec::new()).query(&a, &mut none);
        assert!(none.is_empty());
    }
}
