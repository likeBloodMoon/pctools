//! Gathers crash evidence from this PC: the event logs, crash dumps and
//! the reliability records. Read only.

use pctools_core::crashes::CrashReport;

/// The last `days` days. Reading crash dumps needs administrator rights;
/// without them the report says so and works from the event logs.
pub fn report(days: u32) -> CrashReport {
    #[cfg(windows)]
    return windows::report(days);
    #[cfg(not(windows))]
    CrashReport {
        days,
        notes: vec!["Crash history is only on Windows.".into()],
        ..Default::default()
    }
}

#[cfg(windows)]
mod windows {
    use chrono::{DateTime, Duration, Local, Utc};
    use serde::Deserialize;
    use wmi::WMIDateTime;

    use pctools_core::crashes::{self, Crash, CrashReport, DumpInfo, Kind, Logged};

    use crate::codes;
    use crate::windows::query_in;

    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct LogEvent {
        source_name: Option<String>,
        event_code: Option<u32>,
        time_generated: Option<WMIDateTime>,
        message: Option<String>,
        insertion_strings: Option<Vec<String>>,
    }

    pub fn report(days: u32) -> CrashReport {
        let mut r = CrashReport {
            days,
            ..Default::default()
        };
        let since = codes::wmi_datetime(Utc::now() - Duration::days(i64::from(days)));
        let system = format!(
            "SELECT SourceName, EventCode, TimeGenerated, Message, InsertionStrings FROM Win32_NTLogEvent \
             WHERE Logfile = 'System' AND TimeGenerated >= '{since}' AND (\
             (SourceName = 'Microsoft-Windows-Kernel-Power' AND EventCode = 41) \
             OR ((SourceName = 'BugCheck' OR SourceName = 'Microsoft-Windows-WER-SystemErrorReporting') AND EventCode = 1001) \
             OR SourceName = 'Microsoft-Windows-WHEA-Logger')"
        );
        let apps = format!(
            "SELECT SourceName, EventCode, TimeGenerated, Message, InsertionStrings FROM Win32_NTLogEvent \
             WHERE Logfile = 'Application' AND TimeGenerated >= '{since}' AND (\
             (SourceName = 'Application Error' AND EventCode = 1000) OR (SourceName = 'Application Hang' AND EventCode = 1002))"
        );
        let mut found: Vec<(Crash, bool)> = Vec::new();
        for (log, wql) in [("System", system), ("Application", apps)] {
            match query_in::<LogEvent>("ROOT\\CIMV2", &wql) {
                Ok(events) => found.extend(events.into_iter().filter_map(|e| {
                    let shutdown = e.source_name.as_deref() == Some("Microsoft-Windows-Kernel-Power") && e.event_code == Some(41);
                    to_crash(e).map(|c| (c, shutdown))
                })),
                Err(e) => r.notes.push(format!("The {log} event log could not be read: {e:#}")),
            }
        }
        found.sort_by_key(|(c, _)| std::cmp::Reverse(c.time));
        // A blue screen is logged twice; it counts once, by the same rule
        // as Health's crash count.
        let logged: Vec<Logged> = found
            .iter()
            .map(|(c, shutdown)| Logged {
                time: c.time,
                code: c.code,
                shutdown: *shutdown,
            })
            .collect();
        r.crashes = found
            .into_iter()
            .zip(crashes::repeats(&logged))
            .filter(|(_, repeat)| !repeat)
            .map(|((c, _), _)| c)
            .collect();

        read_dumps(&mut r, days);
        let dumps: Vec<DumpInfo> = r.dumps.iter().map(|(_, d)| d.clone()).collect();
        r.leads = crashes::leads(&r.crashes, &dumps, &|m| !is_windows_module(m));
        r.stability = stability();
        r
    }

    fn to_crash(e: LogEvent) -> Option<Crash> {
        let time = e.time_generated.map(|t| t.0.with_timezone(&Local));
        let data = e.insertion_strings.unwrap_or_default();
        let source = e.source_name.unwrap_or_default();
        match (source.as_str(), e.event_code.unwrap_or(0)) {
            ("Microsoft-Windows-Kernel-Power", 41) => Some(crashes::from_kernel_power(time, &data)),
            (_, 1001) if source != "Application Error" => crashes::from_bugcheck_event(time, &data),
            ("Application Error", 1000) => crashes::from_app_error(time, &data),
            ("Application Hang", 1002) => crashes::from_app_hang(time, &data),
            ("Microsoft-Windows-WHEA-Logger", _) => {
                let message = e.message.unwrap_or_default();
                // "Component: PCI Express Root Port" names the part.
                let component = message
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("Component:").map(|c| c.trim().to_string()))
                    .unwrap_or_default();
                let first = message.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
                Some(Crash {
                    time,
                    kind: Kind::Hardware,
                    code: None,
                    subject: component,
                    module: None,
                    detail: first,
                    dump: None,
                })
            }
            _ => None,
        }
    }

    /// Small dumps in %SystemRoot%\Minidump, newest first, matched to the
    /// blue screen they belong to by time.
    fn read_dumps(r: &mut CrashReport, days: u32) {
        let dir = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .unwrap_or_default()
            .join("Minidump");
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => {
                r.notes
                    .push("Crash dumps need administrator rights to read; the list is from the event logs only.".into());
                return;
            }
        };
        let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(u64::from(days) * 86_400);
        let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("dmp")))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .filter(|(t, _)| *t >= cutoff)
            .collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.0));
        for (modified, path) in files.into_iter().take(25) {
            let Ok(bytes) = std::fs::read(&path) else {
                r.notes
                    .push("Crash dumps need administrator rights to read; the list is from the event logs only.".into());
                return;
            };
            let Ok(info) = crashes::parse_dump(&bytes) else { continue };
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            let when: DateTime<Local> = modified.into();
            // The suspect: where it stopped, if that isn't Windows itself,
            // else the first module of someone else's on the stack.
            let suspect = info
                .stopped_in
                .iter()
                .chain(&info.in_params)
                .chain(info.on_stack.iter().map(|(m, _)| m))
                .find(|m| !is_windows_module(m))
                .cloned();
            let matched = r
                .crashes
                .iter_mut()
                .filter(|c| c.kind == Kind::BlueScreen && c.code.is_none_or(|c| c == info.bugcheck))
                .min_by_key(|c| c.time.map(|t| (t - when).num_minutes().abs()).unwrap_or(i64::MAX));
            match matched {
                Some(c) if c.time.is_some_and(|t| (t - when).num_minutes().abs() <= 30) => {
                    c.module = suspect;
                    c.dump = Some(path.display().to_string());
                    c.code = Some(info.bugcheck);
                }
                _ => r.crashes.push(Crash {
                    time: Some(when),
                    kind: Kind::BlueScreen,
                    code: Some(info.bugcheck),
                    subject: String::new(),
                    module: suspect,
                    detail: crashes::bugcheck(info.bugcheck).1.to_string(),
                    dump: Some(path.display().to_string()),
                }),
            }
            r.dumps.push((name, info));
        }
        r.crashes.sort_by_key(|c| std::cmp::Reverse(c.time));
    }

    /// Whether a driver or DLL is Windows' own, from the company in its
    /// version information. One that can't be found counts as not.
    fn is_windows_module(name: &str) -> bool {
        let root = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_default();
        [root.join(r"System32\drivers").join(name), root.join("System32").join(name)]
            .iter()
            .find(|p| p.is_file())
            .and_then(|p| crate::process::file_company(p))
            .is_some_and(|c| c.starts_with("Microsoft"))
    }

    fn stability() -> Option<f64> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Metric {
            system_stability_index: Option<f64>,
            time_generated: Option<WMIDateTime>,
        }
        let rows: Vec<Metric> = query_in(
            "ROOT\\CIMV2",
            "SELECT SystemStabilityIndex, TimeGenerated FROM Win32_ReliabilityStabilityMetrics",
        )
        .ok()?;
        rows.into_iter()
            .filter(|m| m.time_generated.is_some())
            .max_by_key(|m| m.time_generated.as_ref().map(|t| t.0))
            .and_then(|m| m.system_stability_index)
    }
}
