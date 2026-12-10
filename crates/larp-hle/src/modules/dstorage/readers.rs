//! `LARP_DSTORAGE_READERS=1` (off unless set; read once): every worker reads an archive through
//! a handle of its own. The file object `open_file` makes holds one synchronous handle, and
//! Windows serves a synchronous file object's reads one at a time, so workers reading the same
//! archive wait for each other's reads. With the switch a read takes a handle reopened from it
//! (`ReOpenFile`, read-only: another file object) and gives it back to the file's pool after the
//! read. Only on a drive known not to pay for seeks (`IOCTL_STORAGE_QUERY_PROPERTY`,
//! `StorageDeviceSeekPenaltyProperty`): a spinning disk, or a drive the host can't tell, reads
//! through the one handle as before, and so does a file the host refuses to reopen (not tried
//! again). Unset, nothing here is asked: no drive query, no handle, reads as before.
//!
//! From larpcity/larp #3951 (aptenstudio, in v1.3.0; GPL-3.0-or-later): read time a request
//! 0.54 -> 0.12 ms and submit-to-completion p99 329 -> 89 ms on NVMe there (cold cache).

use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether `LARP_DSTORAGE_READERS=1` (read once).
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_DSTORAGE_READERS").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("dstorage: a read handle per worker on drives that do not seek (LARP_DSTORAGE_READERS)");
        }
        on
    })
}

/// The handles a file's reads go through besides its own.
pub(super) struct Readers {
    /// Reopened handles, given back after each read.
    pool: Mutex<Vec<std::fs::File>>,
    /// No more are opened: the switch is off, the drive seeks (or the host can't tell), or the
    /// host refused to reopen the file. Reads that find `pool` empty use the file's own handle.
    none: AtomicBool,
}

impl Readers {
    /// For `file`, opened by `open_file`: asks the drive only with the switch on.
    pub(super) fn of(file: &std::fs::File) -> Self {
        let seeks = if on() { seek_penalty(file) } else { None };
        if on() {
            tracing::debug!(seek_penalty = ?seeks, "dstorage: drive asked for a file's readers");
        }
        Self::new(seeks)
    }

    /// `seeks`: whether the drive pays for seeks (`None`: the host can't tell). Reads go side by
    /// side only where it is known not to.
    pub(super) fn new(seeks: Option<bool>) -> Self {
        Readers { pool: Mutex::new(Vec::new()), none: AtomicBool::new(seeks != Some(false)) }
    }

    /// A handle of its own for one read of `file`: a returned one, else `file` reopened. `None`
    /// (read through `file`) when no more are opened.
    pub(super) fn take(&self, file: &std::fs::File) -> Option<std::fs::File> {
        if self.none.load(Ordering::Relaxed) && !on() {
            return None;
        }
        if let Some(reader) = self.pool.lock().unwrap_or_else(|e| e.into_inner()).pop() {
            return Some(reader);
        }
        if self.none.load(Ordering::Relaxed) {
            return None;
        }
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, ReOpenFile};
        const GENERIC_READ: u32 = 0x8000_0000;
        // SAFETY: `file` is an open handle; the new one is ours alone.
        let handle = unsafe { ReOpenFile(file.as_raw_handle(), GENERIC_READ, FILE_SHARE_READ, 0) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            if !self.none.swap(true, Ordering::Relaxed) {
                tracing::debug!(error = %std::io::Error::last_os_error(), "dstorage: reopening a file failed");
            }
            return None;
        }
        // SAFETY: a handle we just opened and nobody else owns.
        Some(unsafe { std::fs::File::from_raw_handle(handle) })
    }

    /// Gives back a handle [`Self::take`] gave.
    pub(super) fn give(&self, reader: std::fs::File) {
        self.pool.lock().unwrap_or_else(|e| e.into_inner()).push(reader);
    }

    #[cfg(test)]
    pub(super) fn kept(&self) -> usize {
        self.pool.lock().unwrap().len()
    }

    #[cfg(test)]
    pub(super) fn opens_more(&self) -> bool {
        !self.none.load(Ordering::Relaxed)
    }
}

/// Whether the drive under `file` pays for seeks (a spinning disk), where reads side by side
/// could cost more seeks than they save. `None` if the host can't tell.
fn seek_penalty(file: &std::fs::File) -> Option<bool> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFinalPathNameByHandleW, OPEN_EXISTING, VOLUME_NAME_GUID,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY,
        StorageDeviceSeekPenaltyProperty,
    };
    // `\\?\Volume{...}\the\path`: the volume is the part before the 4th `\`.
    let mut path = vec![0u16; 512];
    loop {
        // SAFETY: `path` holds `path.len()` characters.
        let n = unsafe {
            GetFinalPathNameByHandleW(file.as_raw_handle(), path.as_mut_ptr(), path.len() as u32, VOLUME_NAME_GUID)
        } as usize;
        match n {
            0 => return None,
            n if n >= path.len() => path.resize(n + 1, 0),
            n => break path.truncate(n),
        }
    }
    let end = path.iter().enumerate().filter(|&(_, &c)| c == u16::from(b'\\')).nth(3)?.0;
    path.truncate(end);
    path.push(0);
    // SAFETY: a NUL-terminated path; no access is asked, only queries.
    let handle = unsafe {
        CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut())
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: a handle we just opened and nobody else owns; closed on drop.
    let volume = unsafe { std::fs::File::from_raw_handle(handle) };
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut answer = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    let mut size = 0u32;
    // SAFETY: both buffers are the sizes passed; the call is synchronous.
    let ok = unsafe {
        DeviceIoControl(
            volume.as_raw_handle(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            size_of_val(&query) as u32,
            (&raw mut answer).cast(),
            size_of_val(&answer) as u32,
            &mut size,
            std::ptr::null_mut(),
        )
    };
    (ok != 0 && size as usize >= size_of_val(&answer)).then_some(answer.IncursSeekPenalty)
}

#[cfg(test)]
mod tests {
    use super::Readers;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("larp-dstorage-{tag}-{}", std::process::id()));
        std::fs::write(&path, (0..64u8).collect::<Vec<u8>>()).unwrap();
        path
    }

    /// Readers taken at once are other file objects (positions apart), kept for the next read.
    #[test]
    fn readers_are_file_objects_of_their_own() {
        let path = scratch("readers");
        let file = std::fs::File::open(&path).unwrap();
        let readers = Readers::new(Some(false));
        // (the switch is off in tests: `take` opens only while `none` is clear)
        let (mut a, b) = (readers.take(&file).unwrap(), readers.take(&file).unwrap());
        use std::io::Seek;
        use std::os::windows::io::AsRawHandle;
        assert!(a.as_raw_handle() != b.as_raw_handle() && a.as_raw_handle() != file.as_raw_handle());
        a.seek(std::io::SeekFrom::Start(9)).unwrap();
        let mut b = b;
        assert_eq!(b.stream_position().unwrap(), 0);
        readers.give(a);
        readers.give(b);
        assert_eq!(readers.kept(), 2);
        drop(readers);
        drop(file);
        std::fs::remove_file(&path).unwrap();
    }

    /// Only a drive known not to seek opens readers.
    #[test]
    fn only_a_drive_known_not_to_seek_opens_readers() {
        let path = scratch("seeks");
        let file = std::fs::File::open(&path).unwrap();
        for (seeks, opens) in [(Some(false), true), (Some(true), false), (None, false)] {
            let readers = Readers::new(seeks);
            assert_eq!(readers.take(&file).is_some(), opens, "{seeks:?}");
        }
        drop(file);
        std::fs::remove_file(&path).unwrap();
    }

    /// A file the host refuses to reopen (held without sharing) stops trying.
    #[test]
    fn a_file_that_cannot_be_reopened_stops_trying() {
        use std::os::windows::fs::OpenOptionsExt;
        let path = scratch("unshared");
        let file = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let readers = Readers::new(Some(false));
        assert!(readers.take(&file).is_none());
        assert!(!readers.opens_more());
        assert_eq!(readers.kept(), 0);
        drop(file);
        std::fs::remove_file(&path).unwrap();
    }
}
