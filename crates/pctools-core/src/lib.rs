//! PC Tools core: the models, the health score, the disk usage scan and the
//! action contract. Nothing in this crate talks to Windows directly and nothing
//! in it draws a window, so all of it is unit-testable on any OS.
//!
//! Windows-specific reads live in `pctools-win`, which implements
//! [`probe::SystemProbe`]. The GUI and the CLI are two faces on this crate.

pub mod action;
pub mod autostart;
pub mod boot;
pub mod checks;
pub mod clean;
pub mod cleanup;
pub mod crashes;
pub mod diskhistory;
pub mod drivers;
pub mod drives;
pub mod duplicates;
pub mod exit;
pub mod format;
pub mod growth;
pub mod guide;
pub mod health;
pub mod help;
pub mod journal;
pub mod json;
pub mod latency;
pub mod log;
pub mod model;
pub mod net;
pub mod ntfs;
pub mod probe;
pub mod profiles;
pub mod receipts;
pub mod report;
pub mod runner;
pub mod services;
pub mod sleep;
pub mod snapshot;
pub mod software;
pub mod steps;
pub mod tweaks;
pub mod usage;
pub mod winspace;

pub use format::format_bytes;

/// Where PC Tools keeps its backups, profiles and logs:
/// `%LOCALAPPDATA%\PCTools`.
pub fn data_dir() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("PCTools")
}

/// The version string shown in the window title, the CLI and reports.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
