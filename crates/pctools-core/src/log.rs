//! Local log file, rotated at 2 MB. Nothing is ever sent anywhere.
//!
//! Lives in `%LOCALAPPDATA%\PCTools\logs\pctools.log`; the previous file is
//! kept as `pctools.log.1`. The GUI's Log page shows the same lines.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::Local;

pub const ROTATE_AT_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

pub struct Logger {
    path: Option<PathBuf>,
    lines: Mutex<Vec<String>>,
    journal: Option<crate::journal::Journal>,
}

impl Logger {
    /// Logs to the standard location, or only in memory if it cannot be found.
    /// Also keeps the change journal in its standard place.
    pub fn new() -> Self {
        Self {
            journal: Some(crate::journal::Journal::at(crate::journal::Journal::default_path())),
            ..Self::at(default_dir())
        }
    }

    /// Logs to `dir` (or only in memory) and keeps no journal: for tests.
    pub fn at(dir: Option<PathBuf>) -> Self {
        let path = dir.and_then(|d| fs::create_dir_all(&d).ok().map(|_| d.join("pctools.log")));
        Self {
            path,
            lines: Mutex::new(Vec::new()),
            journal: None,
        }
    }

    /// The same logger with its journal somewhere else, or none.
    pub fn with_journal(self, journal: Option<crate::journal::Journal>) -> Self {
        Self { journal, ..self }
    }

    pub fn journal(&self) -> Option<&crate::journal::Journal> {
        self.journal.as_ref()
    }

    /// Writes down a change that wasn't run as an action, such as a new
    /// schedule.
    pub fn note(&self, action: &str, title: &str, detail: &str, undo: Option<crate::journal::Undo>) {
        use crate::action::{ActionResult, Mode, Status};
        self.record(&ActionResult::simple(action, Mode::Apply, Status::Success, detail), title, undo);
    }

    /// Writes a change to the journal, if it changed something.
    pub fn record(&self, result: &crate::action::ActionResult, title: &str, undo: Option<crate::journal::Undo>) {
        if let Some(j) = &self.journal {
            j.record(result, title, undo);
        }
    }

    pub fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    pub fn write(&self, level: Level, message: impl AsRef<str>) {
        let line = format!(
            "{} [{}] {}",
            Local::now().format("%Y-%m-%d %H:%M:%S"),
            level.tag(),
            message.as_ref()
        );
        if let Some(path) = &self.path {
            // Logging must never take the app down; a failed write is dropped.
            let _ = append(path, &line);
        }
        if let Ok(mut lines) = self.lines.lock() {
            lines.push(line);
        }
    }

    pub fn info(&self, message: impl AsRef<str>) {
        self.write(Level::Info, message)
    }

    pub fn warn(&self, message: impl AsRef<str>) {
        self.write(Level::Warn, message)
    }

    pub fn error(&self, message: impl AsRef<str>) {
        self.write(Level::Error, message)
    }

    /// This session's lines, oldest first.
    pub fn session_lines(&self) -> Vec<String> {
        self.with_session_lines(<[String]>::to_vec)
    }

    /// Reads this session's lines in place, without copying them.
    pub fn with_session_lines<R>(&self, read: impl FnOnce(&[String]) -> R) -> R {
        match self.lines.lock() {
            Ok(lines) => read(&lines),
            Err(_) => read(&[]),
        }
    }
}

impl Default for Logger {
    fn default() -> Self {
        Self::new()
    }
}

fn append(path: &PathBuf, line: &str) -> std::io::Result<()> {
    if fs::metadata(path).map(|m| m.len() >= ROTATE_AT_BYTES).unwrap_or(false) {
        let previous = path.with_extension("log.1");
        let _ = fs::remove_file(&previous);
        fs::rename(path, &previous)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}

fn default_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|base| base.join("PCTools").join("logs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_rotates() {
        let dir = std::env::temp_dir().join(format!("pctools-log-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let logger = Logger::at(Some(dir.clone()));
        let path = logger.path().unwrap().clone();

        logger.info("first");
        assert!(fs::read_to_string(&path).unwrap().contains("[INFO] first"));

        // Fill past the limit; the next write rotates.
        fs::write(&path, vec![b'x'; ROTATE_AT_BYTES as usize]).unwrap();
        logger.warn("after rotation");
        assert!(fs::read_to_string(&path).unwrap().contains("[WARN] after rotation"));
        assert_eq!(fs::metadata(path.with_extension("log.1")).unwrap().len(), ROTATE_AT_BYTES);
        assert_eq!(logger.session_lines().len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
