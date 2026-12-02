//! The interface speaks English by default (K136; docs/mimari/paneller.md "8."): every text of the sources that is
//! Turkish, by a letter or by a word, is the Turkish half of a pair, `t!`, `tf!` or `Text::new`, whose English half is
//! not. The tests of a file (after its `#[cfg(test)]`) and its comments are not read.

use std::path::{Path, PathBuf};

/// The letters of Turkish that English does not write.
const LETTERS: &[char] = &['ç', 'ğ', 'ı', 'ö', 'ş', 'ü', 'Ç', 'Ğ', 'İ', 'Ö', 'Ş', 'Ü', 'â', 'î', 'û'];

/// Turkish words of the panels written without such a letter.
const WORDS: &[&str] = &[
    "ve", "ile", "bir", "ya", "da", "nesne", "nesneler", "nesneli", "sahne", "sahnesi", "kamera", "yok", "kabul", "ret",
    "hata", "kenar", "kenarlar", "liste", "kare", "karede", "tohum", "kutu", "zarf", "dolu", "bitti", "ortalama", "toplam",
    "kip", "kipi", "yeniden", "kurma", "denetim", "nokta", "noktalar", "olaylar", "adet", "veri", "kapat", "basamak",
    "eksen", "hareket", "sahneler", "uzun",
];

/// Literals that are Turkish on purpose: a language's own name.
const ALLOWED: &[&str] = &["Türkçe"];

/// A literal's text and line, and the pair it is a half of: the macro or the call and whether it is the first half.
#[derive(Debug)]
struct Literal {
    text: String,
    line: usize,
    pair: Option<(&'static str, usize)>,
}

/// Whether a text is Turkish by a letter or by a word. A word joined by hyphens is a name of the core's, as a rule's
/// (`kose-yok`), and is not read.
fn turkish(text: &str) -> bool {
    text.chars().any(|c| LETTERS.contains(&c))
        || text.split(|c: char| !c.is_alphabetic() && c != '-').any(|word| !word.contains('-') && WORDS.contains(&word.to_lowercase().as_str()))
}

/// The string literals of a source before its tests, outside its comments, each with the pair it is in, if any.
fn literals(source: &str) -> Vec<Literal> {
    let source = source.split("\n#[cfg(test)]").next().unwrap();
    let chars: Vec<char> = source.chars().collect();
    let mut found = Vec::new();
    // The open brackets: the pair a bracket opens, if it does, and the literals met directly in it so far.
    let mut open: Vec<(Option<&'static str>, usize)> = Vec::new();
    let (mut i, mut line) = (0, 1);
    // Whether the word ends the source before `i`, whitespace aside, and is not the end of a longer name.
    let before = |i: usize, word: &str| {
        let mut end = i;
        while end > 0 && chars[end - 1].is_whitespace() {
            end -= 1;
        }
        let word: Vec<char> = word.chars().collect();
        end >= word.len()
            && chars[end - word.len()..end] == word[..]
            && (end == word.len() || !matches!(chars[end - word.len() - 1], c if c.is_alphanumeric() || c == '_' || c == ':'))
    };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match c {
            '\n' => line += 1,
            '/' if next == Some('/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '/' if next == Some('*') => {
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    line += usize::from(chars[i] == '\n');
                    i += 1;
                }
                i += 2;
                continue;
            }
            '\'' => {
                // A char literal is skipped whole; a lifetime is a quote and a word.
                if next == Some('\\') {
                    i += 2;
                    while chars[i] != '\'' {
                        i += 1;
                    }
                } else if chars.get(i + 2) == Some(&'\'') {
                    i += 2;
                }
            }
            '(' | '[' | '{' => {
                let pair = ["tf!", "t!", "Text::new"].into_iter().find(|word| c == '(' && before(i, word));
                open.push((pair, 0));
            }
            ')' | ']' | '}' => {
                open.pop();
            }
            '"' => {
                let raw = i > 0 && (chars[i - 1] == 'r' || chars[i - 1] == '#');
                let start = line;
                let mut text = String::new();
                i += 1;
                while chars[i] != '"' {
                    if chars[i] == '\\' && !raw {
                        text.push(chars[i]);
                        i += 1;
                    }
                    line += usize::from(chars[i] == '\n');
                    text.push(chars[i]);
                    i += 1;
                }
                let pair = open.last_mut().and_then(|(pair, met)| {
                    *met += 1;
                    pair.map(|pair| (pair, *met - 1))
                });
                found.push(Literal { text, line: start, pair });
            }
            _ => {}
        }
        i += 1;
    }
    found
}

fn sources(dir: &Path, all: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, all);
        } else if path.extension().is_some_and(|e| e == "rs") {
            all.push(path);
        }
    }
}

#[test]
fn every_turkish_text_is_the_turkish_half_of_a_pair() {
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let mut wrong = Vec::new();
    let mut pairs = 0;
    for file in &files {
        let source = std::fs::read_to_string(file).unwrap();
        for literal in literals(&source) {
            let name = file.file_name().unwrap().to_string_lossy();
            match literal.pair {
                Some((_, 0)) if turkish(&literal.text) => wrong.push(format!("{name}:{} English half: {}", literal.line, literal.text)),
                Some((_, 1)) => pairs += 1,
                Some(_) => {}
                None if turkish(&literal.text) && !ALLOWED.contains(&literal.text.as_str()) => {
                    wrong.push(format!("{name}:{} {}", literal.line, literal.text))
                }
                None => {}
            }
        }
    }
    assert!(wrong.is_empty(), "{} texts:\n{}", wrong.len(), wrong.join("\n"));
    // The scan sees the pairs: the panels alone hold hundreds.
    assert!(pairs > 500, "{pairs} pairs");
}

#[test]
fn the_scan_finds_a_turkish_text_outside_a_pair() {
    let found = |source: &str| literals(source).into_iter().filter(|l| turkish(&l.text) && l.pair.is_none_or(|(_, k)| k == 0)).count();
    assert_eq!(found(r#"let a = format!("{} nesne", n);"#), 1);
    assert_eq!(found(r#"let a = tf!("{} objects", "{} nesne", n);"#), 0);
    assert_eq!(found(r#"let a = t!("Kamera", "Kamera");"#), 1);
    assert_eq!(found(r#"let a = Text::new("Build", "Kurma"); // "Değil""#), 0);
    assert_eq!(found(r#"let a = 'ç'; let b: &'static str = "görüş";"#), 1);
    assert_eq!(found(r#"let a = tf!("{}", "{}", g.join(", ")); let b = format!("{x}"); let c = "ağ";"#), 1);
    assert_eq!(found(r#"let a = format!("kose-yok: vertex {v}"); let b = format!("kare {x}, uzun");"#), 1);
}
