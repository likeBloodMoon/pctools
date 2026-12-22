//! Software's Drivers tab: installed drivers with their age and signer, a
//! backup of the third-party ones, and a restore from an earlier backup.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::drivers::{Driver, OLD_YEARS};
use pctools_core::log::Logger;

use crate::demo;
use crate::job::Job;
use crate::theme::p;
use crate::ui::{self, Level};

#[derive(Default)]
pub struct DriversView {
    list: Job<Result<Vec<Driver>, String>>,
    show_windows: bool,
    work: Job<Result<String, String>>,
    /// A backup folder picked for restoring, waiting for "Install them".
    confirm: Option<PathBuf>,
}

/// Where backups go: Documents\PC Tools\Driver backups\<date>.
fn backups_root() -> Option<PathBuf> {
    match pctools_core::stick() {
        // Drivers belong to one PC, so they stay in its folder.
        Some(s) => Some(s.this_pc.join("Driver backups")),
        None => pctools_win::documents_dir().map(|d| d.join("PC Tools").join("Driver backups")),
    }
}

fn backups() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = backups_root()
        .and_then(|r| std::fs::read_dir(r).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    found.sort();
    found.reverse();
    found
}

pub fn view(v: &mut DriversView, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    v.list.poll();
    v.work.poll();
    if v.list.is_idle() {
        v.list = Job::spawn(ui.ctx(), || {
            if demo::enabled() {
                Ok(demo::drivers())
            } else {
                pctools_win::drivers::list()
            }
        });
    }
    let pal = p();
    ui::secondary(
        ui,
        "Drivers from outside Windows come from the PC's or a device's maker, and only those can be backed up: a backup is the quickest way to get a printer, graphics or network card working again after a reset. Restoring installs every driver in a backup, after a restore point.",
    );
    ui.horizontal(|ui| {
        let busy = v.work.is_running();
        if ui::button_enabled(ui, is_admin && !busy, icon::ARCHIVE, "Back up drivers").clicked()
            && let Some(root) = backups_root()
        {
            let dir = root.join(chrono::Local::now().format("%Y-%m-%d %H%M").to_string());
            let logger = Arc::clone(logger);
            v.work = Job::spawn(ui.ctx(), move || {
                if demo::enabled() {
                    return Ok("Demo data: nothing was saved.".into());
                }
                let r = pctools_win::drivers::backup(&dir).map(|n| format!("Saved {n} driver files to {}.", dir.display()));
                match &r {
                    Ok(t) => logger.info(t.clone()),
                    Err(e) => logger.warn(format!("Driver backup: {e}")),
                }
                r
            });
        }
        if !is_admin {
            ui::caption(ui, "Backing up and restoring drivers need administrator rights.");
        }
        if busy {
            ui::working(ui, "pnputil is working…");
        }
    });
    if let Some(r) = v.work.done() {
        match r {
            Ok(t) => ui::info_bar(ui, Level::Good, "", t),
            Err(e) => ui::info_bar(ui, Level::Bad, "", e),
        }
    }

    let saved = backups();
    if !saved.is_empty() {
        ui::section(ui, "Restore from a backup");
        for dir in saved.iter().take(5) {
            let infs = pctools_core::drivers::inf_files(dir).len();
            let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            ui.push_id(dir, |ui| {
                ui::settings_row(
                    ui,
                    icon::ARCHIVE,
                    &name,
                    &format!("{infs} driver files · {}", dir.display()),
                    |ui| {
                        if ui::button_enabled(
                            ui,
                            is_admin && infs > 0 && !v.work.is_running(),
                            icon::ARROW_COUNTER_CLOCKWISE,
                            "Restore",
                        )
                        .clicked()
                        {
                            v.confirm = Some(dir.clone());
                        }
                    },
                );
            });
            if v.confirm.as_ref() == Some(dir) {
                ui::row_details(ui, |ui| {
                    ui.label(RichText::new(format!(
                        "PC Tools makes a restore point, then installs all {infs} drivers in this backup. Drivers already installed are left as they are. Windows may ask for a restart."
                    )).color(pal.text));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui::primary_button(ui, icon::CHECK, "Install them").clicked() {
                            let dir = dir.clone();
                            let logger = Arc::clone(logger);
                            v.work = Job::spawn(ui.ctx(), move || {
                                if demo::enabled() {
                                    return Ok("Demo data: nothing was installed.".into());
                                }
                                pctools_win::repair::create_restore_point("PC Tools: before restoring drivers")
                                    .map_err(|e| format!("No restore point, so nothing was installed: {e}"))?;
                                let (restart, words) = pctools_win::drivers::restore(&dir)?;
                                logger.info(format!("Restored drivers from {}: {words}", dir.display()));
                                Ok(if restart { format!("{words} Restart to finish.") } else { words })
                            });
                            v.confirm = None;
                        }
                        if ui::button(ui, icon::X, "Cancel").clicked() {
                            v.confirm = None;
                        }
                    });
                });
            }
        }
    }

    ui::section(ui, "Installed drivers");
    let list = match v.list.done() {
        None => {
            ui::loading_card(ui, "Reading the drivers…");
            return;
        }
        Some(Err(e)) => {
            ui::info_bar(ui, Level::Bad, "", e);
            return;
        }
        Some(Ok(l)) => l,
    };
    let third = list.iter().filter(|d| d.third_party()).count();
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{} drivers, {third} from outside Windows.", list.len())).color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui::check_label(ui, &mut v.show_windows, "Show Windows' own");
        });
    });
    ui.add_space(6.0);
    for (i, d) in list.iter().filter(|d| v.show_windows || d.third_party()).enumerate() {
        let old = d.third_party() && d.age_years().is_some_and(|y| y >= OLD_YEARS);
        let date = d.date.map(|x| pctools_core::format::date(&x)).unwrap_or_else(|| "no date".into());
        let text = format!(
            "{} · {} · {date} · {}",
            d.provider,
            d.version,
            if d.signer.is_empty() { "unsigned" } else { &d.signer }
        );
        ui.push_id(i, |ui| {
            let glyph = if d.third_party() { icon::CPU } else { icon::WINDOWS_LOGO };
            ui::settings_row_tinted(ui, glyph, if old { pal.caution } else { pal.text2 }, &d.device, &text, |ui| {
                ui::badge(ui, &d.class, pal.text3);
                if old {
                    ui::badge(ui, &format!("{} years old", d.age_years().unwrap_or(0)), pal.caution);
                }
            });
        });
    }
}
