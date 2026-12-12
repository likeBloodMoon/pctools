//! The duplicate finder's view of Windows files: hard links by file ID,
//! cloud placeholders by the attributes Windows marks them with, and files
//! Windows keeps elsewhere (CompactOS) by asking its overlay filter.

use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use pctools_core::duplicates::{Facts, FileId, FileSystem, Found};
use windows::Win32::Foundation::{
    ERROR_HANDLE_EOF, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_FUNCTION, ERROR_MORE_DATA, ERROR_NOT_SUPPORTED,
    ERROR_OBJECT_NOT_EXTERNALLY_BACKED, HANDLE, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_OPEN_NO_RECALL,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_SEQUENTIAL_SCAN, FILE_ID_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FileAttributeTagInfo, FileIdInfo, FindClose, FindFirstFileNameW, FindNextFileNameW, GetFileInformationByHandle,
    GetFileInformationByHandleEx, GetVolumePathNameW,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::FSCTL_GET_EXTERNAL_BACKING;
use windows::Win32::System::SystemServices::{IO_REPARSE_TAG_CLOUD, IO_REPARSE_TAG_CLOUD_MASK};
use windows::core::{HSTRING, PWSTR};

/// The data is in the cloud or offline: reading it would download it.
const NOT_HERE: u32 = FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;

/// Other programs keep reading, writing and renaming while a file is
/// compared; a change shows up in its size or write time.
const SHARE: u32 = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0;

pub struct WinFiles;

/// What an open handle says about its file.
fn found(file: &File) -> io::Result<Found> {
    let handle = HANDLE(file.as_raw_handle());
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for the call and `info` is writable.
    unsafe { GetFileInformationByHandle(handle, &mut info) }.map_err(io::Error::other)?;
    if info.dwFileAttributes & NOT_HERE != 0 {
        return Ok(Found::NotHere);
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
        return Ok(Found::Special);
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
        // SAFETY: the buffer is the struct this class fills, with its size.
        unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileAttributeTagInfo,
                (&mut tag as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
                size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
            )
        }
        .map_err(io::Error::other)?;
        // Only cloud files whose data is downloaded (the attributes above
        // say so) are read; links and anything else are not. Files Windows
        // compressed don't show as reparse points at all.
        if tag.ReparseTag & !IO_REPARSE_TAG_CLOUD_MASK != IO_REPARSE_TAG_CLOUD {
            return Ok(Found::Special);
        }
    }
    // ReFS has 128-bit file IDs, which the older call cuts short.
    let mut full = FILE_ID_INFO::default();
    // SAFETY: as above.
    let id = match unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileIdInfo,
            (&mut full as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    } {
        Ok(()) if full.FileId.Identifier != [0; 16] => FileId {
            volume: full.VolumeSerialNumber,
            file: u128::from_le_bytes(full.FileId.Identifier),
        },
        _ => {
            let index = (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64;
            // Some network shares answer 0 for every file; then hard links
            // can't be told from copies, so the file isn't judged at all.
            if index == 0 {
                return Ok(Found::NoId);
            }
            FileId {
                volume: info.dwVolumeSerialNumber as u64,
                file: index as u128,
            }
        }
    };
    let write = &info.ftLastWriteTime;
    let facts = Facts {
        id,
        size: (info.nFileSizeHigh as u64) << 32 | info.nFileSizeLow as u64,
        modified: ((write.dwHighDateTime as u64) << 32 | write.dwLowDateTime as u64) as i128,
        links: info.nNumberOfLinks as u64,
    };
    Ok(Found::File(facts))
}

/// Whether Windows keeps the file's bytes elsewhere and hands them over
/// through its overlay filter: compressed with CompactOS, or backed by a
/// system image. Such a file shows no reparse point; only this asks.
fn backed(file: &File) -> io::Result<bool> {
    // Room for the header and what each provider adds after it.
    let mut out = [0u8; 256];
    let mut returned = 0u32;
    // SAFETY: the output buffer is valid and writable for its stated length.
    let asked = unsafe {
        DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            FSCTL_GET_EXTERNAL_BACKING,
            None,
            0,
            Some(out.as_mut_ptr().cast()),
            out.len() as u32,
            Some(&mut returned),
            None,
        )
    };
    let is = |e: &windows::core::Error, codes: &[WIN32_ERROR]| codes.iter().any(|c| e.code() == c.to_hresult());
    match asked {
        Ok(()) => Ok(true),
        Err(e) if is(&e, &[ERROR_MORE_DATA, ERROR_INSUFFICIENT_BUFFER]) => Ok(true),
        // Not backed, or a file system or share without the filter (its
        // "invalid device request" arrives as an invalid function).
        Err(e)
            if is(
                &e,
                &[ERROR_OBJECT_NOT_EXTERNALLY_BACKED, ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED],
            ) =>
        {
            Ok(false)
        }
        // Anything else leaves it unknown, so the file isn't judged.
        Err(e) => Err(io::Error::other(e)),
    }
}

impl FileSystem for WinFiles {
    type File = File;

    fn not_on_this_pc(&self, listed: &Metadata) -> bool {
        listed.file_attributes() & NOT_HERE != 0
    }

    /// Opens the name itself, never what a link points at, and only to read
    /// its attributes: a cloud placeholder is not downloaded by this.
    fn identify(&self, path: &Path) -> io::Result<Found> {
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES.0)
            .share_mode(SHARE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path)?;
        match found(&file)? {
            Found::File(facts) if backed(&file)? => Ok(Found::Backed(facts)),
            other => Ok(other),
        }
    }

    /// Opens the name itself, so a link put in its place since it was
    /// identified is opened as the link, fails the ID check and is never
    /// followed; a downloaded cloud file's bytes are on the disk. A file
    /// Windows keeps elsewhere is opened normally instead, through the
    /// filter that hands over its bytes (which would follow such a link on
    /// the open); its volume and file ID are checked before the first byte
    /// is read, so a link's target is never read. No recall either way: if
    /// the data has gone back to the cloud, the open is refused rather than
    /// starting a download.
    fn open(&self, path: &Path, backed: bool) -> io::Result<File> {
        let mut flags = FILE_FLAG_SEQUENTIAL_SCAN.0 | FILE_FLAG_OPEN_NO_RECALL.0;
        if !backed {
            flags |= FILE_FLAG_OPEN_REPARSE_POINT.0;
        }
        OpenOptions::new().read(true).share_mode(SHARE).custom_flags(flags).open(path)
    }

    fn state(&self, file: &File) -> io::Result<Found> {
        found(file)
    }

    /// From NTFS's own list of the file's names, each put on the volume
    /// `path` is on. The calls get the long-path form, so paths past 260
    /// characters work, and the answers come back in it.
    fn all_names(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        let wide = HSTRING::from_wide(&verbatim(path));
        // Room for the whole path, as the documentation advises.
        let mut volume = vec![0u16; wide.len() + 1];
        // SAFETY: the buffer is a valid, writable slice; Windows null-terminates.
        unsafe { GetVolumePathNameW(&wide, &mut volume) }.map_err(io::Error::other)?;
        let volume = PathBuf::from(OsString::from_wide(until_nul(&volume)));
        let mut buf = vec![0u16; 1024];
        let mut names = Vec::new();
        let mut len = buf.len() as u32;
        // SAFETY: `len` holds the buffer's length in characters for each call.
        let mut first = unsafe { FindFirstFileNameW(&wide, 0, &mut len, PWSTR(buf.as_mut_ptr())) };
        if first.as_ref().is_err_and(|e| e.code() == ERROR_MORE_DATA.to_hresult()) {
            buf.resize(len as usize, 0);
            // SAFETY: as above, with the length Windows asked for.
            first = unsafe { FindFirstFileNameW(&wide, 0, &mut len, PWSTR(buf.as_mut_ptr())) };
        }
        let find = first.map_err(io::Error::other)?;
        loop {
            // Each name starts at the volume's root: "\Users\me\a.txt".
            let name = PathBuf::from(OsString::from_wide(until_nul(&buf)));
            names.push(volume.join(name.strip_prefix(r"\").unwrap_or(&name)));
            len = buf.len() as u32;
            // SAFETY: the search handle is open and `len` is the buffer's length.
            let mut next = unsafe { FindNextFileNameW(find, &mut len, PWSTR(buf.as_mut_ptr())) };
            if next.as_ref().is_err_and(|e| e.code() == ERROR_MORE_DATA.to_hresult()) {
                buf.resize(len as usize, 0);
                // SAFETY: as above, with the length Windows asked for.
                next = unsafe { FindNextFileNameW(find, &mut len, PWSTR(buf.as_mut_ptr())) };
            }
            if let Err(e) = next {
                // SAFETY: the handle came from FindFirstFileNameW and is closed once.
                unsafe { FindClose(find) }.map_err(io::Error::other)?;
                // The end of the list, or an error that leaves it incomplete.
                return if e.code() == ERROR_HANDLE_EOF.to_hresult() {
                    Ok(names)
                } else {
                    Err(io::Error::other(e))
                };
            }
        }
    }
}

/// The characters before the terminating nul.
fn until_nul(buf: &[u16]) -> &[u16] {
    &buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]
}

/// An absolute path in the long-path form: `\\?\C:\…` or `\\?\UNC\server\…`.
fn verbatim(path: &Path) -> Vec<u16> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let (prefix, rest) = if wide.starts_with(&w(r"\\?\")) {
        (Vec::new(), &wide[..])
    } else if wide.starts_with(&w(r"\\.\")) {
        // A device path names the same thing.
        (w(r"\\?\"), &wide[4..])
    } else if wide.starts_with(&w(r"\\")) {
        (w(r"\\?\UNC\"), &wide[2..])
    } else {
        (w(r"\\?\"), &wide[..])
    };
    prefix.into_iter().chain(rest.iter().copied()).collect()
}
