//! The Motion panel's work that needs no window (kaynak:docs/mimari/hareket.md "7.", kaynak:docs/mimari/goruntuleyici.md
//! "Paneller"): the pose of the sliders, the circle "Oynat" moves an object along, and the words of the result lines
//! and of the log. The angles are input: the viewer builds the quaternion as the source project's panel does, and the
//! core poses, rounds and decides (K6). The texts are the source project's panel's.

use std::collections::VecDeque;

use tetra::scenes::axis_angle;
use tetra::sectors::Ledger;
use tetra::world::{ComponentReport, Overlap, OverlapChange, OverlapEvent, Relation, Rung, StepReport, Unmeshed, UpdateMode, World};
use tetra::world::Pose;

use crate::log::{Entry, Tone};

/// The sliders of a pose: the translation in world units along x, y and z, then the turns about x, y and z in
/// degrees.
pub type Sliders = [f64; 6];

/// The sliders of the rest pose.
pub const REST: Sliders = [0.0; 6];

/// The degrees "Oynat" goes along its circle and turns about the vertical in a frame.
pub const PLAY_TURN: f64 = 3.0;

/// The steps the mean of the result line is taken over.
pub const MEAN_STEPS: usize = 20;

/// The objects with a gap the result lines name; more are counted.
const GAP_FEW: usize = 3;

/// The product a b of two quaternions (x, y, z, w): the turn b, then a.
fn product(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (a, b);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// The pose the sliders give: the turn about x, then about y, then about z, and the translation. The rest sliders give
/// the rest pose exactly.
pub fn pose_of(s: &Sliders) -> Pose {
    let turn = |axis: [f64; 3], degrees: f64| axis_angle(axis, degrees.to_radians());
    let q = product(turn([0.0, 0.0, 1.0], s[5]), product(turn([0.0, 1.0, 0.0], s[4]), turn([1.0, 0.0, 0.0], s[3])));
    Pose { q, t: [s[0], s[1], s[2]] }
}

/// The sliders of a pose: the translation as it is, the quaternion as the turns about x, then y, then z that
/// `pose_of` builds it from (the source project's panel shows the poses of a sequence's step so).
pub fn sliders_of(pose: &Pose) -> Sliders {
    let n = pose.q.iter().map(|c| c * c).sum::<f64>().sqrt();
    let [x, y, z, w] = if n > 0.0 { pose.q.map(|c| c / n) } else { [0.0, 0.0, 0.0, 1.0] };
    let rx = (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
    let ry = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0).asin();
    let rz = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z));
    [pose.t[0], pose.t[1], pose.t[2], rx.to_degrees(), ry.to_degrees(), rz.to_degrees()]
}

/// The cube's centre and half edge in world units (the mapping's), once the world has a mapping.
pub fn scene_of(world: &World) -> Option<([f64; 3], f64)> {
    world.map().map(|m| (m.center, (tetra::grid::S / 2) as f64 / m.scale))
}

/// The circle "Oynat" moves an object along (kaynak:docs/mimari/hareket.md "7."): horizontal (y is the vertical), about
/// the scene's centre and through the object's centre where the sliders put it, or a quarter of the half edge out when
/// the object stands at the centre. At every frame the object goes `PLAY_TURN` degrees along it and turns as many
/// about its own vertical axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    /// The object's rotation centre, the scene's centre, the object's offset from it in the horizontal plane (x, z),
    /// and the sliders it started from.
    centre: [f64; 3],
    scene: [f64; 3],
    offset: [f64; 2],
    start: Sliders,
}

impl Circle {
    /// The circle of `object` from the sliders it stands at; none in a world without a mapping (no objects).
    pub fn new(world: &World, object: u32, start: Sliders) -> Option<Self> {
        Some(Self::around(scene_of(world)?, world.centre(object), start))
    }

    /// The circle about the scene's centre with its half edge (`scene_of`) of an object of rotation centre `centre`.
    pub fn around((scene, half): ([f64; 3], f64), centre: [f64; 3], start: Sliders) -> Self {
        let mut offset = [centre[0] + start[0] - scene[0], centre[2] + start[2] - scene[2]];
        if offset[0].hypot(offset[1]) < 0.05 * half {
            offset = [0.25 * half, 0.0];
        }
        Self { centre, scene, offset, start }
    }

    /// The sliders at frame k of the play (the first frame is 1).
    pub fn at(&self, k: u32) -> Sliders {
        let a = (k as f64 * PLAY_TURN).to_radians();
        let (sa, ca) = a.sin_cos();
        let [dx, dz] = self.offset;
        let (x, z) = (self.scene[0] + ca * dx + sa * dz, self.scene[2] - sa * dx + ca * dz);
        let turned = (self.start[4] + k as f64 * PLAY_TURN + 540.0).rem_euclid(360.0) - 180.0;
        [x - self.centre[0], self.start[1], z - self.centre[2], self.start[3], turned, self.start[5]]
    }
}

/// The gap mode the panel chooses (kaynak:docs/mimari/yarik.md "14."; K62, K68): off, the level of the gap's boundary
/// (0 leaves the cut triangles out whole), or the envelope of the walls at a width in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gap {
    Off,
    Level(u32),
    Envelope(f64),
}

impl Gap {
    /// The panel's choices.
    pub const CHOICES: [Gap; 11] = [
        Gap::Off,
        Gap::Level(0),
        Gap::Level(1),
        Gap::Level(2),
        Gap::Level(3),
        Gap::Level(4),
        Gap::Level(5),
        Gap::Level(6),
        Gap::Envelope(0.01),
        Gap::Envelope(0.03),
        Gap::Envelope(0.1),
    ];

    /// The mode a person's window opens with (K101): the envelope of the standard scene.
    pub const WINDOW: Gap = Gap::Envelope(0.1);

    /// The Gap section's mode at the start (K101): the one the command line asks for (off too); without one the
    /// envelope in a person's window, and off in a script, whose rows and frames were written with it off.
    pub fn at_start(asked: Option<Gap>, script: bool) -> Gap {
        asked.unwrap_or(if script { Gap::Off } else { Gap::WINDOW })
    }

    pub fn name(self) -> String {
        match self {
            Gap::Off => t!("off", "kapalı").into(),
            Gap::Level(0) => t!("cut triangles removed", "kesilen üçgenler çıkar").into(),
            Gap::Level(d) => tf!("cell level {d}", "hücre düzeyi {d}"),
            Gap::Envelope(w) => tf!("envelope, w = {}", "zarf, w = {}", crate::lang::decimal(w)),
        }
    }

    /// The level and the envelope's width the core takes (`World::set_gap_mode`): the envelope is the mode on at level
    /// 0 with the walls' envelope as its boundary.
    pub fn mode(self) -> (Option<u32>, Option<f64>) {
        match self {
            Gap::Off => (None, None),
            Gap::Level(d) => (Some(d), None),
            Gap::Envelope(w) => (Some(0), Some(w)),
        }
    }
}

/// The name of an update mode in the panel.
pub fn mode_name(mode: UpdateMode) -> &'static str {
    match mode {
        UpdateMode::Local => t!("local", "yerel"),
        UpdateMode::Rebuild => t!("rebuild every step", "her adımda baştan"),
    }
}

/// The path of a step or a change in words (`StepReport::path`).
pub fn path_name(path: &str) -> &'static str {
    match path {
        "rebuild" => t!("rebuilt", "baştan"),
        "local" => t!("local", "yerel"),
        "extended" => t!("extended", "genişletilmiş"),
        "deep" => t!("deep", "derin"),
        "unmeshed" => t!("out of the mesh", "ağ dışı"),
        _ => "?",
    }
}

/// What the words of the lines read of a scene: its objects by id. A world has them, and so has the ledger of a scene
/// of cells, by the ids the single world gives (T1.7a).
pub trait Named {
    fn objects_named(&self) -> &[tetra::surface::ObjectInput];
}

impl Named for World {
    fn objects_named(&self) -> &[tetra::surface::ObjectInput] {
        self.objects()
    }
}

impl Named for Ledger {
    fn objects_named(&self) -> &[tetra::surface::ObjectInput] {
        self.objects()
    }
}

/// The path of a step or a change of a scene of cells in words: the farthest of its cells' paths, from local to
/// rebuild ("?" without one).
pub fn cells_path<'a>(paths: impl IntoIterator<Item = &'a str>) -> &'static str {
    const ORDER: [&str; 5] = ["local", "extended", "deep", "unmeshed", "rebuild"];
    let farthest = paths.into_iter().filter_map(|p| ORDER.iter().position(|&o| o == p)).max();
    farthest.map_or("?", |k| path_name(ORDER[k]))
}

/// An object by its name.
pub fn name<N: Named + ?Sized>(scene: &N, object: u32) -> &str {
    scene.objects_named().get(object as usize).map_or("?", |o| o.name.as_str())
}

/// A pair of overlapping objects (kaynak:docs/mimari/ic-ice-gecme.md "7."): a crossing one as "a × b", a containing one
/// as "outer ⊃ inner".
pub fn overlap_text<N: Named + ?Sized>(scene: &N, overlap: &Overlap) -> String {
    let [a, b] = overlap.objects;
    match overlap.relation {
        Relation::Crossing => tf!("{} × {} (crossing)", "{} × {} (kesişen)", name(scene, a), name(scene, b)),
        Relation::Containing => tf!("{} ⊃ {} (containing)", "{} ⊃ {} (içeren)", name(scene, a), name(scene, b)),
    }
}

fn change_name(change: OverlapChange) -> &'static str {
    match change {
        OverlapChange::Started => t!("started", "başladı"),
        OverlapChange::Ended => t!("ended", "bitti"),
    }
}

/// The overlaps after a step and the step's events; whether it had events (the line is gold then).
pub fn overlaps_line(world: &World, report: &StepReport) -> (String, bool) {
    overlaps_words(world, &world.overlaps(), &report.events)
}

/// The overlaps line of a scene's overlaps after a step and its events (`overlaps_line`).
pub fn overlaps_words<N: Named + ?Sized>(scene: &N, overlaps: &[Overlap], events: &[OverlapEvent]) -> (String, bool) {
    let mut line = if overlaps.is_empty() {
        t!("No overlap", "Örtüşme yok").to_string()
    } else {
        tf!("Overlaps: {}", "Örtüşmeler: {}", overlaps.iter().map(|o| overlap_text(scene, o)).collect::<Vec<_>>().join(", "))
    };
    if !events.is_empty() {
        let events: Vec<String> = events.iter().map(|e| format!("{} {}", change_name(e.change), overlap_text(scene, &e.overlap))).collect();
        line = tf!("{line} · events: {}", "{line} · olaylar: {}", events.join(", "));
    }
    (line, !events.is_empty())
}

/// The objects a step left out of the mesh, for the result line.
pub fn out_text(world: &World, report: &StepReport) -> String {
    unmeshed_text(world, &report.unmeshed)
}

/// The objects out of the mesh after a step or an object change, for its result line.
pub fn unmeshed_text<N: Named + ?Sized>(scene: &N, unmeshed: &[Unmeshed]) -> String {
    if unmeshed.is_empty() {
        return String::new();
    }
    tf!(" · out of the mesh: {}", " · ağ dışı: {}", unmeshed.iter().map(|u| name(scene, u.object)).collect::<Vec<_>>().join(", "))
}

/// The objects with a gap, for the result lines: their names, or their number when they are many; nothing while the
/// mode is off and no object has one (open input has a gap with the mode off too, K66).
pub fn gap_text<N: Named + ?Sized>(world: &N, gapped: &[u32], gap: Gap) -> String {
    match gapped.len() {
        0 if gap == Gap::Off => String::new(),
        0 => t!(" · no gapped object", " · yarıklı nesne yok").into(),
        n if n > GAP_FEW => tf!(" · gapped: {n} objects", " · yarıklı: {n} nesne"),
        _ => tf!(" · gapped: {}", " · yarıklı: {}", gapped.iter().map(|&o| name(world, o)).collect::<Vec<_>>().join(", ")),
    }
}

/// The entries of an applied step in the log (`at` names it): a warning per object it left out of the mesh, per sharing
/// component that went down from the first rung, and a notification per overlap event.
pub fn step_entries(world: &World, at: &str, report: &StepReport) -> Vec<Entry> {
    placement_entries(world, at, &report.unmeshed, &report.components, &report.events)
}

/// The entries of an applied step or object change (the source project's panel logs both alike): the objects out of
/// the mesh after it, the components that went down from the first rung and the overlap events.
pub fn placement_entries<N: Named + ?Sized>(world: &N, at: &str, unmeshed: &[Unmeshed], components: &[ComponentReport], events: &[OverlapEvent]) -> Vec<Entry> {
    let names = |objects: &[u32]| objects.iter().map(|&o| name(world, o)).collect::<Vec<_>>().join(", ");
    let mut entries = Vec::new();
    for u in unmeshed {
        entries.push(Entry::new(
            Tone::Unmeshed,
            tf!(
                "{at} · out of the mesh: {} could not be placed in the mesh at this step; the step was taken without it. {}",
                "{at} · ağ dışı: {} bu adımda ağa yerleşemedi, adım onsuz uygulandı. {}",
                name(world, u.object),
                u.error
            ),
        ));
    }
    for c in components.iter().filter(|c| c.rung != Rung::Local) {
        let placed = format!("({})", names(&c.objects));
        let what = match c.rung {
            Rung::Extended => tf!("the local placement failed; placed with the component extended {placed}", "yerel yerleşme başarısız oldu, bileşen genişletilerek yerleşti {placed}"),
            Rung::Deep => tf!(
                "not placed with the component extended either; placed with Steiner points below the grid {placed}",
                "bileşen genişletilerek de yerleşemedi, ızgaranın altındaki ek noktalarla yerleşti {placed}"
            ),
            _ => tf!(
                "the component was not placed with Steiner points below the grid either; left out of the mesh: {}",
                "bileşen ızgaranın altındaki ek noktalarla da yerleşemedi, ağ dışı kalan: {}",
                names(&c.left)
            ),
        };
        entries.push(Entry::new(Tone::Fallback, tf!("{at} · {what}. Why: {}", "{at} · {what}. Neden: {}", c.reason.as_deref().unwrap_or("-"))));
    }
    for e in events {
        entries.push(Entry::new(Tone::Event, tf!("{at} · overlap {}: {}", "{at} · örtüşme {}: {}", change_name(e.change), overlap_text(world, &e.overlap))));
    }
    entries
}

/// The times of the last steps, for the mean of the result line; a new mode starts a new mean.
#[derive(Clone, Debug, Default)]
pub struct Mean {
    times: VecDeque<f64>,
}

impl Mean {
    /// Adds a step's time; the words of the mean.
    pub fn add(&mut self, ms: f64) -> String {
        self.times.push_back(ms);
        if self.times.len() > MEAN_STEPS {
            self.times.pop_front();
        }
        let mean = self.times.iter().sum::<f64>() / self.times.len() as f64;
        tf!(" · last {} steps mean {mean:.1} ms", " · son {} adım ort. {mean:.1} ms", self.times.len())
    }

    pub fn clear(&mut self) {
        self.times.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &[f64], b: &[f64]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn the_sliders_give_a_pose_and_a_pose_gives_its_sliders() {
        assert_eq!(pose_of(&REST), Pose::REST, "the rest sliders give the rest pose exactly");
        // A quarter turn about x: (sin 45°, 0, 0, cos 45°).
        let h = std::f64::consts::FRAC_1_SQRT_2;
        assert!(close(&pose_of(&[0.0, 0.0, 0.0, 90.0, 0.0, 0.0]).q, &[h, 0.0, 0.0, h]));
        // About x first, then y, then z.
        let turned = pose_of(&[0.0, 0.0, 0.0, 90.0, 90.0, 0.0]).q;
        let expected = product(axis_angle([0.0, 1.0, 0.0], std::f64::consts::FRAC_PI_2), axis_angle([1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2));
        assert!(close(&turned, &expected), "{turned:?}");
        for s in [[0.1, -0.2, 0.3, 30.0, -40.0, 50.0], [0.0, 0.0, 0.0, -170.0, 80.0, 120.5], REST] {
            assert!(close(&sliders_of(&pose_of(&s)), &s), "{s:?} -> {:?}", sliders_of(&pose_of(&s)));
        }
    }

    #[test]
    fn the_circle_goes_three_degrees_a_frame() {
        let circle = Circle { centre: [1.0, 0.0, 0.0], scene: [0.0; 3], offset: [1.0, 0.0], start: [0.0, 0.5, 0.0, 10.0, 170.0, 20.0] };
        // A quarter of the circle in 30 frames: from +x to -z, the vertical and the other turns kept.
        let s = circle.at(30);
        assert!(close(&s, &[-1.0, 0.5, -1.0, 10.0, -100.0, 20.0]), "{s:?}");
        assert!(close(&circle.at(120), &[0.0, 0.5, 0.0, 10.0, 170.0, 20.0]), "a whole turn is back where it began");
    }

    #[test]
    fn the_path_of_cells_is_the_farthest_of_theirs() {
        assert_eq!(cells_path(["local", "-", "local"]), "local");
        assert_eq!(cells_path(["local", "deep", "extended"]), "deep");
        assert_eq!(cells_path(["unmeshed", "rebuild"]), "rebuilt");
        assert_eq!(cells_path([]), "?");
    }

    #[test]
    fn the_gap_choices_are_the_source_projects() {
        let names: Vec<String> = Gap::CHOICES.iter().map(|g| g.name()).collect();
        assert_eq!(names[0..3], ["off", "cut triangles removed", "cell level 1"]);
        assert_eq!(names[8..], ["envelope, w = 0.01", "envelope, w = 0.03", "envelope, w = 0.1"]);
        assert_eq!(Gap::Envelope(0.03).mode(), (Some(0), Some(0.03)));
        assert_eq!(Gap::Off.mode(), (None, None));
    }

    #[test]
    fn a_persons_window_opens_with_the_envelope_and_a_script_with_the_gap_off() {
        // K101: the command line's mode comes first, off too.
        assert_eq!(Gap::at_start(None, false), Gap::Envelope(0.1));
        assert_eq!(Gap::at_start(Some(Gap::Off), false), Gap::Off);
        assert_eq!(Gap::at_start(Some(Gap::Envelope(0.03)), false), Gap::Envelope(0.03));
        assert_eq!(Gap::at_start(None, true), Gap::Off);
        assert_eq!(Gap::at_start(Some(Gap::Level(2)), true), Gap::Level(2));
        assert_eq!(Gap::WINDOW.name(), "envelope, w = 0.1");
    }

    #[test]
    fn the_mean_is_of_the_last_twenty_steps() {
        let mut mean = Mean::default();
        assert_eq!(mean.add(2.0), " · last 1 step mean 2.0 ms");
        for _ in 0..30 {
            mean.add(4.0);
        }
        assert_eq!(mean.add(4.0), " · last 20 steps mean 4.0 ms");
        mean.clear();
        assert_eq!(mean.add(1.0), " · last 1 step mean 1.0 ms");
    }
}
