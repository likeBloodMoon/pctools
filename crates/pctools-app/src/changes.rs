//! "What changed on this PC": a fresh snapshot compared with a saved one.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::log::Logger;
use pctools_core::snapshot::{self, Change, Diff, Kind, Snapshot};

use crate::demo;
use crate::job::Job;
use crate::theme::{self, p};
use crate::ui::{self, Level};

#[derive(Default)]
pub struct Changes {
    /// Saved snapshots, oldest first, and the one to compare against.
    saved: Vec<(PathBuf, Snapshot)>,
    from: usize,
    take: Job<Result<Snapshot, String>>,
    loaded: bool,
}

impl Changes {
    pub fn busy(&self) -> bool {
        self.take.is_running()
    }

    fn dir() -> PathBuf {
        if demo::enabled() {
            demo::snapshots_dir()
        } else {
            snapshot::default_dir()
        }
    }

    fn load(&mut self) {
        self.saved = snapshot::list(&Self::dir())
            .into_iter()
            .filter_map(|f| snapshot::load(&f).ok().map(|s| (f, s)))
            .collect();
        // Compare the newest with the one before it.
        self.from = self.saved.len().saturating_sub(2);
        self.loaded = true;
    }

    fn take(&mut self, ctx: &egui::Context, logger: &Arc<Logger>) {
        let logger = Arc::clone(logger);
        self.take = Job::spawn(ctx, move || {
            let s = if demo::enabled() {
                Ok(demo::snapshot_now())
            } else {
                pctools_win::snapshot::take()
            }?;
            let path = snapshot::save(&Self::dir(), &s).map_err(|e| e.to_string())?;
            logger.info(format!("Snapshot saved to {}", path.display()));
            Ok(s)
        });
    }
}

pub fn view(c: &mut Changes, ui: &mut Ui, logger: &Arc<Logger>) {
    let pal = p();
    let was = c.take.is_running();
    c.take.poll();
    if !c.loaded || (was && !c.take.is_running()) {
        c.load();
    }
    // A snapshot a day is plenty; take one when the newest is older.
    let stale = c
        .saved
        .last()
        .is_none_or(|(_, s)| (chrono::Local::now() - s.taken).num_hours() >= 24);
    if stale && matches!(c.take, Job::Idle) {
        c.take(ui.ctx(), logger);
    }

    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::CAMERA).size(22.0).color(pal.accent_text));
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width() - 160.0);
                ui.label(RichText::new("Snapshots of how this PC is set up").font(theme::semibold(15.0)).color(pal.text));
                ui::caption(
                    ui,
                    "Services, drivers, scheduled tasks, what starts with Windows, programs, Store apps, network settings, hooks into Windows and trusted certificates. Read only.",
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::button_enabled(ui, !c.busy(), icon::CAMERA, "Take one now").clicked() {
                    c.take(ui.ctx(), logger);
                }
            });
        });
        if let Some(secs) = c.take.elapsed_secs() {
            ui.add_space(6.0);
            ui::working(ui, &format!("Reading how this PC is set up… {secs:.0} s"));
        }
        if let Some(Err(e)) = c.take.done() {
            ui.add_space(6.0);
            ui::info_bar(ui, Level::Caution, "", e);
        }
    });
    ui.add_space(12.0);

    if c.saved.len() < 2 {
        ui::secondary(
            ui,
            "The first snapshot is the starting point. Changes show here from the next one, taken automatically when you open this page a day or more later.",
        );
        return;
    }
    let new = &c.saved[c.saved.len() - 1].1;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Changes since").color(pal.text2));
        let label = |s: &Snapshot| s.taken.format("%-d %B %Y, %H:%M").to_string();
        egui::ComboBox::from_id_salt("snap-from")
            .icon(ui::combo_caret)
            .selected_text(label(&c.saved[c.from].1))
            .show_ui(ui, |ui| {
                for (i, (_, s)) in c.saved.iter().enumerate().take(c.saved.len() - 1).rev() {
                    ui.selectable_value(&mut c.from, i, label(s));
                }
            });
        ui.label(RichText::new(format!("to {}", label(new))).color(pal.text2));
    });
    ui.add_space(8.0);

    let changes = snapshot::diff(&c.saved[c.from].1, new);
    if changes.is_empty() {
        ui::card(ui, |ui| {
            ui.label(
                RichText::new(format!("{}  Nothing changed", icon::CHECK_CIRCLE))
                    .font(theme::semibold(15.0))
                    .color(pal.good),
            );
        });
    }
    // Places unwanted software settles first, then the rest.
    let mut kinds: Vec<Kind> = changes.iter().map(|d| d.kind).collect();
    kinds.dedup();
    kinds.sort_by_key(|k| (!k.sensitive(), *k));
    for kind in kinds {
        let group: Vec<&Diff> = changes.iter().filter(|d| d.kind == kind).collect();
        ui::section(ui, &format!("{} · {}", kind.label(), group.len()));
        ui::card(ui, |ui| {
            for d in group {
                let (glyph, color, text) = match &d.change {
                    Change::Added { value } => (icon::PLUS_CIRCLE, pal.caution, format!("New: {value}")),
                    Change::Removed { value } => (icon::MINUS_CIRCLE, pal.text2, format!("Gone: {value}")),
                    Change::Changed { from, to } => {
                        let (from, to) = snapshot::differing(from, to);
                        (icon::ARROWS_LEFT_RIGHT, pal.accent_text, format!("Was {from}, now {to}"))
                    }
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(glyph).color(color));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&d.key).color(pal.text));
                        if !text.ends_with(": ") {
                            ui.label(RichText::new(text).small().color(pal.text2));
                        }
                    });
                });
                ui.add_space(2.0);
            }
        });
    }
    for k in &new.unread {
        ui::caption(
            ui,
            &format!("{} could not be read in the newest snapshot and is left out.", k.label()),
        );
    }
}
