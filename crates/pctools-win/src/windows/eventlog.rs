//! Reads any event channel, including the newer per-component logs that
//! WMI's event class doesn't reach, as one XML string per event.

use anyhow::Result;
use windows::Win32::System::EventLog::{EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtRender};
use windows::core::HSTRING;

const QUERY_CHANNEL_PATH: u32 = 1;
const QUERY_REVERSE_DIRECTION: u32 = 0x200;
const RENDER_EVENT_XML: u32 = 1;

/// Closes an event handle when dropped.
struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from EvtQuery or EvtNext and is closed once.
        unsafe {
            let _ = EvtClose(self.0);
        }
    }
}

/// Newest first, at most `max` events matching the XPath `query`.
pub fn query(channel: &str, query: &str, max: usize) -> Result<Vec<String>> {
    // SAFETY: every handle is wrapped so it is closed; buffers are sized by
    // the first EvtRender call and the returned length is checked.
    unsafe {
        let results = Handle(
            EvtQuery(
                None,
                &HSTRING::from(channel),
                &HSTRING::from(query),
                QUERY_CHANNEL_PATH | QUERY_REVERSE_DIRECTION,
            )
            .map_err(|e| {
                // ERROR_EVT_CHANNEL_NOT_FOUND: Server and some trimmed editions never had it.
                if e.code().0 as u32 == 0x8007_3A9F {
                    anyhow::anyhow!("this edition of Windows doesn't keep that log")
                } else {
                    anyhow::Error::new(e).context(format!("could not open the {channel} log"))
                }
            })?,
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
