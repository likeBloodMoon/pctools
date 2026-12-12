//! The Storage page's drive rows: each opens downwards into what the drive
//! is (the disk under it, its file system, its health) and a button to
//! optimise it with Windows' own optimiser.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;

use pctools_core::action::{ActionResult, Mode, Status};
use pctools_core::diskhistory::Sample;
use pctools_core::drives::{Media, VolumeDetails};
use pctools_core::format::format_bytes;
use pctools_core::health::HealthReport;
use pctools_core::log::Logger;
use pctools_core::model::{DiskHealth, DiskSpace};
use pctools_core::steps::Steps;

use crate::job::Job;
use crate::theme::p;
use crate::ui::{self, Level};
use crate::widgets;

struct Run {
    drive: String,
    job: Job<ActionResult>,
    steps: Arc<Steps>,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Drives {
    /// The drives whose rows are open.
    pub(crate) open: Vec<String>,
    details: HashMap<String, Job<VolumeDetails>>,
    /// The last optimisation, running or done.
    run: Option<Run>,
}

impl Drives {
    /// A drive is being optimised now.
    pub fn busy(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.job.is_running())
    }

    fn poll(&mut self) {
        for j in self.details.values_mut() {
            j.poll();
        }
        if let Some(r) = &mut self.run {
            let was = r.job.is_running();
            r.job.poll();
            // An optimisation changes "last optimised": read it again.
            if was && !r.job.is_running() {
                self.details.remove(&r.drive);
            }
        }
    }
}

/// One line under the drive's name: free space, file system and where its
/// use is heading.
pub fn describe(disk: &DiskSpace, history: &[Sample]) -> String {
    let mut desc = format!(
        "{} free of {} · {}",
        format_bytes(disk.free),
        format_bytes(disk.size),
        disk.file_system
    );
    if let Some(f) = pctools_core::diskhistory::space(history, &disk.drive) {
        desc.push('\n');
        desc.push_str(&pctools_core::diskhistory::describe_space(&f));
    }
    desc
}

pub fn title(disk: &DiskSpace) -> String {
    if disk.label.is_empty() {
        disk.drive.clone()
    } else {
        format!("{}  {}", disk.drive, disk.label)
    }
}

pub fn rows(d: &mut Drives, ui: &mut Ui, report: &HealthReport, history: &[Sample], is_admin: bool, logger: &Arc<Logger>) {
    d.poll();
    if report.disk_space.is_empty() {
        ui::info_bar(ui, Level::Neutral, "", "The drive list could not be read.");
    }
    for disk in &report.disk_space {
        let open = d.open.contains(&disk.drive);
        ui.push_id(&disk.drive, |ui| {
            ui.style_mut().interaction.selectable_labels = false;
            let row = ui::settings_row(ui, icon::HARD_DRIVE, &title(disk), &describe(disk, history), |ui| {
                let level = widgets::pressure_level(disk.pressure);
                let used = if disk.size > 0 { disk.used as f32 / disk.size as f32 } else { 0.0 };
                ui::meter(
                    ui,
                    used,
                    180.0,
                    widgets::drive_color(&disk.drive, disk.pressure, &report.disk_space),
                );
                ui::fixed(ui, 96.0, egui::Align::Min, |ui| ui::badge(ui, disk.pressure.label(), level.color()));
                ui.label(RichText::new(if open { icon::CARET_UP } else { icon::CARET_DOWN }).color(p().text2));
            });
            let row = ui::click_over(ui, &row)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(if open {
                    "Hide details"
                } else {
                    "Show what this drive is, and optimise it"
                });
            ui::focus_ring(ui, &row, row.rect);
            if row.clicked() {
                if open {
                    d.open.retain(|x| x != &disk.drive);
                } else {
                    d.open.push(disk.drive.clone());
                }
            }
            if open {
                expanded(d, ui, disk, &report.disk_health, is_admin, logger);
            }
        });
    }
}

/// The physical disk under a drive letter, matched by its serial number.
fn health_of<'a>(details: &VolumeDetails, disks: &'a [DiskHealth]) -> Option<&'a DiskHealth> {
    let serial = details.device_serial.as_deref()?.trim().to_ascii_uppercase();
    disks
        .iter()
        .find(|h| !h.serial_number.trim().is_empty() && h.serial_number.trim().to_ascii_uppercase() == serial)
}

fn expanded(d: &mut Drives, ui: &mut Ui, disk: &DiskSpace, disks: &[DiskHealth], is_admin: bool, logger: &Arc<Logger>) {
    let job = d.details.entry(disk.drive.clone()).or_insert_with(|| {
        let drive = disk.drive.clone();
        Job::spawn(ui.ctx(), move || {
            if crate::demo::enabled() {
                crate::demo::volume(&drive)
            } else {
                pctools_win::drives::details(&drive)
            }
        })
    });
    let Some(details) = job.done().cloned() else {
        ui::row_details(ui, |ui| ui::working(ui, "Asking Windows about this drive…"));
        return;
    };
    let health = health_of(&details, disks);
    ui::row_details(ui, |ui| {
        // Side by side when there is room, else one list under the other.
        let n = if ui.available_width() >= 640.0 { 2 } else { 1 };
        ui.columns(n, |cols| {
            let media = match (details.media(), details.bus.as_deref()) {
                (Media::Unknown, Some(bus)) => format!("{bus} drive"),
                (m, Some(bus)) => format!("{} on {bus}", m.label()),
                (m, None) => m.label().to_string(),
            };
            let yes = |b: bool| if b { "Yes".to_string() } else { "No".to_string() };
            let mut left = vec![
                ("Type", media),
                ("Model", details.model.clone().unwrap_or_default()),
                ("Serial number", details.device_serial.clone().unwrap_or_default()),
                (
                    "Disk and partition",
                    match (details.disk_number, details.partition_number) {
                        (Some(n), Some(p)) if p > 0 => format!("Disk {n}, partition {p}"),
                        (Some(n), _) => format!("Disk {n}"),
                        _ => String::new(),
                    },
                ),
            ];
            if details.media() == Media::Ssd {
                left.push((
                    "TRIM",
                    match details.trim_enabled {
                        Some(true) => "On".into(),
                        Some(false) => "Off: Windows doesn't tell this SSD which blocks are free".into(),
                        None => String::new(),
                    },
                ));
            }
            if let Some(h) = health {
                left.push(("Health", h.health_status.clone()));
                if let Some(w) = h.wear {
                    left.push(("Wear", format!("{w}% of its rated writes used")));
                }
                if let Some(t) = h.temperature_c {
                    left.push(("Temperature", format!("{t} °C")));
                }
                if let Some(hours) = h.power_on_hours {
                    left.push(("Powered on", format!("{hours} hours, about {:.1} years", hours as f64 / 8766.0)));
                }
            }
            ui::facts(&mut cols[0], &format!("{}-disk", disk.drive), &left);
            let mut right = vec![
                (
                    "File system",
                    match details.cluster_bytes {
                        Some(c) => format!("{}, {} clusters", details.file_system, format_bytes(c)),
                        None => details.file_system.clone(),
                    },
                ),
                ("Kind", details.kind.clone()),
                ("Volume serial", details.volume_serial.clone().unwrap_or_default()),
                ("Holds Windows", yes(details.holds_windows)),
            ];
            if details.compressed {
                right.push(("Compressed", "Yes, the whole drive".into()));
            }
            if details.read_only {
                right.push(("Read-only", "Yes".into()));
            }
            if let Some(b) = details.page_file {
                right.push(("Page file", format_bytes(b)));
            }
            if let Some(b) = details.hibernation_file {
                right.push(("Hibernation file", format_bytes(b)));
            }
            right.push((
                "Last optimised",
                match &details.last_optimised {
                    Some(o) => format!(
                        "{} ({})",
                        o.time
                            .map(|t| pctools_core::format::date(&t))
                            .unwrap_or_else(|| "at some point".into()),
                        o.what
                    ),
                    None => "Not in the event log".into(),
                },
            ));
            ui::facts(&mut cols[n - 1], &format!("{}-volume", disk.drive), &right);
        });

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);
        optimise(d, ui, &details, is_admin, logger);
    });
}

fn optimise(d: &mut Drives, ui: &mut Ui, details: &VolumeDetails, is_admin: bool, logger: &Arc<Logger>) {
    let pal = p();
    let label = match details.media() {
        Media::Ssd => "TRIM now",
        Media::Hdd => "Defragment now",
        Media::Unknown => "Optimise now",
    };
    ui.label(RichText::new("Optimise").font(crate::theme::semibold(14.0)).color(pal.text));
    ui.add(egui::Label::new(RichText::new(details.what_optimising_does()).small().color(pal.text2)).wrap());
    ui.add_space(6.0);
    let this_run = d.run.as_mut().filter(|r| r.drive == details.drive);
    if let Some(run) = this_run {
        if let Some(secs) = run.job.elapsed_secs() {
            ui.horizontal(|ui| {
                let step = run.steps.current().unwrap_or_else(|| "Starting".into());
                ui::working(ui, &format!("{step} · {}", pctools_core::steps::clock((secs * 1000.0) as u64)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let stopping = run.cancel.load(Ordering::Relaxed);
                    if ui::button_enabled(ui, !stopping, icon::STOP, if stopping { "Stopping…" } else { "Stop" }).clicked() {
                        run.cancel.store(true, Ordering::Relaxed);
                    }
                });
            });
        } else if let Some(r) = run.job.done() {
            let l = match r.status {
                Status::Success => Level::Good,
                Status::Warning => Level::Caution,
                Status::Failed => Level::Bad,
                Status::Skipped => Level::Neutral,
            };
            ui::info_bar(ui, l, "", &r.detail);
        }
        ui.add_space(4.0);
        crate::steps_view::show(ui, &format!("optimise-{}", details.drive), &run.steps);
        if run.job.is_running() {
            return;
        }
        ui.add_space(6.0);
    }
    let allowed = details.can_optimise();
    let ok = allowed.is_ok() && is_admin && crate::work::free(ui.ctx());
    let clicked = ui
        .horizontal(|ui| {
            let r = ui::primary_enabled(ui, ok, icon::LIGHTNING, label);
            if allowed.is_ok() && !is_admin {
                ui::admin_badge(ui);
            }
            r.clicked()
        })
        .inner;
    if clicked {
        let details = details.clone();
        let logger = Arc::clone(logger);
        let steps = Arc::new(Steps::new());
        let cancel = Arc::new(AtomicBool::new(false));
        let (s, c) = (Arc::clone(&steps), Arc::clone(&cancel));
        logger.info(format!("Optimising {}", details.drive));
        d.run = Some(Run {
            drive: details.drive.clone(),
            job: Job::spawn(ui.ctx(), move || {
                let r = if crate::demo::enabled() {
                    crate::demo::optimise(&details, &s)
                } else {
                    pctools_win::drives::optimise(&details, Mode::Apply, true, &s, &|| c.load(Ordering::Relaxed))
                };
                logger.info(format!("optimise-drive {} {:?}: {}", details.drive, r.status, r.detail));
                logger.record(&r, &format!("Optimised {}", details.drive), None);
                r
            }),
            steps,
            cancel,
        });
    }
    match allowed {
        Err(why) => ui::caption(ui, why),
        Ok(()) if !is_admin => {}
        Ok(()) => {
            crate::work::note(ui);
            ui::caption(ui, "Windows also does this by itself once a week, when the PC is idle.");
        }
    }
}
