//! Boot history from Windows' Diagnostics-Performance log.

use pctools_core::boot::BootReport;

pub fn report(max: usize) -> BootReport {
    #[cfg(windows)]
    {
        use pctools_core::boot::{parse_boot, parse_slow};
        const CHANNEL: &str = "Microsoft-Windows-Diagnostics-Performance/Operational";
        let mut r = BootReport::default();
        match crate::windows::eventlog::query(CHANNEL, "*[System[(EventID>=100 and EventID<=110)]]", max * 8) {
            Ok(events) => {
                for xml in &events {
                    if let Some(b) = parse_boot(xml) {
                        if r.boots.len() < max {
                            r.boots.push(b);
                        }
                    } else if let Some(s) = parse_slow(xml) {
                        r.slow.push(s);
                    }
                }
                if events.is_empty() {
                    r.notes
                        .push("Windows hasn't recorded any starts. Its boot measurements may be turned off on this PC.".into());
                }
            }
            Err(_) if !crate::is_elevated() => r.notes.push("Windows' boot measurements need administrator rights to read.".into()),
            Err(e) => r.notes.push(format!("Windows' boot measurements could not be read: {e:#}")),
        }
        r
    }
    #[cfg(not(windows))]
    {
        let _ = max;
        BootReport {
            notes: vec!["Boot history is only on Windows.".into()],
            ..Default::default()
        }
    }
}
