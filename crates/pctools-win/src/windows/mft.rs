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
use windows::Win32::System::Ioctl::{
    FSCTL_GET_NTFS_FILE_RECORD, FSCTL_GET_NTFS_VOLUME_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, NTFS_VOLUME_DATA_BUFFER,
    READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0,
};
use windows::core::HSTRING;

/// Read size: big enough to keep a drive streaming, small enough that the
/// buffers in flight stay around 20 MB.
const CHUNK: u64 = 4 << 20;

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

/// One DeviceIoControl call; the bytes written to `output`.
fn ioctl(device: &File, code: u32, input: &[u8], output: &mut [u8]) -> io::Result<usize> {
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
    .map_err(io::Error::other)?;
    Ok(returned as usize)
}

fn as_bytes<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: plain-old-data structs from the windows crate, read as bytes.
    unsafe { std::slice::from_raw_parts((value as *const T).cast(), size_of::<T>()) }
}

/// The change journal's id and position, if the volume keeps one.
fn journal(device: &File) -> Option<USN_JOURNAL_DATA_V0> {
    let mut data = USN_JOURNAL_DATA_V0::default();
    // SAFETY: the output is a properly sized POD struct, written in place.
    let out = unsafe { std::slice::from_raw_parts_mut((&mut data as *mut USN_JOURNAL_DATA_V0).cast(), size_of::<USN_JOURNAL_DATA_V0>()) };
    ioctl(device, FSCTL_QUERY_USN_JOURNAL, &[], out).ok()?;
    Some(data)
}

/// One record as NTFS has it now, fix-up applied. `None` when the record
/// isn't in use any more (Windows then answers with an earlier one).
fn live_record(device: &File, number: u32, size: u64) -> io::Result<Option<Vec<u8>>> {
    let mut out = vec![0u8; 12 + size as usize];
    let n = ioctl(device, FSCTL_GET_NTFS_FILE_RECORD, &(number as i64).to_le_bytes(), &mut out)?;
    if n < 12 {
        return Ok(None);
    }
    let got = u64::from_le_bytes(out[..8].try_into().unwrap_or_default()) & 0xFFFF_FFFF_FFFF;
    let len = (u32::from_le_bytes(out[8..12].try_into().unwrap_or_default()) as usize).min(n - 12);
    if got != number as u64 {
        return Ok(None);
    }
    let mut record = out[12..12 + len].to_vec();
    ntfs::fix_live(&mut record);
    Ok(Some(record))
}

/// A drive's file table kept from the last scan, and how far into the
/// change journal it is up to date.
struct Cached {
    volume: String,
    table: Table,
    journal: u64,
    next_usn: i64,
}

static CACHE: Mutex<Vec<Cached>> = Mutex::new(Vec::new());

/// Whether the drive holding `path` was read this session, so a scan of
/// any folder on it is a quick catch-up rather than a full read.
pub fn cached(path: &Path) -> bool {
    let Ok(volume) = volume_of(path) else { return false };
    CACHE.lock().is_ok_and(|c| c.iter().any(|c| c.volume == volume))
}

/// More changes than this and reading the whole table again is quicker.
const MAX_CHANGES: usize = 200_000;

/// Brings a kept table up to date from the change journal: every file
/// touched since is read again from NTFS. `Ok(false)` when it can't be
/// (the journal was reset or has moved past what was kept).
fn catch_up(device: &File, c: &mut Cached, j: &USN_JOURNAL_DATA_V0, size: u64) -> io::Result<bool> {
    if j.UsnJournalID != c.journal || c.next_usn < j.FirstUsn {
        return Ok(false);
    }
    let mut usn = c.next_usn;
    let mut changed: Vec<u32> = Vec::new();
    let mut buf = vec![0u8; 256 * 1024];
    while usn < j.NextUsn {
        let request = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: usn,
            ReasonMask: u32::MAX,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: 0,
            UsnJournalID: j.UsnJournalID,
        };
        let n = ioctl(device, FSCTL_READ_USN_JOURNAL, as_bytes(&request), &mut buf)?;
        let Some((next, files)) = ntfs::parse_usn_block(&buf[..n]) else {
            break;
        };
        changed.extend(files);
        if next <= usn {
            break;
        }
        if changed.len() > MAX_CHANGES * 4 {
            return Ok(false);
        }
        usn = next;
    }
    changed.sort_unstable();
    changed.dedup();
    if changed.len() > MAX_CHANGES {
        return Ok(false);
    }
    let minimum = c.table.minimum_size();
    for base in changed {
        c.table.remove(base);
        let Some(record) = live_record(device, base, size)? else { continue };
        let Some(found) = ntfs::parse_fixed(&record, base, minimum) else {
            continue;
        };
        if found.base != base {
            continue; // an extension record; its base is in the list too
        }
        let Some(extensions) = ntfs::extension_records(&record, base) else {
            return Ok(false);
        };
        c.table.add(found);
        for ext in extensions {
            if let Some(r) = live_record(device, ext, size)?
                && let Some(f) = ntfs::parse_fixed(&r, ext, minimum)
            {
                c.table.add(f);
            }
        }
    }
    c.next_usn = usn;
    Ok(true)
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

/// The reads for the record stretches in `ranges` ((first, count) record
/// numbers): each stretch mapped onto the table's extents on the volume and
/// cut into chunks.
fn chunks(extents: &[(u64, u64)], cluster: u64, size: u64, ranges: &[(u64, u64)]) -> Vec<Chunk> {
    let mut out = Vec::new();
    for &(first, count) in ranges {
        let (mut at, end) = (first * size, (first + count) * size);
        let mut logical = 0u64;
        for &(lcn, clusters) in extents {
            let extent_end = logical + clusters * cluster;
            while at < end && at < extent_end {
                let n = CHUNK.min(end - at).min(extent_end - at);
                out.push(Chunk {
                    offset: lcn * cluster + (at - logical),
                    len: n,
                    first: at,
                });
                at += n;
            }
            logical = extent_end;
            if at >= end {
                break;
            }
        }
    }
    out
}

/// The bitmap of records in use, read from wherever it lives.
fn read_bitmap(device: &File, stream: &ntfs::Stream, cluster: u64, sector: u64) -> io::Result<Vec<u8>> {
    match stream {
        ntfs::Stream::Inline(bytes) => Ok(bytes.clone()),
        ntfs::Stream::OnDisk(extents, size) => {
            let mut out = Vec::with_capacity(*size as usize);
            for &(lcn, clusters) in extents {
                let mut buf = vec![0u8; (clusters * cluster).div_ceil(sector) as usize * sector as usize];
                read_at(device, &mut buf, lcn * cluster)?;
                out.extend_from_slice(&buf);
            }
            out.truncate(*size as usize);
            Ok(out)
        }
    }
}

pub fn scan(root: &Path, options: &ScanOptions, progress: &ScanProgress) -> io::Result<DiskUsage> {
    let started = Instant::now();
    let volume = volume_of(root)?;
    if file_system(&volume)? != "NTFS" {
        return Err(unsupported("not NTFS"));
    }
    let root_record = record_of(root)?;
    let device = OpenOptions::new().read(true).open(format!(r"\\.\{}", &volume[..2]))?;
    let data = volume_data(&device)?;
    // Where the journal stands before reading, so changes made while the
    // table is read are caught next time.
    let journal = journal(&device);

    // A drive read before in this session is only brought up to date.
    if let Some(j) = &journal
        && let Ok(mut cache) = CACHE.lock()
        && let Some(at) = cache
            .iter()
            .position(|c| c.volume == volume && c.table.minimum_size() == options.minimum_size)
    {
        progress.set_step("Updating from the change journal");
        if catch_up(&device, &mut cache[at], j, data.BytesPerFileRecordSegment as u64).unwrap_or(false) {
            let mut usage = cache[at].table.usage(root_record, root, options);
            usage.duration_ms = started.elapsed().as_millis() as u64;
            progress.files.store(usage.total_files, Ordering::Relaxed);
            progress.bytes.store(usage.total_bytes, Ordering::Relaxed);
            return Ok(usage);
        }
        cache.remove(at);
    }
    progress.set_step("Reading the drive's file table");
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
    let (extents, bitmap) = ntfs::table_layout(&mut first[..size as usize]).ok_or_else(|| unsupported("file table too fragmented"))?;
    let valid = data.MftValidDataLength as u64;
    let records = valid / size;
    if records > u32::MAX as u64 {
        return Err(unsupported("too many records"));
    }
    // Only stretches holding records in use are read. A table that once held
    // many more files than now is mostly free space; reading it is wasted time.
    let ranges = match bitmap.map(|b| read_bitmap(&device, &b, cluster, sector)) {
        Some(Ok(bits)) => ntfs::used_ranges(&bits, records, cluster / size, (1 << 20) / size),
        _ => vec![(0, records)],
    };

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
                        if let Some(f) = ntfs::parse_record_for(record, (first + i as u64) as u32, options.minimum_size) {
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
        for c in chunks(&extents, cluster, size, &ranges) {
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
    // Kept for the rest of the session: the next scan anywhere on this
    // drive only reads what changed. Two drives at most, to bound memory.
    if let (Some(j), false, Ok(mut cache)) = (journal, usage.cancelled, CACHE.lock()) {
        cache.retain(|c| c.volume != volume);
        if cache.len() >= 2 {
            cache.remove(0);
        }
        cache.push(Cached {
            volume,
            table,
            journal: j.UsnJournalID,
            next_usn: j.NextUsn,
        });
    }
    Ok(usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_follow_the_ranges_across_extents() {
        // 1024-byte records, 4096-byte clusters: extent one holds records
        // 0-4095, extent two 4096-6143.
        let ext = [(100, 1024), (5000, 512)];
        let all = chunks(&ext, 4096, 1024, &[(0, 6144)]);
        assert_eq!(all.iter().map(|c| c.len).sum::<u64>(), 6144 * 1024);
        assert_eq!((all[0].offset, all[0].first), (100 * 4096, 0));
        assert!(all.iter().all(|c| c.len <= CHUNK));
        // A stretch that crosses from the first extent into the second.
        let cross = chunks(&ext, 4096, 1024, &[(4092, 8)]);
        assert_eq!(cross.len(), 2);
        assert_eq!((cross[0].offset, cross[0].len), (100 * 4096 + 4092 * 1024, 4 * 1024));
        assert_eq!(
            (cross[1].offset, cross[1].first, cross[1].len),
            (5000 * 4096, 4096 * 1024, 4 * 1024)
        );
    }
}
