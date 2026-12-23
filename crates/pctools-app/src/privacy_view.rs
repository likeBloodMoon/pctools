//! Diagnose's privacy overview: what used the camera, microphone and
//! location, and what each browser extension may do. Read-only.

use eframe::egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::format::date_time;
use pctools_core::privacy::{Extension, Overview, Power, Sensor, Use};

use crate::demo;
use crate::job::Job;
use crate::theme::p;
use crate::ui;
use crate::widgets;

/// Uses listed per sensor before the rest are counted.
const SHOWN: usize = 5;

#[derive(Default)]
pub struct PrivacyView {
    job: Job<Overview>,
}

pub fn view(v: &mut PrivacyView, ui: &mut Ui) {
    v.job.poll();
    if v.job.is_idle() {
        v.job = Job::spawn(ui.ctx(), || {
            if demo::enabled() {
                demo::privacy()
            } else {
                pctools_win::privacy::overview()
            }
        });
    }
    let mut again = false;
    ui.horizontal(|ui| {
        let done = v.job.done().is_some();
        ui::beside_controls(
            ui,
            |ui| {
                ui::secondary(
                    ui,
                    "What used your camera, microphone and location, from Windows' own record for your account, and what your browser extensions may do.",
                )
            },
            |ui| again = ui::button_enabled(ui, done, icon::ARROWS_CLOCKWISE, "Check again").clicked(),
        );
    });
    if again {
        v.job = Job::Idle;
        ui.ctx().request_repaint();
        return;
    }
    let Some(o) = v.job.done() else {
        ui::loading_card(ui, "Reading Windows' record and the browsers' extensions…");
        return;
    };
    for note in &o.unread {
        ui::caption(ui, note);
    }
    for sensor in Sensor::ALL {
        sensor_row(ui, sensor, &o.uses);
    }
    ui.add_space(4.0);
    if ui::button(ui, icon::GEAR_SIX, "Change what apps may use").clicked() {
        widgets::open_settings("ms-settings:privacy");
    }

    ui::section(ui, "Browser extensions");
    if o.extensions.is_empty() {
        ui::caption(ui, "None found in Chrome, Edge, Brave, Vivaldi, Opera or Firefox for your account.");
        return;
    }
    let on = o.extensions.iter().filter(|e| e.enabled != Some(false));
    let everywhere = on.clone().filter(|e| e.powers.contains(&Power::AllSites)).count();
    ui::caption(
        ui,
        &format!(
            "{} of {} on can read and change every website. Ad blockers and password managers need that; ask yourself whether the others do. Remove one in the browser it is in.",
            everywhere,
            on.count()
        ),
    );
    ui.add_space(4.0);
    for (i, e) in o.extensions.iter().enumerate() {
        ui.push_id(i, |ui| extension_row(ui, e));
    }
}

fn sensor_row(ui: &mut Ui, sensor: Sensor, uses: &[Use]) {
    let pal = p();
    let glyph = match sensor {
        Sensor::Camera => icon::VIDEO_CAMERA,
        Sensor::Microphone => icon::MICROPHONE,
        Sensor::Location => icon::MAP_PIN,
    };
    let mine: Vec<&Use> = uses.iter().filter(|u| u.sensor == sensor).collect();
    let on = mine.iter().any(|u| u.stopped.is_none());
    let mut lines: Vec<String> = mine
        .iter()
        .take(SHOWN)
        .map(|u| match u.stopped {
            None => format!("{}: in use now, since {}", u.app, date_time(&u.started)),
            Some(_) => format!("{}: {}", u.app, date_time(&u.started)),
        })
        .collect();
    if mine.is_empty() {
        lines.push("Windows has no use on record.".into());
    }
    if mine.len() > SHOWN {
        lines.push(format!("and {} more, longer ago", mine.len() - SHOWN));
    }
    let color = if on { pal.accent_text } else { pal.text2 };
    ui::settings_row_tinted(ui, glyph, color, sensor.label(), &lines.join("\n"), |ui| {
        if on {
            ui::badge(ui, "In use", pal.accent_text);
        }
    });
}

fn extension_row(ui: &mut Ui, e: &Extension) {
    let pal = p();
    let off = e.enabled == Some(false);
    let odd = e.origin.is_some() && !off;
    let color = if odd { pal.caution } else { pal.text2 };
    let where_ = if e.profile == "Default" {
        e.browser.clone()
    } else {
        format!("{} ({})", e.browser, e.profile)
    };
    let mut text = format!("{where_} · version {}", e.version);
    text.push('\n');
    if e.powers.is_empty() {
        text.push_str("Asks for nothing far-reaching.");
    } else {
        let powers: Vec<_> = e.powers.iter().map(|p| p.label()).collect();
        text.push_str(&format!("Can {}.", powers.join(", ")));
    }
    ui::settings_row_tinted(ui, icon::PUZZLE_PIECE, color, &e.name, &text, |ui| {
        if off {
            ui.label(RichText::new("Off").color(pal.text2));
        }
        if let Some(o) = e.origin {
            ui::badge(ui, o.label(), if odd { pal.caution } else { pal.text3 });
        }
    });
}
