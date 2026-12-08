//! Diagnose, Sleep and battery tab.

use eframe::egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::sleep::{Severity, SleepReport, WakeKind};

use crate::charts;
use crate::theme::{self, p};
use crate::ui::{self, Level};

pub fn level(s: Severity) -> Level {
    match s {
        Severity::Good => Level::Good,
        Severity::Info => Level::Info,
        Severity::Caution => Level::Caution,
        Severity::Bad => Level::Bad,
    }
}

pub fn tab(ui: &mut Ui, r: &SleepReport) {
    let pal = p();
    let timers = r.wakes.iter().filter(|w| w.kind == WakeKind::Timer).count();
    ui.columns(4, |cols| {
        let battery = r.batteries.first().and_then(|b| b.health_percent());
        let (value, detail, lvl) = match battery {
            Some(h) => (
                format!("{h:.0}%"),
                "of its original charge".to_string(),
                if h < 60.0 {
                    Level::Bad
                } else if h < 80.0 {
                    Level::Caution
                } else {
                    Level::Good
                },
            ),
            None => ("–".into(), "No battery".into(), Level::Neutral),
        };
        ui::stat_tile(&mut cols[0], icon::BATTERY_HIGH, "Battery health", &value, &detail, lvl);
        let (value, lvl) = match r.typical_drain() {
            Some(d) => (format!("{d:.1}%/h"), if d > 1.5 { Level::Caution } else { Level::Good }),
            None => ("–".into(), Level::Neutral),
        };
        ui::stat_tile(&mut cols[1], icon::MOON, "Drain asleep", &value, "typical, per hour", lvl);
        ui::stat_tile(
            &mut cols[2],
            icon::SUN_HORIZON,
            "Wake-ups",
            &r.wakes.len().to_string(),
            "last 14 days",
            Level::Neutral,
        );
        ui::stat_tile(
            &mut cols[3],
            icon::ALARM,
            "Woken by timers",
            &timers.to_string(),
            "without anyone there",
            if timers >= 3 { Level::Caution } else { Level::Neutral },
        );
    });
    ui.add_space(12.0);

    let findings = r.findings();
    if !findings.is_empty() {
        ui::section(ui, "What it means");
        for f in &findings {
            let l = level(f.severity);
            ui::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(l.icon()).size(20.0).color(l.color()));
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&f.title).font(theme::semibold(15.0)).color(pal.text));
                            ui::help_button(ui, f.help);
                        });
                        ui.label(RichText::new(&f.detail).color(pal.text2));
                    });
                });
            });
            ui.add_space(6.0);
        }
    }

    if !r.drains.is_empty() {
        ui::section(ui, "Battery used per hour asleep");
        ui::card(ui, |ui| {
            let groups = r
                .drains
                .iter()
                .map(|d| charts::BarGroup {
                    label: d.from.format("%-d %b").to_string(),
                    segments: vec![(d.per_hour, if d.per_hour > 1.5 { charts::color(3) } else { charts::color(2) })],
                    highlight: false,
                    tip: format!(
                        "{}\n{:.1} h asleep{}\n{:.1}% used, {:.1}% an hour",
                        d.from.format("%-d %b, %H:%M"),
                        d.hours,
                        if d.standby { " (Modern Standby)" } else { "" },
                        d.percent,
                        d.per_hour
                    ),
                })
                .collect();
            charts::bar_chart(
                ui,
                charts::BarChart {
                    id: "drain",
                    groups,
                    legend: Vec::new(),
                    unit: "%",
                    height: (ui.available_width() * 0.16).clamp(140.0, 240.0),
                    reference: Some((1.5, "healthy limit")),
                },
            );
            ui::caption(ui, "Each bar is one sleep on battery of half an hour or more.");
        });
    }

    if !r.wakes.is_empty() {
        ui::section(ui, "What woke the PC");
        let mut day = String::new();
        for w in r.wakes.iter().take(30) {
            let this = w.woke.map(|t| t.format("%A, %-d %B").to_string()).unwrap_or_default();
            if this != day {
                ui.add_space(4.0);
                ui::caption(ui, &this);
                day = this;
            }
            let (glyph, what) = match w.kind {
                WakeKind::Button => (icon::POWER, "You: power button or lid"),
                WakeKind::Device => (icon::MOUSE, "A device"),
                WakeKind::Timer => (icon::ALARM, "A timer"),
                WakeKind::Unknown => (icon::QUESTION, "Not recorded"),
            };
            let slept = match (w.slept, w.woke) {
                (Some(a), Some(b)) if b > a => {
                    let mins = (b - a).num_minutes();
                    if mins >= 60 {
                        format!("after {:.1} h asleep", mins as f64 / 60.0)
                    } else {
                        format!("after {mins} min asleep")
                    }
                }
                _ => String::new(),
            };
            let source = match w.kind {
                WakeKind::Button => "",
                _ => w.timer.as_deref().unwrap_or(&w.source),
            };
            let sub = [source, slept.as_str()]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" · ");
            let time = w.woke.map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
            ui::settings_row(ui, glyph, &format!("{time}  {what}"), &sub, |_| {});
            ui.add_space(3.0);
        }
    }

    if !r.wake_devices.is_empty() || r.timers.as_ref().is_some_and(|t| !t.is_empty()) {
        ui::section(ui, "Allowed to wake this PC");
        ui::card(ui, |ui| {
            for d in &r.wake_devices {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::PLUG).color(pal.text2));
                    ui.label(RichText::new(d).color(pal.text));
                });
            }
            for t in r.timers.iter().flatten() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::ALARM).color(pal.text2));
                    ui.label(RichText::new(t.task.as_deref().unwrap_or(&t.owner)).color(pal.text));
                    ui.label(RichText::new(format!("timer set by {}", t.owner)).small().color(pal.text3));
                });
            }
            ui::caption(
                ui,
                "Devices can be stopped from waking the PC in Device Manager, Power Management tab. Timers come from scheduled tasks.",
            );
        });
    }
    for note in &r.notes {
        ui::caption(ui, note);
    }
}
