//! The words of the objects of a scene (T0.7; docs/mimari/glb-ve-nesneler.md): what the Scene panel's glb load and the
//! Objects panel write of them, in the source project's panel's words (kaynak:web/js/panels.js `objectText`,
//! `placementText`, `sumText`, `listObjects`, `changeText`). The core thread builds the texts; nothing here needs a
//! window.

use tetra::recover::PlacementStats;
use tetra::sectors::GONE;
use tetra::surface::Report;
use tetra::world::{ChangeReport, World};

use crate::bare::Bare;
use crate::log::{Entry, Tone};
use crate::motion::{name, path_name, unmeshed_text};
use crate::sectors::Sectors;
use crate::session::NodeGroup;

/// The objects a list shows a line of each, at most; a scene of more has a line of sums.
pub const LIST_MAX: usize = 30;

/// How a line of the list looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// An object's report.
    Plain,
    /// Its placement, under it.
    Placement,
    /// A report or a placement with a warning (a turned surface, Steiner points past E_UYARI), or a reader's warning
    /// (yellow).
    Caution,
    /// A refused object (red).
    Refused,
    /// The sums of a scene too large to list.
    Sum,
    /// The row of a glb node, a group of parts (K102): the panel opens and closes it; the lines of its parts follow.
    Group,
}

/// A line of a list; the row of a glb group and the lines of its parts carry the group (its place among the session's
/// groups, `Session::groups`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListLine {
    pub text: String,
    pub look: Look,
    pub group: Option<u32>,
}

impl ListLine {
    pub fn new(text: impl Into<String>, look: Look) -> Self {
        Self { text: text.into(), look, group: None }
    }

    /// The line in group g.
    pub fn in_group(self, g: u32) -> Self {
        Self { group: Some(g), ..self }
    }
}

/// The objects in the world that are not removed, by id.
pub fn live(world: &World) -> impl Iterator<Item = u32> + '_ {
    (0..world.objects().len() as u32).filter(|&o| !world.is_removed(o))
}

/// An object's report and placement (that of an object out of the mesh is empty).
fn reports(world: &World, o: u32) -> (&Report, PlacementStats) {
    let stats = world.placements().get(o as usize).map_or_else(PlacementStats::default, |p| p.stats.clone());
    (&world.prepared()[o as usize].report, stats)
}

/// The warnings of objects' reports and placements: a surface that was inward and was turned, Steiner points past
/// E_UYARI (yellow, as the reader's).
pub fn cautions(world: &World, objects: impl IntoIterator<Item = u32>) -> Vec<Entry> {
    let mut entries = Vec::new();
    for o in objects {
        if world.prepared().get(o as usize).is_none() {
            continue;
        }
        let (r, p) = reports(world, o);
        if r.flipped {
            entries.push(Entry::new(Tone::Caution, tf!("{}: inside out, turned", "{}: dış yön tersti, çevrildi", r.name)));
        }
        if p.steiner_warning() {
            entries.push(Entry::new(Tone::Caution, tf!("{}: the Steiner point ratio is over E_UYARI", "{}: ek nokta oranı E_UYARI'yı aşıyor", r.name)));
        }
    }
    entries
}

/// An object's report: its vertices, triangles (the dropped ones), facets and constraint edges; turned, open.
pub fn report_text(r: &Report) -> String {
    let dropped = r.dropped_repeated + r.dropped_collinear;
    let mut text = tf!("{}: {} vertices ({} input), {} triangles", "{}: {} köşe (girdi {}), {} üçgen", r.name, r.welded_vertices, r.input_vertices, r.input_triangles - dropped);
    if dropped > 0 {
        text += &tf!(" ({dropped} dropped)", " ({dropped} atıldı)");
    }
    text += &tf!(", {} facets, {} constraint edges", ", {} parça, {} kısıt kenarı", r.facets, r.segments);
    if r.flipped {
        text += t!("; inside out, turned", "; dış yön tersti, çevrildi");
    }
    if r.open > 0 {
        text += &tf!("; open surface, {} open edges", "; açık yüzey, {} açık kenar", r.open);
    }
    text
}

/// How an object's edges and facets were placed (kaynak:docs/mimari/yuzey-yerlestirme.md "5. İstatistik"); the shared
/// ones were found placed by an earlier object.
pub fn placement_text(p: &PlacementStats) -> String {
    let some = |n: u32, text: String| if n > 0 { text } else { String::new() };
    let steiner = p.edge_steiner + p.facet_steiner;
    tf!(
        "edges: {} present, {} R1, {} R2, {} by splitting{}{}, {} flips; facets: {} / {} present, {} F1 ({} flips), {} F2 ({} points){}; Steiner points: {} edge, {} facet{}; {} tets inside{}",
        "kenarlar: {} kendiliğinden, {} R1, {} R2, {} bölünerek{}{}, {} çevirme; parçalar: {} / {} kendiliğinden, {} F1 ({} çevirme), {} F2 ({} nokta){}; ek nokta: {} kenar, {} parça{}; içte {} tet{}",
        p.natural,
        p.by_flip,
        p.by_flips,
        p.split,
        some(p.later, tf!(", {} later", ", {} sonradan", p.later)),
        some(p.shared_segments, tf!(", {} shared", ", {} ortak", p.shared_segments)),
        p.flips,
        p.facets_natural,
        p.facets,
        p.facets_by_flips,
        p.f1,
        p.facets_split,
        p.f2,
        some(p.shared_facets, tf!(", {} shared", ", {} ortak", p.shared_facets)),
        p.edge_steiner,
        p.facet_steiner,
        some(steiner, tf!(" (depth ≤ {})", " (derinlik ≤ {})", p.max_depth)),
        p.inside_tets,
        if p.steiner_warning() { t!("; the Steiner point ratio is over E_UYARI", "; ek nokta oranı E_UYARI'yı aşıyor") } else { "" },
    )
}

/// The sums of the objects' reports, for a scene too large to list: a shared segment or facet counts with each owner.
pub fn sum_text(reports: &[(&Report, PlacementStats)]) -> String {
    let sum = |pick: &dyn Fn(&(&Report, PlacementStats)) -> u32| reports.iter().map(pick).sum::<u32>();
    let warned = reports.iter().filter(|(_, p)| p.steiner_warning()).count();
    let mut text = tf!(
        "{} objects, in all: {} vertices, {} triangles, {} facets, {} constraint edges; Steiner points: {} edge, {} facet; {} tets inside",
        "{} nesne, toplam: {} köşe, {} üçgen, {} parça, {} kısıt kenarı; ek nokta: {} kenar, {} parça; içte {} tet",
        reports.len(),
        sum(&|(r, _)| r.welded_vertices),
        sum(&|(r, _)| r.input_triangles - r.dropped_repeated - r.dropped_collinear),
        sum(&|(r, _)| r.facets),
        sum(&|(r, _)| r.segments),
        sum(&|(_, p)| p.edge_steiner),
        sum(&|(_, p)| p.facet_steiner),
        sum(&|(_, p)| p.inside_tets),
    );
    if warned > 0 {
        text += &tf!("; the Steiner point ratio is over E_UYARI in {warned} objects", "; {warned} nesnede ek nokta oranı E_UYARI'yı aşıyor");
    }
    text
}

/// An object's two lines: its report and its placement.
pub fn object_lines(world: &World, o: u32) -> Vec<ListLine> {
    let (r, p) = reports(world, o);
    vec![
        ListLine::new(report_text(r), if r.flipped { Look::Caution } else { Look::Plain }),
        ListLine::new(format!("  {}", placement_text(&p)), if p.steiner_warning() { Look::Caution } else { Look::Placement }),
    ]
}

/// The row of a glb group (K102; docs/mimari/girdi-parcalari.md "5."): its parts, the accepted and the refused ones,
/// the turned ones, and those of its objects since removed or now out of the mesh, if any.
pub fn group_text(group: &NodeGroup, removed: impl Fn(u32) -> bool, unmeshed: impl Fn(u32) -> bool) -> String {
    let accepted = group.objects.iter().flatten().count();
    let mut text = tf!("{}: {} parts, {accepted} accepted, {} refused", "{}: {} parça, {accepted} kabul, {} ret", group.name, group.objects.len(), group.objects.len() - accepted);
    let count = |f: &dyn Fn(u32) -> bool| group.objects.iter().flatten().filter(|&&o| f(o)).count();
    let whats = [t!("flipped", "yönü çevrilen"), t!("removed", "çıkarılan"), t!("out of the mesh", "ağ dışı")];
    for (n, what) in [group.turned, count(&removed), count(&unmeshed)].into_iter().zip(whats) {
        if n > 0 {
            text += &format!("; {what} {n}");
        }
    }
    text
}

/// The lines of the objects listed (ascending ids), in the order of the ids, the glb groups among them (K102): a
/// group's row comes where its first object still there would, its listed objects' lines follow it; the rows of the
/// groups with no object left come after. `lines_of` gives an object's lines.
fn grouped(objects: usize, listed: &[u32], groups: &[NodeGroup], gone: impl Fn(u32) -> bool, unmeshed: impl Fn(u32) -> bool, lines_of: impl Fn(u32) -> Vec<ListLine>) -> Vec<ListLine> {
    let mut group_of = vec![u32::MAX; objects];
    for (g, group) in groups.iter().enumerate() {
        for &o in group.objects.iter().flatten().filter(|&&o| (o as usize) < objects) {
            group_of[o as usize] = g as u32;
        }
    }
    let mut shown = vec![false; groups.len()];
    let mut lines = Vec::new();
    let row = |g: u32, lines: &mut Vec<ListLine>, shown: &mut [bool]| {
        shown[g as usize] = true;
        let group = &groups[g as usize];
        lines.push(ListLine::new(group_text(group, &gone, &unmeshed), Look::Group).in_group(g));
        let parts = group.objects.iter().flatten().filter(|o| listed.binary_search(o).is_ok());
        lines.extend(parts.flat_map(|&o| lines_of(o)).map(|l| l.in_group(g)));
    };
    for o in 0..objects as u32 {
        match group_of[o as usize] {
            u32::MAX if listed.binary_search(&o).is_ok() => lines.extend(lines_of(o)),
            u32::MAX => {}
            g if !shown[g as usize] && !gone(o) => row(g, &mut lines, &mut shown),
            _ => {}
        }
    }
    for g in 0..groups.len() as u32 {
        if !shown[g as usize] {
            row(g, &mut lines, &mut shown);
        }
    }
    lines
}

/// The list of the Objects panel: a report line and a placement line of every object in the world, a glb node's under
/// the row of its group (K102), then `extra` (refusals, the reader's warnings). A scene of more than `LIST_MAX` objects
/// has a line of sums instead and the lines of the objects `placed` by the last change (at most `LIST_MAX`; none for a
/// new scene); the rows of the groups stay.
pub fn list(world: &World, groups: &[NodeGroup], extra: Vec<ListLine>, placed: Option<&[u32]>) -> Vec<ListLine> {
    let live: Vec<u32> = live(world).collect();
    let few = live.len() <= LIST_MAX;
    let mut lines = Vec::new();
    if !few {
        let all: Vec<(&Report, PlacementStats)> = live.iter().map(|&o| reports(world, o)).collect();
        lines.push(ListLine::new(sum_text(&all), Look::Sum));
    }
    let listed: Vec<u32> = live.iter().copied().filter(|o| few || placed.is_some_and(|p| p.contains(o))).take(LIST_MAX).collect();
    let unmeshed: Vec<u32> = world.unmeshed().iter().map(|u| u.object).collect();
    lines.extend(grouped(world.objects().len(), &listed, groups, |o| world.is_removed(o), |o| unmeshed.contains(&o), |o| object_lines(world, o)));
    lines.extend(extra);
    lines
}

/// The Objects panel's list of a scene before its tet mesh (T1.38; docs/mimari/agsiz-sahne.md "5."): every object's
/// report (no placement: there is no mesh), a glb node's under the row of its group, then `extra`. A scene of more than
/// `LIST_MAX` objects has a line of sums instead; the rows of the groups stay.
pub fn bare_list(bare: &Bare, extra: Vec<ListLine>) -> Vec<ListLine> {
    let n = bare.len();
    let few = n <= LIST_MAX;
    let mut lines = Vec::new();
    if !few {
        let sum = |pick: &dyn Fn(&Report) -> u32| (0..n as u32).map(|o| pick(&bare.prepared(o).report) as usize).sum::<usize>();
        lines.push(ListLine::new(
            tf!(
                "{n} objects, in all: {} vertices, {} triangles, {} facets, {} constraint edges; tet mesh not built",
                "{n} nesne, toplam: {} köşe, {} üçgen, {} parça, {} kısıt kenarı; tet ağı kurulmadı",
                sum(&|r| r.welded_vertices),
                sum(&|r| r.input_triangles - r.dropped_repeated - r.dropped_collinear),
                sum(&|r| r.facets),
                sum(&|r| r.segments)
            ),
            Look::Sum,
        ));
    }
    let listed: Vec<u32> = if few { (0..n as u32).collect() } else { Vec::new() };
    lines.extend(grouped(n, &listed, bare.groups(), |_| false, |_| false, |o| bare_object_lines(bare, o)));
    lines.extend(extra);
    lines
}

/// An object's line in a scene before its tet mesh: its report.
pub fn bare_object_lines(bare: &Bare, o: u32) -> Vec<ListLine> {
    let r = &bare.prepared(o).report;
    vec![ListLine::new(report_text(r), if r.flipped { Look::Caution } else { Look::Plain })]
}

/// The envelope's warning of a scene before its tet mesh at width w (T1.38d; agsiz-sahne.md "8."), if it holds: how
/// many of its open objects are small beside the envelope and may stay out of the mesh, and the width suggested.
pub fn envelope_text(w: f64, envelope: &crate::bare::Envelope) -> Option<String> {
    let comma = crate::lang::decimal;
    let suggest = envelope.suggest.filter(|&s| s < w).map_or(String::new(), |s| tf!(" Suggested w = {}.", " Önerilen w = {}.", comma(s)));
    envelope.warns().then(|| {
        let are = if envelope.small == 1 { "is" } else { "are" };
        tf!(
            "Envelope w = {}: {2} of {1} open parts {are} small beside the envelope (longest edge ≤ 2w) and may stay out of the mesh.{suggest}",
            "Zarf w = {}: {} açık parçadan {} tanesi zarftan küçük (en uzun kenarı ≤ 2w), ağ dışı kalabilir.{suggest}",
            comma(w),
            envelope.open,
            envelope.small
        )
    })
}

/// The warnings of the reports of a scene before its tet mesh: the surfaces that were inward and were turned.
pub fn bare_cautions(bare: &Bare, objects: impl IntoIterator<Item = u32>) -> Vec<Entry> {
    objects.into_iter().map(|o| &bare.prepared(o).report).filter(|r| r.flipped).map(|r| Entry::new(Tone::Caution, tf!("{}: inside out, turned", "{}: dış yön tersti, çevrildi", r.name))).collect()
}

/// The Objects panel's list in a scene of cells (T1.7a, T1.7c2): every object's report, the single world's (its
/// representation is the same in every cell that holds it), and under it the cells that hold it, the home of its
/// component and its placement in the home's mesh; then `extra`. A scene of more than `LIST_MAX` objects has a line of
/// the cells and a line of sums for each cell instead (the objects it holds with their placements there), and the lines
/// of the objects `placed` by the last change (at most `LIST_MAX`; none for a new scene).
pub fn cell_list(cells: &Sectors, groups: &[NodeGroup], extra: Vec<ListLine>, placed: Option<&[u32]>) -> Vec<ListLine> {
    let ledger = cells.ledger();
    let n = ledger.objects().len() as u32;
    let few = n as usize <= LIST_MAX;
    let mut lines = Vec::new();
    if !few {
        let twice = (0..n).filter(|&o| ledger.held(o).len() > 1).count();
        lines.push(ListLine::new(tf!("{n} objects in {} cells; {twice} objects in more than one cell", "{n} nesne {} hücrede; {twice} nesne birden çok hücrede", ledger.cells()), Look::Sum));
        for (c, world) in cells.worlds().iter().enumerate() {
            let held: Vec<(&Report, PlacementStats)> = ledger.ids(c as u32).iter().enumerate().filter(|&(_, &o)| o != GONE).map(|(l, _)| reports(world, l as u32)).collect();
            lines.push(ListLine::new(tf!("cell {c}: {}", "hücre {c}: {}", sum_text(&held)), Look::Sum));
        }
    }
    let listed: Vec<u32> = (0..n).filter(|o| few || placed.is_some_and(|p| p.contains(o))).take(LIST_MAX).collect();
    let unmeshed: Vec<u32> = ledger.unmeshed().iter().map(|u| u.object).collect();
    lines.extend(grouped(n as usize, &listed, groups, |o| ledger.home(o).is_none(), |o| unmeshed.contains(&o), |o| cell_object_lines(cells, o)));
    lines.extend(extra);
    lines
}

/// An object's two lines in a scene of cells: its report, from the world of its home, and the cells that hold it with
/// its placement there; none for an object no cell holds.
pub fn cell_object_lines(cells: &Sectors, o: u32) -> Vec<ListLine> {
    let ledger = cells.ledger();
    let Some((home, local)) = ledger.home(o).and_then(|h| Some((h, ledger.local(o, h)?))) else { return Vec::new() };
    let (r, p) = reports(&cells.worlds()[home as usize], local);
    let held: Vec<String> = ledger.held(o).iter().map(|&(c, _)| c.to_string()).collect();
    let look = if p.steiner_warning() { Look::Caution } else { Look::Placement };
    vec![
        ListLine::new(report_text(r), if r.flipped { Look::Caution } else { Look::Plain }),
        ListLine::new(tf!("  cell {} (home {home}): {}", "  hücre {} (ev {home}): {}", held.join(", "), placement_text(&p)), look),
    ]
}

/// The warnings of the reports and the placements of objects of a scene of cells (`cautions`), each from the world of
/// its home.
pub fn cell_cautions(cells: &Sectors, objects: impl IntoIterator<Item = u32>) -> Vec<Entry> {
    let ledger = cells.ledger();
    let mut entries = Vec::new();
    for o in objects {
        if let Some(home) = ledger.home(o)
            && let Some(local) = ledger.local(o, home)
        {
            entries.extend(cautions(&cells.worlds()[home as usize], [local]));
        }
    }
    entries
}

/// The refusals of a glb load, and its objects out of the mesh, written one by one at most; the rest are counted by
/// their rule.
pub const REFUSALS_SHOWN: usize = 5;

/// The counts of a glb load (K102; docs/mimari/girdi-parcalari.md "5."): its nodes, objects (the nodes' parts),
/// accepted and refused ones, the parts turned to one orientation and the objects out of the mesh, if any.
pub fn load_text(nodes: usize, objects: usize, refused: usize, turned: usize, unmeshed: usize) -> String {
    let mut text = tf!("{nodes} nodes, {objects} objects, {} accepted, {refused} refused", "{nodes} düğüm, {objects} nesne, {} kabul, {refused} ret", objects - refused);
    if turned > 0 {
        text += &tf!("; flipped {turned}", "; yönü çevrilen {turned}");
    }
    if unmeshed > 0 {
        text += &tf!("; out of the mesh {unmeshed}", "; ağ dışı {unmeshed}");
    }
    text
}

/// Lines of a load, one per object (`<object>: <what>: <rule>: <message>`): every one, or with more than
/// `REFUSALS_SHOWN` the first ones and a line of them all counted by their rule, the most first (`many` names them).
fn capped_lines(items: &[(&str, String)], what: &str, many: &str) -> Vec<String> {
    let mut lines: Vec<String> = items.iter().take(REFUSALS_SHOWN).map(|(name, e)| format!("{name}: {what}: {e}")).collect();
    if items.len() > REFUSALS_SHOWN {
        let mut rules: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for (_, e) in items {
            *rules.entry(e.split_once(": ").map_or(e.as_str(), |(rule, _)| rule)).or_default() += 1;
        }
        let mut rules: Vec<(&str, usize)> = rules.into_iter().collect();
        rules.sort_by_key(|&(rule, n)| (std::cmp::Reverse(n), rule));
        let counted: Vec<String> = rules.iter().map(|(rule, n)| format!("{rule} {n}")).collect();
        lines.push(tf!("… and {} more {many}; all by rule: {}", "… ve {} {many} daha; hepsi kurala göre: {}", items.len() - REFUSALS_SHOWN, counted.join(", ")));
    }
    lines
}

/// The lines of a load's refusals (`<object>: refused: <rule>: <message>`), capped (`REFUSALS_SHOWN`).
pub fn refusal_lines(names: &[String], refused: &[(usize, String)]) -> Vec<String> {
    let items: Vec<(&str, String)> = refused.iter().map(|(k, e)| (names[*k].as_str(), e.clone())).collect();
    capped_lines(&items, t!("refused", "reddedildi"), t!("refused", "ret"))
}

/// The warnings of the objects a load left out of the mesh (`<object>: out of the mesh: <rule>: <message>`), capped
/// (`REFUSALS_SHOWN`).
pub fn unmeshed_entries(world: &World) -> Vec<Entry> {
    let items: Vec<(&str, String)> = world.unmeshed().iter().map(|u| (name(world, u.object), u.error.to_string())).collect();
    capped_lines(&items, t!("out of the mesh", "ağ dışı"), t!("objects out of the mesh", "ağ dışı nesne")).into_iter().map(|line| Entry::new(Tone::Unmeshed, line)).collect()
}

/// The warnings of the nodes whose parts were turned to one orientation.
pub fn turned_cautions<'a>(groups: impl IntoIterator<Item = (&'a str, usize)>) -> Vec<Entry> {
    groups.into_iter().filter(|&(_, turned)| turned > 0).map(|(name, turned)| {
        let were = if turned == 1 { "was" } else { "were" };
        Entry::new(Tone::Caution, tf!("{name}: {turned} parts {were} flipped", "{name}: {turned} parçanın yönü çevrildi"))
    }).collect()
}

/// The path of an object change, its time, the objects it placed again and those out of the mesh after it.
pub fn change_text(world: &World, report: &ChangeReport, ms: f64) -> String {
    let names: Vec<&str> = report.affected.iter().map(|&o| name(world, o)).collect();
    let again = if names.is_empty() { t!("none", "yok").to_string() } else { names.join(", ") };
    tf!("{} · {ms:.1} ms · placed again: {again}{}", "{} · {ms:.1} ms · yeniden yerleşen: {again}{}", path_name(report.path()), unmeshed_text(world, &report.unmeshed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tetra::scenes::{ObjectKind, object_scene};

    #[test]
    fn the_lines_of_a_scene_are_the_source_projects() {
        let mut world = World::new(1);
        for o in object_scene(ObjectKind::BallThroughWall, 0, 1) {
            world.add_object(o).unwrap();
        }
        let (r, _) = reports(&world, 0);
        assert_eq!(report_text(r), "wall: 8 vertices (8 input), 12 triangles, 6 facets, 12 constraint edges");
        // The words of a placement with every part: later and shared edges, shared facets, Steiner points past E_UYARI.
        let p = PlacementStats {
            vertices: 4,
            natural: 9,
            later: 1,
            by_flip: 2,
            by_flips: 3,
            split: 4,
            shared_segments: 5,
            flips: 6,
            facets_natural: 7,
            facets: 12,
            facets_by_flips: 2,
            f1: 3,
            facets_split: 1,
            f2: 2,
            shared_facets: 2,
            edge_steiner: 2,
            facet_steiner: 1,
            max_depth: 3,
            inside_tets: 40,
            ..PlacementStats::default()
        };
        assert_eq!(
            placement_text(&p),
            "edges: 9 present, 2 R1, 3 R2, 4 by splitting, 1 later, 5 shared, 6 flips; facets: 7 / 12 present, 2 F1 (3 flips), 1 F2 (2 points), 2 shared; Steiner points: 2 edge, 1 facet (depth ≤ 3); 40 tets inside; the Steiner point ratio is over E_UYARI"
        );
        assert_eq!(placement_text(&PlacementStats::default()), "edges: 0 present, 0 R1, 0 R2, 0 by splitting, 0 flips; facets: 0 / 0 present, 0 F1 (0 flips), 0 F2 (0 points); Steiner points: 0 edge, 0 facet; 0 tets inside");
        let lines = list(&world, &[], vec![ListLine::new("x: refused: …", Look::Refused)], None);
        assert_eq!(lines.iter().map(|l| l.look).collect::<Vec<_>>(), [Look::Plain, Look::Placement, Look::Plain, Look::Placement, Look::Refused]);
        assert!(lines[2].text.starts_with("ball: 162 vertices (162 input), 320 triangles, ") && lines[3].text.starts_with("  edges: "));
        let change = world.change().unwrap();
        assert!(change_text(&world, change, 1.24).starts_with("local · 1.2 ms · placed again: "), "{}", change_text(&world, change, 1.24));
    }

    #[test]
    fn the_words_of_a_load_count_its_nodes_and_cap_its_refusals() {
        assert_eq!(load_text(2, 2, 0, 0, 0), "2 nodes, 2 objects, 2 accepted, 0 refused");
        assert_eq!(load_text(1, 96, 3, 4, 42), "1 node, 96 objects, 93 accepted, 3 refused; flipped 4; out of the mesh 42");
        let names: Vec<String> = (0..8).map(|k| format!("leaf/{k}")).collect();
        let refused: Vec<(usize, String)> = (0..8).map(|k| (k, if k % 4 == 3 { "bos-yuzey: leaf: no triangle" } else { "karisik-yon: leaf: edge" }.to_string())).collect();
        let lines = refusal_lines(&names, &refused[..5]);
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[3], "leaf/3: refused: bos-yuzey: leaf: no triangle");
        let lines = refusal_lines(&names, &refused);
        assert_eq!(lines.len(), 6);
        assert_eq!(lines[5], "… and 3 more refused; all by rule: karisik-yon 6, bos-yuzey 2");
        let cautions = turned_cautions([("a", 0), ("b", 2), ("c", 1)]);
        assert_eq!(cautions.iter().map(|e| (e.tone, e.text.as_str())).collect::<Vec<_>>(), [(Tone::Caution, "b: 2 parts were flipped"), (Tone::Caution, "c: 1 part was flipped")]);
    }

    #[test]
    fn the_parts_of_a_glb_node_are_listed_under_the_row_of_its_group() {
        let mut world = World::new(1);
        let boxes = (0..3).map(|k| {
            let mut o = object_scene(ObjectKind::Box, 0, 1).remove(0);
            o.name = format!("box-{k}");
            o.positions.iter_mut().for_each(|p| p[0] += 4.0 * k as f64);
            o
        });
        assert!(world.add_objects(boxes.collect()).iter().all(Result::is_ok));
        // Boxes 0 and 2 are parts of one node, with a refused part between them; box 1 is of no node; a node whose
        // only part was refused has a row after the objects.
        let groups = [NodeGroup { name: "pair".into(), objects: vec![Some(0), None, Some(2)], turned: 1 }, NodeGroup { name: "lost".into(), objects: vec![None], turned: 0 }];
        let lines = list(&world, &groups, Vec::new(), None);
        let shape: Vec<(Look, Option<u32>)> = lines.iter().map(|l| (l.look, l.group)).collect();
        let g = |look: Look| (look, Some(0));
        assert_eq!(shape, [g(Look::Group), g(Look::Plain), g(Look::Placement), g(Look::Plain), g(Look::Placement), (Look::Plain, None), (Look::Placement, None), (Look::Group, Some(1))]);
        assert_eq!(lines[0].text, "pair: 3 parts, 2 accepted, 1 refused; flipped 1");
        assert!(lines[1].text.starts_with("box-0: ") && lines[3].text.starts_with("box-2: ") && lines[5].text.starts_with("box-1: "));
        assert_eq!(lines[7].text, "lost: 1 part, 0 accepted, 1 refused");
        // A part removed is counted in its row; the row stays where its first part still there is.
        world.remove_object(0).unwrap();
        let lines = list(&world, &groups, Vec::new(), None);
        assert_eq!((lines[0].text.as_str(), lines[0].look), ("box-1: 8 vertices (8 input), 12 triangles, 6 facets, 12 constraint edges", Look::Plain));
        assert_eq!(lines[2].text, "pair: 3 parts, 2 accepted, 1 refused; flipped 1; removed 1");
        assert!(lines[3].text.starts_with("box-2: ") && lines.len() == 6);
    }

    #[test]
    fn a_large_scene_has_a_line_of_sums_and_the_lines_of_the_objects_placed() {
        let mut world = World::new(1);
        let boxes = (0..31).map(|k| {
            let mut o = object_scene(ObjectKind::Box, 0, 1).remove(0);
            o.name = format!("box-{k}");
            o.positions.iter_mut().for_each(|p| p[0] += 4.0 * k as f64);
            o
        });
        assert!(world.add_objects(boxes.collect()).iter().all(Result::is_ok));
        let lines = list(&world, &[], Vec::new(), None);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].look, Look::Sum);
        assert!(lines[0].text.starts_with("31 objects, in all: 248 vertices, 372 triangles, 186 facets, 372 constraint edges; Steiner points: "), "{}", lines[0].text);
        let placed = list(&world, &[], Vec::new(), Some(&[3, 30]));
        assert_eq!(placed.len(), 5);
        assert!(placed[1].text.starts_with("box-3: ") && placed[3].text.starts_with("box-30: "));
    }
}
