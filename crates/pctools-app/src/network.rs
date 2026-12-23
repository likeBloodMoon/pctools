//! The Network page: a verdict first, then the tools that explain it.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icon;

use pctools_core::action::{Action, ActionContext, ActionResult, Mode, Risk, Status};
use pctools_core::format::format_bytes;
use pctools_core::log::Logger;
use pctools_core::net::dns::{self, BenchRow};
use pctools_core::net::speed::{self, Phase, SpeedProgress, SpeedResult, SpeedTargets};
use pctools_core::net::wifi::{self, Band, WifiStatus};
use pctools_core::net::{self as net, Diagnosis, Hop, MtuResult, PingStats, Targets};
use pctools_win::WindowsNet;

use crate::charts;
use crate::demo;
use crate::job::Job;
use crate::theme::{self, p};
use crate::ui::{self, Level};
use crate::widgets::{self, Answer};

type Quality = (Option<PingStats>, PingStats, String);

pub struct Network {
    diagnosis: Job<Diagnosis>,
    wifi: Job<Option<WifiStatus>>,
    quality: Job<Quality>,
    dns: Job<Vec<BenchRow>>,
    trace: Job<Vec<Hop>>,
    trace_target: String,
    mtu: Job<MtuResult>,
    speed: Job<SpeedResult>,
    progress: Arc<SpeedProgress>,
    settings: Arc<Vec<Box<dyn Action>>>,
    /// The action being looked at, and its latest preview or run.
    setting: Option<&'static str>,
    setting_job: Job<ActionResult>,
    /// The setting job applies a change rather than previewing one.
    applying: bool,
    accept_reset: bool,
    /// 1.1.1.1 for Families: 0 none, 1 malware, 2 malware and adult content.
    cloudflare_filter: usize,
}

impl Network {
    pub fn new() -> Self {
        Self {
            diagnosis: Job::Idle,
            wifi: Job::Idle,
            quality: Job::Idle,
            dns: Job::Idle,
            trace: Job::Idle,
            trace_target: "1.1.1.1".into(),
            mtu: Job::Idle,
            speed: Job::Idle,
            progress: Arc::new(SpeedProgress::default()),
            settings: Arc::new(pctools_win::netsettings::registry()),
            setting: None,
            setting_job: Job::Idle,
            applying: false,
            accept_reset: false,
            cloudflare_filter: 0,
        }
    }

    pub fn busy(&self) -> bool {
        [
            self.diagnosis.is_running(),
            self.wifi.is_running(),
            self.quality.is_running(),
            self.dns.is_running(),
            self.trace.is_running(),
            self.mtu.is_running(),
            self.speed.is_running(),
            self.setting_job.is_running(),
        ]
        .contains(&true)
    }

    /// A DNS or network setting is being changed, not previewed.
    pub fn changing(&self) -> bool {
        self.applying && self.setting_job.is_running()
    }

    fn poll(&mut self) {
        self.diagnosis.poll();
        self.wifi.poll();
        self.quality.poll();
        self.dns.poll();
        self.trace.poll();
        self.mtu.poll();
        self.speed.poll();
        self.setting_job.poll();
    }

    fn check(&mut self, ctx: &egui::Context) {
        self.diagnosis = Job::spawn(ctx, || {
            if demo::enabled() {
                demo::net::diagnosis()
            } else {
                net::diagnose(&WindowsNet, &Targets::default())
            }
        });
        self.wifi = Job::spawn(ctx, || {
            if demo::enabled() {
                demo::net::wifi()
            } else {
                pctools_win::wifi_status().ok().flatten()
            }
        });
        if demo::enabled() && matches!(self.speed, Job::Idle) {
            // Screenshots: fill every panel without clicking.
            let progress = Arc::clone(&self.progress);
            self.speed = Job::spawn(ctx, move || demo::net::speed(&progress));
            self.quality = Job::spawn(ctx, demo::net::quality);
            self.dns = Job::spawn(ctx, demo::net::dns_bench);
            self.trace = Job::spawn(ctx, demo::net::trace);
            self.mtu = Job::spawn(ctx, demo::net::mtu);
            self.setting = Some("dns-cloudflare");
            self.setting_job = Job::spawn(ctx, demo::net::dns_preview);
        }
    }
}

fn router(n: &Network) -> Option<Ipv4Addr> {
    n.diagnosis
        .done()
        .and_then(|d| d.adapter.as_ref())
        .and_then(net::Adapter::ipv4_gateway)
}

fn mbit(v: f64) -> String {
    if v >= 100.0 {
        format!("{v:.0} Mbit/s")
    } else {
        format!("{v:.1} Mbit/s")
    }
}

fn ms(v: Option<f64>) -> String {
    v.map(|v| if v < 10.0 { format!("{v:.1} ms") } else { format!("{v:.0} ms") })
        .unwrap_or_else(|| "–".into())
}

pub fn page(n: &mut Network, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    n.poll();
    if matches!(n.diagnosis, Job::Idle) {
        n.check(ui.ctx());
    }
    if n.speed.is_running() {
        ui.ctx().request_repaint_after(crate::motion::TICK);
    }
    ui::page_header(
        ui,
        "Network",
        "What is wrong with the connection, in plain words, and how fast it really is.",
    );
    verdict(n, ui);
    speed_test(n, ui, logger);
    wifi_section(n, ui);
    quality(n, ui);
    dns_section(n, ui, is_admin, logger);
    tools(n, ui);
}

fn verdict(n: &mut Network, ui: &mut Ui) {
    let pal = p();
    let Some(d) = n.diagnosis.done() else {
        let secs = n.diagnosis.elapsed_secs().unwrap_or(0.0);
        ui::card(ui, |ui| {
            ui::working(ui, &format!("Checking the connection, layer by layer… {secs:.0} s"))
        });
        return;
    };
    let level = if d.verdict.healthy { Level::Good } else { Level::Bad };
    let mut again = false;
    ui::verdict(ui, level, |ui, ink| {
        ui.horizontal(|ui| {
            ui::beside_controls(
                ui,
                |ui| {
                    ui.label(RichText::new(&d.verdict.title).font(theme::semibold(24.0)).color(ink));
                    ui.add(egui::Label::new(RichText::new(&d.verdict.advice).color(ink)).wrap());
                    for note in &d.verdict.notes {
                        ui.add(egui::Label::new(RichText::new(note).color(ink)).wrap());
                    }
                },
                |ui| again = ui::verdict_button(ui, level, false, "Check again").clicked(),
            );
        });
        ui.add_space(10.0);
        ui::route(ui, ink, &stations(&d.checks));
    });
    ui.add_space(8.0);
    ui::card(ui, |ui| {
        let adapter = |ui: &mut Ui| {
            if let Some(a) = &d.adapter {
                let join = |v: &[IpAddr]| v.iter().map(IpAddr::to_string).collect::<Vec<_>>().join(", ");
                ui::facts(
                    ui,
                    "adapter",
                    &[
                        (
                            "Connection",
                            if a.name == a.kind.label() {
                                a.name.clone()
                            } else {
                                format!("{} · {}", a.name, a.kind.label())
                            },
                        ),
                        ("Adapter", a.description.clone()),
                        ("IP address", a.ipv4.first().map(|i| i.to_string()).unwrap_or_default()),
                        ("Router", a.ipv4_gateway().map(|g| g.to_string()).unwrap_or_default()),
                        ("DNS servers", join(&a.dns_servers)),
                        (
                            "Link speed",
                            if a.link_speed_bps > 0 {
                                mbit(a.link_speed_bps as f64 / 1e6)
                            } else {
                                String::new()
                            },
                        ),
                    ],
                );
            }
        };
        let checks = |ui: &mut Ui| {
            // The detail goes under its check, so a narrow window wraps it
            // instead of pushing the card past the edge.
            for c in &d.checks {
                ui.horizontal_top(|ui| {
                    let l = if c.ok { Level::Good } else { Level::Bad };
                    ui.label(RichText::new(l.icon()).color(l.color()));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new(&c.label).color(pal.text));
                        ui.add(egui::Label::new(RichText::new(&c.detail).small().color(pal.text2)).wrap());
                    });
                });
            }
        };
        // Side by side when there is room; stacked in a narrow window,
        // where a long adapter name would push the card past the edge.
        if ui.available_width() >= 700.0 {
            ui.columns(2, |cols| {
                adapter(&mut cols[0]);
                checks(&mut cols[1]);
            });
        } else {
            adapter(ui);
            ui.add_space(8.0);
            checks(ui);
        }
    });
    if again && !n.diagnosis.is_running() {
        n.check(ui.ctx());
    }
}

/// The checks as stops on the way out. The internet answers when either of
/// its checks does; for names it is the DNS this PC uses that counts, which
/// comes first, not the public one it is compared with.
fn stations(checks: &[pctools_core::net::Check]) -> Vec<ui::Station> {
    use pctools_core::net::Layer;
    [
        (Layer::Adapter, "This PC", 1),
        (Layer::Router, "Router", 1),
        (Layer::Internet, "Internet", 2),
        (Layer::Dns, "Names (DNS)", 1),
        (Layer::SignIn, "Websites", 1),
    ]
    .into_iter()
    .filter_map(|(layer, name, count)| {
        let of: Vec<_> = checks.iter().filter(|c| c.layer == layer).take(count).collect();
        (!of.is_empty()).then(|| ui::Station {
            name,
            ok: of.iter().any(|c| c.ok),
            ms: of.iter().filter(|c| c.ok).filter_map(|c| c.ms).reduce(f64::min),
        })
    })
    .collect()
}

/// The live speed and ping charts: one time axis, with the idle, download
/// and upload stretches marked behind both.
fn speed_charts(
    ui: &mut Ui,
    points: &[(f64, f64, Phase)],
    latency: &[(f64, Option<f64>, Phase)],
    live: Option<Phase>,
    result: Option<&speed::SpeedResult>,
) {
    let download = result.map(|r| r.download_mbps);
    let wide = ui.available_width() >= 820.0;
    if wide {
        let size = (ui.available_width() * 0.22).clamp(200.0, 280.0);
        ui.horizontal_top(|ui| {
            speed_gauge(ui, points, live, download, size);
            ui.add_space(16.0);
            ui.vertical(|ui| speed_lines(ui, points, latency, live.is_some(), result));
        });
    } else {
        ui.vertical_centered(|ui| speed_gauge(ui, points, live, download, 220.0));
        speed_lines(ui, points, latency, live.is_some(), result);
    }
}

fn speed_gauge(ui: &mut Ui, points: &[(f64, f64, Phase)], live: Option<Phase>, download: Option<f64>, size: f32) {
    let (value, caption, color) = match live {
        Some(Phase::Upload) => (points.last().map_or(0.0, |p| p.1), "Uploading", charts::color(1)),
        Some(Phase::Download) => (points.last().map_or(0.0, |p| p.1), "Downloading", charts::color(0)),
        Some(_) => (0.0, "Measuring ping", charts::color(0)),
        None => (download.unwrap_or(0.0), "Download", charts::color(0)),
    };
    charts::gauge(ui, "speed-gauge", value, caption, color, size);
}

fn speed_lines(
    ui: &mut Ui,
    points: &[(f64, f64, Phase)],
    latency: &[(f64, Option<f64>, Phase)],
    live: bool,
    result: Option<&speed::SpeedResult>,
) {
    let pal = p();
    // Once the test is done the legend gives the results the tiles below
    // give, not the last sample.
    let speed_figure = |f: fn(&speed::SpeedResult) -> f64| result.map(|r| mbit(f(r)));
    let ping_figure = |f: fn(&speed::SpeedResult) -> Option<f64>| result.map(|r| ms(f(r)));
    let height = (ui.available_width() * 0.16).clamp(110.0, 220.0);
    let span = |phase: Phase| {
        let times = points
            .iter()
            .filter(|p| p.2 == phase)
            .map(|p| p.0)
            .chain(latency.iter().filter(|l| l.2 == phase).map(|l| l.0));
        times.fold(None, |r: Option<(f64, f64)>, t| {
            Some(r.map_or((t, t), |(a, b)| (a.min(t), b.max(t))))
        })
    };
    let mut bands = Vec::new();
    let mut from = 0.0;
    for (phase, label) in [
        (Phase::Idle, "Idle"),
        (Phase::Download, "Downloading"),
        (Phase::Upload, "Uploading"),
    ] {
        if let Some((_, end)) = span(phase) {
            bands.push(charts::Band {
                from,
                to: end + 0.25,
                label,
            });
            from = end + 0.25;
        }
    }
    let speed = |phase: Phase| points.iter().filter(|p| p.2 == phase).map(|p| (p.0, Some(p.1))).collect::<Vec<_>>();
    ui.label(RichText::new("Speed").color(pal.text2));
    charts::line_chart(
        ui,
        charts::LineChart {
            id: "speed",
            series: vec![
                charts::Series {
                    name: "Download",
                    color: charts::color(0),
                    points: speed(Phase::Download),
                    fill: true,
                    value: speed_figure(|r| r.download_mbps),
                },
                charts::Series {
                    name: "Upload",
                    color: charts::color(1),
                    points: speed(Phase::Upload),
                    fill: true,
                    value: speed_figure(|r| r.upload_mbps),
                },
            ],
            bands: bands
                .iter()
                .map(|b| charts::Band {
                    from: b.from,
                    to: b.to,
                    label: b.label,
                })
                .collect(),
            unit: "Mbit/s",
            x_min_span: if live { 18.0 } else { 0.0 },
            height,
            x_label: None,
            zoom: false,
        },
    );
    ui.add_space(10.0);
    let ping = |phase: Phase| latency.iter().filter(|l| l.2 == phase).map(|l| (l.0, l.1)).collect::<Vec<_>>();
    ui.label(RichText::new("Ping").color(pal.text2));
    charts::line_chart(
        ui,
        charts::LineChart {
            id: "ping",
            series: vec![
                charts::Series {
                    name: "Idle",
                    color: pal.text2,
                    points: ping(Phase::Idle),
                    fill: false,
                    value: ping_figure(|r| r.idle_ms),
                },
                charts::Series {
                    name: "While downloading",
                    color: charts::color(0),
                    points: ping(Phase::Download),
                    fill: false,
                    value: ping_figure(|r| r.download_loaded_ms),
                },
                charts::Series {
                    name: "While uploading",
                    color: charts::color(1),
                    points: ping(Phase::Upload),
                    fill: false,
                    value: ping_figure(|r| r.upload_loaded_ms),
                },
            ],
            bands,
            unit: "ms",
            x_min_span: if live { 18.0 } else { 0.0 },
            height: height * 0.75,
            x_label: None,
            zoom: false,
        },
    );
}

fn speed_test(n: &mut Network, ui: &mut Ui, logger: &Arc<Logger>) {
    ui::section(ui, "Speed and lag under load");
    let mut start = false;
    let mut stop = false;
    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            if n.speed.is_running() {
                let phase = match n.progress.phase() {
                    Phase::Idle => "Measuring idle ping",
                    Phase::Download => "Downloading",
                    Phase::Upload => "Uploading",
                    Phase::Done => "Finishing",
                };
                ui::working(ui, phase);
                stop = ui::button(ui, "Stop").clicked();
            } else {
                start = ui::primary_button(ui, "Run speed test").clicked();
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "About 20 seconds. On a 300 Mbit/s line it moves roughly 600 MB, so skip it on a metered connection.",
                        )
                        .color(p().text2),
                    )
                    .wrap(),
                );
            }
        });
        let points = n.progress.throughput.lock().map(|t| t.clone()).unwrap_or_default();
        let latency = n.progress.latency.lock().map(|t| t.clone()).unwrap_or_default();
        if !points.is_empty() || !latency.is_empty() {
            ui.add_space(10.0);
            let live = n.speed.is_running().then(|| n.progress.phase());
            speed_charts(ui, &points, &latency, live, n.speed.done());
        }
        if let Some(r) = n.speed.done() {
            ui::caption(
                ui,
                &format!(
                    "The test used {}{}.",
                    format_bytes(r.bytes_used),
                    if r.cancelled { ", stopped early" } else { "" }
                ),
            );
        }
    });
    if let Some(r) = n.speed.done() {
        ui.add_space(8.0);
        let grade_level = match r.grade {
            Some(g) if g <= speed::BloatGrade::A => Level::Good,
            Some(g) if g <= speed::BloatGrade::B => Level::Info,
            Some(g) if g <= speed::BloatGrade::D => Level::Caution,
            Some(_) => Level::Bad,
            None => Level::Neutral,
        };
        let measured = |mbps: f64| if mbps > 0.0 { mbit(mbps) } else { "–".into() };
        let steady = |mbps: f64| if mbps > 0.0 { "Steady speed after ramp-up" } else { "Not measured" };
        let tiles = [
            (
                "Download",
                measured(r.download_mbps),
                steady(r.download_mbps).to_string(),
                Level::Neutral,
            ),
            ("Upload", measured(r.upload_mbps), steady(r.upload_mbps).to_string(), Level::Neutral),
            ("Ping", ms(r.idle_ms), "To 1.1.1.1 with the line idle".to_string(), Level::Neutral),
            (
                "Lag under load",
                r.grade.map(|g| g.label()).unwrap_or("–").to_string(),
                r.added_ms
                    .map(|a| format!("+{a:.0} ms while busy"))
                    .unwrap_or_else(|| "Not measured".into()),
                grade_level,
            ),
        ];
        // Two by two in a narrow window, where four would squeeze the text.
        let per_row = if ui.available_width() >= 760.0 { 4 } else { 2 };
        for (i, row) in tiles.chunks(per_row).enumerate() {
            if i > 0 {
                ui.add_space(4.0);
            }
            ui.columns(per_row, |cols| {
                for (col, (label, value, detail, level)) in cols.iter_mut().zip(row) {
                    ui::stat_tile(col, label, value, detail, *level);
                }
            });
        }
        if let Some(g) = r.grade {
            ui.add_space(4.0);
            ui::info_bar_help(ui, grade_level, g.advice(), "network/bufferbloat");
        }
        for note in &r.notes {
            ui::info_bar(ui, Level::Caution, "", note);
        }
    }
    if stop {
        n.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    if start {
        n.progress = Arc::new(SpeedProgress::default());
        let progress = Arc::clone(&n.progress);
        let logger = Arc::clone(logger);
        n.speed = Job::spawn(ui.ctx(), move || {
            let r = if demo::enabled() {
                demo::net::speed(&progress)
            } else {
                speed::run(&WindowsNet, &SpeedTargets::default(), &progress)
            };
            logger.info(format!(
                "Speed test: {} down, {} up, idle {}, grade {}",
                mbit(r.download_mbps),
                mbit(r.upload_mbps),
                ms(r.idle_ms),
                r.grade.map(|g| g.label()).unwrap_or("none")
            ));
            r
        });
    }
}

fn wifi_section(n: &mut Network, ui: &mut Ui) {
    let pal = p();
    let Some(Some(status)) = n.wifi.done() else { return };
    let advice = wifi::advise(status);
    ui::section(ui, "Wi-Fi");
    ui::card(ui, |ui| {
        match &status.connection {
            Some(c) => {
                let grade = advice.signal.unwrap_or(wifi::SignalGrade::Fair);
                let level = match grade {
                    wifi::SignalGrade::Excellent | wifi::SignalGrade::Good => Level::Good,
                    wifi::SignalGrade::Fair => Level::Info,
                    wifi::SignalGrade::Weak => Level::Caution,
                    wifi::SignalGrade::Poor => Level::Bad,
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::WIFI_HIGH).size(32.0).color(level.color()));
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&c.ssid).font(theme::semibold(16.0)).color(pal.text));
                        ui.label(RichText::new(format!("{} signal, {} dBm", grade.label(), c.rssi_dbm)).color(level.color()));
                    });
                });
                ui.add_space(6.0);
                let channel = match (c.band, c.channel) {
                    (Some(b), Some(ch)) => format!("{}, channel {ch}", b.label()),
                    (None, Some(ch)) => format!("Channel {ch}"),
                    _ => String::new(),
                };
                ui::facts(
                    ui,
                    "wifi",
                    &[
                        ("Band", channel),
                        ("Standard", c.standard.clone()),
                        ("Link rate", format!("{} Mbit/s down, {} up", c.rx_mbps, c.tx_mbps)),
                        ("Security", c.security.clone()),
                        ("Adapter", status.interface.clone()),
                    ],
                );
            }
            None => ui::secondary(ui, "Wi-Fi is not connected."),
        }
        for tip in &advice.tips {
            ui.add_space(4.0);
            ui::info_bar(ui, Level::Info, "", tip);
        }
        if status.location_blocked && ui::button(ui, "Open location settings").clicked() {
            widgets::open_settings("ms-settings:privacy-location");
        }
        if !status.networks.is_empty() {
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "Channel use around you ({} heard)",
                    pctools_core::format::count(status.networks.len() as u64, "network")
                ))
                .color(pal.text2),
            );
            let own = status.connection.as_ref().and_then(|c| c.channel);
            let own_band = status.connection.as_ref().and_then(|c| c.band);
            // 2.4 GHz: the three clean channels. 5 GHz: only channels in use, or yours.
            let shown = |band: Band| {
                advice
                    .loads
                    .iter()
                    .filter(move |l| {
                        l.band == band && (band == Band::Ghz2_4 || l.networks > 0 || (Some(l.channel) == own && own_band == Some(band)))
                    })
                    .collect::<Vec<_>>()
            };
            let height = (ui.available_width() * 0.09).clamp(90.0, 150.0);
            ui.columns(2, |cols| {
                for (col, band) in cols.iter_mut().zip([Band::Ghz2_4, Band::Ghz5]) {
                    let groups = shown(band)
                        .iter()
                        .map(|l| {
                            let yours = own_band == Some(band) && Some(l.channel) == own;
                            charts::BarGroup {
                                label: l.channel.to_string(),
                                segments: vec![(l.score, if yours { charts::color(0) } else { pal.text3.gamma_multiply(0.7) })],
                                highlight: yours,
                                tip: format!(
                                    "Channel {}{}\n{} on this channel",
                                    l.channel,
                                    if yours { " (yours)" } else { "" },
                                    pctools_core::format::count(l.networks as u64, "network")
                                ),
                            }
                        })
                        .collect();
                    col.label(RichText::new(band.label()).small().color(pal.text2));
                    charts::bar_chart(
                        col,
                        charts::BarChart {
                            id: if band == Band::Ghz2_4 { "ch24" } else { "ch5" },
                            groups,
                            legend: Vec::new(),
                            unit: "",
                            height,
                            reference: None,
                        },
                    );
                }
            });
            ui::caption(ui, "Lower is quieter. Your channel is highlighted.");
        }
    });
}

fn stats_line(s: &PingStats) -> String {
    format!("{} average, {} jitter, {:.0}% lost", ms(s.avg_ms), ms(s.jitter_ms), s.loss_percent)
}

fn quality(n: &mut Network, ui: &mut Ui) {
    let pal = p();
    ui::section(ui, "Is it my Wi-Fi or my internet?");
    let mut start = false;
    ui::card(ui, |ui| {
        if let Some(secs) = n.quality.elapsed_secs() {
            ui::working(ui, &format!("Pinging the router and the internet side by side… {secs:.0} of 15 s"));
        } else {
            ui.horizontal(|ui| {
                start = ui::button(ui, "Test for 15 seconds").clicked();
                ui.add(
                    egui::Label::new(
                        RichText::new("Pings the router and the internet at the same time, then says where the loss and lag start.")
                            .color(pal.text2),
                    )
                    .wrap(),
                );
            });
        }
        if let Some((router, internet, text)) = n.quality.done() {
            ui.add_space(8.0);
            ui.label(RichText::new(text).font(theme::semibold(15.0)).color(pal.text));
            ui::facts(
                ui,
                "quality",
                &[
                    (
                        "Router",
                        router.as_ref().map(stats_line).unwrap_or_else(|| "No router found".into()),
                    ),
                    ("Internet (1.1.1.1)", stats_line(internet)),
                ],
            );
        }
    });
    if start {
        let gateway = router(n);
        n.quality = Job::spawn(ui.ctx(), move || {
            if demo::enabled() {
                return demo::net::quality();
            }
            let every = Duration::from_millis(500);
            let (r, i) = std::thread::scope(|s| {
                let r = s.spawn(|| gateway.map(|g| net::ping_series(&WindowsNet, g, 30, every)));
                let i = s.spawn(|| net::ping_series(&WindowsNet, Ipv4Addr::new(1, 1, 1, 1), 30, every));
                (r.join().ok().flatten(), i.join().unwrap_or_default())
            });
            let text = match &r {
                Some(r) => net::stats::locate_loss(r, &i).text,
                None => "Only the internet side could be measured.".into(),
            };
            (r, i, text)
        });
    }
}

fn dns_section(n: &mut Network, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let pal = p();
    ui::section(ui, "DNS");
    let mut bench = false;
    ui::card(ui, |ui| {
        if let Some(secs) = n.dns.elapsed_secs() {
            ui::working(ui, &format!("Asking six DNS servers the same questions… {secs:.0} s"));
        } else {
            ui.horizontal(|ui| {
                bench = ui::button(ui, "Compare DNS servers").clicked();
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Your current DNS against five public ones: speed, reliability, and whether typos get sent to ad pages.",
                        )
                        .color(pal.text2),
                    )
                    .wrap(),
                );
            });
        }
        if let Some(rows) = n.dns.done() {
            ui.add_space(8.0);
            // Narrower columns in a narrow window, so the last one still fits.
            let w = ui.available_width();
            let number = (w * 0.12).clamp(64.0, 110.0);
            TableBuilder::new(ui)
                .id_salt("dns")
                .striped(true)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::initial((w * 0.3).clamp(190.0, 200.0)))
                .column(Column::initial(number))
                .column(Column::initial(number))
                .column(Column::initial(number.min(90.0)))
                .column(Column::remainder())
                .header(24.0, |mut h| {
                    for t in ["Server", "Lookup", "Cached", "Failed", "Typos"] {
                        h.col(|ui| {
                            ui.label(RichText::new(t).small().color(pal.text2));
                        });
                    }
                })
                .body(|mut body| {
                    for r in rows {
                        body.row(26.0, |mut row| {
                            row.col(|ui| {
                                let name = if r.yours { format!("{} (yours)", r.name) } else { r.name.clone() };
                                ui.label(RichText::new(name).color(if r.yours { pal.accent_text } else { pal.text }));
                                ui.label(RichText::new(r.server.to_string()).small().color(pal.text3));
                            });
                            row.col(|ui| {
                                ui.label(ms(r.median_ms));
                            });
                            row.col(|ui| {
                                ui.label(ms(r.cached_ms));
                            });
                            row.col(|ui| {
                                ui.label(format!("{} of {}", r.failures, r.queries));
                            });
                            row.col(|ui| match r.hijacks_typos {
                                Some(true) => {
                                    ui.label(RichText::new("Sent to an ad page").color(pal.caution));
                                }
                                Some(false) => {
                                    ui.label(RichText::new("Not found, correctly").color(pal.text2));
                                }
                                None => {
                                    ui.label("–");
                                }
                            });
                        });
                    }
                });
        }
    });
    if bench {
        let yours: Vec<IpAddr> = n
            .diagnosis
            .done()
            .and_then(|d| d.adapter.as_ref())
            .map(|a| a.dns_servers.clone())
            .unwrap_or_default();
        n.dns = Job::spawn(ui.ctx(), move || {
            if demo::enabled() {
                return demo::net::dns_bench();
            }
            let mut rows = dns::benchmark(&dns::bench_servers(&yours), &dns::BENCH_NAMES, Duration::from_millis(1500));
            dns::rank(&mut rows);
            rows
        });
    }

    ui.add_space(8.0);
    settings(n, ui, is_admin, logger);
}

fn settings(n: &mut Network, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let registry = Arc::clone(&n.settings);
    let mut preview: Option<&'static str> = None;
    let mut apply = false;
    // The reset wipes more than DNS and needs a restart: on its own, last.
    let (dns, last): (Vec<_>, Vec<_>) = registry.iter().partition(|a| a.id() != "network-reset");
    ui::revealed(ui, &["network/dns-settings"], |ui| {
        for action in dns {
            setting_row(n, ui, action.as_ref(), &registry, is_admin, &mut preview, &mut apply);
        }
    });
    if !last.is_empty() {
        ui::section(ui, "Last resort");
        for action in last {
            setting_row(n, ui, action.as_ref(), &registry, is_admin, &mut preview, &mut apply);
        }
    }
    let ctx = ActionContext::new(is_admin);
    if let Some(id) = preview {
        n.setting = Some(id);
        n.applying = false;
        n.accept_reset = false;
        let reg = Arc::clone(&n.settings);
        let ctx = ctx.clone();
        n.setting_job = Job::spawn(ui.ctx(), move || {
            reg.iter()
                .find(|a| a.id() == id)
                .map(|a| a.preview(&ctx))
                .unwrap_or_else(|| ActionResult::simple(id, Mode::Preview, Status::Failed, "Unknown setting"))
        });
    } else if apply && let Some(id) = n.setting {
        n.applying = true;
        let reg = Arc::clone(&n.settings);
        let logger = Arc::clone(logger);
        n.setting_job = Job::spawn(ui.ctx(), move || {
            let r = match reg.iter().find(|a| a.id() == id) {
                Some(a) => {
                    let r = a.run(&ctx);
                    logger.record(&r, a.title(), a.undo());
                    r
                }
                None => ActionResult::simple(id, Mode::Apply, Status::Failed, "Unknown setting"),
            };
            logger.info(format!("{id}: {:?}, {}", r.status, r.detail));
            r
        });
        // DNS servers changed: the verdict and the table are out of date.
        n.diagnosis = Job::Idle;
        n.dns = Job::Idle;
    }
}

/// One DNS choice or the reset: its row, and what its preview or run said
/// in the row's details.
fn setting_row(
    n: &mut Network,
    ui: &mut Ui,
    action: &dyn Action,
    registry: &[Box<dyn Action>],
    is_admin: bool,
    preview: &mut Option<&'static str>,
    apply: &mut bool,
) {
    const CLOUDFLARE: [(&str, &str); 3] = [
        ("dns-cloudflare", "None"),
        ("dns-cloudflare-malware", "Block malware"),
        ("dns-cloudflare-family", "Block malware and adult content"),
    ];
    let id = action.id();
    // Cloudflare's filtered variants share its row, picked from a list.
    if CLOUDFLARE[1..].iter().any(|c| c.0 == id) {
        return;
    }
    let (id, action) = if id == CLOUDFLARE[0].0 {
        let chosen = CLOUDFLARE[n.cloudflare_filter.min(2)].0;
        (chosen, registry.iter().find(|a| a.id() == chosen).map_or(action, |a| a.as_ref()))
    } else {
        (id, action)
    };
    let title = if id.starts_with(CLOUDFLARE[0].0) {
        "Use Cloudflare DNS"
    } else {
        action.title()
    };
    ui::settings_row(ui, title, action.description(), |ui| {
        if id.starts_with(CLOUDFLARE[0].0) {
            ui.label(RichText::new("1.1.1.1 for Families").small().color(p().text2));
            let before = n.cloudflare_filter;
            egui::ComboBox::from_id_salt("cloudflare-filter")
                .icon(ui::combo_caret)
                .selected_text(CLOUDFLARE[n.cloudflare_filter.min(2)].1)
                .width(230.0)
                .show_ui(ui, |ui| {
                    for (i, (_, label)) in CLOUDFLARE.iter().enumerate() {
                        ui.selectable_value(&mut n.cloudflare_filter, i, *label);
                    }
                })
                .response
                .on_hover_text("1.1.1.1 for Families");
            if n.cloudflare_filter != before && n.setting.is_some_and(|s| s.starts_with(CLOUDFLARE[0].0)) {
                // A preview of the old choice no longer applies.
                n.setting = None;
            }
        }
        if !is_admin {
            ui::admin_badge(ui);
        }
        // Seeing what it would do needs no rights; Apply, under it, does.
        let busy = n.setting_job.is_running();
        if ui::button_enabled(ui, !busy, "Preview").clicked() {
            *preview = Some(id);
        }
    });
    if n.setting == Some(id) {
        // The result of the last preview or run, inside its row.
        if n.setting_job.is_running() {
            ui::row_details(ui, |ui| ui::working(ui, "Working…"));
        } else if let Some(r) = n.setting_job.done() {
            let risky = action.risk() == Risk::ByNameOnly;
            let blocked = if !is_admin {
                Some(ui::NEEDS_ADMIN)
            } else if risky && !n.accept_reset {
                Some("Tick the box first.")
            } else {
                None
            };
            let accept = &mut n.accept_reset;
            match widgets::change_details(ui, 54, r, blocked, |ui| {
                if risky {
                    ui::check_label(ui, accept, "I understand this cannot be undone from here");
                }
            }) {
                Answer::Apply => *apply = true,
                Answer::Cancel => n.setting = None,
                Answer::None => {}
            }
        }
    }
    ui.add_space(4.0);
}

fn tools(n: &mut Network, ui: &mut Ui) {
    let pal = p();
    ui::section(ui, "Tools");
    let mut run_trace = false;
    let mut run_mtu = false;
    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Route to").color(pal.text2));
            ui.add(egui::TextEdit::singleline(&mut n.trace_target).desired_width(160.0));
            run_trace = ui::button_enabled(ui, !n.trace.is_running(), "Trace route").clicked();
            run_mtu = ui::button_enabled(ui, !n.mtu.is_running(), "Largest packet size").clicked();
        });
        if n.trace.is_running() {
            ui::working(ui, "Tracing every hop at once…");
        }
        if let Some(hops) = n.trace.done() {
            ui.add_space(6.0);
            egui::Grid::new("hops")
                .num_columns(4)
                .spacing([24.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    for h in hops {
                        ui.label(RichText::new(h.ttl.to_string()).color(pal.text3));
                        ui.label(h.address.map(|a| a.to_string()).unwrap_or_else(|| "no answer".into()));
                        ui.label(RichText::new(h.name.clone().unwrap_or_default()).color(pal.text2));
                        ui.label(ms(h.rtt_ms));
                        ui.end_row();
                    }
                });
        }
        if let Some(m) = n.mtu.done() {
            ui.add_space(6.0);
            ui::info_bar(ui, Level::Info, "", &m.detail);
        }
    });
    let target = n.trace_target.trim().parse::<Ipv4Addr>();
    if (run_trace || run_mtu) && target.is_err() {
        ui::caption(ui, "Enter an IPv4 address, for example 1.1.1.1.");
    }
    if let Ok(t) = target {
        if run_trace {
            n.trace = Job::spawn(ui.ctx(), move || {
                if demo::enabled() {
                    demo::net::trace()
                } else {
                    net::traceroute(&WindowsNet, t, 30)
                }
            });
        }
        if run_mtu {
            n.mtu = Job::spawn(ui.ctx(), move || {
                if demo::enabled() {
                    demo::net::mtu()
                } else {
                    net::path_mtu(&WindowsNet, t)
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pctools_core::net::{Check, Layer};

    #[test]
    fn the_route_follows_the_dns_this_pc_uses() {
        let check = |layer, ok, ms| Check {
            layer,
            label: String::new(),
            ok,
            detail: String::new(),
            ms,
        };
        let route = stations(&[
            check(Layer::Adapter, true, None),
            check(Layer::Router, false, None),
            check(Layer::Internet, false, None),
            check(Layer::Internet, true, Some(14.0)),
            check(Layer::Dns, false, None),
            check(Layer::Dns, true, Some(9.0)),
            check(Layer::SignIn, false, None),
        ]);
        let ok: Vec<bool> = route.iter().map(|s| s.ok).collect();
        assert_eq!(ok, [true, false, true, false, false]);
        assert_eq!(route[2].ms, Some(14.0));
        // A router that ignores pings doesn't break the way past it.
        assert_eq!(ui::reached(&route), 3);
    }
}
