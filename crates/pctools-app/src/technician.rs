//! Technician: check a PC, leave its owner a page to read, and compare every
//! PC checked so far. In the sidebar only when PC Tools runs from a stick;
//! Ctrl+K finds it anywhere, to set one up.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::format::{count, date_time, format_bytes};
use pctools_core::health::{ReportOptions, Severity, build_report};
use pctools_core::log::Logger;
use pctools_core::technician::{self, Collected, Comparison, Pc};

use crate::demo;
use crate::job::Job;
use crate::theme::p;
use crate::ui::{self, Level};
use crate::widgets;

#[derive(Default)]
pub struct TechnicianPage {
    note: String,
    collect: Job<Result<Collected, String>>,
    known: Job<Result<Comparison, String>>,
    /// The last collected report is already in `known`.
    counted: bool,
    folder: String,
    set_up: Option<Result<PathBuf, String>>,
    problem: Option<String>,
}

impl TechnicianPage {
    pub fn busy(&self) -> bool {
        self.collect.is_running()
    }
}

fn read(ctx: &egui::Context) -> Job<Result<Comparison, String>> {
    Job::spawn(ctx, || {
        if demo::enabled() {
            return Ok(demo::technician());
        }
        let dir = pctools_win::output_dir();
        if dir.is_dir() {
            technician::read_dir(&dir)
        } else {
            Ok(Comparison::default())
        }
    })
}

pub fn page(t: &mut TechnicianPage, ui: &mut Ui, logger: &Arc<Logger>) {
    t.collect.poll();
    t.known.poll();
    if t.known.is_idle() {
        t.known = read(ui.ctx());
    }
    if !t.counted && matches!(t.collect.done(), Some(Ok(_))) {
        t.counted = true;
        t.known = read(ui.ctx());
    }

    ui::page_header(
        ui,
        "Technician",
        "Look after several PCs: check each one, leave its owner a page they can read, and compare them all.",
    );
    match pctools_core::stick() {
        Some(s) => ui::info_bar(
            ui,
            Level::Info,
            "Running from the stick",
            &format!(
                "PC Tools saves nothing on this PC. Its history and undo values are in {}.",
                s.this_pc.display()
            ),
        ),
        None => set_up_card(t, ui),
    }

    ui::section(ui, "This PC");
    ui::card(ui, |ui| {
        ui.label(RichText::new("A note for the owner").color(p().text));
        ui::caption(
            ui,
            "Optional. It goes on their page, above what was done today and what still needs attention.",
        );
        ui.add_space(4.0);
        let edit = ui.add_enabled(
            !t.collect.is_running(),
            egui::TextEdit::multiline(&mut t.note)
                .desired_rows(3)
                .desired_width(ui.available_width().min(720.0))
                .margin(egui::vec2(8.0, 6.0)),
        );
        edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, "A note for the owner"));
        ui.add_space(8.0);
        if t.collect.is_running() {
            ui::working(ui, "Checking this PC…");
        } else if ui::primary_button(ui, icon::CLIPBOARD_TEXT, "Check and save this PC").clicked() {
            let (note, logger) = (t.note.clone(), Arc::clone(logger));
            t.counted = false;
            t.collect = Job::spawn(ui.ctx(), move || {
                let report = if demo::enabled() {
                    build_report(&demo::DemoProbe, &ReportOptions::default())
                } else {
                    build_report(&pctools_win::WindowsProbe, &ReportOptions::default())
                };
                let journal = logger.journal().map(|j| j.read()).unwrap_or_default();
                let saved = technician::collect(&pctools_win::output_dir(), &report, &journal, &note);
                match &saved {
                    Ok(c) => logger.info(format!("Report collected: {}", c.report.display())),
                    Err(e) => logger.warn(e),
                }
                saved
            });
        }
        match t.collect.done() {
            Some(Ok(c)) => {
                ui.add_space(8.0);
                ui::caption(ui, &format!("Saved in {}", c.report.parent().unwrap_or(&c.report).display()));
                ui.horizontal(|ui| {
                    if ui::button(ui, icon::FILE_HTML, "Open the owner's page").clicked() {
                        widgets::open_folder(&c.summary);
                    }
                    if ui::button(ui, icon::FOLDER_OPEN, "Show in folder").clicked() {
                        widgets::reveal_in_explorer(&c.report);
                    }
                });
            }
            Some(Err(e)) => {
                ui.add_space(8.0);
                ui::info_bar(ui, Level::Bad, "", e);
            }
            None => {}
        }
    });

    ui::section(ui, "PCs checked so far");
    let known = match t.known.done() {
        None => return ui::loading_card(ui, "Reading the saved reports…"),
        Some(Err(e)) => return ui::info_bar(ui, Level::Caution, "", e),
        Some(Ok(k)) => k,
    };
    if known.pcs.is_empty() {
        return ui::caption(ui, "None yet. Each PC you check here is added to this list.");
    }
    if known.pcs.len() > 1 {
        let mut open = false;
        ui.horizontal(|ui| {
            open = ui::button(ui, icon::TABLE, "Open the comparison").clicked();
            ui.label(
                RichText::new(format!(
                    "{}, the one that needs the most work first",
                    count(known.pcs.len() as u64, "PC")
                ))
                .color(p().text2),
            );
        });
        ui.add_space(4.0);
        if open {
            let file = pctools_win::output_dir().join("PCs compared.html");
            match std::fs::write(&file, technician::comparison_html(known)) {
                Ok(()) => {
                    t.problem = None;
                    widgets::open_folder(&file);
                }
                Err(e) => t.problem = Some(format!("Could not write {}: {e}", file.display())),
            }
        }
    }
    if let Some(e) = &t.problem {
        ui::info_bar(ui, Level::Bad, "", e);
    }
    for (i, pc) in known.pcs.iter().enumerate() {
        ui.push_id(i, |ui| pc_row(ui, pc));
    }
    if !known.skipped.is_empty() {
        let names: Vec<_> = known
            .skipped
            .iter()
            .map(|(f, _)| f.file_name().unwrap_or_default().to_string_lossy().into_owned())
            .collect();
        ui.add_space(6.0);
        ui::caption(ui, &format!("Not PC Tools reports, so left out: {}", names.join(", ")));
    }
}

fn pc_row(ui: &mut Ui, pc: &Pc) {
    let v = pc.latest();
    let mut facts = vec![v.windows.clone()];
    if let Some((drive, free, size)) = &v.fullest {
        facts.push(format!("{drive} {} free of {}", format_bytes(*free), format_bytes(*size)));
    }
    if !v.bad_disks.is_empty() {
        facts.push(format!("disk needs attention: {}", v.bad_disks.join(", ")));
    }
    facts.push(format!("checked {}", date_time(&v.generated)));
    facts.retain(|f| !f.is_empty());
    let mut text = facts.join(" · ");
    if pc.visits.len() > 1 {
        let (gone, new) = pc.changes();
        text.push_str(&format!(
            "\nSince {}: score {} to {}, {} gone, {} new.",
            date_time(&pc.first().generated),
            pc.first().score,
            v.score,
            count(gone.len() as u64, "finding"),
            new.len()
        ));
    }
    let color = widgets::score_color(v.score);
    ui::settings_row_tinted(ui, icon::DESKTOP_TOWER, color, &pc.computer, &text, |ui| {
        ui::fixed(ui, 64.0, egui::Align::Max, |ui| {
            ui.label(RichText::new(v.score.to_string()).font(crate::theme::semibold(20.0)).color(color))
        });
        for (severity, word, level) in [
            (Severity::Warning, "warning", Level::Caution),
            (Severity::Critical, "critical", Level::Bad),
        ] {
            let n = v.count(severity);
            if n > 0 {
                let text = if severity == Severity::Critical {
                    format!("{n} {word}")
                } else {
                    count(n as u64, word)
                };
                ui::badge(ui, &text, level.color());
            }
        }
    });
    ui.add_space(4.0);
}

fn set_up_card(t: &mut TechnicianPage, ui: &mut Ui) {
    ui::card(ui, |ui| {
        ui.label(
            RichText::new("Set up a USB stick")
                .font(crate::theme::semibold(15.0))
                .color(p().text),
        );
        ui::caption(
            ui,
            "Copies PC Tools to the stick with a folder named \"PC Tools data\" beside it. Started from there, it keeps every report, its history and its undo values on the stick and nothing on the PC.",
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut t.folder)
                    .hint_text(r"E:\")
                    .desired_width(260.0)
                    .margin(egui::vec2(8.0, 6.0)),
            );
            edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "The stick, or a folder on it"));
            let ready = !t.folder.trim().is_empty() && !demo::enabled();
            if ui::button_enabled(ui, ready, icon::USB, "Set up").clicked() {
                t.set_up = Some(pctools_win::technician::set_up(std::path::Path::new(t.folder.trim())));
            }
        });
        match &t.set_up {
            Some(Ok(at)) => {
                ui.add_space(6.0);
                ui::info_bar(
                    ui,
                    Level::Good,
                    "Ready",
                    &format!("Start pctools.exe in {} on the PC you want to check.", at.display()),
                );
            }
            Some(Err(e)) => {
                ui.add_space(6.0);
                ui::info_bar(ui, Level::Bad, "", &format!("Not set up: {e}."));
            }
            None => {}
        }
    });
}
