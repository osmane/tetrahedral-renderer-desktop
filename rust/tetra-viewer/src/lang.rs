//! The language of the interface (K136; docs/mimari/paneller.md "8."): English unless Turkish is chosen in the
//! Interface section. It is one value for the whole process, read by every thread: the panels' texts change in the
//! frame it changes, the core thread's lines with its next work, and the lines of the log stay as they were written.
//!
//! A text is written in both languages side by side, `t!("English", "Türkçe")`, and a formatted one with
//! `tf!("{n} boxes", "{n} kutu")`, whose English noun after a lone 1 is made singular (`agree`); a constant is a
//! `Text`. A missing translation does not compile. A script does not read the panels' file: its window is English
//! unless `--language` says otherwise, and what the headless runs print is English whatever the setting.

use std::sync::atomic::{AtomicU8, Ordering};

/// A language of the interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Tr,
}

/// The language of the process, as `Lang as u8`.
static LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Tr];

    /// The language the interface speaks now.
    pub fn now() -> Lang {
        if LANG.load(Ordering::Relaxed) == Lang::Tr as u8 { Lang::Tr } else { Lang::En }
    }

    /// Makes the interface speak this language from now on, on every thread.
    pub fn set(self) {
        LANG.store(self as u8, Ordering::Relaxed);
    }

    /// Its key in the panels' file and on the command line.
    pub fn key(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Tr => "tr",
        }
    }

    /// The language of a key; none for another word.
    pub fn of_key(key: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|lang| lang.key() == key.trim())
    }

    /// Its name in itself, as the language box lists it whatever the language.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Tr => "Türkçe",
        }
    }
}

/// A text in both languages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    pub en: &'static str,
    pub tr: &'static str,
}

impl Text {
    pub const fn new(en: &'static str, tr: &'static str) -> Text {
        Text { en, tr }
    }

    /// The text in the language of now.
    pub fn get(self) -> &'static str {
        self.of(Lang::now())
    }

    /// The text in a language.
    pub fn of(self, lang: Lang) -> &'static str {
        match lang {
            Lang::En => self.en,
            Lang::Tr => self.tr,
        }
    }
}

/// A decimal number as the language writes it: Turkish with a comma, English with a point.
pub fn decimal(x: impl std::fmt::Display) -> String {
    let text = x.to_string();
    match Lang::now() {
        Lang::En => text,
        Lang::Tr => text.replace('.', ","),
    }
}

/// The English nouns written after a count, plural and singular.
const NOUNS: &[(&str, &str)] = &[
    ("objects", "object"), ("triangles", "triangle"), ("steps", "step"), ("boxes", "box"), ("tets", "tet"),
    ("cells", "cell"), ("frames", "frame"), ("candidates", "candidate"), ("vertices", "vertex"), ("parts", "part"),
    ("bytes", "byte"), ("views", "view"), ("edges", "edge"), ("bodies", "body"), ("nodes", "node"), ("points", "point"),
    ("faces", "face"), ("warnings", "warning"), ("rows", "row"), ("facets", "facet"), ("violations", "violation"),
    ("traces", "trace"), ("tiers", "tier"), ("silhouettes", "silhouette"), ("rings", "ring"), ("rays", "ray"),
    ("flips", "flip"), ("vectors", "vector"), ("pixels", "pixel"), ("passes", "pass"), ("notifications", "notification"),
    ("hand-overs", "hand-over"), ("errors", "error"), ("bundles", "bundle"),
];

/// An English text whose noun after a lone count of 1 is singular: "1 boxes" is written "1 box", "1 visible parts"
/// "1 visible part". The noun is the word after the count or the one after that, if `NOUNS` holds it; a unit
/// ("1 frames/s") and a 1 that ends a longer number ("11", "0.1", "R1") are left. Turkish writes a noun after a count
/// in the singular, so only English needs it.
pub fn agree(text: String) -> String {
    let mut singular: Vec<(std::ops::Range<usize>, &str)> = Vec::new();
    for (i, _) in text.match_indices("1 ") {
        let lone = text[..i].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '.' | ',' | '_' | '-')));
        let mut at = i + 2;
        for _ in 0..2 {
            if !lone {
                break;
            }
            let end = text[at..].find(|c: char| !(c.is_alphabetic() || c == '-')).map_or(text.len(), |k| at + k);
            if let Some(&(_, one)) = NOUNS.iter().find(|(many, _)| *many == &text[at..end]) {
                if !text[end..].starts_with('/') {
                    singular.push((at..end, one));
                }
                break;
            }
            if end == at || !text[end..].starts_with(' ') {
                break;
            }
            at = end + 1;
        }
    }
    if singular.is_empty() {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (range, one) in singular {
        out += &text[from..range.start];
        out += one;
        from = range.end;
    }
    out + &text[from..]
}

/// A text in the language of now: `t!("English", "Türkçe")`.
macro_rules! t {
    ($en:literal, $tr:literal $(,)?) => {
        $crate::lang::Text::new($en, $tr).get()
    };
}

/// A formatted text in the language of now: `tf!("{n} boxes", "{n} kutu")`, the arguments after the two formats as
/// `format!` takes them.
macro_rules! tf {
    ($en:literal, $tr:literal $($rest:tt)*) => {
        match $crate::lang::Lang::now() {
            $crate::lang::Lang::En => $crate::lang::agree(format!($en $($rest)*)),
            $crate::lang::Lang::Tr => format!($tr $($rest)*),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The library's tests run in English and never change the language: it is one value for the whole process, and
    /// the tests run side by side (the change is tried in `tests/language.rs`, a process of its own).
    #[test]
    fn the_texts_are_english() {
        assert_eq!(Lang::now(), Lang::En);
        let n = 3;
        assert_eq!(t!("Build", "Kur"), "Build");
        assert_eq!(tf!("{n} boxes, {}", "{n} kutu, {}", "x"), "3 boxes, x");
        assert_eq!(Text::new("a", "b").of(Lang::Tr), "b");
        assert_eq!(decimal(0.1), "0.1");
        let one = 1;
        assert_eq!(tf!("{one} boxes, {} visible parts", "{one} kutu, {} görünen parça", 1), "1 box, 1 visible part");
        assert_eq!(
            agree("11 boxes, 0.1 boxes, R1 boxes, 1 frames/s, 1 in 3 cells, 1 hand-overs, 1 more violations".into()),
            "11 boxes, 0.1 boxes, R1 boxes, 1 frames/s, 1 in 3 cells, 1 hand-over, 1 more violation"
        );
        assert_eq!(agree("· 1 objects".into()), "· 1 object");
        assert_eq!(Lang::ALL.map(|l| Lang::of_key(l.key())), [Some(Lang::En), Some(Lang::Tr)]);
        assert_eq!(Lang::of_key("de"), None);
    }
}
