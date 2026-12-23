//! Dashboard, Storage, Health, Log, and the placeholders for later pages.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icon;

use pctools_core::format::{format_bytes, format_duration_secs};
use pctools_core::health::{Finding, HealthReport, Severity};
use pctools_core::model::DiskVerdict;
use pctools_core::usage::{ScanOptions, ScanProgress, Source, UsageEntry};
use pctools_win::storage::scan;

use crate::app::{Page, PcToolsApp};
use crate::job::Job;
use crate::search::Target;
use crate::theme::{self, p};
use crate::ui::{self, Level};
use crate::widgets;

/// Shows a spinner while the health report runs, or the report.
fn with_report(app: &mut PcToolsApp, ui: &mut Ui, show: impl FnOnce(&mut PcToolsApp, &mut Ui, &HealthReport)) {
    if let Some(secs) = app.health.elapsed_secs() {
        ui::loading_card(ui, &format!("Checking this PC… {secs:.0} s"));
        return;
    }
    // Take the report out so `show` can borrow the app mutably.
    let job = std::mem::replace(&mut app.health, Job::Idle);
    match &job {
        Job::Done(report) => show(app, ui, report),
        _ => {
            if ui::primary_button(ui, "Check this PC").clicked() {
                app.refresh_health(ui.ctx());
            }
        }
    }
    if matches!(app.health, Job::Idle) {
        app.health = job;
    }
}

/// Save the report as HTML, CSV or JSON into Documents\PC Tools.
fn export_row(app: &mut PcToolsApp, ui: &mut Ui, report: &HealthReport) {
    use pctools_core::report::{Format, file_name, render};
    ui.horizontal(|ui| {
        ui.label(RichText::new("Save this report").color(p().text2));
        for (format, label) in [(Format::Html, "HTML"), (Format::Csv, "CSV"), (Format::Json, "JSON")] {
            if ui::button(ui, label).clicked() {
                let dir = pctools_win::output_dir();
                let path = dir.join(file_name(report, format));
                app.saved_report = Some(
                    std::fs::create_dir_all(&dir)
                        .and_then(|_| std::fs::write(&path, render(report, format)))
                        .map(|_| path)
                        .map_err(|e| format!("Could not save the report: {e}")),
                );
                if let Some(Ok(path)) = &app.saved_report {
                    app.logger.info(format!("Report saved to {}", path.display()));
                    if format == Format::Html {
                        widgets::open_folder(path);
                    }
                }
            }
        }
    });
    match &app.saved_report {
        Some(Ok(path)) => {
            ui.horizontal(|ui| {
                ui::caption(ui, &format!("Saved to {}", path.display()));
                if ui.small_button("Show in folder").clicked() {
                    widgets::reveal_in_explorer(path);
                }
            });
        }
        Some(Err(e)) => ui::info_bar(ui, ui::Level::Bad, "", e),
        None => {}
    }
    ui.add_space(8.0);
}

/// Where a Dashboard finding is acted on: the scan for a full drive, the
/// tab for updates, crashes and startup apps, and otherwise the row on
/// Health that its help page explains.
pub(crate) fn finding_target(f: &Finding) -> Target {
    match f.help() {
        // "D: is low on space…": the drive comes first.
        "health/low-space" => Target::Scan(
            f.message
                .split_once(':')
                .and_then(|(d, _)| d.chars().next().filter(|c| d.len() == 1 && c.is_ascii_alphabetic())),
        ),
        "health/restart-pending" => Target::WindowsUpdate,
        "health/crashes" => Target::Crashes,
        "health/startup" => Target::StartupApps,
        "windows/support" if f.severity == Severity::Warning => Target::WindowsUpdate,
        topic => Target::HealthRow(topic),
    }
}

// --------------------------------------------------------------- dashboard ---

/// The reveal key of Health's security section.
const SECURITY: &str = "health/security";

/// The findings the Dashboard lists: a drive that is only getting tight is
/// left to the Drives list right under them, which says the same.
fn dashboard_findings(report: &HealthReport) -> Vec<&Finding> {
    report.findings.iter().filter(|f| on_dashboard(f)).collect()
}

fn on_dashboard(f: &Finding) -> bool {
    !(f.help() == "health/low-space" && f.severity == Severity::Info)
}

/// What the Health card lists: the findings its headline counts, so the
/// two add up, and how many notes the Dashboard shows besides. The
/// headline (`health::summarize`) counts what needs attention, or the
/// notes when nothing does.
fn hero_findings(findings: &[Finding]) -> (Vec<&Finding>, usize) {
    let urgent: Vec<&Finding> = findings.iter().filter(|f| f.severity != Severity::Info).collect();
    if urgent.is_empty() {
        return (findings.iter().collect(), 0);
    }
    let notes = findings.iter().filter(|f| f.severity == Severity::Info && on_dashboard(f)).count();
    (urgent, notes)
}

pub fn dashboard(app: &mut PcToolsApp, ui: &mut Ui) {
    ui::page_header(ui, "Dashboard", "How this PC is doing, and why.");
    with_report(app, ui, |app, ui, report| {
        let mut go = None;
        // What was found, on the colour of its state, over the PC's week.
        let level = widgets::score_level(report.score);
        ui::verdict(ui, level, |ui, ink| {
            ui.horizontal(|ui| {
                let number = ui.painter().layout_no_wrap(report.score.to_string(), theme::semibold(104.0), ink);
                // The line box leaves a lot of air above and under figures.
                let (rect, r) = ui.allocate_exact_size(egui::vec2(number.size().x, 92.0), egui::Sense::hover());
                ui.painter()
                    .galley(rect.center() - number.size() / 2.0 - egui::vec2(0.0, 2.0), number, ink);
                let said = format!("{} of 100, {}", report.score, report.grade.label());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(&report.summary).font(theme::semibold(24.0)).color(ink)).wrap());
                    let host = if report.computer_name.is_empty() {
                        "This PC"
                    } else {
                        &report.computer_name
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let line = format!(
                            "{host} is in {} shape. Checked at {}.",
                            report.grade.label().to_lowercase(),
                            report.generated.format("%H:%M")
                        );
                        ui.label(RichText::new(line).color(ink));
                        if report.sections_read < report.sections_total {
                            let text = format!("Based on {} of {} checks.", report.sections_read, report.sections_total);
                            let r = ui.add(egui::Button::new(RichText::new(text).color(ink).underline()).frame(false));
                            if r.on_hover_text("See what couldn't be read").clicked() {
                                go = Some(Target::HealthRow(UNREAD));
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui::verdict_button(ui, level, true, "Clean up").clicked() {
                            app.page = Page::Maintenance;
                        }
                        if ui::verdict_button(ui, level, false, "Check again").clicked() {
                            app.refresh_health(ui.ctx());
                        }
                    });
                });
            });
            if let Some(events) = &report.events {
                let now = report.generated;
                let beats: Vec<(f32, String)> = events
                    .crashes
                    .iter()
                    .filter_map(|c| c.time)
                    .map(|t| {
                        let ago = (now - t).num_seconds().max(0) as f32 / 86_400.0;
                        (ago, format!("Crashed or lost power: {}", pctools_core::format::date_time(&t)))
                    })
                    .collect();
                use chrono::Timelike;
                ui.add_space(12.0);
                let today = now.num_seconds_from_midnight() as f32 / 86_400.0;
                ui::pulse(ui, ink, events.days.clamp(1, 14), now.date_naive(), today, &beats);
            }
        });
        ui.add_space(6.0);

        ui::section(ui, "What to look at");
        let findings = dashboard_findings(report);
        if findings.is_empty() {
            ui::info_bar(ui, Level::Good, "All good", "Nothing needs attention.");
        }
        for (i, finding) in findings.iter().enumerate() {
            let level = widgets::severity_level(finding.severity);
            ui.push_id(i, |ui| {
                ui::settings_row_tinted(ui, level.icon(), level.color(), &finding.message, &finding.next_step, |ui| {
                    ui::badge(ui, finding.area.as_str(), level.color());
                    ui::help_button(ui, finding.help());
                    if ui::button(ui, "Open").clicked() {
                        go = Some(finding_target(finding));
                    }
                });
            });
        }
        ui::section(ui, "At a glance");
        let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let drive = report
            .disk_space
            .iter()
            .find(|d| d.drive.eq_ignore_ascii_case(&system_drive))
            .or(report.disk_space.first());
        let crashes = report.events.as_ref().map(|e| e.crashes.len());
        ui.columns(4, |cols| {
            let (value, detail, level) = match drive {
                Some(d) => (
                    format_bytes(d.free),
                    format!("free on {} ({})", d.drive, format_bytes(d.size)),
                    widgets::pressure_level(d.pressure),
                ),
                None => ("–".into(), "Drives not read".into(), Level::Neutral),
            };
            if ui::stat_link(&mut cols[0], "Storage", &value, &detail, level).clicked() {
                go = Some(Target::Page(Page::Storage));
            }
            let (value, detail, level) = match &report.security {
                Some(s) => (
                    s.grade.clone(),
                    if s.findings.is_empty() {
                        "Nothing to fix".into()
                    } else {
                        format!("{} to look at", s.findings.len())
                    },
                    if s.findings.is_empty() { Level::Good } else { Level::Caution },
                ),
                None => ("–".into(), "Not read".into(), Level::Neutral),
            };
            if ui::stat_link(&mut cols[1], "Security", &value, &detail, level).clicked() {
                go = Some(Target::HealthRow(SECURITY));
            }
            let (value, detail, level): (String, String, Level) = match crashes {
                Some(0) => ("Stable".into(), "No crashes in 7 days".into(), Level::Good),
                Some(n) => (
                    format!("{n} crash{}", if n == 1 { "" } else { "es" }),
                    "In the last 7 days".into(),
                    Level::Bad,
                ),
                None => ("–".into(), "Not read".into(), Level::Neutral),
            };
            if ui::stat_link(&mut cols[2], "Stability", &value, &detail, level).clicked() {
                go = Some(Target::Crashes);
            }
            let level = if report.startup_count > 15 {
                Level::Caution
            } else {
                Level::Neutral
            };
            if ui::stat_link(
                &mut cols[3],
                "Startup",
                &format!("{} apps", report.startup_count),
                "Start with Windows",
                level,
            )
            .clicked()
            {
                go = Some(Target::StartupApps);
            }
        });
        if let Some(target) = go {
            app.open_target(ui.ctx(), target);
        }

        ui::section(ui, "Drives");
        drive_rows(ui, report, &app.disk_history);
        if let Some(freed) = app.maintenance.last_freed {
            ui.add_space(6.0);
            ui::caption(ui, &format!("Your last cleanup freed {}.", format_bytes(freed)));
        }
    });
}

fn drive_rows(ui: &mut Ui, report: &HealthReport, history: &[pctools_core::diskhistory::Sample]) {
    if report.disk_space.is_empty() {
        ui::info_bar(ui, Level::Neutral, "", "The drive list could not be read.");
    }
    for disk in &report.disk_space {
        let (title, desc) = (crate::drives::title(disk), crate::drives::describe(disk, history));
        ui.push_id(&disk.drive, |ui| {
            ui::settings_row(ui, &title, &desc, |ui| {
                let level = widgets::pressure_level(disk.pressure);
                let used = if disk.size > 0 { disk.used as f32 / disk.size as f32 } else { 0.0 };
                ui::meter(
                    ui,
                    used,
                    180.0,
                    widgets::drive_color(&disk.drive, disk.pressure, &report.disk_space),
                );
                ui::fixed(ui, 96.0, egui::Align::Min, |ui| ui::badge(ui, disk.pressure.label(), level.color()));
            });
        });
    }
}

/// Each drive's used space as a share of its size, over the recorded days.
fn space_over_time(ui: &mut Ui, history: &[pctools_core::diskhistory::Sample], drives_now: &[pctools_core::model::DiskSpace]) {
    let (Some(first), Some(last)) = (history.first(), history.last()) else {
        return;
    };
    if (last.time - first.time).num_hours() < 24 || history.len() < 3 {
        return;
    }
    let mut drives: Vec<String> = history.iter().flat_map(|s| s.volumes.iter().map(|v| v.drive.clone())).collect();
    drives.sort();
    drives.dedup();
    let day = |t: chrono::DateTime<chrono::Local>| (t - first.time).num_seconds() as f64 / 86_400.0;
    let series = drives
        .iter()
        .take(5)
        .enumerate()
        .map(|(i, d)| crate::charts::Series {
            name: d.as_str(),
            color: drives_now
                .iter()
                .find(|n| n.drive == *d)
                .map_or(crate::charts::color(i), |n| widgets::drive_color(d, n.pressure, drives_now)),
            points: history
                .iter()
                .map(|s| {
                    let v = s.volumes.iter().find(|v| &v.drive == d).filter(|v| v.size > 0);
                    (day(s.time), v.map(|v| v.used as f64 * 100.0 / v.size as f64))
                })
                .collect(),
            fill: i == 0,
            value: None,
        })
        .collect();
    let start = first.time;
    ui.add_space(6.0);
    ui::card(ui, |ui| {
        ui.label(RichText::new("Space used over time").color(p().text2));
        crate::charts::line_chart(
            ui,
            crate::charts::LineChart {
                id: "space-history",
                series,
                bands: Vec::new(),
                unit: "%",
                x_min_span: 0.0,
                height: (ui.available_width() * 0.14).clamp(120.0, 200.0),
                x_label: Some(Box::new(move |x| {
                    (start + chrono::Duration::seconds((x * 86_400.0) as i64))
                        .format("%-d %b")
                        .to_string()
                })),
                zoom: true,
            },
        );
    });
}

// ----------------------------------------------------------------- storage ---

pub fn storage(app: &mut PcToolsApp, ui: &mut Ui) {
    ui::page_header(
        ui,
        "Storage",
        "Free space per drive, and the largest folders and files. Nothing is deleted on this page.",
    );

    if let Some(report) = app.health.done() {
        let report = report.clone();
        ui::section(ui, "Drives");
        let scale: Vec<_> = report
            .disk_space
            .iter()
            .map(|d| (d.drive.clone(), d.size, d.used, widgets::pressure_level(d.pressure)))
            .collect();
        ui::drives_to_scale(ui, &scale);
        ui.add_space(12.0);
        let logger = Arc::clone(&app.logger);
        crate::drives::rows(&mut app.drives, ui, &report, &app.disk_history, app.is_admin, &logger);
    }

    ui::revealed(ui, &["storage/scan"], |ui| scan_section(app, ui));

    // In an id scope of its own: the list draws only the rows in view, and
    // what comes after must keep its ids (and its keyboard focus) anyway.
    let logger = Arc::clone(&app.logger);
    ui.push_id("identical-files", |ui| {
        crate::duplicates_view::section(&mut app.duplicates, ui, app.is_admin, &logger)
    });

    let drives_now = app.health.done().map(|r| r.disk_space.clone()).unwrap_or_default();
    space_over_time(ui, &app.disk_history, &drives_now);

    if let Some(crate::winspace::Wish::OpenMaintenance) = crate::winspace::section(&mut app.winspace, ui, app.is_admin) {
        app.page = crate::app::Page::Maintenance;
    }
}

/// "Where did the space go?": a folder or drive scanned for what is largest.
fn scan_section(app: &mut PcToolsApp, ui: &mut Ui) {
    ui::section(ui, "Where did the space go?");
    let running = app.scan.job.is_running();
    ui::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::FOLDER_OPEN).size(18.0));
            let drives = app.health.done().map_or(0, |r| r.disk_space.len());
            ui.add_enabled(
                !running,
                egui::TextEdit::singleline(&mut app.scan.path)
                    .desired_width((ui.available_width() - 190.0 - 44.0 * drives as f32).max(200.0))
                    .margin(egui::vec2(8.0, 6.0)),
            );
            if let Some(report) = app.health.done() {
                for disk in &report.disk_space {
                    if ui::button_enabled(ui, !running, &disk.drive)
                        .on_hover_text("Scan the whole drive")
                        .clicked()
                    {
                        app.scan.path = format!("{}\\", disk.drive);
                    }
                }
            }
            let up = PathBuf::from(app.scan.path.trim()).parent().map(Path::to_path_buf);
            if let Some(up) = up
                && ui::button_enabled(ui, !running, "")
                    .on_hover_text(format!("Up to {}", up.display()))
                    .clicked()
            {
                app.scan.path = up.display().to_string();
                start_scan(app, ui.ctx());
            }
            if running {
                if ui::button(ui, "Stop").clicked() {
                    app.scan.progress.cancel.store(true, Ordering::Relaxed);
                }
            } else if ui::primary_button(ui, "Scan").clicked() {
                start_scan(app, ui.ctx());
            }
        });
        ui.add_space(6.0);

        if let Some(secs) = app.scan.job.elapsed_secs() {
            let pr = &app.scan.progress;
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
            return;
        }
        match app.scan.job.done() {
            Some(Err(error)) => ui::info_bar(ui, Level::Bad, "Scan failed", error),
            Some(Ok(usage)) => {
                let how = match usage.source {
                    Source::FileTable => "read from the drive's file table",
                    Source::FolderWalk if app.is_admin => "walked folder by folder",
                    Source::FolderWalk => "walked folder by folder; as admin it reads the file table in seconds",
                };
                let mut note = format!(
                    "{} in {} files · {:.1} s, {how}",
                    format_bytes(usage.total_bytes),
                    usage.total_files,
                    usage.duration_ms as f64 / 1000.0
                );
                if usage.skipped_folders > 0 {
                    note.push_str(&format!(
                        " · {} could not be opened",
                        pctools_core::format::count(usage.skipped_folders, "folder")
                    ));
                }
                if usage.cancelled {
                    note.push_str(" · stopped early, totals are partial");
                }
                ui::secondary(ui, &note);
                if let Some(g) = &usage.growth {
                    growth_lines(ui, g);
                }
            }
            None => ui::caption(
                ui,
                "Your user folder is where the surprises usually are. As admin, a whole drive takes seconds.",
            ),
        }
    });

    let usage = match app.scan.job.done() {
        Some(Ok(usage)) => Some(usage.clone()),
        _ if running => app.scan.previous.clone(),
        _ => None,
    };
    if let Some(usage) = usage {
        ui.add_space(8.0);
        // The previous result stays while the next scan runs, said in
        // words: dimmed, its text would be too faint to read.
        if running {
            ui::info_bar(ui, Level::Info, "Last result", "Shown until the scan that is running finishes.");
            ui.add_space(4.0);
        }
        let mut open = breadcrumbs(ui, &usage.root, running);
        ui.add_space(4.0);
        ui.columns(2, |cols| {
            let folder = usage_list(
                &mut cols[0],
                "Largest folders",
                icon::FOLDER,
                &usage.largest_folders,
                usage.total_bytes,
                true,
                running,
            );
            open = open.take().or(folder);
            usage_list(
                &mut cols[1],
                "Largest files",
                icon::FILE,
                &usage.largest_files,
                usage.total_bytes,
                false,
                running,
            );
        });
        // Not while the next scan runs over this result.
        if let Some(folder) = open.filter(|_| !running) {
            app.scan.path = folder.display().to_string();
            start_scan(app, ui.ctx());
        }
    }
}

/// What changed since the last scan of this folder.
fn growth_lines(ui: &mut Ui, g: &pctools_core::growth::Growth) {
    let pal = p();
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon::TREND_UP).color(pal.text2));
        ui.label(RichText::new(g.headline()).color(pal.text));
    });
    for c in &g.folders {
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            let color = if c.change > 0 { pal.caution } else { pal.good };
            ui::fixed(ui, 90.0, egui::Align::Max, |ui| {
                ui.label(RichText::new(pctools_core::growth::signed(c.change)).color(color))
            });
            ui.label(RichText::new(c.path.display().to_string()).color(pal.text2));
        });
    }
}

fn start_scan(app: &mut PcToolsApp, ctx: &egui::Context) {
    let root = PathBuf::from(app.scan.path.trim());
    if let Job::Done(Ok(usage)) = std::mem::take(&mut app.scan.job) {
        app.scan.previous = Some(usage);
    }
    app.scan.progress = Arc::new(ScanProgress::default());
    let progress = Arc::clone(&app.scan.progress);
    let logger = Arc::clone(&app.logger);
    logger.info(format!("Scanning {}", root.display()));
    app.scan.job = Job::spawn(ctx, move || {
        let mut result = scan(&root, &ScanOptions::default(), &progress).map_err(|e| format!("Cannot scan {}: {e}", root.display()));
        if let Ok(u) = &mut result
            && !crate::demo::enabled()
        {
            pctools_core::growth::note(u);
        }
        match &result {
            Ok(u) => logger.info(format!(
                "Scanned {}: {} in {} files, {} ms",
                root.display(),
                format_bytes(u.total_bytes),
                u.total_files,
                u.duration_ms
            )),
            Err(e) => logger.warn(e),
        }
        result
    });
}

/// Where the scan is, one clickable step per folder: C: › Users › krist.
fn breadcrumbs(ui: &mut Ui, root: &Path, running: bool) -> Option<PathBuf> {
    let pal = p();
    let mut open = None;
    let steps: Vec<&Path> = root.ancestors().collect();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, step) in steps.iter().rev().enumerate() {
            if i > 0 {
                ui.label(RichText::new(icon::CARET_RIGHT).size(12.0).color(pal.text3));
            }
            let name = step
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| step.display().to_string().trim_end_matches('\\').to_string());
            let text = RichText::new(name);
            if i + 1 == steps.len() {
                ui.label(text.color(pal.text).strong());
            } else if ui
                .add_enabled(!running, egui::Button::new(text.color(pal.accent_text)).frame(false))
                .on_hover_text(format!("Scan {}", step.display()))
                .clicked()
            {
                open = Some(step.to_path_buf());
            }
        }
    });
    open
}

/// Folders open on click (a scan of that folder, which is quick once the
/// drive's table is read), except while another scan runs; files show in
/// Explorer. Returns the folder to open.
fn usage_list(ui: &mut Ui, title: &str, glyph: &str, entries: &[UsageEntry], total: u64, folders: bool, running: bool) -> Option<PathBuf> {
    let folders_open = !running;
    let pal = p();
    let mut open = None;
    ui::card(ui, |ui| {
        ui.label(RichText::new(title).font(theme::semibold(14.0)).color(pal.text));
        ui.add_space(4.0);
        if entries.is_empty() {
            ui::caption(ui, "Nothing over 10 MB.");
        }
        for (i, entry) in entries.iter().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(glyph).color(pal.text2));
                    let name = entry
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| entry.path.display().to_string());
                    // Left-aligned in a fixed width (add_sized would centre it).
                    let width = (ui.available_width() - if folders { 180.0 } else { 150.0 }).max(80.0);
                    let response = ui
                        .allocate_ui_with_layout(egui::vec2(width, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(width);
                            ui.add(
                                egui::Label::new(RichText::new(name).color(pal.text))
                                    .truncate()
                                    .sense(if folders && !folders_open {
                                        egui::Sense::hover()
                                    } else {
                                        egui::Sense::click()
                                    }),
                            )
                        })
                        .inner;
                    ui::focus_ring(ui, &response, response.rect);
                    let hint = if folders && !folders_open {
                        "Opens once the scan that is running finishes"
                    } else if folders {
                        "Click to look inside"
                    } else {
                        "Click to show in Explorer"
                    };
                    if response.on_hover_text(format!("{}\n{hint}", entry.path.display())).clicked() {
                        if folders {
                            open = Some(entry.path.clone());
                        } else {
                            widgets::reveal_in_explorer(&entry.path);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if folders && ui::icon_button(ui, icon::ARROW_SQUARE_OUT, 16.0, "Show in Explorer").clicked() {
                            widgets::reveal_in_explorer(&entry.path);
                        }
                        ui::fixed(ui, 72.0, egui::Align::Max, |ui| {
                            ui.label(RichText::new(format_bytes(entry.size)).color(pal.text2))
                        });
                        let share = if total > 0 { entry.size as f32 / total as f32 } else { 0.0 };
                        ui::meter(ui, share, 50.0, pal.accent_fill);
                    });
                });
            });
        }
    });
    open
}

// ------------------------------------------------------------------ health ---

pub fn health(app: &mut PcToolsApp, ui: &mut Ui) {
    ui::page_header(ui, "Health", "Read-only reports. Nothing on this page changes the machine.");
    with_report(app, ui, |app, ui, report| {
        let pal = p();
        let mut go = None;
        health_hero(app, ui, report, &mut go);
        ui.add_space(12.0);
        export_row(app, ui, report);

        if let Some(checks) = &report.checks {
            crate::checks_view::section(ui, checks, app.is_admin);
        }

        if let Some(security) = &report.security {
            ui::revealed(ui, &[SECURITY], |ui| security_rows(ui, security));
        }

        if !report.disk_health.is_empty() {
            ui::revealed(ui, &["health/disk-concern"], |ui| {
                ui::section(ui, "Disks");
                for (i, disk) in report.disk_health.iter().enumerate() {
                    let level = match disk.verdict {
                        DiskVerdict::Healthy => Level::Good,
                        DiskVerdict::Attention => Level::Bad,
                        DiskVerdict::Unknown => Level::Neutral,
                    };
                    let kind = if disk.media_type == "Unspecified" {
                        format!("{} drive", disk.bus_type)
                    } else {
                        format!("{} {}", disk.bus_type, disk.media_type)
                    };
                    let mut details = vec![format!("{kind} · {}", format_bytes(disk.size))];
                    if let Some(w) = disk.wear {
                        details.push(format!("{w}% worn"));
                    }
                    if let Some(t) = disk.temperature_c {
                        details.push(format!("{t} °C"));
                    }
                    if let Some(h) = disk.power_on_hours {
                        details.push(format!("{h} h powered on"));
                    }
                    if !disk.counters_readable {
                        details.push(
                            if app.is_admin {
                                "doesn't report wear or errors"
                            } else {
                                "wear and errors need admin"
                            }
                            .into(),
                        );
                    }
                    details.extend(disk.concerns.iter().cloned());
                    if let Some(f) = pctools_core::diskhistory::wear(&app.disk_history, disk.serial_number.trim()) {
                        details.push(pctools_core::diskhistory::describe_wear(&f));
                    }
                    ui.push_id(("disk", i), |ui| {
                        ui::settings_row(ui, &disk.friendly_name, &details.join(" · "), |ui| {
                            // In the same column as the badges above.
                            ui::fixed(ui, 132.0, egui::Align::Max, |ui| ui::badge(ui, &disk.health_status, level.color()));
                            ui::icon_space(ui);
                            ui::icon_space(ui);
                        });
                    });
                }
            });
        }

        if let Some(events) = &report.events {
            ui::revealed(ui, &["health/disk-errors"], |ui| {
                ui::section(ui, "Stability");
                let level = if !events.crashes.is_empty() {
                    Level::Bad
                } else if events.disk_errors > 0 {
                    Level::Caution
                } else {
                    Level::Good
                };
                ui::info_bar(ui, level, "", &events.verdict);
                for crash in &events.crashes {
                    let when = crash.time.map(|t| pctools_core::format::date_time(&t)).unwrap_or_default();
                    ui::caption(ui, &format!("{when}  ·  {}  ·  {}", crash.provider, crash.message));
                }
                if !events.crashes.is_empty() {
                    ui.add_space(4.0);
                    if ui::button(ui, "See the crash list").clicked() {
                        go = Some(Target::Crashes);
                    }
                }
            });
        }

        ui::revealed(ui, &["sleep/battery-wear"], |ui| {
            for (i, battery) in report.battery.iter().enumerate() {
                if i == 0 {
                    ui::section(ui, "Battery");
                }
                let level = match battery.health_percent {
                    Some(h) if h >= 80.0 => Level::Good,
                    Some(h) if h >= 60.0 => Level::Caution,
                    Some(_) => Level::Bad,
                    None => Level::Neutral,
                };
                ui.push_id(("bat", i), |ui| {
                    ui::settings_row(ui, &battery.name, &battery.verdict, |ui| {
                        ui::fixed(ui, 132.0, egui::Align::Max, |ui| {
                            if let Some(h) = battery.health_percent {
                                ui::badge(ui, &format!("{h}%"), level.color());
                            }
                        });
                        ui::icon_space(ui);
                        ui::icon_space(ui);
                    });
                });
            }
        });

        if !report.unavailable.iter().any(|u| u.section == "Startup") {
            ui::section(
                ui,
                &format!(
                    "Startup · {} with Windows",
                    if report.startup_count == 1 {
                        "1 program starts".to_string()
                    } else {
                        format!("{} programs start", report.startup_count)
                    }
                ),
            );
            ui::card(ui, |ui| {
                startup_table(ui, report);
                ui.add_space(8.0);
                if ui::button(ui, "Open startup apps")
                    .on_hover_text("Switch them on and off on Tweaks")
                    .clicked()
                {
                    go = Some(Target::StartupApps);
                }
            });
        }

        if !report.unavailable.is_empty() {
            ui::revealed(ui, &[UNREAD], |ui| {
                ui::section(ui, "Could not read");
                for u in &report.unavailable {
                    ui::info_bar(ui, Level::Neutral, &u.section, &u.error);
                    ui.add_space(4.0);
                }
                if !app.is_admin && ui::button(ui, "Restart as admin").clicked() {
                    app.relaunch_as_admin();
                }
            });
        }

        if let Some(system) = &report.system {
            ui::section(ui, "This PC");
            ui::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&system.computer_name).font(theme::semibold(20.0)).color(pal.text));
                        ui::secondary(ui, format!("{} {}", system.manufacturer, system.model).trim());
                    });
                });
                ui.add_space(10.0);
                ui::facts(
                    ui,
                    "system",
                    &[
                        (
                            "Windows",
                            format!("{} {}", system.operating_system, system.display_version).trim().to_string(),
                        ),
                        ("Build", system.build.clone()),
                        ("Processor", system.processor.clone()),
                        (
                            "Cores",
                            match (system.cores, system.logical_cores) {
                                (Some(c), Some(l)) => format!("{c} cores, {l} threads"),
                                _ => String::new(),
                            },
                        ),
                        ("Memory", format_bytes(system.memory_bytes)),
                        (
                            "Firmware",
                            format!(
                                "{}, Secure Boot {}",
                                system.firmware,
                                match system.secure_boot {
                                    Some(true) => "on",
                                    Some(false) => "off",
                                    None => "unknown",
                                }
                            ),
                        ),
                        ("BIOS", system.bios_version.clone()),
                        ("Up for", system.uptime_secs.map(format_duration_secs).unwrap_or_default()),
                    ],
                );
            });
        }

        if let Some(target) = go {
            app.open_target(ui.ctx(), target);
        }
    });
}

/// Health's main card: how many things need a look and the worst of them,
/// each with a link to its row, and Check again.
fn health_hero(app: &mut PcToolsApp, ui: &mut Ui, report: &HealthReport, go: &mut Option<Target>) {
    let pal = p();
    let (findings, notes) = hero_findings(&report.findings);
    let worst = findings.first().map(|f| widgets::severity_level(f.severity));
    ui::verdict(ui, worst.unwrap_or(Level::Good), |ui, ink| {
        ui.horizontal(|ui| {
            ui::beside_controls(
                ui,
                |ui| {
                    // The Dashboard's sentence and the sidebar's count say the same.
                    ui.label(RichText::new(&report.summary).font(theme::semibold(24.0)).color(ink));
                    ui.label(RichText::new(format!("Checked at {}", report.generated.format("%H:%M"))).color(ink));
                },
                |ui| {
                    if ui::verdict_button(ui, worst.unwrap_or(Level::Good), false, "Check again").clicked() {
                        app.refresh_health(ui.ctx());
                    }
                },
            );
        });
    });
    if findings.is_empty() && notes == 0 {
        return;
    }
    ui.add_space(8.0);
    ui::card(ui, |ui| {
        const SHOWN: usize = 4;
        for (i, f) in findings.iter().take(SHOWN).enumerate() {
            let level = widgets::severity_level(f.severity);
            ui.push_id(("worst", i), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(level.icon()).color(level.color()));
                    ui::beside_controls(
                        ui,
                        |ui| {
                            // Level with the button's label.
                            ui.add_space(6.0);
                            ui.label(RichText::new(&f.message).color(pal.text))
                        },
                        |ui| {
                            let target = finding_target(f);
                            let label = if matches!(target, Target::HealthRow(_)) { "Show" } else { "Open" };
                            if ui::button(ui, label).clicked() {
                                *go = Some(target);
                            }
                        },
                    );
                });
            });
        }
        let more = findings.len().saturating_sub(SHOWN);
        let rest = match (more, pctools_core::format::count(notes as u64, "note")) {
            (0, _) if notes == 0 => None,
            (0, notes) => Some(format!("{notes} on the Dashboard")),
            (m, _) if notes == 0 => Some(format!("{m} more on the Dashboard")),
            (m, notes) => Some(format!("{m} more and {notes} on the Dashboard")),
        };
        if let Some(rest) = rest {
            ui.horizontal(|ui| {
                if ui::link(ui, &rest).clicked() {
                    *go = Some(Target::Page(Page::Dashboard));
                }
            });
        }
    });
}

/// The reveal key of what Health could not read.
const UNREAD: &str = "health/unavailable";

/// A security row: icon, title, what it says, its badge, its help page.
type SecurityRow<'a> = (&'a str, String, (&'a str, Level), &'static str);

/// Security as Windows reports it, one row each with a plain state.
fn security_rows(ui: &mut Ui, security: &pctools_core::model::SecurityStatus) {
    ui::section(ui, &format!("Security · {}", security.grade));
    let defender = match &security.defender {
        Some(d) => (
            format!(
                "Real-time protection {}, signatures {}",
                if d.real_time_protection { "on" } else { "off" },
                d.signature_age_days
                    .map(|a| if a == 0 {
                        "updated today".to_string()
                    } else {
                        format!("{} old", pctools_core::format::count(a as u64, "day"))
                    })
                    .unwrap_or_else(|| "age unknown".into())
            ),
            if d.real_time_protection {
                ("On", Level::Good)
            } else {
                ("Off", Level::Caution)
            },
        ),
        None => ("Not available".into(), ("Unknown", Level::Neutral)),
    };
    let firewall_on = security.firewall.iter().filter(|f| f.enabled).count();
    let firewall = security
        .firewall
        .iter()
        .map(|p| {
            format!(
                "{} {}{}",
                p.name,
                if p.enabled { "on" } else { "off" },
                if p.from_policy { " (policy)" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join(" · ");
    let firewall_state = match firewall_on {
        _ if security.firewall.is_empty() => ("Unknown", Level::Neutral),
        n if n == security.firewall.len() => ("On", Level::Good),
        0 => ("Off", Level::Caution),
        _ => ("Partly", Level::Caution),
    };
    let bitlocker = match &security.bitlocker {
        None => (
            "Unknown: needs admin, or not on this edition".to_string(),
            ("Unknown", Level::Neutral),
        ),
        Some(v) if v.is_empty() => ("No encryptable volumes".to_string(), ("None", Level::Neutral)),
        Some(v) => {
            let on = v.iter().filter(|b| b.protection_status == "On").count();
            (
                v.iter()
                    .map(|b| format!("{} {}", b.mount_point, b.protection_status))
                    .collect::<Vec<_>>()
                    .join(" · "),
                match on {
                    n if n == v.len() => ("On", Level::Good),
                    0 => ("Off", Level::Caution),
                    _ => ("Partly", Level::Caution),
                },
            )
        }
    };
    let uac = match security.uac_enabled {
        Some(true) => ("Asks before apps change Windows", ("On", Level::Good)),
        Some(false) => ("Apps can change Windows without asking", ("Off", Level::Caution)),
        None => ("Couldn't be read", ("Unknown", Level::Neutral)),
    };
    let smart = security.smart_screen.as_str();
    let smart_screen = match smart {
        s if s.starts_with("Off") => (
            if s.contains("policy") {
                "Off, set by policy: apps from the internet run without a check"
            } else {
                "Off: apps from the internet run without a check"
            },
            ("Off", Level::Caution),
        ),
        "On (policy)" => ("On, set by policy", ("On", Level::Good)),
        "RequireAdmin" => ("Unknown apps need an administrator to run", ("On", Level::Good)),
        "" => ("Windows' default: warns before unknown apps run", ("On", Level::Good)),
        _ => ("Warns before unknown apps run", ("On", Level::Good)),
    };
    let restart = if security.reboot_pending {
        ("Windows is waiting for a restart to finish updates", ("Restart", Level::Info))
    } else {
        ("No restart is waiting", ("None", Level::Good))
    };
    let rows: Vec<SecurityRow> = vec![
        ("Microsoft Defender", defender.0, defender.1, "security/antivirus"),
        (
            "Antivirus registered",
            if security.antivirus_products.is_empty() {
                "None reported".into()
            } else {
                security.antivirus_products.join(", ")
            },
            if security.antivirus_products.is_empty() {
                ("None", Level::Caution)
            } else {
                ("Registered", Level::Good)
            },
            "security/antivirus",
        ),
        ("Firewall", firewall, firewall_state, "security/firewall"),
        ("BitLocker", bitlocker.0, bitlocker.1, "security/bitlocker"),
        ("User Account Control", uac.0.into(), uac.1, "security/uac"),
        ("SmartScreen", smart_screen.0.into(), smart_screen.1, "security/smartscreen"),
        ("Restart pending", restart.0.into(), restart.1, "health/restart-pending"),
    ];
    // A link to a help topic two rows share outlines the first of them.
    for (i, (title, value, (badge, level), topic)) in rows.iter().enumerate() {
        let first = !rows[..i].iter().any(|r| r.3 == *topic);
        let keys = if first { vec![*topic] } else { Vec::new() };
        ui::revealed(ui, &keys, |ui| {
            crate::checks_view::row(ui, title, value, badge, *level, topic);
        });
    }
    ui.add_space(8.0);
    ui::info_bar(
        ui,
        Level::Info,
        "",
        "PC Tools reports these and never changes them. Change them in Windows Security.",
    );
    ui.add_space(6.0);
    if ui::button(ui, "Open Windows Security").clicked() {
        widgets::open_settings("windowsdefender:");
    }
}

fn startup_table(ui: &mut Ui, report: &HealthReport) {
    let pal = p();
    TableBuilder::new(ui)
        .id_salt("startup")
        .striped(true)
        .resizable(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::exact(52.0))
        .column(Column::initial(200.0).at_least(100.0))
        .column(Column::initial(170.0))
        .column(Column::remainder().clip(true))
        .max_scroll_height(320.0)
        .header(26.0, |mut h| {
            for title in ["State", "Name", "From", "Command"] {
                h.col(|ui| {
                    ui.label(RichText::new(title).small().color(pal.text2));
                });
            }
        })
        .body(|mut body| {
            for item in &report.startup {
                body.row(26.0, |mut row| {
                    row.col(|ui| {
                        if item.enabled {
                            ui.label(RichText::new("On").color(pal.good));
                        } else {
                            ui.label(RichText::new("Off").color(pal.text3));
                        }
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(&item.name).color(pal.text));
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(item.origin()).color(pal.text2));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(RichText::new(&item.command).small().color(pal.text3)).truncate());
                    });
                });
            }
        });
}

// --------------------------------------------------------------------- log ---

pub fn log(app: &mut PcToolsApp, ui: &mut Ui) {
    ui::page_header(ui, "Log", "Everything this session has done. Nothing is ever sent anywhere.");
    if let Some(path) = app.logger.path().cloned() {
        ui::settings_row(ui, "Log file", &path.display().to_string(), |ui| {
            if ui::button(ui, "Open folder").clicked()
                && let Some(dir) = path.parent()
            {
                widgets::open_folder(dir);
            }
        });
        ui.add_space(12.0);
    }
    ui::card(ui, |ui| {
        app.logger.with_session_lines(|lines| {
            if lines.is_empty() {
                ui::caption(ui, "Nothing yet.");
                return;
            }
            // A long session has thousands of lines: lay out only those in
            // view and leave the right amount of space for the rest.
            let font = egui::FontId::monospace(12.0);
            let step = ui.fonts_mut(|f| f.row_height(&font)) + ui.spacing().item_spacing.y;
            let top = ui.cursor().top();
            let view = ui.clip_rect();
            let first = (((view.top() - top) / step).floor().max(0.0) as usize).min(lines.len());
            let last = (((view.bottom() - top) / step).ceil().max(0.0) as usize).clamp(first, lines.len());
            ui.add_space(first as f32 * step);
            let color = p().text2;
            for line in &lines[first..last] {
                ui.add(egui::Label::new(RichText::new(line).font(font.clone()).color(color)).truncate());
            }
            ui.add_space((lines.len() - last) as f32 * step);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::LaunchOptions;
    use pctools_core::health::Finding;

    fn finding(severity: Severity, area: &str, message: &str) -> Finding {
        Finding {
            severity,
            area: area.into(),
            message: message.into(),
            next_step: String::new(),
        }
    }

    #[test]
    fn the_health_card_lists_what_its_headline_counts() {
        let low_space = Finding {
            severity: Severity::Info,
            area: "Disk".into(),
            message: "Drive D: has 12% free".into(),
            next_step: String::new(),
        };
        let mut all = vec![finding(Severity::Critical, "Security", "a")];
        all.extend((0..4).map(|_| finding(Severity::Warning, "Updates", "b")));
        all.extend((0..2).map(|_| finding(Severity::Info, "System", "c")));
        all.push(low_space.clone());
        let (rows, notes) = hero_findings(&all);
        assert_eq!(pctools_core::health::summarize(&all), "1 needing attention now, 4 worth looking at");
        assert_eq!((rows.len(), notes), (5, 2));

        let quiet = vec![finding(Severity::Info, "System", "c"), low_space];
        let (rows, notes) = hero_findings(&quiet);
        assert_eq!(pctools_core::health::summarize(&quiet), "2 minor notes");
        assert_eq!((rows.len(), notes), (2, 0));
    }

    /// One of each finding core writes, by area and wording (health::score
    /// and PcChecks::findings).
    fn every_finding() -> Vec<Finding> {
        use Severity::*;
        vec![
            finding(Critical, "Disk", "C: has only 2.1 GB free (1%)."),
            finding(Warning, "Disk", "D: is low on space: 56.8 GB free (6.1%)."),
            finding(Info, "Disk", "E: has 90.0 GB free (14%)."),
            finding(Critical, "Disk", "Samsung SSD: Predicted to fail"),
            finding(Info, "Updates", pctools_core::model::RESTART_PENDING),
            finding(Warning, "Security", "Defender real-time protection is off."),
            finding(Warning, "Security", "Defender signatures are 9 days old."),
            finding(Warning, "Security", "The Public firewall profile is off."),
            finding(Warning, "Security", "C: is not encrypted with BitLocker."),
            finding(
                Warning,
                "Security",
                "User Account Control is disabled, so elevation prompts are suppressed.",
            ),
            finding(Warning, "Security", "SmartScreen application reputation checking is off."),
            finding(Warning, "Security", "Microsoft Defender doesn't scan C:\\: the whole drive."),
            finding(Warning, "Security", "Microsoft Defender skips 2 exclusions that let a lot through."),
            finding(Critical, "Stability", "This machine has crashed 3 times in the last 7 days."),
            finding(Warning, "Stability", "2 disk errors in the last 7 days."),
            finding(Warning, "Battery", "Holds 55% of its design capacity."),
            finding(Info, "Battery", "Holds 77% of its design capacity."),
            finding(Info, "Startup", "21 programs start with Windows."),
            finding(Critical, "Windows", "Windows 10 gets no more security updates (since 14 Oct 2025)."),
            finding(Warning, "Windows", "Windows 11 24H2 stops getting security updates on 13 Oct 2026."),
            finding(
                Warning,
                "Secure Boot",
                "This PC still has the 2011 Secure Boot certificates, which expired in 2026.",
            ),
            finding(Warning, "Activation", "Windows is not activated: notification mode."),
            finding(Warning, "Devices", "2 devices have a problem in Device Manager."),
            finding(Critical, "Memory", "The Windows Memory Diagnostic found errors in this PC's RAM."),
            finding(
                Warning,
                "Memory",
                "Memory is nearly used up: 30.0 GB of 31.0 GB promised to programs.",
            ),
            finding(
                Warning,
                "Backup",
                "System Restore is off, so there is nothing to go back to after a bad update or driver.",
            ),
            finding(Info, "Windows 11", "This PC can't take Windows 11: TPM 2.0."),
        ]
    }

    #[test]
    fn every_dashboard_finding_opens_a_place_that_exists() {
        // The Health page as the demo report draws it, with the parts the
        // demo PC has no finding for filled in.
        let mut report = pctools_core::health::build_report(&crate::demo::DemoProbe, &pctools_core::health::ReportOptions::default());
        if let Some(c) = report.checks.as_mut() {
            c.win11.get_or_insert(Err("not read".into()));
        }
        let ctx = egui::Context::default();
        let mut app = PcToolsApp::with_context(
            &ctx,
            LaunchOptions {
                theme: crate::theme::ThemeChoice::Dark,
                page: Page::Health,
            },
        );
        app.health = Job::Done(report.clone());
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.draw(ui));
        out.textures_delta.clear();
        let drawn: Vec<String> = ctx.data(|d| d.get_temp(egui::Id::unique("drawn-places"))).unwrap_or_default();

        for f in every_finding().iter().chain(&report.findings) {
            match finding_target(f) {
                Target::HealthRow(key) => assert!(drawn.iter().any(|d| d == key), "{}: no place {key} on Health", f.message),
                Target::Scan(drive) => assert!(drive.is_some(), "{}: no drive", f.message),
                Target::Page(_) => panic!("{}: opens only a page", f.message),
                _ => {}
            }
        }
        assert_eq!(finding_target(&every_finding()[1]), Target::Scan(Some('D')));
        assert_eq!(finding_target(&every_finding()[4]), Target::WindowsUpdate);
        assert_eq!(finding_target(&every_finding()[13]), Target::Crashes);
        assert_eq!(finding_target(&every_finding()[17]), Target::StartupApps);
    }
}
