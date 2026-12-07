//! Application state, navigation and the shared chrome around each page.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, RichText};

use pctools_core::health::{HealthReport, ReportOptions, build_report};
use pctools_core::log::Logger;
use pctools_core::usage::{DiskUsage, ScanProgress};
use pctools_win::WindowsProbe;

use crate::job::Job;
use crate::pages;
use crate::widgets;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Storage,
    Health,
    Maintenance,
    Network,
    Software,
    Preferences,
    Log,
}

impl Page {
    pub const ALL: [Page; 8] = [
        Page::Dashboard,
        Page::Storage,
        Page::Health,
        Page::Maintenance,
        Page::Network,
        Page::Software,
        Page::Preferences,
        Page::Log,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Page::Dashboard => "Dashboard",
            Page::Storage => "Storage",
            Page::Health => "Health",
            Page::Maintenance => "Maintenance",
            Page::Network => "Network",
            Page::Software => "Software",
            Page::Preferences => "Preferences",
            Page::Log => "Log",
        }
    }

    /// The version a page arrives in, if it is not here yet.
    pub fn arrives_in(self) -> Option<&'static str> {
        match self {
            Page::Network => Some("v0.3"),
            Page::Preferences => Some("v0.4"),
            Page::Software => Some("v0.6"),
            _ => None,
        }
    }

    fn from_name(name: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.title().eq_ignore_ascii_case(name))
    }
}

pub struct LaunchOptions {
    pub light: bool,
    pub page: Page,
}

impl LaunchOptions {
    /// `--theme light|dark` and `--page <name>`, as `Start-PCTools` took them.
    pub fn from_args(args: &[String]) -> Self {
        let mut options = LaunchOptions {
            light: false,
            page: Page::Dashboard,
        };
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--theme" => options.light = args.get(i + 1).is_some_and(|t| t.eq_ignore_ascii_case("light")),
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
}

pub struct PcToolsApp {
    pub page: Page,
    pub light: bool,
    pub is_admin: bool,
    pub logger: Arc<Logger>,
    pub health: Job<HealthReport>,
    pub scan: ScanState,
    pub maintenance: crate::maintenance::Maintenance,
    pub status: Option<String>,
}

impl PcToolsApp {
    pub fn new(cc: &eframe::CreationContext<'_>, options: LaunchOptions) -> Self {
        widgets::install_style(&cc.egui_ctx, options.light);
        let logger = Arc::new(Logger::new());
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
            light: options.light,
            is_admin,
            logger,
            health: Job::Idle,
            scan: ScanState {
                path: default_scan,
                progress: Arc::new(ScanProgress::default()),
                job: Job::Idle,
            },
            maintenance: crate::maintenance::Maintenance::new(),
            status: None,
        };
        // The dashboard opens with a fresh report: it is read-only and safe.
        app.refresh_health(&cc.egui_ctx);
        app
    }

    pub fn refresh_health(&mut self, ctx: &egui::Context) {
        if self.health.is_running() {
            return;
        }
        self.logger.info("Building health report");
        let logger = Arc::clone(&self.logger);
        self.health = Job::spawn(ctx, move || {
            let report = build_report(&WindowsProbe, &ReportOptions::default());
            logger.info(format!(
                "Health report: score {} ({}), {} finding(s), {} of {} checks read, {} ms",
                report.score,
                report.grade.label(),
                report.findings.len(),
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
        let page = self.page.title();
        let theme = if self.light { "light" } else { "dark" };
        match pctools_win::relaunch_as_admin(&format!("--page {page} --theme {theme}")) {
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
        ui.add_space(14.0);
        ui.label(RichText::new("PC Tools").size(22.0).strong());
        ui.label(RichText::new(format!("v{}", pctools_core::VERSION)).small().weak());
        ui.add_space(18.0);

        for page in Page::ALL {
            let selected = self.page == page;
            let label = match page.arrives_in() {
                Some(version) => RichText::new(format!("{}   {version}", page.title())).weak(),
                None => RichText::new(page.title()),
            };
            let button = egui::Button::selectable(selected, label).min_size(egui::vec2(ui.available_width(), 32.0));
            if ui.add(button).clicked() {
                self.page = page;
            }
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.add_space(12.0);
            let theme_label = if self.light { "Dark theme" } else { "Light theme" };
            if ui.button(theme_label).clicked() {
                self.light = !self.light;
                widgets::install_style(ui.ctx(), self.light);
            }
            if self.is_admin {
                ui.label(RichText::new("Running as administrator").small().color(widgets::GOOD));
            } else if ui
                .button("Restart as admin")
                .on_hover_text("BitLocker status, disk wear and battery capacity need administrator rights to read.")
                .clicked()
            {
                self.relaunch_as_admin();
            }
        });
    }
}

impl eframe::App for PcToolsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.health.poll();
        self.scan.job.poll();
        self.maintenance.job.poll();
        if self.health.is_running() || self.scan.job.is_running() || self.maintenance.job.is_running() {
            // Keep spinners and scan counters moving.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }

        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(200.0)
            .show(ui, |ui| self.sidebar(ui));

        if let Some(status) = self.status.clone() {
            egui::Panel::bottom("status").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(status).color(widgets::WARN));
                    if ui.small_button("Dismiss").clicked() {
                        self.status = None;
                    }
                });
            });
        }

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(8.0);
                match self.page {
                    Page::Dashboard => pages::dashboard(self, ui),
                    Page::Storage => pages::storage(self, ui),
                    Page::Health => pages::health(self, ui),
                    Page::Log => pages::log(self, ui),
                    Page::Maintenance => {
                        let logger = Arc::clone(&self.logger);
                        if crate::maintenance::page(&mut self.maintenance, ui, self.is_admin, &logger) {
                            // Disk space changed; refresh the numbers everywhere.
                            self.refresh_health(ui.ctx());
                        }
                    }
                    other => pages::coming_soon(ui, other),
                }
            });
        });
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
        assert!(!o.light);
        assert_eq!(o.page, Page::Dashboard);
        let o = LaunchOptions::from_args(&args(&["--theme", "Light", "--page", "storage"]));
        assert!(o.light);
        assert_eq!(o.page, Page::Storage);
        // Unknown values fall back instead of failing to start.
        let o = LaunchOptions::from_args(&args(&["--page", "nope", "--theme"]));
        assert_eq!(o.page, Page::Dashboard);
        assert!(!o.light);
    }

    #[test]
    fn every_page_has_a_unique_title() {
        let mut titles: Vec<_> = Page::ALL.iter().map(|p| p.title()).collect();
        titles.sort();
        titles.dedup();
        assert_eq!(titles.len(), Page::ALL.len());
    }
}
