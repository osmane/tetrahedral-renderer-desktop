//! A shell compared with another one part by part (T1.26b of this repository; docs/mimari/yerinde-tasima.md "3.2"). A
//! part is a facet of the object's posed surface (`whole`); the part of a shell's triangle is the facet of its input
//! triangle. A part that did not change has the same triangles, points and turn, in both shells: its facets (the
//! edge-connected kept triangles of the part, `intersect::gap::assemble`) are then the same too, and they may stay in
//! the mesh while the others are placed again. A change of the cut along an edge two parts share changes the triangles
//! of both: the triangulation of a facet takes its neighbours' corners inside their common edges (`intersect::enveloped`),
//! so no rule beside the comparison is needed. A pure function of the surfaces.

use std::collections::BTreeMap;

use crate::grid::Point;
use crate::surface::Surface;

/// What of an old shell a new one keeps (`shell_parts`), by the facets and vertices of both.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellParts {
    /// For each facet of the new shell: the facet of the old one with the same triangles (a facet of a part that did not
    /// change), or None.
    pub kept: Vec<Option<u32>>,
    /// For each vertex of the new shell: the vertex of the old one at its point if a kept facet holds it, or None.
    pub vertices: Vec<Option<u32>>,
    /// The facets of the old shell in the parts that changed (they leave), ascending.
    pub gone: Vec<u32>,
    /// The facets of the old shell in the parts that did not change (they stay), ascending.
    pub stay: Vec<u32>,
}

impl ShellParts {
    /// Every facet of both shells is kept: the shells are the same up to their numbering.
    pub fn all_kept(&self) -> bool {
        self.gone.is_empty() && self.kept.iter().all(Option::is_some)
    }

    /// No facet is kept: the new shell has nothing of the old one in the parts that did not change.
    pub fn none_kept(&self) -> bool {
        self.stay.is_empty()
    }
}

/// The triangles of a part in the old shell and in the new one.
type PartTriangles = (Vec<[Point; 3]>, Vec<[Point; 3]>);

/// A triangle by its points from the least on, keeping its turn.
fn key(s: &Surface, t: u32) -> [Point; 3] {
    let p = s.triangles[t as usize].map(|v| s.vertices[v as usize]);
    let k = (0..3).min_by_key(|&i| p[i]).expect("a triangle has corners");
    [p[k], p[(k + 1) % 3], p[(k + 2) % 3]]
}

/// The triangles of a facet of `s` by their keys, sorted.
fn facet_keys(s: &Surface, f: usize) -> Vec<[Point; 3]> {
    let mut keys: Vec<[Point; 3]> = s.facets[f].triangles.iter().map(|&t| key(s, t)).collect();
    keys.sort_unstable();
    keys
}

/// The parts of the facets of shell `s`, by the part of each input triangle.
fn parts_of(s: &Surface, part: &BTreeMap<u32, u32>) -> Vec<u32> {
    s.facets.iter().map(|f| part[&s.input_triangle[f.triangles[0] as usize]]).collect()
}

/// The old shell `old` and the new shell `new` of the object whose posed surface is `whole`, compared part by part.
/// Costs the triangles of both and a sort of each part's.
pub fn shell_parts(whole: &Surface, old: &Surface, new: &Surface) -> ShellParts {
    // The part of each input triangle.
    let part: BTreeMap<u32, u32> = whole.input_triangle.iter().copied().zip(whole.facet_of.iter().copied()).collect();
    let (old_parts, new_parts) = (parts_of(old, &part), parts_of(new, &part));
    // The triangles of each part in both shells, sorted.
    let mut by_part: BTreeMap<u32, PartTriangles> = BTreeMap::new();
    for (f, &p) in old_parts.iter().enumerate() {
        by_part.entry(p).or_default().0.extend(facet_keys(old, f));
    }
    for (f, &p) in new_parts.iter().enumerate() {
        by_part.entry(p).or_default().1.extend(facet_keys(new, f));
    }
    let same: BTreeMap<u32, bool> = by_part
        .into_iter()
        .map(|(p, (mut a, mut b))| {
            a.sort_unstable();
            b.sort_unstable();
            (p, a == b)
        })
        .collect();
    // The old facets of the parts that did not change, by their triangles; each new facet of those parts finds its own.
    let old_facets: BTreeMap<Vec<[Point; 3]>, u32> = (0..old.facets.len()).filter(|&f| same[&old_parts[f]]).map(|f| (facet_keys(old, f), f as u32)).collect();
    let mut out = ShellParts { kept: vec![None; new.facets.len()], vertices: vec![None; new.vertices.len()], ..ShellParts::default() };
    let mut found = vec![false; old.facets.len()];
    for f in 0..new.facets.len() {
        if same[&new_parts[f]] {
            let g = *old_facets.get(&facet_keys(new, f)).expect("a part that did not change has the same facets");
            out.kept[f] = Some(g);
            found[g as usize] = true;
        }
    }
    debug_assert!((0..old.facets.len()).all(|f| found[f] == same[&old_parts[f]]), "every old facet of a part that did not change is kept");
    for f in 0..old.facets.len() as u32 {
        if same[&old_parts[f as usize]] { out.stay.push(f) } else { out.gone.push(f) }
    }
    // The vertices the kept facets hold, by their points.
    let old_vertex: BTreeMap<Point, u32> = old.vertices.iter().enumerate().map(|(v, &p)| (p, v as u32)).collect();
    for (f, kept) in out.kept.iter().enumerate() {
        if kept.is_none() {
            continue;
        }
        for &t in &new.facets[f].triangles {
            for v in new.triangles[t as usize] {
                out.vertices[v as usize] = Some(old_vertex[&new.vertices[v as usize]]);
            }
        }
    }
    out
}
