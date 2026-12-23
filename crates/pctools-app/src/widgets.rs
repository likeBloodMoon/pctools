//! Mappings from PC Tools' grades to the UI's levels and colours, and the
//! Explorer and Settings helpers.

use eframe::egui::Color32;

use pctools_core::health::Severity;
use pctools_core::model::{DiskSpace, Pressure};

use crate::theme::p;
use crate::ui::Level;

pub fn score_color(score: u8) -> Color32 {
    match score {
        75.. => p().good,
        55..=74 => p().caution,
        _ => p().bad,
    }
}

/// The state a health score stands for.
pub fn score_level(score: u8) -> Level {
    match score {
        75.. => Level::Good,
        55..=74 => Level::Caution,
        _ => Level::Bad,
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

/// A drive's colour, the same in its meter and in the space chart: the
/// status colour once it runs out, otherwise its own series colour, by
/// its letter among `drives`.
pub fn drive_color(drive: &str, pressure: Pressure, drives: &[DiskSpace]) -> Color32 {
    match pressure {
        Pressure::Low => p().caution,
        Pressure::Critical => p().bad,
        _ => {
            let mut letters: Vec<&str> = drives.iter().map(|d| d.drive.as_str()).collect();
            letters.sort_unstable();
            crate::charts::color(letters.iter().position(|d| *d == drive).unwrap_or(letters.len()))
        }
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

/// What the buttons under a change's details asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    None,
    Apply,
    Cancel,
}

/// What a preview or a run of a change said, inside its row's details: an
/// InfoBar (information for a preview, as nothing has changed yet), each
/// change on a line, and Apply and Cancel under a preview. `blocked` is why
/// Apply can't be pressed, said beside it; `before` adds a control in front
/// of the buttons, such as a box to tick.
pub fn change_details(
    ui: &mut eframe::egui::Ui,
    left: i8,
    r: &pctools_core::action::ActionResult,
    blocked: Option<&str>,
    before: impl FnOnce(&mut eframe::egui::Ui),
) -> Answer {
    use crate::ui;
    use pctools_core::action::{Mode, Status};
    let preview = r.mode == Mode::Preview && r.status == Status::Success;
    let level = match r.status {
        _ if preview => Level::Info,
        Status::Success => Level::Good,
        Status::Skipped => Level::Info,
        Status::Warning => Level::Caution,
        Status::Failed => Level::Bad,
    };
    let mut answer = Answer::None;
    ui::row_details_from(ui, left, |ui| {
        ui::info_bar(ui, level, "", &r.detail);
        for c in &r.changes {
            ui.label(
                eframe::egui::RichText::new(format!("{}  {}: {}", egui_phosphor::regular::ARROW_RIGHT, c.target, c.what))
                    .small()
                    .color(p().text2),
            );
        }
        if preview {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                before(ui);
                if ui::primary_enabled(ui, blocked.is_none(), "Apply").clicked() {
                    answer = Answer::Apply;
                }
                if ui::button(ui, "Cancel").clicked() {
                    answer = Answer::Cancel;
                }
                if let Some(why) = blocked {
                    ui::caption(ui, why);
                }
            });
        }
        if r.restart_required && r.mode == Mode::Apply {
            ui::caption(ui, "Restart the PC to finish.");
        }
    });
    answer
}
