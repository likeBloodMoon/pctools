//! The Health page's "Windows and hardware" rows: support status, Secure
//! Boot certificates, activation, devices, memory and Defender exclusions.

use eframe::egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::checks::backup::Ready;
use pctools_core::checks::defender::{self, Exclusions};
use pctools_core::checks::devices::{self, ProblemDevice};
use pctools_core::checks::firmware::FirmwareAge;
use pctools_core::checks::secureboot::State as Certs;
use pctools_core::checks::support::Verdict;
use pctools_core::checks::{COMMIT_TIGHT, PcChecks};

use crate::theme::p;
use crate::ui::{self, Level};

pub fn section(ui: &mut Ui, c: &PcChecks, is_admin: bool) {
    ui::section(ui, "Windows and hardware");

    ui::revealed(ui, &["windows/support"], |ui| match &c.support {
        Ok(s) => {
            let (label, level) = match s.verdict {
                Verdict::Supported { .. } => ("Supported", Level::Good),
                Verdict::Esu { .. } => ("Extended updates", Level::Caution),
                Verdict::Ended { .. } => ("No updates", Level::Bad),
                Verdict::Unknown => ("Unknown", Level::Neutral),
            };
            row(ui, icon::WINDOWS_LOGO, &s.name(), &s.sentence(), label, level, "windows/support");
        }
        Err(e) => unreadable(ui, icon::WINDOWS_LOGO, "Windows support", e),
    });

    ui::revealed(ui, &["windows/secure-boot"], |ui| match &c.secure_boot {
        Ok(b) => {
            let (label, level) = match b.state {
                Certs::Updated => ("2023 certificates", Level::Good),
                Certs::NotInUse => ("Off", Level::Neutral),
                Certs::Partly(_) | Certs::InProgress => ("In progress", Level::Info),
                Certs::Failed(_) | Certs::NotUpdated => ("Still 2011", Level::Caution),
                Certs::Unknown => ("Unknown", Level::Neutral),
            };
            let mut text = b.sentence();
            if b.firmware.is_none() && !is_admin && b.state != Certs::NotInUse {
                text.push_str(" Restart as admin to read the firmware itself.");
            }
            row(
                ui,
                icon::SHIELD_CHECKERED,
                "Secure Boot certificates",
                &text,
                label,
                level,
                "windows/secure-boot",
            );
        }
        Err(e) => unreadable(ui, icon::SHIELD_CHECKERED, "Secure Boot certificates", e),
    });

    ui::revealed(ui, &["windows/firmware"], |ui| match &c.firmware {
        Ok(f) => firmware_row(ui, f),
        Err(e) => unreadable(ui, icon::CIRCUITRY, "Firmware", e),
    });

    ui::revealed(ui, &["windows/activation"], |ui| match &c.activation {
        Ok(a) => {
            let level = if a.activated() { Level::Good } else { Level::Caution };
            let badge = if a.activated() { "Activated" } else { "Not activated" };
            row(ui, icon::KEY, a.status_label(), a.channel(), badge, level, "windows/activation");
        }
        Err(e) => unreadable(ui, icon::KEY, "Activation", e),
    });

    ui::revealed(ui, &["devices/problem"], |ui| match &c.devices {
        Ok(list) => device_rows(ui, list),
        Err(e) => unreadable(ui, icon::CPU, "Devices", e),
    });

    ui::revealed(ui, &["memory/errors", "memory/commit"], |ui| match &c.memory {
        Ok(m) => {
            let level = if m.last_test.as_ref().is_some_and(|t| t.errors) {
                Level::Bad
            } else if m.corrected > 0 || m.commit_fraction().is_some_and(|f| f >= COMMIT_TIGHT) {
                Level::Caution
            } else {
                Level::Good
            };
            let badge = match level {
                Level::Bad => "Errors",
                Level::Caution => "Look at it",
                _ => "Fine",
            };
            let topic = if m.commit_fraction().is_some_and(|f| f >= COMMIT_TIGHT) {
                "memory/commit"
            } else {
                "memory/errors"
            };
            row(ui, icon::MEMORY, "Memory", &m.sentence(), badge, level, topic);
        }
        Err(e) => unreadable(ui, icon::MEMORY, "Memory", e),
    });

    ui::revealed(ui, &["security/exclusions"], |ui| match &c.exclusions {
        Ok(e) => exclusion_rows(ui, e),
        Err(e) => unreadable(ui, icon::SHIELD_SLASH, "Defender exclusions", e),
    });

    ui::revealed(ui, &["windows/win11"], |ui| match &c.win11 {
        Some(Ok(w)) => {
            let ready = w.blockers().is_empty();
            let (badge, level) = if ready {
                ("Can upgrade", Level::Good)
            } else {
                ("Can't upgrade", Level::Caution)
            };
            row(ui, icon::WINDOWS_LOGO, "Windows 11", &w.sentence(), badge, level, "windows/win11");
        }
        Some(Err(e)) => unreadable(ui, icon::WINDOWS_LOGO, "Windows 11", e),
        None => {}
    });

    ui::revealed(ui, &["backup/readiness"], |ui| {
        ui::section(ui, "Backups");
        match &c.backup {
            Ok(b) => {
                for (part, ready, text) in b.lines() {
                    let glyph = match part {
                        "System Restore" => icon::CLOCK_COUNTER_CLOCKWISE,
                        "File History" => icon::FOLDERS,
                        "Folder sync" => icon::CLOUD_CHECK,
                        _ => icon::KEY,
                    };
                    let (badge, level) = match ready {
                        Ready::Yes => ("Ready", Level::Good),
                        Ready::Partly => ("Partly", Level::Caution),
                        Ready::No => ("Missing", Level::Caution),
                    };
                    row(ui, glyph, part, &text, badge, level, "backup/readiness");
                }
            }
            Err(e) => unreadable(ui, icon::CLOCK_COUNTER_CLOCKWISE, "Backups", e),
        }
    });
}

pub(crate) fn row(ui: &mut Ui, glyph: &str, title: &str, text: &str, badge: &str, level: Level, topic: &'static str) {
    ui.push_id((title, text), |ui| {
        ui::settings_row_tinted(ui, glyph, level.color(), title, text, |ui| {
            ui::fixed(ui, 132.0, eframe::egui::Align::Max, |ui| ui::badge(ui, badge, level.color()));
            ui::help_button(ui, topic);
            ui::icon_space(ui);
        });
    });
}

/// The firmware's age, with a way to its maker's page where one is known.
fn firmware_row(ui: &mut Ui, f: &FirmwareAge) {
    let text = f.sentence();
    let badge = match f.years {
        _ if f.virtual_machine => "Virtual".to_string(),
        Some(0) => "Recent".to_string(),
        Some(y) => pctools_core::format::count(y as u64, "year"),
        None => "No date".to_string(),
    };
    let level = Level::Neutral;
    ui::settings_row_tinted(ui, icon::CIRCUITRY, level.color(), "Firmware", &text, |ui| {
        ui::fixed(ui, 132.0, eframe::egui::Align::Max, |ui| ui::badge(ui, &badge, level.color()));
        ui::help_button(ui, "windows/firmware");
        match f.support_page {
            Some(url) => {
                if ui::icon_button(ui, icon::ARROW_SQUARE_OUT, 16.0, "Open the maker's support page").clicked() {
                    pctools_win::updates::open_article(url);
                }
            }
            None => ui::icon_space(ui),
        }
    });
}

fn unreadable(ui: &mut Ui, glyph: &str, title: &str, why: &str) {
    ui.push_id(title, |ui| {
        ui::settings_row(ui, glyph, title, &format!("Couldn't check: {why}"), |ui| {
            ui::fixed(ui, 132.0, eframe::egui::Align::Max, |ui| ui::badge(ui, "Not read", p().text3));
            ui::icon_space(ui);
            ui::icon_space(ui);
        });
    });
}

/// A row that opens downwards, with its state kept by the window.
/// Its open state is kept per topic, which each opening row has its own of.
fn opening_row(ui: &mut Ui, glyph: &str, level: Level, title: &str, text: &str, badge: &str, topic: &'static str) -> bool {
    let id = topic;
    let key = ui.make_persistent_id(("checks-open", id));
    let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    ui.push_id(id, |ui| {
        ui::settings_row_tinted(ui, glyph, level.color(), title, text, |ui| {
            ui::fixed(ui, 132.0, eframe::egui::Align::Max, |ui| ui::badge(ui, badge, level.color()));
            ui::help_button(ui, topic);
            if ui::caret(ui, open, "Show the list").clicked() {
                open = !open;
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(key, open));
    open
}

fn device_rows(ui: &mut Ui, list: &[ProblemDevice]) {
    let bad = list.iter().filter(|d| devices::needs_attention(d.code)).count();
    if list.is_empty() {
        row(
            ui,
            icon::CPU,
            "Devices",
            "Every device Windows knows is working.",
            "Fine",
            Level::Good,
            "devices/problem",
        );
        return;
    }
    let (title, level, badge) = if bad > 0 {
        (
            format!("{} with a problem", pctools_core::format::count(bad as u64, "device")),
            Level::Caution,
            "Look at it",
        )
    } else {
        ("Devices".to_string(), Level::Good, "Fine")
    };
    let off = list.len() - bad;
    let text = if off > 0 {
        format!("{off} more switched off or waiting for a restart. Device Manager shows the same list.")
    } else {
        "Device Manager shows the same list.".to_string()
    };
    if opening_row(ui, icon::CPU, level, &title, &text, badge, "devices/problem") {
        let pal = p();
        ui::row_details(ui, |ui| {
            for d in list {
                let color = if devices::needs_attention(d.code) { pal.caution } else { pal.text3 };
                ui.horizontal(|ui| {
                    ui::badge(ui, &format!("Code {}", d.code), color);
                    ui.label(RichText::new(&d.name).color(pal.text));
                    if !d.class.is_empty() {
                        ui.label(RichText::new(&d.class).small().color(pal.text3));
                    }
                });
                ui.label(RichText::new(devices::explain(d.code)).small().color(pal.text2));
                ui.add_space(6.0);
            }
        });
    }
}

fn exclusion_rows(ui: &mut Ui, e: &Exclusions) {
    if e.is_empty() {
        row(
            ui,
            icon::SHIELD_CHECK,
            "Defender exclusions",
            "None: Microsoft Defender scans everything.",
            "None",
            Level::Good,
            "security/exclusions",
        );
        return;
    }
    let risky = defender::risky(e);
    let (level, badge) = if risky.is_empty() {
        (Level::Info, "Look at them")
    } else {
        (Level::Caution, "Wide open")
    };
    let text = if risky.is_empty() {
        format!(
            "{} that Defender skips. None of them opens a wide door.",
            pctools_core::format::count(e.count() as u64, "exclusion")
        )
    } else {
        format!(
            "{} that Defender skips; {} let a lot through.",
            pctools_core::format::count(e.count() as u64, "exclusion"),
            risky.len()
        )
    };
    if opening_row(
        ui,
        icon::SHIELD_WARNING,
        level,
        "Defender exclusions",
        &text,
        badge,
        "security/exclusions",
    ) {
        let pal = p();
        ui::row_details(ui, |ui| {
            for (kind, list) in [("Folder", &e.paths), ("File type", &e.extensions), ("Program", &e.processes)] {
                for item in list {
                    let why = risky.iter().find(|r| &r.item == item).map(|r| r.why);
                    ui.horizontal(|ui| {
                        ui::badge(ui, kind, if why.is_some() { pal.caution } else { pal.text3 });
                        ui.label(RichText::new(item).color(pal.text));
                    });
                    if let Some(why) = why {
                        ui.label(RichText::new(format!("Wide open: {why}.")).small().color(pal.caution));
                    }
                    ui.add_space(4.0);
                }
            }
        });
    }
}
