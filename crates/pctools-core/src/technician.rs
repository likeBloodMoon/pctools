//! Technician mode: PC Tools on a USB stick, for looking after several PCs.
//!
//! With a folder named `PC Tools data` beside the program, everything it
//! keeps goes into that folder instead of the PC's profile: each PC's own
//! journal and undo values under `PCs\<name>-<id>`, and the reports of all
//! of them under `Reports`. The reports are the same JSON that
//! `report --format json` writes, so they can be compared later, and by an
//! other version than the one that wrote them: a field that is missing
//! reads as unknown.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use serde::Serialize;
use serde_json::Value;

use crate::format::{count, date_time, format_bytes};
use crate::health::{HealthReport, Severity};
use crate::journal::{Read, shown_title};
use crate::report::{STYLE, esc};

/// The folder beside the program that turns technician mode on.
pub const MARKER: &str = "PC Tools data";

#[derive(Debug, Clone)]
pub struct Stick {
    /// `PC Tools data` on the stick.
    pub root: PathBuf,
    /// This PC's own folder: undo values must never reach another PC.
    pub this_pc: PathBuf,
}

impl Stick {
    pub fn reports(&self) -> PathBuf {
        self.root.join("Reports")
    }
}

/// `DESKTOP-1-9f3a61c2`: the name to recognise it by, and a hash that tells
/// two PCs of one name apart without writing the PC's id down.
pub fn pc_folder(name: &str, machine_id: &str) -> String {
    // FNV-1a; only has to spread, not to resist anyone.
    let hash = machine_id
        .bytes()
        .fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_')).collect();
    format!("{}-{hash:08x}", if name.is_empty() { "PC" } else { &name })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VisitFinding {
    pub severity: String,
    pub area: String,
    pub message: String,
}

/// One saved report, as far as comparing needs it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Visit {
    pub file: PathBuf,
    pub computer: String,
    /// Tells PCs of one name apart; empty when the maker left none.
    #[serde(skip)]
    serial: String,
    pub generated: DateTime<Local>,
    pub score: u8,
    pub grade: String,
    pub findings: Vec<VisitFinding>,
    pub windows: String,
    pub model: String,
    pub processor: String,
    pub memory_bytes: u64,
    /// The fullest drive: letter, free, size.
    pub fullest: Option<(String, u64, u64)>,
    /// Disks Windows or their own counters worry about.
    pub bad_disks: Vec<String>,
}

impl Visit {
    /// Reads a report saved by any version, or says why it isn't one.
    pub fn parse(file: &Path, text: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("not JSON: {e}"))?;
        // Reports before 0.11 had no envelope.
        let d = v.get("data").unwrap_or(&v);
        let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_string();
        let score = d["score"].as_u64().filter(|s| *s <= 100).ok_or("not a PC Tools health report")?;
        let generated = d["generated"]
            .as_str()
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .ok_or("the report has no date")?;
        let s = &d["system"];
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        Ok(Self {
            file: file.to_path_buf(),
            computer: text(&d["computer_name"]),
            serial: text(&s["serial_number"]),
            generated: generated.with_timezone(&Local),
            score: score as u8,
            grade: text(&d["grade"]),
            findings: list(&d["findings"])
                .iter()
                .map(|f| VisitFinding {
                    severity: text(&f["severity"]),
                    area: text(&f["area"]),
                    message: text(&f["message"]),
                })
                .collect(),
            windows: format!("{} {}", text(&s["operating_system"]), text(&s["display_version"]))
                .trim()
                .to_string(),
            model: format!("{} {}", text(&s["manufacturer"]), text(&s["model"])).trim().to_string(),
            processor: text(&s["processor"]),
            memory_bytes: s["memory_bytes"].as_u64().unwrap_or(0),
            fullest: list(&d["disk_space"])
                .iter()
                .filter_map(|x| Some((text(&x["drive"]), x["free"].as_u64()?, x["size"].as_u64().filter(|s| *s > 0)?)))
                .min_by(|a, b| (a.1 as f64 / a.2 as f64).total_cmp(&(b.1 as f64 / b.2 as f64))),
            bad_disks: list(&d["disk_health"])
                .iter()
                .filter(|x| x["verdict"] == "Attention")
                .map(|x| text(&x["friendly_name"]))
                .collect(),
        })
    }

    pub fn count(&self, severity: Severity) -> usize {
        self.findings.iter().filter(|f| f.severity == severity.label()).count()
    }
}

/// The reports kept for one PC, oldest first.
#[derive(Debug, Clone, Serialize)]
pub struct Pc {
    pub computer: String,
    pub visits: Vec<Visit>,
}

impl Pc {
    pub fn first(&self) -> &Visit {
        &self.visits[0]
    }

    pub fn latest(&self) -> &Visit {
        &self.visits[self.visits.len() - 1]
    }

    /// Findings of the first report that the latest no longer has, and ones
    /// only the latest has. Numbers in a message move from day to day ("4.1
    /// GB free"), so they don't make it a different finding.
    pub fn changes(&self) -> (Vec<&VisitFinding>, Vec<&VisitFinding>) {
        let gone_from = |a: &'_ Visit, b: &Visit| -> Vec<usize> {
            (0..a.findings.len())
                .filter(|i| !b.findings.iter().any(|f| same_finding(f, &a.findings[*i])))
                .collect()
        };
        let (first, latest) = (self.first(), self.latest());
        (
            gone_from(first, latest).into_iter().map(|i| &first.findings[i]).collect(),
            gone_from(latest, first).into_iter().map(|i| &latest.findings[i]).collect(),
        )
    }
}

fn same_finding(a: &VisitFinding, b: &VisitFinding) -> bool {
    let words = |m: &str| {
        m.chars()
            .filter(|c| !c.is_ascii_digit() && !matches!(c, '.' | ','))
            .collect::<String>()
    };
    a.area == b.area && words(&a.message) == words(&b.message)
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Comparison {
    /// Worst latest score first.
    pub pcs: Vec<Pc>,
    /// JSON files that aren't reports, and why.
    pub skipped: Vec<(PathBuf, String)>,
}

/// Reads every report in `dir` (not in folders under it).
pub fn read_dir(dir: &Path) -> Result<Comparison, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("Could not read {}: {e}", dir.display()))?;
    let mut out = Comparison::default();
    let mut visits = Vec::new();
    for path in entries.flatten().map(|e| e.path()) {
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
            continue;
        }
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| Visit::parse(&path, &t))
        {
            Ok(v) => visits.push(v),
            Err(e) => out.skipped.push((path, e)),
        }
    }
    out.skipped.sort();
    out.pcs = from_visits(visits);
    Ok(out)
}

/// Sorts visits into PCs, the one that needs the most work first.
pub fn from_visits(mut visits: Vec<Visit>) -> Vec<Pc> {
    visits.sort_by(|a, b| a.generated.cmp(&b.generated).then_with(|| a.file.cmp(&b.file)));
    let mut pcs: Vec<Pc> = Vec::new();
    for v in visits {
        let known = pcs
            .iter_mut()
            .find(|p| p.computer.eq_ignore_ascii_case(&v.computer) && p.latest().serial == v.serial);
        match known {
            Some(p) => p.visits.push(v),
            None => pcs.push(Pc {
                computer: v.computer.clone(),
                visits: vec![v],
            }),
        }
    }
    pcs.sort_by(|a, b| {
        let key = |p: &Pc| (p.latest().score, p.computer.to_lowercase());
        key(a).cmp(&key(b))
    });
    pcs
}

fn score_class(score: u8) -> &'static str {
    match score {
        75.. => "good",
        55..=74 => "caution",
        _ => "bad",
    }
}

fn page(title: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{t}</title><style>{STYLE}ul{{margin:4px 0;padding-left:20px}}li{{margin:4px 0}}.wide{{overflow-x:auto}}</style></head><body><main><h1>{t}</h1>{body}</main></body></html>",
        t = esc(title)
    )
}

/// Every PC side by side, worst first, as one page.
pub fn comparison_html(c: &Comparison) -> String {
    let mut h = format!(
        "<p class=\"dim\">{} compared by PC Tools {}, {}. The one that needs the most work is first.</p>\
<div class=\"wide\"><table><tr><th>PC</th><th>Score</th><th>Critical</th><th>Warnings</th><th>Fullest drive</th><th>Windows</th><th>Memory</th><th>Checked</th></tr>",
        count(c.pcs.len() as u64, "PC"),
        crate::VERSION,
        date_time(&Local::now()),
    );
    for p in &c.pcs {
        let v = p.latest();
        let was = if p.visits.len() > 1 && p.first().score != v.score {
            format!(" <span class=\"dim\">was {}</span>", p.first().score)
        } else {
            String::new()
        };
        let _ = write!(
            h,
            "<tr><td><strong>{}</strong><br><span class=\"dim\">{}</span></td><td><strong class=\"{}\">{}</strong>{was}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(&p.computer),
            esc(&v.model),
            score_class(v.score),
            v.score,
            v.count(Severity::Critical),
            v.count(Severity::Warning),
            v.fullest
                .as_ref()
                .map(|(d, free, size)| format!("{} {} free of {}", esc(d), format_bytes(*free), format_bytes(*size)))
                .unwrap_or_else(|| "Not read".into()),
            esc(&v.windows),
            if v.memory_bytes > 0 {
                format_bytes(v.memory_bytes)
            } else {
                "Not read".into()
            },
            date_time(&v.generated),
        );
    }
    h.push_str("</table></div>");
    for p in &c.pcs {
        let v = p.latest();
        let _ = write!(h, "<h2>{}</h2>", esc(&p.computer));
        if v.findings.is_empty() {
            h.push_str("<p>Nothing needs a look.</p>");
        } else {
            h.push_str("<table>");
            for f in &v.findings {
                let _ = write!(
                    h,
                    "<tr><td class=\"{0}\">{0}</td><td>{1}</td><td>{2}</td></tr>",
                    esc(&f.severity),
                    esc(&f.area),
                    esc(&f.message)
                );
            }
            h.push_str("</table>");
        }
        let (fixed, _) = p.changes();
        if !fixed.is_empty() {
            let _ = write!(h, "<p>Gone since {}:</p><ul>", date_time(&p.first().generated));
            for f in fixed {
                let _ = write!(h, "<li>{}</li>", esc(&f.message));
            }
            h.push_str("</ul>");
        }
    }
    if !c.skipped.is_empty() {
        h.push_str("<h2>Not read</h2><ul>");
        for (file, why) in &c.skipped {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let _ = write!(h, "<li>{}: {}</li>", esc(&name), esc(why));
        }
        h.push_str("</ul>");
    }
    page("PCs compared", &h)
}

/// One page for the person whose PC it is: how it is doing, what was done
/// and what is left, without the technical detail of the full report.
pub fn owner_html(r: &HealthReport, journal: &Read, note: &str, earlier: Option<&Visit>) -> String {
    let mut h = String::new();
    let (verdict, class) = match r.score {
        90.. => ("Your PC is in very good shape.", "good"),
        75..=89 => ("Your PC is in good shape.", "good"),
        55..=74 => ("Your PC works, and some things need a look.", "caution"),
        _ => ("Your PC needs work.", "bad"),
    };
    let was = match earlier {
        Some(v) if v.score != r.score => format!(" It was {} on {}.", v.score, date_time(&v.generated)),
        _ => String::new(),
    };
    let _ = write!(
        h,
        "<p class=\"dim\">{name}, checked {when}</p><div class=\"card score\"><b class=\"{class}\">{score}</b><div><strong>{verdict}</strong><div class=\"dim\">{score} out of 100.{was}</div></div></div>",
        name = esc(&r.computer_name),
        when = date_time(&r.generated),
        score = r.score,
    );
    if !note.trim().is_empty() {
        h.push_str("<h2>From your technician</h2><div class=\"card\">");
        for line in note.trim().lines() {
            let _ = write!(h, "<div>{}</div>", if line.trim().is_empty() { "&nbsp;".into() } else { esc(line) });
        }
        h.push_str("</div>");
    }

    // What this visit changed: today's changes that weren't undone.
    let day = r.generated.date_naive();
    let done: Vec<String> = journal
        .entries
        .iter()
        .filter(|e| e.time.date_naive() == day && e.undoes.is_none() && !journal.is_undone(e.seq))
        .map(|e| shown_title(&e.title))
        .collect();
    h.push_str("<h2>What was done today</h2>");
    if done.is_empty() {
        h.push_str("<p>The PC was checked. PC Tools changed nothing.</p>");
    } else {
        h.push_str("<ul>");
        for (i, title) in done.iter().enumerate() {
            if !done[..i].contains(title) {
                let _ = write!(h, "<li>{}</li>", esc(title));
            }
        }
        h.push_str("</ul>");
    }

    let left: Vec<_> = r.findings.iter().filter(|f| f.severity != Severity::Info).collect();
    h.push_str("<h2>What still needs attention</h2>");
    if left.is_empty() {
        h.push_str("<p>Nothing.</p>");
    } else {
        h.push_str("<table>");
        for f in left {
            let _ = write!(
                h,
                "<tr><td class=\"{}\">{}</td><td><strong>{}</strong><br>{}</td></tr>",
                f.severity.label(),
                if f.severity == Severity::Critical { "Soon" } else { "When you can" },
                esc(&f.message),
                esc(&f.next_step)
            );
        }
        h.push_str("</table>");
    }

    let mut fine = Vec::new();
    let roomy = |d: &crate::model::DiskSpace| d.pressure == crate::model::Pressure::Comfortable;
    if !r.disk_space.is_empty() && r.disk_space.iter().all(roomy) {
        fine.push("There is enough free space on every drive.");
    }
    if !r.disk_health.is_empty() && r.disk_health.iter().all(|d| d.verdict == crate::model::DiskVerdict::Healthy) {
        fine.push("Windows reports every disk as healthy.");
    }
    let protected = |s: &crate::model::SecurityStatus| {
        s.findings.is_empty() && !s.firewall.is_empty() && (s.defender.is_some() || !s.antivirus_products.is_empty())
    };
    if r.security.as_ref().is_some_and(protected) {
        fine.push("Nothing is wrong with the virus protection or the firewall.");
    }
    let calm = r.events.as_ref().filter(|e| e.crashes.is_empty());
    let calm = calm.map(|e| format!("Windows hasn't crashed in the last {}.", count(e.days, "day")));
    fine.extend(calm.as_deref());
    if !fine.is_empty() {
        h.push_str("<h2>What is fine</h2><ul>");
        for f in fine {
            let _ = write!(h, "<li>{f}</li>");
        }
        h.push_str("</ul>");
    }
    if !r.unavailable.is_empty() {
        let _ = write!(
            h,
            "<p class=\"dim\">{} could not be read on this PC, so nothing is said about it here.</p>",
            esc(&r.unavailable.iter().map(|u| u.section.as_str()).collect::<Vec<_>>().join(", "))
        );
    }
    let _ = write!(h, "<footer class=\"dim\">Made with PC Tools {}.</footer>", esc(&r.tool_version));
    page("Your PC check", &h)
}

/// The two files a visit leaves on the stick.
#[derive(Debug, Clone, Serialize)]
pub struct Collected {
    /// The full report, for comparing.
    pub report: PathBuf,
    /// The page for the PC's owner.
    pub summary: PathBuf,
}

/// Saves the report and the owner's page into `dir`. A second visit in the
/// same minute gets a number rather than replacing the first.
pub fn collect(dir: &Path, r: &HealthReport, journal: &Read, note: &str) -> Result<Collected, String> {
    if r.sections_read == 0 {
        let why = r.unavailable.first().map_or("unknown reason", |u| u.error.as_str());
        return Err(format!("None of the checks could be read, so there is nothing to save: {why}"));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
    let serial = r.system.as_ref().map(|s| s.serial_number.trim()).unwrap_or_default();
    let known = read_dir(dir)?;
    let earlier = known
        .pcs
        .iter()
        .find(|p| p.computer.eq_ignore_ascii_case(&r.computer_name) && p.latest().serial == serial)
        .map(Pc::first);
    let name = crate::report::file_name(r, crate::report::Format::Json);
    let stem = name.trim_end_matches(".json");
    let (report, summary) = (1..)
        .map(|n| if n == 1 { stem.to_string() } else { format!("{stem} ({n})") })
        .map(|s| (dir.join(format!("{s}.json")), dir.join(format!("{s} summary.html"))))
        .find(|(a, b)| !a.exists() && !b.exists())
        .expect("a free name");
    let write = |path: &Path, text: String| std::fs::write(path, text).map_err(|e| format!("Could not write {}: {e}", path.display()));
    write(&report, crate::report::render(r, crate::report::Format::Json))?;
    write(&summary, owner_html(r, journal, note, earlier))?;
    Ok(Collected { report, summary })
}

#[cfg(test)]
mod tests;
