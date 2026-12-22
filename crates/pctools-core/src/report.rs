//! The health report as a file: one HTML page you can open anywhere, JSON
//! for scripts, or CSV for a spreadsheet.

use std::fmt::Write;
use std::path::Path;

use crate::format::format_bytes;
use crate::health::HealthReport;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Html,
    Json,
    Csv,
}

impl Format {
    /// From a file name's extension; HTML when there is none.
    pub fn from_path(path: &Path) -> Option<Format> {
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("html" | "htm") | None => Some(Format::Html),
            Some("json") => Some(Format::Json),
            Some("csv") => Some(Format::Csv),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Html => "html",
            Format::Json => "json",
            Format::Csv => "csv",
        }
    }
}

pub fn render(report: &HealthReport, format: Format) -> String {
    match format {
        Format::Html => html(report),
        Format::Json => crate::json::to_string(&crate::json::Envelope::data("report", report)),
        Format::Csv => csv(report),
    }
}

/// A file name that sorts by date: `PC Tools DESKTOP-1 2026-12-08 0930.html`.
pub fn file_name(report: &HealthReport, format: Format) -> String {
    let computer: String = report
        .computer_name
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    format!(
        "PC Tools {computer} {}.{}",
        report.generated.format("%Y-%m-%d %H%M"),
        format.extension()
    )
}

/// Section, item, value, note: one row per fact.
type Row = [String; 4];

fn rows(r: &HealthReport) -> Vec<Row> {
    let row = |a: &str, b: &str, c: String, d: &str| [a.to_string(), b.to_string(), c, d.to_string()];
    let mut out = vec![
        row("Summary", "Computer", r.computer_name.clone(), ""),
        row("Summary", "Generated", r.generated.format("%Y-%m-%d %H:%M").to_string(), ""),
        row("Summary", "Score", r.score.to_string(), r.grade.label()),
        row("Summary", "Verdict", r.summary.clone(), ""),
    ];
    for f in &r.findings {
        out.push(row(
            "Finding",
            f.severity.label(),
            f.message.clone(),
            &format!("{}: {}", f.area, f.next_step),
        ));
    }
    if let Some(s) = &r.system {
        for (k, v) in [
            (
                "Windows",
                format!("{} {} (build {})", s.operating_system, s.display_version, s.build),
            ),
            ("Model", format!("{} {}", s.manufacturer, s.model)),
            ("Processor", s.processor.clone()),
            ("Memory", format_bytes(s.memory_bytes)),
            ("Firmware", s.firmware.clone()),
        ] {
            out.push(row("System", k, v, ""));
        }
    }
    for d in &r.disk_space {
        out.push(row(
            "Drive",
            &d.drive,
            format!("{} free of {}", format_bytes(d.free), format_bytes(d.size)),
            d.pressure.label(),
        ));
    }
    for d in &r.disk_health {
        let wear = d.wear.map(|w| format!("{w}% worn")).unwrap_or_default();
        out.push(row("Disk", &d.friendly_name, d.health_status.clone(), &wear));
    }
    if let Some(s) = &r.security {
        for f in &s.findings {
            out.push(row("Security", "Finding", f.clone(), ""));
        }
    }
    if let Some(e) = &r.events {
        out.push(row("Events", "Verdict", e.verdict.clone(), &format!("last {} days", e.days)));
        for c in &e.crashes {
            let when = c.time.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
            out.push(row("Crash", &when, c.message.clone(), &format!("{} {}", c.provider, c.event_id)));
        }
    }
    for b in &r.battery {
        out.push(row("Battery", &b.name, b.verdict.clone(), ""));
    }
    for s in &r.startup {
        out.push(row("Startup", &s.name, if s.enabled { "on" } else { "off" }.into(), &s.command));
    }
    for u in &r.unavailable {
        out.push(row("Not read", &u.section, u.error.clone(), ""));
    }
    out
}

fn csv(r: &HealthReport) -> String {
    let field = |s: &str| {
        // A leading = + - @ would make a spreadsheet run it as a formula.
        let s = if s.starts_with(['=', '+', '-', '@']) {
            format!("'{s}")
        } else {
            s.to_string()
        };
        if s.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s
        }
    };
    let mut out = String::from("Section,Item,Value,Note\r\n");
    for r in rows(r) {
        let _ = write!(out, "{}\r\n", r.iter().map(|s| field(s)).collect::<Vec<_>>().join(","));
    }
    out
}

pub(crate) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

pub(crate) const STYLE: &str = "
:root{color-scheme:light dark;--bg:#f3f3f3;--card:#fff;--text:#1a1a1a;--dim:#616161;--line:#e5e5e5;
--good:#0f7b0f;--caution:#9d5d00;--bad:#c42b1c;--accent:#005fb8}
@media(prefers-color-scheme:dark){:root{--bg:#202020;--card:#2b2b2b;--text:#fff;--dim:#c5c5c5;--line:#3a3a3a;
--good:#6ccb5f;--caution:#fce100;--bad:#ff99a4;--accent:#60cdff}}
body{margin:0;background:var(--bg);color:var(--text);font:14px/1.45 'Segoe UI Variable','Segoe UI',system-ui,sans-serif}
main{max-width:980px;margin:0 auto;padding:32px 24px}
h1{font-size:28px;font-weight:600;margin:0}h2{font-size:16px;font-weight:600;margin:28px 0 8px}
.dim{color:var(--dim)}.card{background:var(--card);border:1px solid var(--line);border-radius:8px;padding:16px 20px}
.score{display:flex;gap:24px;align-items:center}.score b{font-size:44px;font-weight:600}
table{width:100%;border-collapse:collapse;background:var(--card);border:1px solid var(--line);border-radius:8px;overflow:hidden}
td,th{text-align:left;padding:8px 12px;border-bottom:1px solid var(--line);vertical-align:top}
th{font-weight:600;color:var(--dim)}tr:last-child td{border-bottom:0}
.Critical,.bad{color:var(--bad)}.Warning,.caution{color:var(--caution)}.Info{color:var(--accent)}.good{color:var(--good)}
footer{margin-top:32px;font-size:12px}
@media print{body{background:#fff}.card,table{border-color:#ccc}}";

fn html(r: &HealthReport) -> String {
    let mut h = String::new();
    let score_class = match r.score {
        75.. => "good",
        55..=74 => "caution",
        _ => "bad",
    };
    let _ = write!(
        h,
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>PC Tools report: {name}</title><style>{STYLE}</style></head><body><main>\
<h1>{name}</h1><p class=\"dim\">Health report from PC Tools {ver}, {when}</p>\
<div class=\"card score\"><b class=\"{score_class}\">{score}</b><div><div class=\"{score_class}\"><strong>{grade}</strong></div><div>{summary}</div>\
<div class=\"dim\">{read} of {total} checks read</div></div></div>",
        name = esc(&r.computer_name),
        ver = esc(&r.tool_version),
        when = crate::format::date_time(&r.generated),
        score = r.score,
        grade = r.grade.label(),
        summary = esc(&r.summary),
        read = r.sections_read,
        total = r.sections_total,
    );

    if !r.findings.is_empty() {
        h.push_str("<h2>What to look at</h2><table><tr><th>Severity</th><th>Area</th><th>Finding</th><th>Next step</th></tr>");
        for f in &r.findings {
            let _ = write!(
                h,
                "<tr><td class=\"{s}\">{s}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&f.area),
                esc(&f.message),
                esc(&f.next_step),
                s = f.severity.label()
            );
        }
        h.push_str("</table>");
    }

    let table = |h: &mut String, title: &str, head: &[&str], body: Vec<Vec<String>>| {
        if body.is_empty() {
            return;
        }
        let _ = write!(h, "<h2>{}</h2><table><tr>", esc(title));
        for c in head {
            let _ = write!(h, "<th>{c}</th>");
        }
        h.push_str("</tr>");
        for row in body {
            h.push_str("<tr>");
            for c in row {
                let _ = write!(h, "<td>{}</td>", esc(&c));
            }
            h.push_str("</tr>");
        }
        h.push_str("</table>");
    };

    if let Some(s) = &r.system {
        let facts = vec![
            vec![
                "Windows".into(),
                format!("{} {} (build {})", s.operating_system, s.display_version, s.build),
            ],
            vec!["Model".into(), format!("{} {}", s.manufacturer, s.model)],
            vec!["Processor".into(), s.processor.clone()],
            vec!["Memory".into(), format_bytes(s.memory_bytes)],
            vec![
                "Firmware".into(),
                format!(
                    "{}{}",
                    s.firmware,
                    match s.secure_boot {
                        Some(true) => ", Secure Boot on",
                        Some(false) => ", Secure Boot off",
                        None => "",
                    }
                ),
            ],
        ];
        table(&mut h, "This PC", &["", ""], facts);
    }
    table(
        &mut h,
        "Drives",
        &["Drive", "Free", "Size", ""],
        r.disk_space
            .iter()
            .map(|d| {
                vec![
                    format!("{} {}", d.drive, d.label),
                    format_bytes(d.free),
                    format_bytes(d.size),
                    d.pressure.label().into(),
                ]
            })
            .collect(),
    );
    table(
        &mut h,
        "Disk health",
        &["Disk", "Type", "Windows says", "Wear", "Temperature"],
        r.disk_health
            .iter()
            .map(|d| {
                vec![
                    d.friendly_name.clone(),
                    format!("{} {}", d.media_type, d.bus_type),
                    d.health_status.clone(),
                    d.wear.map(|w| format!("{w}%")).unwrap_or_default(),
                    d.temperature_c.map(|t| format!("{t} °C")).unwrap_or_default(),
                ]
            })
            .collect(),
    );
    if let Some(s) = &r.security {
        let mut rows = vec![vec!["Overall".into(), s.grade.clone()]];
        if let Some(d) = &s.defender {
            rows.push(vec![
                "Defender".into(),
                format!("real-time protection {}", if d.real_time_protection { "on" } else { "off" }),
            ]);
        }
        rows.extend(
            s.firewall
                .iter()
                .map(|f| vec![format!("Firewall ({})", f.name), if f.enabled { "on" } else { "off" }.into()]),
        );
        rows.extend(s.findings.iter().map(|f| vec!["Note".into(), f.clone()]));
        table(&mut h, "Security (read only)", &["", ""], rows);
    }
    if let Some(e) = &r.events {
        let _ = write!(h, "<h2>Last {} days</h2><p>{}</p>", e.days, esc(&e.verdict));
        table(
            &mut h,
            "Crashes",
            &["When", "What"],
            e.crashes
                .iter()
                .map(|c| {
                    vec![
                        c.time.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default(),
                        c.message.clone(),
                    ]
                })
                .collect(),
        );
    }
    table(
        &mut h,
        "Battery",
        &["Battery", ""],
        r.battery.iter().map(|b| vec![b.name.clone(), b.verdict.clone()]).collect(),
    );
    table(
        &mut h,
        "Starts with Windows",
        &["Name", "", "Command"],
        r.startup
            .iter()
            .map(|s| vec![s.name.clone(), if s.enabled { "on" } else { "off" }.into(), s.command.clone()])
            .collect(),
    );
    table(
        &mut h,
        "Not read",
        &["Check", "Why"],
        r.unavailable.iter().map(|u| vec![u.section.clone(), u.error.clone()]).collect(),
    );
    h.push_str(
        "<footer class=\"dim\">Made by PC Tools. Nothing on this PC was changed to make this report.</footer></main></body></html>\n",
    );
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::{Finding, Severity};

    fn report() -> HealthReport {
        HealthReport {
            tool_version: "0.6.0".into(),
            computer_name: "DESK<1>".into(),
            generated: chrono::Local::now(),
            score: 80,
            grade: crate::health::Grade::Good,
            summary: "Fine".into(),
            findings: vec![Finding {
                severity: Severity::Warning,
                area: "Storage".into(),
                message: "=SUM(A1)".into(),
                next_step: "C: has \"5 GB\" free, <script>".into(),
            }],
            system: None,
            disk_space: vec![],
            disk_health: vec![],
            security: None,
            events: None,
            battery: vec![],
            startup: vec![],
            startup_count: 0,
            checks: None,
            unavailable: vec![],
            sections_read: 7,
            sections_total: 7,
            timings: vec![],
            duration_ms: 1,
        }
    }

    #[test]
    fn html_escapes_everything_it_did_not_write() {
        let h = render(&report(), Format::Html);
        assert!(h.starts_with("<!DOCTYPE html>"));
        assert!(!h.contains("<script>"));
        assert!(h.contains("&lt;script&gt;") && h.contains("DESK&lt;1&gt;"));
        assert!(!h.contains("http"), "the page loads nothing from anywhere");
    }

    #[test]
    fn csv_quotes_and_defuses_formulas() {
        let c = render(&report(), Format::Csv);
        assert!(c.starts_with("Section,Item,Value,Note\r\n"));
        assert!(c.contains("\"Storage: C: has \"\"5 GB\"\" free, <script>\""), "{c}");
        assert!(
            c.contains(",'=SUM(A1),"),
            "a formula must not run when opened in a spreadsheet: {c}"
        );
    }

    #[test]
    fn json_and_names() {
        let r = report();
        let j: serde_json::Value = serde_json::from_str(&render(&r, Format::Json)).unwrap();
        assert_eq!((j["schema"].as_u64(), j["command"].as_str()), (Some(1), Some("report")));
        assert_eq!(j["data"]["computer_name"], "DESK<1>");
        assert!(file_name(&r, Format::Csv).starts_with("PC Tools DESK1 "));
        assert_eq!(Format::from_path(Path::new("a/b.CSV")), Some(Format::Csv));
        assert_eq!(Format::from_path(Path::new("report")), Some(Format::Html));
        assert_eq!(Format::from_path(Path::new("report.pdf")), None);
    }
}
