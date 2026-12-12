//! The duplicate finder's view of Windows files: hard links by file ID, and
//! cloud placeholders by the attributes Windows marks them with.

use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use pctools_core::duplicates::{Facts, FileId, FileSystem, Found};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_FLAG_SEQUENTIAL_SCAN, FILE_ID_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FileAttributeTagInfo, FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
};
use windows::Win32::System::SystemServices::{IO_REPARSE_TAG_CLOUD, IO_REPARSE_TAG_CLOUD_MASK, IO_REPARSE_TAG_WOF};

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
        // Only reparse points whose data is on this disk are read: cloud
        // files that are downloaded (the attributes above say so) and files
        // Windows compressed (CompactOS). Links and anything else are not.
        let cloud = tag.ReparseTag & !IO_REPARSE_TAG_CLOUD_MASK == IO_REPARSE_TAG_CLOUD;
        if !cloud && tag.ReparseTag != IO_REPARSE_TAG_WOF {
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
                return Err(io::Error::other("the file system gives no file ID"));
            }
            FileId {
                volume: info.dwVolumeSerialNumber as u64,
                file: index as u128,
            }
        }
    };
    let write = &info.ftLastWriteTime;
    Ok(Found::File(Facts {
        id,
        size: (info.nFileSizeHigh as u64) << 32 | info.nFileSizeLow as u64,
        modified: ((write.dwHighDateTime as u64) << 32 | write.dwLowDateTime as u64) as i128,
        links: info.nNumberOfLinks as u64,
    }))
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
        found(&file)
    }

    /// Opened normally, so Windows' compression and cloud filters hand over
    /// the real bytes. If a link was put in its place since it was
    /// identified, the file ID no longer matches and it isn't read.
    fn open(&self, path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .share_mode(SHARE)
            .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN.0)
            .open(path)
    }

    fn state(&self, file: &File) -> io::Result<Found> {
        found(file)
    }
}
