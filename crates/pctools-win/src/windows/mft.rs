//! Reads an NTFS drive's file table straight from the volume. Needs
//! administrator rights; the parsing and adding up is in
//! `pctools_core::ntfs`.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, mpsc};
use std::time::Instant;

use pctools_core::ntfs::{self, Table};
use pctools_core::usage::{DiskUsage, ScanOptions, ScanProgress};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle, GetVolumeInformationW, GetVolumePathNameW,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};
use windows::core::HSTRING;

/// Read size: big enough to keep a drive streaming, small enough that the
/// buffers in flight stay around 20 MB.
const CHUNK: u64 = 2 << 20;

fn unsupported(why: &str) -> io::Error {
    io::Error::new(ErrorKind::Unsupported, why.to_string())
}

fn wide(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
}

/// "C:\" for anything on C:. Folders that are themselves a mounted volume
/// aren't handled here.
fn volume_of(path: &Path) -> io::Result<String> {
    let mut buf = [0u16; 261];
    // SAFETY: the buffer is a valid, writable slice; Windows null-terminates.
    unsafe { GetVolumePathNameW(&HSTRING::from(path.as_os_str()), &mut buf) }.map_err(io::Error::other)?;
    let volume = wide(&buf);
    let letter = volume.len() == 3 && volume.ends_with(":\\") && volume.as_bytes()[0].is_ascii_alphabetic();
    letter.then_some(volume).ok_or_else(|| unsupported("not on a drive letter"))
}

fn file_system(volume: &str) -> io::Result<String> {
    let mut name = [0u16; 32];
    // SAFETY: optional out-parameters are None or valid buffers.
    unsafe { GetVolumeInformationW(&HSTRING::from(volume), None, None, None, None, Some(&mut name)) }.map_err(io::Error::other)?;
    Ok(wide(&name))
}

/// The file table record of a folder: the low 48 bits of its file ID.
fn record_of(path: &Path) -> io::Result<u32> {
    let folder = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for the call and `info` is writable.
    unsafe { GetFileInformationByHandle(HANDLE(folder.as_raw_handle()), &mut info) }.map_err(io::Error::other)?;
    let id = ((info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64) & 0xFFFF_FFFF_FFFF;
    u32::try_from(id).map_err(|_| unsupported("file ID out of range"))
}

fn volume_data(device: &File) -> io::Result<NTFS_VOLUME_DATA_BUFFER> {
    let mut data = NTFS_VOLUME_DATA_BUFFER::default();
    let mut returned = 0u32;
    // SAFETY: the output buffer is a properly sized, writable struct.
    unsafe {
        DeviceIoControl(
            HANDLE(device.as_raw_handle()),
            FSCTL_GET_NTFS_VOLUME_DATA,
            None,
            0,
            Some((&mut data as *mut NTFS_VOLUME_DATA_BUFFER).cast()),
            size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
            Some(&mut returned),
            None,
        )
    }
    .map_err(io::Error::other)?;
    Ok(data)
}

fn read_at(device: &File, buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    let mut done = 0;
    while done < buf.len() {
        match device.seek_read(&mut buf[done..], offset)? {
            0 => return Err(ErrorKind::UnexpectedEof.into()),
            n => {
                done += n;
                offset += n as u64;
            }
        }
    }
    Ok(())
}

/// One read: where on the volume, how many bytes, and the first record in it.
struct Chunk {
    offset: u64,
    len: u64,
    first: u64,
}

/// Splits the table's extents into reads, ending at the last valid record.
fn chunks(extents: &[(u64, u64)], cluster: u64, valid: u64) -> Vec<Chunk> {
    let (mut out, mut logical) = (Vec::new(), 0u64);
    for &(lcn, clusters) in extents {
        let (start, len) = (lcn * cluster, (clusters * cluster).min(valid.saturating_sub(logical)));
        let mut at = 0;
        while at < len {
            let n = CHUNK.min(len - at);
            out.push(Chunk {
                offset: start + at,
                len: n,
                first: logical + at,
            });
            at += n;
        }
        logical += clusters * cluster;
    }
    out
}

pub fn scan(root: &Path, options: &ScanOptions, progress: &ScanProgress) -> io::Result<DiskUsage> {
    let started = Instant::now();
    let volume = volume_of(root)?;
    if file_system(&volume)? != "NTFS" {
        return Err(unsupported("not NTFS"));
    }
    let root_record = record_of(root)?;
    progress.set_step("Reading the drive's file table");
    let device = OpenOptions::new().read(true).open(format!(r"\\.\{}", &volume[..2]))?;
    let data = volume_data(&device)?;
    let (cluster, size, sector) = (
        data.BytesPerCluster as u64,
        data.BytesPerFileRecordSegment as u64,
        (data.BytesPerSector as u64).max(512),
    );
    // Clusters smaller than a record would let records straddle extents.
    if size == 0 || cluster < size || !cluster.is_multiple_of(size) {
        return Err(unsupported("unusual cluster size"));
    }
    let mut first = vec![0u8; size.max(sector) as usize];
    read_at(&device, &mut first, data.MftStartLcn as u64 * cluster)?;
    let extents = ntfs::table_extents(&mut first[..size as usize]).ok_or_else(|| unsupported("file table too fragmented"))?;
    let valid = data.MftValidDataLength as u64;
    if valid / size > u32::MAX as u64 {
        return Err(unsupported("too many records"));
    }

    let table = Mutex::new(Table::new((valid / size) as usize, options.minimum_size));
    let workers = options.threads.clamp(1, 8);
    let (send, receive) = mpsc::sync_channel::<(u64, Vec<u8>)>(workers);
    let receive = Mutex::new(receive);
    let size_us = size as usize;

    let read = std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let next = receive.lock().map_err(|_| ()).and_then(|r| r.recv().map_err(|_| ()));
                    let Ok((first, mut buf)) = next else { break };
                    let records = buf.len() / size_us;
                    let mut found = Vec::with_capacity(records);
                    let (mut files, mut bytes) = (0, 0);
                    for (i, record) in buf.chunks_exact_mut(size_us).enumerate() {
                        if let Some(f) = ntfs::parse_record(record, (first + i as u64) as u32) {
                            if f.base == f.number && !f.is_dir {
                                files += 1;
                                bytes += f.size.unwrap_or(0);
                            }
                            found.push(f);
                        }
                    }
                    progress.files.fetch_add(files, Ordering::Relaxed);
                    progress.bytes.fetch_add(bytes, Ordering::Relaxed);
                    if let Ok(mut t) = table.lock() {
                        found.into_iter().for_each(|f| t.add(f));
                    }
                }
            });
        }
        // Reading stays on this thread, in order, so the drive streams.
        let send = send;
        for c in chunks(&extents, cluster, valid) {
            if progress.cancel.load(Ordering::Relaxed) {
                break;
            }
            let mut buf = vec![0u8; c.len.div_ceil(sector) as usize * sector as usize];
            read_at(&device, &mut buf, c.offset)?;
            buf.truncate((c.len / size * size) as usize);
            if send.send((c.first / size, buf)).is_err() {
                break;
            }
        }
        Ok::<(), io::Error>(())
    });
    read?;

    let table = table.into_inner().map_err(|_| io::Error::other("a worker panicked"))?;
    let mut usage = table.usage(root_record, root, options);
    usage.cancelled = progress.cancel.load(Ordering::Relaxed);
    usage.duration_ms = started.elapsed().as_millis() as u64;
    Ok(usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_cover_the_extents_and_stop_at_valid_data() {
        let c = chunks(&[(100, 1024), (5000, 512)], 4096, 5 << 20);
        let total: u64 = c.iter().map(|c| c.len).sum();
        assert_eq!(total, 5 << 20);
        assert_eq!((c[0].offset, c[0].first), (100 * 4096, 0));
        assert_eq!((c[2].offset, c[2].first), (5000 * 4096, 4 << 20));
    }
}
