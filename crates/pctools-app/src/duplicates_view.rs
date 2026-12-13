//! "Identical files" on the Storage page: files with the same bytes, the
//! largest waste first. It only reports: each copy can be shown in Explorer
//! or have its path copied, and nothing here deletes anything.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use eframe::egui::{self, FontId, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::duplicates::{DEFAULT_MINIMUM, Duplicates, Group, Options, left_out_by_reason, why_left_out};
use pctools_core::format::{count, format_bytes};
use pctools_core::log::Logger;
use pctools_core::usage::ScanProgress;

use crate::demo;
use crate::job::Job;
use crate::theme::p;
use crate::ui::{self, Level};
use crate::widgets;

const HELP: &str = "storage/duplicates";

pub struct DuplicatesView {
    path: String,
    minimum: u64,
    pub(crate) progress: Arc<ScanProgress>,
    /// Shared, so drawing the result each frame doesn't copy it.
    pub(crate) job: Job<Result<Arc<Duplicates>, String>>,
    /// Kept on screen, dimmed, while the next search runs.
    pub(crate) previous: Option<Arc<Duplicates>>,
    /// Open groups, by their first name, so they stay open while a new
    /// search runs over the old result.
    pub(crate) open: HashSet<PathBuf>,
    /// Each group row's height when last drawn, to lay out only those in view.
    heights: Vec<f32>,
    /// The rows drawn last frame and where, to find the one keyboard focus
    /// is in.
    drawn: Vec<(usize, egui::Rangef)>,
    /// Rows drawn even out of view, so Tab and Shift+Tab always have the
    /// next row to move to: the focused one and its neighbours, and both
    /// ends of the list for focus coming in from the ? or from below.
    near: Vec<usize>,
}

impl DuplicatesView {
    pub fn new() -> Self {
        let path = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(|p| PathBuf::from(p).display().to_string())
            .unwrap_or_default();
        let mut v = Self {
            path,
            minimum: DEFAULT_MINIMUM,
            progress: Arc::new(ScanProgress::default()),
            job: Job::Idle,
            previous: None,
            open: HashSet::new(),
            heights: Vec::new(),
            drawn: Vec::new(),
            near: Vec::new(),
        };
        if demo::enabled() {
            // Screenshots: a finished search, with the group that has a
            // hard link open.
            let found = demo::duplicates();
            v.path = found.root.display().to_string();
            if let Some(g) = found.groups.iter().find(|g| g.files.iter().any(|m| m.names.len() > 1)) {
                v.open.insert(g.files[0].names[0].clone());
            }
            v.job = Job::Done(Ok(Arc::new(found)));
        }
        v
    }

    /// Picks up a finished search, whichever page is showing.
    pub fn poll(&mut self) {
        let was_running = self.job.is_running();
        self.job.poll();
        if was_running && !self.job.is_running() {
            self.heights.clear();
        }
    }

    /// The group row keyboard focus is in. The focused widget's place and
    /// the rows' are both from the frame before, so scrolling moves them alike.
    fn focused_row(&self, ctx: &egui::Context) -> Option<usize> {
        let focused = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id))?;
        self.drawn
            .iter()
            .find(|(_, r)| r.contains(focused.rect.center().y))
            .map(|&(i, _)| i)
    }

    pub fn busy(&self) -> bool {
        self.job.is_running()
    }
}

fn start(v: &mut DuplicatesView, ctx: &egui::Context, logger: &Arc<Logger>) {
    let root = PathBuf::from(v.path.trim());
    if let Job::Done(Ok(found)) = std::mem::take(&mut v.job) {
        v.previous = Some(found);
    }
    v.progress = Arc::new(ScanProgress::default());
    let progress = Arc::clone(&v.progress);
    let logger = Arc::clone(logger);
    let minimum = v.minimum;
    logger.info(format!("Looking for identical files under {}", root.display()));
    v.job = Job::spawn(ctx, move || {
        if demo::enabled() {
            std::thread::sleep(std::time::Duration::from_secs(2));
            return Ok(Arc::new(demo::duplicates()));
        }
        let options = Options {
            minimum_size: minimum,
            leave_out: pctools_win::duplicates::system_folders(&root),
            ..Options::default()
        };
        let result = pctools_win::duplicates::find(&root, &options, &progress)
            .map(Arc::new)
            .map_err(|e| format!("Cannot search {}: {e}", root.display()));
        match &result {
            Ok(d) => logger.info(format!(
                "Identical files under {}: {} in {}, {} files looked at, {} ms{}",
                root.display(),
                format_bytes(d.wasted),
                count(d.group_count, "group"),
                d.files,
                d.duration_ms,
                if d.cancelled { ", stopped early" } else { "" }
            )),
            Err(e) => logger.warn(e),
        }
        result
    });
}

pub fn section(v: &mut DuplicatesView, ui: &mut Ui, is_admin: bool, logger: &Arc<Logger>) {
    v.poll();
    v.near.clear();
    if let Some(i) = v.focused_row(ui.ctx()) {
        v.near.extend([i.saturating_sub(1), i, i + 1]);
    }
    if ui.ctx().memory(|m| m.focused()).is_some() {
        v.near.extend([0, usize::MAX]);
    }
    let running = v.job.is_running();

    let mut go = false;
    ui::revealed(ui, &["storage/duplicates"], |ui| {
        ui::section(ui, "Identical files");
        ui::card(ui, |ui| {
            let (path, minimum, progress) = (&mut v.path, &mut v.minimum, &v.progress);
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::FOLDER_OPEN).size(18.0).color(p().text2));
                let entered = ui::beside_controls(
                    ui,
                    |ui| {
                        let edit = ui.add_enabled(
                            !running,
                            egui::TextEdit::singleline(path)
                                .desired_width(ui.available_width())
                                .margin(egui::vec2(8.0, 6.0)),
                        );
                        edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, !running, "Folder to search"));
                        edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !running
                    },
                    |ui| {
                        ui.add_enabled_ui(!running, |ui| {
                            ui.push_id("minimum", |ui| {
                                ui.allocate_ui(egui::vec2(196.0, 32.0), |ui| {
                                    ui::segmented(
                                        ui,
                                        minimum,
                                        &[
                                            (1 << 20, "1 MB", "Files of 1 MB and larger"),
                                            (10 << 20, "10 MB", "Files of 10 MB and larger"),
                                            (100 << 20, "100 MB", "Files of 100 MB and larger"),
                                        ],
                                    );
                                });
                            });
                        });
                        if running {
                            if ui::button(ui, icon::STOP, "Stop").clicked() {
                                progress.cancel.store(true, Ordering::Relaxed);
                            }
                        } else if ui::primary_button(ui, icon::COPY, "Find identical files").clicked() {
                            go = true;
                        }
                        ui::help_button(ui, HELP);
                    },
                );
                go |= entered;
            });
            ui.add_space(6.0);
            status(v, ui, is_admin);
        });
    });
    if go {
        start(v, ui.ctx(), logger);
    }

    let shown = match v.job.done() {
        Some(Ok(found)) => Some(Arc::clone(found)),
        _ if running => v.previous.clone(),
        _ => None,
    };
    if let Some(found) = shown
        && !found.groups.is_empty()
    {
        ui.add_space(8.0);
        // The previous result stays while the next search runs, said in
        // words: dimmed, its text would be too faint to read.
        if running {
            ui::info_bar(ui, Level::Info, "Last result", "Shown until the search that is running finishes.");
            ui.add_space(4.0);
        }
        groups(v, ui, &found);
    } else {
        v.drawn.clear();
    }
}

/// What the search is doing, or what it found, under the controls.
fn status(v: &DuplicatesView, ui: &mut Ui, is_admin: bool) {
    if let Some(secs) = v.job.elapsed_secs() {
        let pr = &v.progress;
        let step = pr.step();
        ui::working(
            ui,
            &format!(
                "{}{} files, {} so far · {secs:.0} s",
                if step.is_empty() { String::new() } else { format!("{step} · ") },
                pr.files.load(Ordering::Relaxed),
                format_bytes(pr.bytes.load(Ordering::Relaxed))
            ),
        );
        if pr.cancel.load(Ordering::Relaxed) {
            ui::caption(ui, "Stopping…");
        }
        return;
    }
    let found = match v.job.done() {
        Some(Ok(found)) => found,
        Some(Err(error)) => {
            ui::info_bar(ui, Level::Bad, "Search failed", error);
            return;
        }
        None => {
            ui::caption(
                ui,
                "Finds files with exactly the same bytes, byte for byte. Nothing is deleted: open a group to see each copy in Explorer. \
                 Windows and program folders are left out, and files only in OneDrive or another cloud are never downloaded.",
            );
            return;
        }
    };
    let pal = p();
    if found.cancelled {
        ui::info_bar(
            ui,
            Level::Caution,
            "Stopped early",
            "Only part of the folder was compared. The groups below are complete; others may be missing.",
        );
        ui.add_space(6.0);
    }
    if found.root_left_out {
        let why = found.left_out.first().map_or("", |f| why_left_out(f));
        ui::info_bar(
            ui,
            Level::Info,
            "Left out",
            &format!(
                "{} isn't searched because {why}. Pick a folder of your own, such as Documents or Downloads.",
                found.root.display()
            ),
        );
        return;
    }
    if found.group_count > 0 {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{}{} could be freed", up_to(found.estimated), format_bytes(found.wasted)))
                    .size(18.0)
                    .strong(),
            );
            ui.label(
                RichText::new(format!(
                    "· keeping one of each, {} in {}",
                    count(found.copies, "file"),
                    count(found.group_count, "group")
                ))
                .color(pal.text2),
            );
        });
    } else if !found.cancelled {
        let message = if found.files == 0 {
            format!("There are no files of {} or larger here.", format_bytes(found.minimum_size))
        } else {
            format!(
                "None of the {} of {} or larger have the same bytes as another.",
                count(found.files, "file"),
                format_bytes(found.minimum_size)
            )
        };
        ui::info_bar(ui, Level::Good, "No identical files", &message);
        ui.add_space(4.0);
    }
    ui::secondary(
        ui,
        &format!(
            "{} of {} or larger looked at under {} · {:.1} s",
            count(found.files, "file"),
            format_bytes(found.minimum_size),
            found.root.display(),
            found.duration_ms as f64 / 1000.0
        ),
    );
    for reason in found.skipped.reasons() {
        ui::caption(ui, &format!("{reason}."));
    }
    if found.skipped.folders > 0 && !is_admin {
        ui::caption(
            ui,
            "As administrator, PC Tools can open folders that belong to Windows or other users.",
        );
    }
    if !found.left_out.is_empty() {
        for (why, folders) in left_out_by_reason(&found.left_out) {
            let list: Vec<String> = folders.iter().map(|p| p.display().to_string()).collect();
            ui::caption(ui, &format!("Left out, because {why}: {}.", list.join(", ")));
        }
    }
}

/// The groups, laying out only the rows in view and those keyboard focus
/// needs: a big folder can have thousands. Rows not drawn this frame keep
/// the height they last had.
fn groups(v: &mut DuplicatesView, ui: &mut Ui, found: &Duplicates) {
    let n = found.groups.len();
    if v.heights.len() != n {
        v.heights = vec![64.0; n];
    }
    let view = ui.clip_rect();
    // usize::MAX stands for the last row: the count isn't known before here.
    let near: Vec<usize> = v.near.drain(..).map(|k| k.min(n.saturating_sub(1))).collect();
    v.drawn.clear();
    // Rows skipped since the last one drawn, added as one space.
    let mut skipped = 0.0;
    for i in 0..n {
        let top = ui.cursor().top() + skipped;
        let in_view = top + v.heights[i] >= view.top() && top <= view.bottom();
        if !in_view && !near.contains(&i) {
            skipped += v.heights[i];
            continue;
        }
        ui.add_space(skipped);
        skipped = 0.0;
        let top = ui.cursor().top();
        // An id of its own, not counted from the rows before it: those
        // come and go, and keyboard focus must stay on the same widget.
        let id = ui.scope_id().with(("group", i));
        ui.scope_builder(egui::UiBuilder::new().scope_id(id), |ui| group_row(v, ui, &found.groups[i]));
        v.heights[i] = ui.cursor().top() - top;
        v.drawn.push((i, egui::Rangef::new(top, ui.cursor().top())));
    }
    ui.add_space(skipped);
    ui.add_space(4.0);
    ui::caption(
        ui,
        "PC Tools doesn't delete anything. To remove a copy you don't need, show it in Explorer and delete it there; keep at least one.",
    );
}

/// A path's file name and the name of the folder it is in. Split at either
/// separator, as Windows does, so the sample data reads the same anywhere.
fn name_and_folder(path: &Path) -> (String, String) {
    let text = path.to_string_lossy();
    let mut parts = text.trim_end_matches(['\\', '/']).rsplit(['\\', '/']);
    let name = parts.next().unwrap_or_default().to_string();
    (name, parts.next().unwrap_or_default().to_string())
}

/// "up to " before a figure that is the most it could be.
fn up_to(estimated: bool) -> &'static str {
    if estimated { "up to " } else { "" }
}

/// "in Downloads, Desktop and 2 more folders": where the copies are.
fn places(g: &Group) -> String {
    let mut folders: Vec<String> = Vec::new();
    for m in &g.files {
        let name = name_and_folder(&m.names[0]).1;
        if !folders.contains(&name) {
            folders.push(name);
        }
    }
    match folders.len() {
        1 => format!("all in {}", folders[0]),
        2 => format!("in {} and {}", folders[0], folders[1]),
        n => format!("in {}, {} and {}", folders[0], folders[1], count(n as u64 - 2, "more folder")),
    }
}

/// A group's title: the shortest of its file names, so "Report.pdf"
/// rather than "Report (1).pdf". Which copy came first isn't known.
fn title(g: &Group) -> String {
    g.files
        .iter()
        .map(|m| name_and_folder(&m.names[0]).0)
        .min_by_key(|n| n.chars().count())
        .unwrap_or_default()
}

fn group_row(v: &mut DuplicatesView, ui: &mut Ui, g: &Group) {
    let pal = p();
    let key = g.files[0].names[0].clone();
    let open = v.open.contains(&key);
    let name = title(g);
    let linked = g.files.iter().any(|m| m.links > 1);
    let mut description = format!("{} copies of {}, {}", g.files.len(), format_bytes(g.size), places(g));
    match g.files.iter().filter(|m| m.on_disk.is_some_and(|n| n < g.size)).count() {
        0 => {}
        1 => description.push_str(", one takes less on disk"),
        n => description.push_str(&format!(", {n} take less on disk")),
    }
    ui.style_mut().interaction.selectable_labels = false;
    let mut toggle = false;
    // Every group row has the same controls: one width for all of them,
    // so a row that scrolls into view doesn't redraw the frame.
    ui::same_controls(ui, egui::Id::unique("duplicate-group-rows"), |ui| {
        ui::settings_row(ui, icon::COPY, &name, &description, |ui| {
            ui::fixed(ui, 80.0, egui::Align::Max, |ui| {
                ui.label(RichText::new(format_bytes(g.wasted)).strong())
                    .on_hover_text(if g.estimated {
                        "At most this much disk space back by keeping one copy: a copy's size on disk couldn't be read"
                    } else {
                        "Disk space you would get back by keeping one copy"
                    })
            });
            ui::fixed(ui, 96.0, egui::Align::Min, |ui| {
                if linked {
                    ui::badge(ui, "Hard link", pal.accent_text);
                }
            });
            toggle = ui::caret(ui, open, "Show every copy").clicked();
        });
    });
    if toggle {
        if open {
            v.open.remove(&key);
        } else {
            v.open.insert(key);
        }
    }
    if open {
        let paths = egui::Id::unique("duplicate-paths");
        ui::row_details(ui, |ui| {
            ui::same_controls(ui, paths, |ui| {
                for (i, m) in g.files.iter().enumerate() {
                    ui.push_id(i, |ui| {
                        path_line(ui, icon::FILE, &m.names[0], "");
                        if let Some(n) = m.on_disk.filter(|&n| n < g.size) {
                            ui.horizontal(|ui| {
                                ui.add_space(22.0);
                                ui::caption(ui, &format!("Takes {} on disk: it is compressed or sparse.", format_bytes(n)));
                            });
                        }
                        for other in &m.names[1..] {
                            path_line(ui, icon::LINK, other, "Same file, another name:");
                        }
                        for other in &m.elsewhere {
                            path_line(ui, icon::LINK, other, "Same file, outside what was searched:");
                        }
                        let unknown = m.links.saturating_sub((m.names.len() + m.elsewhere.len()) as u64);
                        if m.links > m.names.len() as u64 {
                            let note = if unknown > 0 {
                                format!(
                                    "This file has {} this search didn't find, so removing it here frees nothing.",
                                    count(unknown, "other name")
                                )
                            } else {
                                "Removing this copy here frees nothing: the file lives on under its other names.".to_string()
                            };
                            ui.horizontal(|ui| {
                                ui.add_space(22.0);
                                ui::caption(ui, &note);
                            });
                        }
                    });
                }
                if linked {
                    ui.add_space(4.0);
                    ui::caption(
                        ui,
                        "A hard link is another name for the same file, not a copy: it takes no extra space and counts once.",
                    );
                }
            })
        });
    }
}

/// One name: the path cut in the middle to fit, the full path on hover,
/// and buttons to show it in Explorer or copy it.
fn path_line(ui: &mut Ui, glyph: &str, path: &Path, prefix: &str) {
    let pal = p();
    let full = path.display().to_string();
    ui.horizontal(|ui| {
        ui.label(RichText::new(glyph).color(pal.text2));
        ui::beside_controls(
            ui,
            |ui| {
                ui.horizontal(|ui| {
                    let font = FontId::proportional(13.0);
                    let color = if prefix.is_empty() {
                        pal.text
                    } else {
                        ui.label(RichText::new(prefix).font(font.clone()).color(pal.text2));
                        pal.text2
                    };
                    let shown = elide_middle(ui, &full, &font, ui.available_width().max(80.0));
                    // The pointer's shortcut to the button beside it, not a
                    // second stop for the keyboard.
                    let label = ui
                        .add(egui::Label::new(RichText::new(shown).font(font).color(color)).sense(egui::Sense::CLICK))
                        .on_hover_text(format!("{full}\nClick to show in Explorer"))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if label.clicked() {
                        widgets::reveal_in_explorer(path);
                    }
                });
            },
            |ui| {
                if ui::icon_button(ui, icon::ARROW_SQUARE_OUT, 16.0, "Show in Explorer").clicked() {
                    widgets::reveal_in_explorer(path);
                }
                if ui::icon_button(ui, icon::COPY, 16.0, "Copy the path").clicked() {
                    ui.ctx().copy_text(full.clone());
                }
            },
        );
    });
}

/// `text` shortened in the middle to fit `width`, so the start of the path
/// and the file name both stay readable.
fn elide_middle(ui: &Ui, text: &str, font: &FontId, width: f32) -> String {
    let chars: Vec<char> = text.chars().collect();
    let widths: Vec<f32> = ui.fonts_mut(|f| chars.iter().map(|&c| f.glyph_width(font, c)).collect());
    if widths.iter().sum::<f32>() <= width {
        return text.to_string();
    }
    let ellipsis = ui.fonts_mut(|f| f.glyph_width(font, '…'));
    // Keep a third from the start and the rest from the end.
    let fits = |keep: usize| {
        let front = keep / 3;
        widths[..front].iter().sum::<f32>() + ellipsis + widths[chars.len() - (keep - front)..].iter().sum::<f32>() <= width
    };
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let front = lo / 3;
    let mut out: String = chars[..front].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - (lo - front)..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{LaunchOptions, Page, PcToolsApp};
    use crate::theme::ThemeChoice;

    /// Tab and Shift+Tab walk a long list without losing focus, the page
    /// follows, and only the rows in view and next to focus are laid out.
    #[test]
    fn tab_walks_a_long_list_laying_out_only_rows_near_focus() {
        let ctx = egui::Context::default();
        let mut app = PcToolsApp::with_context(
            &ctx,
            LaunchOptions {
                theme: ThemeChoice::Dark,
                page: Page::Storage,
            },
        );
        let mut found = demo::duplicates();
        let one = found.groups[0].clone();
        found.groups = (0..2000)
            .map(|i| {
                let mut g = one.clone();
                g.files.iter_mut().for_each(|m| m.names[0].push(i.to_string()));
                g
            })
            .collect();
        app.duplicates.job = Job::Done(Ok(Arc::new(found)));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
        let mut time = 0.0;
        let mut frame = |app: &mut PcToolsApp, tab: Option<bool>| {
            time += 1.0 / 60.0;
            let events = tab
                .map(|shift| egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: if shift { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE },
                })
                .into_iter()
                .collect();
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.draw(ui));
            out.textures_delta.clear();
        };
        let mut step = |app: &mut PcToolsApp, shift: bool| {
            frame(app, Some(shift));
            for _ in 0..8 {
                frame(app, None);
            }
            let id = ctx.memory(|m| m.focused()).expect("focus kept");
            let rect = ctx.read_response(id).expect("focused widget drawn").rect;
            (app.duplicates.focused_row(&ctx), rect)
        };
        let mut row = None;
        for _ in 0..200 {
            row = step(&mut app, false).0;
            if row.is_some() {
                break;
            }
        }
        assert_eq!(row, Some(0), "Tab reaches the first group");
        for want in 1..60 {
            let (row, rect) = step(&mut app, false);
            assert_eq!(row, Some(want));
            assert!(screen.contains_rect(rect), "the page follows: {rect:?}");
            assert!(app.duplicates.drawn.len() < 20, "{} rows laid out", app.duplicates.drawn.len());
        }
        for want in (40..59).rev() {
            let (row, rect) = step(&mut app, true);
            assert_eq!(row, Some(want));
            assert!(screen.contains_rect(rect), "the page follows: {rect:?}");
        }
    }

    #[test]
    fn places_name_at_most_two_folders() {
        let member = |p: &str| pctools_core::duplicates::Member {
            names: vec![PathBuf::from(p)],
            links: 1,
            elsewhere: Vec::new(),
            on_disk: Some(5),
        };
        let g = Group::new(5, vec![member("/u/Downloads/a"), member("/u/Downloads/b")]);
        assert_eq!(places(&g), "all in Downloads");
        let g = Group::new(5, vec![member("/u/Downloads/a"), member("/u/Desktop/a")]);
        assert_eq!(places(&g), "in Desktop and Downloads");
        let g = Group::new(5, vec![member("/u/A/a"), member("/u/B/a"), member("/u/C/a"), member("/u/D/a")]);
        assert_eq!(places(&g), "in A, B and 2 more folders");
        let g = Group::new(5, vec![member(r"C:\Users\demo\Downloads\a.iso"), member(r"D:\a.iso")]);
        assert_eq!(places(&g), "in Downloads and D:");
        assert_eq!(name_and_folder(Path::new(r"C:\Users\x\a b.txt")), ("a b.txt".into(), "x".into()));
        let g = Group::new(
            5,
            vec![
                member(r"C:\d\Setup (1).exe"),
                member(r"C:\d\Setup (2).exe"),
                member(r"C:\d\Setup.exe"),
            ],
        );
        assert_eq!(title(&g), "Setup.exe");
        // Equal lengths keep the first in path order.
        let g = Group::new(5, vec![member("/b/xy"), member("/a/zz")]);
        assert_eq!(title(&g), "zz");
    }

    #[test]
    fn long_paths_are_cut_in_the_middle() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = FontId::proportional(13.0);
            let path = format!("C:\\Users\\demo\\{}\\final report.pdf", "Very long folder name\\".repeat(20));
            let short = elide_middle(ui, &path, &font, 300.0);
            assert!(short.starts_with("C:\\Users"), "{short}");
            assert!(short.ends_with("final report.pdf"), "{short}");
            assert!(short.contains('…'));
            assert_eq!(elide_middle(ui, "C:\\a.txt", &font, 300.0), "C:\\a.txt");
        });
        out.textures_delta.clear();
    }
}
