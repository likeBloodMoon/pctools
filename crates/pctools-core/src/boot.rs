//! Boot history from Windows' own boot measurements (the
//! Diagnostics-Performance log): how long each start took, and what Windows
//! found slowing it down. Parsing only; reading the log is in pctools-win.

use chrono::{DateTime, Local, Utc};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Boot {
    pub time: Option<DateTime<Local>>,
    /// From power on to a usable desktop, in milliseconds.
    pub total_ms: u64,
    /// Up to the desktop appearing: firmware hand-off, drivers, services.
    pub main_path_ms: u64,
    /// From the desktop appearing to it being usable: startup apps.
    pub post_boot_ms: u64,
    /// Windows' own verdict that this start was slower than its usual.
    pub degraded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum SlowKind {
    App,
    Driver,
    Service,
    Device,
    Other,
}

impl SlowKind {
    pub fn label(self) -> &'static str {
        match self {
            SlowKind::App => "App",
            SlowKind::Driver => "Driver",
            SlowKind::Service => "Service",
            SlowKind::Device => "Device",
            SlowKind::Other => "Windows",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Slow {
    pub time: Option<DateTime<Local>>,
    pub kind: SlowKind,
    pub name: String,
    pub total_ms: u64,
    /// How much longer than usual it took.
    pub extra_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BootReport {
    /// Newest first.
    pub boots: Vec<Boot>,
    pub slow: Vec<Slow>,
    pub notes: Vec<String>,
}

/// `<Data Name='X'>value</Data>` from an event's XML.
pub fn data(xml: &str, name: &str) -> Option<String> {
    for quote in ['\'', '"'] {
        let open = format!("<Data Name={quote}{name}{quote}>");
        if let Some(i) = xml.find(&open) {
            let rest = &xml[i + open.len()..];
            let end = rest.find("</Data>")?;
            return Some(unescape(&rest[..end]));
        }
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The event's id and time (from `<System>`).
pub fn header(xml: &str) -> (u32, Option<DateTime<Local>>) {
    let id = xml
        .find("<EventID")
        .and_then(|i| xml[i..].find('>').map(|j| i + j + 1))
        .and_then(|s| xml[s..].find('<').map(|e| &xml[s..s + e]))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    let time = xml
        .find("SystemTime=")
        .map(|i| &xml[i + 12..])
        .and_then(|rest| rest.find(['\'', '"']).map(|e| &rest[..e]))
        .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
        .map(|t| t.with_timezone(&Utc).with_timezone(&Local));
    (id, time)
}

fn ms(xml: &str, name: &str) -> u64 {
    data(xml, name).and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

pub fn parse_boot(xml: &str) -> Option<Boot> {
    let (id, time) = header(xml);
    if id != 100 {
        return None;
    }
    Some(Boot {
        time,
        total_ms: ms(xml, "BootTime"),
        main_path_ms: ms(xml, "MainPathBootTime"),
        post_boot_ms: ms(xml, "BootPostBootTime"),
        degraded: data(xml, "BootIsDegradation").is_some_and(|v| v.trim() == "true" || v.trim() == "1"),
    })
}

/// Events 101 to 110: something Windows found slowing a start down.
pub fn parse_slow(xml: &str) -> Option<Slow> {
    let (id, time) = header(xml);
    let kind = match id {
        101 => SlowKind::App,
        102 => SlowKind::Driver,
        103 => SlowKind::Service,
        109 => SlowKind::Device,
        104..=110 => SlowKind::Other,
        _ => return None,
    };
    let friendly = data(xml, "FriendlyName").unwrap_or_default();
    let name = if friendly.trim().is_empty() {
        data(xml, "Name").unwrap_or_default()
    } else {
        friendly
    };
    if name.trim().is_empty() {
        return None;
    }
    Some(Slow {
        time,
        kind,
        name: name.trim().to_string(),
        total_ms: ms(xml, "TotalTime"),
        extra_ms: ms(xml, "DegradationTime"),
    })
}

fn median(mut v: Vec<u64>) -> u64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[v.len() / 2]
}

/// How long a start usually takes, in ms: the median of the last five, so
/// one slow start after an update doesn't move it.
pub fn usual_ms(r: &BootReport) -> Option<u64> {
    let recent: Vec<u64> = r.boots.iter().take(5).map(|b| b.total_ms).collect();
    (!recent.is_empty()).then(|| median(recent))
}

/// The usual start of the last few, in words, with where the time goes.
pub fn verdict(r: &BootReport) -> String {
    let recent: Vec<&Boot> = r.boots.iter().take(5).collect();
    let Some(total) = usual_ms(r) else {
        return "No starts recorded yet.".into();
    };
    let main = median(recent.iter().map(|b| b.main_path_ms).collect());
    let post = median(recent.iter().map(|b| b.post_boot_ms).collect());
    let secs = |ms: u64| format!("{:.0} s", ms as f64 / 1000.0);
    let mut s = format!(
        "A start usually takes {} ({} to the desktop, then {} until it's usable).",
        secs(total),
        secs(main),
        secs(post)
    );
    if post > 30_000 && post > main {
        s.push_str(" Most of it is after the desktop appears: apps that start with Windows are the place to look.");
    } else if main > 40_000 {
        s.push_str(" Most of it is before the desktop: drivers, the disk or the firmware.");
    }
    s
}

/// What slowed starts down most often, with the worst extra time: (kind,
/// name, times, worst extra ms).
pub fn top_slow(r: &BootReport) -> Vec<(SlowKind, String, u32, u64)> {
    let mut out: Vec<(SlowKind, String, u32, u64)> = Vec::new();
    for s in &r.slow {
        match out.iter_mut().find(|(k, n, ..)| *k == s.kind && n.eq_ignore_ascii_case(&s.name)) {
            Some(e) => {
                e.2 += 1;
                e.3 = e.3.max(s.extra_ms);
            }
            None => out.push((s.kind, s.name.clone(), 1, s.extra_ms)),
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse((e.2, e.3)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOT: &str = "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-Diagnostics-Performance'/>\
<EventID>100</EventID><TimeCreated SystemTime='2026-12-07T07:31:05.1234567Z'/></System><EventData>\
<Data Name='BootTime'>48213</Data><Data Name='MainPathBootTime'>17012</Data><Data Name='BootPostBootTime'>31201</Data>\
<Data Name='BootIsDegradation'>true</Data></EventData></Event>";

    const APP: &str = "<Event><System><EventID>101</EventID><TimeCreated SystemTime=\"2026-12-07T07:31:06Z\"/></System><EventData>\
<Data Name=\"Name\">Updater.exe</Data><Data Name=\"FriendlyName\">Vendor &amp; Co Updater</Data><Data Name=\"TotalTime\">9120</Data><Data Name=\"DegradationTime\">6400</Data></EventData></Event>";

    #[test]
    fn reads_boot_and_slow_events() {
        let b = parse_boot(BOOT).unwrap();
        assert_eq!(
            (b.total_ms, b.main_path_ms, b.post_boot_ms, b.degraded),
            (48213, 17012, 31201, true)
        );
        assert!(b.time.is_some());
        assert!(parse_boot(APP).is_none());
        let s = parse_slow(APP).unwrap();
        assert_eq!((s.kind, s.name.as_str(), s.extra_ms), (SlowKind::App, "Vendor & Co Updater", 6400));
        assert!(parse_slow(BOOT).is_none());
    }

    #[test]
    fn verdict_points_at_the_slow_half() {
        let boot = |main, post| Boot {
            time: None,
            total_ms: main + post,
            main_path_ms: main,
            post_boot_ms: post,
            degraded: false,
        };
        let r = BootReport {
            boots: vec![boot(15_000, 45_000); 3],
            ..Default::default()
        };
        let v = verdict(&r);
        assert!(v.starts_with("A start usually takes 60 s (15 s to the desktop, then 45 s"), "{v}");
        assert!(v.contains("apps that start with Windows"));
        let r = BootReport {
            boots: vec![boot(70_000, 5_000)],
            ..Default::default()
        };
        assert!(verdict(&r).contains("drivers, the disk or the firmware"));
        assert_eq!(verdict(&BootReport::default()), "No starts recorded yet.");
    }

    #[test]
    fn usual_start_is_the_median_of_the_last_five_and_the_verdict_uses_it() {
        let boot = |total| Boot {
            time: None,
            total_ms: total,
            main_path_ms: total / 3,
            post_boot_ms: total - total / 3,
            degraded: false,
        };
        // Newest first: one slow start after an update, and old fast ones
        // beyond the last five that an average of all would pull it down by.
        let r = BootReport {
            boots: [95_000, 47_000, 45_000, 52_000, 47_000, 20_000, 20_000, 20_000]
                .into_iter()
                .map(boot)
                .collect(),
            ..Default::default()
        };
        assert_eq!(usual_ms(&r), Some(47_000));
        assert!(verdict(&r).starts_with("A start usually takes 47 s"), "{}", verdict(&r));
        assert_eq!(usual_ms(&BootReport::default()), None);
    }

    #[test]
    fn top_slow_groups_by_name() {
        let s = |name: &str, extra| Slow {
            time: None,
            kind: SlowKind::App,
            name: name.into(),
            total_ms: 0,
            extra_ms: extra,
        };
        let r = BootReport {
            slow: vec![s("A", 100), s("a", 900), s("B", 5000)],
            ..Default::default()
        };
        let t = top_slow(&r);
        assert_eq!((t[0].1.as_str(), t[0].2, t[0].3), ("A", 2, 900));
    }
}
