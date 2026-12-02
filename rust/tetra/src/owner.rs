//! Owner sets and interior filling (T3.3; across other objects T5.2b). docs/mimari/aitlik.md
//!
//! A tet's owner set is the sorted set of objects it lies in, stored as an index into `Mesh::owner_sets` (0 the empty
//! set). Crossing a marked face toggles the owners of that face's facet (`sahip`; docs/mimari/kesin-temas.md "7.").
//! Filling walks only the new object's inside.

use crate::error::MeshError;
use crate::mesh::{Marks, MeshRead, MeshWrite, Neighbor, OpKind, TetId};
use crate::ops::mesh_op;

/// Index of the owner set equal to `set` (sorted), if the table has it. The table holds the distinct sets met so
/// far, so the scan is short.
pub fn owner_index<M: MeshRead>(mesh: &M, set: &[u32]) -> Option<u32> {
    (0..mesh.owner_set_slots() as u32).find(|&s| mesh.owner_set(s) == set)
}

/// The tet on the inner side of marked face i of tet t for `object`, an owner of the face's facet: the side that
/// object's outward normal does not point to (docs/mimari/aitlik.md "İç taraf"). None if the face is not marked, the
/// object does not own its facet or the records are inconsistent.
pub fn inner_tet<M: MeshRead>(mesh: &M, t: TetId, i: usize, object: u32) -> Option<TetId> {
    let r = mesh.tet(t);
    let facet = mesh.facet_get(u32::try_from(r.mark(i)).ok()?)?;
    let apex = mesh.pos(r.vertex(i));
    match (facet.side_of(object, apex)?, r.neighbor(i)) {
        (-1, _) => Some(t),
        (1, Neighbor::Tet(u)) => Some(u),
        _ => None,
    }
}

/// What a filling did: the tets filled, the other objects whose walls it crossed (ascending), and the owner set just
/// outside the object at the face it started from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filled {
    pub tets: u32,
    pub crossed: Vec<u32>,
    pub outside: Vec<u32>,
}

/// Fills the inside of `object` once all its facets are marked (docs/mimari/aitlik.md "Doldurma"): a breadth-first
/// search from the object's inner tet at the marked face (t, i) that does not cross the faces of facets the object
/// owns; every tet reached gets its owner set with the object added (one `fill` operation). The inside of a closed
/// connected surface is connected, so one start reaches all of it. The search crosses the walls of other objects
/// (K16, docs/mimari/ic-ice-gecme.md "6."): where it does, they cross the object or lie inside it, and it reports
/// them.
///
/// Reaching a cube face means the marks do not close the object: `sahip`.
pub fn fill<M: MeshWrite>(mesh: &mut M, object: u32, (t, i): (TetId, usize)) -> Result<Filled, MeshError> {
    let start = inner_tet(mesh, t, i, object).ok_or_else(|| MeshError::new("sahip", format!("face {i} of tet {t} has no inner side")))?;
    let outer = match mesh.tet(t).neighbor(i) {
        Neighbor::Tet(u) if start == t => u,
        _ => t,
    };
    // Across a facet the object shares, the other owners' walls lie there too: the set just outside the object's own
    // wall has them toggled back (docs/mimari/kesin-temas.md "7.": across a facet of two boxes face to face the set is
    // the other box's, just outside the first it is empty).
    let mut outside = mesh.owner_set(mesh.tet(outer).owner()).to_vec();
    for &(o, _) in &mesh.facet(mesh.tet(t).mark(i) as u32).owners {
        if o != object {
            match outside.binary_search(&o) {
                Ok(at) => {
                    outside.remove(at);
                }
                Err(at) => outside.insert(at, o),
            }
        }
    }
    let mut crossed: Vec<u32> = Vec::new();
    let mut seen = Marks::default();
    seen.begin(mesh.tet_slots());
    seen.set(start);
    let mut inside = vec![start];
    let mut next = 0;
    while next < inside.len() {
        let r = *mesh.tet(inside[next]);
        next += 1;
        for k in 0..4 {
            if let Some(facet) = u32::try_from(r.mark(k)).ok().and_then(|m| mesh.facet_get(m)) {
                if facet.owns(object) {
                    continue;
                }
                for &(other, _) in &facet.owners {
                    // An open shell is no wall: what lies beyond it is neither inside it nor around it.
                    if mesh.is_open(other) {
                        continue;
                    }
                    if let Err(at) = crossed.binary_search(&other) {
                        crossed.insert(at, other);
                    }
                }
            }
            match r.neighbor(k) {
                Neighbor::Frame(side) => {
                    return Err(MeshError::new("sahip", format!("the inside of object {object} reaches cube side {side}")));
                }
                Neighbor::Tet(u) => {
                    if !seen.get(u) {
                        seen.set(u);
                        inside.push(u);
                    }
                }
            }
        }
    }
    // The new owner set of each old one: an existing index, or one of the sets this operation appends.
    let mut map: Vec<(u32, Result<u32, usize>)> = Vec::new();
    let mut added: Vec<Vec<u32>> = Vec::new();
    for &u in &inside {
        let old = mesh.tet(u).owner();
        if map.iter().any(|&(o, _)| o == old) {
            continue;
        }
        let mut set = mesh.owner_set(old).to_vec();
        if let Err(at) = set.binary_search(&object) {
            set.insert(at, object);
        }
        let new = match owner_index(mesh, &set) {
            Some(k) => Ok(k),
            None => {
                added.push(set);
                Err(added.len() - 1)
            }
        };
        map.push((old, new));
    }
    mesh_op(
        mesh,
        OpKind::Fill,
        &format!("object {object}: {} tets", inside.len()),
        |_| Ok(()),
        |w, ()| {
            let base: Vec<u32> = added.into_iter().map(|set| w.owner_set_add(set)).collect();
            for &u in &inside {
                let old = w.mesh().tet(u).owner();
                let new = map.iter().find(|&&(o, _)| o == old).unwrap().1;
                w.tet_set_owner(u, new.unwrap_or_else(|k| base[k]));
            }
        },
    )?;
    Ok(Filled { tets: inside.len() as u32, crossed, outside })
}
