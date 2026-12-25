//! The Diagnose page: crashes and starts, from what Windows records.

use eframe::egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::boot::{BootReport, top_slow, usual_ms, verdict};
use pctools_core::crashes::{Confidence, CrashReport, Kind, bugcheck, worst_apps};

use pctools_core::crashes::Confidence as Sure;
use pctools_core::drivers::Driver;
use pctools_core::guide::{self, Go, Measured, Problem, UpdateFailure, WifiReading};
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
    Privacy,
}

#[derive(Default)]
pub struct DiagnosePage {
    tab: Tab,
    crashes: Job<CrashReport>,
    boot: Job<BootReport>,
    sleep: Job<pctools_core::sleep::SleepReport>,
    problem: Option<Problem>,
    autostart: crate::autostart_view::AutostartView,
    privacy: crate::privacy_view::PrivacyView,
    latency: crate::latency_view::LatencyView,
    update_failures: Job<Result<Vec<UpdateFailure>, String>>,
    /// For the stutter and sound guides.
    drivers: Job<Result<Vec<Driver>, String>>,
    wifi: Job<Result<WifiReading, String>>,
    /// The old program to look at, and what its file says.
    program: String,
    pub(crate) old_program: Job<Result<guide::ProgramReading, String>>,
}

impl DiagnosePage {
    pub fn busy(&self) -> bool {
        self.reading() || self.latency.busy()
    }

    /// Reading what Windows recorded, which "Check again" repeats.
    fn reading(&self) -> bool {
        self.crashes.is_running()
            || self.boot.is_running()
            || self.sleep.is_running()
            || self.update_failures.is_running()
            || self.drivers.is_running()
            || self.wifi.is_running()
            || self.old_program.is_running()
    }

    /// Opens a tab, for Ctrl+K and links from other pages.
    pub fn show_tab(&mut self, tab: Tab) {
        self.tab = tab;
    }

    /// Opens Start here with a problem chosen and its answer in view, for
    /// Ctrl+K.
    pub fn show_problem(&mut self, ctx: &eframe::egui::Context, problem: Problem) {
        self.tab = Tab::Start;
        self.problem = Some(problem);
        ui::reveal(ctx, ANSWER);
    }

    /// Notes when a measurement ends, whichever page is open.
    pub fn poll_measurement(&mut self) {
        self.latency.poll();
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

/// The states of the newer guided checks, for pictures of Start here.
#[cfg(test)]
#[derive(Clone, Copy)]
pub enum GuideShot {
    NotChosen,
    NotMeasured,
    Measuring,
    Findings,
    Clean,
    NoWifi,
    NoLocation,
    LogOff,
    Error,
}

#[cfg(test)]
impl GuideShot {
    pub fn slug(self) -> &'static str {
        match self {
            GuideShot::NotChosen => "not-chosen",
            GuideShot::NotMeasured => "not-measured",
            GuideShot::Measuring => "measuring",
            GuideShot::Findings => "findings",
            GuideShot::Clean => "clean",
            GuideShot::NoWifi => "no-wifi",
            GuideShot::NoLocation => "no-location",
            GuideShot::LogOff => "log-off",
            GuideShot::Error => "error",
        }
    }
}

#[cfg(test)]
impl DiagnosePage {
    pub fn show_guide_shot(&mut self, ctx: &eframe::egui::Context, problem: Problem, shot: GuideShot) {
        use crate::latency_view::{LatencyView, Shot};
        self.tab = Tab::Start;
        self.problem = Some(problem);
        ui::reveal(ctx, ANSWER);
        self.drivers = Job::Done(Ok(demo::drivers()));
        self.latency = LatencyView::default();
        let mut wifi = demo::diagnose::wifi_drops();
        match shot {
            GuideShot::NotChosen => self.problem = None,
            GuideShot::NotMeasured => {}
            GuideShot::Measuring => self.latency = LatencyView::shot(Shot::Measuring),
            GuideShot::Findings => self.latency = LatencyView::shot(Shot::Findings),
            GuideShot::Clean => {
                self.latency = LatencyView::shot(Shot::Clean);
                // A strong 5 GHz connection on a quiet channel, plugged in.
                if let Some(c) = wifi.status.as_mut().and_then(|s| s.connection.as_mut()) {
                    c.rssi_dbm = -49;
                    c.band = Some(pctools_core::net::wifi::Band::Ghz5);
                    c.channel = Some(36);
                }
                wifi.power_saving_dc = Some(0);
                wifi.disconnects = Some(Vec::new());
            }
            GuideShot::NoWifi => {
                wifi = WifiReading {
                    connected_by: Some(pctools_core::net::AdapterKind::Ethernet),
                    days: 7,
                    ..Default::default()
                }
            }
            GuideShot::NoLocation => {
                // Windows 11 with location access off for apps.
                if let Some(s) = wifi.status.as_mut() {
                    s.connection = None;
                    s.networks.clear();
                    s.location_blocked = true;
                }
            }
            GuideShot::LogOff => {
                wifi.disconnects = None;
                wifi.log_oldest = None;
                wifi.notes = vec!["Windows' Wi-Fi log is turned off, so disconnects couldn't be counted.".into()];
            }
            GuideShot::Error => self.latency = LatencyView::shot(Shot::Error),
        }
        self.wifi = Job::Done(match shot {
            GuideShot::Error => Err("the Wi-Fi check is only on Windows".into()),
            _ => Ok(wifi),
        });
    }
}

pub fn page(d: &mut DiagnosePage, ui: &mut Ui, is_admin: bool, health: Option<&HealthReport>) -> Option<Go> {
    d.crashes.poll();
    d.boot.poll();
    d.sleep.poll();
    d.update_failures.poll();
    d.drivers.poll();
    d.wifi.poll();
    d.old_program.poll();
    d.latency.poll();
    if d.problem.is_some_and(Problem::measures) && matches!(d.drivers, Job::Idle) {
        d.drivers = Job::spawn(ui.ctx(), || {
            if demo::enabled() {
                Ok(demo::drivers())
            } else {
                pctools_win::drivers::list()
            }
        });
    }
    if d.problem == Some(Problem::WifiDrops) && matches!(d.wifi, Job::Idle) {
        d.wifi = Job::spawn(ui.ctx(), || {
            if demo::enabled() {
                Ok(demo::diagnose::wifi_drops())
            } else {
                pctools_win::wifi_drops(7)
            }
        });
    }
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
            (Tab::Privacy, "Privacy"),
        ],
    );
    if !is_admin && !demo::enabled() && !matches!(d.tab, Tab::Autostart | Tab::Latency | Tab::Privacy) {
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
        Tab::Start => Some("The checks read what Windows recorded when this page opened."),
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
                |ui| again = ui::button_enabled(ui, !reading, "Check again").clicked(),
            );
        });
        ui.add_space(8.0);
        if again {
            d.crashes = Job::Idle;
            d.boot = Job::Idle;
            d.sleep = Job::Idle;
            d.update_failures = Job::Idle;
            d.drivers = Job::Idle;
            d.wifi = Job::Idle;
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
        Tab::Privacy => crate::privacy_view::view(&mut d.privacy, ui),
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
        Some(Go::Stutter) => {
            d.tab = Tab::Latency;
            None
        }
        other => other,
    }
}

/// The reveal key of Start here's answer.
const ANSWER: &str = "diagnose/answer";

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
    for problem in Problem::ALL {
        if ui::choice_row(ui, problem.title(), problem.what(), d.problem == Some(problem)).clicked() {
            if d.problem != Some(problem) {
                ui::reveal(ui.ctx(), ANSWER);
            }
            d.problem = Some(problem);
        }
    }
    ui.add_space(6.0);
    let problem = d.problem?;
    // The answer's heading comes to the top once a problem is picked.
    ui::revealed(ui, &[ANSWER], |ui| ui::section(ui, &format!("{}: what was found", problem.title())));
    if problem.measures() {
        measurement_card(d, ui);
        ui.add_space(8.0);
    }
    if problem == Problem::OldProgram {
        return old_program(d, ui);
    }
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
        Problem::Stutter | Problem::Sound => d.drivers.done().map(|drivers| {
            let measured = match d.latency.result() {
                _ if d.latency.busy() => Measured::Running,
                Some((Ok(r), _)) => Measured::Done(r),
                Some((Err(e), _)) => Measured::Failed(e),
                None => Measured::NotYet,
            };
            if problem == Problem::Stutter {
                guide::stutter(measured, health, drivers)
            } else {
                guide::sound(measured, health, drivers)
            }
        }),
        // Answered above: it reads a file, not this PC's health.
        Problem::OldProgram => None,
        Problem::WifiDrops => match d.wifi.done() {
            Some(Ok(r)) => Some(guide::wifi_drops(r)),
            Some(Err(e)) => {
                ui::info_bar(ui, Level::Bad, "Wi-Fi couldn't be checked", e);
                return None;
            }
            None => None,
        },
    };
    let Some(steps) = steps else {
        ui::loading_card(ui, "Checking…");
        return None;
    };
    show_steps(ui, &steps)
}

/// Which program doesn't start, and what its file says it needs.
fn old_program(d: &mut DiagnosePage, ui: &mut Ui) -> Option<Go> {
    ui::secondary(
        ui,
        "Give the .exe that doesn't start. In File Explorer, right-click it and choose Copy as path. PC Tools reads the file and never runs it.",
    );
    ui.add_space(4.0);
    let running = d.old_program.is_running();
    let mut check = false;
    ui.horizontal(|ui| {
        let edit = ui.add(
            eframe::egui::TextEdit::singleline(&mut d.program)
                .hint_text(r"C:\Games\Old Game\game.exe")
                .align(eframe::egui::Align2::LEFT_CENTER)
                .desired_width(420.0),
        );
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter));
        check = ui::primary_enabled(ui, !running && !d.program.trim().is_empty(), "Check").clicked() || enter;
    });
    if check && !running && !d.program.trim().is_empty() {
        let path = d.program.clone();
        d.old_program = Job::spawn(ui.ctx(), move || {
            if demo::enabled() {
                Ok(demo::diagnose::old_program())
            } else {
                pctools_win::program::read(&path)
            }
        });
    }
    ui.add_space(8.0);
    if d.old_program.is_running() {
        ui::loading_card(ui, "Reading the file…");
    }
    match d.old_program.done() {
        Some(Ok(r)) => show_steps(ui, &guide::old_program(r)),
        Some(Err(e)) => {
            ui::info_bar(ui, Level::Caution, "", e);
            None
        }
        None => None,
    }
}

/// A guide's answer: a card per step, with the button to where it is fixed.
fn show_steps(ui: &mut Ui, steps: &[guide::Step]) -> Option<Go> {
    let pal = p();
    let mut go = None;
    for (i, s) in steps.iter().enumerate() {
        let level = crate::sleeptab::level(s.severity);
        ui.push_id(("step", i), |ui| {
            ui::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(level.icon()).size(20.0).color(level.color()));
                    ui::beside_controls(
                        ui,
                        |ui| {
                            // Wrapped, so a long title keeps its badge beside it.
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&s.title).font(theme::semibold(15.0)).color(pal.text));
                                if let Some(sure) = &s.confidence {
                                    let (label, color) = match sure {
                                        Sure::High => ("Likely", pal.bad),
                                        Sure::Medium => ("Possible", pal.caution),
                                        Sure::Low => ("A lead", pal.text3),
                                    };
                                    ui::badge(ui, label, color);
                                }
                                ui::help_button(ui, s.help());
                            });
                            ui.label(RichText::new(&s.detail).color(pal.text2));
                        },
                        |ui| {
                            if let Some(target) = s.go
                                && ui::button(ui, target.label()).clicked()
                            {
                                go = Some(target);
                            }
                        },
                    );
                });
            });
        });
        ui.add_space(6.0);
    }
    go
}

/// The stutter measurement the stutter and sound guides build on: the
/// offer to measure, the run while it goes, or how old the last one is.
fn measurement_card(d: &mut DiagnosePage, ui: &mut Ui) {
    if d.latency.busy() {
        crate::latency_view::measuring(&mut d.latency, ui);
        return;
    }
    let mut start = false;
    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            let (text, button) = match d.latency.result() {
                Some((Ok(r), age)) => {
                    let length = if r.stopped {
                        format!("{:.1} of {} seconds, stopped early", r.measured_ms as f64 / 1000.0, r.planned_secs)
                    } else {
                        format!("{} seconds", r.planned_secs)
                    };
                    (
                        format!("These findings use the measurement made {}, over {length}.", ago(age)),
                        "Measure again".to_string(),
                    )
                }
                Some((Err(_), _)) => (
                    "The measurement didn't run. The first card below says why.".to_string(),
                    "Try again".to_string(),
                ),
                None => (
                    "Measure while it happens: start, then play what stutters or crackles until it finishes. Until then, the findings below come from what PC Tools already knows.".to_string(),
                    format!("Measure for {} seconds", pctools_core::latency::DEFAULT_SECS),
                ),
            };
            ui::beside_controls(
                ui,
                |ui| ui.label(RichText::new(text).color(p().text2)),
                |ui| start = ui::button(ui, &button).clicked(),
            );
        });
    });
    if start {
        d.latency.start(ui.ctx());
    }
}

/// "just now", "4 minutes ago", "2 hours ago".
fn ago(age: std::time::Duration) -> String {
    match age.as_secs() {
        s if s < 60 => "just now".into(),
        s if s < 3600 => format!("{} ago", pctools_core::format::count(s / 60, "minute")),
        s => format!("{} ago", pctools_core::format::count(s / 3600, "hour")),
    }
}

fn kind_level(kind: Kind) -> Level {
    match kind {
        Kind::BlueScreen => Level::Bad,
        Kind::Unexpected => Level::Caution,
        Kind::Frozen => Level::Caution,
        Kind::Hardware => Level::Caution,
        Kind::AppCrash => Level::Neutral,
        Kind::AppHang => Level::Neutral,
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
            ("Blue screens", count(Kind::BlueScreen), Level::Bad),
            ("Sudden restarts", count(Kind::Unexpected) + count(Kind::Frozen), Level::Caution),
            ("Hardware errors", count(Kind::Hardware), Level::Caution),
            ("App crashes", r.crashes.len() - system.len(), Level::Neutral),
        ];
        for (col, (label, n, level)) in cols.iter_mut().zip(tiles) {
            let level = if n == 0 { Level::Good } else { level };
            ui::stat_tile(col, label, &n.to_string(), &format!("last {} days", r.days), level);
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
            let level = kind_level(c.kind);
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
            ui::settings_row(ui, &title, &sub, |ui| {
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
            ui::settings_row(ui, app, &sub.join(" · "), |_| {});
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
    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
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
            ui::settings_row(ui, name, &sub, |_| {});
        }
        ui.add_space(6.0);
        if ui::button(ui, "Open startup apps")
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
