//! The Diagnose page: crashes and starts, from what Windows records.

use eframe::egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::boot::{BootReport, top_slow, usual_ms, verdict};
use pctools_core::crashes::{Confidence, CrashReport, Kind, bugcheck, worst_apps};

use pctools_core::guide::{self, Go, Problem, UpdateFailure};
use pctools_core::health::HealthReport;

use crate::charts;
use crate::demo;
use crate::job::Job;
use crate::theme::{self, p};
use crate::ui::{self, Level};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Start,
    Crashes,
    Boot,
    Sleep,
    Latency,
    Autostart,
}

#[derive(Default)]
pub struct DiagnosePage {
    tab: Tab,
    crashes: Job<CrashReport>,
    boot: Job<BootReport>,
    sleep: Job<pctools_core::sleep::SleepReport>,
    problem: Option<Problem>,
    autostart: crate::autostart_view::AutostartView,
    latency: crate::latency_view::LatencyView,
    update_failures: Job<Result<Vec<UpdateFailure>, String>>,
}

impl DiagnosePage {
    pub fn busy(&self) -> bool {
        self.reading() || self.latency.busy()
    }

    /// Reading what Windows recorded, which "Check again" repeats.
    fn reading(&self) -> bool {
        self.crashes.is_running() || self.boot.is_running() || self.sleep.is_running() || self.update_failures.is_running()
    }

    /// Opens a tab, for Ctrl+K and links from other pages.
    pub fn show_tab(&mut self, tab: Tab) {
        self.tab = tab;
    }
}

/// Draws the page; returns where a guided step asked to go.
impl DiagnosePage {
    /// For pictures of the stutter and crackle check in each state.
    #[cfg(test)]
    pub fn show_latency_shot(&mut self, shot: crate::latency_view::Shot) {
        self.tab = Tab::Latency;
        self.latency = crate::latency_view::LatencyView::shot(shot);
    }
}

pub fn page(d: &mut DiagnosePage, ui: &mut Ui, is_admin: bool, health: Option<&HealthReport>) -> Option<Go> {
    d.crashes.poll();
    d.boot.poll();
    d.sleep.poll();
    d.update_failures.poll();
    let wants_sleep = d.tab == Tab::Sleep || d.problem == Some(Problem::BatteryDrain);
    if d.problem == Some(Problem::FailingUpdates) && matches!(d.update_failures, Job::Idle) {
        d.update_failures = Job::spawn(ui.ctx(), || {
            if demo::enabled() {
                Ok(demo::diagnose::update_failures())
            } else {
                pctools_win::updates::failures(30)
            }
        });
    }
    if wants_sleep && matches!(d.sleep, Job::Idle) {
        d.sleep = Job::spawn(ui.ctx(), || {
            if demo::enabled() {
                demo::diagnose::sleep()
            } else {
                pctools_win::sleep::report(14)
            }
        });
    }
    if matches!(d.crashes, Job::Idle) {
        d.crashes = Job::spawn(ui.ctx(), || {
            if demo::enabled() {
                demo::diagnose::crashes()
            } else {
                pctools_win::crashes::report(30)
            }
        });
    }
    if matches!(d.boot, Job::Idle) {
        d.boot = Job::spawn(ui.ctx(), || {
            if demo::enabled() {
                demo::diagnose::boot()
            } else {
                pctools_win::boot::report(12)
            }
        });
    }
    ui::page_header(
        ui,
        "Diagnose",
        "Why this PC crashed, froze, started slowly, drained its battery or stutters, from what Windows records and what PC Tools measures. Read only.",
    );
    ui::tabs(
        ui,
        &mut d.tab,
        &[
            (Tab::Start, "Start here"),
            (Tab::Crashes, "Crashes"),
            (Tab::Boot, "Startup"),
            (Tab::Sleep, "Sleep and battery"),
            (Tab::Latency, "Stutter"),
            (Tab::Autostart, "What starts by itself"),
        ],
    );
    if !is_admin && !demo::enabled() && !matches!(d.tab, Tab::Autostart | Tab::Latency) {
        ui::info_bar(
            ui,
            Level::Info,
            "",
            "Crash dumps and boot measurements need administrator rights. Restart as admin to see everything.",
        );
        ui.add_space(12.0);
    }
    // Where the tab's facts come from, and reading them again.
    let source = match d.tab {
        Tab::Crashes => Some("From Windows' event logs and crash dumps."),
        Tab::Boot => Some("From Windows' own measurements of each start."),
        Tab::Sleep => Some("From Windows' battery report and wake history."),
        _ => None,
    };
    if let Some(source) = source {
        let reading = d.reading();
        let mut again = false;
        ui.horizontal(|ui| {
            ui::beside_controls(
                ui,
                |ui| ui::secondary(ui, source),
                |ui| again = ui::button_enabled(ui, !reading, icon::ARROWS_CLOCKWISE, "Check again").clicked(),
            );
        });
        ui.add_space(8.0);
        if again {
            d.crashes = Job::Idle;
            d.boot = Job::Idle;
            d.sleep = Job::Idle;
            d.update_failures = Job::Idle;
        }
    }
    let mut go = None;
    match d.tab {
        Tab::Start => go = start_tab(d, ui, health),
        Tab::Crashes => match d.crashes.done() {
            Some(r) => crashes_tab(ui, r),
            None => ui::loading_card(ui, "Reading the event logs and crash dumps…"),
        },
        Tab::Boot => match d.boot.done() {
            Some(r) => go = boot_tab(ui, r),
            None => ui::loading_card(ui, "Reading Windows' boot measurements…"),
        },
        Tab::Autostart => {
            if crate::autostart_view::view(&mut d.autostart, ui, is_admin) {
                go = Some(Go::StartupApps);
            }
        }
        Tab::Latency => crate::latency_view::view(&mut d.latency, ui, is_admin),
        Tab::Sleep => match d.sleep.done() {
            Some(r) => crate::sleeptab::tab(ui, r),
            None => ui::loading_card(ui, "Reading the battery report and wake history…"),
        },
    }
    ui.add_space(12.0);
    // Steps that point at another tab of this page are handled here.
    match go {
        Some(Go::Crashes) => {
            d.tab = Tab::Crashes;
            None
        }
        Some(Go::Boot) => {
            d.tab = Tab::Boot;
            None
        }
        Some(Go::Sleep) => {
            d.tab = Tab::Sleep;
            None
        }
        other => other,
    }
}

fn problem_glyph(p: Problem) -> &'static str {
    match p {
        Problem::SlowStart => icon::ROCKET_LAUNCH,
        Problem::Crashes => icon::WARNING_OCTAGON,
        Problem::BatteryDrain => icon::BATTERY_WARNING,
        Problem::FailingUpdates => icon::ARROWS_CLOCKWISE,
    }
}

/// Start from the problem: pick one, get what was found in order, each
/// with where to fix it.
fn start_tab(d: &mut DiagnosePage, ui: &mut Ui, health: Option<&HealthReport>) -> Option<Go> {
    let pal = p();
    ui.label(RichText::new("What's wrong?").font(theme::semibold(18.0)).color(pal.text));
    ui::caption(
        ui,
        "Pick the problem. PC Tools checks what usually causes it and lists what it finds, worst first.",
    );
    ui.add_space(8.0);
    for (i, row) in Problem::ALL.chunks(2).enumerate() {
        // Both cards of a row take the taller one's height, kept from the
        // frame before.
        let key = ui.make_persistent_id(("problem-row", i));
        let height = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0);
        let mut tallest = 0.0f32;
        ui.columns(2, |cols| {
            for (col, &problem) in cols.iter_mut().zip(row) {
                let chosen = d.problem == Some(problem);
                let (r, natural) = ui::choice_card(col, problem_glyph(problem), problem.title(), problem.what(), chosen, height);
                tallest = tallest.max(natural);
                if r.clicked() {
                    d.problem = Some(problem);
                }
            }
        });
        if (tallest - height).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(key, tallest));
            ui.ctx().request_discard("problem cards");
        }
        ui.add_space(6.0);
    }
    let problem = d.problem?;
    ui::section(ui, &format!("{}: what was found", problem.title()));
    let Some(health) = health else {
        ui::loading_card(ui, "Running the health check first…");
        return None;
    };
    let steps = match problem {
        Problem::SlowStart => d.boot.done().map(|b| guide::slow_start(b, health)),
        Problem::Crashes => d.crashes.done().map(|c| guide::crashes(c, health)),
        Problem::BatteryDrain => d.sleep.done().map(guide::battery),
        Problem::FailingUpdates => match d.update_failures.done() {
            Some(Ok(f)) => Some(guide::updates(f, health)),
            Some(Err(e)) => {
                ui::info_bar(ui, Level::Caution, "The update history couldn't be read", e);
                Some(guide::updates(&[], health))
            }
            None => None,
        },
    };
    let Some(steps) = steps else {
        ui::loading_card(ui, "Checking…");
        return None;
    };
    let mut go = None;
    for (i, s) in steps.iter().enumerate() {
        let level = crate::sleeptab::level(s.severity);
        ui.push_id(("step", i), |ui| {
            ui::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(level.icon()).size(20.0).color(level.color()));
                    ui.vertical(|ui| {
                        ui.set_max_width((ui.available_width() - 190.0).max(240.0));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&s.title).font(theme::semibold(15.0)).color(pal.text));
                            ui::help_button(ui, s.help());
                        });
                        ui.label(RichText::new(&s.detail).color(pal.text2));
                    });
                    if let Some(target) = s.go {
                        ui.with_layout(eframe::egui::Layout::right_to_left(eframe::egui::Align::Center), |ui| {
                            if ui::button(ui, icon::ARROW_RIGHT, target.label()).clicked() {
                                go = Some(target);
                            }
                        });
                    }
                });
            });
        });
        ui.add_space(6.0);
    }
    go
}

fn kind_style(kind: Kind) -> (&'static str, Level) {
    match kind {
        Kind::BlueScreen => (icon::WARNING_OCTAGON, Level::Bad),
        Kind::Unexpected => (icon::POWER, Level::Caution),
        Kind::Frozen => (icon::SNOWFLAKE, Level::Caution),
        Kind::Hardware => (icon::CPU, Level::Caution),
        Kind::AppCrash => (icon::APP_WINDOW, Level::Neutral),
        Kind::AppHang => (icon::HOURGLASS_MEDIUM, Level::Neutral),
    }
}

fn crashes_tab(ui: &mut Ui, r: &CrashReport) {
    let pal = p();
    let system: Vec<_> = r
        .crashes
        .iter()
        .filter(|c| !matches!(c.kind, Kind::AppCrash | Kind::AppHang))
        .collect();
    let count = |k: Kind| system.iter().filter(|c| c.kind == k).count();

    // The headline: what happened, at a glance.
    ui.columns(4, |cols| {
        let tiles = [
            (icon::WARNING_OCTAGON, "Blue screens", count(Kind::BlueScreen), Level::Bad),
            (
                icon::POWER,
                "Sudden restarts",
                count(Kind::Unexpected) + count(Kind::Frozen),
                Level::Caution,
            ),
            (icon::CPU, "Hardware errors", count(Kind::Hardware), Level::Caution),
            (icon::APP_WINDOW, "App crashes", r.crashes.len() - system.len(), Level::Neutral),
        ];
        for (col, (glyph, label, n, level)) in cols.iter_mut().zip(tiles) {
            let level = if n == 0 { Level::Good } else { level };
            ui::stat_tile(col, glyph, label, &n.to_string(), &format!("last {} days", r.days), level);
        }
    });
    ui.add_space(12.0);
    if let Some(s) = r.stability {
        ui::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Windows' stability index").color(pal.text2));
                ui.label(RichText::new(format!("{s:.1}")).font(theme::semibold(16.0)).color(pal.text));
                ui.label(RichText::new("of 10").color(pal.text3));
                let color = if s >= 8.0 {
                    pal.good
                } else if s >= 5.0 {
                    pal.caution
                } else {
                    pal.bad
                };
                ui::meter(ui, (s / 10.0) as f32, ui.available_width(), color);
            });
        });
        ui.add_space(12.0);
    }

    if system.is_empty() && r.crashes.is_empty() {
        ui::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::CHECK_CIRCLE).size(26.0).color(pal.good));
                ui.vertical(|ui| {
                    ui.label(RichText::new("No crashes").font(theme::semibold(16.0)).color(pal.text));
                    ui::caption(
                        ui,
                        &format!("Nothing crashed, froze or restarted unexpectedly in the last {} days.", r.days),
                    );
                });
            });
        });
    }

    if !r.leads.is_empty() {
        ui::section(ui, "What it points at");
        for l in &r.leads {
            let (label, color) = match l.confidence {
                Confidence::High => ("Likely", pal.bad),
                Confidence::Medium => ("Possible", pal.caution),
                Confidence::Low => ("A lead", pal.text3),
            };
            ui::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::LIGHTBULB).size(20.0).color(color));
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&l.title).font(theme::semibold(15.0)).color(pal.text));
                            ui::badge(ui, label, color);
                            ui::help_button(ui, l.help());
                        });
                        ui.label(RichText::new(&l.detail).color(pal.text2));
                    });
                });
            });
            ui.add_space(6.0);
        }
        ui::caption(
            ui,
            "A crash shows where things went wrong, which is usually but not always where they were made wrong.",
        );
    }

    if !system.is_empty() {
        ui::section(ui, "Timeline");
        let mut day = String::new();
        for c in system.iter().take(40) {
            let this = c.time.map(|t| pctools_core::format::day_heading(&t)).unwrap_or_default();
            if this != day {
                ui.add_space(4.0);
                ui.label(RichText::new(&this).small().color(pal.text3));
                day = this;
            }
            let (glyph, level) = kind_style(c.kind);
            let mut title = c.kind.label().to_string();
            if let Some(code) = c.code {
                let name = bugcheck(code).0;
                title = format!("{title}: {}", if name.is_empty() { format!("{code:#x}") } else { name.to_string() });
            }
            if !c.subject.is_empty() {
                title = format!("{title} ({})", c.subject);
            }
            let mut sub = c.time.map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
            if let Some(m) = &c.module {
                sub.push_str(&format!(" · points at {m}"));
            }
            if !c.detail.is_empty() {
                sub.push_str(&format!(" · {}", c.detail));
            }
            ui::settings_row(ui, glyph, &title, &sub, |ui| {
                ui.label(RichText::new(level.icon()).color(level.color()));
            });
        }
    }

    let apps = worst_apps(&r.crashes);
    if !apps.is_empty() {
        ui::section(ui, "Apps that crashed or stopped responding");
        for (app, crashed, hung, module) in apps.iter().take(8) {
            let mut sub = Vec::new();
            if *crashed > 0 {
                sub.push(format!("crashed {}", pctools_core::format::count(u64::from(*crashed), "time")));
            }
            if *hung > 0 {
                sub.push(format!(
                    "stopped responding {}",
                    pctools_core::format::count(u64::from(*hung), "time")
                ));
            }
            if let Some(m) = module {
                sub.push(format!("usually in {m}"));
            }
            ui::settings_row(ui, icon::APP_WINDOW, app, &sub.join(" · "), |_| {});
        }
    }
    for n in &r.notes {
        ui.add_space(6.0);
        ui::caption(ui, n);
    }
}

/// The Startup tab; returns where its button asked to go.
fn boot_tab(ui: &mut Ui, r: &BootReport) -> Option<Go> {
    let mut go = None;
    let pal = p();
    ui::hero_card(ui, pal.accent, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::ROCKET_LAUNCH).size(26.0).color(pal.accent_text));
            ui.vertical(|ui| {
                ui.label(RichText::new(verdict(r)).font(theme::semibold(15.0)).color(pal.text));
                let slower = r.boots.iter().filter(|b| b.degraded).count();
                if slower > 0 {
                    ui::caption(
                        ui,
                        &format!("Windows marked {} of the last {} as slower than usual.", slower, r.boots.len()),
                    );
                }
            });
        });
    });
    ui.add_space(12.0);

    if !r.boots.is_empty() {
        ui::section(ui, "Each start, oldest to newest");
        ui::card(ui, |ui| {
            let boots: Vec<_> = r.boots.iter().rev().collect();
            let secs = |ms: u64| ms as f64 / 1000.0;
            let groups = boots
                .iter()
                .map(|b| {
                    let when = b.time.map(|t| pctools_core::format::date_time(&t)).unwrap_or_default();
                    charts::BarGroup {
                        label: b.time.map(|t| t.format("%-d %b").to_string()).unwrap_or_default(),
                        segments: vec![(secs(b.main_path_ms), charts::color(0)), (secs(b.post_boot_ms), charts::color(1))],
                        highlight: b.degraded,
                        tip: format!(
                            "{when}\nDesktop after {:.1} s\nUsable after {:.1} s{}",
                            secs(b.main_path_ms),
                            secs(b.total_ms),
                            if b.degraded { "\nWindows marked this start as slow" } else { "" }
                        ),
                    }
                })
                .collect();
            let height = (ui.available_width() * 0.2).clamp(160.0, 280.0);
            charts::bar_chart(
                ui,
                charts::BarChart {
                    id: "boots",
                    groups,
                    legend: vec![("To the desktop", charts::color(0)), ("Until usable", charts::color(1))],
                    unit: "s",
                    height,
                    // The same "usually" the verdict above gives.
                    reference: usual_ms(r).map(|ms| (secs(ms), "usual")),
                },
            );
            ui::caption(ui, "Seconds from power on. A dot marks a start Windows itself called slow.");
        });
    }

    let top = top_slow(r);
    if !top.is_empty() {
        ui::section(ui, "What slowed starts down");
        for (kind, name, times, extra) in top.iter().take(10) {
            let glyph = match kind.label() {
                "App" => icon::APP_WINDOW,
                "Driver" => icon::CPU,
                "Service" => icon::GEAR_SIX,
                "Device" => icon::PLUG,
                _ => icon::WINDOWS_LOGO,
            };
            let sub = format!(
                "{} · {} · up to {:.1} s longer than usual",
                kind.label(),
                if *times == 1 {
                    "once".to_string()
                } else {
                    format!("{times} times")
                },
                *extra as f64 / 1000.0
            );
            ui::settings_row(ui, glyph, name, &sub, |_| {});
        }
        ui.add_space(6.0);
        if ui::button(ui, icon::ARROW_RIGHT, "Open startup apps")
            .on_hover_text("Switch them off on Tweaks")
            .clicked()
        {
            go = Some(Go::StartupApps);
        }
    }
    for n in &r.notes {
        ui.add_space(6.0);
        ui::caption(ui, n);
    }
    go
}
