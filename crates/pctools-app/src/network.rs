//! The Network page: a verdict first, then the tools that explain it.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icon;
use egui_plot::{Bar, BarChart, Legend, Line, Plot, PlotPoints};

use pctools_core::action::{Action, ActionContext, ActionResult, Mode, Risk, Status};
use pctools_core::format::format_bytes;
use pctools_core::log::Logger;
use pctools_core::net::dns::{self, BenchRow};
use pctools_core::net::speed::{self, Phase, SpeedProgress, SpeedResult, SpeedTargets};
use pctools_core::net::wifi::{self, Band, WifiStatus};
use pctools_core::net::{self as net, Diagnosis, Hop, MtuResult, PingStats, Targets};
use pctools_win::WindowsNet;

use crate::demo;
use crate::job::Job;
use crate::theme::{self, p};
use crate::ui::{self, Level};
use crate::widgets;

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
        ui.ctx().request_repaint_after(Duration::from_millis(100));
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
    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if d.verdict.healthy { icon::WIFI_HIGH } else { icon::WIFI_SLASH })
                    .size(44.0)
                    .color(level.color()),
            );
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(&d.verdict.title).font(theme::semibold(20.0)).color(pal.text));
                ui.add(egui::Label::new(RichText::new(&d.verdict.advice).color(pal.text2)).wrap());
                for note in &d.verdict.notes {
                    ui.label(RichText::new(format!("{}  {note}", icon::INFO)).small().color(pal.text2));
                }
                ui::caption(ui, &format!("Checked in {:.1} s", d.duration_ms as f64 / 1000.0));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                again = ui::button(ui, icon::ARROWS_CLOCKWISE, "Check again").clicked();
            });
        });
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);
        ui.columns(2, |cols| {
            if let Some(a) = &d.adapter {
                let join = |v: &[IpAddr]| v.iter().map(IpAddr::to_string).collect::<Vec<_>>().join(", ");
                ui::facts(
                    &mut cols[0],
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
            for c in &d.checks {
                cols[1].horizontal(|ui| {
                    let l = if c.ok { Level::Good } else { Level::Bad };
                    ui.label(RichText::new(l.icon()).color(l.color()));
                    ui.label(RichText::new(&c.label).color(pal.text));
                    ui.label(RichText::new(&c.detail).small().color(pal.text2));
                });
            }
        });
    });
    if again && !n.diagnosis.is_running() {
        n.check(ui.ctx());
    }
}

fn speed_test(n: &mut Network, ui: &mut Ui, logger: &Arc<Logger>) {
    let pal = p();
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
                stop = ui::button(ui, icon::STOP, "Stop").clicked();
            } else {
                start = ui::primary_button(ui, icon::GAUGE, "Run speed test").clicked();
                ui::secondary(
                    ui,
                    "About 20 seconds. On a 300 Mbit/s line it moves roughly 600 MB, so skip it on a metered connection.",
                );
            }
        });
        let points = n.progress.throughput.lock().map(|t| t.clone()).unwrap_or_default();
        let latency = n.progress.latency.lock().map(|t| t.clone()).unwrap_or_default();
        if !points.is_empty() {
            ui.add_space(8.0);
            let series = |phase| PlotPoints::from(points.iter().filter(|p| p.2 == phase).map(|p| [p.0, p.1]).collect::<Vec<_>>());
            ui.columns(2, |cols| {
                Plot::new("throughput")
                    .height(150.0)
                    .legend(Legend::default())
                    .allow_drag(false)
                    .allow_zoom(false)
                    .allow_scroll(false)
                    .include_y(0.0)
                    .y_axis_label("Mbit/s")
                    .show(&mut cols[0], |plot| {
                        plot.line(
                            Line::new("Download", series(Phase::Download))
                                .color(pal.accent)
                                .width(2.0)
                                .fill(0.0),
                        );
                        plot.line(Line::new("Upload", series(Phase::Upload)).color(pal.good).width(2.0).fill(0.0));
                    });
                let lat = |phase| {
                    PlotPoints::from(
                        latency
                            .iter()
                            .filter(|l| l.2 == phase)
                            .filter_map(|l| l.1.map(|v| [l.0, v]))
                            .collect::<Vec<_>>(),
                    )
                };
                Plot::new("latency")
                    .height(150.0)
                    .legend(Legend::default())
                    .allow_drag(false)
                    .allow_zoom(false)
                    .allow_scroll(false)
                    .include_y(0.0)
                    .y_axis_label("Ping, ms")
                    .show(&mut cols[1], |plot| {
                        plot.line(Line::new("Idle", lat(Phase::Idle)).color(pal.text3).width(2.0));
                        plot.line(Line::new("While downloading", lat(Phase::Download)).color(pal.accent).width(2.0));
                        plot.line(Line::new("While uploading", lat(Phase::Upload)).color(pal.good).width(2.0));
                    });
            });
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
        ui.columns(4, |cols| {
            ui::stat_tile(
                &mut cols[0],
                icon::DOWNLOAD_SIMPLE,
                "Download",
                &mbit(r.download_mbps),
                "Steady speed after ramp-up",
                Level::Neutral,
            );
            ui::stat_tile(
                &mut cols[1],
                icon::UPLOAD_SIMPLE,
                "Upload",
                &mbit(r.upload_mbps),
                "Steady speed after ramp-up",
                Level::Neutral,
            );
            ui::stat_tile(
                &mut cols[2],
                icon::TIMER,
                "Ping",
                &ms(r.idle_ms),
                "To 1.1.1.1 with the line idle",
                Level::Neutral,
            );
            ui::stat_tile(
                &mut cols[3],
                icon::WAVE_SINE,
                "Lag under load",
                r.grade.map(|g| g.label()).unwrap_or("–"),
                &r.added_ms
                    .map(|a| format!("+{a:.0} ms while busy"))
                    .unwrap_or_else(|| "Not measured".into()),
                grade_level,
            );
        });
        if let Some(g) = r.grade {
            ui.add_space(4.0);
            ui::info_bar(ui, grade_level, "", g.advice());
        }
        for note in &r.notes {
            ui::info_bar(ui, Level::Caution, "", note);
        }
        ui::caption(
            ui,
            &format!(
                "Used {}{}",
                format_bytes(r.bytes_used),
                if r.cancelled { ", stopped early" } else { "" }
            ),
        );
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
        if status.location_blocked && ui::button(ui, icon::MAP_PIN, "Open location settings").clicked() {
            widgets::open_settings("ms-settings:privacy-location");
        }
        if !status.networks.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Channel use around you ({} networks heard)", status.networks.len())).color(pal.text2));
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
            let bars = |band: Band| {
                shown(band)
                    .iter()
                    .enumerate()
                    .map(|(i, l)| {
                        let color = if Some(l.channel) == own && own_band == Some(band) {
                            pal.accent
                        } else {
                            pal.text3
                        };
                        Bar::new(i as f64, l.score)
                            .name(format!("Channel {}", l.channel))
                            .fill(color)
                            .width(0.6)
                    })
                    .collect::<Vec<_>>()
            };
            let labels = |band: Band| shown(band).iter().map(|l| l.channel).collect::<Vec<_>>();
            ui.columns(2, |cols| {
                for (col, band) in cols.iter_mut().zip([Band::Ghz2_4, Band::Ghz5]) {
                    let names = labels(band);
                    Plot::new(format!("channels-{band:?}"))
                        .height(110.0)
                        .allow_drag(false)
                        .allow_zoom(false)
                        .allow_scroll(false)
                        .show_grid(false)
                        .include_y(0.0)
                        .y_axis_label(band.label())
                        .x_axis_formatter(move |m, _| {
                            names
                                .get(m.value as usize)
                                .filter(|_| m.value.fract() == 0.0)
                                .map(|c| c.to_string())
                                .unwrap_or_default()
                        })
                        .show(col, |plot| plot.bar_chart(BarChart::new(band.label(), bars(band))));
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
                start = ui::button(ui, icon::PULSE, "Test for 15 seconds").clicked();
                ui::secondary(
                    ui,
                    "Pings the router and the internet at the same time, then says where the loss and lag start.",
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
                bench = ui::button(ui, icon::LIGHTNING, "Compare DNS servers").clicked();
                ui::secondary(
                    ui,
                    "Your current DNS against five public ones: speed, reliability, and whether typos get sent to ad pages.",
                );
            });
        }
        if let Some(rows) = n.dns.done() {
            ui.add_space(8.0);
            TableBuilder::new(ui)
                .id_salt("dns")
                .striped(true)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::initial(200.0))
                .column(Column::initial(110.0))
                .column(Column::initial(110.0))
                .column(Column::initial(90.0))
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
    let pal = p();
    let registry = Arc::clone(&n.settings);
    let mut preview: Option<&'static str> = None;
    let mut apply = false;
    const CLOUDFLARE: [(&str, &str); 3] = [
        ("dns-cloudflare", "None"),
        ("dns-cloudflare-malware", "Block malware"),
        ("dns-cloudflare-family", "Block malware and adult content"),
    ];
    for action in registry.iter() {
        let id = action.id();
        // Cloudflare's filtered variants share its row, picked from a list.
        if CLOUDFLARE[1..].iter().any(|c| c.0 == id) {
            continue;
        }
        let (id, action) = if id == CLOUDFLARE[0].0 {
            let chosen = CLOUDFLARE[n.cloudflare_filter.min(2)].0;
            (chosen, registry.iter().find(|a| a.id() == chosen).unwrap_or(action))
        } else {
            (id, action)
        };
        let glyph = match id {
            "network-reset" => icon::ARROW_COUNTER_CLOCKWISE,
            "dns-restore" => icon::CLOCK_COUNTER_CLOCKWISE,
            "dns-automatic" => icon::WIFI_HIGH,
            _ => icon::GLOBE,
        };
        let title = if id.starts_with(CLOUDFLARE[0].0) {
            "Use Cloudflare DNS"
        } else {
            action.title()
        };
        ui::settings_row(ui, glyph, title, action.description(), |ui| {
            let busy = n.setting_job.is_running();
            if ui::button_enabled(ui, !busy, icon::EYE, "Preview").clicked() {
                preview = Some(id);
            }
            if id.starts_with(CLOUDFLARE[0].0) {
                let before = n.cloudflare_filter;
                egui::ComboBox::from_id_salt("cloudflare-filter")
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
                ui.label(RichText::new("1.1.1.1 for Families").small().color(p().text2));
            }
        });
        ui.add_space(4.0);
        if n.setting != Some(id) {
            continue;
        }
        // The result of the last preview or run, right under its row.
        if n.setting_job.is_running() {
            ui::working(ui, "Working…");
        } else if let Some(r) = n.setting_job.done() {
            let level = match r.status {
                Status::Success => Level::Good,
                Status::Skipped => Level::Info,
                Status::Warning => Level::Caution,
                Status::Failed => Level::Bad,
            };
            ui.indent(id, |ui| {
                ui::info_bar(ui, level, "", &r.detail);
                for c in &r.changes {
                    ui.label(
                        RichText::new(format!("{}  {}: {}", icon::ARROW_RIGHT, c.target, c.what))
                            .small()
                            .color(pal.text2),
                    );
                }
                if r.mode == Mode::Preview && r.status == Status::Success {
                    ui.horizontal(|ui| {
                        let risky = action.risk() == Risk::ByNameOnly;
                        if risky {
                            ui::checkbox(ui, &mut n.accept_reset, true);
                            ui.label(
                                RichText::new("I understand this cannot be undone from here")
                                    .small()
                                    .color(pal.text2),
                            );
                        }
                        let ok = is_admin && (!risky || n.accept_reset);
                        apply = ui::primary_enabled(ui, ok, icon::CHECK, "Apply")
                            .on_disabled_hover_text(if is_admin {
                                "Tick the box first."
                            } else {
                                "Needs administrator rights: use Restart as admin in the sidebar."
                            })
                            .clicked();
                    });
                }
                if r.restart_required && r.mode == Mode::Apply {
                    ui::caption(ui, "Restart the PC to finish.");
                }
            });
            ui.add_space(6.0);
        }
    }
    let ctx = ActionContext::new(is_admin);
    if let Some(id) = preview {
        n.setting = Some(id);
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

fn tools(n: &mut Network, ui: &mut Ui) {
    let pal = p();
    ui::section(ui, "Tools");
    let mut run_trace = false;
    let mut run_mtu = false;
    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Route to").color(pal.text2));
            ui.add(egui::TextEdit::singleline(&mut n.trace_target).desired_width(160.0));
            run_trace = ui::button_enabled(ui, !n.trace.is_running(), icon::PATH, "Trace route").clicked();
            run_mtu = ui::button_enabled(ui, !n.mtu.is_running(), icon::RULER, "Largest packet size").clicked();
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
