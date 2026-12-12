//! The Repair page: restore points, then Windows' own repair tools.
//!
//! Checks run straight away; they change nothing. Anything that does change
//! Windows shows its plan first and runs only from that plan's Start button.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::action::{Action, ActionContext, ActionResult, Mode, Status};
use pctools_core::log::Logger;
use pctools_core::model::RestorePoint;
use pctools_core::runner;

use crate::demo;
use crate::job::Job;
use crate::theme::p;
use crate::ui::{self, Level};

type Points = Result<Vec<RestorePoint>, String>;

pub struct RepairPage {
    registry: Arc<Vec<Box<dyn Action>>>,
    points: Job<Points>,
    /// A run: what was asked for and what came back.
    job: Job<(Mode, Vec<ActionResult>)>,
    ctx: ActionContext,
    /// Which step of how many is running, for the progress line.
    step: Arc<AtomicUsize>,
    steps: usize,
    /// Previewed and waiting for Start.
    plan: Option<(Vec<&'static str>, Vec<ActionResult>)>,
    without_point: bool,
    seen: bool,
}

impl RepairPage {
    pub fn new() -> Self {
        Self {
            registry: Arc::new(if demo::enabled() {
                demo::repair::registry()
            } else {
                pctools_win::repair::registry()
            }),
            points: Job::Idle,
            job: Job::Idle,
            ctx: ActionContext::default(),
            step: Arc::default(),
            steps: 0,
            plan: None,
            without_point: false,
            seen: false,
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_running() || self.points.is_running()
    }

    /// A repair or check is running (not just the restore point list).
    pub fn repairing(&self) -> bool {
        self.job.is_running()
    }

    fn action(&self, id: &str) -> Option<&dyn Action> {
        self.registry.iter().find(|a| a.id() == id).map(|a| a.as_ref())
    }

    fn load_points(&mut self, ctx: &egui::Context) {
        self.points = Job::spawn(ctx, || {
            if demo::enabled() {
                demo::repair::points()
            } else {
                pctools_win::repair::restore_points()
            }
        });
    }

    /// The plan for `ids`, shown before anything runs.
    fn propose(&mut self, ids: Vec<&'static str>) {
        let ctx = ActionContext::default();
        let results = ids.iter().filter_map(|id| self.action(id)).map(|a| a.preview(&ctx)).collect();
        self.without_point = false;
        self.plan = Some((ids, results));
    }

    fn start(&mut self, ids: Vec<&'static str>, is_admin: bool, logger: &Arc<Logger>, ctx: &egui::Context) {
        if !crate::work::free(ctx) {
            return;
        }
        self.plan = None;
        self.ctx = ActionContext::new(is_admin);
        self.ctx.allow_no_restore_point = self.without_point;
        let run_ctx = self.ctx.clone();
        let registry = Arc::clone(&self.registry);
        let logger = Arc::clone(logger);
        let step = Arc::clone(&self.step);
        self.steps = ids.len();
        logger.info(format!("Repair: {}", ids.join(", ")));
        self.job = Job::spawn(ctx, move || {
            let chosen: Vec<&dyn Action> = ids
                .iter()
                .filter_map(|id| registry.iter().find(|a| a.id() == *id))
                .map(|a| a.as_ref())
                .collect();
            (
                Mode::Apply,
                runner::run(&chosen, Mode::Apply, &run_ctx, &logger, |i, _| step.store(i + 1, Ordering::Relaxed)),
            )
        });
    }
}

fn is_check(id: &str) -> bool {
    id.ends_with("-check")
}

fn level(status: Status) -> Level {
    match status {
        Status::Success => Level::Good,
        Status::Warning => Level::Caution,
        Status::Failed => Level::Bad,
        Status::Skipped => Level::Neutral,
    }
}

fn action_icon(id: &str) -> &'static str {
    match id {
        "system-image-check" | "system-image-repair" => icon::STACK,
        "system-files-check" | "system-files-repair" => icon::FILE_MAGNIFYING_GLASS,
        "disk-check" | "disk-repair" => icon::HARD_DRIVE,
        "windows-update-reset" => icon::CLOUD_ARROW_DOWN,
        "print-queue-reset" => icon::PRINTER,
        "time-sync" => icon::CLOCK,
        "wmi-repair" => icon::DATABASE,
        _ => icon::WRENCH,
    }
}

fn open_system_protection() {
    #[cfg(windows)]
    let _ = std::process::Command::new(pctools_win::process::windows_tool("SystemPropertiesProtection.exe")).spawn();
}

pub fn page(r: &mut RepairPage, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let pal = p();
    let is_admin = is_admin || demo::enabled();
    if !r.seen {
        r.seen = true;
        if is_admin {
            r.load_points(ui.ctx());
        }
    }
    r.points.poll();
    if let Job::Running { .. } = r.job {
        r.job.poll();
        if !r.job.is_running() && is_admin {
            // A repair may have made a restore point.
            r.load_points(ui.ctx());
        }
    }
    ui::page_header(
        ui,
        "Repair",
        "Windows' own repair tools, in the order Microsoft recommends. A restore point is made before anything changes.",
    );
    if !is_admin {
        ui::info_bar(
            ui,
            Level::Caution,
            "Needs administrator rights",
            "Every repair runs as administrator: use Restart as admin in the sidebar.",
        );
        ui.add_space(12.0);
    }

    // --------------------------------------------------- restore points
    ui::section(ui, "Restore points");
    let point_failed = matches!(r.points.done(), Some(Err(_)));
    let mut create = false;
    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::CLOCK_COUNTER_CLOCKWISE).size(22.0).color(pal.accent_text));
            ui::beside_controls(
                ui,
                |ui| match r.points.done() {
                    _ if !is_admin => ui::secondary(ui, "Shown when running as administrator."),
                    None => ui::working(ui, "Reading restore points…"),
                    Some(Ok(points)) => match points.last() {
                        Some(last) => {
                            let when = last.created.map(|t| pctools_core::format::date_time(&t)).unwrap_or_default();
                            ui.label(
                                RichText::new(format!("Latest: {}", last.description))
                                    .font(crate::theme::semibold(14.0))
                                    .color(pal.text),
                            );
                            ui::caption(
                                ui,
                                &format!(
                                    "{when} · {} in all",
                                    pctools_core::format::count(points.len() as u64, "restore point")
                                ),
                            );
                        }
                        None => {
                            ui.label(
                                RichText::new("No restore points yet")
                                    .font(crate::theme::semibold(14.0))
                                    .color(pal.text),
                            );
                            ui::caption(ui, "One is made automatically before the first repair.");
                        }
                    },
                    Some(Err(e)) => {
                        ui.label(
                            RichText::new("System Restore is not available")
                                .font(crate::theme::semibold(14.0))
                                .color(pal.caution),
                        );
                        ui::caption(
                            ui,
                            &format!("{e}. Turn on System Protection for the system drive so repairs can be undone."),
                        );
                    }
                },
                |ui| {
                    if ui::button_enabled(
                        ui,
                        is_admin && crate::work::free(ui.ctx()) && !point_failed,
                        icon::PLUS,
                        "Create one now",
                    )
                    .clicked()
                    {
                        create = true;
                    }
                    if ui::button(ui, icon::GEAR, "System Protection")
                        .on_hover_text("Opens Windows' own System Protection settings.")
                        .clicked()
                    {
                        open_system_protection();
                    }
                },
            );
        });
    });
    if create {
        r.start(vec!["restore-point"], is_admin, logger, ui.ctx());
    }
    ui.add_space(16.0);

    // ------------------------------------------------- one-click repair
    ui::section(ui, "Fix Windows");
    ui::hero_card(ui, pal.accent, |ui| {
        if let Some(secs) = r.job.elapsed_secs() {
            let permille = r.ctx.progress.permille.load(Ordering::Relaxed);
            let step = r.ctx.progress.step();
            ui.horizontal(|ui| {
                let of = if r.steps > 1 {
                    format!("Step {} of {} · ", r.step.load(Ordering::Relaxed), r.steps)
                } else {
                    String::new()
                };
                ui::working(
                    ui,
                    &format!("{of}{} · {secs:.0} s", if step.is_empty() { "Starting" } else { &step }),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if permille > 0 {
                        ui.label(
                            RichText::new(format!("{:.0}%", permille as f32 / 10.0))
                                .font(crate::theme::semibold(14.0))
                                .color(pal.text),
                        );
                    }
                });
            });
            ui.add_space(6.0);
            ui::meter(ui, permille as f32 / 1000.0, ui.available_width(), pal.accent_fill);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui::button(ui, icon::STOP, "Stop")
                    .on_hover_text("Stops after the step running now. A repair is never cut off halfway.")
                    .clicked()
                {
                    r.ctx.progress.cancel.store(true, Ordering::Relaxed);
                }
                if r.ctx.cancelled() {
                    ui::caption(ui, "Stopping after this step…");
                }
            });
            ui.add_space(6.0);
            crate::steps_view::show(ui, "repair", &r.ctx.steps);
            return;
        }
        if let Some((ids, plan)) = r.plan.clone() {
            plan_panel(r, ui, ids, &plan, point_failed, is_admin, logger);
            return;
        }
        if let Some((_, results)) = r.job.done() {
            results_panel(r, ui, results);
            ui.add_space(6.0);
            crate::steps_view::show(ui, "repair", &r.ctx.steps);
            ui.add_space(8.0);
        }
        ui.label(
            RichText::new("Check and repair Windows")
                .font(crate::theme::semibold(16.0))
                .color(pal.text),
        );
        ui::caption(
            ui,
            "Repairs the Windows image with DISM, then system files with SFC, then checks the drive. 20 to 45 minutes; you can keep working.",
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui::primary_enabled(ui, is_admin, icon::WRENCH, "Check and repair").clicked() {
                let ids = runner::profile("Repair").map(|p| p.actions.to_vec()).unwrap_or_default();
                r.propose(ids);
            }
            if !is_admin {
                ui::admin_badge(ui);
            }
        });
    });
    ui.add_space(16.0);

    // ------------------------------------------------------ one by one
    let registry = Arc::clone(&r.registry);
    for (title, checks) in [("Checks: change nothing", true), ("Fixes", false)] {
        ui::section(ui, title);
        for a in registry.iter().filter(|a| a.id() != "restore-point" && is_check(a.id()) == checks) {
            ui.push_id(a.id(), |ui| {
                ui::settings_row(ui, action_icon(a.id()), a.title(), a.description(), |ui| {
                    let label = if checks { "Run" } else { "Preview" };
                    if !is_admin {
                        ui::admin_badge(ui);
                    }
                    if ui::button_enabled(ui, is_admin && crate::work::free(ui.ctx()) && r.plan.is_none(), "", label).clicked() {
                        if checks {
                            r.start(vec![a.id()], is_admin, logger, ui.ctx());
                        } else {
                            r.propose(vec![a.id()]);
                        }
                    }
                });
            });
        }
        ui.add_space(12.0);
    }
}

fn plan_panel(
    r: &mut RepairPage,
    ui: &mut Ui,
    ids: Vec<&'static str>,
    plan: &[ActionResult],
    point_failed: bool,
    is_admin: bool,
    logger: &Arc<Logger>,
) {
    let pal = p();
    ui.label(RichText::new("This will run").font(crate::theme::semibold(16.0)).color(pal.text));
    ui.add_space(4.0);
    for (i, res) in plan.iter().enumerate() {
        let title = r.action(&res.action).map(|a| a.title()).unwrap_or(&res.action);
        ui.label(RichText::new(format!("{}. {title}", i + 1)).color(pal.text));
        for c in &res.changes {
            ui.label(RichText::new(format!("      {}: {}", c.target, c.what)).small().color(pal.text2));
        }
    }
    ui.add_space(6.0);
    let repairs = ids
        .iter()
        .filter_map(|id| r.action(id))
        .any(|a| a.risk() == pctools_core::action::Risk::Repair);
    if repairs {
        if point_failed {
            ui::info_bar(
                ui,
                Level::Caution,
                "",
                "No restore point can be made on this PC, so these repairs would stop before changing anything.",
            );
            ui.checkbox(
                &mut r.without_point,
                RichText::new("Repair without a restore point").color(pal.caution),
            );
        } else {
            ui::caption(ui, "A restore point is made first. A repair that cannot get one changes nothing.");
        }
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui::primary_enabled(ui, is_admin && crate::work::free(ui.ctx()), icon::PLAY, "Start").clicked() {
            r.start(ids.clone(), is_admin, logger, ui.ctx());
        }
        if ui::button(ui, icon::X, "Cancel").clicked() {
            r.plan = None;
        }
    });
    crate::work::note(ui);
}

fn results_panel(r: &RepairPage, ui: &mut Ui, results: &[ActionResult]) {
    let pal = p();
    let worst = results.iter().map(|x| x.status).max_by_key(|s| match s {
        Status::Failed => 3,
        Status::Warning => 2,
        Status::Skipped => 1,
        Status::Success => 0,
    });
    let (glyph, text, color) = match worst {
        Some(Status::Failed) => (icon::X_CIRCLE, "Something did not work", pal.bad),
        Some(Status::Warning) => (icon::WARNING, "Done, with something to look at", pal.caution),
        _ => (icon::CHECK_CIRCLE, "Done", pal.good),
    };
    ui.label(
        RichText::new(format!("{glyph}  {text}"))
            .font(crate::theme::semibold(18.0))
            .color(color),
    );
    for res in results {
        let l = level(res.status);
        let title = r.action(&res.action).map(|a| a.title()).unwrap_or(&res.action);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(l.icon()).color(l.color()));
            ui.label(RichText::new(title).color(pal.text));
            ui.label(RichText::new(&res.detail).color(pal.text2));
        });
    }
    if results.iter().any(|x| x.restart_required) {
        ui.add_space(4.0);
        ui::info_bar(ui, Level::Info, "", "Restart Windows to finish.");
    }
}
