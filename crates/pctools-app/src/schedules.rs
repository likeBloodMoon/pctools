//! The Schedules card on the Maintenance page: profiles run by Windows
//! Task Scheduler while you are signed in.

use std::sync::Arc;

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::journal::Undo;
use pctools_core::log::Logger;
use pctools_core::profiles::{DAYS, Every, OwnProfiles, Schedule, ScheduledTask, parse_time};
use pctools_core::runner::PROFILES;

use crate::demo;
use crate::job::Job;
use crate::theme::p;
use crate::ui::{self, Level};

pub struct Schedules {
    list: Job<Result<Vec<ScheduledTask>, String>>,
    change: Job<Result<String, String>>,
    profile: String,
    every: usize,
    weekday: u8,
    month_day: u8,
    at: String,
    seen: bool,
}

impl Schedules {
    pub fn new() -> Self {
        Self {
            list: Job::Idle,
            change: Job::Idle,
            profile: "Quick".into(),
            every: 1,
            weekday: 0,
            month_day: 1,
            at: "10:00".into(),
            seen: false,
        }
    }

    pub fn busy(&self) -> bool {
        self.list.is_running() || self.change.is_running()
    }

    /// A schedule is being created or removed.
    pub fn changing(&self) -> bool {
        self.change.is_running()
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        self.list = Job::spawn(ctx, || {
            if demo::enabled() {
                Ok(demo::schedules())
            } else {
                pctools_win::schedule::list()
            }
        });
    }

    /// Runs `work`; when it changed something (`journal`), writes it to the
    /// change journal with `undo`.
    fn change(
        &mut self,
        ctx: &egui::Context,
        logger: &Arc<Logger>,
        journal: bool,
        undo: Option<Undo>,
        work: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        let logger = Arc::clone(logger);
        self.change = Job::spawn(ctx, move || {
            let r = if demo::enabled() {
                Ok("Done (demo: nothing was scheduled).".into())
            } else {
                work()
            };
            match &r {
                Ok(m) => {
                    logger.info(m.clone());
                    if journal {
                        logger.note("schedule", m, "", undo);
                    }
                }
                Err(e) => logger.warn(format!("Schedule: {e}")),
            }
            r
        });
    }

    fn schedule(&self, is_admin: bool) -> Result<Schedule, String> {
        let every = match self.every {
            0 => Every::Day,
            1 => Every::Week(self.weekday),
            _ => Every::Month(self.month_day),
        };
        Ok(Schedule {
            profile: self.profile.clone(),
            every,
            at: parse_time(&self.at).map_err(|e| e.to_string())?,
            elevated: is_admin,
        })
    }
}

pub fn section(s: &mut Schedules, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>, own: &OwnProfiles) {
    let pal = p();
    if !s.seen {
        s.seen = true;
        s.refresh(ui.ctx());
    }
    s.list.poll();
    if let Job::Running { .. } = s.change {
        s.change.poll();
        if !s.change.is_running() {
            s.refresh(ui.ctx());
        }
    }

    ui::section(ui, "Schedules");
    ui::card(ui, |ui| {
        match s.list.done() {
            None => ui::working(ui, "Reading Task Scheduler…"),
            Some(Err(e)) => ui::info_bar(ui, Level::Caution, "", &format!("Task Scheduler could not be read: {e}")),
            Some(Ok(tasks)) if tasks.is_empty() => ui::secondary(ui, "Nothing is scheduled yet."),
            Some(Ok(tasks)) => {
                let mut remove = None;
                let mut run = None;
                for t in tasks {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon::CALENDAR_CHECK).size(18.0).color(pal.accent_text));
                        ui::beside_controls(
                            ui,
                            |ui| {
                                let what = if t.profile == "Health" {
                                    "Health report".to_string()
                                } else {
                                    t.profile.clone()
                                };
                                ui.label(RichText::new(what).color(pal.text));
                                let last = if t.last_run.is_empty() {
                                    t.last_outcome().to_string()
                                } else {
                                    format!("{} ({})", t.last_outcome(), t.last_run)
                                };
                                // The times are Task Scheduler's own text, in the PC's
                                // date format: reading them as dates would mean parsing
                                // a language's format.
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("Next: {} · Last: {last}", t.next_run))
                                            .small()
                                            .color(ui::faint(ui)),
                                    )
                                    .wrap(),
                                );
                            },
                            |ui| {
                                if ui::button_enabled(ui, !s.busy(), icon::PLAY, "Run now").clicked() {
                                    run = Some(t.profile.clone());
                                }
                                if ui::button_enabled(ui, !s.busy(), icon::TRASH, "Remove").clicked() {
                                    remove = Some(t.profile.clone());
                                }
                            },
                        );
                    });
                    ui.add_space(4.0);
                }
                if let Some(name) = remove {
                    s.change(ui.ctx(), logger, true, None, move || {
                        pctools_win::schedule::remove(&name).map(|_| format!("Schedule removed: {name}"))
                    });
                }
                if let Some(name) = run {
                    s.change(ui.ctx(), logger, false, None, move || {
                        pctools_win::schedule::run_now(&name).map(|_| format!("Started {name}"))
                    });
                }
            }
        }
        ui.add_space(10.0);

        // ------------------------------------------------ add one
        ui.horizontal_wrapped(|ui| {
            let mut names: Vec<String> = vec!["Health".into()];
            names.extend(PROFILES.iter().map(|p| p.name.to_string()));
            names.extend(own.profiles.iter().map(|p| p.name.clone()));
            let label = |n: &str| {
                if n == "Health" {
                    "Health report".to_string()
                } else {
                    n.to_string()
                }
            };
            egui::ComboBox::from_id_salt("sched-profile")
                .icon(ui::combo_caret)
                .selected_text(label(&s.profile))
                .show_ui(ui, |ui| {
                    for n in &names {
                        ui.selectable_value(&mut s.profile, n.clone(), label(n));
                    }
                });
            egui::ComboBox::from_id_salt("sched-every")
                .icon(ui::combo_caret)
                .selected_text(["Every day", "Every week", "Every month"][s.every])
                .show_ui(ui, |ui| {
                    for (i, t) in ["Every day", "Every week", "Every month"].iter().enumerate() {
                        ui.selectable_value(&mut s.every, i, *t);
                    }
                });
            match s.every {
                1 => {
                    egui::ComboBox::from_id_salt("sched-day")
                        .icon(ui::combo_caret)
                        .selected_text(DAYS[s.weekday as usize])
                        .show_ui(ui, |ui| {
                            for (i, d) in DAYS.iter().enumerate() {
                                ui.selectable_value(&mut s.weekday, i as u8, *d);
                            }
                        });
                }
                2 => {
                    ui.label(RichText::new("on day").color(pal.text2));
                    ui.add(egui::DragValue::new(&mut s.month_day).range(1..=28));
                }
                _ => {}
            }
            ui.label(RichText::new("at").color(pal.text2));
            ui.add(egui::TextEdit::singleline(&mut s.at).desired_width(64.0));
        });
        ui.add_space(6.0);
        match s.schedule(is_admin) {
            Ok(plan) => {
                let rights = if is_admin {
                    "It runs with administrator rights, while you are signed in."
                } else {
                    "It runs without administrator rights, so system-wide parts are skipped. Restart as admin to schedule with them."
                };
                ui::caption(ui, &format!("{}. {rights}", plan.describe()));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui::primary_enabled(ui, !s.busy(), icon::CALENDAR_PLUS, "Schedule it").clicked() {
                        let undo = Some(Undo::Schedule {
                            profile: plan.profile.clone(),
                        });
                        s.change(ui.ctx(), logger, true, undo, move || {
                            let reports = pctools_win::documents_dir().unwrap_or_default().join("PC Tools");
                            let cli = pctools_win::schedule::cli_path()?;
                            pctools_win::schedule::create(&plan, &cli, &reports).map(|_| format!("Scheduled: {}", plan.describe()))
                        });
                    }
                    match s.change.done() {
                        Some(Ok(m)) => ui::caption(ui, m),
                        Some(Err(e)) => {
                            ui.label(RichText::new(e).color(pal.bad));
                        }
                        None if s.change.is_running() => ui::working(ui, "Talking to Task Scheduler…"),
                        None => {}
                    }
                });
            }
            Err(e) => {
                ui.label(RichText::new(e).color(pal.caution));
            }
        }
    });
}
