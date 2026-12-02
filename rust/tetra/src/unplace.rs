//! Taking objects out of the mesh (T5.3b1). docs/mimari/yerel-guncelleme.md "3. Çıkarma".
//!
//! Each object leaves in id order: its inside and its marks (`unfill`), then its share of the constraint records. The
//! vertices go once every object has left: one held by an object that stays keeps its place and loses the removed
//! objects from its owners; a free one is removed (`ops::Remover`), and one that cannot be becomes a residual volume
//! Steiner point (reason 4). The stuck ones are tried again while that removes some; one whose flips stalled is tried
//! again only once its star changed (T6.25b). Points the caller keeps (scene points) stay where they are; one an
//! object absorbed (T5.3b2) loses the removed objects from its owners and is a plain point again without any.
//!
//! Some facets of an open object leave alone (`unplace_facets`; T1.26b of this repository, docs/mimari/yerinde-tasima.md
//! "3.4"): the object stays open with the others, and so do the vertices and Steiner points their triangles hold.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::MeshError;
use crate::mesh::{Marks, MeshRead, MeshWrite, Neighbor, OpKind, TetId, VertexId, VertexKind, VertexRecord, reason};
use crate::ops::{Removal, Remover, mesh_op};
use crate::owner::{inner_tet, owner_index};
use crate::walk::{Walker, edge_ring};

/// What taking the objects out did to their vertices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unplaced {
    /// Vertices removed: by the fill, by flips and the fill, by the cone (docs/mimari/ag-islemleri.md "Köşe silme").
    pub by_fill: u32,
    pub by_flips: u32,
    pub by_cone: u32,
    /// Vertices held by objects that stay (their owners lost the removed objects) or still on a constraint.
    pub kept: Vec<VertexId>,
    /// Vertices that could not be removed: volume Steiner points now, reason 4.
    pub residuals: Vec<VertexId>,
    /// Tets the objects' insides held.
    pub tets: u32,
}

/// Takes the objects out (ascending ids; each with its mesh facets and vertices, as its placement records them).
/// `keep` names vertices that stay whatever happens (the world's scene points; their owners follow). Errors: `sahip`
/// when an object's marks do not close its inside (a broken mesh); the mesh is valid after every operation.
pub fn unplace<M: MeshWrite>(
    mesh: &mut M,
    remover: &mut Remover,
    objects: &[(u32, &[u32], &[VertexId])],
    keep: &dyn Fn(VertexId) -> bool,
) -> Result<Unplaced, MeshError> {
    let removed: BTreeSet<u32> = objects.iter().map(|&(o, _, _)| o).collect();
    // The vertices on the objects' surfaces, read before their facets change.
    let mut candidates: BTreeSet<VertexId> = BTreeSet::new();
    for &(_, facets, vertices) in objects {
        candidates.extend(vertices.iter().copied());
        for &f in facets {
            candidates.extend(mesh.facet(f).triangles.iter().flatten().copied());
        }
    }
    let mut out = Unplaced::default();
    let mut walker = Walker::new(mesh.seed());
    let mut sorted = objects.to_vec();
    sorted.sort_by_key(|&(o, _, _)| o);
    for (object, facets, _) in sorted {
        if mesh.is_open(object) {
            unmark(mesh, &mut walker, object, facets);
        } else {
            out.tets += unfill(mesh, &mut walker, object, facets)?;
        }
        drop_records(mesh, object, facets);
    }
    leave_vertices(mesh, remover, candidates, &removed, keep, &mut out)?;
    Ok(out)
}

/// Takes some facets of the open object `object` out of the mesh (T1.26b of this repository; docs/mimari/yerinde-tasima.md
/// "3.4"): their marks and records, as `unplace` takes them (a segment keeps the wings that still have owners), and the
/// vertices of their triangles that no facet in `stay` (the object's facets that stay) holds. Those vertices lose the
/// object from their owners and go as `unplace`'s do; the object stays open, and the vertices and Steiner points of the
/// facets that stay are where they were. `keep` names the scene points. Fails only as `unplace` does.
pub fn unplace_facets<M: MeshWrite>(
    mesh: &mut M,
    remover: &mut Remover,
    object: u32,
    facets: &[u32],
    stay: &[u32],
    keep: &dyn Fn(VertexId) -> bool,
) -> Result<Unplaced, MeshError> {
    debug_assert!(mesh.is_open(object), "only an open object's facets leave alone");
    let held: BTreeSet<VertexId> = stay.iter().flat_map(|&f| mesh.facet(f).triangles.iter().flatten().copied()).collect();
    let candidates: BTreeSet<VertexId> = facets.iter().flat_map(|&f| mesh.facet(f).triangles.iter().flatten().copied()).filter(|v| !held.contains(v)).collect();
    let mut out = Unplaced::default();
    let mut walker = Walker::new(mesh.seed());
    unmark(mesh, &mut walker, object, facets);
    drop_records(mesh, object, facets);
    leave_vertices(mesh, remover, candidates, &BTreeSet::from([object]), keep, &mut out)?;
    Ok(out)
}

/// The vertices of the facets that left (`candidates`): each loses the objects `removed` from its owners; a free one is
/// removed, one still on a constraint is kept, and the stuck ones are tried again while that removes some; the rest
/// become residual volume Steiner points. `keep` names the scene points, which stay.
fn leave_vertices<M: MeshWrite>(
    mesh: &mut M,
    remover: &mut Remover,
    candidates: BTreeSet<VertexId>,
    removed: &BTreeSet<u32>,
    keep: &dyn Fn(VertexId) -> bool,
    out: &mut Unplaced,
) -> Result<(), MeshError> {
    // The stuck vertices, with the link of a stalled one (`Remover::stalled`): the same star fails the same way.
    let mut stuck: Vec<(VertexId, Option<Vec<[VertexId; 3]>>)> = Vec::new();
    for v in candidates {
        let record = mesh.vertex(v);
        if record.is_free() || record.is_cube_corner() {
            continue;
        }
        let owners: Vec<u32> = mesh.vertex_objects(v).into_iter().filter(|o| !removed.contains(o)).collect();
        if keep(v) {
            // A kept point an object absorbed (T5.3b2) holds the objects that stay, or is a plain point again.
            if owners.is_empty() {
                let plain = VertexRecord::new(VertexKind::Input.flags(), -1, -1, record.born());
                if VertexRecord([-1, record.0[1], record.0[2], record.0[3], record.0[4], record.0[5], record.0[6], record.0[7]]) != plain || mesh.owners_of(v).is_some() {
                    retag(mesh, v, plain, None);
                }
            } else {
                rename(mesh, v, &owners);
                out.kept.push(v);
            }
            continue;
        }
        rename(mesh, v, &owners);
        if !owners.is_empty() {
            out.kept.push(v);
            continue;
        }
        if !try_remove(mesh, remover, v, out)? {
            stuck.push((v, stalled_link(mesh, remover, v)));
        }
    }
    // The stars of the stuck vertices changed as their neighbours left: they are tried again while that helps. A
    // stalled one whose star is the same is not (T6.25b).
    while !stuck.is_empty() {
        let before = stuck.len();
        let mut again = Vec::new();
        for (v, link) in std::mem::take(&mut stuck) {
            if link.as_ref().is_some_and(|l| *l == remover.link_key(mesh, v)) {
                again.push((v, link));
            } else if !try_remove(mesh, remover, v, out)? {
                again.push((v, stalled_link(mesh, remover, v)));
            }
        }
        stuck = again;
        if stuck.len() == before {
            break;
        }
    }
    for (v, _) in stuck {
        let born = mesh.vertex(v).born();
        retag(mesh, v, VertexRecord::new(VertexKind::VolumeSteiner.flags(), -1, reason::RESIDUAL, born), None);
        out.residuals.push(v);
    }
    Ok(())
}

/// The link of a vertex whose last removal stalled (`Remover::stalled`); none if it stopped at the flip budget.
fn stalled_link<M: MeshRead>(mesh: &M, remover: &mut Remover, v: VertexId) -> Option<Vec<[VertexId; 3]>> {
    remover.stalled().then(|| remover.link_key(mesh, v))
}

/// One removal attempt of a vertex that owns nothing; false if it is stuck (`silme-basarisiz`).
fn try_remove<M: MeshWrite>(mesh: &mut M, remover: &mut Remover, v: VertexId, out: &mut Unplaced) -> Result<bool, MeshError> {
    match remover.remove(mesh, v) {
        Ok(Removal::Fill) => out.by_fill += 1,
        Ok(Removal::Flips(_)) => out.by_flips += 1,
        Ok(Removal::Cone(_)) => out.by_cone += 1,
        Err(e) if e.rule == "kose-kisitli" => out.kept.push(v),
        Err(e) if e.rule == "silme-basarisiz" => return Ok(false),
        Err(e) => return Err(e),
    }
    Ok(true)
}

/// Writes the owners of vertex v that stay (ascending): an intersection point names the first three and the side
/// table the rest; an input vertex keeps its source if it stays, else the first that stays takes it (its vertex
/// index unknown here: -1) and the side table holds the others. With none left the vertex owns nothing.
fn rename<M: MeshWrite>(mesh: &mut M, v: VertexId, owners: &[u32]) {
    let record = *mesh.vertex(v);
    let kind = record.kind();
    if mesh.vertex_objects(v) == owners {
        return;
    }
    let mut new = record;
    let side: Vec<u32> = if kind == VertexKind::Intersection as i32 {
        let named: Vec<i32> = (0..3).map(|k| owners.get(k).map_or(-1, |&o| o as i32)).collect();
        new.set_objects([named[0], named[1], named[2]]);
        owners.iter().skip(3).copied().collect()
    } else if kind == VertexKind::Input as i32 && record.source() >= 0 {
        let source = record.source() as u32;
        if owners.contains(&source) {
            owners.iter().copied().filter(|&o| o != source).collect()
        } else {
            new = VertexRecord::new(record.flags(), owners.first().map_or(-1, |&o| o as i32), -1, record.born());
            new.0[0] = record.0[0];
            owners.iter().skip(1).copied().collect()
        }
    } else {
        Vec::new()
    };
    retag(mesh, v, new, (!side.is_empty()).then_some(side));
}

/// Rewrites the record of vertex v (its hint kept) and its side table of owners, in one operation.
fn retag<M: MeshWrite>(mesh: &mut M, v: VertexId, mut record: VertexRecord, owners: Option<Vec<u32>>) {
    record.0[0] = mesh.vertex(v).0[0];
    mesh_op(mesh, OpKind::Constraint, &format!("vertex {v}: record"), |_| Ok(()), |w, ()| w.vertex_rewrite(v, record, owners))
        .expect("a record write has no plan to fail");
}

/// The marked faces of facet f (one side each), by a flood over its faces through their edges.
fn facet_faces<M: MeshRead>(mesh: &M, walker: &mut Walker, f: u32) -> Vec<(TetId, usize)> {
    let mark = f as i32;
    let mut faces: BTreeMap<[VertexId; 3], (TetId, usize)> = BTreeMap::new();
    let mut stack: Vec<[VertexId; 3]> = Vec::new();
    for (a, b, _) in mesh.facet(f).boundary_edges().into_iter().take(1).chain(first_inner_edge(mesh, f)) {
        let Some(t) = walker.find_edge(mesh, a, b) else { continue };
        push_faces_around(mesh, t, a, b, mark, &mut faces, &mut stack);
        if !faces.is_empty() {
            break;
        }
    }
    while let Some(face) = stack.pop() {
        let (t, _) = faces[&crate::mesh::face_key(face)];
        for k in 0..3 {
            let (a, b) = (face[k], face[(k + 1) % 3]);
            push_faces_around(mesh, t, a, b, mark, &mut faces, &mut stack);
        }
    }
    faces.into_values().collect()
}

/// An edge of facet f's triangulation (the first triangle's first edge), for a facet without boundary edges.
fn first_inner_edge<M: MeshRead>(mesh: &M, f: u32) -> Option<(VertexId, VertexId, VertexId)> {
    mesh.facet(f).triangles.first().map(|t| (t[0], t[1], t[2]))
}

/// The faces with `mark` around edge (a, b) (t holds the edge) not met yet.
fn push_faces_around<M: MeshRead>(
    mesh: &M,
    t: TetId,
    a: VertexId,
    b: VertexId,
    mark: i32,
    faces: &mut BTreeMap<[VertexId; 3], (TetId, usize)>,
    stack: &mut Vec<[VertexId; 3]>,
) {
    for u in edge_ring(mesh, t, a, b) {
        let r = mesh.tet(u);
        for i in 0..4 {
            if r.vertex(i) != a && r.vertex(i) != b && r.mark(i) == mark {
                let key = crate::mesh::face_key(r.face(i));
                if let std::collections::btree_map::Entry::Vacant(e) = faces.entry(key) {
                    e.insert((u, i));
                    stack.push(r.face(i));
                }
            }
        }
    }
}

/// Takes `object` out of the owner sets of its inside and out of the owner lists of its facets, in one `unfill`
/// operation (docs/mimari/yerel-guncelleme.md "3." 1.): the inside is found as the filling found it; a facet left
/// without owners loses its marks. Returns the number of tets of the inside.
fn unfill<M: MeshWrite>(mesh: &mut M, walker: &mut Walker, object: u32, facets: &[u32]) -> Result<u32, MeshError> {
    let lost = || MeshError::new("sahip", format!("object {object} has no marked face to start from"));
    let &first = facets.first().ok_or_else(lost)?;
    let (t, i) = *facet_faces(mesh, walker, first).first().ok_or_else(lost)?;
    let start = inner_tet(mesh, t, i, object).ok_or_else(lost)?;
    let mut seen = Marks::default();
    seen.begin(mesh.tet_slots());
    seen.set(start);
    let mut inside = vec![start];
    let mut next = 0;
    while next < inside.len() {
        let u = inside[next];
        next += 1;
        let r = *mesh.tet(u);
        if !mesh.owner_set(r.owner()).contains(&object) {
            return Err(MeshError::new("sahip", format!("tet {u} inside object {object} does not hold it")));
        }
        for k in 0..4 {
            if u32::try_from(r.mark(k)).ok().and_then(|m| mesh.facet_get(m)).is_some_and(|f| f.owns(object)) {
                continue;
            }
            match r.neighbor(k) {
                Neighbor::Frame(side) => return Err(MeshError::new("sahip", format!("the inside of object {object} reaches cube side {side}"))),
                Neighbor::Tet(w) if !seen.get(w) => {
                    seen.set(w);
                    inside.push(w);
                }
                Neighbor::Tet(_) => {}
            }
        }
    }
    let mut own: Vec<u32> = facets.to_vec();
    own.sort_unstable();
    own.dedup();
    // The faces to unmark: those of the facets the object alone owns.
    let mut unmark: Vec<(TetId, usize)> = Vec::new();
    for &f in &own {
        if mesh.facet(f).owners.len() == 1 {
            unmark.extend(facet_faces(mesh, walker, f));
        }
    }
    let mut map: Vec<(u32, Result<u32, usize>)> = Vec::new();
    let mut added: Vec<Vec<u32>> = Vec::new();
    for &u in &inside {
        let old = mesh.tet(u).owner();
        if map.iter().any(|&(o, _)| o == old) {
            continue;
        }
        let set: Vec<u32> = mesh.owner_set(old).iter().copied().filter(|&o| o != object).collect();
        let new = match owner_index(mesh, &set) {
            Some(k) => Ok(k),
            None => {
                added.push(set);
                Err(added.len() - 1)
            }
        };
        map.push((old, new));
    }
    let tets = inside.len() as u32;
    mesh_op(
        mesh,
        OpKind::Unfill,
        &format!("object {object}: {tets} tets, {} faces unmarked", unmark.len()),
        |_| Ok(()),
        |w, ()| {
            for &(t, i) in &unmark {
                w.face_mark(t, i, -1);
            }
            for &f in &own {
                w.facet_leave(f, object);
            }
            let base: Vec<u32> = added.into_iter().map(|set| w.owner_set_add(set)).collect();
            for &u in &inside {
                let old = w.mesh().tet(u).owner();
                let new = map.iter().find(|&&(o, _)| o == old).unwrap().1;
                w.tet_set_owner(u, new.unwrap_or_else(|k| base[k]));
            }
        },
    )?;
    Ok(tets)
}

/// Takes an open object (docs/mimari/yarik.md "5.") out of the owner lists of its facets and unmarks their faces, in
/// one `unfill` operation: it is in no owner set, so no tet changes its set.
fn unmark<M: MeshWrite>(mesh: &mut M, walker: &mut Walker, object: u32, facets: &[u32]) {
    let mut own: Vec<u32> = facets.to_vec();
    own.sort_unstable();
    own.dedup();
    let mut faces: Vec<(TetId, usize)> = Vec::new();
    for &f in &own {
        if mesh.facet(f).owners.len() == 1 {
            faces.extend(facet_faces(mesh, walker, f));
        }
    }
    mesh_op(
        mesh,
        OpKind::Unfill,
        &format!("object {object}: open, {} faces unmarked", faces.len()),
        |_| Ok(()),
        |w, ()| {
            for &(t, i) in &faces {
                w.face_mark(t, i, -1);
            }
            for &f in &own {
                w.facet_leave(f, object);
            }
        },
    )
    .expect("a record write has no plan to fail");
}

/// The object's share of the constraint records (docs/mimari/yerel-guncelleme.md "3." 2.): a segment around its
/// facets keeps the wings that still have owners and goes without any; a facet without owners goes. One `constraint`
/// operation.
fn drop_records<M: MeshWrite>(mesh: &mut M, object: u32, facets: &[u32]) {
    let mut keys: BTreeSet<(VertexId, VertexId)> = BTreeSet::new();
    for &f in facets {
        for (a, b, _) in mesh.facet(f).boundary_edges() {
            keys.insert((a.min(b), a.max(b)));
        }
    }
    let ownerless = |f: u32| mesh.facet_get(f).is_none_or(|x| x.owners.is_empty());
    let mut changes: Vec<((VertexId, VertexId), Vec<u32>)> = Vec::new();
    for key in keys {
        let Some(s) = mesh.segment(key.0, key.1) else { continue };
        let wings: Vec<u32> = s.wings.iter().copied().filter(|&f| !ownerless(f)).collect();
        if wings != s.wings {
            changes.push((key, wings));
        }
    }
    let mut gone: Vec<u32> = facets.iter().copied().filter(|&f| ownerless(f)).collect();
    gone.sort_unstable();
    gone.dedup();
    mesh_op(
        mesh,
        OpKind::Constraint,
        &format!("object {object}: {} segments, {} facets out", changes.len(), gone.len()),
        |_| Ok(()),
        |w, ()| {
            for ((a, b), wings) in changes {
                if wings.is_empty() {
                    w.segment_remove(a, b);
                } else {
                    w.segment_set_wings(a, b, wings);
                }
            }
            for &f in &gone {
                w.facet_remove(f);
            }
        },
    )
    .expect("a record write has no plan to fail");
}
