//! Crashes and disk errors from the System event log.

use anyhow::Result;
use chrono::{Duration, Local, Utc};
use serde::Deserialize;
use wmi::WMIDateTime;

use pctools_core::model::{EventRecord, EventSummary};

use crate::codes;

use super::query_in;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NtLogEvent {
    source_name: Option<String>,
    event_code: Option<u32>,
    time_generated: Option<WMIDateTime>,
    message: Option<String>,
    insertion_strings: Option<Vec<String>>,
}

/// Filters in the query rather than afterwards: the System log on a busy
/// machine holds hundreds of thousands of records, and only these providers
/// matter for the score.
pub fn event_summary(days: u32) -> Result<EventSummary> {
    let since = codes::wmi_datetime(Utc::now() - Duration::days(i64::from(days)));
    let wql = format!(
        "SELECT SourceName, EventCode, TimeGenerated, Message, InsertionStrings FROM Win32_NTLogEvent \
         WHERE Logfile = 'System' AND TimeGenerated >= '{since}' AND (\
         (SourceName = 'Microsoft-Windows-Kernel-Power' AND EventCode = 41) \
         OR ((SourceName = 'BugCheck' OR SourceName = 'Microsoft-Windows-WER-SystemErrorReporting') AND EventCode = 1001) \
         OR ((SourceName = 'disk' OR SourceName = 'Ntfs' OR SourceName = 'volmgr') AND EventType = 1))"
    );
    let events: Vec<NtLogEvent> = query_in("ROOT\\CIMV2", &wql)?;

    let records = events
        .into_iter()
        .map(|e| EventRecord {
            provider: e.source_name.unwrap_or_default(),
            event_id: e.event_code.unwrap_or_default(),
            time: e.time_generated.map(|t| t.0.with_timezone(&Local)),
            message: e
                .message
                .unwrap_or_default()
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or_default()
                .trim()
                .to_string(),
            data: e.insertion_strings.unwrap_or_default(),
        })
        .collect();

    Ok(EventSummary::summarize(days, records))
}
