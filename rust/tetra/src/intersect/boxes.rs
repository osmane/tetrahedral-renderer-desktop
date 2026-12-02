//! The persistent box index of the objects (T6.3b, docs/mimari/olcek.md "5. Kalıcı kaba eleme"): each object's
//! integer bounding box in a dynamic box tree. Setting (inserting or moving) and removing a box costs O(log n): a leaf
//! goes next to the leaf whose way grows the boxes least and the tree is kept balanced by rotations (heights of
//! siblings differ by at most one). A query visits only the subtrees whose box meets the query box. The tree's shape
//! depends on the order of the changes; a query's answer does not: the ids, ascending.

use super::bvh::Aabb;

const NONE: u32 = u32::MAX;

#[derive(Clone, Debug)]
struct Node {
    bounds: Aabb,
    parent: u32,
    /// The children of an inner node; NONE for a leaf.
    left: u32,
    right: u32,
    /// 0 for a leaf.
    height: u32,
    /// The id a leaf holds.
    item: u32,
}

/// Boxes by id (ids are small integers: the index is a vector by id).
#[derive(Clone, Debug)]
pub struct BoxIndex {
    nodes: Vec<Node>,
    free: Vec<u32>,
    root: u32,
    /// The leaf of each id; NONE where the id has no box.
    leaf: Vec<u32>,
    len: usize,
}

impl Default for BoxIndex {
    fn default() -> Self {
        Self::new()
    }
}

/// The surface area of a box; it only steers where a leaf goes.
fn area(b: &Aabb) -> i128 {
    let d = [0, 1, 2].map(|k| (b.hi[k] - b.lo[k]) as i128);
    d[0] * d[1] + d[1] * d[2] + d[2] * d[0]
}

impl BoxIndex {
    pub fn new() -> Self {
        Self { nodes: Vec::new(), free: Vec::new(), root: NONE, leaf: Vec::new(), len: 0 }
    }

    /// The number of ids with a box.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The box of an id.
    pub fn get(&self, id: u32) -> Option<&Aabb> {
        match self.leaf.get(id as usize) {
            Some(&n) if n != NONE => Some(&self.nodes[n as usize].bounds),
            _ => None,
        }
    }

    /// The height of the tree (0 for one box or none).
    pub fn height(&self) -> u32 {
        if self.root == NONE { 0 } else { self.nodes[self.root as usize].height }
    }

    /// Gives id the box b: inserts it, or moves it if it has another. O(log n).
    pub fn set(&mut self, id: u32, b: Aabb) {
        if self.get(id) == Some(&b) {
            return;
        }
        self.remove(id);
        if self.leaf.len() <= id as usize {
            self.leaf.resize(id as usize + 1, NONE);
        }
        let leaf = self.alloc(Node { bounds: b, parent: NONE, left: NONE, right: NONE, height: 0, item: id });
        self.leaf[id as usize] = leaf;
        self.len += 1;
        self.insert_leaf(leaf);
    }

    /// Takes the box of id out; false if it had none. O(log n).
    pub fn remove(&mut self, id: u32) -> bool {
        let Some(&leaf) = self.leaf.get(id as usize).filter(|&&n| n != NONE) else { return false };
        self.leaf[id as usize] = NONE;
        self.len -= 1;
        self.remove_leaf(leaf);
        self.free.push(leaf);
        true
    }

    /// Appends to `out` the ids whose closed box meets the closed box `query` (touching counts), ascending.
    pub fn query(&self, query: &Aabb, out: &mut Vec<u32>) {
        let start = out.len();
        if self.root == NONE {
            return;
        }
        let mut stack = vec![self.root];
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n as usize];
            if !node.bounds.meets(query) {
                continue;
            }
            if node.left == NONE {
                out.push(node.item);
            } else {
                stack.push(node.right);
                stack.push(node.left);
            }
        }
        out[start..].sort_unstable();
    }

    fn alloc(&mut self, node: Node) -> u32 {
        match self.free.pop() {
            Some(n) => {
                self.nodes[n as usize] = node;
                n
            }
            None => {
                self.nodes.push(node);
                (self.nodes.len() - 1) as u32
            }
        }
    }

    fn is_leaf(&self, n: u32) -> bool {
        self.nodes[n as usize].left == NONE
    }

    /// Puts the leaf next to a leaf, descending into the child whose box grows least (a leaf child: the area of the
    /// new parent), then refits and balances its ancestors. Pairing with a leaf changes the height of one slot by one,
    /// which one rotation per ancestor repairs: siblings' heights stay within one and the height within 1.44 log2 n.
    fn insert_leaf(&mut self, leaf: u32) {
        if self.root == NONE {
            self.root = leaf;
            self.nodes[leaf as usize].parent = NONE;
            return;
        }
        let b = self.nodes[leaf as usize].bounds;
        let mut at = self.root;
        while !self.is_leaf(at) {
            let node = &self.nodes[at as usize];
            let cost = |c: u32| {
                let n = &self.nodes[c as usize];
                let grown = area(&n.bounds.join(&b));
                if n.left == NONE { grown } else { grown - area(&n.bounds) }
            };
            let (l, r) = (node.left, node.right);
            at = if cost(l) <= cost(r) { l } else { r };
        }
        let sibling = at;
        let old_parent = self.nodes[sibling as usize].parent;
        let bounds = self.nodes[sibling as usize].bounds.join(&b);
        let height = self.nodes[sibling as usize].height + 1;
        let parent = self.alloc(Node { bounds, parent: old_parent, left: sibling, right: leaf, height, item: NONE });
        self.replace_child(old_parent, sibling, parent);
        self.nodes[sibling as usize].parent = parent;
        self.nodes[leaf as usize].parent = parent;
        self.refit_from(parent);
    }

    /// Takes the leaf out: its sibling takes its parent's place, then the ancestors are refitted and balanced.
    fn remove_leaf(&mut self, leaf: u32) {
        if leaf == self.root {
            self.root = NONE;
            return;
        }
        let parent = self.nodes[leaf as usize].parent;
        let grand = self.nodes[parent as usize].parent;
        let p = &self.nodes[parent as usize];
        let sibling = if p.left == leaf { p.right } else { p.left };
        self.replace_child(grand, parent, sibling);
        self.nodes[sibling as usize].parent = grand;
        self.free.push(parent);
        if grand != NONE {
            self.refit_from(grand);
        }
    }

    /// In `parent` (the root if NONE), `child` becomes `by`.
    fn replace_child(&mut self, parent: u32, child: u32, by: u32) {
        if parent == NONE {
            self.root = by;
            return;
        }
        let p = &mut self.nodes[parent as usize];
        if p.left == child {
            p.left = by;
        } else {
            p.right = by;
        }
    }

    /// Balances, then refits the height and box of `n` and of each of its ancestors.
    fn refit_from(&mut self, mut n: u32) {
        while n != NONE {
            n = self.balance(n);
            let (l, r) = (self.nodes[n as usize].left, self.nodes[n as usize].right);
            let (bl, br) = (self.nodes[l as usize].bounds, self.nodes[r as usize].bounds);
            let height = 1 + self.nodes[l as usize].height.max(self.nodes[r as usize].height);
            let node = &mut self.nodes[n as usize];
            node.bounds = bl.join(&br);
            node.height = height;
            n = node.parent;
        }
    }

    /// One rotation at the inner node a if its children's heights differ by more than one: the higher child c takes
    /// a's place and a takes the lower of c's children. Returns the node now in a's place.
    fn balance(&mut self, a: u32) -> u32 {
        if self.is_leaf(a) {
            return a;
        }
        let (b, c) = (self.nodes[a as usize].left, self.nodes[a as usize].right);
        let h = |s: &Self, n: u32| s.nodes[n as usize].height as i64;
        let balance = h(self, c) - h(self, b);
        if balance.abs() <= 1 {
            return a;
        }
        // The higher child `up` rises; `stay` is a's other child.
        let (up, stay, up_is_right) = if balance > 1 { (c, b, true) } else { (b, c, false) };
        let (f, g) = (self.nodes[up as usize].left, self.nodes[up as usize].right);
        let parent = self.nodes[a as usize].parent;
        self.nodes[up as usize].left = a;
        self.nodes[up as usize].parent = parent;
        self.nodes[a as usize].parent = up;
        self.replace_child(parent, a, up);
        // `up` keeps its higher child; a takes the lower one in `up`'s old slot.
        let (keep, give) = if h(self, f) > h(self, g) { (f, g) } else { (g, f) };
        self.nodes[up as usize].right = keep;
        if up_is_right {
            self.nodes[a as usize].right = give;
        } else {
            self.nodes[a as usize].left = give;
        }
        self.nodes[give as usize].parent = a;
        let (bs, bg, bk) = (self.nodes[stay as usize].bounds, self.nodes[give as usize].bounds, self.nodes[keep as usize].bounds);
        let ha = 1 + h(self, stay).max(h(self, give)) as u32;
        self.nodes[a as usize].bounds = bs.join(&bg);
        self.nodes[a as usize].height = ha;
        let hu = 1 + (ha as i64).max(h(self, keep)) as u32;
        self.nodes[up as usize].bounds = self.nodes[a as usize].bounds.join(&bk);
        self.nodes[up as usize].height = hu;
        up
    }

    /// The tree's invariants (for tests): parent links, leaves of the ids, heights, boxes that are the joins of the
    /// children's, siblings' heights within one.
    pub fn audit(&self) -> Result<(), String> {
        let mut leaves = 0;
        if self.root != NONE {
            if self.nodes[self.root as usize].parent != NONE {
                return Err("the root has a parent".into());
            }
            let mut stack = vec![self.root];
            while let Some(n) = stack.pop() {
                let node = &self.nodes[n as usize];
                if node.left == NONE {
                    leaves += 1;
                    if node.height != 0 || self.leaf.get(node.item as usize) != Some(&n) {
                        return Err(format!("leaf {n} of id {} is not the id's leaf", node.item));
                    }
                    continue;
                }
                let (l, r) = (&self.nodes[node.left as usize], &self.nodes[node.right as usize]);
                if l.parent != n || r.parent != n {
                    return Err(format!("a child of node {n} has another parent"));
                }
                if node.height != 1 + l.height.max(r.height) || l.height.abs_diff(r.height) > 1 {
                    return Err(format!("node {n} has height {} over {} and {}", node.height, l.height, r.height));
                }
                if node.bounds != l.bounds.join(&r.bounds) {
                    return Err(format!("node {n}'s box is not its children's"));
                }
                stack.push(node.left);
                stack.push(node.right);
            }
        }
        if leaves != self.len || self.leaf.iter().filter(|&&n| n != NONE).count() != self.len {
            return Err(format!("{leaves} leaves for {} ids", self.len));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    fn random_box(rng: &mut Rng) -> Aabb {
        let lo = [0; 3].map(|_| rng.range(0, 1000));
        Aabb { lo, hi: [0, 1, 2].map(|k| lo[k] + rng.range(0, 80)) }
    }

    #[test]
    fn queries_find_exactly_the_boxes_that_meet_after_any_changes() {
        let mut rng = Rng::new(17);
        let mut index = BoxIndex::new();
        let mut boxes: Vec<Option<Aabb>> = vec![None; 300];
        for round in 0..3000 {
            let id = rng.below(300) as u32;
            if rng.below(4) == 0 {
                assert_eq!(index.remove(id), boxes[id as usize].take().is_some());
            } else {
                let b = random_box(&mut rng);
                index.set(id, b);
                boxes[id as usize] = Some(b);
            }
            if round % 100 == 0 {
                index.audit().unwrap();
            }
            let q = random_box(&mut rng);
            let mut found = vec![u32::MAX];
            index.query(&q, &mut found);
            let expected: Vec<u32> =
                std::iter::once(u32::MAX).chain((0..300u32).filter(|&i| boxes[i as usize].is_some_and(|b| b.meets(&q)))).collect();
            assert_eq!(found, expected, "round {round}");
        }
        index.audit().unwrap();
        assert_eq!(index.len(), boxes.iter().flatten().count());
        for (id, b) in boxes.iter().enumerate() {
            assert_eq!(index.get(id as u32), b.as_ref());
        }
        // Balanced (the audit checks the siblings): the height of an AVL tree.
        let n = index.len() as f64;
        assert!((index.height() as f64) <= 1.45 * (n + 2.0).log2(), "height {} for {n} boxes", index.height());
    }

    #[test]
    fn sorted_insertions_stay_balanced_and_touching_boxes_meet() {
        let mut index = BoxIndex::new();
        for i in 0..1024u32 {
            let x = i as i64 * 10;
            index.set(i, Aabb { lo: [x, 0, 0], hi: [x + 10, 10, 10] });
        }
        index.audit().unwrap();
        assert!(index.height() <= 15, "height {}", index.height());
        let mut found = Vec::new();
        index.query(&Aabb { lo: [20, 5, 5], hi: [20, 5, 5] }, &mut found);
        assert_eq!(found, vec![1, 2]);
        for i in 0..1024u32 {
            assert!(index.remove(i));
        }
        assert!(index.is_empty() && index.height() == 0);
        index.audit().unwrap();
        found.clear();
        index.query(&Aabb { lo: [0; 3], hi: [100; 3] }, &mut found);
        assert!(found.is_empty());
        assert!(!index.remove(3));
    }
}
