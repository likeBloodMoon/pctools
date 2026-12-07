//! One function per page. Nothing on any v0.1 page changes the machine.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use eframe::egui::{self, RichText, Ui};

use pctools_core::format::{format_bytes, format_duration_secs};
use pctools_core::health::HealthReport;
use pctools_core::model::{DiskVerdict, StartupSource};
use pctools_core::usage::{ScanOptions, ScanProgress, UsageEntry, scan};

use crate::app::{Page, PcToolsApp};
use crate::job::Job;
use crate::widgets::{self, card, facts, page_title};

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
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Checking this PC… {secs:.0} s"));
        });
        return;
    }
    // Take the report out so `show` can borrow the app mutably.
    let job = std::mem::replace(&mut app.health, Job::Idle);
    match &job {
        Job::Done(report) => show(app, ui, report),
        _ => {
            if ui.button("Check this PC").clicked() {
                app.refresh_health(ui.ctx());
            }
        }
    }
    if matches!(app.health, Job::Idle) {
        app.health = job;
    }
}

// --------------------------------------------------------------- dashboard ---

pub fn dashboard(app: &mut PcToolsApp, ui: &mut Ui) {
    page_title(ui, "Dashboard", "How this PC is doing, and why.");
    with_report(app, ui, |app, ui, report| {
        card(ui, "", |ui| {
            ui.horizontal(|ui| {
                widgets::score_gauge(ui, report.score, report.grade.label());
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    ui.add_space(24.0);
                    ui.label(RichText::new(&report.summary).size(20.0).strong());
                    ui.add_space(4.0);
                    let host = if report.computer_name.is_empty() {
                        "this PC".to_string()
                    } else {
                        report.computer_name.clone()
                    };
                    ui.label(
                        RichText::new(format!(
                            "{host} · checked {} · {:.1} s",
                            report.generated.format("%H:%M"),
                            report.duration_ms as f64 / 1000.0
                        ))
                        .weak(),
                    );
                    if report.sections_read < report.sections_total {
                        ui.label(
                            RichText::new(format!(
                                "Based on {} of {} checks. The rest are listed on the Health page.",
                                report.sections_read, report.sections_total
                            ))
                            .color(widgets::WARN),
                        );
                    }
                    ui.add_space(10.0);
                    if ui.button("Check again").clicked() {
                        app.refresh_health(ui.ctx());
                    }
                });
            });
        });
        ui.add_space(12.0);

        card(ui, "What to look at", |ui| {
            if report.findings.is_empty() {
                ui.label(RichText::new("Nothing needs attention.").color(widgets::GOOD));
            }
            for finding in &report.findings {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("● {}", finding.severity.label()))
                            .color(widgets::severity_color(finding.severity))
                            .strong(),
                    );
                    ui.label(RichText::new(&finding.area).weak());
                    ui.label(&finding.message);
                });
                ui.label(RichText::new(format!("     → {}", finding.next_step)).small().weak());
                ui.add_space(4.0);
            }
        });
        ui.add_space(12.0);

        card(ui, "Drives", |ui| {
            if report.disk_space.is_empty() {
                ui.label(RichText::new("Drive list unavailable.").weak());
            }
            for disk in &report.disk_space {
                widgets::drive_bar(ui, disk);
            }
            ui.horizontal(|ui| {
                if ui.link("Find what is using the space →").clicked() {
                    app.page = Page::Storage;
                }
                ui.add_space(16.0);
                if ui.link("Clean up →").clicked() {
                    app.page = Page::Maintenance;
                }
            });
            if let Some(freed) = app.maintenance.last_freed {
                ui.label(
                    RichText::new(format!("Your last cleanup freed {}.", format_bytes(freed)))
                        .small()
                        .weak(),
                );
            }
        });
    });
}

// ----------------------------------------------------------------- storage ---

pub fn storage(app: &mut PcToolsApp, ui: &mut Ui) {
    page_title(
        ui,
        "Storage",
        "Free space per drive, and the largest folders and files. Nothing is deleted here.",
    );

    if let Some(report) = app.health.done() {
        let drives = report.disk_space.clone();
        card(ui, "Drives", |ui| {
            for disk in &drives {
                widgets::drive_bar(ui, disk);
            }
        });
        ui.add_space(12.0);
    }

    card(ui, "Where did the space go?", |ui| {
        let running = app.scan.job.is_running();
        ui.horizontal(|ui| {
            ui.label("Folder");
            ui.add_enabled(
                !running,
                egui::TextEdit::singleline(&mut app.scan.path).desired_width(ui.available_width() - 260.0),
            );
            if let Some(report) = app.health.done() {
                for disk in report.disk_space.iter().take(3) {
                    if ui
                        .add_enabled(!running, egui::Button::new(&disk.drive))
                        .on_hover_text("Scan the whole drive")
                        .clicked()
                    {
                        app.scan.path = format!("{}\\", disk.drive);
                    }
                }
            }
            if running {
                if ui.button("Stop").clicked() {
                    app.scan.progress.cancel.store(true, Ordering::Relaxed);
                }
            } else if ui.button(RichText::new("Scan").strong()).clicked() {
                start_scan(app, ui.ctx());
            }
        });
        ui.add_space(8.0);

        if let Some(secs) = app.scan.job.elapsed_secs() {
            let p = &app.scan.progress;
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!(
                    "{} files, {} so far · {secs:.0} s",
                    p.files.load(Ordering::Relaxed),
                    format_bytes(p.bytes.load(Ordering::Relaxed))
                ));
            });
            return;
        }

        match app.scan.job.done() {
            Some(Err(error)) => {
                ui.label(RichText::new(error).color(widgets::BAD));
            }
            Some(Ok(usage)) => {
                let mut note = format!(
                    "{} in {} files · {:.1} s",
                    format_bytes(usage.total_bytes),
                    usage.total_files,
                    usage.duration_ms as f64 / 1000.0
                );
                if usage.skipped_folders > 0 {
                    note.push_str(&format!(" · {} folder(s) could not be opened", usage.skipped_folders));
                }
                if usage.cancelled {
                    note.push_str(" · stopped early, totals are partial");
                }
                ui.label(RichText::new(note).weak());
                ui.add_space(8.0);
                ui.columns(2, |cols| {
                    usage_list(&mut cols[0], "Largest folders", &usage.largest_folders, usage.total_bytes);
                    usage_list(&mut cols[1], "Largest files", &usage.largest_files, usage.total_bytes);
                });
            }
            None => {
                ui.label(RichText::new("Your user folder is where the surprises usually are. Scanning a whole drive takes longer.").weak());
            }
        }
    });
}

fn start_scan(app: &mut PcToolsApp, ctx: &egui::Context) {
    let root = PathBuf::from(app.scan.path.trim());
    app.scan.progress = Arc::new(ScanProgress::default());
    let progress = Arc::clone(&app.scan.progress);
    let logger = Arc::clone(&app.logger);
    logger.info(format!("Scanning {}", root.display()));
    app.scan.job = Job::spawn(ctx, move || {
        let result = scan(&root, &ScanOptions::default(), &progress).map_err(|e| format!("Cannot scan {}: {e}", root.display()));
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

fn usage_list(ui: &mut Ui, title: &str, entries: &[UsageEntry], total: u64) {
    ui.label(RichText::new(title).strong());
    ui.add_space(4.0);
    if entries.is_empty() {
        ui.label(RichText::new("Nothing over 10 MB.").weak());
    }
    for entry in entries {
        ui.horizontal(|ui| {
            ui.add_sized([72.0, 18.0], egui::Label::new(RichText::new(format_bytes(entry.size)).monospace()));
            let share = if total > 0 { entry.size as f32 / total as f32 } else { 0.0 };
            ui.add(egui::ProgressBar::new(share).desired_width(60.0).desired_height(8.0));
            let name = entry
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| entry.path.display().to_string());
            let response = ui.add(egui::Label::new(name).truncate().sense(egui::Sense::click()));
            if response
                .on_hover_text(format!("{}\nClick to show in Explorer", entry.path.display()))
                .clicked()
            {
                widgets::reveal_in_explorer(&entry.path);
            }
        });
    }
}

// ------------------------------------------------------------------ health ---

pub fn health(app: &mut PcToolsApp, ui: &mut Ui) {
    page_title(ui, "Health", "Read-only reports. Nothing on this page changes the machine.");
    with_report(app, ui, |app, ui, report| {
        if let Some(system) = &report.system {
            card(ui, "This PC", |ui| {
                facts(
                    ui,
                    "system",
                    &[
                        ("Computer", system.computer_name.clone()),
                        ("Model", format!("{} {}", system.manufacturer, system.model).trim().to_string()),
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
                            format!("{}, Secure Boot {}", system.firmware, yes_no(system.secure_boot).to_lowercase()),
                        ),
                        ("BIOS", system.bios_version.clone()),
                        ("Up for", system.uptime_secs.map(format_duration_secs).unwrap_or_default()),
                    ],
                );
            });
            ui.add_space(12.0);
        }

        if let Some(security) = &report.security {
            card(ui, &format!("Security · {}", security.grade), |ui| {
                let mut rows: Vec<(&str, String)> = Vec::new();
                rows.push((
                    "Defender",
                    match &security.defender {
                        Some(d) => format!(
                            "Real-time protection {}, signatures {}",
                            if d.real_time_protection { "on" } else { "off" },
                            d.signature_age_days
                                .map(|a| format!("{a} day(s) old"))
                                .unwrap_or_else(|| "age unknown".into())
                        ),
                        None => "Not available".into(),
                    },
                ));
                rows.push(("Antivirus", security.antivirus_products.join(", ")));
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
                    .join(", ");
                rows.push(("Firewall", firewall));
                rows.push((
                    "BitLocker",
                    match &security.bitlocker {
                        None => "Unknown (needs admin, or not on this edition)".into(),
                        Some(v) if v.is_empty() => "No encryptable volumes".into(),
                        Some(v) => v
                            .iter()
                            .map(|b| format!("{} {}", b.mount_point, b.protection_status))
                            .collect::<Vec<_>>()
                            .join(", "),
                    },
                ));
                rows.push(("UAC", yes_no(security.uac_enabled)));
                rows.push((
                    "SmartScreen",
                    if security.smart_screen.is_empty() {
                        "Windows default".into()
                    } else {
                        security.smart_screen.clone()
                    },
                ));
                rows.push(("Restart pending", yes_no(Some(security.reboot_pending))));
                facts(ui, "security", &rows);
                ui.add_space(6.0);
                ui.label(
                    RichText::new("PC Tools reports these and never changes them. Change them in Windows Security.")
                        .small()
                        .weak(),
                );
            });
            ui.add_space(12.0);
        }

        if !report.disk_health.is_empty() {
            card(ui, "Disks", |ui| {
                for disk in &report.disk_health {
                    let color = match disk.verdict {
                        DiskVerdict::Healthy => widgets::GOOD,
                        DiskVerdict::Attention => widgets::BAD,
                        DiskVerdict::Unknown => egui::Color32::GRAY,
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("●").color(color));
                        ui.label(RichText::new(&disk.friendly_name).strong());
                        ui.label(RichText::new(format!("{} {} · {}", disk.bus_type, disk.media_type, format_bytes(disk.size))).weak());
                        ui.label(&disk.health_status);
                    });
                    let mut details = Vec::new();
                    if let Some(w) = disk.wear {
                        details.push(format!("{w}% worn"));
                    }
                    if let Some(t) = disk.temperature_c {
                        details.push(format!("{t} °C"));
                    }
                    if let Some(h) = disk.power_on_hours {
                        details.push(format!("{h} hours powered on"));
                    }
                    if !disk.counters_readable {
                        details.push("wear and errors need admin".into());
                    }
                    details.extend(disk.concerns.iter().cloned());
                    ui.label(RichText::new(format!("    {}", details.join(" · "))).small().weak());
                }
            });
            ui.add_space(12.0);
        }

        if let Some(events) = &report.events {
            card(ui, "Stability", |ui| {
                ui.label(&events.verdict);
                for crash in &events.crashes {
                    let when = crash.time.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
                    ui.label(
                        RichText::new(format!("{when}  {}  {}", crash.provider, crash.message))
                            .small()
                            .weak(),
                    );
                }
            });
            ui.add_space(12.0);
        }

        for battery in &report.battery {
            card(ui, "Battery", |ui| {
                ui.label(&battery.verdict);
            });
            ui.add_space(12.0);
        }

        let startup_read = !report.unavailable.iter().any(|u| u.section == "Startup");
        if startup_read {
            card(
                ui,
                &format!("Startup · {} program(s) start with Windows", report.startup_count),
                |ui| {
                    egui::CollapsingHeader::new("Show the list").show(ui, |ui| {
                        egui::Grid::new("startup")
                            .num_columns(4)
                            .striped(true)
                            .spacing([16.0, 4.0])
                            .show(ui, |ui| {
                                for item in &report.startup {
                                    ui.label(if item.enabled {
                                        RichText::new("On").color(widgets::GOOD)
                                    } else {
                                        RichText::new("Off").weak()
                                    });
                                    ui.label(&item.name);
                                    ui.label(
                                        RichText::new(match item.source {
                                            StartupSource::Registry => "Registry",
                                            StartupSource::Folder => "Startup folder",
                                            StartupSource::ScheduledTask => "Task",
                                        })
                                        .weak(),
                                    );
                                    ui.add(egui::Label::new(RichText::new(&item.command).small().weak()).truncate());
                                    ui.end_row();
                                }
                            });
                    });
                    ui.label(RichText::new("Switching these off, reversibly, arrives in v0.4.").small().weak());
                },
            );
        }

        if !report.unavailable.is_empty() {
            ui.add_space(12.0);
            card(ui, "Could not read", |ui| {
                for u in &report.unavailable {
                    ui.label(format!("{}: {}", u.section, u.error));
                }
                if !app.is_admin {
                    ui.add_space(6.0);
                    if ui.button("Restart as admin").clicked() {
                        app.relaunch_as_admin();
                    }
                }
            });
        }

        ui.add_space(12.0);
        if ui.button("Check again").clicked() {
            app.refresh_health(ui.ctx());
        }
    });
}

// --------------------------------------------------------------------- log ---

pub fn log(app: &mut PcToolsApp, ui: &mut Ui) {
    page_title(ui, "Log", "Everything this session has done. Nothing is ever sent anywhere.");
    if let Some(path) = app.logger.path().cloned() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(path.display().to_string()).weak().monospace());
            if ui.small_button("Open folder").clicked()
                && let Some(dir) = path.parent()
            {
                widgets::open_folder(dir);
            }
        });
        ui.add_space(8.0);
    }
    card(ui, "", |ui| {
        for line in app.logger.session_lines() {
            ui.label(RichText::new(line).monospace().small());
        }
    });
}

// --------------------------------------------------------------- not yet ---

pub fn coming_soon(ui: &mut Ui, page: Page) {
    page_title(ui, page.title(), "");
    let what = match page {
        Page::Network => "A connectivity verdict that names the failing layer, then DNS and adapter settings.",
        Page::Software => "Windows Update, winget upgrades, problem devices, and preinstalled-app removal from an allowlist.",
        Page::Preferences => "Windows settings as checkboxes that show what is set now. Clearing one restores the default.",
        _ => "",
    };
    card(
        ui,
        &format!("Arrives in {}", page.arrives_in().unwrap_or("a later version")),
        |ui| {
            ui.label(what);
            ui.add_space(6.0);
            ui.label(
                RichText::new("v0.1 is read-only on purpose: the parts that change things come one at a time, each with a preview first.")
                    .weak(),
            );
        },
    );
}
