//! The record of a panic (K12; docs/mimari/kabuk.md "7."): a panic ends the process in a release build, so before it
//! does, its message and the last commands the core thread took up are appended to a file. A panic of the core is a
//! deterministic fault: the same commands in the same order bring it back (K4), which is why they are kept.
//!
//! The file is `tetra-viewer-panic.txt` beside the executable, or in the temporary directory if that cannot be
//! written.

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The commands kept.
pub const KEEP: usize = 64;
const FILE: &str = "tetra-viewer-panic.txt";

/// The last commands the core thread took up, the oldest first.
#[derive(Debug, Default)]
pub struct Recent {
    commands: VecDeque<String>,
    /// The commands taken up in all.
    taken: u64,
}

impl Recent {
    pub const fn new() -> Self {
        Self { commands: VecDeque::new(), taken: 0 }
    }

    pub fn push(&mut self, command: String) {
        if self.commands.len() == KEEP {
            self.commands.pop_front();
        }
        self.commands.push_back(command);
        self.taken += 1;
    }

    /// The lines of the record that list the commands, numbered as they were taken up.
    pub fn lines(&self, played: u64) -> String {
        let first = self.taken - self.commands.len() as u64;
        let mut text = format!("commands taken up: {} (the last {} follow, the newest last)\n", self.taken, self.commands.len());
        for (k, command) in self.commands.iter().enumerate() {
            text += &format!("  {}. {command}\n", first + k as u64 + 1);
        }
        text + &format!("steps played after the last command: {played}\n")
    }
}

static RECENT: Mutex<Recent> = Mutex::new(Recent::new());
static PLAYED: AtomicU64 = AtomicU64::new(0);

/// Notes a command the core thread is about to carry out.
pub fn command(text: String) {
    RECENT.lock().unwrap_or_else(|e| e.into_inner()).push(text);
    PLAYED.store(0, Ordering::Relaxed);
}

/// Notes a step of the played object: the steps are counted, not listed.
pub fn played() {
    PLAYED.fetch_add(1, Ordering::Relaxed);
}

/// The commands' lines as they stand now. If the list is being written by the thread that asks (a panic inside it),
/// the lines say so.
pub fn recent_lines() -> String {
    let played = PLAYED.load(Ordering::Relaxed);
    match RECENT.try_lock() {
        Ok(recent) => recent.lines(played),
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().lines(played),
        Err(std::sync::TryLockError::WouldBlock) => "commands taken up: the list was being written\n".to_string(),
    }
}

/// The date and the time of day (UTC) of a number of seconds since 1970, as `2026-11-13 14:05:09`.
pub fn date_time(seconds: u64) -> String {
    let (days, rest) = (seconds / 86400, seconds % 86400);
    // The civil date of a day number (days since 1970-03-01 in eras of 400 years).
    let z = days as i64 + 719_468;
    let (era, day_of_era) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + (month <= 2) as i64;
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}", rest / 3600, rest / 60 % 60, rest % 60)
}

/// The text of a record: when, where, what, and the commands before it.
pub fn text(seconds: u64, thread: &str, location: &str, message: &str, commands: &str) -> String {
    format!("== tetra-viewer panic, {} UTC\nthread: {thread}\nat: {location}\nmessage: {message}\n{commands}\n", date_time(seconds))
}

/// Appends a record to the file.
pub fn append(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(text.as_bytes())
}

/// The files a record is tried at, in order: beside the executable, then in the temporary directory.
pub fn paths() -> Vec<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(FILE)));
    beside.into_iter().chain([std::env::temp_dir().join(FILE)]).collect()
}

/// Makes every panic of the process leave a record before the default hook prints it (and, in a release build, the
/// process ends).
pub fn install() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let thread = std::thread::current();
        let location = info.location().map_or("?".to_string(), |l| l.to_string());
        let payload = info.payload();
        let message = payload.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "?".to_string());
        let record = text(seconds, thread.name().unwrap_or("?"), &location, &message, &recent_lines());
        match paths().into_iter().find(|path| append(path, &record).is_ok()) {
            Some(path) => eprintln!("the panic is recorded in {}", path.display()),
            None => eprintln!("the panic could not be recorded:\n{record}"),
        }
        default(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_commands_are_kept_in_order() {
        let mut recent = Recent::new();
        for k in 1..=KEEP + 6 {
            recent.push(format!("command {k}"));
        }
        let lines = recent.lines(3);
        assert!(lines.starts_with(&format!("commands taken up: {} (the last {KEEP} follow", KEEP + 6)), "{lines}");
        assert!(!lines.contains("command 6\n") && lines.contains("  7. command 7\n"), "the oldest are dropped: {lines}");
        assert!(lines.contains(&format!("  {0}. command {0}\nsteps played after the last command: 3\n", KEEP + 6)), "{lines}");
    }

    #[test]
    fn a_record_says_when_where_and_what() {
        assert_eq!(date_time(0), "1970-01-01 00:00:00");
        assert_eq!(date_time(951_782_400 + 86_399), "2000-02-29 23:59:59");
        assert_eq!(date_time(1_794_578_709), "2026-11-13 14:05:09");
        let mut recent = Recent::new();
        recent.push("City(apart 50)".to_string());
        recent.push("Panic".to_string());
        let record = text(1_794_578_709, "core", "worker.rs:1:2", "it broke", &recent.lines(0));
        let expected = "== tetra-viewer panic, 2026-11-13 14:05:09 UTC\nthread: core\nat: worker.rs:1:2\nmessage: it broke\n\
                        commands taken up: 2 (the last 2 follow, the newest last)\n  1. City(apart 50)\n  2. Panic\nsteps played after the last command: 0\n\n";
        assert_eq!(record, expected);
    }

    #[test]
    fn records_are_appended_to_the_file() {
        let path = std::env::temp_dir().join(format!("tetra-viewer-record-test-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        append(&path, "first\n").unwrap();
        append(&path, "second\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first\nsecond\n");
        std::fs::remove_file(&path).unwrap();
        assert!(paths().len() >= 2 && paths().iter().all(|p| p.ends_with(FILE)));
    }
}
