//! The oracle of a world whose mesh depends on its history (docs/mimari/yerel-guncelleme.md "8."): a world that
//! rebuilt its mesh from the same objects and poses. The two hold the same arrangement, overlaps and contacts; the views
//! of two cameras (each visible facet named by its owners' representation facets, the corners by their mesh-independent
//! keys; two edge keys naming one plane through the eye are equal, K24) and 10³ vertex pairs held by stable keys are the
//! same. Shared by `local.rs` (steps) and `loading.rs` (adding and removing objects).

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

use tetra::audit;
use tetra::grid::Point;
use tetra::intersect::{arrange, object_boxes};
use tetra::predicates::deep::orient3d;
use tetra::surface::Surface;
use tetra::mesh::VertexId;
use tetra::rng::Rng;
use tetra::visibility::{Camera, Eye, CornerKey, Frustum, PartView, PlaneKey, Visibility};
use tetra::world::{VertexKey, World, find_contacts, find_overlaps};

pub const PAIRS: usize = 1000;

/// A corner of a visible ring without what names it in one mesh only (`PlaneKey::Other`), and its position.
pub type Corner = (CornerKey, [f64; 3]);

/// A camera view independent of the mesh: for each visible facet (its owners' representation facets), the owners
/// with their sides and the rings.
pub type View = BTreeMap<Vec<(u32, u32)>, (Vec<(u32, bool)>, Vec<Vec<Corner>>)>;

fn plain(key: PlaneKey) -> PlaneKey {
    match key {
        PlaneKey::Other(_) => PlaneKey::Other(0),
        k => k,
    }
}

/// The view of a camera at `eye` looking at `target` (grid coordinates).
pub fn view_of(w: &World, view: &mut PartView, eye: VertexId, target: [f64; 3], what: &str) -> View {
    let mesh = w.mesh();
    let e = mesh.pos(eye).to_f64();
    let look = [0, 1, 2].map(|k| target[k] - e[k]);
    let up = if look[0].abs() + look[1].abs() < 1e-9 * look[2].abs() { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let camera = Camera { eye: Eye::Vertex(eye), frustum: Frustum::from_view(look, up, PI / 3.0, 1.5).unwrap() };
    let stats = view.view(mesh, &camera).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(stats.unresolved, 0, "{what}: {stats:?}");
    let mut sources: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
    for (o, p) in w.placements().iter().enumerate() {
        for (f, &id) in p.facets.iter().enumerate() {
            sources.entry(id).or_default().push((o as u32, f as u32));
        }
    }
    let mut out = View::new();
    for part in view.parts() {
        let rings = part
            .rings
            .iter()
            .map(|ring| {
                ring.iter()
                    .map(|c| {
                        let key = match c.key {
                            CornerKey::Planes([a, b]) => {
                                let (a, b) = (plain(a), plain(b));
                                CornerKey::Planes([a.min(b), a.max(b)])
                            }
                            k => k,
                        };
                        (key, c.position)
                    })
                    .collect()
            })
            .collect();
        let previous = out.insert(sources[&part.facet].clone(), (part.owners.clone(), rings));
        assert!(previous.is_none(), "{what}: facet {} twice", part.facet);
    }
    out
}

/// What names the corners of a view in the world `w` from the grid point `eye`: two corner keys are the same if they
/// are equal or differ only by `PlaneKey::Edge` keys that name one plane through the eye, the eye and the four ends of
/// the two edges in one plane (exact; K20, K24, docs/bulgular/B-4.md). Which of such edges names a ring edge depends on
/// the silhouettes the flood traced, and so on the mesh.
pub struct Names<'a> {
    pub world: &'a World,
    pub eye: Point,
}

impl Names<'_> {
    fn ends(&self, k: PlaneKey) -> Option<[Point; 2]> {
        let PlaneKey::Edge { object, ends } = k else { return None };
        let p = self.world.placements().get(object as usize)?;
        Some(ends.map(|i| *self.world.mesh().position(p.vertices[i as usize])))
    }

    fn one_plane(&self, a: PlaneKey, b: PlaneKey) -> bool {
        a == b
            || match (self.ends(a), self.ends(b)) {
                (Some([p, q]), Some([r, t])) => orient3d(&self.eye, &p, &q, &r) == 0 && orient3d(&self.eye, &p, &q, &t) == 0,
                _ => false,
            }
    }

    fn alike(&self, a: CornerKey, b: CornerKey) -> bool {
        match (a, b) {
            (CornerKey::Planes([a0, a1]), CornerKey::Planes([b0, b1])) => {
                a == b || self.one_plane(a0, b0) && self.one_plane(a1, b1) || self.one_plane(a0, b1) && self.one_plane(a1, b0)
            }
            (a, b) => a == b,
        }
    }

    fn same_corner(&self, a: &Corner, b: &Corner) -> bool {
        (0..3).all(|k| (a.1[k] - b.1[k]).abs() <= 1.0) && self.alike(a.0, b.0)
    }

    /// Two rings are the same up to their starting corner.
    fn same_ring(&self, a: &[Corner], b: &[Corner]) -> bool {
        a.len() == b.len() && (0..a.len()).any(|r| (0..a.len()).all(|i| self.same_corner(&a[(i + r) % a.len()], &b[i])))
    }
}

/// Two views are the same: the same facets with the same owners, each ring of one matched by a ring of the other (its
/// corners named alike: `Names`).
pub fn same_view(a: &View, b: &View, names: &Names, what: &str) {
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>(), "{what}: the visible facets");
    for (facet, (owners, rings)) in a {
        let (other_owners, other_rings) = &b[facet];
        assert_eq!(owners, other_owners, "{what}: facet {facet:?}");
        assert_eq!(rings.len(), other_rings.len(), "{what}: facet {facet:?}: {rings:?} / {other_rings:?}");
        let mut used = vec![false; rings.len()];
        for ring in rings {
            let found = (0..other_rings.len()).find(|&j| !used[j] && names.same_ring(ring, &other_rings[j]));
            let j = found.unwrap_or_else(|| panic!("{what}: facet {facet:?}: ring {ring:?} not in {other_rings:?}"));
            used[j] = true;
        }
    }
}

/// The centroid of an object's representation (grid coordinates).
pub fn centroid(w: &World, o: u32) -> [f64; 3] {
    let v = &w.representation(o).vertices;
    v.iter().fold([0.0; 3], |acc, p| [0, 1, 2].map(|k| acc[k] + p[k] as f64 / v.len() as f64))
}

/// The objects the mesh holds: not out of it and not removed (their representations are not empty).
pub fn meshed(w: &World) -> Vec<u32> {
    (0..w.objects().len() as u32).filter(|&o| !w.representation(o).facets.is_empty()).collect()
}

/// The cameras of a comparison: one at the first input vertex both worlds hold of the last object in the mesh,
/// looking at the first one, and one at the first scene point both hold looking at the last object (or at a cube
/// corner when no scene point is in both). Their eyes and targets; none without an object in the mesh.
fn cameras(local: &World, rebuild: &World) -> Vec<(VertexKey, u32)> {
    let meshed = meshed(local);
    let (Some(&first), Some(&last)) = (meshed.first(), meshed.last()) else { return Vec::new() };
    let both = |k: &VertexKey| local.vertex_by_key(*k).is_some() && rebuild.vertex_by_key(*k).is_some();
    let input = (0..local.objects()[last as usize].positions.len() as u32).map(|vertex| VertexKey::Input { object: last, vertex }).find(both);
    let point = (0..local.scene_len() as u32).map(VertexKey::ScenePoint).find(both).unwrap_or(VertexKey::Corner(0));
    input.map(|k| (k, first)).into_iter().chain([(point, last)]).collect()
}

/// 10³ pairs of vertices both worlds hold by stable keys: the same sight in both. Returns the number visible.
pub fn same_pairs(local: &World, rebuild: &World, vis: &mut [Visibility; 2], seed: u64, what: &str) -> u32 {
    let keys: Vec<VertexKey> =
        (0..local.mesh().vertices.len() as VertexId).filter_map(|v| local.vertex_key(v)).filter(|&k| rebuild.vertex_by_key(k).is_some()).collect();
    let mut rng = Rng::new(seed);
    let mut visible = 0;
    for _ in 0..PAIRS {
        let (i, j) = (rng.below(keys.len() as u64) as usize, rng.below(keys.len() as u64 - 1) as usize);
        let (a, b) = (keys[i], keys[if j >= i { j + 1 } else { j }]);
        let sight = |w: &World, vis: &mut Visibility| vis.visible(w.mesh(), w.vertex_by_key(a).unwrap(), w.vertex_by_key(b).unwrap()).unwrap().visible();
        let s = sight(local, &mut vis[0]);
        assert_eq!(s, sight(rebuild, &mut vis[1]), "{what}: {a:?} -> {b:?}");
        visible += s as u32;
    }
    visible
}

/// The world's arrangement and its components are the oracle's (K48, T6.3c2): every sharing component of the surfaces
/// in the mesh (the prepared ones, empty for an object out of it) intersected alone and the results joined. A world in
/// the local mode keeps the ids of its points (T6.5b, K52): the two are compared in the scene's order
/// (`Arrangement::canonical`). An object the gap mode placed with a gap is not in the arrangement (T6.19c).
pub fn same_as_oracle(w: &World, what: &str) {
    let empty = Surface::empty();
    let out: BTreeSet<u32> = w.unmeshed().iter().map(|u| u.object).chain(w.gapped()).collect();
    let surfaces: Vec<&Surface> = w
        .prepared()
        .iter()
        .enumerate()
        .map(|(k, p)| match &p.surface {
            Some(s) if !out.contains(&(k as u32)) => s,
            _ => &empty,
        })
        .collect();
    let (arrangement, components) = arrange(&surfaces, &object_boxes(&surfaces)).unwrap_or_else(|e| panic!("{what}: the oracle: {e}"));
    assert!(w.arrangement().canonical() == arrangement.canonical(), "{what}: the arrangement is not the oracle's");
    assert_eq!(w.components().points(w.arrangement()), arrangement.points.len(), "{what}: the points the world counts");
    assert!(w.components() == &components, "{what}: the components are not the oracle's");
    // The overlaps and contacts the world keeps by component are those of the whole arrangement (T6.3d2).
    assert_eq!(w.overlaps(), find_overlaps(w.arrangement(), w.placements()), "{what}: the overlaps");
    assert_eq!(w.contacts(), find_contacts(w.arrangement()), "{what}: the contacts");
}

/// The local mesh's L2 is clean and the world is the rebuild's: the arrangement, the overlaps, the contacts, the views
/// of the two cameras and 10³ vertex pairs. Returns the visible pairs and the rings of the local views.
pub fn same_as_rebuild(local: &World, rebuild: &World, view: &mut PartView, vis: &mut [Visibility; 2], seed: u64, what: &str) -> (u32, u32) {
    let errors: Vec<String> = audit::errors(&audit::audit(local.mesh(), 2)).iter().map(|v| v.text()).collect();
    assert!(errors.is_empty(), "{what}: {errors:#?}");
    same_as_oracle(local, what);
    same_as_oracle(rebuild, what);
    assert!(local.arrangement().canonical() == rebuild.arrangement().canonical(), "{what}: the representations differ");
    assert_eq!(local.overlaps(), rebuild.overlaps(), "{what}");
    assert_eq!(local.contacts(), rebuild.contacts(), "{what}");
    let mut rings = 0;
    for (eye, target) in cameras(local, rebuild) {
        let what = format!("{what}, eye {eye:?}");
        let views: Vec<View> = [local, rebuild].map(|w| view_of(w, view, w.vertex_by_key(eye).unwrap(), centroid(w, target), &what)).into_iter().collect();
        let at = *local.mesh().pos(local.vertex_by_key(eye).unwrap()).grid().expect("an input vertex lies on the grid");
        same_view(&views[0], &views[1], &Names { world: local, eye: at }, &what);
        rings += views[0].values().map(|(_, r)| r.len() as u32).sum::<u32>();
    }
    (same_pairs(local, rebuild, vis, seed, what), rings)
}
