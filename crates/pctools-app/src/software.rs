//! The Software page: Windows Update, app updates with winget, and built-in
//! apps to remove. Each tab lists, then shows a plan, then runs it.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::action::{ActionResult, Mode, Status};
use pctools_core::format::format_bytes;
use pctools_core::guide::Go;
use pctools_core::log::Logger;
use pctools_core::software::apps::{InstalledApp, RemovedApps};
use pctools_core::software::updates::{UpdateStatus, WinUpdate, history_summary};
use pctools_core::software::winget::{AppInfo, AppUpgrade};
use pctools_core::steps::{Outcome, Steps};

use crate::demo;
use crate::job::Job;
use crate::theme::{self, p};
use crate::ui::{self, Level};

/// What winget says about an app, and PC Tools' journal lines for it.
type AppDetails = (Result<AppInfo, String>, Vec<pctools_core::journal::Entry>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Windows,
    Apps,
    Uninstall,
    Builtin,
    Drivers,
}

/// A plan shown before anything runs, the run, and what came of it.
#[derive(Default)]
struct Batch {
    plan: Option<Vec<ActionResult>>,
    job: Job<Vec<ActionResult>>,
    /// The run's steps, for the detail view.
    steps: Arc<Steps>,
    cancel: Arc<AtomicBool>,
    /// Bring the plan into view once: Preview is in the bar under the page.
    scroll: bool,
}

impl Batch {
    fn busy(&self) -> bool {
        self.job.is_running()
    }

    fn propose(&mut self, plan: Vec<ActionResult>) {
        self.plan = Some(plan);
        self.scroll = true;
    }

    fn start(&mut self, ctx: &egui::Context, work: impl FnOnce(&Steps, &dyn Fn() -> bool) -> Vec<ActionResult> + Send + 'static) {
        if !crate::work::free(ctx) {
            return;
        }
        self.plan = None;
        self.steps = Arc::new(Steps::new());
        self.cancel = Arc::new(AtomicBool::new(false));
        let steps = Arc::clone(&self.steps);
        let cancel = Arc::clone(&self.cancel);
        self.job = Job::spawn(ctx, move || work(&steps, &|| cancel.load(Ordering::Relaxed)));
    }
}

impl SoftwarePage {
    pub fn show_updates(&mut self) {
        self.tab = Tab::Windows;
    }

    pub fn show_app_updates(&mut self) {
        self.tab = Tab::Apps;
    }

    pub fn show_drivers(&mut self) {
        self.tab = Tab::Drivers;
    }

    pub fn show_uninstall(&mut self) {
        self.tab = Tab::Uninstall;
    }

    pub fn show_builtin(&mut self) {
        self.tab = Tab::Builtin;
    }
}

pub struct SoftwarePage {
    tab: Tab,
    status: Job<Result<UpdateStatus, String>>,
    /// Windows Update's own list from its last check, read in seconds while
    /// the online check in `status` runs.
    on_pc: Arc<Mutex<Option<UpdateStatus>>>,
    upgrades: Job<Result<Vec<AppUpgrade>, String>>,
    apps: Job<Result<Vec<InstalledApp>, String>>,
    removed: RemovedApps,
    /// What is ticked on each tab: update ids, winget ids, app ids.
    pick_updates: BTreeSet<String>,
    pick_upgrades: BTreeSet<String>,
    pick_apps: BTreeSet<&'static str>,
    /// The waiting updates have been ticked for this list.
    ticked: bool,
    /// Updates whose rows are open to their details.
    pub(crate) open_updates: BTreeSet<String>,
    /// A page a detail view's button asked for, for the window to open.
    go: Option<Go>,
    drivers: crate::drivers_view::DriversView,
    pub(crate) uninstall: crate::uninstall_view::UninstallView,
    /// App update rows open to their details, and what winget said.
    pub(crate) open_apps: BTreeSet<String>,
    app_info: std::collections::HashMap<String, Job<AppDetails>>,
    windows: Batch,
    winget: Batch,
    builtin: Batch,
}

impl SoftwarePage {
    pub fn new() -> Self {
        Self {
            tab: Tab::Windows,
            status: Job::Idle,
            on_pc: Arc::new(Mutex::new(None)),
            upgrades: Job::Idle,
            apps: Job::Idle,
            removed: RemovedApps::load(&RemovedApps::default_path()),
            pick_updates: BTreeSet::new(),
            pick_upgrades: BTreeSet::new(),
            pick_apps: BTreeSet::new(),
            ticked: false,
            open_updates: BTreeSet::new(),
            go: None,
            drivers: Default::default(),
            uninstall: Default::default(),
            open_apps: BTreeSet::new(),
            app_info: std::collections::HashMap::new(),
            windows: Batch::default(),
            winget: Batch::default(),
            builtin: Batch::default(),
        }
    }

    pub fn busy(&self) -> bool {
        self.windows.busy() || self.winget.busy() || self.builtin.busy() || self.uninstall.busy()
    }

    /// What this page is changing now, if anything.
    pub fn changing(&self) -> Option<&'static str> {
        if self.windows.busy() {
            Some("the Windows Update install")
        } else if self.winget.busy() {
            Some("the app updates")
        } else if self.builtin.busy() {
            Some("the app removal")
        } else if self.uninstall.busy() {
            Some("the uninstall")
        } else {
            None
        }
    }

    /// The page a button on this page asked to open, once.
    pub fn take_go(&mut self) -> Option<Go> {
        self.go.take()
    }

    /// Updates Windows has waiting that aren't optional, once checked.
    pub fn waiting_updates(&self) -> Option<usize> {
        match self.status.done() {
            Some(Ok(s)) => Some(s.pending.iter().filter(|u| !u.optional).count()),
            _ => None,
        }
    }

    fn check_windows(&mut self, ctx: &egui::Context) {
        self.ticked = false;
        let on_pc = Arc::clone(&self.on_pc);
        let ctx2 = ctx.clone();
        self.status = Job::spawn(ctx, move || {
            if demo::enabled() {
                std::thread::sleep(std::time::Duration::from_millis(400));
                *on_pc.lock().unwrap_or_else(|e| e.into_inner()) = Some(demo::software::status());
                return Ok(demo::software::status());
            }
            if let Ok(st) = pctools_win::updates::status_on_pc() {
                *on_pc.lock().unwrap_or_else(|e| e.into_inner()) = Some(st);
                ctx2.request_repaint();
            }
            pctools_win::updates::status()
        });
    }

    fn check_apps(&mut self, ctx: &egui::Context) {
        // Versions change after an update; ask winget again when opened.
        self.app_info.clear();
        self.upgrades = Job::spawn(ctx, || {
            if demo::enabled() {
                Ok(demo::software::upgrades())
            } else {
                pctools_win::winget::upgrades()
            }
        });
    }

    fn check_builtin(&mut self, ctx: &egui::Context) {
        self.apps = Job::spawn(ctx, || {
            if demo::enabled() {
                Ok(demo::software::apps())
            } else {
                pctools_win::apps::installed()
            }
        });
    }
}

pub fn page(s: &mut SoftwarePage, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let was = [s.windows.busy(), s.winget.busy(), s.builtin.busy()];
    for j in [&mut s.windows.job, &mut s.winget.job, &mut s.builtin.job] {
        j.poll();
    }
    // A finished run changes the lists; read them again.
    if was[0] && !s.windows.busy() {
        s.check_windows(ui.ctx());
    }
    if was[1] && !s.winget.busy() {
        s.pick_upgrades.clear();
        s.check_apps(ui.ctx());
    }
    if was[2] && !s.builtin.busy() {
        s.pick_apps.clear();
        s.removed = RemovedApps::load(&RemovedApps::default_path());
        s.check_builtin(ui.ctx());
    }
    s.status.poll();
    s.upgrades.poll();
    s.apps.poll();

    ui::page_header(
        ui,
        "Software",
        "Windows updates, app updates, and uninstalling. Every change shows its plan first.",
    );
    ui::tabs(
        ui,
        &mut s.tab,
        &[
            (Tab::Windows, "Windows Update"),
            (Tab::Apps, "App updates"),
            (Tab::Uninstall, "Uninstall"),
            (Tab::Builtin, "Built-in apps"),
            (Tab::Drivers, "Drivers"),
        ],
    );
    match s.tab {
        Tab::Windows => windows_tab(s, ui, is_admin || demo::enabled(), logger),
        Tab::Apps => apps_tab(s, ui, logger),
        Tab::Uninstall => crate::uninstall_view::view(&mut s.uninstall, ui, is_admin || demo::enabled(), logger),
        Tab::Builtin => builtin_tab(s, ui, logger),
        Tab::Drivers => crate::drivers_view::view(&mut s.drivers, ui, is_admin || demo::enabled(), logger),
    }
}

impl SoftwarePage {
    /// Whether the tab has a list to pick from, and so a bar under it.
    pub fn has_footer(&self) -> bool {
        match self.tab {
            Tab::Windows => matches!(self.status.done(), Some(Ok(st)) if !st.pending.is_empty()),
            Tab::Apps => matches!(self.upgrades.done(), Some(Ok(l)) if !l.is_empty()),
            Tab::Uninstall => self.uninstall.has_footer(),
            Tab::Builtin => matches!(self.apps.done(), Some(Ok(l)) if !l.is_empty()),
            Tab::Drivers => false,
        }
    }
}

/// The bar pinned under the page while a tab lists things to pick: how
/// many are picked, and Preview.
pub fn footer(s: &mut SoftwarePage, ui: &mut Ui, is_admin: bool) {
    let is_admin = is_admin || demo::enabled();
    ui::card(ui, |ui| match s.tab {
        Tab::Windows => {
            let Some(Ok(status)) = s.status.done() else { return };
            let busy = s.status.is_running() || s.windows.busy();
            let chosen: Vec<_> = status.pending.iter().filter(|u| s.pick_updates.contains(&u.id)).cloned().collect();
            ui.horizontal(|ui| {
                if ui::primary_enabled(ui, !chosen.is_empty() && !busy, icon::MAGNIFYING_GLASS, "Preview install").clicked() {
                    s.windows.propose(vec![pctools_win::updates::install(
                        &chosen,
                        Mode::Preview,
                        is_admin,
                        &Steps::new(),
                        &|| false,
                    )]);
                }
                ui::caption(ui, &format!("{} selected", s.pick_updates.len()));
            });
        }
        Tab::Apps => {
            let Some(Ok(list)) = s.upgrades.done() else { return };
            let busy = s.upgrades.is_running() || s.winget.busy();
            ui.horizontal(|ui| {
                let ok = !s.pick_upgrades.is_empty() && !busy;
                if ui::primary_enabled(ui, ok, icon::MAGNIFYING_GLASS, "Preview updates").clicked() {
                    let chosen: Vec<_> = list.iter().filter(|a| s.pick_upgrades.contains(&a.id)).collect();
                    s.winget.propose(
                        chosen
                            .iter()
                            .map(|a| pctools_win::winget::upgrade(a, Mode::Preview, &|| false))
                            .collect(),
                    );
                }
                if ui::button_enabled(ui, !busy, "", "Select all").clicked() {
                    s.pick_upgrades = list.iter().filter(|a| a.id_complete()).map(|a| a.id.clone()).collect();
                    s.winget.plan = None;
                }
                ui::caption(ui, &format!("{} selected", s.pick_upgrades.len()));
            });
        }
        Tab::Builtin => {
            let Some(Ok(installed)) = s.apps.done() else { return };
            let busy = s.apps.is_running() || s.builtin.busy();
            ui.horizontal(|ui| {
                let ok = !s.pick_apps.is_empty() && !busy;
                if ui::primary_enabled(ui, ok, icon::MAGNIFYING_GLASS, "Preview removal").clicked() {
                    let mut scratch = RemovedApps::default();
                    s.builtin.propose(
                        installed
                            .iter()
                            .filter(|a| s.pick_apps.contains(a.id))
                            .map(|a| pctools_win::apps::remove(a, Mode::Preview, &mut scratch))
                            .collect(),
                    );
                }
                ui::caption(ui, &format!("{} selected", s.pick_apps.len()));
            });
        }
        Tab::Uninstall => crate::uninstall_view::footer(&mut s.uninstall, ui),
        Tab::Drivers => {}
    });
}

fn level(status: Status) -> Level {
    match status {
        Status::Success => Level::Good,
        Status::Warning => Level::Caution,
        Status::Failed => Level::Bad,
        Status::Skipped => Level::Neutral,
    }
}

/// The plan, the progress or the results of a batch. Returns true when Start
/// was pressed.
fn batch_card(ui: &mut Ui, b: &mut Batch, start_label: &str, can_start: bool) -> bool {
    let pal = p();
    let mut start = false;
    if let Some(secs) = b.job.elapsed_secs() {
        let step = b.steps.current().unwrap_or_else(|| "Starting".into());
        let stopping = b.cancel.load(Ordering::Relaxed);
        ui::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui::working(ui, &format!("{step} · {}", pctools_core::steps::clock((secs * 1000.0) as u64)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui::button_enabled(ui, !stopping, icon::STOP, if stopping { "Stopping…" } else { "Stop" })
                        .on_hover_text(
                            "Stops before the next item. An install that has begun is let finish, so Windows isn't left half updated.",
                        )
                        .clicked()
                    {
                        b.cancel.store(true, Ordering::Relaxed);
                    }
                });
            });
            ui.add_space(6.0);
            crate::steps_view::show(ui, start_label, &b.steps);
        });
        ui.add_space(12.0);
        return false;
    }
    if b.scroll {
        b.scroll = false;
        ui.scroll_to_cursor(Some(egui::Align::TOP));
    }
    if let Some(plan) = &b.plan {
        let mut cancel = false;
        ui::card(ui, |ui| {
            ui.label(RichText::new("This will").font(theme::semibold(16.0)).color(pal.text));
            ui.add_space(4.0);
            for r in plan {
                ui.label(RichText::new(&r.detail).color(pal.text));
                for c in &r.changes {
                    let size = c
                        .bytes
                        .filter(|b| *b > 0)
                        .map(|b| format!("  ({})", format_bytes(b)))
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!("      {}: {}{size}", c.target, c.what))
                            .small()
                            .color(pal.text2),
                    );
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                start = ui::primary_enabled(ui, can_start && crate::work::free(ui.ctx()), icon::PLAY, start_label).clicked();
                cancel = ui::button(ui, icon::X, "Cancel").clicked();
                if !can_start {
                    ui::admin_badge(ui);
                }
            });
            crate::work::note(ui);
        });
        if cancel {
            b.plan = None;
        }
        ui.add_space(12.0);
        return start;
    }
    if let Some(results) = b.job.done() {
        ui::card(ui, |ui| {
            for r in results {
                let l = level(r.status);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(l.icon()).color(l.color()));
                    ui.label(RichText::new(&r.detail).color(pal.text));
                });
            }
            if results.iter().any(|r| r.restart_required) {
                ui.add_space(4.0);
                ui::info_bar(ui, Level::Info, "", "Restart Windows to finish.");
            }
            ui.add_space(6.0);
            crate::steps_view::show(ui, start_label, &b.steps);
        });
        ui.add_space(12.0);
    }
    false
}

fn check_button(ui: &mut Ui, busy: bool, label: &str) -> bool {
    ui::button_enabled(ui, !busy, icon::ARROWS_CLOCKWISE, label).clicked()
}

// ------------------------------------------------------- Windows Update ---

fn windows_tab(s: &mut SoftwarePage, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let pal = p();
    if matches!(s.status, Job::Idle) {
        s.check_windows(ui.ctx());
    }
    let busy = s.status.is_running() || s.windows.busy();
    if let Some(secs) = s.status.elapsed_secs() {
        let known = s.on_pc.lock().map(|k| k.clone()).unwrap_or(None);
        ui::loading_card(
            ui,
            &format!(
                "Asking Microsoft's servers for anything new… {secs:.0} s. Windows Update decides how long this takes; a few minutes is normal."
            ),
        );
        if let Some(known) = known {
            ui.add_space(8.0);
            ui::card(ui, |ui| {
                ui.label(RichText::new(format!("At Windows Update's last check: {}", known.summary())).color(pal.text));
                for u in &known.pending {
                    ui.label(RichText::new(format!("  {}", u.title)).small().color(pal.text2));
                }
                ui::caption(ui, "You can pick and install once the check is done.");
            });
        }
        return;
    }
    let status = match s.status.done() {
        Some(Ok(st)) => st.clone(),
        Some(Err(e)) => {
            ui::info_bar(ui, Level::Caution, "Windows Update could not be read", e);
            ui.add_space(8.0);
            if check_button(ui, busy, "Try again") {
                s.check_windows(ui.ctx());
            }
            return;
        }
        None => return,
    };
    // Tick what isn't optional when a list arrives.
    if !s.ticked {
        s.ticked = true;
        s.pick_updates = status.pending.iter().filter(|u| !u.optional).map(|u| u.id.clone()).collect();
    }

    let tint = if status.pending.iter().any(|u| !u.optional) {
        pal.caution
    } else {
        pal.good
    };
    ui::hero_card(ui, tint, |ui| {
        ui.horizontal(|ui| {
            let (glyph, color) = if status.pending.iter().any(|u| !u.optional) {
                (icon::ARROW_CIRCLE_DOWN, pal.caution)
            } else {
                (icon::CHECK_CIRCLE, pal.good)
            };
            ui.label(RichText::new(glyph).size(30.0).color(color));
            ui.vertical(|ui| {
                ui.label(RichText::new(status.summary()).font(theme::semibold(16.0)).color(pal.text));
                if let Some(t) = status.last_installed {
                    ui::caption(ui, &format!("Last update installed {}", pctools_core::format::date(&t)));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if check_button(ui, busy, "Check again") {
                    s.check_windows(ui.ctx());
                }
            });
        });
        if let Some(until) = &status.paused_until {
            ui.add_space(6.0);
            ui::info_bar(
                ui,
                Level::Info,
                "",
                &format!("Updates are paused in Settings until {until}. PC Tools leaves that setting alone."),
            );
        }
    });
    ui.add_space(12.0);

    let chosen: Vec<_> = status.pending.iter().filter(|u| s.pick_updates.contains(&u.id)).cloned().collect();
    if batch_card(ui, &mut s.windows, "Install", is_admin) {
        let logger = Arc::clone(logger);
        let demo = demo::enabled();
        s.windows.start(ui.ctx(), move |steps, cancelled| {
            let r = if demo {
                demo::software::install(&chosen, steps)
            } else {
                pctools_win::updates::install(&chosen, Mode::Apply, is_admin, steps, cancelled)
            };
            logger.info(format!("windows-update {:?}: {}", r.status, r.detail));
            logger.record(&r, "Installed Windows updates", None);
            vec![r]
        });
    }

    if status.pending.is_empty() {
        return;
    }
    for (title, optional) in [("Waiting", false), ("Optional", true)] {
        let rows: Vec<_> = status.pending.iter().filter(|u| u.optional == optional).collect();
        if rows.is_empty() {
            continue;
        }
        ui::section(ui, title);
        for u in rows {
            let mut on = s.pick_updates.contains(&u.id);
            let mut tags = u.kb.clone();
            if !u.severity.is_empty() {
                tags.push(u.severity.clone());
            }
            if u.size > 0 {
                tags.push(format!("up to {}", format_bytes(u.size)));
            }
            tags.retain(|t| !t.is_empty());
            let tags = tags.join(" · ");
            let open = s.open_updates.contains(&u.id);
            ui.push_id(&u.id, |ui| {
                let glyph = if u.driver { icon::CPU } else { icon::SHIELD_CHECK };
                ui::settings_row(ui, glyph, &u.title, &tags, |ui| {
                    let earlier = status.history_of(u);
                    let failures = earlier.iter().filter(|e| e.failed()).count();
                    let failed_last = earlier.iter().find(|e| !e.uninstall).is_some_and(|e| e.failed());
                    ui::fixed(ui, 104.0, egui::Align::Max, |ui| {
                        if failed_last {
                            ui::badge(ui, &format!("Failed {}", pctools_core::format::times(failures as u64)), pal.bad);
                        } else if u.may_restart {
                            ui::badge(ui, "May restart", pal.text3);
                        }
                    });
                    if ui::checkbox(ui, &mut on, !busy).changed() {
                        if on {
                            s.pick_updates.insert(u.id.clone());
                        } else {
                            s.pick_updates.remove(&u.id);
                        }
                        s.windows.plan = None;
                    }
                    let caret = ui::caret(ui, open, "What it is, its Microsoft article, and how it went on this PC before");
                    if caret.clicked() {
                        if open {
                            s.open_updates.remove(&u.id);
                        } else {
                            s.open_updates.insert(u.id.clone());
                        }
                    }
                });
                if open {
                    update_details(ui, u, &status, &mut s.go);
                }
            });
        }
        ui.add_space(8.0);
    }
}

/// Earlier tries listed under an update before "and N earlier".
const HISTORY_SHOWN: usize = 6;

/// What an update is, Microsoft's article about it, and what Windows
/// Update's own history says about earlier tries on this PC, drawn as the
/// lower part of the update's row.
fn update_details(ui: &mut Ui, u: &WinUpdate, status: &UpdateStatus, go: &mut Option<Go>) {
    let pal = p();
    let earlier = status.history_of(u);
    ui::row_details(ui, |ui| {
        // A failure first: it is the one thing worth knowing before trying again.
        if let Some(last) = earlier.iter().find(|e| !e.uninstall).filter(|e| e.failed()) {
            let fix = pctools_core::guide::update_error(last.hresult as u32).1;
            egui::Frame::new()
                .fill(pal.bad.gamma_multiply(if pal.dark { 0.12 } else { 0.08 }))
                .stroke(egui::Stroke::new(1.0, pal.bad.gamma_multiply(0.35)))
                .corner_radius(theme::CONTROL_RADIUS)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon::WARNING_OCTAGON).size(18.0).color(pal.bad));
                        let text_width = (ui.available_width() - 200.0).max(240.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(text_width);
                            ui.label(RichText::new(history_summary(&earlier).unwrap_or_default()).color(pal.text));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(g) = fix
                                && g != Go::Software
                                && ui::button(ui, icon::ARROW_RIGHT, g.label()).clicked()
                            {
                                *go = Some(g);
                            }
                        });
                    });
                });
            ui.add_space(12.0);
        }

        let mut tiles = Vec::new();
        if let Some(d) = u.released {
            tiles.push((icon::CALENDAR_BLANK, "Published", pctools_core::format::date(&d)));
        }
        let kind = if u.driver {
            "Driver".to_string()
        } else {
            u.categories.first().cloned().unwrap_or_else(|| "Update".into())
        };
        tiles.push((icon::TAG, "Kind", kind));
        tiles.push((
            icon::DOWNLOAD_SIMPLE,
            "Download",
            match (u.downloaded, u.size) {
                (true, _) => "Already here".to_string(),
                (false, 0) => "Not known yet".to_string(),
                (false, n) => format!("Up to {}", format_bytes(n)),
            },
        ));
        tiles.push((
            icon::ARROWS_CLOCKWISE,
            "Restart",
            if u.may_restart { "May be needed" } else { "Not needed" }.to_string(),
        ));
        ui::fact_tiles(ui, &tiles);

        if let Some(text) = u.useful_description() {
            ui.add_space(10.0);
            ui.label(RichText::new(text).color(pal.text2));
        }

        let mut links = u.articles();
        if let Some(url) = &u.support_url
            && !links.iter().any(|(_, l)| l == url)
        {
            links.push(("Support page".into(), url.clone()));
        }
        if !links.is_empty() {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                for (label, url) in &links {
                    let text = if label.starts_with("KB") {
                        format!("Read {label}")
                    } else {
                        label.clone()
                    };
                    if ui::button(ui, icon::ARROW_SQUARE_OUT, &text).on_hover_text(url.as_str()).clicked() {
                        pctools_win::updates::open_article(url);
                    }
                }
            });
        }

        ui.add_space(14.0);
        ui.label(RichText::new("On this PC").font(theme::semibold(14.0)).color(pal.text));
        ui.add_space(4.0);
        if earlier.is_empty() {
            ui::caption(ui, "Windows Update has no record of trying it here before.");
            return;
        }
        // The bar above explains the latest failure; a line below repeats
        // the explanation only for a different error.
        let explained = earlier.iter().find(|e| !e.uninstall).filter(|e| e.failed()).map(|e| e.hresult);
        let events: Vec<_> = earlier
            .iter()
            .take(HISTORY_SHOWN)
            .map(|e| ui::Event {
                color: if e.succeeded() {
                    pal.good
                } else if e.failed() {
                    pal.bad
                } else {
                    pal.text3
                },
                when: e.date.map(|d| pctools_core::format::date_time(&d)).unwrap_or_default(),
                title: e.outcome(),
                detail: match (e.code(), e.error()) {
                    (Some(code), _) if Some(e.hresult) == explained => format!("By {} · {code}", e.by_label()),
                    (_, Some(err)) => format!("By {} · {err}", e.by_label()),
                    _ => format!("By {}", e.by_label()),
                },
            })
            .collect();
        ui::timeline(ui, &events);
        if earlier.len() > HISTORY_SHOWN {
            ui::caption(ui, &format!("and {} earlier", earlier.len() - HISTORY_SHOWN));
        }
    });
}

// ---------------------------------------------------------- App updates ---

fn apps_tab(s: &mut SoftwarePage, ui: &mut Ui, logger: &Arc<Logger>) {
    let pal = p();
    if matches!(s.upgrades, Job::Idle) {
        s.check_apps(ui.ctx());
    }
    let busy = s.upgrades.is_running() || s.winget.busy();
    if let Some(secs) = s.upgrades.elapsed_secs() {
        ui::loading_card(ui, &format!("Asking winget… {secs:.0} s"));
        return;
    }
    let list = match s.upgrades.done() {
        Some(Ok(l)) => l.clone(),
        Some(Err(e)) => {
            ui::info_bar(ui, Level::Caution, "", e);
            ui.add_space(8.0);
            if check_button(ui, busy, "Try again") {
                s.check_apps(ui.ctx());
            }
            return;
        }
        None => return,
    };

    let chosen: Vec<AppUpgrade> = list.iter().filter(|a| s.pick_upgrades.contains(&a.id)).cloned().collect();
    if batch_card(ui, &mut s.winget, "Update", true) {
        let logger = Arc::clone(logger);
        let demo = demo::enabled();
        s.winget.start(ui.ctx(), move |steps, cancelled| {
            chosen
                .iter()
                .map(|a| {
                    if cancelled() {
                        steps.note(Outcome::Skipped, format!("Update {}", a.name), "Stopped before it started.");
                        return ActionResult::simple(
                            &a.id,
                            Mode::Apply,
                            Status::Skipped,
                            format!("{}: stopped before it started.", a.name),
                        );
                    }
                    steps.begin(format!("Update {} from {} to {}", a.name, a.version, a.available));
                    let r = if demo {
                        demo::software::upgrade(a)
                    } else {
                        pctools_win::winget::upgrade(a, Mode::Apply, &|| false)
                    };
                    steps.finish(r.status.into(), r.detail.clone());
                    logger.info(format!("winget {} {:?}: {}", a.id, r.status, r.detail));
                    logger.record(&r, &format!("Updated {} to {}", a.name, a.available), None);
                    ActionResult {
                        detail: format!("{}: {}", a.name, r.detail),
                        ..r
                    }
                })
                .collect()
        });
    }

    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            let text = match list.len() {
                0 => "Every app winget knows is up to date.".to_string(),
                n => format!("{} can be updated.", pctools_core::format::count(n as u64, "app")),
            };
            ui.label(RichText::new(text).font(theme::semibold(16.0)).color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if check_button(ui, busy, "Check again") {
                    s.pick_upgrades.clear();
                    s.check_apps(ui.ctx());
                }
            });
        });
        ui::caption(
            ui,
            "From winget, Windows' package manager. Apps update silently with their own installers.",
        );
    });
    ui.add_space(12.0);
    for a in &list {
        let mut on = s.pick_upgrades.contains(&a.id);
        let open = s.open_apps.contains(&a.id);
        ui.push_id(&a.id, |ui| {
            ui::settings_row(
                ui,
                icon::PACKAGE,
                &a.name,
                &format!("{} to {} · {}", a.version, a.available, a.id),
                |ui| {
                    if a.id_complete() {
                        if ui::checkbox(ui, &mut on, !busy).changed() {
                            if on {
                                s.pick_upgrades.insert(a.id.clone());
                            } else {
                                s.pick_upgrades.remove(&a.id);
                            }
                            s.winget.plan = None;
                        }
                    } else {
                        ui::badge(ui, "Update it in the app", pal.text3);
                    }
                    if !a.id_complete() {
                        ui::icon_space(ui);
                    } else if ui::caret(ui, open, "What's new in this version, who makes it, and its history here").clicked() {
                        if open {
                            s.open_apps.remove(&a.id);
                        } else {
                            s.open_apps.insert(a.id.clone());
                        }
                    }
                },
            );
            if open {
                let job = s.app_info.entry(a.id.clone()).or_insert_with(|| {
                    let a = a.clone();
                    let logger = Arc::clone(logger);
                    Job::spawn(ui.ctx(), move || {
                        let info = if demo::enabled() {
                            Ok(demo::software::show(&a))
                        } else {
                            pctools_win::winget::show(&a.id)
                        };
                        let entries = logger.journal().map(|j| j.read().entries).unwrap_or_default();
                        (info, entries.into_iter().filter(|e| e.action == a.id).collect())
                    })
                });
                job.poll();
                app_details(ui, a, job.done());
            }
        });
    }
}

/// What winget says about an app's new version, and when PC Tools updated
/// it before, as the lower part of its row.
fn app_details(ui: &mut Ui, a: &AppUpgrade, details: Option<&AppDetails>) {
    let pal = p();
    ui::row_details(ui, |ui| {
        let Some((info, entries)) = details else {
            ui::working(ui, "Asking winget about the new version…");
            return;
        };
        match info {
            Err(e) => ui::caption(ui, e),
            Ok(info) => {
                let rows: Vec<(&str, String)> = info.fields.iter().map(|(l, v)| (l.as_str(), v.clone())).collect();
                ui::facts(ui, &format!("{}-show", a.id), &rows);
                if !info.links.is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        for (label, url) in &info.links {
                            if ui::button(ui, icon::ARROW_SQUARE_OUT, label).on_hover_text(url.as_str()).clicked() {
                                pctools_win::updates::open_article(url);
                            }
                        }
                    });
                }
            }
        }
        ui.add_space(12.0);
        ui.label(RichText::new("Updated by PC Tools").font(theme::semibold(14.0)).color(pal.text));
        ui.add_space(4.0);
        let mine: Vec<_> = entries.iter().rev().take(6).collect();
        if mine.is_empty() {
            ui::caption(ui, "PC Tools hasn't updated it on this PC.");
            return;
        }
        let titles: Vec<String> = mine.iter().map(|e| pctools_core::journal::shown_title(&e.title)).collect();
        let events: Vec<_> = mine
            .iter()
            .zip(&titles)
            .map(|(e, title)| ui::Event {
                color: pal.accent_text,
                when: pctools_core::format::date_time(&e.time),
                title,
                detail: e.detail.clone(),
            })
            .collect();
        ui::timeline(ui, &events);
    });
}

// -------------------------------------------------------- Built-in apps ---

fn builtin_tab(s: &mut SoftwarePage, ui: &mut Ui, logger: &Arc<Logger>) {
    if matches!(s.apps, Job::Idle) {
        s.check_builtin(ui.ctx());
    }
    let busy = s.apps.is_running() || s.builtin.busy();
    ui::info_bar(
        ui,
        Level::Info,
        "",
        "Apps are removed for your account only and can be installed again from the Microsoft Store. Only apps on PC Tools' list are shown; the Store, App Installer and Windows Security never are.",
    );
    ui.add_space(12.0);

    let installed = match s.apps.done() {
        Some(Ok(l)) => l.clone(),
        Some(Err(e)) => {
            ui::info_bar(ui, Level::Caution, "", e);
            return;
        }
        None => {
            ui::loading_card(ui, "Reading installed apps…");
            return;
        }
    };

    let chosen: Vec<InstalledApp> = installed.iter().filter(|a| s.pick_apps.contains(a.id)).cloned().collect();
    if batch_card(ui, &mut s.builtin, "Remove", true) {
        let logger = Arc::clone(logger);
        let demo = demo::enabled();
        let chosen = chosen.clone();
        s.builtin.start(ui.ctx(), move |steps, cancelled| {
            let path = RemovedApps::default_path();
            let mut removed = RemovedApps::load(&path);
            let results = chosen
                .iter()
                .map(|a| {
                    if cancelled() {
                        steps.note(Outcome::Skipped, format!("Remove {}", a.title), "Stopped before it started.");
                        return ActionResult::simple(
                            a.id,
                            Mode::Apply,
                            Status::Skipped,
                            format!("{}: stopped before it started.", a.title),
                        );
                    }
                    steps.begin(format!("Remove {}", a.title));
                    let r = if demo {
                        ActionResult::simple(
                            a.id,
                            Mode::Apply,
                            Status::Success,
                            format!("{} removed (demo: nothing was).", a.title),
                        )
                    } else {
                        pctools_win::apps::remove(a, Mode::Apply, &mut removed)
                    };
                    logger.info(format!("app {} {:?}: {}", a.id, r.status, r.detail));
                    let (title, undo) = pctools_core::journal::app_removed(a);
                    logger.record(&r, &title, undo);
                    steps.finish(r.status.into(), r.detail.clone());
                    r
                })
                .collect();
            if !demo {
                let _ = removed.save(&path);
            }
            results
        });
    }

    if installed.is_empty() {
        ui::secondary(ui, "None of the apps on the list is installed for you.");
    }
    for a in &installed {
        let mut on = s.pick_apps.contains(a.id);
        ui.push_id(a.id, |ui| {
            ui::settings_row(ui, icon::APP_WINDOW, a.title, a.what, |ui| {
                if ui::checkbox(ui, &mut on, !busy).changed() {
                    if on {
                        s.pick_apps.insert(a.id);
                    } else {
                        s.pick_apps.remove(a.id);
                    }
                    s.builtin.plan = None;
                }
                // Where the caret sits on the other tabs, so the boxes line up.
                ui::icon_space(ui);
            });
        });
    }

    if !s.removed.0.is_empty() {
        ui.add_space(16.0);
        ui::section(ui, "Removed by PC Tools");
        for (id, r) in s.removed.0.clone() {
            ui.push_id(&id, |ui| {
                ui::settings_row(
                    ui,
                    icon::CLOCK_COUNTER_CLOCKWISE,
                    &r.title,
                    &format!("Removed {}", r.removed),
                    |ui| {
                        if ui::button(ui, icon::STOREFRONT, "Get it back")
                            .on_hover_text("Opens its page in the Microsoft Store.")
                            .clicked()
                        {
                            pctools_win::apps::open_store_page(&r.family);
                        }
                    },
                );
            });
        }
    }
}
