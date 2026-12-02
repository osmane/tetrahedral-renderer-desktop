//! Warnings and notifications (kaynak:docs/mimari/goruntuleyici.md "Paneller"): one list, newest first, in a panel of
//! its own that is always shown. Warnings: refused steps and objects, an object a step left out of the mesh, a sharing
//! component that went down a rung, the surfaces' and the readers' cautions. Notifications: what was loaded and set,
//! and the overlap events. A new scene starts the list again; "Temizle" empties it.

use std::collections::VecDeque;

/// The entries kept: the oldest go first.
pub const KEEP: usize = 500;

/// What an entry is, and how it looks (the source project's viewer's colours).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// A notification: a load, a setting, a change.
    Notice,
    /// A notification of an overlap that started or ended (gold).
    Event,
    /// A warning: a sharing component that went down from the first rung (orange).
    Fallback,
    /// A warning of a surface or a reader, or of a camera that could not be built (yellow).
    Caution,
    /// A warning: a refused step, object or request (red).
    Refused,
    /// A warning: an object a step left out of the mesh (pink).
    Unmeshed,
}

impl Tone {
    pub fn warning(self) -> bool {
        !matches!(self, Tone::Notice | Tone::Event)
    }

    /// The colour of its text (RGB), or none for the panel's own.
    pub fn color(self) -> Option<[u8; 3]> {
        match self {
            Tone::Notice => None,
            Tone::Event => Some([255, 214, 10]),
            Tone::Fallback => Some([255, 169, 77]),
            Tone::Caution => Some([255, 209, 102]),
            Tone::Refused => Some([255, 123, 114]),
            Tone::Unmeshed => Some([255, 143, 171]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tone: Tone,
    pub text: String,
}

impl Entry {
    pub fn new(tone: Tone, text: impl Into<String>) -> Self {
        Self { tone, text: text.into() }
    }
}

/// The list as the panel shows it: the newest entry first, the last `KEEP` of them, and the warnings and notifications
/// counted since it was last emptied (the dropped ones too).
#[derive(Clone, Debug, Default)]
pub struct Log {
    entries: VecDeque<Entry>,
    warnings: usize,
    notices: usize,
}

impl Log {
    pub fn add(&mut self, entries: impl IntoIterator<Item = Entry>) {
        for entry in entries {
            if entry.tone.warning() {
                self.warnings += 1;
            } else {
                self.notices += 1;
            }
            self.entries.push_front(entry);
        }
        self.entries.truncate(KEEP);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The entries, newest first.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The warnings and the notifications counted.
    pub fn counts(&self) -> (usize, usize) {
        (self.warnings, self.notices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_entry_is_first_and_the_last_ones_are_kept() {
        let mut log = Log::default();
        log.add([Entry::new(Tone::Notice, "loaded"), Entry::new(Tone::Refused, "refused")]);
        assert_eq!(log.entries().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["refused", "loaded"]);
        assert_eq!(log.counts(), (1, 1));
        log.add((0..KEEP).map(|k| Entry::new(if k % 2 == 0 { Tone::Event } else { Tone::Fallback }, k.to_string())));
        assert_eq!(log.len(), KEEP);
        assert_eq!(log.entries().next().unwrap().text, (KEEP - 1).to_string());
        assert_eq!(log.counts(), (1 + KEEP / 2, 1 + KEEP / 2), "the counts are of every entry since the list was emptied");
        log.clear();
        assert!(log.is_empty() && log.counts() == (0, 0));
    }
}
