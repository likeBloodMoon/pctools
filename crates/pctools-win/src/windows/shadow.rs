//! How much space restore points take on a volume.

use anyhow::{Result, anyhow};
use serde::Deserialize;
use windows::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
use windows::core::HSTRING;

use super::query_in;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ShadowStorage {
    used_space: Option<u64>,
    max_space: Option<u64>,
    volume: Option<String>,
}

/// Bytes used by restore points on `drive` ("C:\"), and the limit.
pub(crate) fn storage(drive: &str) -> Result<(u64, Option<u64>)> {
    let mut name = [0u16; 64];
    // SAFETY: the buffer is writable and long enough for a volume GUID path.
    unsafe { GetVolumeNameForVolumeMountPointW(&HSTRING::from(drive), &mut name) }?;
    let name = String::from_utf16_lossy(&name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())]);
    let guid = name.find('{').map(|a| &name[a..]).and_then(|g| g.find('}').map(|b| &g[..=b]));
    let guid = guid.ok_or_else(|| anyhow!("no volume GUID for {drive}"))?.to_ascii_lowercase();
    let all: Vec<ShadowStorage> = query_in("ROOT\\CIMV2", "SELECT UsedSpace, MaxSpace, Volume FROM Win32_ShadowStorage")?;
    let mine = all
        .into_iter()
        .filter(|s| s.volume.as_deref().is_some_and(|v| v.to_ascii_lowercase().contains(&guid)));
    let (mut used, mut max) = (0, None);
    for s in mine {
        used += s.used_space.unwrap_or(0);
        max = s.max_space.or(max);
    }
    Ok((used, max))
}
