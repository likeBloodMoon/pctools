//! History's "Did it help?": before-and-after receipts, newest first.

use eframe::egui::Ui;
use egui_phosphor::regular as icon;

use pctools_core::receipts::{Measure, Receipts, Verdict};

use crate::app::Page;
use crate::demo;
use crate::job::Job;
use crate::search::Target;
use crate::ui::{self, Level};

#[derive(Default)]
pub struct ReceiptsView {
    job: Job<Receipts>,
}

/// The receipts; returns where an empty list's button asked to go.
pub fn view(v: &mut ReceiptsView, ui: &mut Ui) -> Option<Target> {
    v.job.poll();
    if v.job.is_idle() {
        v.job = Job::spawn(ui.ctx(), || {
            if demo::enabled() {
                demo::receipts()
            } else {
                pctools_win::receipts::settled()
            }
        });
    }
    ui::secondary(
        ui,
        "Each cleanup is measured in free space before and after. Switching off startup apps or services is measured in how long Windows takes to start, before and at the next start. Start times come from Windows' own boot measurements, which need administrator rights to read.",
    );
    let Some(all) = v.job.done() else {
        ui::loading_card(ui, "Reading the receipts…");
        return None;
    };
    if all.0.is_empty() {
        ui::caption(
            ui,
            "Nothing measured yet. Clean up, or switch off a startup app, and the result shows here.",
        );
        ui.add_space(4.0);
        let mut go = None;
        ui.horizontal(|ui| {
            if ui::button(ui, icon::ARROW_RIGHT, "Open Maintenance").clicked() {
                go = Some(Target::Page(Page::Maintenance));
            }
            if ui::button(ui, icon::ARROW_RIGHT, "Open startup apps").clicked() {
                go = Some(Target::StartupApps);
            }
        });
        return go;
    }
    for (i, r) in all.0.iter().enumerate().rev() {
        let (level, badge, text) = match r.verdict() {
            Verdict::Helped(t) => (Level::Good, "Helped", t),
            Verdict::NoChange(t) => (Level::Neutral, "No change", t),
            Verdict::Worse(t) => (Level::Caution, "Worse", t),
            Verdict::Waiting(t) => (Level::Info, "Waiting", t),
        };
        let glyph = match r.measure {
            Measure::FreeSpace { .. } => icon::HARD_DRIVES,
            Measure::StartTime => icon::TIMER,
        };
        let text = format!("{} · {text}", pctools_core::format::date_time(&r.when));
        ui.push_id(i, |ui| {
            ui::settings_row_tinted(ui, glyph, level.color(), &r.what, &text, |ui| {
                ui::badge(ui, badge, level.color());
            });
        });
    }
    None
}
