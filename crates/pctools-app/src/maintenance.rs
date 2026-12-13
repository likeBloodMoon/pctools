//! The Maintenance page: choose, preview, then clean.
//!
//! The safety rule is enforced by the page's state: "Clean now" exists only
//! for a preview of exactly the current selection. Change a checkbox and the
//! preview is gone, so nothing runs that was not looked at first.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::action::{Action, ActionContext, ActionResult, Mode, Risk, Status};
use pctools_core::format::format_bytes;
use pctools_core::log::Logger;
use pctools_core::profiles::OwnProfiles;
use pctools_core::runner::{self, PROFILES};

use crate::job::Job;
use crate::theme::p;
use crate::ui::{self, Level};

pub type Registry = Arc<Vec<Box<dyn Action>>>;

pub struct RunOutput {
    /// Set once the page has reacted to this run finishing.
    pub reported: bool,
    pub mode: Mode,
    /// Stopped before every action ran; a stopped preview unlocks nothing.
    pub cancelled: bool,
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
    pub own: OwnProfiles,
    /// The name typed for "Save as profile", and what came of it.
    new_name: String,
    save_error: Option<String>,
    pub schedules: crate::schedules::Schedules,
    /// Cleanup rows open to their details, and the journal read for them.
    open: BTreeSet<&'static str>,
    journal: Option<Vec<pctools_core::journal::Entry>>,
    /// The run in `job` deletes, rather than previews.
    applying: bool,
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
            own: OwnProfiles::load(&OwnProfiles::default_path()),
            new_name: String::new(),
            save_error: None,
            schedules: crate::schedules::Schedules::new(),
            applying: false,
            open: BTreeSet::new(),
            journal: None,
        };
        m.select_profile("Quick");
        m
    }

    /// For pictures of a cleanup's details.
    #[cfg(test)]
    pub fn open_row(&mut self, id: &'static str) {
        self.open.insert(id);
    }

    fn select_profile(&mut self, name: &str) {
        if let Some(p) = runner::profile(name) {
            self.selected = p.actions.iter().copied().collect();
        } else if let Some(p) = self.own.find(name) {
            let ids: Vec<&'static str> = self
                .registry
                .iter()
                .map(|a| a.id())
                .filter(|id| p.actions.iter().any(|x| x == id))
                .collect();
            self.selected = ids.into_iter().collect();
        }
    }

    /// Saves the ticked actions under the typed name.
    fn save_profile(&mut self) {
        let ids: Vec<&str> = self.selected.iter().copied().collect();
        let path = OwnProfiles::default_path();
        let result = runner::select(&self.registry, &ids, true)
            .and_then(|chosen| self.own.put(&self.new_name, chosen.iter().map(|a| a.id().to_string()).collect()))
            .and_then(|_| self.own.save(&path));
        self.save_error = result.err().map(|e| format!("{e}"));
        if self.save_error.is_none() {
            self.new_name.clear();
        }
    }

    fn action(&self, id: &str) -> Option<&dyn Action> {
        self.registry.iter().find(|a| a.id() == id).map(|a| a.as_ref())
    }

    /// The finished preview, if it covers exactly the current selection.
    fn valid_preview(&self) -> Option<&RunOutput> {
        self.job.done().filter(|o| covers(o, &self.selected))
    }

    /// A cleanup is deleting files now.
    pub fn cleaning(&self) -> bool {
        self.applying && self.job.is_running()
    }

    fn start(&mut self, mode: Mode, is_admin: bool, logger: &Arc<Logger>, ctx: &egui::Context) {
        if mode == Mode::Apply && !crate::work::free(ctx) {
            return;
        }
        self.applying = mode == Mode::Apply;
        self.journal = None;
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
            let receipt = mode == Mode::Apply && !crate::demo::enabled();
            let before = if receipt { pctools_win::receipts::free_now() } else { None };
            let results = runner::run(&chosen, mode, &run_ctx, &logger, |_, a| {
                if let Ok(mut c) = current.lock() {
                    *c = a.title().to_string();
                }
            });
            if receipt {
                let what = match chosen.as_slice() {
                    [one] => format!("Cleaned up: {}", one.title()),
                    many => format!("Cleaned up {} items", many.len()),
                };
                pctools_win::receipts::record_free_space(&what, before);
            }
            RunOutput {
                reported: false,
                mode,
                cancelled: run_ctx.cancelled(),
                ids,
                results,
            }
        });
    }
}

/// A finished, complete preview of exactly `selected`.
fn covers(o: &RunOutput, selected: &BTreeSet<&'static str>) -> bool {
    o.mode == Mode::Preview && !o.cancelled && &o.ids == selected
}

/// What a cleanup does, what its last preview found where, and what it
/// freed each time it ran, as the lower part of its row.
fn cleanup_details(ui: &mut Ui, action: &dyn Action, preview: Option<&ActionResult>, entries: &[pctools_core::journal::Entry]) {
    let pal = p();
    ui::row_details(ui, |ui| {
        // The row shows the description until a preview replaces it.
        if preview.is_some() {
            ui.label(RichText::new(action.description()).color(pal.text2));
            ui.add_space(8.0);
        }
        let tiles = [
            (
                icon::SHIELD,
                "Rights",
                if action.needs_admin() { "Administrator" } else { "Your account" }.to_string(),
            ),
            (
                icon::ARROW_COUNTER_CLOCKWISE,
                "Undo",
                if action.risk() == Risk::ByNameOnly {
                    "Can't be undone"
                } else {
                    "Nothing worth keeping"
                }
                .to_string(),
            ),
        ];
        ui::fact_tiles(ui, &tiles);
        if let Some(r) = preview.filter(|r| !r.changes.is_empty()) {
            ui.add_space(12.0);
            ui.label(
                RichText::new("The last preview found")
                    .font(crate::theme::semibold(14.0))
                    .color(pal.text),
            );
            ui.add_space(4.0);
            let mut changes: Vec<_> = r.changes.iter().collect();
            changes.sort_by_key(|c| std::cmp::Reverse(c.bytes.unwrap_or(0)));
            for c in changes.iter().take(8) {
                ui.horizontal(|ui| {
                    ui::fixed(ui, 90.0, egui::Align::Max, |ui| {
                        ui.label(RichText::new(c.bytes.map(format_bytes).unwrap_or_default()).color(pal.text))
                    });
                    ui.label(RichText::new(&c.target).color(pal.text2));
                });
            }
            if changes.len() > 8 {
                ui::caption(ui, &format!("and {} more places", changes.len() - 8));
            }
        }
        ui.add_space(12.0);
        ui.label(RichText::new("Run by PC Tools").font(crate::theme::semibold(14.0)).color(pal.text));
        ui.add_space(4.0);
        let mine: Vec<_> = entries.iter().rev().filter(|e| e.action == action.id()).take(6).collect();
        if mine.is_empty() {
            ui::caption(ui, "PC Tools hasn't run it on this PC yet.");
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

fn status_level(status: Status) -> Level {
    match status {
        Status::Success => Level::Good,
        Status::Warning => Level::Caution,
        Status::Failed => Level::Bad,
        Status::Skipped => Level::Neutral,
    }
}

fn action_icon(id: &str) -> &'static str {
    match id {
        "temp" => icon::CLOCK_COUNTER_CLOCKWISE,
        "recycle-bin" => icon::TRASH,
        "browser-cache" => icon::GLOBE,
        "dns-cache" => icon::ADDRESS_BOOK,
        "app-caches" => icon::APP_WINDOW,
        "shader-cache" => icon::GAME_CONTROLLER,
        "thumbnail-cache" => icon::IMAGES,
        "crash-dumps" => icon::BUG,
        "windows-logs" => icon::SCROLL,
        "windows-update-cache" => icon::CLOUD_ARROW_DOWN,
        "delivery-optimization" => icon::SHARE_NETWORK,
        "dev-caches" => icon::CODE,
        "component-store" => icon::STACK,
        "prefetch" => icon::LIGHTNING,
        "windows-old" => icon::CLOCK_COUNTER_CLOCKWISE,
        "upgrade-leftovers" => icon::PACKAGE,
        _ => icon::BROOM,
    }
}

/// Returns true when a real cleanup just finished, so the caller can
/// refresh the health report (disk space has changed).
pub fn page(m: &mut Maintenance, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) -> bool {
    let pal = p();
    ui::page_header(
        ui,
        "Maintenance",
        "Pick what to clean, preview exactly what would go, then clean. Nothing is deleted without a preview.",
    );
    let running = m.job.is_running();

    ui.horizontal(|ui| {
        ui.label(RichText::new("Start from a profile").color(pal.text2));
        // The Repair profile lives on the Repair page.
        let registry = Arc::clone(&m.registry);
        let fits = |ids: &[&str]| ids.iter().all(|id| registry.iter().any(|a| a.id() == *id));
        for profile in PROFILES.iter().filter(|p| fits(p.actions)) {
            if ui::button_enabled(ui, !running, "", profile.name)
                .on_hover_text(profile.description)
                .clicked()
            {
                m.select_profile(profile.name);
            }
        }
        let mut delete = None;
        for profile in m.own.profiles.clone() {
            let ids: Vec<&str> = profile.actions.iter().map(String::as_str).collect();
            if !fits(&ids) {
                continue;
            }
            let r = ui::button_enabled(ui, !running, icon::USER, &profile.name)
                .on_hover_text(format!("Yours: {}. Right-click to delete.", profile.actions.join(", ")));
            if r.clicked() {
                m.select_profile(&profile.name);
            }
            r.context_menu(|ui| {
                if ui.button("Delete this profile").clicked() {
                    delete = Some(profile.name.clone());
                }
            });
        }
        if let Some(name) = delete {
            m.own.remove(&name);
            if let Err(e) = m.own.save(&OwnProfiles::default_path()) {
                m.save_error = Some(e.to_string());
            }
        }
    });
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut m.new_name).hint_text("Name").desired_width(160.0));
        let ok = !m.new_name.trim().is_empty() && !m.selected.is_empty();
        if ui::button_enabled(ui, ok && !running, icon::FLOPPY_DISK, "Save selection as a profile").clicked() {
            m.save_profile();
        }
        if let Some(e) = &m.save_error {
            ui.label(RichText::new(e).color(p().bad));
        }
    });

    let preview = m.valid_preview().map(|o| o.results.clone());
    let groups = [
        ("Everyday", ""),
        ("Deeper cleaning", ""),
        (
            "Can't be undone",
            "These give up something that cannot be got back, so they are never part of a profile.",
        ),
    ];
    let registry = Arc::clone(&m.registry);
    for (index, (title, note)) in groups.iter().enumerate() {
        ui::section(ui, title);
        if !note.is_empty() {
            ui::info_bar(ui, Level::Caution, "", note);
            ui.add_space(6.0);
        }
        for action in registry.iter().filter(|a| group_of(a.as_ref()) == index) {
            let id = action.id();
            let result = preview.as_ref().and_then(|p| p.iter().find(|r| r.action == id)).cloned();
            // What it is stays; what the preview found goes under it.
            let description = match &result {
                Some(r) => format!("{}\nPreview: {}", action.description(), r.detail),
                None => action.description().to_string(),
            };
            let blocked = action.needs_admin() && !is_admin;
            let mut on = m.selected.contains(id);
            ui.push_id(id, |ui| {
                let open = m.open.contains(id);
                ui::revealed(ui, &[id], |ui| {
                    ui::settings_row(ui, action_icon(id), action.title(), &description, |ui| {
                        if blocked {
                            ui::admin_badge(ui);
                        }
                        if let Some(r) = &result {
                            let level = status_level(r.status);
                            match r.freed_bytes.filter(|b| *b > 0) {
                                Some(bytes) => {
                                    ui.label(
                                        RichText::new(format_bytes(bytes))
                                            .font(crate::theme::semibold(14.0))
                                            .color(pal.text),
                                    );
                                }
                                None => {
                                    ui.label(RichText::new(level.icon()).size(16.0).color(level.color()));
                                }
                            }
                        }
                        // It stays pickable, so a profile saved without admin
                        // keeps it; the run skips it and says so.
                        if ui::checkbox(ui, &mut on, !running).changed() {
                            if on {
                                m.selected.insert(id);
                            } else {
                                m.selected.remove(id);
                            }
                        }
                        if ui::caret(ui, open, "What it cleans, what the last preview found, and what it freed before").clicked() {
                            if open {
                                m.open.remove(id);
                            } else {
                                m.open.insert(id);
                                m.journal = None;
                            }
                        }
                    });
                });
                if open {
                    let entries = m
                        .journal
                        .get_or_insert_with(|| logger.journal().map(|j| j.read().entries).unwrap_or_default());
                    cleanup_details(ui, action.as_ref(), result.as_ref(), entries);
                }
            });
        }
    }
    ui.add_space(16.0);

    // What a run is doing or did; the bar pinned under the page starts it.
    let mut finished_cleanup = false;
    let done = m.job.done().filter(|o| o.mode == Mode::Apply);
    if m.job.is_running() || done.is_some() {
        ui::card(ui, |ui| {
            if let Some(done) = done {
                let freed = runner::total_freed(&done.results);
                ui.label(
                    RichText::new(format!("{}  Done: {} freed", icon::CHECK_CIRCLE, format_bytes(freed)))
                        .font(crate::theme::semibold(20.0))
                        .color(pal.good),
                );
                for r in &done.results {
                    let level = status_level(r.status);
                    let title = m.action(&r.action).map(|a| a.title()).unwrap_or(&r.action);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(level.icon()).color(level.color()));
                        ui.label(RichText::new(title).color(pal.text));
                        ui.label(RichText::new(&r.detail).color(pal.text2));
                    });
                    if r.restart_required {
                        ui::caption(ui, "   Restart Windows to finish this.");
                    }
                }
                ui.add_space(6.0);
            }
            crate::steps_view::show(ui, "maintenance", &m.ctx.steps);
        });
    }

    ui.add_space(16.0);
    crate::schedules::section(&mut m.schedules, ui, is_admin, logger, &m.own);

    // React to a finished real run exactly once.
    if let Some(done) = m.job.done_mut().filter(|o| o.mode == Mode::Apply && !o.reported) {
        done.reported = true;
        m.last_freed = Some(runner::total_freed(&done.results));
        finished_cleanup = true;
    }
    finished_cleanup
}

/// The bar pinned under the page, so it stays in sight while the list
/// scrolls: how many are picked and Preview; what the preview found and
/// Clean now; or the run and Stop.
pub fn footer(m: &mut Maintenance, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    let pal = p();
    ui::card(ui, |ui| {
        if let Some(secs) = m.job.elapsed_secs() {
            let current = m.current.lock().map(|c| c.clone()).unwrap_or_default();
            let cancel = &m.ctx.progress.cancel;
            ui::beside_controls(
                ui,
                |ui| {
                    ui::working(
                        ui,
                        &format!(
                            "{current} · {} files, {} · {secs:.0} s",
                            m.ctx.progress.files.load(Ordering::Relaxed),
                            format_bytes(m.ctx.progress.bytes.load(Ordering::Relaxed))
                        ),
                    )
                },
                |ui| {
                    if ui::button(ui, icon::STOP, "Stop")
                        .on_hover_text("Stops after the file being deleted now.")
                        .clicked()
                    {
                        cancel.store(true, Ordering::Relaxed);
                    }
                },
            );
            return;
        }
        let Some(preview) = m.valid_preview() else {
            ui.horizontal(|ui| {
                if ui::primary_enabled(ui, !m.selected.is_empty(), icon::MAGNIFYING_GLASS, "Preview").clicked() {
                    m.accept_irreversible = false;
                    m.start(Mode::Preview, is_admin, logger, ui.ctx());
                }
                let skipped = if is_admin {
                    0
                } else {
                    m.selected.iter().filter_map(|id| m.action(id)).filter(|a| a.needs_admin()).count()
                };
                ui::caption(
                    ui,
                    &if skipped > 0 {
                        let verb = if skipped == 1 { "needs" } else { "need" };
                        format!("{} selected · {skipped} {verb} admin and will be skipped", m.selected.len())
                    } else {
                        format!("{} selected", m.selected.len())
                    },
                );
                if !m.selected.is_empty() && ui::link(ui, "Clear selection").clicked() {
                    m.selected.clear();
                }
            });
            return;
        };
        let total = runner::total_freed(&preview.results);
        // What runs without freeing space, such as clearing the DNS cache.
        let still: Vec<&str> = preview
            .results
            .iter()
            .filter(|r| r.status == Status::Success && r.freed_bytes.is_none())
            .filter_map(|r| m.action(&r.action).map(|a| a.title()))
            .collect();
        let by_name: Vec<&str> = m
            .selected
            .iter()
            .filter_map(|id| m.action(id))
            .filter(|a| a.risk() == Risk::ByNameOnly)
            // Without admin the run skips these, so there is nothing to agree to.
            .filter(|a| is_admin || !a.needs_admin())
            .map(|a| a.title())
            .collect();
        if total > 0 {
            ui.label(
                RichText::new(format!("Ready to free about {}", format_bytes(total)))
                    .font(crate::theme::semibold(18.0))
                    .color(pal.text),
            );
            ui::caption(
                ui,
                "Files in use are left alone and anything too recent is kept, so the real number can be a little lower.",
            );
        } else {
            ui.label(RichText::new("Nothing to free").font(crate::theme::semibold(18.0)).color(pal.text));
            ui::caption(
                ui,
                &if still.is_empty() {
                    "None of what you picked holds anything to clean right now.".to_string()
                } else {
                    format!("Clean now will still run: {}.", still.join(", "))
                },
            );
        }
        let mut accept = m.accept_irreversible;
        if !by_name.is_empty() {
            ui.add_space(4.0);
            ui::check_label(
                ui,
                &mut accept,
                &format!(
                    "I understand that cleaning {} cannot be undone",
                    match by_name.as_slice() {
                        [rest @ .., last] if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
                        _ => by_name.join(""),
                    }
                ),
            );
        }
        ui.add_space(6.0);
        let mut clean = false;
        let mut again = false;
        ui.horizontal(|ui| {
            let allowed = (by_name.is_empty() || accept) && crate::work::free(ui.ctx());
            // Clean now is the main action only when it would do something.
            clean = if total > 0 || !still.is_empty() {
                ui::primary_enabled(ui, allowed, icon::BROOM, "Clean now").clicked()
            } else {
                ui::button_enabled(ui, false, icon::BROOM, "Clean now").clicked()
            };
            again = ui::button(ui, icon::ARROWS_CLOCKWISE, "Preview again").clicked();
        });
        crate::work::note(ui);
        m.accept_irreversible = accept;
        if clean {
            m.start(Mode::Apply, is_admin, logger, ui.ctx());
        } else if again {
            m.start(Mode::Preview, is_admin, logger, ui.ctx());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_preview_of_the_selection_unlocks_cleaning() {
        let selected: BTreeSet<&'static str> = ["temp", "windows-old"].into();
        let out = |mode, cancelled, ids: &[&'static str]| RunOutput {
            reported: false,
            mode,
            cancelled,
            ids: ids.iter().copied().collect(),
            results: vec![],
        };
        assert!(covers(&out(Mode::Preview, false, &["temp", "windows-old"]), &selected));
        assert!(
            !covers(&out(Mode::Preview, true, &["temp", "windows-old"]), &selected),
            "stopped halfway"
        );
        assert!(!covers(&out(Mode::Preview, false, &["temp"]), &selected), "selection changed");
        assert!(
            !covers(&out(Mode::Apply, false, &["temp", "windows-old"]), &selected),
            "a run is not a preview"
        );
    }
}
