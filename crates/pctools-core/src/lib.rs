//! PC Tools core: the models, the health score, the disk usage scan and the
//! action contract. Nothing in this crate talks to Windows directly and nothing
//! in it draws a window, so all of it is unit-testable on any OS.
//!
//! Windows-specific reads live in `pctools-win`, which implements
//! [`probe::SystemProbe`]. The GUI and the CLI are two faces on this crate.

pub mod action;
pub mod clean;
pub mod cleanup;
pub mod exit;
pub mod format;
pub mod health;
pub mod log;
pub mod model;
pub mod net;
pub mod probe;
pub mod report;
pub mod runner;
pub mod services;
pub mod tweaks;
pub mod usage;

pub use format::format_bytes;

/// The version string shown in the window title, the CLI and reports.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
