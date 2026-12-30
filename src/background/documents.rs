//! Tells when a document finishes downloading. The thread sleeps until the folder changes.
use super::{News, Worker, event};
use crate::sys;
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED}, Threading::{INFINITE, WaitForMultipleObjects}},
    },
    core::{Owned, PCWSTR},
};

const DOCUMENTS: [&str; 12] = ["pdf", "docx", "xlsx", "pptx", "doc", "xls", "ppt", "odt", "txt", "csv", "epub", "rtf"];
/// Between a notice and the next.
const QUIET: Duration = Duration::from_secs(5);
/// A file still open after this long is forgotten.
const PATIENCE: Duration = Duration::from_secs(3600);

fn document(name: &str) -> bool {
    // "~$report.docx" is Office's lock file.
    !name.starts_with("~$") && Path::new(name).extension().is_some_and(|e| DOCUMENTS.iter().any(|d| e.eq_ignore_ascii_case(d)))
}

/// Waits for documents that may still be being written.
struct Pending {
    since: Instant,
    /// When to look again, further apart each time.
    next: Instant,
    wait: Duration,
}

pub(super) fn watch(folder: &Path, settle: Duration, tell: impl Fn(News) + Send + 'static) -> Option<Worker> {
    let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let opened = unsafe { CreateFileW(PCWSTR(wide.as_ptr()), FILE_LIST_DIRECTORY.0, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, None) };
    sys::log_err("watch Downloads", opened.as_ref().map(|_| ()));
    let dir = unsafe { Owned::new(opened.ok()?) };
    let ready = event()?;
    let (folder, raw, since) = (folder.to_path_buf(), (dir.0 as usize, ready.0 as usize), SystemTime::now());
    std::mem::forget((dir, ready));
    Worker::start(move |stop| {
        let (dir, ready) = unsafe { (Owned::new(HANDLE(raw.0 as _)), Owned::new(HANDLE(raw.1 as _))) };
        run(&folder, *dir, *ready, stop, since, settle, &tell);
    })
}

fn run(folder: &Path, dir: HANDLE, ready: HANDLE, stop: HANDLE, since: SystemTime, settle: Duration, tell: &impl Fn(News)) {
    // u32 for the alignment the records need.
    let mut buffer = vec![0u32; 4096];
    let mut io = OVERLAPPED { hEvent: ready, ..Default::default() };
    let mut pending: HashMap<String, Pending> = HashMap::new();
    let mut told: HashSet<String> = HashSet::new();
    let mut last: Option<Instant> = None;
    let mut reading = false;
    loop {
        if !reading {
            io = OVERLAPPED { hEvent: ready, ..Default::default() };
            let filter = FILE_NOTIFY_CHANGE_FILE_NAME;
            let asked = unsafe { ReadDirectoryChangesW(dir, buffer.as_mut_ptr().cast(), (buffer.len() * 4) as u32, false, filter, None, Some(&mut io), None) };
            if asked.is_err() {
                sys::log_err("watch Downloads", asked);
                return;
            }
            reading = true;
        }
        let now = Instant::now();
        // New arrivals are judged together once they stop coming, or an unpacked archive would look like one download.
        let fresh = pending.values().filter(|p| p.wait == settle).map(|p| p.next).max();
        let wake = fresh.or_else(|| pending.values().map(|p| p.next).min());
        let timeout = wake.map_or(INFINITE, |at| at.saturating_duration_since(now).as_millis() as u32 + 1);
        let woke = unsafe { WaitForMultipleObjects(&[stop, ready], false, timeout) };
        if woke.0 == WAIT_OBJECT_0.0 + 1 {
            reading = false;
            let mut len = 0;
            if unsafe { GetOverlappedResult(dir, &io, &mut len, false) }.is_err() {
                return;
            }
            // Zero means too much happened at once: nothing to tell about that.
            if len > 0 {
                for name in arrivals(&buffer) {
                    let now = Instant::now();
                    pending.insert(name, Pending { since: now, next: now + settle, wait: settle });
                }
            }
        } else if woke != WAIT_TIMEOUT {
            break;
        }
        let now = Instant::now();
        if pending.values().any(|p| p.wait == settle && p.next > now) {
            continue;
        }
        let mut done = vec![];
        pending.retain(|name, p| {
            if p.next > now {
                return true;
            }
            match look(&folder.join(name), since) {
                Look::Finished => done.push(name.clone()),
                Look::Wait if now - p.since < PATIENCE => {
                    p.wait = (p.wait * 2).min(Duration::from_secs(60));
                    p.next = now + p.wait;
                    return true;
                }
                _ => {}
            }
            false
        });
        done.retain(|name| told.insert(name.to_lowercase()));
        // Several at once are a copy or an unpacked archive, not a download somebody waits for.
        if let [name] = &done[..]
            && last.is_none_or(|l| now - l >= QUIET)
        {
            last = Some(now);
            tell(News::Document(folder.join(name)));
        }
        if told.len() > 500 {
            told.clear();
        }
    }
    // The buffer must outlive the read.
    if reading {
        let mut len = 0;
        unsafe {
            let _ = CancelIoEx(dir, Some(&io));
            let _ = GetOverlappedResult(dir, &io, &mut len, true);
        }
    }
}

enum Look {
    Finished,
    /// Somebody is still writing it.
    Wait,
    /// Gone, or not news.
    No,
}

fn look(path: &PathBuf, since: SystemTime) -> Look {
    const HIDDEN: u32 = 0x2;
    let Ok(meta) = fs::symlink_metadata(path) else { return Look::No };
    // A copy keeps the date of what it was copied from.
    if !meta.is_file() || meta.file_attributes() & HIDDEN != 0 || meta.modified().is_ok_and(|m| m + Duration::from_secs(2) < since) {
        return Look::No;
    }
    // Sharing only reading fails while somebody has it open to write.
    match fs::File::options().read(true).share_mode(FILE_SHARE_READ.0).open(path) {
        Ok(_) if meta.len() > 0 => Look::Finished,
        // Firefox puts an empty file in the place of the one it is still downloading.
        _ => Look::Wait,
    }
}

/// The documents that appeared: created, or renamed from what was not one already.
fn arrivals(buffer: &[u32]) -> Vec<String> {
    let mut found = vec![];
    let (mut at, mut old) = (0usize, None::<String>);
    loop {
        // NextEntryOffset, Action, FileNameLength and the name.
        let entry = &buffer[at..];
        let units: Vec<u16> = entry[3..].iter().flat_map(|w| [*w as u16, (*w >> 16) as u16]).take(entry[2] as usize / 2).collect();
        let name = String::from_utf16_lossy(&units);
        match FILE_ACTION(entry[1]) {
            FILE_ACTION_RENAMED_OLD_NAME => old = Some(name),
            FILE_ACTION_ADDED if document(&name) => found.push(name),
            FILE_ACTION_RENAMED_NEW_NAME if document(&name) && !old.take().is_some_and(|o| document(&o)) => found.push(name),
            _ => {}
        }
        match entry[0] as usize / 4 {
            0 => return found,
            next => at += next,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{RecvTimeoutError, channel};

    #[test]
    fn a_finished_download_is_told_once() {
        let dir = sys::test_dir("documents");
        fs::write(dir.join("there.pdf"), "old").unwrap();
        let (tx, rx) = channel();
        let worker = watch(&dir, Duration::from_millis(100), move |n| drop(tx.send(n))).unwrap();
        let quiet = |ms| assert_eq!(rx.recv_timeout(Duration::from_millis(ms)), Err(RecvTimeoutError::Timeout));

        // The user's own renaming, a copy of an old file and what is not a document.
        fs::rename(dir.join("there.pdf"), dir.join("renamed.pdf")).unwrap();
        let old = fs::File::create(dir.join("copy.part")).unwrap();
        old.set_modified(SystemTime::now() - Duration::from_secs(86_400)).unwrap();
        drop(old);
        fs::rename(dir.join("copy.part"), dir.join("copy.pdf")).unwrap();
        fs::write(dir.join("setup.exe"), "x").unwrap();
        quiet(400);

        // Still open: not yet.
        let mut file = fs::File::create(dir.join("Unconfirmed 1.crdownload")).unwrap();
        std::io::Write::write_all(&mut file, b"sample").unwrap();
        fs::rename(dir.join("Unconfirmed 1.crdownload"), dir.join("report.pdf")).unwrap();
        quiet(300);
        drop(file);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), News::Document(dir.join("report.pdf")));
        quiet(300);
        drop(worker);
        assert_eq!(rx.recv_timeout(Duration::ZERO), Err(RecvTimeoutError::Disconnected), "the thread has ended");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn several_at_once_are_not_told() {
        let dir = sys::test_dir("documents-many");
        let (tx, rx) = channel();
        let worker = watch(&dir, Duration::from_millis(200), move |n| drop(tx.send(n))).unwrap();
        for i in 0..4 {
            fs::write(dir.join(format!("{i}.txt")), "x").unwrap();
            std::thread::sleep(Duration::from_millis(60));
        }
        assert_eq!(rx.recv_timeout(Duration::from_millis(900)), Err(RecvTimeoutError::Timeout));
        drop(worker);
        fs::remove_dir_all(dir).unwrap();
    }
}
