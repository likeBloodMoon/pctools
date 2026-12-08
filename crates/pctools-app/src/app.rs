//! Application state, navigation and the shared chrome around each page.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;

use pctools_core::health::{HealthReport, ReportOptions, build_report};
use pctools_core::log::Logger;
use pctools_core::usage::{DiskUsage, ScanProgress};
use pctools_win::WindowsProbe;

use crate::job::Job;
use crate::pages;
use crate::theme::{self, ThemeChoice, p};
use crate::ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Storage,
    Health,
    Maintenance,
    Network,
    Diagnose,
    Repair,
    Software,
    Tweaks,
    History,
    Log,
}

impl Page {
    pub const ALL: [Page; 11] = [
        Page::Dashboard,
        Page::Storage,
        Page::Health,
        Page::Maintenance,
        Page::Diagnose,
        Page::Repair,
        Page::Network,
        Page::Tweaks,
        Page::Software,
        Page::History,
        Page::Log,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Page::Dashboard => "Dashboard",
            Page::Storage => "Storage",
            Page::Health => "Health",
            Page::Maintenance => "Maintenance",
            Page::Network => "Network",
            Page::Diagnose => "Diagnose",
            Page::Repair => "Repair",
            Page::Software => "Software",
            Page::Tweaks => "Tweaks",
            Page::History => "History",
            Page::Log => "Log",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Page::Dashboard => icon::HOUSE,
            Page::Storage => icon::HARD_DRIVES,
            Page::Health => icon::HEARTBEAT,
            Page::Maintenance => icon::BROOM,
            Page::Network => icon::WIFI_HIGH,
            Page::Diagnose => icon::STETHOSCOPE,
            Page::Repair => icon::WRENCH,
            Page::Software => icon::PACKAGE,
            Page::Tweaks => icon::SLIDERS_HORIZONTAL,
            Page::History => icon::CLOCK_COUNTER_CLOCKWISE,
            Page::Log => icon::SCROLL,
        }
    }

    fn from_name(name: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.title().eq_ignore_ascii_case(name))
    }
}

pub struct LaunchOptions {
    pub theme: ThemeChoice,
    pub page: Page,
}

impl LaunchOptions {
    /// `--theme system|light|dark` and `--page <name>`.
    pub fn from_args(args: &[String]) -> Self {
        let mut options = LaunchOptions {
            theme: ThemeChoice::System,
            page: Page::Dashboard,
        };
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--theme" => {
                    options.theme = match args.get(i + 1).map(|t| t.to_ascii_lowercase()).as_deref() {
                        Some("light") => ThemeChoice::Light,
                        Some("dark") => ThemeChoice::Dark,
                        _ => ThemeChoice::System,
                    }
                }
                "--page" => {
                    if let Some(page) = args.get(i + 1).and_then(|p| Page::from_name(p)) {
                        options.page = page;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        options
    }
}

pub struct ScanState {
    pub path: String,
    pub progress: Arc<ScanProgress>,
    pub job: Job<Result<DiskUsage, String>>,
    /// The previous result, kept on screen while the next scan runs so the
    /// page doesn't collapse and lose its scroll position.
    pub previous: Option<DiskUsage>,
}

pub struct PcToolsApp {
    pub page: Page,
    /// The page the entrance animation last played for.
    entered: Option<Page>,
    pub theme: ThemeChoice,
    pub is_admin: bool,
    pub logger: Arc<Logger>,
    pub health: Job<HealthReport>,
    pub scan: ScanState,
    pub maintenance: crate::maintenance::Maintenance,
    pub network: crate::network::Network,
    pub tweaks: crate::tweaks::TweaksPage,
    pub repair: crate::repair::RepairPage,
    pub software: crate::software::SoftwarePage,
    pub history: crate::history::HistoryPage,
    pub diagnose: crate::diagnose::DiagnosePage,
    pub winspace: crate::winspace::WinSpace,
    /// Drive space and wear over time, reread after each health check.
    pub disk_history: Vec<pctools_core::diskhistory::Sample>,
    disk_history_for: Option<chrono::DateTime<chrono::Local>>,
    /// Where the last exported report went, or why it could not be saved.
    pub saved_report: Option<Result<PathBuf, String>>,
    pub status: Option<String>,
}

impl PcToolsApp {
    pub fn new(cc: &eframe::CreationContext<'_>, options: LaunchOptions) -> Self {
        Self::with_context(&cc.egui_ctx, options)
    }

    pub fn with_context(ctx: &egui::Context, options: LaunchOptions) -> Self {
        theme::install_fonts(ctx);
        theme::apply(ctx, options.theme);
        // egui moves 40 points per wheel notch whatever Windows is set to,
        // which felt slow next to other apps. Browsers move about 33 px per
        // line of the Windows setting (100 px at the default of 3).
        let lines = pctools_win::appearance::wheel_scroll_lines() as f32;
        ctx.options_mut(|o| o.input_options.line_scroll_speed = lines * 33.0);
        let logger = Arc::new(if crate::demo::enabled() {
            Logger::new().with_journal(Some(crate::demo::journal()))
        } else {
            Logger::new()
        });
        let is_admin = pctools_win::is_elevated();
        logger.info(format!(
            "PC Tools {} started{}",
            pctools_core::VERSION,
            if is_admin { " as administrator" } else { "" }
        ));

        let default_scan = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .map(|p| p.display().to_string())
            .unwrap_or_default();

        let mut app = Self {
            page: options.page,
            entered: None,
            theme: options.theme,
            is_admin,
            logger,
            health: Job::Idle,
            scan: ScanState {
                path: default_scan,
                progress: Arc::new(ScanProgress::default()),
                job: Job::Idle,
                previous: None,
            },
            maintenance: crate::maintenance::Maintenance::new(),
            network: crate::network::Network::new(),
            tweaks: crate::tweaks::TweaksPage::new(),
            repair: crate::repair::RepairPage::new(),
            software: crate::software::SoftwarePage::new(),
            history: crate::history::HistoryPage::default(),
            diagnose: crate::diagnose::DiagnosePage::default(),
            winspace: crate::winspace::WinSpace::default(),
            disk_history: Vec::new(),
            disk_history_for: None,
            saved_report: None,
            status: None,
        };
        // The dashboard opens with a fresh report: it is read-only and safe.
        app.refresh_health(ctx);
        app
    }

    pub fn refresh_health(&mut self, ctx: &egui::Context) {
        if self.health.is_running() {
            return;
        }
        self.logger.info("Building health report");
        let logger = Arc::clone(&self.logger);
        self.health = Job::spawn(ctx, move || {
            let report = if crate::demo::enabled() {
                build_report(&crate::demo::DemoProbe, &ReportOptions::default())
            } else {
                build_report(&WindowsProbe, &ReportOptions::default())
            };
            if !crate::demo::enabled() {
                let sample = pctools_core::diskhistory::Sample::from_report(&report);
                if let Err(e) = pctools_core::diskhistory::History::at(pctools_core::diskhistory::History::default_path()).record(&sample) {
                    logger.warn(format!("Disk history not saved: {e}"));
                }
            }
            logger.info(format!(
                "Health report: score {} ({}), {}, {} of {} checks read, {} ms",
                report.score,
                report.grade.label(),
                pctools_core::format::count(report.findings.len() as u64, "finding"),
                report.sections_read,
                report.sections_total,
                report.duration_ms
            ));
            for u in &report.unavailable {
                logger.warn(format!("{} unavailable: {}", u.section, u.error));
            }
            report
        });
    }

    pub fn relaunch_as_admin(&mut self) {
        let theme = match self.theme {
            ThemeChoice::System => "system",
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
        };
        match pctools_win::relaunch_as_admin(&format!("--page {} --theme {theme}", self.page.title())) {
            Ok(()) => {
                self.logger.info("Restarting as administrator");
                std::process::exit(0);
            }
            Err(error) => {
                self.logger.warn(format!("{error:#}"));
                self.status = Some(format!("{error:#}"));
            }
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let logo = crate::theme::logo(ui.ctx());
            ui.add(egui::Image::new((logo.id(), egui::vec2(22.0, 22.0))));
            ui.add_space(2.0);
            ui.label(RichText::new("PC Tools").font(theme::semibold(15.0)).color(pal.text));
        });
        ui.add_space(14.0);

        let mut selected = None;
        for page in Page::ALL {
            if page == Page::History {
                ui.add_space(4.0);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
                ui.painter()
                    .hline(rect.x_range().shrink(8.0), rect.center().y, egui::Stroke::new(1.0, pal.divider));
                ui.add_space(4.0);
            }
            let r = ui::nav_item(ui, page.icon(), page.title(), self.page == page);
            if self.page == page {
                selected = Some(r.rect);
            }
            if r.clicked() {
                self.page = page;
            }
        }
        // The accent pill slides to the selected page, stretching on the way.
        if let Some(rect) = selected {
            let y = crate::motion::follow(ui.ctx(), egui::Id::unique("nav-pill"), rect.center().y, crate::motion::NORMAL);
            let stretch = ((y - rect.center().y).abs() * 0.35).min(22.0);
            let pill = egui::Rect::from_center_size(egui::pos2(rect.left() + 1.5, y), egui::vec2(3.0, 16.0 + stretch));
            ui.painter().rect_filled(pill, egui::CornerRadius::same(2), pal.accent_text);
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(RichText::new(format!("v{}", pctools_core::VERSION)).small().color(pal.text3));
            });
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let before = self.theme;
                egui::ComboBox::from_id_salt("theme")
                    .selected_text(match self.theme {
                        ThemeChoice::System => format!("{}  Windows default", icon::DESKTOP),
                        ThemeChoice::Light => format!("{}  Light", icon::SUN),
                        ThemeChoice::Dark => format!("{}  Dark", icon::MOON),
                    })
                    .width(ui.available_width() - 10.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.theme, ThemeChoice::System, format!("{}  Windows default", icon::DESKTOP));
                        ui.selectable_value(&mut self.theme, ThemeChoice::Light, format!("{}  Light", icon::SUN));
                        ui.selectable_value(&mut self.theme, ThemeChoice::Dark, format!("{}  Dark", icon::MOON));
                    });
                if self.theme != before {
                    theme::apply(ui.ctx(), self.theme);
                }
            });
            ui.add_space(2.0);
            if self.is_admin {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!("{}  Running as administrator", icon::SHIELD_CHECK))
                            .small()
                            .color(pal.good),
                    );
                });
            } else if self.maintenance.job.is_running()
                || self.maintenance.schedules.busy()
                || self.network.busy()
                || self.tweaks.busy()
                || self.repair.busy()
                || self.software.busy()
                || self.history.busy()
            {
                // Restarting now would leave a paused service or Explorer stopped.
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!("{}  Restart as admin after this run", icon::SHIELD_STAR))
                            .small()
                            .color(pal.text3),
                    );
                });
            } else if ui::nav_item(ui, icon::SHIELD_STAR, "Restart as admin", false)
                .on_hover_text("System cleanup locations, BitLocker status, disk wear and battery capacity need administrator rights.")
                .clicked()
            {
                self.relaunch_as_admin();
            }
        });
    }
}

impl eframe::App for PcToolsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}

impl PcToolsApp {
    /// One frame of the whole window.
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        self.health.poll();
        if let Some(r) = self.health.done()
            && self.disk_history_for != Some(r.generated)
        {
            self.disk_history_for = Some(r.generated);
            self.disk_history = if crate::demo::enabled() {
                crate::demo::disk_history()
            } else {
                pctools_core::diskhistory::History::at(pctools_core::diskhistory::History::default_path()).read()
            };
        }
        self.scan.job.poll();
        self.maintenance.job.poll();
        if self.health.is_running()
            || self.scan.job.is_running()
            || self.maintenance.job.is_running()
            || self.network.busy()
            || self.tweaks.busy()
            || self.repair.busy()
            || self.software.busy()
            || self.history.busy()
            || self.maintenance.schedules.busy()
        {
            // Keep spinners and counters moving at 30 frames a second; a
            // frame costs about a millisecond.
            ui.ctx().request_repaint_after(crate::motion::TICK);
        }
        let pal = p();

        egui::Panel::left("nav")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(232.0)
            .frame(egui::Frame::new().fill(pal.base).inner_margin(egui::Margin::symmetric(6, 4)))
            .show(ui, |ui| self.sidebar(ui));

        if let Some(status) = self.status.clone() {
            egui::Panel::bottom("status")
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(pal.base).inner_margin(10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui::info_bar(ui, ui::Level::Caution, "", &status);
                    });
                    if ui.small_button("Dismiss").clicked() {
                        self.status = None;
                    }
                });
        }

        if crate::demo::enabled() {
            egui::Panel::top("demo")
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(pal.base).inner_margin(egui::Margin::symmetric(28, 8)))
                .show(ui, |ui| {
                    ui::info_bar(
                        ui,
                        ui::Level::Caution,
                        "Demo data",
                        "This debug build is showing sample data (PCTOOLS_DEMO=1), not this PC.",
                    );
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.base))
            .show(ui, |ui| {
                // Each page enters with a short fade and rise, and keeps its
                // own scroll position.
                if self.entered != Some(self.page) {
                    self.entered = Some(self.page);
                    crate::motion::new_page_visit(ui.ctx());
                }
                let enter = crate::motion::intro(ui.ctx(), egui::Id::unique("page-enter"), crate::motion::NORMAL);
                egui::ScrollArea::vertical()
                    .id_salt(self.page.title())
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Starts part-way visible, so the page is readable
                        // straight after the click while it settles in.
                        ui.multiply_opacity(0.35 + 0.65 * enter);
                        // A readable column that grows with the window up to
                        // 1440 px, then stays centred, with wider margins on
                        // big screens.
                        let full = ui.available_width();
                        let margin = (full * 0.03).clamp(24.0, 56.0);
                        let width = (full - 2.0 * margin).min(1440.0);
                        ui.horizontal(|ui| {
                            ui.add_space(((full - width) / 2.0).max(margin));
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                ui.add_space(24.0 + 14.0 * (1.0 - enter));
                                ui::set_page_glyph(ui.ctx(), self.page.icon());
                                match self.page {
                                    Page::Dashboard => pages::dashboard(self, ui),
                                    Page::Storage => pages::storage(self, ui),
                                    Page::Health => pages::health(self, ui),
                                    Page::Diagnose => {
                                        let health = self.health.done();
                                        let go = crate::diagnose::page(&mut self.diagnose, ui, self.is_admin, health);
                                        match go {
                                            Some(pctools_core::guide::Go::Health) => self.page = Page::Health,
                                            Some(pctools_core::guide::Go::Storage) => self.page = Page::Storage,
                                            Some(pctools_core::guide::Go::Maintenance) => self.page = Page::Maintenance,
                                            Some(pctools_core::guide::Go::Repair) => self.page = Page::Repair,
                                            Some(pctools_core::guide::Go::Software) => {
                                                self.software.show_updates();
                                                self.page = Page::Software;
                                            }
                                            Some(pctools_core::guide::Go::StartupApps) => {
                                                self.tweaks.show_startup();
                                                self.page = Page::Tweaks;
                                            }
                                            _ => {}
                                        }
                                    }
                                    Page::History => {
                                        let logger = Arc::clone(&self.logger);
                                        crate::history::page(&mut self.history, ui, self.is_admin, &logger);
                                    }
                                    Page::Log => pages::log(self, ui),
                                    Page::Maintenance => {
                                        let logger = Arc::clone(&self.logger);
                                        if crate::maintenance::page(&mut self.maintenance, ui, self.is_admin, &logger) {
                                            // Disk space changed; refresh the numbers everywhere.
                                            self.refresh_health(ui.ctx());
                                        }
                                    }
                                    Page::Network => {
                                        let logger = Arc::clone(&self.logger);
                                        crate::network::page(&mut self.network, ui, self.is_admin, &logger);
                                    }
                                    Page::Tweaks => {
                                        let logger = Arc::clone(&self.logger);
                                        crate::tweaks::page(&mut self.tweaks, ui, self.is_admin, &logger);
                                    }
                                    Page::Repair => {
                                        let logger = Arc::clone(&self.logger);
                                        crate::repair::page(&mut self.repair, ui, self.is_admin, &logger);
                                    }
                                    Page::Software => {
                                        let logger = Arc::clone(&self.logger);
                                        crate::software::page(&mut self.software, ui, self.is_admin, &logger);
                                    }
                                }
                                ui.add_space(32.0);
                            });
                        });
                    });
            });
        ui::help_window(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn launch_options() {
        let o = LaunchOptions::from_args(&[]);
        assert_eq!(o.theme, ThemeChoice::System);
        assert_eq!(o.page, Page::Dashboard);
        let o = LaunchOptions::from_args(&args(&["--theme", "Light", "--page", "storage"]));
        assert_eq!(o.theme, ThemeChoice::Light);
        assert_eq!(o.page, Page::Storage);
        let o = LaunchOptions::from_args(&args(&["--theme", "dark"]));
        assert_eq!(o.theme, ThemeChoice::Dark);
        // Unknown values fall back instead of failing to start.
        let o = LaunchOptions::from_args(&args(&["--page", "nope", "--theme"]));
        assert_eq!(o.page, Page::Dashboard);
        assert_eq!(o.theme, ThemeChoice::System);
    }

    #[test]
    fn every_page_has_a_unique_title_and_an_icon() {
        let mut titles: Vec<_> = Page::ALL.iter().map(|p| p.title()).collect();
        titles.sort();
        titles.dedup();
        assert_eq!(titles.len(), Page::ALL.len());
        assert!(Page::ALL.iter().all(|p| !p.icon().is_empty()));
    }
}

#[cfg(test)]
mod frame_times {
    use std::time::{Duration, Instant};

    use eframe::egui;

    use super::{LaunchOptions, Page, PcToolsApp};
    use crate::theme::ThemeChoice;

    /// Draws every page headlessly at 1920x1080 and prints how long a frame
    /// takes: layout, then tessellation. Run with
    /// `PCTOOLS_DEMO=1 cargo test -p pctools-app frame_times -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn every_page() {
        let ctx = egui::Context::default();
        let mut app = PcToolsApp::with_context(
            &ctx,
            LaunchOptions {
                theme: ThemeChoice::Dark,
                page: Page::Dashboard,
            },
        );
        // A long session: a log of a few thousand lines.
        for i in 0..3000 {
            app.logger
                .info(format!("Scanned C:\\Users\\demo\\folder {i}: 1.2 GB in 4000 files, 812 ms"));
        }
        let mut time = 0.0;
        let mut frame = |app: &mut PcToolsApp, pointer: egui::Pos2| {
            time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0))),
                time: Some(time),
                events: vec![egui::Event::PointerMoved(pointer)],
                ..Default::default()
            };
            let t = Instant::now();
            let mut out = ctx.run_ui(input, |ui| app.draw(ui));
            out.textures_delta.clear();
            let layout = t.elapsed();
            let t = Instant::now();
            let meshes = ctx.tessellate(out.shapes, out.pixels_per_point);
            (layout, t.elapsed(), meshes.len())
        };
        // The first visit to each page, where lazy work would show up.
        for round in ["first visit", "second"] {
            println!("{:<12} {:>9} {:>9}", round, "frame 1", "worst");
            for page in Page::ALL {
                app.page = page;
                let mut first = Duration::ZERO;
                let mut worst = Duration::ZERO;
                for i in 0..30 {
                    let (l, t, _) = frame(&mut app, egui::pos2(900.0, 500.0));
                    if i == 0 {
                        first = l + t;
                    }
                    worst = worst.max(l + t);
                    std::thread::sleep(Duration::from_millis(5));
                }
                println!(
                    "{:<12} {:>7.2}ms {:>7.2}ms",
                    page.title(),
                    first.as_secs_f64() * 1e3,
                    worst.as_secs_f64() * 1e3
                );
            }
        }
        println!("{:<12} {:>9} {:>9} {:>7}", "page", "layout", "tessel.", "meshes");
        for page in Page::ALL {
            app.page = page;
            for _ in 0..40 {
                frame(&mut app, egui::pos2(900.0, 500.0));
            }
            let (mut layout, mut tess, mut meshes) = (Duration::ZERO, Duration::ZERO, 0);
            const N: u32 = 60;
            for i in 0..N {
                let (l, t, m) = frame(&mut app, egui::pos2(600.0 + i as f32 * 10.0, 400.0));
                layout += l;
                tess += t;
                meshes = m;
            }
            println!(
                "{:<12} {:>7.2}ms {:>7.2}ms {:>7}",
                page.title(),
                (layout / N).as_secs_f64() * 1e3,
                (tess / N).as_secs_f64() * 1e3,
                meshes
            );
        }
    }
}
