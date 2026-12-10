//! Reads an NTFS volume's file table (the MFT) and turns it into the same
//! storage report the folder walk makes.
//!
//! Every file and folder on NTFS has a record in one table, with its name,
//! its parent folder and its size. Reading that table front to back is one
//! long sequential read, where the folder walk asks Windows about each
//! folder in turn, so a whole drive takes seconds instead of minutes. This
//! module is the pure part: it parses records and adds them up. Reading the
//! raw volume is in pctools-win.
//!
//! Sizes are the logical size of each file's main data stream, the same
//! number Explorer and the folder walk show. A file with several hard links
//! is counted once: under the first of its names inside the folder being
//! scanned, so System32's links into the component store count in System32
//! when that's what you scan, and once on the whole drive.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::usage::{DiskUsage, ScanOptions, Source, UsageEntry};

/// The volume's root folder is always record 5.
pub const ROOT: u32 = 5;

/// NTFS protects each 512-byte stride of a record against torn writes.
const STRIDE: usize = 512;
const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_END: u32 = 0xFFFF_FFFF;
const DOS_NAMESPACE: u8 = 2;
const REFERENCE_MASK: u64 = 0xFFFF_FFFF_FFFF;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Puts back the two bytes NTFS swapped out at the end of every stride.
/// False when a stride doesn't carry the record's sequence number, which
/// means the record was half written or isn't a record at all.
pub fn apply_fixup(record: &mut [u8]) -> bool {
    let (Some(at), Some(count)) = (u16_at(record, 4), u16_at(record, 6)) else {
        return false;
    };
    let (at, count) = (at as usize, count as usize);
    if count < 2 || at + count * 2 > record.len() || (count - 1) * STRIDE > record.len() {
        return false;
    }
    let check = [record[at], record[at + 1]];
    for i in 1..count {
        let end = i * STRIDE;
        if record[end - 2..end] != check {
            return false;
        }
        record[end - 2] = record[at + 2 * i];
        record[end - 1] = record[at + 2 * i + 1];
    }
    true
}

/// What one in-use record says about its file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FileRecord {
    pub number: u32,
    /// The record this one belongs to: its own number, or the base record
    /// when the file's attributes didn't fit in one record.
    pub base: u32,
    pub is_dir: bool,
    /// Parent folder's record and the file's name.
    pub name: Option<(u32, String)>,
    /// Further hard links to the same file, in other folders or by other
    /// names.
    pub links: Vec<(u32, String)>,
    /// Logical size of the main data stream, when this record holds it.
    pub size: Option<u64>,
}

/// The attributes in a record whose fix-up is already applied.
fn attributes(record: &[u8]) -> impl Iterator<Item = &[u8]> {
    let end = u32_at(record, 0x18).map_or(0, |n| (n as usize).min(record.len()));
    let mut at = u16_at(record, 0x14).map_or(end, |n| n as usize);
    std::iter::from_fn(move || {
        let kind = u32_at(record, at)?;
        let len = u32_at(record, at + 4)? as usize;
        if kind == ATTR_END || len < 16 || at + len > end {
            return None;
        }
        let attribute = &record[at..at + len];
        at += len;
        Some(attribute)
    })
}

/// A resident attribute's value.
fn value(attribute: &[u8]) -> Option<&[u8]> {
    if attribute[8] != 0 {
        return None;
    }
    let len = u32_at(attribute, 0x10)? as usize;
    let at = u16_at(attribute, 0x14)? as usize;
    attribute.get(at..at + len)
}

/// Parses one record in place. `None` for a free slot, a damaged record or
/// anything that isn't a file record.
pub fn parse_record(record: &mut [u8], number: u32) -> Option<FileRecord> {
    parse_record_for(record, number, 0)
}

/// Like [`parse_record`], but a file under `minimum_size` keeps its
/// parents and not its names: a report never prints those, and decoding a
/// million names that are thrown away is most of the parsing time.
pub fn parse_record_for(record: &mut [u8], number: u32, minimum_size: u64) -> Option<FileRecord> {
    if record.get(..4)? != b"FILE" || !apply_fixup(record) {
        return None;
    }
    parse_fixed(record, number, minimum_size)
}

/// Parses a record whose fix-up is already applied.
pub fn parse_fixed(record: &[u8], number: u32, minimum_size: u64) -> Option<FileRecord> {
    if record.get(..4)? != b"FILE" {
        return None;
    }
    let flags = u16_at(record, 0x16)?;
    if flags & 1 == 0 {
        return None;
    }
    let base = u64_at(record, 0x20)? & REFERENCE_MASK;
    let mut found = FileRecord {
        number,
        base: if base == 0 { number } else { u32::try_from(base).ok()? },
        is_dir: flags & 2 != 0,
        ..FileRecord::default()
    };
    // Sizes first: whether names are worth decoding depends on them.
    for attribute in attributes(record) {
        if u32_at(attribute, 0)? == ATTR_DATA && attribute[9] == 0 {
            if attribute[8] == 0 {
                found.size = value(attribute).map(|v| v.len() as u64);
            } else if u64_at(attribute, 0x10) == Some(0) {
                // Only the first piece of a split stream carries the sizes.
                found.size = u64_at(attribute, 0x30);
            }
        }
    }
    let names = found.is_dir || found.base != number || found.size.is_none_or(|s| s >= minimum_size);
    let mut short = None;
    for attribute in attributes(record) {
        if u32_at(attribute, 0)? != ATTR_FILE_NAME {
            continue;
        }
        let Some(v) = value(attribute) else { continue };
        let (Some(parent), Some(&len), Some(&space)) = (u64_at(v, 0), v.get(0x40), v.get(0x41)) else {
            continue;
        };
        let Some(raw) = v.get(0x42..0x42 + len as usize * 2) else {
            continue;
        };
        let Ok(parent) = u32::try_from(parent & REFERENCE_MASK) else {
            continue;
        };
        let text = if names {
            String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
        } else {
            String::new()
        };
        let name = (parent, text);
        // The short 8.3 alias only stands in when there's no long name.
        if space == DOS_NAMESPACE {
            short.get_or_insert(name);
        } else if found.name.is_none() {
            found.name = Some(name);
        } else {
            found.links.push(name);
        }
    }
    if found.name.is_none() {
        found.name = short;
    }
    Some(found)
}

/// A record read through Windows (FSCTL_GET_NTFS_FILE_RECORD) may or may
/// not have its fix-up applied already. Leaves it applied either way.
pub fn fix_live(record: &mut [u8]) {
    let mut copy = record.to_vec();
    if apply_fixup(&mut copy) {
        record.copy_from_slice(&copy);
    }
}

/// The other records a file's attributes spill into, from its resident
/// attribute list. `None` when the list itself is too big to sit in the
/// record (then the caller re-reads the whole table).
pub fn extension_records(record: &[u8], base: u32) -> Option<Vec<u32>> {
    const ATTR_LIST: u32 = 0x20;
    let mut out = Vec::new();
    for attribute in attributes(record) {
        if u32_at(attribute, 0)? != ATTR_LIST {
            continue;
        }
        let list = value(attribute)?;
        let mut at = 0;
        while at + 26 <= list.len() {
            let len = u16_at(list, at + 4)? as usize;
            let reference = u64_at(list, at + 16)? & REFERENCE_MASK;
            if let Ok(r) = u32::try_from(reference)
                && r != base
                && !out.contains(&r)
            {
                out.push(r);
            }
            if len == 0 {
                break;
            }
            at += len;
        }
    }
    Some(out)
}

/// The files a block of change journal output names, and where to carry
/// on reading. The block starts with the next USN, then USN_RECORD_V2 or
/// V3 entries.
pub fn parse_usn_block(block: &[u8]) -> Option<(i64, Vec<u32>)> {
    let next = i64::from_le_bytes(block.get(..8)?.try_into().ok()?);
    let mut files = Vec::new();
    let mut at = 8;
    while at + 16 <= block.len() {
        let len = u32_at(block, at)? as usize;
        if len < 16 || at + len > block.len() {
            break;
        }
        // V2 and V3 both start the file id at offset 8; V3's is 128 bits,
        // with the NTFS file reference in its low 64.
        let reference = u64_at(block, at + 8)? & REFERENCE_MASK;
        if let Ok(r) = u32::try_from(reference) {
            files.push(r);
        }
        at += len;
    }
    Some((next, files))
}

/// One run of a non-resident stream: where it starts on the volume (in
/// clusters) and how long it is. `None` for a sparse run, which has no
/// clusters behind it.
pub type Run = (Option<u64>, u64);

/// Decodes a run list: each entry is a header byte giving how many bytes
/// hold the length and the start, and the start is relative to the one
/// before.
pub fn data_runs(mut list: &[u8]) -> Option<Vec<Run>> {
    let mut runs = Vec::new();
    let mut lcn: i64 = 0;
    while let Some(&header) = list.first() {
        if header == 0 {
            break;
        }
        let (len_size, start_size) = ((header & 0xF) as usize, (header >> 4) as usize);
        if len_size == 0 || len_size > 8 || start_size > 8 || list.len() < 1 + len_size + start_size {
            return None;
        }
        let len = list[1..1 + len_size].iter().rev().fold(0u64, |n, &b| n << 8 | b as u64);
        if start_size == 0 {
            runs.push((None, len));
        } else {
            let bytes = &list[1 + len_size..1 + len_size + start_size];
            let mut delta = bytes.iter().rev().fold(0i64, |n, &b| n << 8 | b as i64);
            let unused = 64 - 8 * start_size as u32;
            if unused > 0 {
                delta = delta << unused >> unused; // sign-extend
            }
            lcn = lcn.checked_add(delta).filter(|n| *n >= 0)?;
            runs.push((Some(lcn as u64), len));
        }
        list = &list[1 + len_size + start_size..];
    }
    Some(runs)
}

/// A stream of the file table's own record: where it lies and how long it is.
#[derive(Debug, Clone, PartialEq)]
pub enum Stream {
    /// (first cluster, clusters) runs, and the stream's length in bytes.
    OnDisk(Vec<(u64, u64)>, u64),
    /// Small enough to sit inside the record.
    Inline(Vec<u8>),
}

const ATTR_BITMAP: u32 = 0xB0;

fn stream(record0: &[u8], kind: u32) -> Option<Stream> {
    for attribute in attributes(record0) {
        if u32_at(attribute, 0)? != kind || attribute[9] != 0 {
            continue;
        }
        if attribute[8] == 0 {
            return value(attribute).map(|v| Stream::Inline(v.to_vec()));
        }
        if u64_at(attribute, 0x10)? != 0 {
            return None;
        }
        let clusters = u64_at(attribute, 0x18)?.checked_add(1)?;
        let runs = data_runs(attribute.get(u16_at(attribute, 0x20)? as usize..)?)?;
        let extents: Vec<(u64, u64)> = runs.into_iter().map(|(lcn, len)| Some((lcn?, len))).collect::<Option<_>>()?;
        // A run list that continues in another record can't be followed here.
        return (extents.iter().map(|e| e.1).sum::<u64>() == clusters)
            .then(|| Stream::OnDisk(extents, u64_at(attribute, 0x30).unwrap_or(0)));
    }
    None
}

/// The table's data extents and, if it could be found, its bitmap.
pub type Layout = (Vec<(u64, u64)>, Option<Stream>);

/// The file table's data and its bitmap of records in use, from its own
/// record (record 0). `None` when the table is so fragmented that its run
/// list continues in another record; the caller then falls back to the walk.
pub fn table_layout(record0: &mut [u8]) -> Option<Layout> {
    if record0.get(..4)? != b"FILE" || !apply_fixup(record0) {
        return None;
    }
    let Stream::OnDisk(data, _) = stream(record0, ATTR_DATA)? else {
        return None;
    };
    Some((data, stream(record0, ATTR_BITMAP)))
}

/// Where the file table itself lies on the volume (see [`table_layout`]).
pub fn table_extents(record0: &mut [u8]) -> Option<Vec<(u64, u64)>> {
    table_layout(record0).map(|(data, _)| data)
}

/// Stretches of record numbers worth reading: (first, count). Free records
/// are skipped, but gaps up to `gap` records are read through rather than
/// split into many small reads, and every stretch starts on a multiple of
/// `align` records so reads stay aligned to the disk's sectors.
pub fn used_ranges(bitmap: &[u8], records: u64, align: u64, gap: u64) -> Vec<(u64, u64)> {
    let align = align.max(1);
    let used = |r: u64| bitmap.get((r / 8) as usize).is_some_and(|b| b & (1 << (r % 8)) != 0);
    let mut out: Vec<(u64, u64)> = Vec::new();
    let mut r = 0;
    while r < records {
        // Skip whole free bytes quickly.
        if r % 8 == 0 && bitmap.get((r / 8) as usize) == Some(&0) {
            r += 8;
            continue;
        }
        if used(r) {
            match out.last_mut() {
                Some(last) if r - (last.0 + last.1) <= gap => last.1 = r + 1 - last.0,
                _ => {
                    let start = r / align * align;
                    match out.last_mut() {
                        Some(last) if start <= last.0 + last.1 => last.1 = r + 1 - last.0,
                        _ => out.push((start, r + 1 - start)),
                    }
                }
            }
        }
        r += 1;
    }
    for range in &mut out {
        range.1 = range.1.min(records - range.0);
    }
    out
}

#[derive(Debug, Clone, Copy, Default)]
struct Entry {
    parent: u32,
    size: u64,
    flags: u8,
}

const IN_USE: u8 = 1;
const DIR: u8 = 2;
const NAMED: u8 = 4;
const SIZED: u8 = 8;

/// A further name of a file: its folder, and the name when it's kept.
type Link = (u32, Option<Box<str>>);

/// Every file on the volume, by record number. Names are kept only for
/// folders and large files, the only ones a report ever prints.
#[derive(Debug, Default)]
pub struct Table {
    entries: Vec<Entry>,
    names: HashMap<u32, Box<str>>,
    /// Hard links beyond each file's first name: file, folder, and the name
    /// when the file is large enough to be listed.
    links: HashMap<u32, Vec<Link>>,
    minimum_size: u64,
}

const UNKNOWN: u32 = u32::MAX;
const OUTSIDE: u32 = u32::MAX - 1;
const AT_ROOT: u32 = u32::MAX - 2;

impl Table {
    pub fn new(records: usize, minimum_size: u64) -> Self {
        Self {
            entries: Vec::with_capacity(records),
            names: HashMap::new(),
            links: HashMap::new(),
            minimum_size,
        }
    }

    pub fn add(&mut self, record: FileRecord) {
        let i = record.base as usize;
        if i >= self.entries.len() {
            self.entries.resize(i + 1, Entry::default());
        }
        let e = &mut self.entries[i];
        if record.base == record.number {
            e.flags |= IN_USE;
            if record.is_dir {
                e.flags |= DIR;
            }
        }
        if let Some(size) = record.size
            && e.flags & SIZED == 0
        {
            e.size = size;
            e.flags |= SIZED;
        }
        let keep = record.is_dir || record.size.is_none_or(|s| s >= self.minimum_size);
        let mut names = record.name.into_iter().chain(record.links);
        if e.flags & NAMED == 0
            && let Some((parent, name)) = names.next()
        {
            e.parent = parent;
            e.flags |= NAMED;
            if keep {
                self.names.insert(record.base, name.into_boxed_str());
            }
        }
        for (parent, name) in names {
            self.links
                .entry(record.base)
                .or_default()
                .push((parent, keep.then(|| name.into_boxed_str())));
        }
    }

    /// Forgets everything known about file `base`, before its records are
    /// added again after a change, or for good after a deletion.
    pub fn remove(&mut self, base: u32) {
        if let Some(e) = self.entries.get_mut(base as usize) {
            *e = Entry::default();
        }
        self.names.remove(&base);
        self.links.remove(&base);
    }

    /// The smallest file whose name this table keeps.
    pub fn minimum_size(&self) -> u64 {
        self.minimum_size
    }

    /// Record slots seen so far.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn folder(&self, i: u32) -> Option<&Entry> {
        self.entries
            .get(i as usize)
            .filter(|e| e.flags & (IN_USE | NAMED | DIR) == IN_USE | NAMED | DIR)
    }

    /// Which folder directly under `root` holds folder `start`: the folder
    /// itself, `AT_ROOT` for the root, or `OUTSIDE`.
    fn top(&self, memo: &mut [u32], start: u32, root: u32) -> u32 {
        if start == root {
            return AT_ROOT;
        }
        let mut chain = Vec::new();
        let mut at = start;
        let result = loop {
            if at == root {
                break *chain.last().unwrap_or(&OUTSIDE);
            }
            match memo.get(at as usize) {
                Some(&m) if m != UNKNOWN => break m,
                None => break OUTSIDE,
                _ => {}
            }
            // The volume root's parent is itself; deeper than any real
            // path means a loop in damaged records.
            let Some(e) = self.folder(at).filter(|_| at != ROOT && chain.len() < 4096) else {
                break OUTSIDE;
            };
            chain.push(at);
            at = e.parent;
        };
        for c in chain {
            memo[c as usize] = result;
        }
        result
    }

    /// The path of `record` through folder `parent` (its own, or one of its
    /// hard links') and `name`.
    fn file_path(&self, parent: u32, name: Option<&str>, root: u32, root_path: &Path) -> PathBuf {
        let mut path = if parent == root {
            root_path.to_path_buf()
        } else {
            self.path(parent, root, root_path)
        };
        path.push(name.unwrap_or("?"));
        path
    }

    fn path(&self, record: u32, root: u32, root_path: &Path) -> PathBuf {
        let mut names = Vec::new();
        let mut at = record;
        while at != root && names.len() < 4096 {
            names.push(self.names.get(&at).map_or("?", |n| n));
            match self.entries.get(at as usize) {
                Some(e) => at = e.parent,
                None => break,
            }
        }
        let mut path = root_path.to_path_buf();
        path.extend(names.iter().rev());
        path
    }

    /// The storage report for the folder with record `root`.
    pub fn usage(&self, root: u32, root_path: &Path, options: &ScanOptions) -> DiskUsage {
        let mut memo = vec![UNKNOWN; self.entries.len()];
        let mut by_top: HashMap<u32, (u64, u64)> = HashMap::new();
        let mut large: Vec<(u64, u32, u32, Option<&str>)> = Vec::new();
        let (mut total_bytes, mut total_files) = (0u64, 0u64);
        for (i, e) in self.entries.iter().enumerate() {
            if e.flags & (IN_USE | NAMED | DIR) != IN_USE | NAMED {
                continue;
            }
            let i = i as u32;
            // The first name inside the scanned folder decides where the
            // file counts; a file with none there isn't counted.
            let others = self.links.get(&i).into_iter().flatten();
            let names = std::iter::once((e.parent, self.names.get(&i).map(|n| &**n)))
                .chain(others.map(|(parent, name)| (*parent, name.as_deref())));
            let Some((top, parent, name)) = names
                .map(|(parent, name)| (self.top(&mut memo, parent, root), parent, name))
                .find(|(top, ..)| *top != OUTSIDE)
            else {
                continue;
            };
            total_bytes += e.size;
            total_files += 1;
            if top != AT_ROOT {
                let t = by_top.entry(top).or_default();
                t.0 += e.size;
                t.1 += 1;
            }
            if e.size >= options.minimum_size {
                large.push((e.size, i, parent, name));
            }
        }
        large.sort_by_key(|&(size, i, ..)| (std::cmp::Reverse(size), i));
        large.truncate(options.top);
        let mut usage = DiskUsage {
            root: root_path.to_path_buf(),
            total_bytes,
            total_files,
            largest_folders: by_top
                .into_iter()
                .filter(|(_, (bytes, _))| *bytes >= options.minimum_size)
                .map(|(top, (size, files))| UsageEntry {
                    path: self.path(top, root, root_path),
                    size,
                    file_count: Some(files),
                })
                .collect(),
            largest_files: large
                .into_iter()
                .map(|(size, _, parent, name)| UsageEntry {
                    path: self.file_path(parent, name, root, root_path),
                    size,
                    file_count: None,
                })
                .collect(),
            skipped_folders: 0,
            cancelled: false,
            duration_ms: 0,
            source: Source::FileTable,
            growth: None,
        };
        usage
            .largest_folders
            .sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
        usage.largest_folders.truncate(options.top);
        usage
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SIZE: usize = 1024;
    const MB: u64 = 1024 * 1024;

    fn attr(kind: u32, body: Vec<u8>) -> Vec<u8> {
        let mut a = body;
        while !a.len().is_multiple_of(8) {
            a.push(0);
        }
        a[0..4].copy_from_slice(&kind.to_le_bytes());
        let len = a.len() as u32;
        a[4..8].copy_from_slice(&len.to_le_bytes());
        a
    }

    fn resident(kind: u32, value: &[u8]) -> Vec<u8> {
        let mut a = vec![0u8; 0x18];
        a[0x10..0x14].copy_from_slice(&(value.len() as u32).to_le_bytes());
        a[0x14..0x16].copy_from_slice(&0x18u16.to_le_bytes());
        a.extend_from_slice(value);
        attr(kind, a)
    }

    pub(crate) fn file_name(parent: u32, name: &str, namespace: u8) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut v = vec![0u8; 0x42];
        v[0..8].copy_from_slice(&(parent as u64 | 7 << 48).to_le_bytes());
        v[0x40] = units.len() as u8;
        v[0x41] = namespace;
        for u in units {
            v.extend_from_slice(&u.to_le_bytes());
        }
        resident(ATTR_FILE_NAME, &v)
    }

    pub(crate) fn big_data(size: u64, start_vcn: u64, runs: &[u8]) -> Vec<u8> {
        let mut a = vec![0u8; 0x40];
        a[8] = 1;
        a[0x10..0x18].copy_from_slice(&start_vcn.to_le_bytes());
        let clusters: u64 = data_runs(runs).map_or(0, |r| r.iter().map(|r| r.1).sum());
        a[0x18..0x20].copy_from_slice(&clusters.saturating_sub(1).to_le_bytes());
        a[0x20..0x22].copy_from_slice(&0x40u16.to_le_bytes());
        a[0x30..0x38].copy_from_slice(&size.to_le_bytes());
        a.extend_from_slice(runs);
        a.push(0);
        attr(ATTR_DATA, a)
    }

    /// A record as it sits on disk, fix-up applied.
    pub(crate) fn record(flags: u16, base: u32, attrs: &[Vec<u8>]) -> Vec<u8> {
        let mut r = vec![0u8; SIZE];
        r[0..4].copy_from_slice(b"FILE");
        r[4..6].copy_from_slice(&0x30u16.to_le_bytes());
        r[6..8].copy_from_slice(&3u16.to_le_bytes());
        r[0x14..0x16].copy_from_slice(&0x38u16.to_le_bytes());
        r[0x16..0x18].copy_from_slice(&flags.to_le_bytes());
        r[0x20..0x28].copy_from_slice(&(base as u64).to_le_bytes());
        let mut at = 0x38;
        for a in attrs {
            r[at..at + a.len()].copy_from_slice(a);
            at += a.len();
        }
        r[at..at + 4].copy_from_slice(&ATTR_END.to_le_bytes());
        r[0x18..0x1C].copy_from_slice(&(at as u32 + 8).to_le_bytes());
        // Sequence number 0x0A0B, and the real stride ends saved after it.
        r[0x30..0x32].copy_from_slice(&[0x0B, 0x0A]);
        for i in 1..3 {
            let end = i * STRIDE;
            r[0x30 + 2 * i] = r[end - 2];
            r[0x31 + 2 * i] = r[end - 1];
            r[end - 2..end].copy_from_slice(&[0x0B, 0x0A]);
        }
        r
    }

    fn file(parent: u32, name: &str, size: u64) -> Vec<u8> {
        record(1, 0, &[file_name(parent, name, 1), big_data(size, 0, &[0x11, 0x01, 0x10])])
    }

    fn dir(parent: u32, name: &str) -> Vec<u8> {
        record(3, 0, &[file_name(parent, name, 3)])
    }

    #[test]
    fn fixup_restores_and_catches_torn_records() {
        let mut r = record(1, 0, &[resident(ATTR_DATA, &[1; 600])]);
        let mut torn = r.clone();
        assert!(apply_fixup(&mut r));
        assert_eq!(r[510..512], [1, 1]); // inside the value, put back
        torn[1022] ^= 0xFF;
        assert!(!apply_fixup(&mut torn));
    }

    #[test]
    fn records_give_name_size_and_kind() {
        let mut r = record(
            1,
            0,
            &[
                file_name(40, "LONGNA~1.TXT", 2),
                file_name(40, "Long name.txt", 1),
                resident(ATTR_DATA, b"hello"),
            ],
        );
        let f = parse_record(&mut r, 77).unwrap();
        assert_eq!(f.name, Some((40, "Long name.txt".into())));
        assert_eq!((f.size, f.is_dir, f.base), (Some(5), false, 77));

        let mut big = record(
            1,
            0,
            &[file_name(5, "disk.vhdx", 1), big_data(60 * MB, 0, &[0x21, 0x10, 0x00, 0x01])],
        );
        assert_eq!(parse_record(&mut big, 9).unwrap().size, Some(60 * MB));

        let mut folder = dir(5, "Users");
        assert!(parse_record(&mut folder, 30).unwrap().is_dir);

        // An extension record belongs to its base, and a later piece of a
        // split stream says nothing about the size.
        let mut ext = record(1, 30, &[big_data(1, 16, &[0x11, 0x01, 0x10])]);
        let e = parse_record(&mut ext, 31).unwrap();
        assert_eq!((e.base, e.size), (30, None));

        let mut free = record(0, 0, &[]);
        assert_eq!(parse_record(&mut free, 3), None);
        assert_eq!(parse_record(&mut [0u8; 1024], 3), None);
    }

    #[test]
    fn run_lists_decode_relative_and_sparse_runs() {
        // 0x10 clusters at 0x100, 8 sparse, then 4 at 0x100 - 0x10 = 0xF0.
        let runs = data_runs(&[0x21, 0x10, 0x00, 0x01, 0x01, 0x08, 0x11, 0x04, 0xF0, 0x00]).unwrap();
        assert_eq!(runs, vec![(Some(0x100), 0x10), (None, 8), (Some(0xF0), 4)]);
        assert_eq!(data_runs(&[0x11, 0x01]), None);
        assert_eq!(data_runs(&[0x11, 0x01, 0xFF]), None); // before the volume starts
    }

    #[test]
    fn used_ranges_skip_free_records_and_merge_small_gaps() {
        // Records 0-2 used, 3-99 free, 100-101 used, 104 used, rest free.
        let mut bitmap = vec![0u8; 32];
        for r in [0u64, 1, 2, 100, 101, 104] {
            bitmap[(r / 8) as usize] |= 1 << (r % 8);
        }
        assert_eq!(used_ranges(&bitmap, 256, 4, 8), vec![(0, 3), (100, 5)]);
        // Aligned to 64 records, the second stretch starts at 64.
        assert_eq!(used_ranges(&bitmap, 256, 64, 8), vec![(0, 3), (64, 41)]);
        // A huge gap allowance reads straight through.
        assert_eq!(used_ranges(&bitmap, 256, 1, 1000), vec![(0, 105)]);
        assert_eq!(used_ranges(&[0; 4], 32, 1, 8), Vec::<(u64, u64)>::new());
        // Never past the last record.
        assert_eq!(used_ranges(&[0xFF], 5, 4, 8), vec![(0, 5)]);
    }

    #[test]
    fn change_journal_blocks_name_their_files() {
        let mut block = 4242i64.to_le_bytes().to_vec();
        for reference in [77u64 | 3 << 48, 90] {
            let mut rec = vec![0u8; 64];
            rec[0..4].copy_from_slice(&64u32.to_le_bytes());
            rec[4..6].copy_from_slice(&2u16.to_le_bytes());
            rec[8..16].copy_from_slice(&reference.to_le_bytes());
            block.extend(rec);
        }
        assert_eq!(parse_usn_block(&block), Some((4242, vec![77, 90])));
        assert_eq!(parse_usn_block(&4242i64.to_le_bytes()), Some((4242, vec![])));
    }

    #[test]
    fn records_already_fixed_up_still_parse() {
        let mut r = record(1, 0, &[file_name(5, "x.bin", 1), big_data(30 * MB, 0, &[0x11, 0x01, 0x10])]);
        assert!(apply_fixup(&mut r));
        fix_live(&mut r);
        let f = parse_fixed(&r, 12, 0).unwrap();
        assert_eq!((f.name, f.size), (Some((5, "x.bin".into())), Some(30 * MB)));
        let mut fresh = record(1, 0, &[file_name(5, "y.bin", 1)]);
        fix_live(&mut fresh);
        assert_eq!(parse_fixed(&fresh, 13, 0).unwrap().name, Some((5, "y.bin".into())));
    }

    #[test]
    fn a_changed_file_replaces_what_was_known() {
        let mut t = sample();
        t.remove(40);
        let mut r = file(30, "game.iso", 5 * MB);
        t.add(parse_record(&mut r, 40).unwrap());
        let u = t.usage(ROOT, Path::new("C:\\"), &ScanOptions::default());
        assert_eq!(u.total_bytes, 340 * MB + 2);
        t.remove(42);
        let u = t.usage(ROOT, Path::new("C:\\"), &ScanOptions::default());
        assert_eq!((u.total_files, u.total_bytes), (4, 320 * MB + 2));
    }

    #[test]
    fn small_files_keep_parents_but_not_names() {
        let mut r = record(1, 0, &[file_name(40, "tiny.txt", 1), resident(ATTR_DATA, b"x")]);
        let f = parse_record_for(&mut r, 9, 1024).unwrap();
        assert_eq!(f.name, Some((40, String::new())));
        let mut big = record(1, 0, &[file_name(40, "big.bin", 1), big_data(10 * MB, 0, &[0x11, 0x01, 0x10])]);
        assert_eq!(parse_record_for(&mut big, 9, 1024).unwrap().name, Some((40, "big.bin".into())));
        let mut folder = dir(5, "Users");
        assert_eq!(parse_record_for(&mut folder, 30, u64::MAX).unwrap().name, Some((5, "Users".into())));
    }

    #[test]
    fn the_table_finds_its_own_extents() {
        let mut r0 = record(
            1,
            0,
            &[
                file_name(5, "$MFT", 3),
                big_data(48 * 1024, 0, &[0x21, 0x08, 0x00, 0x01, 0x11, 0x04, 0x20]),
            ],
        );
        assert_eq!(table_extents(&mut r0), Some(vec![(0x100, 8), (0x120, 4)]));
        let mut split = record(1, 0, &[big_data(1, 3, &[0x11, 0x01, 0x10])]);
        assert_eq!(table_extents(&mut split), None);
    }

    fn sample() -> Table {
        let mut t = Table::new(64, 10 * MB);
        let records = [
            (5, dir(5, ".")),
            (6, file(5, "$MFT", 300 * MB)),
            (30, dir(5, "Users")),
            (31, dir(30, "kris")),
            (32, dir(5, "Windows")),
            (40, file(31, "game.iso", 50 * MB)),
            (41, file(31, "notes.txt", 2)),
            (42, file(32, "memory.dmp", 20 * MB)),
            (43, file(5, "pagefile.sys", 15 * MB)),
            // A loop in damaged records and a file whose folder is gone.
            (50, dir(51, "a")),
            (51, dir(50, "b")),
            (52, file(50, "lost.bin", 99 * MB)),
            (53, file(60, "orphan.bin", 99 * MB)),
        ];
        // Out of order on purpose: workers finish chunks in any order.
        for (n, mut r) in records.into_iter().rev() {
            t.add(parse_record(&mut r, n).unwrap());
        }
        t
    }

    #[test]
    fn whole_volume_report() {
        let t = sample();
        let u = t.usage(
            ROOT,
            Path::new("C:\\"),
            &ScanOptions {
                top: 10,
                ..ScanOptions::default()
            },
        );
        assert_eq!(u.total_files, 5);
        assert_eq!(u.total_bytes, 385 * MB + 2);
        let folders: Vec<_> = u.largest_folders.iter().map(|f| (f.path.clone(), f.size)).collect();
        assert_eq!(
            folders,
            vec![
                (Path::new("C:\\").join("Users"), 50 * MB + 2),
                (Path::new("C:\\").join("Windows"), 20 * MB)
            ]
        );
        assert_eq!(u.largest_files[0].path, Path::new("C:\\").join("$MFT"));
        assert_eq!(
            u.largest_files[1].path,
            Path::new("C:\\").join("Users").join("kris").join("game.iso")
        );
        assert_eq!(u.largest_files.len(), 4);
        assert_eq!(u.source, Source::FileTable);
    }

    #[test]
    fn a_folder_report_counts_only_what_is_inside() {
        let t = sample();
        let root = Path::new("C:\\Users");
        let u = t.usage(30, root, &ScanOptions::default());
        assert_eq!((u.total_files, u.total_bytes), (2, 50 * MB + 2));
        assert_eq!(u.largest_folders[0].path, root.join("kris"));
        assert_eq!(u.largest_files[0].path, root.join("kris").join("game.iso"));
    }

    #[test]
    fn a_hard_link_counts_once_where_the_scan_can_see_it() {
        let mut t = Table::new(8, 10 * MB);
        let linked = record(
            1,
            0,
            &[
                file_name(80, "shell32.dll", 1),
                file_name(81, "shell32.dll", 1),
                big_data(30 * MB, 0, &[0x11, 0x01, 0x10]),
            ],
        );
        for (n, mut r) in [(5, dir(5, ".")), (80, dir(5, "WinSxS")), (81, dir(5, "System32")), (90, linked)] {
            t.add(parse_record(&mut r, n).unwrap());
        }
        let whole = t.usage(ROOT, Path::new("C:\\"), &ScanOptions::default());
        assert_eq!((whole.total_files, whole.total_bytes), (1, 30 * MB));
        let sys = Path::new("C:\\System32");
        let u = t.usage(81, sys, &ScanOptions::default());
        assert_eq!((u.total_files, u.total_bytes), (1, 30 * MB));
        assert_eq!(u.largest_files[0].path, sys.join("shell32.dll"));
    }

    #[test]
    fn extension_records_fill_in_their_base() {
        let mut t = Table::new(8, 10 * MB);
        for (n, mut r) in [
            (5, dir(5, ".")),
            (70, record(1, 0, &[file_name(5, "huge.vhdx", 1)])),
            (71, record(1, 70, &[big_data(80 * MB, 0, &[0x11, 0x01, 0x10])])),
        ] {
            t.add(parse_record(&mut r, n).unwrap());
        }
        let u = t.usage(ROOT, Path::new("D:\\"), &ScanOptions::default());
        assert_eq!((u.total_files, u.total_bytes), (1, 80 * MB));
        assert_eq!(u.largest_files[0].path, Path::new("D:\\").join("huge.vhdx"));
    }
}
