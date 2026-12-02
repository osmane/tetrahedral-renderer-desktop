//! What of the panels is kept between runs (docs/mimari/paneller.md "6."): which panels and sections are in sight,
//! the panels' widths, the group of sections shown and the language of the interface ("8."). A few `key = value` lines in `tetra-viewer-panels.txt` beside
//! the executable, or in the temporary directory if that cannot be written (as the record of a panic, `record.rs`).
//!
//! A window a person runs reads the file at its start and writes it when the panels have changed; a script neither
//! reads nor writes it: its frames do not depend on how the panels were left.

use std::path::PathBuf;

use crate::lang::Lang;

const FILE: &str = "tetra-viewer-panels.txt";
const HEAD: &str = "# Tetrahedral Renderer: the panels as they were left. Delete the file to start with them as new.";

/// The panels as they are kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub sections_open: bool,
    pub log_open: bool,
    /// The panels' widths in points.
    pub sections_width: f32,
    pub log_width: f32,
    /// The group of sections shown, by its place among the groups.
    pub group: usize,
    /// The sections that are closed, by their keys; every other section is open.
    pub closed: Vec<String>,
    /// The language of the interface (K136).
    pub language: Lang,
}

impl Settings {
    /// The file's text: a line a value, the widths in whole points.
    pub fn text(&self) -> String {
        let open = |open: bool| if open { "open" } else { "hidden" };
        format!(
            "{HEAD}\nsections = {}\nlog = {}\nsections-width = {:.0}\nlog-width = {:.0}\ngroup = {}\nclosed = {}\nlanguage = {}\n",
            open(self.sections_open),
            open(self.log_open),
            self.sections_width,
            self.log_width,
            self.group,
            self.closed.join(", "),
            self.language.key()
        )
    }

    /// The settings a file's text gives over `start`: a line that is missing or does not read leaves its value as
    /// it was, and a key that is not known is passed over (a file of another version still reads).
    pub fn read(text: &str, start: Settings) -> Settings {
        let mut settings = start;
        for line in text.lines().filter(|line| !line.trim_start().starts_with('#')) {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            let open = match value {
                "open" => Some(true),
                "hidden" => Some(false),
                _ => None,
            };
            let width = value.parse::<f32>().ok().filter(|w| w.is_finite() && *w > 0.0);
            match key.trim() {
                "sections" => settings.sections_open = open.unwrap_or(settings.sections_open),
                "log" => settings.log_open = open.unwrap_or(settings.log_open),
                "sections-width" => settings.sections_width = width.unwrap_or(settings.sections_width),
                "log-width" => settings.log_width = width.unwrap_or(settings.log_width),
                "group" => settings.group = value.parse().unwrap_or(settings.group),
                "closed" => settings.closed = value.split(',').map(str::trim).filter(|key| !key.is_empty()).map(str::to_string).collect(),
                "language" => settings.language = Lang::of_key(value).unwrap_or(settings.language),
                _ => {}
            }
        }
        settings
    }

    /// The settings of the first file that is there, over `start`; none if there is no file.
    pub fn load(start: Settings) -> Option<Settings> {
        let text = paths().into_iter().find_map(|path| std::fs::read_to_string(path).ok())?;
        Some(Self::read(&text, start))
    }

    /// Writes the file where it can be written: the file it is in, or why none took it.
    pub fn save(&self) -> Result<PathBuf, String> {
        let text = self.text();
        let mut why = String::new();
        for path in paths() {
            match std::fs::write(&path, &text) {
                Ok(()) => return Ok(path),
                Err(e) => why += &format!("{}: {e}; ", path.display()),
            }
        }
        Err(why)
    }
}

/// The files the settings are tried at, in order: beside the executable, then in the temporary directory.
pub fn paths() -> Vec<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(FILE)));
    beside.into_iter().chain([std::env::temp_dir().join(FILE)]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new() -> Settings {
        Settings { sections_open: true, log_open: true, sections_width: 352.0, log_width: 270.0, group: 0, closed: Vec::new(), language: Lang::En }
    }

    #[test]
    fn the_text_reads_back() {
        let left = Settings { sections_open: false, log_open: true, sections_width: 480.0, log_width: 200.0, group: 2, closed: vec!["motion".into(), "stats".into()], language: Lang::Tr };
        assert_eq!(Settings::read(&left.text(), new()), left);
        assert_eq!(Settings::read(&new().text(), left), new(), "every value is written, the open ones too");
    }

    #[test]
    fn what_does_not_read_is_left_as_it_was() {
        // Missing lines, a key of another version, values that are no values, a line without a value.
        let text = "sections = hidden\nfuture-key = 7\nlog = maybe\nsections-width = wide\nlog-width = -40\ngroup\nclosed = scene, , audit\nlanguage = klingon\n";
        let read = Settings::read(text, new());
        assert_eq!(read, Settings { sections_open: false, closed: vec!["scene".into(), "audit".into()], ..new() });
        assert_eq!(Settings::read("", new()), new());
        // A width is kept in whole points.
        assert!(Settings { sections_width: 401.6, ..new() }.text().contains("sections-width = 402\n"));
    }
}
