//! What is under a drive letter: the volume's own facts, and the disk it
//! sits on as the storage driver describes it. All of it reads without
//! administrator rights.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;

use pctools_core::drives::VolumeDetails;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceW, GetDriveTypeW, GetVolumeInformationW};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, DEVICE_TRIM_DESCRIPTOR, IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY,
    PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY,
    StorageDeviceProperty, StorageDeviceSeekPenaltyProperty, StorageDeviceTrimProperty,
};
use windows::core::HSTRING;

const FILE_VOLUME_IS_COMPRESSED: u32 = 0x8000;
const FILE_READ_ONLY_VOLUME: u32 = 0x0008_0000;

/// The volume opened for queries only: no read or write access is asked
/// for, which is why this works without administrator rights.
fn open(drive: &str) -> Option<File> {
    OpenOptions::new()
        .access_mode(0)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
        .open(format!(r"\\.\{drive}"))
        .ok()
}

fn ioctl(device: &File, code: u32, input: &[u8], output: &mut [u8]) -> Option<usize> {
    let mut returned = 0u32;
    // SAFETY: both buffers are valid for their stated lengths for the call.
    unsafe {
        DeviceIoControl(
            HANDLE(device.as_raw_handle()),
            code,
            (!input.is_empty()).then_some(input.as_ptr().cast()),
            input.len() as u32,
            Some(output.as_mut_ptr().cast()),
            output.len() as u32,
            Some(&mut returned),
            None,
        )
    }
    .ok()?;
    Some(returned as usize)
}

/// A storage property, into a buffer of `size` bytes.
fn property(device: &File, id: STORAGE_PROPERTY_ID, size: usize) -> Option<Vec<u8>> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: id,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    // SAFETY: a plain-old-data struct, read as bytes.
    let input = unsafe {
        std::slice::from_raw_parts(
            (&query as *const STORAGE_PROPERTY_QUERY).cast::<u8>(),
            size_of::<STORAGE_PROPERTY_QUERY>(),
        )
    };
    let mut out = vec![0u8; size];
    let n = ioctl(device, IOCTL_STORAGE_QUERY_PROPERTY, input, &mut out)?;
    out.truncate(n);
    Some(out)
}

/// Reads a plain-old-data struct from the start of `bytes`.
fn read<T: Copy>(bytes: &[u8]) -> Option<T> {
    // SAFETY: the length is checked and read_unaligned copies the bytes.
    (bytes.len() >= size_of::<T>()).then(|| unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

/// A NUL-terminated string at `offset`, trimmed; drivers pad with spaces.
fn text_at(bytes: &[u8], offset: u32) -> Option<String> {
    let start = offset as usize;
    if start == 0 || start >= bytes.len() {
        return None;
    }
    let end = bytes[start..].iter().position(|b| *b == 0).map_or(bytes.len(), |e| start + e);
    let s = String::from_utf8_lossy(&bytes[start..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn details(drive: &str) -> VolumeDetails {
    let drive = drive.trim_end_matches('\\').to_ascii_uppercase();
    let root = HSTRING::from(format!("{drive}\\"));
    let mut d = VolumeDetails {
        drive: drive.clone(),
        ..Default::default()
    };
    // SAFETY: plain Win32 calls with buffers sized for them.
    unsafe {
        d.kind = match GetDriveTypeW(&root) {
            2 => "Removable",
            3 => "Fixed",
            4 => "Network",
            5 => "CD/DVD",
            6 => "RAM disk",
            _ => "Unknown",
        }
        .into();
        let mut name = [0u16; 261];
        let mut fs = [0u16; 261];
        let (mut serial, mut flags) = (0u32, 0u32);
        if GetVolumeInformationW(&root, Some(&mut name), Some(&mut serial), None, Some(&mut flags), Some(&mut fs)).is_ok() {
            let s = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
            d.label = s(&name);
            d.file_system = s(&fs);
            d.volume_serial = Some(format!("{:04X}-{:04X}", serial >> 16, serial & 0xFFFF));
            d.compressed = flags & FILE_VOLUME_IS_COMPRESSED != 0;
            d.read_only = flags & FILE_READ_ONLY_VOLUME != 0;
        }
        let (mut sectors, mut bytes) = (0u32, 0u32);
        if GetDiskFreeSpaceW(&root, Some(&mut sectors), Some(&mut bytes), None, None).is_ok() && sectors > 0 {
            d.cluster_bytes = Some(sectors as u64 * bytes as u64);
        }
    }
    if let Some(device) = open(&drive) {
        if let Some(b) = property(&device, StorageDeviceSeekPenaltyProperty, 64)
            && let Some(p) = read::<DEVICE_SEEK_PENALTY_DESCRIPTOR>(&b)
        {
            d.seek_penalty = Some(p.IncursSeekPenalty);
        }
        if let Some(b) = property(&device, StorageDeviceTrimProperty, 64)
            && let Some(t) = read::<DEVICE_TRIM_DESCRIPTOR>(&b)
        {
            d.trim_enabled = Some(t.TrimEnabled);
        }
        if let Some(b) = property(&device, StorageDeviceProperty, 1024)
            && let Some(desc) = read::<STORAGE_DEVICE_DESCRIPTOR>(&b)
        {
            let vendor = text_at(&b, desc.VendorIdOffset);
            let product = text_at(&b, desc.ProductIdOffset);
            d.model = match (vendor, product) {
                (Some(v), Some(p)) if !p.starts_with(&v) => Some(format!("{v} {p}")),
                (_, Some(p)) => Some(p),
                (v, None) => v,
            };
            d.device_serial = text_at(&b, desc.SerialNumberOffset);
            d.bus = Some(crate::codes::bus_type(desc.BusType.0 as u16).to_string());
        }
        let mut number = [0u8; size_of::<STORAGE_DEVICE_NUMBER>()];
        if ioctl(&device, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], &mut number).is_some()
            && let Some(n) = read::<STORAGE_DEVICE_NUMBER>(&number)
        {
            d.disk_number = Some(n.DeviceNumber);
            d.partition_number = Some(n.PartitionNumber);
        }
    }
    let size = |name: &str| std::fs::metadata(format!("{drive}\\{name}")).ok().map(|m| m.len());
    d.holds_windows = std::path::Path::new(&format!("{drive}\\Windows\\System32")).is_dir();
    d.page_file = size("pagefile.sys");
    d.hibernation_file = size("hiberfil.sys");
    d.last_optimised = last_optimised(&drive);
    d
}

/// Windows' optimiser's last successful run on `drive`, from the
/// Application log (event 258).
fn last_optimised(drive: &str) -> Option<pctools_core::drives::Optimised> {
    let xpath = "*[System[Provider[@Name='Microsoft-Windows-Defrag' or @Name='defrag'] and EventID=258]]";
    let events = super::eventlog::query("Application", xpath, 200).ok()?;
    events
        .iter()
        .filter_map(|x| pctools_core::drives::parse_optimised(x, drive))
        .max_by_key(|o| o.time)
}
