//! Diagnose's stutter and crackle check: measures for a few seconds
//! whether something holds the processor up or slows it down, then says
//! what it saw. Read-only.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::latency::{self, DEFAULT_SECS, LatencyProgress, LatencyReport, SMALL_BLOCK_US};
use pctools_core::sleep::Severity;

use crate::charts;
use crate::demo;
use crate::job::Job;
use crate::sleeptab::level;
use crate::theme::{self, p};
use crate::ui::{self, Level};

#[derive(Default)]
pub struct LatencyView {
    job: Job<Result<LatencyReport, String>>,
    progress: Arc<LatencyProgress>,
    /// Pictures of the page show the state without admin rights too.
    #[cfg(test)]
    not_admin: bool,
}

impl LatencyView {
    pub fn busy(&self) -> bool {
        self.job.is_running()
    }

    fn start(&mut self, ctx: &egui::Context) {
        self.progress = Arc::new(LatencyProgress::default());
        let progress = Arc::clone(&self.progress);
        self.job = Job::spawn(ctx, move || {
            if demo::enabled() {
                demo::diagnose::measure_latency(&progress)
            } else {
                pctools_win::measure_latency(DEFAULT_SECS, &progress)
            }
        });
    }

    fn stop(&self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
    }
}

pub fn view(v: &mut LatencyView, ui: &mut Ui, is_admin: bool) {
    v.job.poll();
    ui::secondary(
        ui,
        "Sound that crackles and games or video that stutter usually mean something holds the processor up for a moment, most often a driver, or slows it down: heat, the power plan, the battery. This check measures both while you use the PC, and only reads.",
    );
    ui.add_space(8.0);
    match v.job.done() {
        None if v.job.is_running() => measuring(v, ui),
        None => not_started(v, ui, is_admin),
        Some(Err(e)) => {
            ui::info_bar(ui, Level::Bad, "The check couldn't measure", e);
            ui.add_space(8.0);
            if ui::button(ui, icon::ARROWS_CLOCKWISE, "Try again").clicked() {
                v.start(ui.ctx());
            }
        }
        Some(Ok(r)) => {
            let r = r.clone();
            if result(ui, &r) {
                v.start(ui.ctx());
            }
        }
    }
}

fn not_started(v: &mut LatencyView, ui: &mut Ui, is_admin: bool) {
    let mut start = false;
    ui::card(ui, |ui| {
        start = ui::primary_button(ui, icon::PULSE, &format!("Measure for {DEFAULT_SECS} seconds")).clicked();
        ui.add_space(8.0);
        ui.label(
            RichText::new("Start it, then play the sound, video or game that stutters until it finishes. You can stop it at any time.")
                .color(p().text),
        );
        ui.add_space(4.0);
        ui::caption(
            ui,
            "It notes how late a program that asks to be woken 1 ms later, again and again, really wakes, how much of each processor's time drivers take, and how fast the processor runs against its rated speed. It uses one processor lightly while it runs.",
        );
    });
    let not_admin = !is_admin && !demo::enabled();
    #[cfg(test)]
    let not_admin = not_admin || v.not_admin;
    if not_admin {
        ui.add_space(6.0);
        ui::caption(
            ui,
            "Nothing here needs administrator rights. Naming the driver behind a delay would need a trace inside Windows' kernel, which this check doesn't make, with or without them.",
        );
    }
    if start {
        v.start(ui.ctx());
    }
}

fn measuring(v: &mut LatencyView, ui: &mut Ui) {
    ui.ctx().request_repaint_after(crate::motion::TICK);
    let elapsed = v.progress.elapsed_ms.load(Ordering::Relaxed) as f64 / 1000.0;
    let total = f64::from(DEFAULT_SECS);
    let worst = v.progress.worst_us.load(Ordering::Relaxed);
    let seconds = v.progress.seconds();
    let mut stop = false;
    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui::working(
                ui,
                &format!(
                    "Measuring… {:.0} of {DEFAULT_SECS} s, {:.0} s left",
                    elapsed.min(total),
                    (total - elapsed).max(0.0)
                ),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                stop = ui::button(ui, icon::STOP, "Stop").clicked();
            });
        });
        ui.add_space(6.0);
        ui::meter(ui, (elapsed / total).clamp(0.0, 1.0) as f32, ui.available_width(), p().accent);
        ui.add_space(10.0);
        let drivers = seconds.iter().filter_map(|s| s.drivers).map(|d| d.total()).reduce(f64::max);
        let speed = seconds.iter().rev().find_map(|s| s.speed_percent);
        ui::fact_tiles(
            ui,
            &[
                (
                    icon::TIMER,
                    "Longest delay so far",
                    if worst > 0 { latency::ms(worst) } else { "–".into() },
                ),
                (
                    icon::CPU,
                    "Most time in drivers",
                    drivers.map(|d| format!("{d:.1}% of a processor")).unwrap_or_else(|| "–".into()),
                ),
                (
                    icon::GAUGE,
                    "Processor speed now",
                    speed.map(|s| format!("{s:.0}% of rated")).unwrap_or_else(|| "–".into()),
                ),
            ],
        );
        ui.add_space(6.0);
        ui::caption(ui, "Keep the sound or game that stutters running until it finishes.");
    });
    if stop {
        v.stop();
    }
}

/// The finished check; true when "Measure again" was pressed.
fn result(ui: &mut Ui, r: &LatencyReport) -> bool {
    let pal = p();
    let findings = r.findings();
    let worst = findings.iter().map(|f| f.severity).max().unwrap_or(Severity::Good);
    let tone = match worst {
        Severity::Good | Severity::Info => Level::Good,
        s => level(s),
    };
    let mut again = false;
    ui::hero_card(ui, tone.color(), |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tone.icon()).size(26.0).color(tone.color()));
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - 190.0).max(240.0));
                ui.label(RichText::new(r.verdict()).font(theme::semibold(16.0)).color(pal.text));
                let when = if r.stopped {
                    format!(
                        "Stopped early: these results cover {:.1} of {} seconds.",
                        r.measured_ms as f64 / 1000.0,
                        r.planned_secs
                    )
                } else {
                    format!("Measured for {} seconds.", r.planned_secs)
                };
                ui::caption(ui, &when);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                again = ui::button(ui, icon::ARROWS_CLOCKWISE, "Measure again").clicked();
            });
        });
    });
    ui.add_space(12.0);
    tiles(ui, r, &findings);
    ui.add_space(12.0);

    if !findings.is_empty() {
        ui::section(ui, "What it means");
        for (i, f) in findings.iter().enumerate() {
            let l = level(f.severity);
            ui.push_id(("latency-finding", i), |ui| {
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
            });
            ui.add_space(6.0);
        }
    }

    if let Some(l) = r.lateness.as_ref().filter(|l| !l.per_second_us.is_empty()) {
        ui::section(ui, "Longest delay in each second");
        ui::card(ui, |ui| {
            let groups = l
                .per_second_us
                .iter()
                .enumerate()
                .map(|(i, &us)| {
                    let shade = match latency::delay_severity(us) {
                        Severity::Good => charts::color(0),
                        s => level(s).color(),
                    };
                    let mut tip = format!("Second {}\nLongest delay {}", i + 1, latency::ms(us));
                    if let Some(d) = r.seconds.get(i).and_then(|s| s.drivers) {
                        tip.push_str(&format!("\nDrivers: {:.1}% of processor {}", d.total(), d.cpu.label()));
                    }
                    if let Some(s) = r.seconds.get(i).and_then(|s| s.speed_percent) {
                        tip.push_str(&format!("\nSpeed: {s:.0}% of rated"));
                    }
                    charts::BarGroup {
                        label: (i + 1).to_string(),
                        segments: vec![(f64::from(us) / 1000.0, shade)],
                        highlight: us > SMALL_BLOCK_US,
                        tip,
                    }
                })
                .collect();
            charts::bar_chart(
                ui,
                charts::BarChart {
                    id: "latency",
                    groups,
                    legend: Vec::new(),
                    unit: "ms",
                    height: (ui.available_width() * 0.16).clamp(140.0, 220.0),
                    reference: Some((f64::from(SMALL_BLOCK_US) / 1000.0, "low-latency sound block")),
                },
            );
            ui::caption(
                ui,
                "How late a program asking to be woken 1 ms later woke, at worst, in each second. Above the line, music software set to low latency can crackle; above 10 ms, any sound can.",
            );
        });
    }

    if r.virtual_machine.is_none() && r.seconds.iter().any(|s| s.speed_percent.is_some()) {
        ui::section(ui, "Processor speed");
        ui::card(ui, |ui| {
            let points = |f: fn(&latency::Second) -> Option<f64>| {
                r.seconds
                    .iter()
                    .enumerate()
                    .map(|(i, s)| ((i + 1) as f64, f(s)))
                    .collect::<Vec<_>>()
            };
            let mut series = vec![charts::Series {
                name: "Speed",
                color: charts::color(0),
                points: points(|s| s.speed_percent),
                fill: true,
            }];
            if r.lowest_limit().is_some_and(|(_, n, _)| n > 0) {
                series.push(charts::Series {
                    name: "Limit",
                    color: Level::Caution.color(),
                    points: points(|s| s.limit_percent),
                    fill: false,
                });
            }
            charts::line_chart(
                ui,
                charts::LineChart {
                    id: "latency-speed",
                    series,
                    bands: Vec::new(),
                    // Not "%": a boosting processor runs above 100% of its
                    // rated speed, and the chart caps plain percents there.
                    unit: "% of rated",
                    x_min_span: f64::from(r.planned_secs),
                    height: (ui.available_width() * 0.12).clamp(110.0, 180.0),
                    x_label: Some(Box::new(|x| format!("{x:.0} s"))),
                    zoom: false,
                },
            );
            ui::caption(
                ui,
                "Average over all processors, against their rated speed. Above 100% they are boosting; a limit below 100% holds them back.",
            );
        });
    }

    ui::section(ui, "Details");
    ui::card(ui, |ui| ui::facts(ui, "latency-facts", &r.facts()));
    for n in &r.notes {
        ui.add_space(6.0);
        ui::caption(ui, n);
    }
    again
}

fn tiles(ui: &mut Ui, r: &LatencyReport, findings: &[pctools_core::sleep::Finding]) {
    let dash = || "–".to_string();
    ui.columns(4, |cols| {
        let (value, detail, lvl) = match &r.lateness {
            Some(l) => (latency::ms(l.max_us), "the longest".to_string(), level(l.severity())),
            None => (dash(), "Not measured".into(), Level::Neutral),
        };
        ui::stat_tile(&mut cols[0], icon::TIMER, "Delay", &value, &detail, lvl);
        let (value, detail) = match r.busiest_drivers() {
            Some((_, d)) => (format!("{:.1}%", d.total()), format!("most on processor {}", d.cpu.label())),
            None => (dash(), "Not measured".into()),
        };
        ui::stat_tile(&mut cols[1], icon::CPU, "Drivers", &value, &detail, Level::Neutral);
        let real = r.virtual_machine.is_none();
        let (value, detail) = match r.speed().filter(|_| real) {
            Some((p, mhz)) => (
                format!("{p:.0}%"),
                mhz.map(|m| format!("of rated, {:.1} GHz", m / 1000.0))
                    .unwrap_or_else(|| "of rated".into()),
            ),
            None if !real => (dash(), "Not real in a VM".into()),
            None => (dash(), "Not measured".into()),
        };
        ui::stat_tile(&mut cols[2], icon::GAUGE, "Speed", &value, &detail, Level::Neutral);
        let (value, detail, lvl) = match r.lowest_limit().filter(|_| real) {
            Some((_, 0, _)) => ("None".to_string(), "full speed".to_string(), Level::Good),
            Some((lowest, n, read)) => (
                format!("{lowest:.0}%"),
                format!("{n} of {read} seconds"),
                // The same judgement as the finding's.
                findings
                    .iter()
                    .find(|f| f.help == "latency/speed-limit")
                    .map_or(Level::Info, |f| level(f.severity)),
            ),
            None if !real => (dash(), "Not real in a VM".into(), Level::Neutral),
            None => (dash(), "Not measured".into(), Level::Neutral),
        };
        ui::stat_tile(&mut cols[3], icon::THERMOMETER, "Limit", &value, &detail, lvl);
    });
}

/// The states of the check, for pictures of the page.
#[cfg(test)]
#[derive(Clone, Copy)]
pub enum Shot {
    Idle,
    NotAdmin,
    VirtualMachine,
    Measuring,
    Stopped,
    Clean,
    Findings,
    Error,
}

#[cfg(test)]
impl LatencyView {
    pub fn shot(shot: Shot) -> Self {
        let mut r = demo::diagnose::latency();
        let job = match shot {
            Shot::Idle => Job::Idle,
            Shot::NotAdmin => {
                return LatencyView {
                    not_admin: true,
                    ..Default::default()
                };
            }
            Shot::VirtualMachine => {
                // As a Hyper-V CI runner reads: no speed counters, a fixed plan.
                for s in &mut r.seconds {
                    s.speed_percent = None;
                    s.mhz = None;
                    s.limit_percent = None;
                }
                let samples: Vec<_> = (0..=15_000)
                    .map(|i| latency::Sample {
                        at_ms: i,
                        late_us: 380 + (i * 37) % 600,
                    })
                    .collect();
                r.lateness = latency::Lateness::from_samples(&samples, 15_004, 15);
                r.virtual_machine = Some("Hyper-V".into());
                r.power.plan = Some(latency::Plan::HighPerformance);
                r.power.min_state = Some(100);
                r.firmware_limits = Some(Default::default());
                Job::Done(Ok(r))
            }
            Shot::Measuring => {
                let v = LatencyView::default();
                v.progress.elapsed_ms.store(7000, Ordering::Relaxed);
                v.progress.worst_us.store(600, Ordering::Relaxed);
                if let Ok(mut s) = v.progress.seconds.lock() {
                    s.extend(r.seconds.iter().take(7));
                }
                // Holds the job open until the picture is taken.
                let (tx, rx) = std::sync::mpsc::channel::<Result<LatencyReport, String>>();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    drop(tx);
                });
                return LatencyView {
                    job: Job::Running {
                        rx,
                        started: std::time::Instant::now(),
                    },
                    ..v
                };
            }
            Shot::Stopped => {
                r.stopped = true;
                r.measured_ms = 6400;
                r.seconds.truncate(6);
                let samples: Vec<_> = (0..6400)
                    .map(|i| latency::Sample {
                        at_ms: i,
                        late_us: 140 + (i * 37) % 420,
                    })
                    .collect();
                r.lateness = latency::Lateness::from_samples(&samples, 6400, 15);
                r.firmware_limits = Some(Default::default());
                Job::Done(Ok(r))
            }
            Shot::Clean => {
                let first = r.seconds[0];
                r.seconds = vec![first; 15];
                let samples: Vec<_> = (0..=15_000)
                    .map(|i| latency::Sample {
                        at_ms: i,
                        late_us: 140 + (i * 37) % 420,
                    })
                    .collect();
                r.lateness = latency::Lateness::from_samples(&samples, 15_004, 15);
                r.firmware_limits = Some(Default::default());
                Job::Done(Ok(r))
            }
            Shot::Findings => Job::Done(Ok(r)),
            Shot::Error => Job::Done(Err(latency::nothing_measured(
                "Windows' high-resolution timer isn't available; it needs Windows 10 version 1803 or later",
                "Windows' performance counters couldn't be opened (error 0xc0000bb8)",
            ))),
        };
        LatencyView { job, ..Default::default() }
    }
}
