//! Diagnose's autostart audit: everything that starts by itself, worth-a-look
//! entries first. Read-only.

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::autostart::{Audit, Entry, Flag};
use pctools_core::snapshot::Kind;

use crate::demo;
use crate::job::Job;
use crate::theme::p;
use crate::ui::{self, Level};

#[derive(Default)]
pub struct AutostartView {
    job: Job<Result<Audit, String>>,
    show_fine: bool,
}

impl AutostartView {
    fn start(&mut self, ctx: &egui::Context) {
        self.job = Job::spawn(ctx, || {
            if demo::enabled() {
                Ok(demo::autostart())
            } else {
                pctools_win::autostart_audit()
            }
        });
    }
}

fn glyph(kind: Kind) -> &'static str {
    match kind {
        Kind::Autostart => icon::ROCKET_LAUNCH,
        Kind::Service => icon::GEAR_SIX,
        Kind::Task => icon::CALENDAR_CHECK,
        Kind::Hook => icon::PLUG,
        _ => icon::QUESTION,
    }
}

/// The audit; true when "Open startup apps" was pressed.
pub fn view(v: &mut AutostartView, ui: &mut Ui, is_admin: bool) -> bool {
    v.job.poll();
    if v.job.is_idle() {
        v.start(ui.ctx());
    }
    ui::secondary(
        ui,
        "Everything that starts by itself: startup apps, services from other makers, scheduled tasks outside Microsoft's own, and hooks into Windows. Each program's signature is checked. PC Tools only reports: switch startup apps off on Tweaks, or uninstall what you don't know.",
    );
    ui.add_space(4.0);
    let open = ui::button(ui, icon::ARROW_RIGHT, "Open startup apps").clicked();
    ui.add_space(4.0);
    if !is_admin && !demo::enabled() {
        ui::info_bar(
            ui,
            Level::Info,
            "",
            "Some services and hooks are only readable as administrator; restart as admin for the full list.",
        );
    }
    let audit = match v.job.done() {
        None => {
            ui::loading_card(ui, "Reading what starts with Windows and checking signatures…");
            return open;
        }
        Some(Err(e)) => {
            ui::info_bar(ui, Level::Bad, "", e);
            return open;
        }
        Some(Ok(a)) => a.clone(),
    };
    let pal = p();
    let worth = audit.entries.iter().filter(|e| e.flags.iter().any(|f| *f != Flag::New)).count();
    let new = audit.entries.iter().filter(|e| e.flags.contains(&Flag::New)).count();
    ui.horizontal(|ui| {
        let summary = if worth == 0 {
            format!("{} start by themselves; none looks odd.", audit.entries.len())
        } else {
            format!("{} start by themselves; {worth} worth a look.", audit.entries.len())
        };
        ui.label(RichText::new(summary).color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::button(ui, icon::ARROWS_CLOCKWISE, "Check again").clicked() {
                v.start(ui.ctx());
            }
        });
    });
    ui::caption(
        ui,
        &match audit.compared_with {
            Some(t) => format!(
                "\"New\" means not there at the snapshot of {} ({new} new).",
                pctools_core::format::date_time(&t)
            ),
            None => "Take a snapshot on History to see what is new next time.".to_string(),
        },
    );
    ui.add_space(6.0);
    let (flagged, fine): (Vec<&Entry>, Vec<&Entry>) = audit.entries.iter().partition(|e| !e.flags.is_empty());
    for e in &flagged {
        row(ui, e);
    }
    if !fine.is_empty() {
        ui.add_space(8.0);
        let label = if v.show_fine {
            "Hide the ones that look fine".to_string()
        } else {
            format!("Show the {} that look fine", fine.len())
        };
        if ui::button(ui, if v.show_fine { icon::CARET_UP } else { icon::CARET_DOWN }, &label).clicked() {
            v.show_fine = !v.show_fine;
        }
        if v.show_fine {
            ui.add_space(6.0);
            for e in &fine {
                row(ui, e);
            }
        }
    }
    open
}

fn row(ui: &mut Ui, e: &Entry) {
    let pal = p();
    let worry = e.flags.iter().any(|f| *f != Flag::New);
    let color = if worry {
        pal.caution
    } else if e.flags.contains(&Flag::New) {
        pal.accent_text
    } else {
        pal.text2
    };
    let mut text = format!("{} · {}", e.kind.label(), e.signature.label());
    for n in &e.notes {
        text.push_str(" · ");
        text.push_str(n);
    }
    text.push('\n');
    let command: String = e.command.chars().take(160).collect();
    text.push_str(&command);
    ui.push_id((e.kind, &e.name), |ui| {
        ui::settings_row_tinted(ui, glyph(e.kind), color, &e.name, &text, |ui| {
            for f in &e.flags {
                let c = if *f == Flag::New { pal.accent_text } else { pal.caution };
                // Sentence case, as every badge is; the label itself is
                // lower case for the command line's lists.
                let mut label = f.label().to_string();
                if let Some(first) = label.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                ui::badge(ui, &label, c);
            }
        });
    });
}
