//! An array that grows by blocks (T6.6d; docs/mimari/bellek.md "1."). The records of a mesh are added one by one and
//! their arrays are its largest: an array that doubled would hold its old and its new copy at once, and up to twice
//! what it uses afterwards. Here a record is never moved once it is in a full block: a block holds `BLOCK` records,
//! every block but the last is full, and record i is at `blocks[i / BLOCK][i % BLOCK]`, so an id stays the record's
//! index (docs/mimari/ag-sozlesmesi.md "Tet"). The first block grows by doubling, for a small mesh to stay small; the
//! later ones are allocated whole. Unused capacity stays below one block.

use std::ops::{Index, IndexMut};

/// The records of a block.
pub const BLOCK: usize = 1 << SHIFT;
const SHIFT: u32 = 10;
/// The first capacity of the first block.
const FIRST: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocks<T> {
    /// `len.div_ceil(BLOCK)` blocks: all full but the last, which is not empty.
    blocks: Vec<Vec<T>>,
    len: usize,
}

impl<T> Default for Blocks<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Blocks<T> {
    pub const fn new() -> Self {
        Self { blocks: Vec::new(), len: 0 }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The records the allocated blocks have room for.
    pub fn capacity(&self) -> usize {
        self.blocks.iter().map(Vec::capacity).sum()
    }

    pub fn get(&self, i: usize) -> Option<&T> {
        self.blocks.get(i >> SHIFT)?.get(i & (BLOCK - 1))
    }

    pub fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.blocks.get_mut(i >> SHIFT)?.get_mut(i & (BLOCK - 1))
    }

    pub fn first(&self) -> Option<&T> {
        self.get(0)
    }

    pub fn last(&self) -> Option<&T> {
        self.blocks.last()?.last()
    }

    /// Takes the last record; a block left empty is freed.
    pub fn pop(&mut self) -> Option<T> {
        let last = self.blocks.last_mut()?;
        let value = last.pop();
        if last.is_empty() {
            self.blocks.pop();
        }
        self.len -= 1;
        value
    }

    /// Exchanges two records.
    pub fn swap(&mut self, a: usize, b: usize) {
        let (low, high) = (a.min(b), a.max(b));
        if low >> SHIFT == high >> SHIFT {
            self.blocks[low >> SHIFT].swap(low & (BLOCK - 1), high & (BLOCK - 1));
        } else {
            let (head, tail) = self.blocks.split_at_mut(high >> SHIFT);
            std::mem::swap(&mut head[low >> SHIFT][low & (BLOCK - 1)], &mut tail[0][high & (BLOCK - 1)]);
        }
    }

    /// Adds a record at the end: no record moves, unless the first block grows.
    pub fn push(&mut self, value: T) {
        let b = self.len >> SHIFT;
        if b == self.blocks.len() {
            self.blocks.push(Vec::new());
        }
        let block = &mut self.blocks[b];
        if block.len() == block.capacity() {
            // A copied array's last block has no room left either (a clone is as large as its records).
            let capacity = block.capacity();
            block.reserve_exact(if b == 0 { capacity.max(FIRST).min(BLOCK - capacity) } else { BLOCK - capacity });
        }
        block.push(value);
        self.len += 1;
    }

    /// Cuts the array to its first `len` records; the blocks past them are freed.
    pub fn truncate(&mut self, len: usize) {
        if len >= self.len {
            return;
        }
        let blocks = len.div_ceil(BLOCK);
        self.blocks.truncate(blocks);
        if let Some(last) = self.blocks.last_mut() {
            last.truncate(len - (blocks - 1) * BLOCK);
        }
        self.len = len;
    }

    /// The records in order, from either end.
    pub fn iter(&self) -> std::iter::Flatten<std::slice::Iter<'_, Vec<T>>> {
        self.blocks.iter().flatten()
    }

    pub fn iter_mut(&mut self) -> std::iter::Flatten<std::slice::IterMut<'_, Vec<T>>> {
        self.blocks.iter_mut().flatten()
    }
}

impl<T> Index<usize> for Blocks<T> {
    type Output = T;

    #[inline]
    fn index(&self, i: usize) -> &T {
        &self.blocks[i >> SHIFT][i & (BLOCK - 1)]
    }
}

impl<T> IndexMut<usize> for Blocks<T> {
    #[inline]
    fn index_mut(&mut self, i: usize) -> &mut T {
        &mut self.blocks[i >> SHIFT][i & (BLOCK - 1)]
    }
}

impl<'a, T> IntoIterator for &'a Blocks<T> {
    type Item = &'a T;
    type IntoIter = std::iter::Flatten<std::slice::Iter<'a, Vec<T>>>;

    fn into_iter(self) -> Self::IntoIter {
        self.blocks.iter().flatten()
    }
}

impl<T> FromIterator<T> for Blocks<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut out = Self::new();
        for value in iter {
            out.push(value);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_keep_their_indices_across_blocks() {
        // Pushes, reads, writes and cuts over several blocks agree with a plain array; the unused capacity stays
        // below a block, and a small array stays small.
        let mut blocks = Blocks::new();
        let mut plain = Vec::new();
        for i in 0..3 * BLOCK + 17 {
            blocks.push(i as u64 * 3);
            plain.push(i as u64 * 3);
            if i == 5 {
                assert_eq!(blocks.capacity(), FIRST, "a small array holds a small block");
            }
            assert!(blocks.capacity() - blocks.len() < BLOCK);
        }
        assert_eq!((blocks.len(), blocks.last()), (plain.len(), plain.last()));
        assert!(blocks.iter().eq(plain.iter()) && (&blocks).into_iter().eq(plain.iter()));
        assert_eq!((blocks.get(BLOCK), blocks.get(plain.len())), (Some(&plain[BLOCK]), None));
        assert!(blocks.iter().rev().eq(plain.iter().rev()));
        blocks[2 * BLOCK] = 7;
        plain[2 * BLOCK] = 7;
        *blocks.get_mut(BLOCK + 1).unwrap() = 9;
        plain[BLOCK + 1] = 9;
        assert!(blocks.get_mut(plain.len()).is_none());
        blocks.iter_mut().for_each(|x| *x += 1);
        plain.iter_mut().for_each(|x| *x += 1);
        // A copy is as large as its records and grows like the array it copies.
        let mut copy = blocks.clone();
        assert!(copy == blocks && copy.capacity() == copy.len());
        copy.push(1);
        assert!(copy.capacity() == 4 * BLOCK && copy.len() == blocks.len() + 1);
        // Exchanges within a block and across blocks, and records taken from the end across a block's start.
        for (a, b) in [(3, 5), (BLOCK - 1, BLOCK), (2 * BLOCK + 7, 9), (4, 4)] {
            blocks.swap(a, b);
            plain.swap(a, b);
        }
        assert!(blocks.iter().eq(plain.iter()) && blocks.first() == plain.first());
        for _ in 0..20 {
            assert_eq!(blocks.pop(), plain.pop());
        }
        assert!(blocks.len() == 3 * BLOCK - 3 && blocks.capacity() == 3 * BLOCK && blocks.iter().eq(plain.iter()));
        for i in 0..20 {
            blocks.push(i);
            plain.push(i);
        }
        for cut in [3 * BLOCK + 17, 3 * BLOCK, 2 * BLOCK + 1, BLOCK, 3, 0] {
            blocks.truncate(cut);
            plain.truncate(cut);
            assert!(blocks.len() == cut && blocks.iter().eq(plain.iter()), "cut to {cut}");
            assert!(blocks.capacity() <= cut.div_ceil(BLOCK) * BLOCK);
            assert_eq!(blocks, plain.iter().copied().collect::<Blocks<u64>>(), "cut to {cut}: equal to the array built anew");
        }
        assert!(blocks.is_empty() && blocks.last().is_none() && blocks.pop().is_none());
    }
}
