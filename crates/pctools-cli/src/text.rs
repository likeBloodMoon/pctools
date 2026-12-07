//! Plain-text rendering for the terminal.

use std::fmt::Write;

use pctools_core::format::{format_bytes, format_duration_secs};
use pctools_core::health::HealthReport;
use pctools_core::model::{SecurityStatus, StartupItem, SystemInfo};

use crate::StorageReport;

fn yes_no(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    }
}

pub fn health(r: &HealthReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "PC Tools {} - health report for {}", r.tool_version, r.computer_name);
    let _ = writeln!(out, "Score {}/100 ({}) - {}", r.score, r.grade.label(), r.summary);
    if r.sections_read < r.sections_total {
        let _ = writeln!(
            out,
            "Based on {} of {} checks; see \"Could not read\" below.",
            r.sections_read, r.sections_total
        );
    }
    let _ = writeln!(out);

    if !r.findings.is_empty() {
        let _ = writeln!(out, "Findings");
        for f in &r.findings {
            let _ = writeln!(out, "  [{:<8}] {:<9} {}", f.severity.label(), f.area, f.message);
            let _ = writeln!(out, "  {:12}{:9} -> {}", "", "", f.next_step);
        }
        let _ = writeln!(out);
    }

    if !r.disk_space.is_empty() {
        let _ = writeln!(out, "Drives");
        for d in &r.disk_space {
            let _ = writeln!(
                out,
                "  {:<3} {:>10} free of {:>10}  {:>5}%  {}",
                d.drive,
                format_bytes(d.free),
                format_bytes(d.size),
                d.percent_free.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
                d.pressure.label()
            );
        }
        let _ = writeln!(out);
    }

    if !r.disk_health.is_empty() {
        let _ = writeln!(out, "Disks");
        for d in &r.disk_health {
            let wear = d.wear.map(|w| format!(", {w}% worn")).unwrap_or_default();
            let _ = writeln!(
                out,
                "  {} ({} {}, {}): {}{}",
                d.friendly_name,
                d.bus_type,
                d.media_type,
                format_bytes(d.size),
                d.health_status,
                wear
            );
        }
        let _ = writeln!(out);
    }

    if let Some(events) = &r.events {
        let _ = writeln!(out, "Stability\n  {}\n", events.verdict);
    }
    for b in &r.battery {
        let _ = writeln!(out, "Battery\n  {}: {}\n", b.name, b.verdict);
    }
    let _ = writeln!(out, "Startup\n  {} program(s) start with Windows\n", r.startup_count);

    if !r.unavailable.is_empty() {
        let _ = writeln!(out, "Could not read");
        for u in &r.unavailable {
            let _ = writeln!(out, "  {}: {}", u.section, u.error);
        }
        let _ = writeln!(out);
    }
    let slowest = r
        .timings
        .first()
        .map(|t| format!(" (slowest check: {} {:.1} s)", t.section, t.ms as f64 / 1000.0))
        .unwrap_or_default();
    let _ = writeln!(out, "Took {:.1} s{slowest}", r.duration_ms as f64 / 1000.0);
    out
}

pub fn storage(r: &StorageReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Drives");
    for d in &r.drives {
        let _ = writeln!(
            out,
            "  {:<3} {:<16} {:>10} free of {:>10}  {}",
            d.drive,
            d.label,
            format_bytes(d.free),
            format_bytes(d.size),
            d.pressure.label()
        );
    }
    if let Some(u) = &r.usage {
        let _ = writeln!(
            out,
            "\n{} holds {} in {} files",
            u.root.display(),
            format_bytes(u.total_bytes),
            u.total_files
        );
        let _ = writeln!(out, "\nLargest folders");
        for e in &u.largest_folders {
            let _ = writeln!(out, "  {:>10}  {}", format_bytes(e.size), e.path.display());
        }
        let _ = writeln!(out, "\nLargest files");
        for e in &u.largest_files {
            let _ = writeln!(out, "  {:>10}  {}", format_bytes(e.size), e.path.display());
        }
        if u.skipped_folders > 0 {
            let _ = writeln!(out, "\n{} folder(s) could not be opened and were skipped.", u.skipped_folders);
        }
    }
    out
}

pub fn security(s: &SecurityStatus) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Security: {}", s.grade);
    match &s.defender {
        Some(d) => {
            let age = d
                .signature_age_days
                .map(|a| format!("{a} day(s) old"))
                .unwrap_or_else(|| "age unknown".into());
            let _ = writeln!(
                out,
                "  Defender real-time protection: {}, signatures {}",
                if d.real_time_protection { "on" } else { "off" },
                age
            );
        }
        None => {
            let _ = writeln!(out, "  Defender: not available");
        }
    }
    if !s.antivirus_products.is_empty() {
        let _ = writeln!(out, "  Antivirus registered: {}", s.antivirus_products.join(", "));
    }
    for p in &s.firewall {
        let policy = if p.from_policy { " (set by policy)" } else { "" };
        let _ = writeln!(out, "  Firewall {}: {}{}", p.name, if p.enabled { "on" } else { "off" }, policy);
    }
    match &s.bitlocker {
        Some(volumes) if volumes.is_empty() => {
            let _ = writeln!(out, "  BitLocker: no encryptable volumes");
        }
        Some(volumes) => {
            for v in volumes {
                let _ = writeln!(out, "  BitLocker {}: {}", v.mount_point, v.protection_status);
            }
        }
        None => {
            let _ = writeln!(out, "  BitLocker: unknown (needs admin, or not on this edition)");
        }
    }
    let _ = writeln!(out, "  UAC enabled: {}", yes_no(s.uac_enabled));
    let _ = writeln!(
        out,
        "  SmartScreen: {}",
        if s.smart_screen.is_empty() { "default" } else { &s.smart_screen }
    );
    let _ = writeln!(out, "  Restart pending: {}", if s.reboot_pending { "yes" } else { "no" });
    if !s.findings.is_empty() {
        let _ = writeln!(out, "\nFindings");
        for f in &s.findings {
            let _ = writeln!(out, "  - {f}");
        }
    }
    out
}

pub fn system(s: &SystemInfo) -> String {
    let mut out = String::new();
    let rows = [
        ("Computer", s.computer_name.clone()),
        ("User", s.user.clone()),
        ("Model", format!("{} {}", s.manufacturer, s.model).trim().to_string()),
        (
            "Windows",
            format!("{} {}", s.operating_system, s.display_version).trim().to_string(),
        ),
        ("Build", s.build.clone()),
        ("Architecture", s.architecture.clone()),
        ("Processor", s.processor.clone()),
        (
            "Cores",
            match (s.cores, s.logical_cores) {
                (Some(c), Some(l)) => format!("{c} cores, {l} threads"),
                _ => String::new(),
            },
        ),
        ("Memory", format_bytes(s.memory_bytes)),
        ("Firmware", format!("{}, Secure Boot {}", s.firmware, yes_no(s.secure_boot))),
        ("BIOS", s.bios_version.clone()),
        ("Uptime", s.uptime_secs.map(format_duration_secs).unwrap_or_default()),
        ("Elevated", if s.is_admin { "yes".into() } else { "no".into() }),
    ];
    for (label, value) in rows {
        let _ = writeln!(out, "{label:<13} {value}");
    }
    out
}

pub fn startup(items: &[StartupItem]) -> String {
    let mut out = String::new();
    for i in items {
        let state = if i.enabled { "on " } else { "off" };
        let _ = writeln!(out, "[{state}] {:<32} {:<18} {}", i.name, i.scope, i.command);
    }
    let enabled = items.iter().filter(|i| i.enabled).count();
    let _ = writeln!(out, "\n{enabled} of {} enabled", items.len());
    out
}
