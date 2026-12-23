//! Application state, navigation and the shared chrome around each page.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;

use pctools_core::health::{HealthReport, ReportOptions, Severity, build_report};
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
    /// In the sidebar only when PC Tools runs from a stick.
    Technician,
}

impl Page {
    pub const ALL: [Page; 12] = [
        Page::Dashboard,
        Page::Health,
        Page::Diagnose,
        Page::Network,
        Page::Storage,
        Page::Maintenance,
        Page::Repair,
        Page::Tweaks,
        Page::Software,
        Page::History,
        Page::Log,
        Page::Technician,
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
            Page::Technician => "Technician",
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
            Page::Technician => icon::USB,
        }
    }

    /// The heading in the sidebar above the first page of a group: pages
    /// that mostly look, pages that mostly change, and what was done.
    fn group(self) -> Option<&'static str> {
        match self {
            Page::Health => Some("Check"),
            Page::Maintenance => Some("Change"),
            Page::History => Some("Record"),
            _ => None,
        }
    }

    pub fn from_name(name: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.title().eq_ignore_ascii_case(name))
    }
}

pub struct LaunchOptions {
    pub theme: ThemeChoice,
    pub page: Page,
}

impl LaunchOptions {
    /// `--theme system|light|dark` and `--page <name>`, over what was
    /// remembered from the last run.
    pub fn from_args(args: &[String], remembered: &crate::settings::Settings) -> Self {
        let mut options = LaunchOptions {
            theme: remembered.theme,
            page: remembered.page,
        };
        for pair in args.windows(2) {
            match pair[0].as_str() {
                "--theme" => options.theme = ThemeChoice::from_name(&pair[1]).unwrap_or(ThemeChoice::System),
                "--page" => options.page = Page::from_name(&pair[1]).unwrap_or(options.page),
                _ => {}
            }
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
    /// The page last scrolled into view in the sidebar's list.
    nav_revealed: Option<Page>,
    /// The window's size when not maximized, and whether it is, kept for
    /// the next run.
    window: ([f32; 2], bool),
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
    pub technician: crate::technician::TechnicianPage,
    pub diagnose: crate::diagnose::DiagnosePage,
    pub winspace: crate::winspace::WinSpace,
    pub drives: crate::drives::Drives,
    pub duplicates: crate::duplicates_view::DuplicatesView,
    /// Ctrl+K.
    search: crate::search::Search,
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
        // Rows and the sidebar measure what they hold and lay out again
        // when it changed. A new page or window size can need that twice
        // (the sidebar, then the page's rows); a third pass lets the frame
        // settle before it is shown. A settled frame takes one pass.
        ctx.options_mut(|o| o.max_passes = std::num::NonZeroUsize::MIN.saturating_add(2));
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
            nav_revealed: None,
            window: (crate::settings::Settings::load().size, false),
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
            technician: crate::technician::TechnicianPage::default(),
            diagnose: crate::diagnose::DiagnosePage::default(),
            winspace: crate::winspace::WinSpace::default(),
            drives: crate::drives::Drives::default(),
            duplicates: crate::duplicates_view::DuplicatesView::new(),
            search: crate::search::Search::default(),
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
        let args = format!("--page {} --theme {}", self.page.title(), self.theme.name());
        match pctools_win::relaunch_as_admin(&args) {
            Ok(()) => {
                self.logger.info("Restarting as administrator");
                self.remember();
                std::process::exit(0);
            }
            Err(error) => {
                self.logger.warn(format!("{error:#}"));
                self.status = Some(format!("{error:#}"));
            }
        }
    }

    /// The navigation mark for a page: its work in progress, or what on it
    /// wants a look.
    fn mark(&self, page: Page) -> ui::NavMark {
        let busy = match page {
            Page::Dashboard | Page::Health => self.health.is_running(),
            Page::Storage => self.scan.job.is_running() || self.drives.busy() || self.duplicates.busy(),
            Page::Maintenance => self.maintenance.job.is_running() || self.maintenance.schedules.busy(),
            Page::Diagnose => self.diagnose.busy(),
            Page::Repair => self.repair.busy(),
            Page::Network => self.network.busy(),
            Page::Tweaks => self.tweaks.busy(),
            Page::Software => self.software.busy(),
            Page::History => self.history.busy(),
            Page::Log => false,
            Page::Technician => self.technician.busy(),
        };
        if busy {
            return ui::NavMark::Busy;
        }
        match page {
            Page::Dashboard => {
                let Some(report) = self.health.done() else {
                    return ui::NavMark::None;
                };
                let count = |s| report.findings.iter().filter(|f| f.severity == s).count();
                match (count(Severity::Critical), count(Severity::Warning)) {
                    (0, 0) => ui::NavMark::None,
                    (0, n) => ui::NavMark::Count(n, ui::Level::Caution),
                    (c, n) => ui::NavMark::Count(c + n, ui::Level::Bad),
                }
            }
            Page::Software => match self.software.waiting_updates() {
                Some(n) if n > 0 => ui::NavMark::Count(n, ui::Level::Info),
                _ => ui::NavMark::None,
            },
            _ => ui::NavMark::None,
        }
    }

    /// Opens the page a guided step or a detail view points at.
    fn follow(&mut self, ctx: &egui::Context, go: pctools_core::guide::Go) {
        match crate::search::Target::for_go(go) {
            Some(target) => self.open_target(ctx, target),
            None => crate::widgets::open_power_options(),
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let logo = crate::theme::logo(ui.ctx());
            ui.add(egui::Image::new((logo.id(), egui::vec2(28.0, 28.0))));
            ui.add_space(4.0);
            ui.label(RichText::new("PC Tools").font(theme::semibold(17.0)).color(pal.text));
        });
        ui.add_space(14.0);
        // The search box's stand-in: a click or Ctrl+K opens it.
        let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
        let fill = if r.hovered() { pal.control_hover } else { pal.control };
        let field = rect.shrink2(egui::vec2(6.0, 0.0));
        ui.painter().rect(
            field,
            egui::CornerRadius::same(theme::CONTROL_RADIUS),
            fill,
            egui::Stroke::new(1.0, pal.control_stroke),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            rect.left_center() + egui::vec2(18.0, 0.0),
            egui::Align2::LEFT_CENTER,
            format!("{}  Search", egui_phosphor::regular::MAGNIFYING_GLASS),
            egui::FontId::proportional(14.0),
            pal.text2,
        );
        ui.painter().text(
            rect.right_center() - egui::vec2(16.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            "Ctrl+K",
            egui::FontId::proportional(11.0),
            pal.text3,
        );
        ui::focus_ring(ui, &r, field);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Search, Ctrl+K"));
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.search.toggle();
        }
        ui.add_space(8.0);

        // The page list gets the room the bottom block leaves, and scrolls in
        // a window too short for all of it. The block's height is kept from
        // the frame before, as it is drawn after the list so that Tab reaches
        // it last.
        let foot_slot = egui::Id::unique("nav-foot-height");
        let foot = ui.data(|d| d.get_temp::<f32>(foot_slot)).unwrap_or(0.0);
        // A thin bar that stays visible while some pages are out of sight.
        ui.spacing_mut().scroll = egui::style::ScrollStyle::thin();
        let list = egui::ScrollArea::vertical()
            .id_salt("nav")
            .max_height((ui.available_height() - foot).max(0.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                // Room for the focus ring, which the scroll area would clip.
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(4, 4))
                    .show(ui, |ui| self.nav_list(ui));
                ui::reveal_focus(ui);
            });
        // A soft fade where pages are scrolled out of sight, so a short
        // window still shows there are more.
        let view = list.inner_rect;
        let offset = list.state.clamped_offset().y;
        for (edge, hidden, down) in [
            (view.top(), offset > 1.0, 1.0),
            (view.bottom(), offset + view.height() < list.content_size.y - 1.0, -1.0),
        ] {
            if hidden {
                for step in 0..12 {
                    let y = edge + down * step as f32 * 2.0;
                    let band = egui::Rect::from_x_y_ranges(view.x_range(), y.min(y + down * 2.0)..=y.max(y + down * 2.0));
                    ui.painter()
                        .rect_filled(band, 0.0, pal.base.gamma_multiply(1.0 - step as f32 / 12.0));
                }
            }
        }
        ui.add_space((ui.available_height() - foot).max(0.0));
        let used = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(4, 0))
            .show(ui, |ui| self.sidebar_foot(ui))
            .response
            .rect
            .height();
        if (used - foot).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(foot_slot, used));
            ui.ctx().request_discard("sidebar foot");
        }
        // A frame redrawn before it is shown loses its scrolling: reveal
        // the page again in the redraw, which has the list's real height.
        if ui.ctx().will_discard() {
            self.nav_revealed = None;
        }
    }

    fn nav_list(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        let mut selected = None;
        ui.spacing_mut().item_spacing.y = 2.0;
        for page in Page::ALL {
            if page == Page::Technician && pctools_core::stick().is_none() && self.page != page {
                continue;
            }
            if let Some(group) = page.group() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.label(RichText::new(group).small().color(pal.text3));
                });
            }
            let r = ui::nav_item(ui, page.icon(), page.title(), self.page == page, self.mark(page));
            let r = match Page::ALL.iter().position(|p| *p == page) {
                Some(i) if i < 9 => r.on_hover_text(format!("Ctrl+{}", i + 1)),
                _ => r,
            };
            if self.page == page {
                selected = Some(r.rect);
                // A page opened from the keyboard or at launch shows in a
                // scrolled list, clear of the fade at its edges.
                if self.nav_revealed != Some(page) {
                    ui.scroll_to_rect(r.rect.expand(24.0), None);
                    self.nav_revealed = Some(page);
                }
            }
            if r.clicked() {
                self.page = page;
            }
        }
        // The accent pill slides to the selected page, stretching on the way.
        if let Some(rect) = selected {
            let y = crate::motion::follow(ui.ctx(), egui::Id::unique("nav-pill"), rect.center().y, crate::motion::NORMAL);
            let stretch = ((y - rect.center().y).abs() * 0.35).min(22.0);
            let pill = egui::Rect::from_center_size(egui::pos2(rect.left() + 2.0, y), egui::vec2(3.0, 16.0 + stretch));
            ui.painter().rect_filled(pill, egui::CornerRadius::same(u8::MAX), pal.accent_text);
        }
    }

    /// Restart as admin, the theme switch and the version, at the bottom.
    fn sidebar_foot(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        ui.add_space(8.0);
        if self.is_admin {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("{}  Running as administrator", icon::SHIELD_CHECK))
                        .small()
                        .color(pal.good),
                );
            });
        } else if self.system_change().is_some() || self.maintenance.schedules.changing() || self.network.changing() {
            // Restarting now would leave a paused service or Explorer
            // stopped. Reading something (restore points, schedules, a
            // network check) doesn't count: it would flip this line as a
            // page opens.
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("{}  Restart as admin after this run", icon::SHIELD_STAR))
                        .small()
                        .color(pal.text3),
                );
            });
        } else if ui::nav_item(ui, icon::SHIELD_STAR, "Restart as admin", false, ui::NavMark::None)
            .on_hover_text("System cleanup locations, BitLocker status, disk wear and battery capacity need administrator rights.")
            .clicked()
        {
            self.relaunch_as_admin();
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.set_width(ui.available_width() - 4.0);
            let changed = ui::segmented(
                ui,
                &mut self.theme,
                &[
                    (ThemeChoice::System, icon::DESKTOP, "Theme: as Windows"),
                    (ThemeChoice::Light, icon::SUN, "Theme: light"),
                    (ThemeChoice::Dark, icon::MOON, "Theme: dark"),
                ],
            );
            if changed {
                theme::apply(ui.ctx(), self.theme);
            }
        });
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(
                RichText::new(match crate::demo::for_pictures() {
                    true => format!("v{}, sample data", pctools_core::VERSION),
                    false => format!("v{}", pctools_core::VERSION),
                })
                .small()
                .color(pal.text3),
            );
        });
        ui.add_space(10.0);
    }
}

/// Where the page column sits in `full` width: its left margin and width.
/// It grows with the window up to 1440 px, then stays centred, with wider
/// margins on big screens.
fn content_column(full: f32) -> (f32, f32) {
    let margin = (full * 0.03).clamp(24.0, 56.0);
    let width = (full - 2.0 * margin).min(1440.0);
    (((full - width) / 2.0).max(margin), width)
}

impl eframe::App for PcToolsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn on_exit(&mut self) {
        self.remember();
    }
}

impl PcToolsApp {
    /// What is changing Windows now, named as the person would say it.
    fn system_change(&self) -> Option<&'static str> {
        if self.repair.repairing() {
            Some("the repair")
        } else if let Some(what) = self.software.changing() {
            Some(what)
        } else if self.maintenance.cleaning() {
            Some("the cleanup")
        } else if self.tweaks.applying() {
            Some("the tweak")
        } else if self.history.busy() {
            Some("the undo")
        } else if self.drives.busy() {
            Some("the drive optimisation")
        } else {
            None
        }
    }

    /// Saves theme, page and window size for the next run.
    fn remember(&self) {
        crate::settings::Settings {
            theme: self.theme,
            page: self.page,
            size: self.window.0,
            maximized: self.window.1,
        }
        .save();
    }

    /// Ctrl+1 to Ctrl+9 open a page, Ctrl+Tab and Ctrl+Shift+Tab step
    /// through them, F5 reads the current page again where that applies.
    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        const KEYS: [Key; 9] = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        let current = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
        let n = Page::ALL.len();
        ctx.input_mut(|i| {
            for (k, key) in KEYS.iter().enumerate() {
                if i.consume_key(Modifiers::CTRL, *key) {
                    self.page = Page::ALL[k];
                }
            }
            if i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) {
                self.page = Page::ALL[(current + n - 1) % n];
            } else if i.consume_key(Modifiers::CTRL, Key::Tab) {
                self.page = Page::ALL[(current + 1) % n];
            }
        });
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5)) && matches!(self.page, Page::Dashboard | Page::Health) {
            self.refresh_health(ctx);
        }
    }

    /// One frame of the whole window.
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        ui::note_input(ui.ctx());
        self.shortcuts(ui.ctx());
        crate::work::set(ui.ctx(), self.system_change());
        ui.ctx().input(|i| {
            let v = i.viewport();
            let maximized = v.maximized.unwrap_or(false);
            // A minimized window reports no useful size.
            if let (false, Some(r)) = (maximized, v.inner_rect.filter(|r| r.width() > 300.0)) {
                self.window.0 = [r.width(), r.height()];
            }
            self.window.1 = maximized;
        });
        self.health.poll();
        // So a measurement that ends while another page is open is dated
        // when it ended.
        self.diagnose.poll_measurement();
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
        self.duplicates.poll();
        self.maintenance.job.poll();
        if self.health.is_running()
            || self.scan.job.is_running()
            || self.duplicates.busy()
            || self.maintenance.job.is_running()
            || self.network.busy()
            || self.tweaks.busy()
            || self.repair.busy()
            || self.software.busy()
            || self.history.busy()
            || self.technician.busy()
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

        if crate::demo::enabled() && !crate::demo::for_pictures() {
            egui::Panel::top("demo")
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(pal.base).inner_margin(egui::Margin::symmetric(0, 8)))
                .show(ui, |ui| {
                    // In the same column as the page under it.
                    let (left, width) = content_column(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.add_space(left);
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui::info_bar(
                                ui,
                                ui::Level::Caution,
                                "Demo data",
                                "This debug build is showing sample data (PCTOOLS_DEMO=1), not this PC.",
                            );
                        });
                    });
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
                // A page's main action stays in sight under a long list, in
                // a bar drawn after the page so Tab reaches it last. Its
                // height is the one it had the frame before.
                let foot = matches!(self.page, Page::Maintenance) || (self.page == Page::Software && self.software.has_footer());
                let foot_slot = egui::Id::unique("page-foot-height");
                let foot_height = if foot {
                    ui.data(|d| d.get_temp::<f32>(foot_slot)).unwrap_or(0.0)
                } else {
                    0.0
                };
                let full = ui.max_rect();
                let split = full.bottom() - foot_height;
                let page = egui::Rect::from_min_max(full.min, egui::pos2(full.right(), split));
                ui.scope_builder(egui::UiBuilder::new().max_rect(page), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(self.page.title())
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            // Starts part-way visible, so the page is readable
                            // straight after the click while it settles in.
                            ui.multiply_opacity(0.35 + 0.65 * enter);
                            let (left, width) = content_column(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.add_space(left);
                                ui.vertical(|ui| {
                                    ui.set_width(width);
                                    ui.add_space(24.0 + 14.0 * (1.0 - enter));
                                    match self.page {
                                        Page::Dashboard => pages::dashboard(self, ui),
                                        Page::Storage => pages::storage(self, ui),
                                        Page::Health => pages::health(self, ui),
                                        Page::Diagnose => {
                                            let health = self.health.done();
                                            if let Some(go) = crate::diagnose::page(&mut self.diagnose, ui, self.is_admin, health) {
                                                self.follow(ui.ctx(), go);
                                            }
                                        }
                                        Page::History => {
                                            let logger = Arc::clone(&self.logger);
                                            if let Some(target) = crate::history::page(&mut self.history, ui, self.is_admin, &logger) {
                                                self.open_target(ui.ctx(), target);
                                            }
                                        }
                                        Page::Log => pages::log(self, ui),
                                        Page::Technician => {
                                            let logger = Arc::clone(&self.logger);
                                            crate::technician::page(&mut self.technician, ui, &logger);
                                        }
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
                                            if let Some(go) = self.software.take_go() {
                                                self.follow(ui.ctx(), go);
                                            }
                                        }
                                    }
                                    ui.add_space(32.0);
                                });
                            });
                            ui::reveal_focus(ui);
                        });
                });
                if foot {
                    let bar = egui::Rect::from_min_max(egui::pos2(full.left(), split), full.max);
                    let height = ui
                        .scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
                            egui::Frame::new()
                                .fill(pal.base)
                                .inner_margin(egui::Margin::symmetric(0, 10))
                                .show(ui, |ui| {
                                    let (left, width) = content_column(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.add_space(left);
                                        ui.vertical(|ui| {
                                            ui.set_width(width);
                                            let logger = Arc::clone(&self.logger);
                                            if self.page == Page::Maintenance {
                                                crate::maintenance::footer(&mut self.maintenance, ui, self.is_admin, &logger);
                                            } else {
                                                crate::software::footer(&mut self.software, ui, self.is_admin);
                                            }
                                        });
                                    });
                                })
                                .response
                                .rect
                                .height()
                        })
                        .inner;
                    if (height - foot_height).abs() > 0.5 {
                        ui.data_mut(|d| d.insert_temp(foot_slot, height));
                        ui.ctx().request_discard("page foot");
                    }
                }
            });
        if let Some(target) = ui::help_window(ui.ctx()) {
            self.open_target(ui.ctx(), target);
        }
        if let Some(target) = self.search.show(ui.ctx()) {
            self.open_target(ui.ctx(), target);
        }
    }

    /// Goes where a Ctrl+K entry or a link leads.
    pub(crate) fn open_target(&mut self, ctx: &egui::Context, target: crate::search::Target) {
        use crate::diagnose::Tab as Diagnose;
        use crate::history::Tab as History;
        use crate::search::Target;
        self.page = match target {
            Target::Page(p) => p,
            Target::StartupApps => {
                self.tweaks.show_startup();
                Page::Tweaks
            }
            Target::Services => {
                self.tweaks.show_services();
                Page::Tweaks
            }
            Target::Tweak(id) => {
                self.tweaks.show_tweak(id);
                Page::Tweaks
            }
            Target::WindowsUpdate => {
                self.software.show_updates();
                Page::Software
            }
            Target::AppUpdates => {
                self.software.show_app_updates();
                Page::Software
            }
            Target::Uninstall => {
                self.software.show_uninstall();
                Page::Software
            }
            Target::BuiltinApps => {
                self.software.show_builtin();
                Page::Software
            }
            Target::Drivers => {
                self.software.show_drivers();
                Page::Software
            }
            Target::Crashes | Target::Boot | Target::Sleep | Target::Latency | Target::Autostart | Target::Privacy => {
                self.diagnose.show_tab(match target {
                    Target::Crashes => Diagnose::Crashes,
                    Target::Boot => Diagnose::Boot,
                    Target::Sleep => Diagnose::Sleep,
                    Target::Latency => Diagnose::Latency,
                    Target::Privacy => Diagnose::Privacy,
                    _ => Diagnose::Autostart,
                });
                Page::Diagnose
            }
            Target::Changes | Target::Receipts | Target::PcChanges => {
                self.history.show_tab(match target {
                    Target::Changes => History::Ours,
                    Target::Receipts => History::Receipts,
                    _ => History::Pc,
                });
                Page::History
            }
            Target::Scan(drive) => {
                // Only before a scan: a result on screen stays as it is.
                if let Some(d) = drive
                    && matches!(self.scan.job, Job::Idle)
                {
                    self.scan.path = format!("{d}:\\");
                }
                ui::reveal(ctx, "storage/scan");
                Page::Storage
            }
            Target::Duplicates => {
                ui::reveal(ctx, "storage/duplicates");
                Page::Storage
            }
            Target::DnsSettings => {
                ui::reveal(ctx, "network/dns-settings");
                Page::Network
            }
            Target::DnsCache => {
                ui::reveal(ctx, "dns-cache");
                Page::Maintenance
            }
            Target::HealthRow(topic) => {
                ui::reveal(ctx, topic);
                Page::Health
            }
            Target::Guide(problem) => {
                self.diagnose.show_problem(ctx, problem);
                Page::Diagnose
            }
            Target::Help(topic) => {
                ui::open_help(ctx, topic);
                self.page
            }
        };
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
        let none = crate::settings::Settings::default();
        let o = LaunchOptions::from_args(&[], &none);
        assert_eq!(o.theme, ThemeChoice::System);
        assert_eq!(o.page, Page::Dashboard);
        let o = LaunchOptions::from_args(&args(&["--theme", "Light", "--page", "storage"]), &none);
        assert_eq!(o.theme, ThemeChoice::Light);
        assert_eq!(o.page, Page::Storage);
        let o = LaunchOptions::from_args(&args(&["--theme", "dark"]), &none);
        assert_eq!(o.theme, ThemeChoice::Dark);
        // Unknown values fall back instead of failing to start.
        let o = LaunchOptions::from_args(&args(&["--page", "nope", "--theme"]), &none);
        assert_eq!(o.page, Page::Dashboard);
        assert_eq!(o.theme, ThemeChoice::System);
        // What was remembered applies unless an argument says otherwise.
        let last = crate::settings::Settings {
            theme: ThemeChoice::Dark,
            page: Page::Network,
            ..Default::default()
        };
        let o = LaunchOptions::from_args(&args(&["--page", "health"]), &last);
        assert_eq!((o.theme, o.page), (ThemeChoice::Dark, Page::Health));
    }

    /// The sidebar's spinner stops when a search ends, whatever page is open.
    #[test]
    fn a_search_that_ends_on_another_page_is_picked_up() {
        let ctx = egui::Context::default();
        let mut app = PcToolsApp::with_context(
            &ctx,
            LaunchOptions {
                theme: ThemeChoice::Dark,
                page: Page::Dashboard,
            },
        );
        let (tx, rx) = std::sync::mpsc::channel();
        app.duplicates.job = Job::Running {
            rx,
            started: std::time::Instant::now(),
        };
        tx.send(Err("Cannot search X".into())).unwrap();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.draw(ui));
        out.textures_delta.clear();
        assert!(!app.duplicates.busy());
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
mod render;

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
