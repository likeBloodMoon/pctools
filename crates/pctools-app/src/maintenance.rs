//! The Maintenance page: choose, preview, then clean.
//!
//! The safety rule is enforced by the page's state: "Clean now" exists only
//! for a preview of exactly the current selection. Change a checkbox and the
//! preview is gone, so nothing runs that was not looked at first.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, RichText, Ui};

use pctools_core::action::{Action, ActionContext, ActionResult, Mode, Risk, Status};
use pctools_core::format::format_bytes;
use pctools_core::log::Logger;
use pctools_core::runner::{self, PROFILES};

use crate::job::Job;
use crate::widgets::{self, card, page_title};

pub type Registry = Arc<Vec<Box<dyn Action>>>;

pub struct RunOutput {
    /// Set once the page has reacted to this run finishing.
    pub reported: bool,
    pub mode: Mode,
    pub ids: BTreeSet<&'static str>,
    pub results: Vec<ActionResult>,
}

pub struct Maintenance {
    pub registry: Registry,
    pub selected: BTreeSet<&'static str>,
    pub job: Job<RunOutput>,
    pub ctx: ActionContext,
    pub current: Arc<Mutex<String>>,
    /// Ticked by the user to allow by-name-only actions in this run.
    pub accept_irreversible: bool,
    /// What the last real run freed this session, for the dashboard.
    pub last_freed: Option<u64>,
}

impl Maintenance {
    pub fn new() -> Self {
        let mut m = Self {
            registry: Arc::new(pctools_win::actions::registry()),
            selected: BTreeSet::new(),
            job: Job::Idle,
            ctx: ActionContext::default(),
            current: Arc::new(Mutex::new(String::new())),
            accept_irreversible: false,
            last_freed: None,
        };
        m.select_profile("Quick");
        m
    }

    fn select_profile(&mut self, name: &str) {
        if let Some(p) = runner::profile(name) {
            self.selected = p.actions.iter().copied().collect();
        }
    }

    fn action(&self, id: &str) -> Option<&dyn Action> {
        self.registry.iter().find(|a| a.id() == id).map(|a| a.as_ref())
    }

    /// The finished preview, if it covers exactly the current selection.
    fn valid_preview(&self) -> Option<&RunOutput> {
        self.job.done().filter(|o| o.mode == Mode::Preview && o.ids == self.selected)
    }

    fn start(&mut self, mode: Mode, is_admin: bool, logger: &Arc<Logger>, ctx: &egui::Context) {
        let ids = self.selected.clone();
        let registry = Arc::clone(&self.registry);
        self.ctx = ActionContext::new(is_admin);
        let run_ctx = self.ctx.clone();
        let current = Arc::clone(&self.current);
        let logger = Arc::clone(logger);
        logger.info(format!(
            "{} {}",
            if mode == Mode::Preview { "Preview of" } else { "Cleaning" },
            ids.iter().copied().collect::<Vec<_>>().join(", ")
        ));
        self.job = Job::spawn(ctx, move || {
            // Keep the registry's order, not the alphabetical selection order.
            let chosen: Vec<&dyn Action> = registry.iter().filter(|a| ids.contains(a.id())).map(|a| a.as_ref()).collect();
            let results = runner::run(&chosen, mode, &run_ctx, &logger, |_, a| {
                if let Ok(mut c) = current.lock() {
                    *c = a.title().to_string();
                }
            });
            RunOutput {
                reported: false,
                mode,
                ids,
                results,
            }
        });
    }
}

/// 0: in the Quick profile, 1: everything else that is safe, 2: by name only.
fn group_of(action: &dyn Action) -> usize {
    if action.risk() == Risk::ByNameOnly {
        2
    } else if runner::profile("Quick").is_some_and(|p| p.actions.contains(&action.id())) {
        0
    } else {
        1
    }
}

fn status_color(status: Status) -> Color32 {
    match status {
        Status::Success => widgets::GOOD,
        Status::Warning => widgets::WARN,
        Status::Failed => widgets::BAD,
        Status::Skipped => Color32::GRAY,
    }
}

/// Returns true when a real cleanup just finished, so the caller can
/// refresh the health report (disk space has changed).
pub fn page(m: &mut Maintenance, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) -> bool {
    page_title(
        ui,
        "Maintenance",
        "Pick what to clean, preview exactly what would go, then clean. Nothing is deleted without a preview.",
    );
    let running = m.job.is_running();

    // ----------------------------------------------------- choose
    card(ui, "What to clean", |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Profiles").weak());
            for p in PROFILES {
                if ui
                    .add_enabled(!running, egui::Button::new(p.name))
                    .on_hover_text(p.description)
                    .clicked()
                {
                    m.select_profile(p.name);
                }
            }
            if ui.add_enabled(!running, egui::Button::new("Clear")).clicked() {
                m.selected.clear();
            }
        });
        ui.add_space(8.0);

        let preview = m.valid_preview().map(|o| o.results.clone());
        let groups = [
            "Everyday",
            "Deeper",
            "Chosen by name only: these give up something you cannot get back",
        ];
        let registry = Arc::clone(&m.registry);
        for (index, title) in groups.iter().enumerate() {
            ui.add_space(6.0);
            let header = RichText::new(*title).strong();
            ui.label(if title.starts_with("Chosen") {
                header.color(widgets::WARN)
            } else {
                header
            });
            for action in registry.iter().filter(|a| group_of(a.as_ref()) == index) {
                let id = action.id();
                let mut on = m.selected.contains(id);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!running, egui::Checkbox::new(&mut on, RichText::new(action.title())))
                        .changed()
                    {
                        if on {
                            m.selected.insert(id);
                        } else {
                            m.selected.remove(id);
                        }
                    }
                    if action.needs_admin() && !is_admin {
                        ui.label(RichText::new("needs admin").small().color(widgets::WARN));
                    }
                    if let Some(r) = preview.as_ref().and_then(|p| p.iter().find(|r| r.action == id)) {
                        let size = r.freed_bytes.filter(|b| *b > 0).map(format_bytes).unwrap_or_default();
                        ui.label(RichText::new(size).strong().color(status_color(r.status)));
                    }
                });
                ui.label(RichText::new(action.description()).small().weak());
                if let Some(r) = preview.as_ref().and_then(|p| p.iter().find(|r| r.action == id)) {
                    ui.label(RichText::new(format!("→ {}", r.detail)).small().color(status_color(r.status)));
                }
            }
        }
    });
    ui.add_space(12.0);

    // ----------------------------------------------------- preview / run
    let mut finished_cleanup = false;
    card(ui, "", |ui| {
        if let Some(secs) = m.job.elapsed_secs() {
            let current = m.current.lock().map(|c| c.clone()).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!(
                    "{current} · {} files, {} · {secs:.0} s",
                    m.ctx.progress.files.load(Ordering::Relaxed),
                    format_bytes(m.ctx.progress.bytes.load(Ordering::Relaxed))
                ));
                if ui
                    .button("Stop")
                    .on_hover_text("Stops after the file being deleted now. Nothing half-deleted is left behind.")
                    .clicked()
                {
                    m.ctx.progress.cancel.store(true, Ordering::Relaxed);
                }
            });
            return;
        }

        let by_name: Vec<&str> = m
            .selected
            .iter()
            .filter_map(|id| m.action(id))
            .filter(|a| a.risk() == Risk::ByNameOnly)
            .map(|a| a.title())
            .collect();
        let needs_admin = m.selected.iter().filter_map(|id| m.action(id)).any(|a| a.needs_admin()) && !is_admin;

        if let Some(preview) = m.valid_preview() {
            let total = runner::total_freed(&preview.results);
            ui.label(
                RichText::new(format!("Ready to free about {}", format_bytes(total)))
                    .size(18.0)
                    .strong(),
            );
            ui.label(
                RichText::new("Files in use are left alone, and anything too recent is kept, so the real number can be a little lower.")
                    .small()
                    .weak(),
            );
            if !by_name.is_empty() {
                ui.add_space(6.0);
                ui.checkbox(
                    &mut m.accept_irreversible,
                    RichText::new(format!("I understand that {} cannot be undone", by_name.join(", "))).color(widgets::WARN),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let allowed = by_name.is_empty() || m.accept_irreversible;
                if ui
                    .add_enabled(allowed, egui::Button::new(RichText::new("Clean now").strong()))
                    .clicked()
                {
                    m.start(Mode::Apply, is_admin, logger, ui.ctx());
                }
                if ui.button("Preview again").clicked() {
                    m.start(Mode::Preview, is_admin, logger, ui.ctx());
                }
            });
        } else {
            if let Some(done) = m.job.done().filter(|o| o.mode == Mode::Apply) {
                let freed = runner::total_freed(&done.results);
                ui.label(
                    RichText::new(format!("Done: {} freed", format_bytes(freed)))
                        .size(18.0)
                        .strong()
                        .color(widgets::GOOD),
                );
                for r in &done.results {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("●").color(status_color(r.status)));
                        let title = m.action(&r.action).map(|a| a.title()).unwrap_or(&r.action);
                        ui.label(RichText::new(title).strong());
                        ui.label(&r.detail);
                    });
                    if r.restart_required {
                        ui.label(RichText::new("   Restart Windows to finish this.").small().color(widgets::WARN));
                    }
                }
                ui.add_space(8.0);
            }
            if needs_admin {
                ui.label(
                    RichText::new("Some of these need administrator rights; without them those locations are skipped.")
                        .small()
                        .color(widgets::WARN),
                );
            }
            if ui
                .add_enabled(!m.selected.is_empty(), egui::Button::new(RichText::new("Preview").strong()))
                .clicked()
            {
                m.accept_irreversible = false;
                m.start(Mode::Preview, is_admin, logger, ui.ctx());
            }
        }
    });

    // React to a finished real run exactly once.
    if let Some(done) = m.job.done_mut().filter(|o| o.mode == Mode::Apply && !o.reported) {
        done.reported = true;
        m.last_freed = Some(runner::total_freed(&done.results));
        finished_cleanup = true;
    }
    finished_cleanup
}
