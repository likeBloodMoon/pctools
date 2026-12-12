//! Mappings from PC Tools' grades to the UI's levels and colours, and the
//! Explorer and Settings helpers.

use eframe::egui::Color32;

use pctools_core::health::Severity;
use pctools_core::model::Pressure;

use crate::theme::p;
use crate::ui::Level;

pub fn score_color(score: u8) -> Color32 {
    match score {
        75.. => p().good,
        55..=74 => p().caution,
        _ => p().bad,
    }
}

pub fn severity_level(severity: Severity) -> Level {
    match severity {
        Severity::Critical => Level::Bad,
        Severity::Warning => Level::Caution,
        Severity::Info => Level::Info,
    }
}

pub fn pressure_level(pressure: Pressure) -> Level {
    match pressure {
        Pressure::Comfortable => Level::Good,
        Pressure::Tight => Level::Info,
        Pressure::Low => Level::Caution,
        Pressure::Critical => Level::Bad,
        Pressure::Unknown => Level::Neutral,
    }
}

/// The meter colour for a drive: the accent unless it is running out.
pub fn pressure_color(pressure: Pressure) -> Color32 {
    match pressure {
        Pressure::Low => p().caution,
        Pressure::Critical => p().bad,
        _ => p().accent_fill,
    }
}

/// Shows a file or folder in Explorer, selected. Opens nothing else.
pub fn reveal_in_explorer(path: &std::path::Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer parses its own command line; /select needs the path quoted
        // exactly once, which Command::arg would not guarantee.
        let _ = std::process::Command::new(pctools_win::process::windows_tool("explorer.exe"))
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// Opens a folder in Explorer.
pub fn open_folder(path: &std::path::Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new(pctools_win::process::windows_tool("explorer.exe"))
        .arg(path)
        .spawn();
    #[cfg(not(windows))]
    let _ = path;
}

/// Opens Power Options in Control Panel, by its canonical name.
pub fn open_power_options() {
    #[cfg(windows)]
    let _ = std::process::Command::new(pctools_win::process::windows_tool("control.exe"))
        .args(["/name", "Microsoft.PowerOptions"])
        .spawn();
}

/// Opens a Windows Settings page, e.g. "ms-settings:privacy-location".
pub fn open_settings(uri: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new(pctools_win::process::windows_tool("explorer.exe"))
            .raw_arg(uri)
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = uri;
}
