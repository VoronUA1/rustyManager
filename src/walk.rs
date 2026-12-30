//! Goes through folders with several threads. Links are never followed and nothing is opened but the folders.
use std::{
    ffi::OsString,
    fs::File,
    io,
    os::windows::{ffi::OsStringExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed}},
};
use windows::Win32::{Foundation::*, Storage::FileSystem::*};

const DIRECTORY: u32 = 0x10;
const REPARSE: u32 = 0x400;

/// Something in a folder, as the listing says it is.
pub struct Entry {
    pub name: OsString,
    pub attributes: u32,
    pub size: u64,
    /// What it takes on the disk.
    pub allocated: u64,
    /// As Windows counts them.
    pub created: u64,
    pub written: u64,
}

/// Calls `each` with what is directly in a folder. If it is a link, it is only read when `follow`.
fn list(dir: &Path, follow: bool, buffer: &mut [u64], mut each: impl FnMut(Entry)) -> io::Result<()> {
    let flags = FILE_FLAG_BACKUP_SEMANTICS | if follow { Default::default() } else { FILE_FLAG_OPEN_REPARSE_POINT };
    let folder = File::options().access_mode(FILE_LIST_DIRECTORY.0).custom_flags(flags.0).open(dir)?;
    if !follow && folder.metadata()?.file_attributes() & REPARSE != 0 {
        return Ok(());
    }
    let bytes = size_of_val(buffer);
    loop {
        let read = unsafe { GetFileInformationByHandleEx(HANDLE(folder.as_raw_handle()), FileFullDirectoryInfo, buffer.as_mut_ptr().cast(), bytes as u32) };
        if let Err(e) = read {
            return if e.code() == ERROR_NO_MORE_FILES.to_hresult() { Ok(()) } else { Err(e.into()) };
        }
        let mut at = 0;
        loop {
            // Windows fills the buffer with whole records, each 8 bytes aligned and with the way to the next.
            let info = unsafe { buffer.as_ptr().byte_add(at).cast::<FILE_FULL_DIR_INFO>() };
            let (i, name) = unsafe { (&*info, std::slice::from_raw_parts((&raw const (*info).FileName).cast::<u16>(), (*info).FileNameLength as usize / 2)) };
            if name != [46] && name != [46, 46] {
                each(Entry { name: OsString::from_wide(name), attributes: i.FileAttributes, size: i.EndOfFile as u64, allocated: i.AllocationSize as u64, created: i.CreationTime as u64, written: i.LastWriteTime as u64 });
            }
            match i.NextEntryOffset {
                0 => break,
                next => at += next as usize,
            }
        }
    }
}

/// More of them only wait for each other: the disk and Windows' own locks are the limit.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8)
}

/// `f` of every item, in their order, with several threads.
pub fn each<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut mine = vec![];
        loop {
            let i = next.fetch_add(1, Relaxed);
            let Some(item) = items.get(i) else { return mine };
            mine.push((i, f(item)));
        }
    };
    let mut all: Vec<(usize, R)> = std::thread::scope(|s| {
        let all: Vec<_> = (0..threads().min(items.len())).map(|_| s.spawn(work)).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    all.sort_by_key(|r| r.0);
    all.into_iter().map(|r| r.1).collect()
}

/// Folders still to read, and how many threads are reading one now.
struct Queue<D> {
    state: Mutex<(Vec<(PathBuf, D)>, usize)>,
    news: Condvar,
}

pub struct Walk<'a, E, F> {
    pub stop: &'a AtomicBool,
    /// Whether to go into a folder, given its path from the root, and what to remember about it.
    pub enter: E,
    /// Takes a file: its folder's path from the root, what was remembered about the folder, and the file.
    pub file: F,
}

impl<E, F> Walk<'_, E, F> {
    /// Goes through `root`. Each thread gathers a `T` of its own. Also says whether some folder could not be read for
    /// lack of permission.
    pub fn run<D: Send, T: Default + Send>(&self, root: &Path, first: D) -> (Vec<T>, bool)
    where
        E: Fn(&Path, &D, &Entry) -> Option<D> + Sync,
        F: Fn(&mut T, &Path, &D, Entry) + Sync,
    {
        let queue = Queue { state: Mutex::new((vec![(PathBuf::new(), first)], 0)), news: Condvar::new() };
        let denied = AtomicBool::new(false);
        let work = || {
            let mut mine = T::default();
            let mut buffer = vec![0u64; 8 << 10];
            loop {
                let mut state = queue.state.lock().unwrap();
                let (dir, about) = loop {
                    if self.stop.load(Relaxed) {
                        queue.news.notify_all();
                        return mine;
                    }
                    if let Some(next) = state.0.pop() {
                        state.1 += 1;
                        break next;
                    }
                    if state.1 == 0 {
                        return mine;
                    }
                    state = queue.news.wait(state).unwrap();
                };
                drop(state);
                let mut inside = vec![];
                // Windows lets the user keep Downloads or Documents behind a link: only the root is followed.
                let read = list(&root.join(&dir), dir.as_os_str().is_empty(), &mut buffer, |e| {
                    if e.attributes & REPARSE != 0 || self.stop.load(Relaxed) {
                    } else if e.attributes & DIRECTORY == 0 {
                        (self.file)(&mut mine, &dir, &about, e);
                    } else {
                        let path = dir.join(&e.name);
                        if let Some(about) = (self.enter)(&path, &about, &e) {
                            inside.push((path, about));
                        }
                    }
                });
                denied.fetch_or(read.is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied), Relaxed);
                let mut state = queue.state.lock().unwrap();
                state.0.append(&mut inside);
                state.1 -= 1;
                // More work, or none left at all.
                queue.news.notify_all();
            }
        };
        let gathered = std::thread::scope(|s| {
            let all: Vec<_> = (0..threads()).map(|_| s.spawn(work)).collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        (gathered, denied.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn answers_come_in_the_order_of_what_was_asked() {
        let items: Vec<u32> = (0..500).collect();
        assert_eq!(each(&items, |n| n * 2), items.iter().map(|n| n * 2).collect::<Vec<_>>());
        assert!(each(&[] as &[u32], |n| *n).is_empty());
    }

    #[test]
    fn every_file_is_seen_once_and_links_are_not_followed() {
        let dir = crate::sys::test_dir("walk");
        let root = dir.join("root");
        for i in 0..40 {
            let inner = root.join(format!("folder {}/inner {i}", i % 7));
            fs::create_dir_all(&inner).unwrap();
            for n in 0..30 {
                fs::write(inner.join(format!("a rather long name of a file, number {n}")), "ab").unwrap();
            }
        }
        fs::create_dir_all(dir.join("outside")).unwrap();
        fs::write(dir.join("outside/secret"), "no").unwrap();
        let link = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).args([root.join("link"), dir.join("outside")]).output().unwrap();
        assert!(link.status.success());
        let stop = AtomicBool::new(false);
        let walk = Walk {
            stop: &stop,
            enter: |path: &Path, depth: &usize, _: &Entry| (path != Path::new("folder 3")).then_some(depth + 1),
            file: |all: &mut Vec<(PathBuf, u64)>, dir: &Path, depth: &usize, e: Entry| {
                assert_eq!(*depth, 2);
                all.push((dir.join(e.name), e.size));
            },
        };
        let (parts, denied) = walk.run(&root, 0usize);
        let mut all: Vec<_> = parts.into_iter().flatten().collect();
        let found = all.len();
        all.sort();
        all.dedup();
        // Six of the forty are in the folder left out.
        assert_eq!((found, all.len(), denied), (34 * 30, 34 * 30, false));
        assert!(all.iter().all(|f| f.1 == 2 && fs::metadata(root.join(&f.0)).is_ok()));
        stop.store(true, Relaxed);
        assert!(walk.run::<_, Vec<(PathBuf, u64)>>(&root, 0usize).0.iter().all(Vec::is_empty));
        fs::remove_dir_all(dir).unwrap();
    }
}
