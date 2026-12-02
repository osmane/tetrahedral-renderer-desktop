//! The words of the Audit and Statistics panels (T0.8; docs/mimari/kurma-denetim-istatistik.md), in the source
//! project's panel's words (kaynak:web/js/panels.js `showAudit`, `showStats`). The core thread builds the texts;
//! nothing here needs a window.

use std::collections::BTreeMap;

use tetra::audit::Violation;

use crate::lang::Text;
use crate::objects::{ListLine, Look};
use crate::sectors::Sectors;

/// The line of a mesh not audited since it last changed.
pub const NOT_AUDITED: Text = Text::new("Audit not run.", "Denetim koşulmadı.");

/// The violations a list shows, at most; the rest are counted in a last line.
pub const AUDIT_KEEP: usize = 500;

/// An audit's line, whether it found an error (a warning, `kisitli-delaunay` once there are constraints, fails none),
/// and its list: the errors first, then the warnings (yellow).
pub fn audit_words(level: u8, violations: &[Violation]) -> (String, bool, Vec<ListLine>) {
    let at: Vec<(&str, &Violation)> = violations.iter().map(|v| ("", v)).collect();
    let (errors, warnings) = counts(violations);
    (counts_text(level, errors, warnings), errors > 0, violation_lines(&at))
}

/// The audit of a scene of cells (T1.7c2): every cell's mesh at the level. The line counts them all and then each
/// cell's (its errors, and its warnings after a slash if there are any); the list names the cell of each violation,
/// the errors of every cell first.
pub fn cells_audit_words(level: u8, cells: &[Vec<Violation>]) -> (String, bool, Vec<ListLine>) {
    let names: Vec<String> = (0..cells.len()).map(|c| tf!("cell {c}: ", "hücre {c}: ")).collect();
    let at: Vec<(&str, &Violation)> = cells.iter().zip(&names).flat_map(|(list, name)| list.iter().map(move |v| (name.as_str(), v))).collect();
    let all: Vec<(usize, usize)> = cells.iter().map(|list| counts(list)).collect();
    let (errors, warnings) = all.iter().fold((0, 0), |(e, w), &(e2, w2)| (e + e2, w + w2));
    let each: Vec<String> = all.iter().map(|&(e, w)| if warnings > 0 { format!("{e}/{w}") } else { e.to_string() }).collect();
    let line = tf!("{} · per cell: {}", "{} · hücre başına: {}", counts_text(level, errors, warnings), each.join(", "));
    (line, errors > 0, violation_lines(&at))
}

/// The errors and the warnings among violations.
fn counts(violations: &[Violation]) -> (usize, usize) {
    let errors = violations.iter().filter(|v| !v.warning).count();
    (errors, violations.len() - errors)
}

fn counts_text(level: u8, errors: usize, warnings: usize) -> String {
    if warnings > 0 {
        tf!("L{level}: {errors} errors, {warnings} warnings", "L{level}: {errors} hata, {warnings} uyarı")
    } else {
        tf!("L{level}: {errors} violations", "L{level}: {errors} ihlal")
    }
}

/// The lines of violations, each after its prefix: the errors first, then the warnings (yellow); at most `AUDIT_KEEP`,
/// the rest counted.
fn violation_lines(violations: &[(&str, &Violation)]) -> Vec<ListLine> {
    let ordered = violations.iter().filter(|(_, v)| !v.warning).chain(violations.iter().filter(|(_, v)| v.warning));
    let mut lines: Vec<ListLine> = ordered
        .take(AUDIT_KEEP)
        .map(|(prefix, v)| {
            let place: Vec<String> = [v.tet.map(|t| format!("tet {t}")), v.vertex.map(|k| tf!("vertex {k}", "köşe {k}"))].into_iter().flatten().collect();
            let place = if place.is_empty() { String::new() } else { format!(" ({})", place.join(", ")) };
            let text = format!("{prefix}{}{}: {}{place}", if v.warning { t!("warning: ", "uyarı: ") } else { "" }, v.rule, v.message);
            ListLine::new(text, if v.warning { Look::Caution } else { Look::Plain })
        })
        .collect();
    if violations.len() > AUDIT_KEEP {
        lines.push(ListLine::new(tf!("… {} more violations", "… {} ihlal daha", violations.len() - AUDIT_KEEP), Look::Sum));
    }
    lines
}

/// The numbers of the mesh that take a pass over it (`tetra::inspect::stats_json`, the source project's `world_text`
/// kind 2): read from the core's own text, so they are the core's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshStats {
    pub vertices: u64,
    pub edges: u64,
    pub faces: u64,
    pub tets: u64,
    /// Input vertices, edge, facet and volume Steiner points, intersection points.
    pub kinds: [u64; 5],
    pub facets: u64,
    pub segments: u64,
    pub marked: u64,
    pub op_seq: u64,
    pub mesh_version: u64,
    pub mean_degree: f64,
    /// (degree, edges with it), ascending.
    pub degrees: Vec<(u64, u64)>,
    pub digest: String,
    /// The scene points processed and, of them, skipped; the steps applied (the world's).
    pub points: usize,
    pub skipped: usize,
    pub steps: u32,
    /// What the pass took on the core thread, in milliseconds.
    pub took: f64,
    /// A scene of cells (T1.7c2): the numbers of each cell's mesh, the objects each cell holds, and the objects that
    /// entered a cell, left one and were added again since the scene was loaded. Empty for a single world.
    pub cells: Vec<MeshStats>,
    pub held: Vec<usize>,
    pub moved: [u64; 3],
}

impl MeshStats {
    /// The numbers of the world's mesh as the core gives them.
    pub fn of(world: &tetra::world::World) -> Self {
        let t = std::time::Instant::now();
        let json = crate::json::Json::parse(&tetra::inspect::stats_json(world.mesh())).expect("the core writes JSON");
        let n = |key: &str| json.get(key).and_then(crate::json::Json::as_f64).unwrap_or(0.0) as u64;
        let kinds = json.get("vertex_kinds").and_then(crate::json::Json::as_array).unwrap_or(&[]);
        let degrees = match json.get("edge_degrees") {
            Some(crate::json::Json::Object(entries)) => entries.iter().filter_map(|(d, n)| Some((d.parse().ok()?, n.as_f64()? as u64))).collect(),
            _ => Vec::new(),
        };
        Self {
            vertices: n("vertices"),
            edges: n("edges"),
            faces: n("faces"),
            tets: n("tets"),
            kinds: std::array::from_fn(|k| kinds.get(k).and_then(crate::json::Json::as_f64).unwrap_or(0.0) as u64),
            facets: n("facets"),
            segments: n("segments"),
            marked: n("marked_faces"),
            op_seq: n("op_seq"),
            mesh_version: n("mesh_version"),
            mean_degree: json.get("interior_edge_mean_degree").and_then(crate::json::Json::as_f64).unwrap_or(0.0),
            degrees,
            digest: json.get("digest").and_then(crate::json::Json::as_str).unwrap_or("").to_string(),
            points: world.built(),
            skipped: world.skipped(),
            steps: world.steps(),
            took: t.elapsed().as_secs_f64() * 1e3,
            ..Self::default()
        }
    }

    /// The numbers of a scene of cells (T1.7c2): those of every cell's mesh as the core gives them (`of`), their sums
    /// (the operation number is the largest, the mean degree is each cell's alone), the digest of the cells' digests,
    /// the ledger's steps, the objects each cell holds and the transfers.
    pub fn of_cells(cells: &Sectors) -> Self {
        let t = std::time::Instant::now();
        let each: Vec<MeshStats> = cells.worlds().iter().map(MeshStats::of).collect();
        let sum = |f: fn(&MeshStats) -> u64| each.iter().map(f).sum::<u64>();
        let mut degrees: BTreeMap<u64, u64> = BTreeMap::new();
        for (d, n) in each.iter().flat_map(|s| &s.degrees) {
            *degrees.entry(*d).or_default() += n;
        }
        Self {
            vertices: sum(|s| s.vertices),
            edges: sum(|s| s.edges),
            faces: sum(|s| s.faces),
            tets: sum(|s| s.tets),
            kinds: std::array::from_fn(|k| each.iter().map(|s| s.kinds[k]).sum()),
            facets: sum(|s| s.facets),
            segments: sum(|s| s.segments),
            marked: sum(|s| s.marked),
            op_seq: each.iter().map(|s| s.op_seq).max().unwrap_or(0),
            mesh_version: sum(|s| s.mesh_version),
            mean_degree: 0.0,
            degrees: degrees.into_iter().collect(),
            digest: format!("{:016x}", cells.digest()),
            steps: cells.ledger().steps(),
            took: t.elapsed().as_secs_f64() * 1e3,
            held: cells.held(),
            moved: cells.moved(),
            cells: each,
            ..Self::default()
        }
    }

    /// The rows of the Statistics panel, the source project's names and words. In a scene of cells a count is followed
    /// by each cell's, the mean degree is each cell's, and two rows tell the objects each cell holds and the transfers.
    pub fn rows(&self) -> Vec<(&'static str, String)> {
        let [input, edge, facet, volume, crossing] = self.kinds;
        let degrees: Vec<String> = self.degrees.iter().map(|(d, n)| format!("{d}: {n}")).collect();
        let split = !self.cells.is_empty();
        let each = |f: &dyn Fn(&MeshStats) -> String| self.cells.iter().map(f).collect::<Vec<_>>().join(", ");
        let count = |total: u64, f: fn(&MeshStats) -> u64| if split { format!("{total} ({})", each(&|s| f(s).to_string())) } else { total.to_string() };
        let mut rows = vec![
            (t!("Vertices", "Köşe"), count(self.vertices, |s| s.vertices)),
            (t!("Edges", "Kenar"), count(self.edges, |s| s.edges)),
            (t!("Faces", "Yüz"), count(self.faces, |s| s.faces)),
            (t!("Tets", "Tet"), count(self.tets, |s| s.tets)),
            (
                t!("Vertex kinds", "Köşe türleri"),
                tf!(
                    "input {input}, edge Steiner {edge}, facet Steiner {facet}, volume Steiner {volume}, intersection {crossing}",
                    "girdi {input}, kenar ek {edge}, parça ek {facet}, hacim ek {volume}, kesişim {crossing}"
                ),
            ),
            (t!("Facets / constraint edges", "Parça / kısıt kenarı"), format!("{} / {}", self.facets, self.segments)),
            (t!("Marked faces", "İşaretli yüz"), count(self.marked, |s| s.marked)),
            (
                t!("Scene points", "Sahne noktası"),
                if self.skipped > 0 {
                    tf!("{} ({} on a constraint or a vertex, skipped)", "{} ({} kısıtta ya da köşede, atlandı)", self.points, self.skipped)
                } else {
                    self.points.to_string()
                },
            ),
            (t!("Motion steps", "Hareket adımı"), self.steps.to_string()),
            (t!("Last operation", "Son işlem"), count(self.op_seq, |s| s.op_seq)),
            (t!("Mesh version", "Ağ sürümü"), count(self.mesh_version, |s| s.mesh_version)),
            (t!("Inner edge degree (mean)", "İç kenar derecesi (ort.)"), if split { each(&|s| format!("{:.3}", s.mean_degree)) } else { format!("{:.3}", self.mean_degree) }),
            (t!("Edge degree", "Kenar derecesi"), if degrees.is_empty() { "-".into() } else { degrees.join(", ") }),
            (t!("Mesh digest", "Ağ özeti"), self.digest.clone()),
        ];
        if split {
            let held: Vec<String> = self.held.iter().map(usize::to_string).collect();
            let [entered, left, again] = self.moved;
            rows.push((t!("Objects per cell", "Hücre başına nesne"), held.join(", ")));
            rows.push((t!("Transfer", "Aktarım"), tf!("{entered} in, {left} out, {again} added again", "{entered} giriş, {left} çıkış, {again} yeniden ekleme")));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tetra::audit::audit;
    use tetra::scenes::{ObjectKind, SceneKind, object_scene, scene_points};
    use tetra::world::World;

    #[test]
    fn an_audit_lists_its_errors_first_and_its_warnings_after() {
        // A box among scene points: its constraints may leave warnings, none an error.
        let mut world = World::new(1);
        world.add_object(object_scene(ObjectKind::Box, 0, 1).remove(0)).unwrap();
        world.set_scene(scene_points(SceneKind::Random, 200, 0, 1).unwrap()).unwrap();
        world.build(None).unwrap();
        let (line, bad, lines) = audit_words(2, &audit(world.mesh(), 2));
        assert!(!bad && (line == "L2: 0 violations" || line.starts_with("L2: 0 errors, ")), "{line}");
        assert!(lines.iter().all(|l| l.look == Look::Caution && l.text.starts_with("warning: ")), "{lines:?}");
        // A tet turned by hand: its errors are red in the line and come first.
        let mesh = world.mesh_mut();
        let t = mesh.active_tets().next().unwrap();
        let v = mesh.tet(t).vertices();
        mesh.tets[t as usize].set_vertex(2, v[3]);
        mesh.tets[t as usize].set_vertex(3, v[2]);
        let violations = audit(world.mesh(), 2);
        let (line, bad, lines) = audit_words(2, &violations);
        let errors = violations.iter().filter(|v| !v.warning).count();
        assert!(bad && errors > 0 && line.starts_with(&format!("L2: {errors} ")), "{line}");
        assert!(lines[..errors].iter().all(|l| l.look == Look::Plain && !l.text.starts_with("warning: ")));
        assert!(lines[errors..].iter().all(|l| l.look == Look::Caution));
        assert!(lines.iter().any(|l| l.text.starts_with("tet-yonelim: ") && l.text.contains(&format!("(tet {t}"))), "{lines:?}");
        // L1 sees the turned tet too.
        let (line, bad, _) = audit_words(1, &audit(world.mesh(), 1));
        assert!(bad && line.starts_with("L1: "), "{line}");
    }
}
