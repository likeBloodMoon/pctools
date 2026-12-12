//! "What Windows itself uses" on the Storage page.

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::format::format_bytes;
use pctools_core::winspace::{Advice, Item, Kind, Previous, WindowsSpace};

use crate::demo;
use crate::job::Job;
use crate::theme::p;
use crate::ui;

#[derive(Default)]
pub struct WinSpace {
    report: Job<WindowsSpace>,
    component: Job<Item>,
}

/// What the section asks the page to do.
pub enum Wish {
    OpenMaintenance,
}

pub fn section(w: &mut WinSpace, ui: &mut Ui, is_admin: bool) -> Option<Wish> {
    w.report.poll();
    w.component.poll();
    if matches!(w.report, Job::Idle) {
        w.report = Job::spawn(ui.ctx(), move || {
            if demo::enabled() {
                demo::winspace(is_admin)
            } else {
                pctools_win::winspace::report(is_admin)
            }
        });
    }
    if let (Some(item), Some(report)) = (w.component.done().cloned(), w.report.done_mut()) {
        if let Some(slot) = report.items.iter_mut().find(|i| i.kind == Kind::ComponentStore) {
            *slot = item;
            report.sort();
        }
        w.component = Job::Idle;
    }

    ui::section(ui, "What Windows itself uses");
    let Some(report) = w.report.done() else {
        ui::loading_card(ui, "Measuring Windows' own files…");
        return None;
    };
    let pal = p();
    let mut wish = None;
    let mut measure = false;
    ui::card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{} on the system drive", format_bytes(report.total())))
                    .size(18.0)
                    .strong(),
            );
            ui.label(RichText::new(format!("· safe cleanups would free {}", format_bytes(report.cleanable()))).color(pal.text2));
        });
        ui::caption(
            ui,
            "Hidden system files Explorer doesn't show you. Each says what it's for and whether to touch it.",
        );
        if report.cleanable() > 0 && ui::button(ui, icon::BROOM, "Clean these in Maintenance").clicked() {
            wish = Some(Wish::OpenMaintenance);
        }
    });
    ui.add_space(6.0);
    for i in &report.items {
        let (glyph, badge, color, how) = match i.kind.advice() {
            // Windows.old says why it can't be cleaned in its note.
            _ if i.previous == Some(Previous::None) => (icon::BROOM, "None", pal.text3, ""),
            _ if matches!(i.previous, Some(Previous::TooYoung { .. })) => (icon::BROOM, "Not yet", pal.text3, ""),
            Advice::Clean(_) => (icon::BROOM, "Safe to clean", pal.good, "Maintenance removes it safely."),
            Advice::Choice(how) => (icon::SLIDERS_HORIZONTAL, "Your choice", pal.accent_text, how),
            Advice::LeaveAlone(why) => (icon::LOCK_SIMPLE, "Leave alone", pal.text2, why),
        };
        let mut text = format!("{} {how}", i.kind.what()).trim_end().to_string();
        if let Some(note) = &i.note {
            text.push_str(&format!("\n{note}"));
        }
        let help: &'static str = pctools_core::help::topic(&i.kind.help_id()).map_or("", |t| t.id);
        ui::settings_row(ui, glyph, i.kind.title(), &text, |ui| {
            match i.bytes {
                Some(b) => {
                    ui.label(RichText::new(format_bytes(b)).strong());
                }
                None if i.kind == Kind::ComponentStore && is_admin => {
                    if w.component.is_running() {
                        ui.spinner();
                    } else if ui::button(ui, icon::RULER, "Measure")
                        .on_hover_text("DISM takes a minute or two")
                        .clicked()
                    {
                        measure = true;
                    }
                }
                None => {
                    ui.label(RichText::new("—").color(pal.text3));
                }
            }
            ui.add_space(4.0);
            ui::fixed(ui, 96.0, egui::Align::Min, |ui| ui::badge(ui, badge, color));
            ui::help_button(ui, help);
        });
        ui.add_space(4.0);
    }
    if measure {
        w.component = Job::spawn(ui.ctx(), || {
            if demo::enabled() {
                std::thread::sleep(std::time::Duration::from_secs(2));
                demo::component_store()
            } else {
                pctools_win::winspace::component_store()
            }
        });
    }
    wish
}
