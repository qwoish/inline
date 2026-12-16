//! Which files in a folder changed since an earlier look, from the volume's change journal.
//!
//! NTFS keeps a journal (the USN journal) with a record for every change to every file:
//! writes, truncations, renames, attribute and time changes, and the close that ends them.
//! Programs can't edit or skip it, so it catches edits that keep a file's size and restore
//! its modified time. Since Windows 10 1709 an ordinary user can read it through a folder
//! handle (`FSCTL_READ_UNPRIVILEGED_USN_JOURNAL`, without file names), so Inline needs no
//! elevation, service or background thread.
//!
//! A [`Mark`] is a journal position taken before a folder was listed. A later look reads only
//! the records after it. Whenever the journal can't vouch for the whole range (another
//! journal, records already discarded, too many to read cheaply, not NTFS, not Windows),
//! [`Folder::changes_since`] returns `None` and callers fall back to reading every file.

use std::collections::{HashMap, HashSet};
use std::path::Path;

/// A journal position: which journal, which folder, and the next record's number when the
/// folder was opened. Everything before `usn` is covered by whatever was read after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) journal: u64,
    pub(crate) folder: u64,
    pub(crate) usn: i64,
}

/// One entry of a folder: its name and file id (0 when unknown, so it's never trusted).
pub(crate) struct Listed {
    pub(crate) name: String,
    pub(crate) id: u64,
    pub(crate) is_file: bool,
    /// A reparse point (a link or a cloud placeholder): read it as before, never trust it.
    pub(crate) reparse: bool,
}

/// What the journal saw since a mark: each touched file id, and whether its last record
/// was a close. A file still open for writing (no close yet) stays untrusted.
pub(crate) type Changes = HashMap<u64, bool>;

/// The journal range one look will read before giving up and reading the files instead.
/// Measured at about 10 ms per MiB of records; reading 5,000 notes takes about 70 ms.
pub(crate) const MAX_JOURNAL_BYTES: i64 = 4 << 20;

pub(crate) use imp::Folder;

/// One journal record: the file it is about, the folder holding it, and whether it ends
/// the file's changes with a close.
pub(crate) struct Record {
    pub(crate) file: u64,
    pub(crate) parent: u64,
    pub(crate) closed: bool,
}

impl Folder {
    /// The files touched between `since` and this folder's mark: records whose parent is
    /// one of `folders` or whose file is one of `files`. `None` when the journal can't
    /// vouch for the whole range.
    pub(crate) fn changes_since(
        &self,
        since: &Mark,
        folders: &HashSet<u64>,
        files: &HashSet<u64>,
    ) -> Option<Changes> {
        let mut changes = Changes::new();
        self.records_since(since, |record| {
            if folders.contains(&record.parent) || files.contains(&record.file) {
                changes.insert(record.file, record.closed);
            }
        })?;
        Some(changes)
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Foundation::{ERROR_NO_MORE_FILES, GetLastError};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_EXTD_DIR_INFO, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdExtdDirectoryInfo, FileIdExtdDirectoryRestartInfo,
        GetFileInformationByHandle, GetFileInformationByHandleEx, GetVolumeInformationByHandleW,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, READ_USN_JOURNAL_DATA_V1,
        USN_JOURNAL_DATA_V0, USN_REASON_CLOSE, USN_RECORD_V2,
    };

    /// An open folder and the journal position taken when it was opened.
    pub(crate) struct Folder {
        handle: std::fs::File,
        mark: Mark,
        first: i64,
    }

    impl Folder {
        /// Opens `dir` for listing and reads its volume's journal position. `None` when the
        /// folder can't be opened or its volume has no readable journal.
        pub(crate) fn open(dir: &Path) -> Option<Folder> {
            let handle = std::fs::OpenOptions::new()
                .access_mode(FILE_LIST_DIRECTORY)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(dir)
                .ok()?;
            let mut info: BY_HANDLE_FILE_INFORMATION = Default::default();
            // SAFETY: the handle is open and `info` is a correctly sized out-parameter.
            if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0 {
                return None;
            }
            if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
                return None;
            }
            // Only NTFS: its file ids fit the 64 bits journal records carry. ReFS (Dev Drives)
            // and network shares read every file instead.
            let mut fs_name = [0u16; 16];
            // SAFETY: the handle is open; null buffers with zero sizes are allowed for the
            // parts we don't want, and `fs_name` is writable for the length we pass.
            let ok = unsafe {
                GetVolumeInformationByHandleW(
                    handle.as_raw_handle(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    fs_name.as_mut_ptr(),
                    fs_name.len() as u32,
                )
            };
            let len = fs_name
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(fs_name.len());
            if ok == 0 || String::from_utf16_lossy(&fs_name[..len]) != "NTFS" {
                return None;
            }
            let folder = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
            let mut data: USN_JOURNAL_DATA_V0 = Default::default();
            let mut got = 0u32;
            // SAFETY: FSCTL_QUERY_USN_JOURNAL takes no input and writes a USN_JOURNAL_DATA_V0
            // into `data`, whose size we pass.
            let ok = unsafe {
                DeviceIoControl(
                    handle.as_raw_handle(),
                    FSCTL_QUERY_USN_JOURNAL,
                    std::ptr::null(),
                    0,
                    (&raw mut data).cast(),
                    size_of::<USN_JOURNAL_DATA_V0>() as u32,
                    &mut got,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || (got as usize) < size_of::<USN_JOURNAL_DATA_V0>() || folder == 0 {
                return None;
            }
            Some(Folder {
                handle,
                mark: Mark {
                    journal: data.UsnJournalID,
                    folder,
                    usn: data.NextUsn,
                },
                first: data.FirstUsn.max(data.LowestValidUsn),
            })
        }

        pub(crate) fn mark(&self) -> Mark {
            self.mark
        }

        /// Every entry of the folder with its file id, in one pass over the directory. (The
        /// extended class skips the short 8.3 names, which cost more than the listing.)
        pub(crate) fn list(&self) -> std::io::Result<Vec<Listed>> {
            // u64 keeps the buffer 8-byte aligned, as the entries inside it are.
            let mut buf = vec![0u64; 8192];
            let mut out = Vec::new();
            let mut class = FileIdExtdDirectoryRestartInfo;
            loop {
                // SAFETY: the handle is an open directory and `buf` is writable for the byte
                // length we pass; the call fills it with FILE_ID_EXTD_DIR_INFO entries.
                let ok = unsafe {
                    GetFileInformationByHandleEx(
                        self.handle.as_raw_handle(),
                        class,
                        buf.as_mut_ptr().cast(),
                        (buf.len() * 8) as u32,
                    )
                };
                if ok == 0 {
                    // SAFETY: reads the calling thread's last error code; no preconditions.
                    let error = unsafe { GetLastError() };
                    if error == ERROR_NO_MORE_FILES {
                        return Ok(out);
                    }
                    return Err(std::io::Error::from_raw_os_error(error as i32));
                }
                class = FileIdExtdDirectoryInfo;
                let base = buf.as_ptr().cast::<u8>();
                let len = buf.len() * 8;
                let name_at = std::mem::offset_of!(FILE_ID_EXTD_DIR_INFO, FileName);
                let mut offset = 0usize;
                loop {
                    if offset + name_at > len {
                        break;
                    }
                    // SAFETY: `offset` stays inside `buf` (checked above) at an entry the call
                    // wrote; read_unaligned copes with any alignment.
                    let entry = unsafe {
                        std::ptr::read_unaligned(base.add(offset).cast::<FILE_ID_EXTD_DIR_INFO>())
                    };
                    let name_len = entry.FileNameLength as usize / 2;
                    if offset + name_at + name_len * 2 > len {
                        break;
                    }
                    let name: Vec<u16> = (0..name_len)
                        .map(|i| {
                            // SAFETY: the name's bytes lie inside `buf`, checked just above.
                            unsafe {
                                std::ptr::read_unaligned(
                                    base.add(offset + name_at + i * 2).cast::<u16>(),
                                )
                            }
                        })
                        .collect();
                    if let Ok(name) = String::from_utf16(&name) {
                        let reparse = entry.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
                        // NTFS ids fit in 64 bits, as journal records carry them; a wider
                        // id (ReFS) can't be matched, so it's never trusted.
                        let [low, high] = [0, 8].map(|at| {
                            u64::from_le_bytes(
                                entry.FileId.Identifier[at..at + 8]
                                    .try_into()
                                    .unwrap_or_default(),
                            )
                        });
                        out.push(Listed {
                            name,
                            id: if reparse || high != 0 { 0 } else { low },
                            is_file: entry.FileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0,
                            reparse,
                        });
                    }
                    if entry.NextEntryOffset == 0 {
                        break;
                    }
                    offset += entry.NextEntryOffset as usize;
                }
            }
        }

        /// Every journal record from `since` to this folder's mark (and possibly a little
        /// after), oldest first. `None` when the journal can't vouch for the whole range.
        pub(crate) fn records_since(
            &self,
            since: &Mark,
            mut each: impl FnMut(Record),
        ) -> Option<()> {
            let until = self.mark.usn;
            if since.journal != self.mark.journal
                || since.usn < self.first
                || since.usn > until
                || until - since.usn > MAX_JOURNAL_BYTES
            {
                return None;
            }
            let mut buf = vec![0u64; 8192];
            let mut start = since.usn;
            while start < until {
                let input = READ_USN_JOURNAL_DATA_V1 {
                    StartUsn: start,
                    ReasonMask: u32::MAX,
                    ReturnOnlyOnClose: 0,
                    Timeout: 0,
                    BytesToWaitFor: 0,
                    UsnJournalID: since.journal,
                    MinMajorVersion: 2,
                    MaxMajorVersion: 2,
                };
                let mut got = 0u32;
                // SAFETY: `input` is a valid READ_USN_JOURNAL_DATA_V1 and `buf` is writable for
                // the byte length we pass. With no timeout and no byte count the call returns
                // at once with the records available.
                let ok = unsafe {
                    DeviceIoControl(
                        self.handle.as_raw_handle(),
                        FSCTL_READ_UNPRIVILEGED_USN_JOURNAL,
                        (&raw const input).cast(),
                        size_of::<READ_USN_JOURNAL_DATA_V1>() as u32,
                        buf.as_mut_ptr().cast(),
                        (buf.len() * 8) as u32,
                        &mut got,
                        std::ptr::null_mut(),
                    )
                };
                let got = got as usize;
                if ok == 0 || got < 8 {
                    return None;
                }
                let next = buf[0] as i64;
                let base = buf.as_ptr().cast::<u8>();
                let mut offset = 8usize;
                let header = std::mem::offset_of!(USN_RECORD_V2, FileName);
                while offset + header <= got {
                    // SAFETY: `offset` is inside the `got` bytes the call wrote (checked above).
                    let record = unsafe {
                        std::ptr::read_unaligned(base.add(offset).cast::<USN_RECORD_V2>())
                    };
                    if record.MajorVersion != 2 || record.RecordLength == 0 {
                        return None;
                    }
                    each(Record {
                        file: record.FileReferenceNumber,
                        parent: record.ParentFileReferenceNumber,
                        closed: record.Reason & USN_REASON_CLOSE != 0,
                    });
                    offset += record.RecordLength as usize;
                }
                if next <= start {
                    // Nothing newer than `start` exists yet.
                    break;
                }
                start = next;
            }
            Some(())
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    /// No change journal outside Windows: every look reads the files.
    pub(crate) struct Folder;

    impl Folder {
        pub(crate) fn open(_dir: &Path) -> Option<Folder> {
            None
        }
        pub(crate) fn mark(&self) -> Mark {
            Mark {
                journal: 0,
                folder: 0,
                usn: 0,
            }
        }
        pub(crate) fn list(&self) -> std::io::Result<Vec<Listed>> {
            Ok(Vec::new())
        }
        pub(crate) fn records_since(&self, _since: &Mark, _each: impl FnMut(Record)) -> Option<()> {
            None
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;

    fn listed_id(folder: &Folder, name: &str) -> u64 {
        folder
            .list()
            .unwrap()
            .into_iter()
            .find(|l| l.name == name)
            .unwrap()
            .id
    }

    #[test]
    fn journal_sees_same_size_edits_with_restored_times() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.md");
        fs::write(&path, "aaaa").unwrap();
        let Some(before) = Folder::open(tmp.path()) else {
            // Not NTFS here (or the journal is off): nothing to check.
            return;
        };
        let id = listed_id(&before, "a.md");
        assert_ne!(id, 0);
        let mark = before.mark();
        let files = HashSet::from([id]);
        let folders = HashSet::from([mark.folder]);
        let quiet = Folder::open(tmp.path()).unwrap();
        assert!(
            !quiet
                .changes_since(&mark, &folders, &files)
                .unwrap()
                .contains_key(&id)
        );

        let time = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, "bbbb").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(time)
            .unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), time);
        let after = Folder::open(tmp.path()).unwrap();
        let changes = after.changes_since(&mark, &folders, &files).unwrap();
        assert_eq!(changes.get(&id), Some(&true), "{changes:?}");

        // A file still open after a write has no close record yet.
        let mark = after.mark();
        let mut open = fs::File::options().write(true).open(&path).unwrap();
        std::io::Write::write_all(&mut open, b"c").unwrap();
        let during = Folder::open(tmp.path()).unwrap();
        let changes = during.changes_since(&mark, &folders, &files).unwrap();
        assert_eq!(changes.get(&id), Some(&false), "{changes:?}");
        drop(open);

        // Another journal can't vouch for anything.
        let other = Mark {
            journal: mark.journal ^ 1,
            ..mark
        };
        assert!(after.changes_since(&other, &folders, &files).is_none());
    }
}
