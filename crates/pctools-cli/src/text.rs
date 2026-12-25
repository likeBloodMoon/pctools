//! Plain-text rendering for the terminal.

use std::fmt::Write;

use pctools_core::format::{count, format_bytes, format_duration_secs};
use pctools_core::health::HealthReport;
use pctools_core::model::{SecurityStatus, StartupItem, SystemInfo};

use pctools_core::action::{Mode, Status};

use crate::{ActionInfo, CleanRun, StorageReport};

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
    let _ = writeln!(
        out,
        "Startup\n  {} with Windows\n",
        if r.startup_count == 1 {
            "1 program starts".to_string()
        } else {
            format!("{} programs start", r.startup_count)
        }
    );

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
        if let Some((_, f)) = r.forecasts.iter().find(|(drive, _)| drive == &d.drive) {
            let _ = writeln!(out, "      {}", pctools_core::diskhistory::describe_space(f));
        }
    }
    if let Some(u) = &r.usage {
        let _ = writeln!(
            out,
            "\n{} holds {} in {} files ({} in {:.1} s)",
            u.root.display(),
            format_bytes(u.total_bytes),
            u.total_files,
            match u.source {
                pctools_core::usage::Source::FileTable => "read from the drive's file table",
                pctools_core::usage::Source::FolderWalk => "walked folder by folder",
            },
            u.duration_ms as f64 / 1000.0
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
            let _ = writeln!(
                out,
                "\n{} could not be opened and {} skipped.",
                pctools_core::format::count(u.skipped_folders, "folder"),
                if u.skipped_folders == 1 { "was" } else { "were" }
            );
        }
        if let Some(g) = &u.growth {
            let _ = writeln!(out, "\n{}", g.headline());
            for c in &g.folders {
                let _ = writeln!(out, "  {:>10}  {}", pctools_core::growth::signed(c.change), c.path.display());
            }
        }
    }
    out
}

pub fn duplicates(d: &pctools_core::duplicates::Duplicates) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Identical files under {} ({} and larger)",
        d.root.display(),
        format_bytes(d.minimum_size)
    );
    if d.root_left_out {
        let _ = writeln!(
            out,
            "{} is left out because {}; --include-system looks there too.",
            d.root.display(),
            d.left_out.first().map_or("", |f| pctools_core::duplicates::why_left_out(f))
        );
        return out;
    } else if d.files == 0 {
        let _ = writeln!(out, "No files of {} or larger here.", format_bytes(d.minimum_size));
    } else if d.group_count == 0 {
        let _ = writeln!(out, "No identical files among the {} looked at.", count(d.files, "file"));
    } else {
        let _ = writeln!(
            out,
            "{}{} could be freed by keeping one of each: {} in {}.",
            if d.estimated { "Up to " } else { "" },
            format_bytes(d.wasted),
            count(d.copies, "file"),
            count(d.group_count, "group")
        );
    }
    for g in &d.groups {
        let _ = writeln!(
            out,
            "\n{:>10}  {} copies of {}",
            format_bytes(g.wasted),
            g.files.len(),
            format_bytes(g.size)
        );
        for m in &g.files {
            match m.on_disk.filter(|&n| n < g.size) {
                Some(n) => {
                    let _ = writeln!(out, "    {}  (takes {} on disk)", m.names[0].display(), format_bytes(n));
                }
                None => {
                    let _ = writeln!(out, "    {}", m.names[0].display());
                }
            }
            for other in &m.names[1..] {
                let _ = writeln!(out, "      the same file (a hard link): {}", other.display());
            }
            for other in &m.elsewhere {
                let _ = writeln!(out, "      also named outside what was searched: {}", other.display());
            }
            let unknown = m.links.saturating_sub((m.names.len() + m.elsewhere.len()) as u64);
            if unknown > 0 {
                let _ = writeln!(out, "      and {} this search didn't find", count(unknown, "other name"));
            }
            if m.links > m.names.len() as u64 {
                let _ = writeln!(out, "      so removing it here frees nothing");
            }
        }
    }
    let hidden = d.group_count.saturating_sub(d.groups.len() as u64);
    if hidden > 0 {
        let _ = writeln!(out, "\n{} more; --top shows them.", count(hidden, "group"));
    }
    let _ = writeln!(
        out,
        "\nLooked at {} in {:.1} s.",
        count(d.files, "file"),
        d.duration_ms as f64 / 1000.0
    );
    if d.cancelled {
        let _ = writeln!(out, "Stopped early: only part of the folder was compared.");
    }
    let reasons = d.skipped.reasons();
    if !reasons.is_empty() {
        let _ = writeln!(out, "\nSkipped");
        for r in reasons {
            let _ = writeln!(out, "  {r}");
        }
    }
    if !d.left_out.is_empty() {
        for (why, folders) in pctools_core::duplicates::left_out_by_reason(&d.left_out) {
            let _ = writeln!(out, "\nLeft out, because {why} (--include-system looks there too)");
            for p in folders {
                let _ = writeln!(out, "  {}", p.display());
            }
        }
    }
    out
}

pub fn windows_space(s: &pctools_core::winspace::WindowsSpace) -> String {
    use pctools_core::winspace::{Advice, Previous};
    let mut out = format!(
        "Windows itself uses {} on the system drive; safe cleanups would free {}.\n\n",
        format_bytes(s.total()),
        format_bytes(s.cleanable())
    );
    for i in &s.items {
        let size = i.bytes.map_or_else(|| "?".to_string(), format_bytes);
        let (verdict, how) = match i.kind.advice() {
            // Windows.old's note says why.
            _ if i.previous == Some(Previous::None) => ("none", String::new()),
            _ if matches!(i.previous, Some(Previous::TooYoung { .. })) => ("not yet", String::new()),
            Advice::Clean(id) => ("safe to clean", format!("pctools-cli clean {id}")),
            Advice::Choice(how) => ("your choice", how.to_string()),
            Advice::LeaveAlone(why) => ("leave alone", why.to_string()),
        };
        let _ = writeln!(out, "{size:>10}  {}  ({verdict})", i.kind.title());
        if !how.is_empty() {
            let _ = writeln!(out, "            {how}");
        }
        if let Some(note) = &i.note {
            let _ = writeln!(out, "            {note}");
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
                .map(|a| {
                    if a == 0 {
                        "updated today".to_string()
                    } else {
                        format!("{} old", pctools_core::format::count(a as u64, "day"))
                    }
                })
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

pub fn comparison(c: &pctools_core::technician::Comparison) -> String {
    use pctools_core::format::{count, date_time, format_bytes};
    use pctools_core::health::Severity;
    if c.pcs.is_empty() {
        return "No PC Tools reports there. Save one with 'pctools-cli technician collect'.\n".into();
    }
    let mut out = format!(
        "{:<18} {:>5} {:>5} {:>9} {:>9}  {:<26} {}\n",
        "PC", "Score", "First", "Critical", "Warnings", "Fullest drive", "Checked"
    );
    for p in &c.pcs {
        let v = p.latest();
        let first = if p.visits.len() > 1 {
            p.first().score.to_string()
        } else {
            "-".into()
        };
        let drive = match &v.fullest {
            Some((d, free, size)) => format!("{d} {} of {}", format_bytes(*free), format_bytes(*size)),
            None => "not read".into(),
        };
        out.push_str(&format!(
            "{:<18} {:>5} {first:>5} {:>9} {:>9}  {drive:<26} {}\n",
            p.computer,
            v.score,
            v.count(Severity::Critical),
            v.count(Severity::Warning),
            date_time(&v.generated)
        ));
    }
    if !c.skipped.is_empty() {
        out.push_str(&format!("\n{} left out:\n", count(c.skipped.len() as u64, "file")));
        for (f, why) in &c.skipped {
            out.push_str(&format!("  {}: {why}\n", f.file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    out
}

pub fn tweak_list(rows: &[crate::TweakRow]) -> String {
    let mut out = String::new();
    let mut category = None;
    for r in rows {
        if category != Some(r.category) {
            let _ = writeln!(out, "\n{}", r.category);
            category = Some(r.category);
        }
        // The window's words: "[on] Turn off Fast Startup" reads both ways.
        let state = match r.state.as_str() {
            "on" => "Applied",
            "off" => "Not applied",
            "partly" => "Partly applied",
            _ => "Unknown",
        };
        let _ = writeln!(
            out,
            "  {state:<14} {:<24} {}{}",
            r.id,
            r.title,
            if r.needs_admin { " (admin)" } else { "" }
        );
    }
    let _ = writeln!(
        out,
        "\nApply with 'pctools-cli tweaks on <id>', revert with 'tweaks off <id>'; add --preview first to see every value."
    );
    out
}

pub fn service_list(rows: &[crate::ServiceRow]) -> String {
    let mut out = String::new();
    for r in rows {
        let _ = writeln!(out, "{:<18} {:<26} {}", r.id, r.now, r.title);
        let _ = writeln!(out, "{:<18} without it: {}", "", r.cost);
    }
    out
}

pub fn action_list(actions: &[ActionInfo]) -> String {
    let mut out = String::new();
    for a in actions {
        let mut tags = Vec::new();
        if a.needs_admin {
            tags.push("admin".to_string());
        }
        if a.by_name_only {
            tags.push("by name only".to_string());
        }
        if !a.in_profiles.is_empty() {
            tags.push(format!("in {}", a.in_profiles.join(", ")));
        }
        let tags = if tags.is_empty() {
            String::new()
        } else {
            format!("  [{}]", tags.join("; "))
        };
        let _ = writeln!(out, "{:<22} {}{tags}", a.id, a.title);
        let _ = writeln!(out, "{:<22} {}\n", "", a.description);
    }
    out
}

fn status_label(status: Status) -> &'static str {
    match status {
        Status::Success => "ok",
        Status::Warning => "warning",
        Status::Failed => "FAILED",
        Status::Skipped => "skipped",
    }
}

pub fn clean(run: &CleanRun) -> String {
    let mut out = String::new();
    let preview = run.mode == Mode::Preview;
    let _ = writeln!(out, "{}", if preview { "Preview: nothing has been changed." } else { "Done." });
    if !run.elevated {
        let _ = writeln!(out, "Not running as administrator: system-wide changes are skipped.");
    }
    let _ = writeln!(out);
    for r in &run.results {
        let _ = writeln!(out, "[{:<7}] {:<22} {}", status_label(r.status), r.action, r.detail);
        if preview {
            for c in r
                .changes
                .iter()
                .filter(|c| c.bytes.unwrap_or(0) > 0 || !c.what.starts_with("delete 0"))
            {
                let size = c.bytes.map(format_bytes).unwrap_or_default();
                let _ = writeln!(out, "            {:>10}  {}  ({})", size, c.target, c.what);
            }
        }
        if r.restart_required {
            let _ = writeln!(out, "            restart Windows to finish this");
        }
    }
    if run.results.iter().any(|r| r.changes.iter().any(|c| c.bytes.is_some())) {
        let _ = writeln!(
            out,
            "\n{} {}",
            if preview { "Would free" } else { "Freed" },
            format_bytes(run.total_bytes)
        );
    }
    out
}

fn ms(v: Option<f64>) -> String {
    v.map(|v| format!("{v:.0} ms")).unwrap_or_else(|| "-".into())
}

pub fn diagnosis(d: &pctools_core::net::Diagnosis) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}\n{}", d.verdict.title, d.verdict.advice);
    for n in &d.verdict.notes {
        let _ = writeln!(out, "  note: {n}");
    }
    let _ = writeln!(out);
    for c in &d.checks {
        let _ = writeln!(out, "  [{}] {:<22} {}", if c.ok { "ok" } else { "!!" }, c.label, c.detail);
    }
    let _ = writeln!(out, "\nChecked in {:.1} s.", d.duration_ms as f64 / 1000.0);
    out
}

pub fn speed(r: &pctools_core::net::speed::SpeedResult) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Download        {:.1} Mbit/s", r.download_mbps);
    let _ = writeln!(out, "Upload          {:.1} Mbit/s", r.upload_mbps);
    let _ = writeln!(out, "Ping (idle)     {}", ms(r.idle_ms));
    let _ = writeln!(
        out,
        "Ping (loaded)   {} down, {} up",
        ms(r.download_loaded_ms),
        ms(r.upload_loaded_ms)
    );
    if let Some(g) = r.grade {
        let _ = writeln!(
            out,
            "Lag under load  {} (+{:.0} ms)\n\n{}",
            g.label(),
            r.added_ms.unwrap_or(0.0),
            g.advice()
        );
    }
    for n in &r.notes {
        let _ = writeln!(out, "note: {n}");
    }
    let _ = writeln!(out, "\nUsed {}.", format_bytes(r.bytes_used));
    out
}

pub fn dns(rows: &[pctools_core::net::dns::BenchRow]) -> String {
    let mut out = String::from("Server                        Lookup   Cached   Failed   Typos\n");
    for r in rows {
        let name = format!("{}{} ({})", r.name, if r.yours { " *" } else { "" }, r.server);
        let typos = match r.hijacks_typos {
            Some(true) => "sent to an ad page",
            Some(false) => "not found",
            None => "-",
        };
        let _ = writeln!(
            out,
            "{name:<29} {:>7}  {:>7}  {:>3}/{:<3}  {typos}",
            ms(r.median_ms),
            ms(r.cached_ms),
            r.failures,
            r.queries
        );
    }
    out
}

pub fn trace(hops: &[pctools_core::net::Hop]) -> String {
    let mut out = String::new();
    for h in hops {
        let addr = h.address.map(|a| a.to_string()).unwrap_or_else(|| "*".into());
        let _ = writeln!(
            out,
            "{:>3}  {:<16} {:>7}  {}",
            h.ttl,
            addr,
            ms(h.rtt_ms),
            h.name.as_deref().unwrap_or("")
        );
    }
    out
}

pub fn wifi(s: &pctools_core::net::wifi::WifiStatus, a: &pctools_core::net::wifi::WifiAdvice) -> String {
    let mut out = String::new();
    match &s.connection {
        Some(c) => {
            let _ = writeln!(
                out,
                "{}: {} dBm ({}), {}",
                c.ssid,
                c.rssi_dbm,
                a.signal.map(|g| g.label()).unwrap_or("?"),
                c.standard
            );
            let band = c.band.map(|b| b.label()).unwrap_or("?");
            let _ = writeln!(
                out,
                "Band {band}, channel {}, {} / {} Mbit/s, {}",
                c.channel.map(|c| c.to_string()).unwrap_or("?".into()),
                c.rx_mbps,
                c.tx_mbps,
                c.security
            );
        }
        None => {
            let _ = writeln!(out, "Not connected.");
        }
    }
    let _ = writeln!(out, "{} heard.", count(s.networks.len() as u64, "network"));
    for t in &a.tips {
        let _ = writeln!(out, "- {t}");
    }
    out
}

pub fn restore_points(points: &[pctools_core::model::RestorePoint]) -> String {
    if points.is_empty() {
        return "No restore points.\n".into();
    }
    let mut out = String::new();
    for p in points {
        let when = p.created.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
        let _ = writeln!(out, "{:>5}  {:<16}  {}", p.sequence, when, p.description);
    }
    out
}

pub fn profiles(rows: &[crate::ProfileRow]) -> String {
    let mut out = String::new();
    for r in rows {
        let kind = if r.built_in { "" } else { "  (yours)" };
        let _ = writeln!(out, "{}{kind}\n    {}", r.name, r.actions.join(", "));
    }
    out
}

pub fn schedules(tasks: &[pctools_core::profiles::ScheduledTask]) -> String {
    if tasks.is_empty() {
        return "Nothing is scheduled. Add one with: pctools-cli schedule add Quick --every weekly --day sun --at 10:00\n".into();
    }
    let mut out = String::new();
    for t in tasks {
        let _ = writeln!(
            out,
            "{}\n    next run: {}\n    last run: {} {}",
            t.profile,
            t.next_run,
            t.last_run,
            t.last_outcome()
        );
    }
    out
}

pub fn updates(s: &pctools_core::software::updates::UpdateStatus) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}", s.summary());
    if let Some(t) = s.last_installed {
        let _ = writeln!(out, "Last installed: {}", t.format("%Y-%m-%d %H:%M"));
    }
    if let Some(p) = &s.paused_until {
        let _ = writeln!(out, "Paused in Settings until {p}.");
    }
    for u in &s.pending {
        let mut tags = Vec::new();
        if u.optional {
            tags.push("optional".to_string());
        }
        if !u.severity.is_empty() {
            tags.push(u.severity.clone());
        }
        if u.may_restart {
            tags.push("may restart".into());
        }
        if u.downloaded {
            tags.push("downloaded".into());
        }
        let _ = writeln!(
            out,
            "\n{}\n    {}  {}  {}",
            u.title,
            u.kb.join(" "),
            format_bytes(u.size),
            tags.join(", ")
        );
    }
    if s.pending.iter().any(|u| !u.kb.is_empty()) {
        let _ = writeln!(out, "\nFor one in full: pctools-cli updates show <KB>");
    }
    out
}

/// One waiting update and its lines in Windows Update's history.
#[derive(serde::Serialize)]
pub struct UpdateDetails {
    pub update: pctools_core::software::updates::WinUpdate,
    pub history: Vec<pctools_core::software::updates::HistoryEntry>,
}

pub fn update_details(d: &UpdateDetails) -> String {
    let u = &d.update;
    let mut out = String::new();
    let _ = writeln!(out, "{}", u.title);
    for (kb, url) in u.articles() {
        let _ = writeln!(out, "  {kb}: {url}");
    }
    if let Some(url) = &u.support_url {
        let _ = writeln!(out, "  Support: {url}");
    }
    if let Some(day) = u.released {
        let _ = writeln!(out, "  Published: {}", day.format("%Y-%m-%d"));
    }
    if !u.categories.is_empty() {
        let _ = writeln!(out, "  Kind: {}", u.categories.join(", "));
    }
    let download = if u.downloaded {
        "already on this PC".to_string()
    } else if u.size > 0 {
        format!("up to {}", format_bytes(u.size))
    } else {
        "size not known".to_string()
    };
    let _ = writeln!(out, "  Download: {download}");
    let _ = writeln!(out, "  Restart: {}", if u.may_restart { "may be needed" } else { "not needed" });
    if !u.description.is_empty() {
        let _ = writeln!(out, "\n{}", u.description);
    }
    let refs: Vec<_> = d.history.iter().collect();
    match pctools_core::software::updates::history_summary(&refs) {
        None => {
            let _ = writeln!(out, "\nOn this PC: never tried before.");
        }
        Some(summary) => {
            let _ = writeln!(out, "\nOn this PC: {summary}");
            for e in &d.history {
                let when = e.date.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_else(|| "?".into());
                let _ = writeln!(out, "  {when}  {:<22} by {}", e.outcome(), e.by_label());
                if let Some(err) = e.error() {
                    let _ = writeln!(out, "      {err}");
                }
            }
        }
    }
    out
}

pub fn app_updates(list: &[pctools_core::software::winget::AppUpgrade]) -> String {
    if list.is_empty() {
        return "Every app winget knows is up to date.\n".into();
    }
    let mut out = String::new();
    for a in list {
        let _ = writeln!(out, "{:<40} {:<38} {} -> {}", a.name, a.id, a.version, a.available);
    }
    out
}

pub fn classic(list: &[pctools_core::classic::Entry]) -> String {
    use pctools_core::classic::{Group, How};
    let mut out = String::new();
    for group in Group::ALL {
        let _ = writeln!(out, "{}", group.title());
        for e in list.iter().filter(|e| e.group == group) {
            let undo = if e.can_undo { ", can be undone" } else { "" };
            let _ = writeln!(out, "  {:<16} {} ({}{undo})", e.id, e.title, e.state.label());
            let more = match e.item().how {
                How::Gone(instead) => Some(instead),
                _ => e.state.why(),
            };
            if let Some(more) = more {
                let _ = writeln!(out, "  {:<16} {more}", "");
            }
        }
    }
    out
}

pub fn removable_apps(list: &[pctools_core::software::apps::InstalledApp]) -> String {
    if list.is_empty() {
        return "None of the removable built-in apps is installed for you.\n".into();
    }
    let mut out = String::new();
    for a in list {
        let _ = writeln!(out, "{:<16} {}\n                 {}", a.id, a.title, a.what);
    }
    out
}

pub fn programs(list: &[pctools_core::uninstall::Program]) -> String {
    use pctools_core::uninstall::Source;
    if list.is_empty() {
        return "No installed program matches.\n".into();
    }
    let mut out = String::new();
    for p in list {
        let size = p.estimated_size_kib.map(|k| format_bytes(u64::from(k) * 1024)).unwrap_or_default();
        let note = match &p.source {
            _ if p.broken => "  already gone, only listed",
            Source::User { current: false, .. } => "  another account's",
            Source::Store => "  Store",
            _ => "",
        };
        let _ = writeln!(
            out,
            "{:<48} {:<20} {:>10}{note}",
            p.name,
            p.version.as_deref().unwrap_or_default(),
            size
        );
    }
    out
}

pub fn uninstalled(rows: &[crate::UninstallRow]) -> String {
    let mut out = String::new();
    for r in rows {
        let _ = writeln!(out, "{}", r.result.detail);
        for l in &r.leftovers {
            let bytes = if l.bytes > 0 {
                format!(", {}", format_bytes(l.bytes))
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "  {:<8} {}\n           {}{bytes}",
                format!("{:?}", l.evidence),
                l.path,
                l.reason
            );
        }
        if let Some(c) = &r.cleared {
            let _ = writeln!(out, "{}", c.detail);
        }
    }
    out
}

pub fn quarantine(rows: &[crate::QuarantineRow]) -> String {
    if rows.is_empty() {
        return "Nothing is in quarantine.\n".into();
    }
    let mut out = String::new();
    for r in rows {
        let more = match r.waiting_for_admin {
            0 => String::new(),
            n => format!(", {n} more need administrator rights"),
        };
        let items = pctools_core::format::count(r.items as u64, "item");
        let _ = writeln!(out, "{:<20} {} ({items}, {}{more})", r.id, r.app, format_bytes(r.bytes));
    }
    out
}

pub fn removed_apps(r: &pctools_core::software::apps::RemovedApps) -> String {
    if r.0.is_empty() {
        return "PC Tools has not removed any apps.\n".into();
    }
    let mut out = String::new();
    for (id, a) in &r.0 {
        let _ = writeln!(
            out,
            "{id:<16} {} (removed {})\n                 {}",
            a.title,
            a.removed,
            pctools_core::software::apps::store_link(&a.family)
        );
    }
    out
}

pub fn history(entries: &[pctools_core::journal::Entry]) -> String {
    if entries.is_empty() {
        return "PC Tools hasn't changed anything on this PC yet.\n".into();
    }
    let mut out = String::new();
    for e in entries {
        let what = match (&e.undo, e.undoes) {
            (_, Some(n)) => format!("undid #{n}"),
            (Some(u), None) => format!("undo: {}", u.describe()),
            (None, None) => "permanent".into(),
        };
        let _ = writeln!(
            out,
            "#{:<4} {}  {}\n      {}",
            e.seq,
            e.time.format("%Y-%m-%d %H:%M"),
            pctools_core::journal::shown_title(&e.title),
            what
        );
    }
    out
}

pub fn snapshots(rows: &[crate::SnapshotRow]) -> String {
    if rows.is_empty() {
        return "No snapshots yet. Take one with: pctools-cli snapshot\n".into();
    }
    rows.iter()
        .map(|r| format!("{:>3}  {}  {} items\n", r.number, r.taken, r.items))
        .collect()
}

pub fn snapshot_diff(
    old: Option<&pctools_core::snapshot::Snapshot>,
    new: &pctools_core::snapshot::Snapshot,
    changes: &[pctools_core::snapshot::Diff],
) -> String {
    use pctools_core::snapshot::Change;
    let Some(old) = old else {
        return format!(
            "First snapshot saved ({} items). Run this again later to see what changed.\n",
            new.items.len()
        );
    };
    let mut out = format!(
        "Changes from {} to {}:\n",
        old.taken.format("%Y-%m-%d %H:%M"),
        new.taken.format("%Y-%m-%d %H:%M")
    );
    if changes.is_empty() {
        out.push_str("  nothing\n");
    }
    let mut kind = None;
    for d in changes {
        if kind != Some(d.kind) {
            let _ = writeln!(out, "\n{}", d.kind.label());
            kind = Some(d.kind);
        }
        let _ = match &d.change {
            Change::Added { value } => writeln!(out, "  + {}  {value}", d.key),
            Change::Removed { value } => writeln!(out, "  - {}  {value}", d.key),
            Change::Changed { from, to } => {
                let (from, to) = pctools_core::snapshot::differing(from, to);
                writeln!(out, "  ~ {}\n      from {from}\n      to   {to}", d.key)
            }
        };
    }
    for k in &new.unread {
        let _ = writeln!(out, "\n{} could not be read this time and was left out.", k.label());
    }
    out
}

pub fn crashes(r: &pctools_core::crashes::CrashReport) -> String {
    use pctools_core::crashes::{Kind, bugcheck, worst_apps};
    let mut out = String::new();
    let system: Vec<_> = r
        .crashes
        .iter()
        .filter(|c| !matches!(c.kind, Kind::AppCrash | Kind::AppHang))
        .collect();
    let _ = writeln!(
        out,
        "Last {} days: {}.",
        r.days,
        if system.is_empty() {
            "no blue screens, sudden restarts or hardware errors".to_string()
        } else {
            pctools_core::format::count(system.len() as u64, "system event")
        }
    );
    if let Some(s) = r.stability {
        let _ = writeln!(out, "Windows' stability index: {s:.1} of 10.");
    }
    if !r.leads.is_empty() {
        out.push_str("\nWhat it points at\n");
        for l in &r.leads {
            let _ = writeln!(out, "  [{:?}] {}\n      {}", l.confidence, l.title, l.detail);
        }
    }
    if !system.is_empty() {
        out.push_str("\nTimeline\n");
        for c in system.iter().take(30) {
            let when = c.time.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
            let code = c.code.map(|code| format!(" {:#x} {}", code, bugcheck(code).0)).unwrap_or_default();
            let module = c.module.as_ref().map(|m| format!(", points at {m}")).unwrap_or_default();
            let subject = if c.subject.is_empty() {
                String::new()
            } else {
                format!(" ({})", c.subject)
            };
            let _ = writeln!(out, "  {when}  {}{code}{subject}{module}", c.kind.label());
        }
    }
    let apps = worst_apps(&r.crashes);
    if !apps.is_empty() {
        out.push_str("\nApps that crashed or hung\n");
        for (app, crashes, hangs, module) in apps.iter().take(10) {
            let m = module.as_ref().map(|m| format!(", usually in {m}")).unwrap_or_default();
            let _ = writeln!(out, "  {app}: {crashes} crashed, {hangs} hung{m}");
        }
    }
    for n in &r.notes {
        let _ = writeln!(out, "\nNote: {n}");
    }
    out
}

pub fn steps(steps: &[pctools_core::guide::Step]) -> String {
    use pctools_core::sleep::Severity;
    let mut out = String::new();
    for s in steps {
        let mark = match s.severity {
            Severity::Good => "ok  ",
            Severity::Info => "info",
            Severity::Caution => "warn",
            Severity::Bad => "bad ",
        };
        let sure = match s.confidence {
            Some(pctools_core::crashes::Confidence::High) => "likely: ",
            Some(pctools_core::crashes::Confidence::Medium) => "possible: ",
            Some(pctools_core::crashes::Confidence::Low) => "a lead: ",
            None => "",
        };
        let _ = writeln!(out, "[{mark}] {sure}{}\n       {}", s.title, s.detail);
        match s.go {
            // The window's tab is the CLI's own command.
            Some(pctools_core::guide::Go::Stutter) => {
                let _ = writeln!(out, "       -> pctools-cli latency");
            }
            Some(pctools_core::guide::Go::Classic) => {
                let _ = writeln!(out, "       -> pctools-cli classic list");
            }
            Some(go) => {
                let _ = writeln!(
                    out,
                    "       -> {}",
                    go.label().trim_start_matches("Open ").trim_start_matches("See ")
                );
            }
            None => {}
        }
    }
    out
}

pub fn sleep(r: &pctools_core::sleep::SleepReport) -> String {
    use pctools_core::sleep::{Severity, WakeKind};
    let mut out = String::new();
    for f in r.findings() {
        let mark = match f.severity {
            Severity::Good => "ok  ",
            Severity::Info => "info",
            Severity::Caution => "warn",
            Severity::Bad => "bad ",
        };
        let _ = writeln!(out, "[{mark}] {}\n       {}", f.title, f.detail);
    }
    if !r.wakes.is_empty() {
        let _ = writeln!(out, "\nWake-ups, newest first:");
        for w in r.wakes.iter().take(20) {
            let when = w.woke.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
            let who = match w.kind {
                WakeKind::Button => "power button or lid".to_string(),
                WakeKind::Timer => format!("timer: {}", w.timer.as_deref().unwrap_or(&w.source)),
                WakeKind::Device => format!("device: {}", w.source),
                WakeKind::Unknown => format!("unknown ({})", w.source),
            };
            let _ = writeln!(out, "  {when}  {who}");
        }
    }
    if !r.wake_devices.is_empty() {
        let _ = writeln!(out, "\nAllowed to wake the PC: {}", r.wake_devices.join(", "));
    }
    for n in &r.notes {
        let _ = writeln!(out, "\n{n}");
    }
    if out.is_empty() {
        out.push_str("Nothing recorded about sleep yet.\n");
    }
    out
}

pub fn latency(r: &pctools_core::latency::LatencyReport) -> String {
    use pctools_core::sleep::Severity;
    let mut out = format!("{}\n\n", r.verdict());
    for f in r.findings() {
        let mark = match f.severity {
            Severity::Good => "ok  ",
            Severity::Info => "info",
            Severity::Caution => "warn",
            Severity::Bad => "bad ",
        };
        let _ = writeln!(out, "[{mark}] {}\n       {}", f.title, f.detail);
    }
    out.push('\n');
    for (label, value) in r.facts() {
        let _ = writeln!(out, "{label:<26}{value}");
    }
    for n in &r.notes {
        let _ = writeln!(out, "\nNote: {n}");
    }
    out
}

pub fn boot(r: &pctools_core::boot::BootReport) -> String {
    use pctools_core::boot::{top_slow, verdict};
    let mut out = format!("{}\n", verdict(r));
    if !r.boots.is_empty() {
        out.push_str("\nStarts (to desktop + until usable = total)\n");
        for b in &r.boots {
            let when = b.time.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
            let slow = if b.degraded { "  slower than usual" } else { "" };
            let _ = writeln!(
                out,
                "  {when}  {:>5.1} s + {:>5.1} s = {:>5.1} s{slow}",
                b.main_path_ms as f64 / 1000.0,
                b.post_boot_ms as f64 / 1000.0,
                b.total_ms as f64 / 1000.0
            );
        }
    }
    let top = top_slow(r);
    if !top.is_empty() {
        out.push_str("\nWhat slowed starts down\n");
        for (kind, name, times, extra) in top.iter().take(10) {
            let _ = writeln!(
                out,
                "  {:<8} {name}: {times}x, up to {:.1} s extra",
                kind.label(),
                *extra as f64 / 1000.0
            );
        }
    }
    for n in &r.notes {
        let _ = writeln!(out, "\nNote: {n}");
    }
    out
}

pub fn pc_checks(c: &pctools_core::checks::PcChecks) -> String {
    use pctools_core::checks::{defender, devices};
    let mut out = String::new();
    let mut line = |label: &str, value: String| {
        let _ = writeln!(out, "{label:<22} {value}");
    };
    let err = |e: &String| format!("couldn't check: {e}");
    line(
        "Windows",
        match &c.support {
            Ok(s) => format!("{}. {}", s.name(), s.sentence()),
            Err(e) => err(e),
        },
    );
    line(
        "Secure Boot",
        match &c.secure_boot {
            Ok(b) => b.sentence(),
            Err(e) => err(e),
        },
    );
    line(
        "Firmware",
        match &c.firmware {
            Ok(f) => {
                let page = f.support_page.map(|p| format!(" {p}")).unwrap_or_default();
                format!("{}{page}", f.sentence())
            }
            Err(e) => err(e),
        },
    );
    line(
        "Activation",
        match &c.activation {
            Ok(a) => format!("{}. {}.", a.status_label(), a.channel()),
            Err(e) => err(e),
        },
    );
    line(
        "Memory",
        match &c.memory {
            Ok(m) => m.sentence(),
            Err(e) => err(e),
        },
    );
    if let Some(w) = &c.win11 {
        line(
            "Windows 11",
            match w {
                Ok(w) => w.sentence(),
                Err(e) => err(e),
            },
        );
    }
    match &c.backup {
        Ok(b) => {
            for (part, _, text) in b.lines() {
                line(part, text);
            }
        }
        Err(e) => line("Backups", err(e)),
    }
    match &c.devices {
        Ok(list) if list.is_empty() => line("Devices", "every device is working.".into()),
        Ok(list) => {
            line("Devices", format!("{} listed in Device Manager:", list.len()));
            for d in list {
                let _ = writeln!(
                    out,
                    "  Code {:<3} {} ({})\n           {}",
                    d.code,
                    d.name,
                    d.class,
                    devices::explain(d.code)
                );
            }
        }
        Err(e) => line("Devices", err(e)),
    }
    match &c.exclusions {
        Ok(e) if e.is_empty() => {
            let _ = writeln!(out, "{:<22} none.", "Defender exclusions");
        }
        Ok(e) => {
            let _ = writeln!(out, "{:<22} {}:", "Defender exclusions", e.count());
            let risky = defender::risky(e);
            for item in e.paths.iter().chain(&e.extensions).chain(&e.processes) {
                match risky.iter().find(|r| &r.item == item) {
                    Some(r) => {
                        let _ = writeln!(out, "  {item}  <- {}", r.why);
                    }
                    None => {
                        let _ = writeln!(out, "  {item}");
                    }
                }
            }
        }
        Err(e) => {
            let _ = writeln!(out, "{:<22} couldn't check: {e}", "Defender exclusions");
        }
    }
    out
}

pub fn privacy(o: &pctools_core::privacy::Overview) -> String {
    use pctools_core::format::date_time;
    use pctools_core::privacy::Sensor;
    let mut out = String::new();
    for n in &o.unread {
        let _ = writeln!(out, "{n}");
    }
    for sensor in Sensor::ALL {
        let _ = writeln!(out, "{}", sensor.label());
        let mut any = false;
        for u in o.uses.iter().filter(|u| u.sensor == sensor) {
            any = true;
            let now = if u.stopped.is_none() { "  <- in use now" } else { "" };
            let _ = writeln!(out, "  {:<40} {}{now}", u.app, date_time(&u.started));
        }
        if !any {
            let _ = writeln!(out, "  no use on record");
        }
    }
    let _ = writeln!(out, "\nBrowser extensions: {}", o.extensions.len());
    for e in &o.extensions {
        let state = match e.enabled {
            Some(false) => ", off",
            Some(true) => "",
            None => ", state not read",
        };
        let origin = e.origin.map(|o| format!("  <- {}", o.label())).unwrap_or_default();
        let _ = writeln!(out, "\n{} {} ({}, {}{state}){origin}", e.name, e.version, e.browser, e.profile);
        for p in &e.powers {
            let _ = writeln!(out, "  can {}", p.label());
        }
    }
    out
}

pub fn autostart(a: &pctools_core::autostart::Audit) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{} start by themselves; {} worth a look.", a.entries.len(), a.flagged());
    if let Some(t) = a.compared_with {
        let _ = writeln!(out, "\"new\" means not in the snapshot of {}.", t.format("%Y-%m-%d %H:%M"));
    }
    for e in &a.entries {
        let flags: Vec<_> = e.flags.iter().map(|f| f.label()).collect();
        let _ = writeln!(
            out,
            "\n{} [{}] {}",
            e.name,
            e.kind.label(),
            if flags.is_empty() {
                String::new()
            } else {
                format!("<- {}", flags.join(", "))
            }
        );
        let _ = writeln!(out, "  {}", e.signature.label());
        for n in &e.notes {
            let _ = writeln!(out, "  {n}");
        }
        let _ = writeln!(out, "  {}", e.command);
    }
    out
}

pub fn receipts(r: &pctools_core::receipts::Receipts) -> String {
    use pctools_core::receipts::Verdict;
    if r.0.is_empty() {
        return "Nothing measured yet.\n".into();
    }
    let mut out = String::new();
    for x in r.0.iter().rev() {
        let (word, text) = match x.verdict() {
            Verdict::Helped(t) => ("helped", t),
            Verdict::NoChange(t) => ("no change", t),
            Verdict::Worse(t) => ("worse", t),
            Verdict::Waiting(t) => ("waiting", t),
        };
        let _ = writeln!(
            out,
            "{}  {:<10} {}\n            {text}",
            x.when.format("%Y-%m-%d %H:%M"),
            word,
            x.what
        );
    }
    out
}

pub fn drivers(list: &[pctools_core::drivers::Driver]) -> String {
    let mut out = String::new();
    let third = list.iter().filter(|d| d.third_party()).count();
    let _ = writeln!(
        out,
        "{} drivers, {third} from outside Windows (those can be backed up).",
        list.len()
    );
    for d in list {
        let age = d.age_years().map(|y| format!("{y} y")).unwrap_or_else(|| "?".into());
        let _ = writeln!(
            out,
            "  {:<44} {:<12} {:<18} {:>5}  {}{}",
            d.device,
            d.class,
            d.version,
            age,
            d.signer,
            if d.third_party() { format!("  ({})", d.inf) } else { String::new() }
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pctools_core::net::wifi::{WifiNetwork, WifiStatus, advise};

    #[test]
    fn wifi_counts_networks_in_words() {
        let heard = |n: usize| {
            let s = WifiStatus {
                networks: (0..n)
                    .map(|i| WifiNetwork::new(format!("net{i}"), format!("00:00:00:00:00:0{i}"), -60, 2437, true))
                    .collect(),
                ..Default::default()
            };
            wifi(&s, &advise(&s))
        };
        assert!(heard(1).contains("1 network heard."), "{}", heard(1));
        assert!(heard(2).contains("2 networks heard."), "{}", heard(2));
        assert!(heard(0).contains("0 networks heard."), "{}", heard(0));
    }

    #[test]
    fn tweaks_say_applied_or_not() {
        let row = |state: &str| crate::TweakRow {
            id: "fast-startup",
            title: "Turn off Fast Startup",
            category: "Power",
            state: state.into(),
            needs_admin: true,
        };
        let out = tweak_list(&[row("on"), row("off"), row("partly"), row("?")]);
        assert!(
            out.contains("  Applied        fast-startup             Turn off Fast Startup (admin)"),
            "{out}"
        );
        assert!(out.contains("  Not applied    fast-startup"), "{out}");
        assert!(out.contains("  Partly applied fast-startup"), "{out}");
        assert!(out.contains("  Unknown        fast-startup"), "{out}");
        assert!(!out.contains("[on"), "{out}");
    }
}
