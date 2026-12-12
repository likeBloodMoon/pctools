//! Reads any event channel, including the newer per-component logs that
//! WMI's event class doesn't reach, as one XML string per event.

use anyhow::Result;
use windows::Win32::System::EventLog::{
    EVT_HANDLE, EVT_VARIANT, EvtChannelConfigEnabled, EvtClose, EvtGetChannelConfigProperty, EvtNext, EvtOpenChannelConfig, EvtQuery,
    EvtRender, EvtVarTypeBoolean,
};
use windows::core::HSTRING;

const QUERY_CHANNEL_PATH: u32 = 1;
const QUERY_FORWARD_DIRECTION: u32 = 0x100;
const QUERY_REVERSE_DIRECTION: u32 = 0x200;
const RENDER_EVENT_XML: u32 = 1;

/// Closes an event handle when dropped.
struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from EvtQuery, EvtNext or
        // EvtOpenChannelConfig and is closed once.
        unsafe {
            let _ = EvtClose(self.0);
        }
    }
}

/// Why a channel couldn't be opened, in words.
fn unopened(e: windows::core::Error, channel: &str) -> anyhow::Error {
    // ERROR_EVT_CHANNEL_NOT_FOUND: Server and some trimmed editions never had it.
    if e.code().0 as u32 == 0x8007_3A9F {
        anyhow::anyhow!("this edition of Windows doesn't keep that log")
    } else {
        anyhow::Error::new(e).context(format!("could not open the {channel} log"))
    }
}

/// Newest first, at most `max` events matching the XPath `query`.
pub fn query(channel: &str, query: &str, max: usize) -> Result<Vec<String>> {
    read(channel, query, max, QUERY_REVERSE_DIRECTION)
}

/// The oldest event the channel still holds; `None` when it holds none.
pub fn oldest(channel: &str) -> Result<Option<String>> {
    Ok(read(channel, "*", 1, QUERY_FORWARD_DIRECTION)?.pop())
}

/// Whether the channel is turned on, so that an empty one means nothing
/// happened rather than nothing was recorded.
pub fn enabled(channel: &str) -> Result<bool> {
    // SAFETY: the configuration handle is wrapped so it is closed; the
    // property is a boolean, which fits the one EVT_VARIANT given, and
    // its type is checked before the value is read.
    unsafe {
        let config = Handle(EvtOpenChannelConfig(None, &HSTRING::from(channel), 0).map_err(|e| unopened(e, channel))?);
        let mut value = EVT_VARIANT::default();
        let mut used = 0u32;
        EvtGetChannelConfigProperty(
            config.0,
            EvtChannelConfigEnabled,
            0,
            std::mem::size_of::<EVT_VARIANT>() as u32,
            Some(&mut value),
            &mut used,
        )?;
        anyhow::ensure!(
            value.Type == EvtVarTypeBoolean.0 as u32,
            "Windows gave the setting as type {}",
            value.Type
        );
        Ok(value.Anonymous.BooleanVal.as_bool())
    }
}

/// At most `max` events matching the XPath `query`, in `direction`.
fn read(channel: &str, query: &str, max: usize, direction: u32) -> Result<Vec<String>> {
    // SAFETY: every handle is wrapped so it is closed; buffers are sized by
    // the first EvtRender call and the returned length is checked.
    unsafe {
        let results = Handle(
            EvtQuery(None, &HSTRING::from(channel), &HSTRING::from(query), QUERY_CHANNEL_PATH | direction)
                .map_err(|e| unopened(e, channel))?,
        );
        let mut out = Vec::new();
        let mut batch = [0isize; 32];
        while out.len() < max {
            let mut returned = 0u32;
            if EvtNext(results.0, &mut batch, 1000, 0, &mut returned).is_err() || returned == 0 {
                break; // no more events
            }
            for raw in &batch[..returned as usize] {
                let event = Handle(EVT_HANDLE(*raw));
                let (mut used, mut props) = (0u32, 0u32);
                let _ = EvtRender(None, event.0, RENDER_EVENT_XML, 0, None, &mut used, &mut props);
                if used == 0 {
                    continue;
                }
                let mut buf = vec![0u16; used as usize / 2 + 1];
                if EvtRender(
                    None,
                    event.0,
                    RENDER_EVENT_XML,
                    (buf.len() * 2) as u32,
                    Some(buf.as_mut_ptr().cast()),
                    &mut used,
                    &mut props,
                )
                .is_ok()
                {
                    let len = (used as usize / 2).min(buf.len());
                    out.push(String::from_utf16_lossy(&buf[..len]).trim_end_matches('\0').to_string());
                }
            }
        }
        out.truncate(max);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every Windows keeps the System log on and holds events in it.
    #[test]
    fn reads_whether_a_log_is_on_and_how_far_back_it_goes() {
        assert!(enabled("System").expect("System log"));
        let first = oldest("System").expect("System log").expect("an event");
        let newest = query("System", "*", 1).expect("System log");
        let (_, then) = pctools_core::boot::header(&first);
        let (_, now) = pctools_core::boot::header(&newest[0]);
        println!("System log from {then:?} to {now:?}");
        assert!(then.is_some() && then <= now);
        let missing = enabled("No-Such-Log/Operational").expect_err("no such log");
        assert_eq!(missing.to_string(), "this edition of Windows doesn't keep that log");
    }
}
