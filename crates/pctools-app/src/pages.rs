//! Dashboard, Storage, Health, Log, and the placeholders for later pages.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icon;

use pctools_core::format::{format_bytes, format_duration_secs};
use pctools_core::health::HealthReport;
use pctools_core::model::{DiskVerdict, StartupSource};
use pctools_core::usage::{ScanOptions, ScanProgress, Source, UsageEntry};
use pctools_win::storage::scan;

use crate::app::{Page, PcToolsApp};
use crate::job::Job;
use crate::theme::{self, p};
use crate::ui::{self, Level};
use crate::widgets;

fn yes_no(value: Option<bool>) -> String {
    match value {
        Some(true) => "Yes".into(),
        Some(false) => "No".into(),
        None => "Unknown".into(),
    }
}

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
            if ui::primary_button(ui, icon::PLAY, "Check this PC").clicked() {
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
            if ui::button(ui, if format == Format::Html { icon::FILE_HTML } else { "" }, label).clicked() {
                let dir = pctools_win::documents_dir().unwrap_or_default().join("PC Tools");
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

/// Where a finding's area is dealt with.
fn page_for_area(area: &str) -> Page {
    match area {
        "Disk" => Page::Storage,
        _ => Page::Health,
    }
}

// --------------------------------------------------------------- dashboard ---

pub fn dashboard(app: &mut PcToolsApp, ui: &mut Ui) {
    ui::page_header(ui, "Dashboard", "How this PC is doing, and why.");
    with_report(app, ui, |app, ui, report| {
        let pal = p();

        // Hero: the score, what it means, the two things to do next.
        ui::hero_card(ui, widgets::score_color(report.score), |ui| {
            ui.horizontal(|ui| {
                ui::score_ring(ui, report.score, report.grade.label(), widgets::score_color(report.score));
                ui.add_space(24.0);
                ui.vertical(|ui| {
                    ui.add_space(22.0);
                    ui.label(RichText::new(&report.summary).font(theme::semibold(20.0)).color(pal.text));
                    let host = if report.computer_name.is_empty() {
                        "This PC".to_string()
                    } else {
                        report.computer_name.clone()
                    };
                    ui::secondary(
                        ui,
                        &format!(
                            "{host} · checked at {} · took {:.1} s",
                            report.generated.format("%H:%M"),
                            report.duration_ms as f64 / 1000.0
                        ),
                    );
                    if report.sections_read < report.sections_total {
                        ui.label(
                            RichText::new(format!(
                                "Based on {} of {} checks; the rest are listed on the Health page.",
                                report.sections_read, report.sections_total
                            ))
                            .small()
                            .color(pal.caution),
                        );
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui::primary_button(ui, icon::BROOM, "Clean up").clicked() {
                            app.page = Page::Maintenance;
                        }
                        if ui::button(ui, icon::ARROWS_CLOCKWISE, "Check again").clicked() {
                            app.refresh_health(ui.ctx());
                        }
                    });
                });
            });
        });
        ui.add_space(12.0);

        // Tiles.
        let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let drive = report
            .disk_space
            .iter()
            .find(|d| d.drive.eq_ignore_ascii_case(&system_drive))
            .or(report.disk_space.first());
        let crashes = report.events.as_ref().map(|e| e.crashes.len());
        let mut go = None;
        ui.columns(4, |cols| {
            let (value, detail, level) = match drive {
                Some(d) => (
                    format!("{} free", format_bytes(d.free)),
                    format!("{} of {}", d.drive, format_bytes(d.size)),
                    widgets::pressure_level(d.pressure),
                ),
                None => ("–".into(), "Drives not read".into(), Level::Neutral),
            };
            if ui::stat_tile(&mut cols[0], icon::HARD_DRIVES, "Storage", &value, &detail, level).clicked() {
                go = Some(Page::Storage);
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
            if ui::stat_tile(&mut cols[1], icon::SHIELD_CHECK, "Security", &value, &detail, level).clicked() {
                go = Some(Page::Health);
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
            if ui::stat_tile(&mut cols[2], icon::HEARTBEAT, "Stability", &value, &detail, level).clicked() {
                go = Some(Page::Health);
            }
            let level = if report.startup_count > 15 {
                Level::Caution
            } else {
                Level::Neutral
            };
            if ui::stat_tile(
                &mut cols[3],
                icon::ROCKET_LAUNCH,
                "Startup",
                &format!("{} apps", report.startup_count),
                "Start with Windows",
                level,
            )
            .clicked()
            {
                go = Some(Page::Health);
            }
        });
        if let Some(page) = go {
            app.page = page;
        }

        ui::section(ui, "What to look at");
        if report.findings.is_empty() {
            ui::info_bar(ui, Level::Good, "All good", "Nothing needs attention.");
        }
        for (i, finding) in report.findings.iter().enumerate() {
            let level = widgets::severity_level(finding.severity);
            let mut open = false;
            ui.push_id(i, |ui| {
                ui::settings_row_tinted(ui, level.icon(), level.color(), &finding.message, &finding.next_step, |ui| {
                    if ui::button(ui, icon::ARROW_RIGHT, "Open").clicked() {
                        open = true;
                    }
                    ui::help_button(ui, finding.help());
                    ui::badge(ui, finding.area.as_str(), level.color());
                });
            });
            if open {
                app.page = page_for_area(&finding.area);
            }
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
            ui::settings_row(ui, icon::HARD_DRIVE, &title, &desc, |ui| {
                let level = widgets::pressure_level(disk.pressure);
                ui::fixed(ui, 96.0, egui::Align::Min, |ui| ui::badge(ui, disk.pressure.label(), level.color()));
                let used = if disk.size > 0 { disk.used as f32 / disk.size as f32 } else { 0.0 };
                ui::meter(ui, used, 180.0, widgets::pressure_color(disk.pressure));
            });
        });
    }
}

/// Each drive's used space as a share of its size, over the recorded days.
fn space_over_time(ui: &mut Ui, history: &[pctools_core::diskhistory::Sample]) {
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
            color: crate::charts::color(i),
            points: history
                .iter()
                .map(|s| {
                    let v = s.volumes.iter().find(|v| &v.drive == d).filter(|v| v.size > 0);
                    (day(s.time), v.map(|v| v.used as f64 * 100.0 / v.size as f64))
                })
                .collect(),
            fill: i == 0,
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
        let logger = Arc::clone(&app.logger);
        crate::drives::rows(&mut app.drives, ui, &report, &app.disk_history, app.is_admin, &logger);
        space_over_time(ui, &app.disk_history);
    }

    if let Some(crate::winspace::Wish::OpenMaintenance) = crate::winspace::section(&mut app.winspace, ui, app.is_admin) {
        app.page = crate::app::Page::Maintenance;
    }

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
                    if ui::button_enabled(ui, !running, "", &disk.drive)
                        .on_hover_text("Scan the whole drive")
                        .clicked()
                    {
                        app.scan.path = format!("{}\\", disk.drive);
                    }
                }
            }
            let up = PathBuf::from(app.scan.path.trim()).parent().map(Path::to_path_buf);
            if let Some(up) = up
                && ui::button_enabled(ui, !running, icon::ARROW_BEND_LEFT_UP, "")
                    .on_hover_text(format!("Up to {}", up.display()))
                    .clicked()
            {
                app.scan.path = up.display().to_string();
                start_scan(app, ui.ctx());
            }
            if running {
                if ui::button(ui, icon::STOP, "Stop").clicked() {
                    app.scan.progress.cancel.store(true, Ordering::Relaxed);
                }
            } else if ui::primary_button(ui, icon::MAGNIFYING_GLASS, "Scan").clicked() {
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
    // Dimming applies to this scope only, not to the section below.
    ui.scope(|ui| {
        if let Some(usage) = usage {
            ui.add_space(8.0);
            // The previous result stays, dimmed, while the next scan runs.
            if running {
                ui.disable();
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
                );
                open = open.take().or(folder);
                usage_list(
                    &mut cols[1],
                    "Largest files",
                    icon::FILE,
                    &usage.largest_files,
                    usage.total_bytes,
                    false,
                );
            });
            if let Some(folder) = open {
                app.scan.path = folder.display().to_string();
                start_scan(app, ui.ctx());
            }
        }
    });

    let logger = Arc::clone(&app.logger);
    crate::duplicates_view::section(&mut app.duplicates, ui, app.is_admin, &logger);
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
/// drive's table is read); files show in Explorer. Returns the folder to open.
fn usage_list(ui: &mut Ui, title: &str, glyph: &str, entries: &[UsageEntry], total: u64, folders: bool) -> Option<PathBuf> {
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
                                    .sense(egui::Sense::click()),
                            )
                        })
                        .inner;
                    let hint = if folders {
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
                        if folders
                            && ui
                                .small_button(RichText::new(icon::ARROW_SQUARE_OUT).color(pal.text2))
                                .on_hover_text("Show in Explorer")
                                .clicked()
                        {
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
        export_row(app, ui, report);
        if let Some(system) = &report.system {
            ui::section(ui, "This PC");
            ui::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::DESKTOP).size(36.0).color(pal.accent_text));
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

        if let Some(checks) = &report.checks {
            crate::checks_view::section(ui, checks, app.is_admin);
        }

        if let Some(security) = &report.security {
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
                    if d.real_time_protection { Level::Good } else { Level::Caution },
                ),
                None => ("Not available".into(), Level::Neutral),
            };
            let firewall_on = security.firewall.iter().all(|f| f.enabled);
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
            let bitlocker = match &security.bitlocker {
                None => ("Unknown: needs admin, or not on this edition".to_string(), Level::Neutral),
                Some(v) if v.is_empty() => ("No encryptable volumes".to_string(), Level::Neutral),
                Some(v) => (
                    v.iter()
                        .map(|b| format!("{} {}", b.mount_point, b.protection_status))
                        .collect::<Vec<_>>()
                        .join(" · "),
                    if v.iter().all(|b| b.protection_status == "On") {
                        Level::Good
                    } else {
                        Level::Caution
                    },
                ),
            };
            let rows: Vec<(&str, &str, String, Level)> = vec![
                (icon::SHIELD_CHECK, "Microsoft Defender", defender.0, defender.1),
                (
                    icon::SHIELD,
                    "Antivirus registered",
                    if security.antivirus_products.is_empty() {
                        "None reported".into()
                    } else {
                        security.antivirus_products.join(", ")
                    },
                    if security.antivirus_products.is_empty() {
                        Level::Caution
                    } else {
                        Level::Good
                    },
                ),
                (
                    icon::FIRE,
                    "Firewall",
                    firewall,
                    if firewall_on { Level::Good } else { Level::Caution },
                ),
                (icon::LOCK, "BitLocker", bitlocker.0, bitlocker.1),
                (
                    icon::SHIELD_STAR,
                    "User Account Control",
                    yes_no(security.uac_enabled),
                    if security.uac_enabled == Some(false) {
                        Level::Caution
                    } else {
                        Level::Good
                    },
                ),
                (
                    icon::FINGERPRINT,
                    "SmartScreen",
                    if security.smart_screen.is_empty() {
                        "Windows default".into()
                    } else {
                        security.smart_screen.clone()
                    },
                    if security.smart_screen.starts_with("Off") {
                        Level::Caution
                    } else {
                        Level::Good
                    },
                ),
                (
                    icon::ARROWS_CLOCKWISE,
                    "Restart pending",
                    yes_no(Some(security.reboot_pending)),
                    if security.reboot_pending { Level::Info } else { Level::Good },
                ),
            ];
            for (i, (glyph, title, value, level)) in rows.iter().enumerate() {
                ui.push_id(("sec", i), |ui| {
                    ui::settings_row(ui, glyph, title, value, |ui| {
                        ui.label(RichText::new(level.icon()).size(18.0).color(level.color()));
                    });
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
            if ui::button(ui, icon::ARROW_SQUARE_OUT, "Open Windows Security").clicked() {
                widgets::open_settings("windowsdefender:");
            }
        }

        if !report.disk_health.is_empty() {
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
                    ui::settings_row(ui, icon::HARD_DRIVE, &disk.friendly_name, &details.join(" · "), |ui| {
                        ui::badge(ui, &disk.health_status, level.color());
                    });
                });
            }
        }

        if let Some(events) = &report.events {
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
                let when = crash.time.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
                ui::caption(ui, &format!("{when}  ·  {}  ·  {}", crash.provider, crash.message));
            }
        }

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
                ui::settings_row(ui, icon::BATTERY_FULL, &battery.name, &battery.verdict, |ui| {
                    if let Some(h) = battery.health_percent {
                        ui::badge(ui, &format!("{h}%"), level.color());
                    }
                });
            });
        }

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
                ui.add_space(6.0);
                ui::caption(ui, "Switch these on and off on the Tweaks page, under Startup apps.");
            });
        }

        if !report.unavailable.is_empty() {
            ui::section(ui, "Could not read");
            for u in &report.unavailable {
                ui::info_bar(ui, Level::Neutral, &u.section, &u.error);
                ui.add_space(4.0);
            }
            if !app.is_admin && ui::button(ui, icon::SHIELD_STAR, "Restart as admin").clicked() {
                app.relaunch_as_admin();
            }
        }

        ui.add_space(12.0);
        if ui::button(ui, icon::ARROWS_CLOCKWISE, "Check again").clicked() {
            app.refresh_health(ui.ctx());
        }
    });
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
        .column(Column::initial(120.0))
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
                        ui.label(
                            RichText::new(match item.source {
                                StartupSource::Registry => "Registry",
                                StartupSource::Folder => "Startup folder",
                                StartupSource::ScheduledTask => "Task",
                            })
                            .color(pal.text2),
                        );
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
        ui::settings_row(ui, icon::FOLDER, "Log file", &path.display().to_string(), |ui| {
            if ui::button(ui, icon::ARROW_SQUARE_OUT, "Open folder").clicked()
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
