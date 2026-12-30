//! Finds files that can be removed and, apart, removes the ones chosen. The places are a closed list, and the
//! folders they hang from always come from outside: `Places::real` does not exist in tests.
use std::{
    collections::HashSet,
    fs::{self, File},
    io,
    os::windows::{ffi::OsStringExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    time::{Duration, SystemTime},
};
use windows::Win32::{Foundation::{ERROR_SHARING_VIOLATION, HANDLE}, Storage::FileSystem::*};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Browser {
    Edge,
    Chrome,
    Brave,
    Vivaldi,
    Opera,
    Firefox,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Temp,
    CrashReports,
    ShaderCache,
    BrowserCache(Browser),
    RecycleBin,
}

/// Items and bytes in the Recycle Bin.
pub type BinState = (u64, u64);

#[derive(Clone, Copy)]
pub struct Bin {
    pub look: fn() -> Option<BinState>,
    /// Whether it worked.
    pub empty: fn() -> bool,
}

#[derive(Clone)]
pub struct Places {
    /// The user's Local AppData.
    pub local: PathBuf,
    /// None if the Recycle Bin must not be touched.
    pub bin: Option<Bin>,
    /// Names of the programs that are running, in lower case ("chrome.exe").
    pub running: fn() -> Vec<String>,
}

/// One file as it was when it was found.
#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    /// Which of `Group::roots` it hangs from, and the path from there.
    pub root: usize,
    pub path: PathBuf,
    pub size: u64,
    /// Last write, as Windows counts it.
    pub written: u64,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Group {
    pub kind: Kind,
    /// Resolved, without links.
    pub roots: Vec<PathBuf>,
    /// The largest first. Empty for the Recycle Bin.
    pub files: Vec<Found>,
    /// Files, or things in the Recycle Bin.
    pub count: usize,
    pub bytes: u64,
    /// Its browser is open, so it cannot be cleaned now.
    pub busy: bool,
}

/// Shared with the window while it works.
#[derive(Default)]
pub struct Progress {
    pub stop: AtomicBool,
    pub files: AtomicUsize,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Outcome {
    pub removed: usize,
    pub freed: u64,
    /// Another program was using them.
    pub in_use: usize,
    /// They changed since the analysis, or are not where they were.
    pub changed: usize,
    pub failed: usize,
}

const REPARSE: u32 = 0x400;

const KINDS: [Kind; 9] = {
    use Browser::*;
    use Kind::*;
    [Temp, CrashReports, ShaderCache, BrowserCache(Edge), BrowserCache(Chrome), BrowserCache(Brave), BrowserCache(Vivaldi), BrowserCache(Opera), BrowserCache(Firefox)]
};

#[cfg(not(test))]
impl Places {
    /// The places of the user running the program.
    pub fn real() -> Option<Self> {
        use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
        let local = unsafe {
            let p = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok()?;
            let path = std::ffi::OsString::from_wide(p.as_wide());
            CoTaskMemFree(Some(p.0 as *const _));
            PathBuf::from(path)
        };
        Some(Self { local, bin: Some(Bin { look: look_bin, empty: empty_bin }), running: crate::procs::running })
    }
}

#[cfg(not(test))]
fn look_bin() -> Option<BinState> {
    use windows::{Win32::UI::Shell::*, core::PCWSTR};
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.ok()?;
    Some((info.i64NumItems as u64, info.i64Size as u64))
}

#[cfg(not(test))]
fn empty_bin() -> bool {
    use windows::{Win32::UI::Shell::*, core::PCWSTR};
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) }.is_ok()
}

fn exe(browser: Browser) -> &'static str {
    match browser {
        Browser::Edge => "msedge.exe",
        Browser::Chrome => "chrome.exe",
        Browser::Brave => "brave.exe",
        Browser::Vivaldi => "vivaldi.exe",
        Browser::Opera => "opera.exe",
        Browser::Firefox => "firefox.exe",
    }
}

fn busy(places: &Places, kind: Kind) -> bool {
    matches!(kind, Kind::BrowserCache(b) if (places.running)().iter().any(|p| p == exe(b)))
}

/// `local` joined with `rel`, resolved, if every step down is a real folder and not a link.
fn plain(local: &Path, rel: &Path) -> Option<PathBuf> {
    let mut path = local.to_path_buf();
    for part in rel.components() {
        path.push(part);
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_dir() || meta.file_attributes() & REPARSE != 0 {
            return None;
        }
    }
    fs::canonicalize(path).ok()
}

/// The folders directly inside one of ours, as paths from `local`.
fn inside(local: &Path, rel: &str) -> Vec<PathBuf> {
    let Some(dir) = plain(local, Path::new(rel)) else { return vec![] };
    let Ok(entries) = fs::read_dir(dir) else { return vec![] };
    entries.flatten().map(|e| Path::new(rel).join(e.file_name())).collect()
}

/// The closed list: every folder of this kind that is there now.
fn roots(local: &Path, kind: Kind) -> Vec<PathBuf> {
    let fixed = |list: &[&str]| list.iter().map(PathBuf::from).collect();
    let chromium = |data: &str| -> Vec<PathBuf> {
        inside(local, data).iter().flat_map(|p| ["Cache", "Code Cache", "GPUCache"].map(|c| p.join(c))).collect()
    };
    let rels: Vec<PathBuf> = match kind {
        Kind::Temp => fixed(&["Temp"]),
        Kind::CrashReports => fixed(&["CrashDumps", "Microsoft/Windows/WER/ReportArchive", "Microsoft/Windows/WER/ReportQueue"]),
        Kind::ShaderCache => fixed(&["D3DSCache", "NVIDIA/DXCache", "NVIDIA/GLCache", "AMD/DxCache", "AMD/DxcCache", "AMD/GLCache", "Intel/ShaderCache"]),
        Kind::BrowserCache(Browser::Edge) => chromium("Microsoft/Edge/User Data"),
        Kind::BrowserCache(Browser::Chrome) => chromium("Google/Chrome/User Data"),
        Kind::BrowserCache(Browser::Brave) => chromium("BraveSoftware/Brave-Browser/User Data"),
        Kind::BrowserCache(Browser::Vivaldi) => chromium("Vivaldi/User Data"),
        Kind::BrowserCache(Browser::Opera) => fixed(&["Opera Software/Opera Stable/Cache", "Opera Software/Opera Stable/Code Cache", "Opera Software/Opera Stable/GPUCache"]),
        Kind::BrowserCache(Browser::Firefox) => inside(local, "Mozilla/Firefox/Profiles").iter().map(|p| p.join("cache2")).collect(),
        Kind::RecycleBin => vec![],
    };
    rels.iter().filter_map(|rel| plain(local, rel)).collect()
}

/// Adds the files under `root`; with `before`, only those created and written earlier than that.
fn walk(root: &Path, index: usize, before: Option<SystemTime>, progress: &Progress, files: &mut Vec<Found>) {
    let mut stack = vec![PathBuf::new()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(root.join(&dir)) else { continue };
        for entry in entries.flatten() {
            if progress.stop.load(Relaxed) {
                return;
            }
            // On Windows this comes with the listing: the file is not opened.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_attributes() & REPARSE != 0 {
                continue;
            }
            let path = dir.join(entry.file_name());
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            let old = |time: io::Result<SystemTime>| before.is_none_or(|b| time.is_ok_and(|t| t < b));
            if old(meta.created()) && old(meta.modified()) {
                files.push(Found { root: index, path, size: meta.file_size(), written: meta.last_write_time() });
                progress.files.fetch_add(1, Relaxed);
            }
        }
    }
}

/// Looks and changes nothing. Groups with nothing in them are left out.
pub fn analyze(places: &Places, temp_days: u32, progress: &Progress) -> Vec<Group> {
    let mut groups = analyze_only(places, temp_days, &KINDS, progress);
    if let Some(bin) = places.bin
        && let Some((count, bytes)) = (bin.look)()
        && count > 0
        && !progress.stop.load(Relaxed)
    {
        groups.push(Group { kind: Kind::RecycleBin, roots: vec![], files: vec![], count: count as usize, bytes, busy: false });
    }
    groups
}

/// The same for some kinds, without the Recycle Bin.
pub fn analyze_only(places: &Places, temp_days: u32, kinds: &[Kind], progress: &Progress) -> Vec<Group> {
    let age = Duration::from_secs(u64::from(temp_days) * 86_400);
    let cutoff = SystemTime::now().checked_sub(age).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut groups = vec![];
    for &kind in kinds {
        let roots = roots(&places.local, kind);
        let mut files = vec![];
        for (i, root) in roots.iter().enumerate() {
            walk(root, i, (kind == Kind::Temp).then_some(cutoff), progress, &mut files);
        }
        if !files.is_empty() {
            files.sort_by_key(|f| std::cmp::Reverse(f.size));
            let bytes = files.iter().map(|f| f.size).sum();
            groups.push(Group { kind, roots, count: files.len(), bytes, busy: busy(places, kind), files });
        }
    }
    if progress.stop.load(Relaxed) { vec![] } else { groups }
}

/// Opens a file or folder to delete it, only if nothing else has it open. A link is opened itself.
fn hold(path: &Path) -> io::Result<File> {
    File::options()
        .access_mode((DELETE | FILE_READ_ATTRIBUTES).0)
        .share_mode(0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(path)
}

/// What is open is really at `path`: no folder on the way has been swapped for a link.
fn is_at(file: &File, path: &Path) -> bool {
    let mut buf = vec![0u16; 32_768];
    let len = unsafe { GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut buf, FILE_NAME_NORMALIZED) } as usize;
    if len == 0 || len >= buf.len() {
        return false;
    }
    let real = std::ffi::OsString::from_wide(&buf[..len]);
    real == path.as_os_str() || matches!((real.to_str(), path.to_str()), (Some(a), Some(b)) if a.to_lowercase() == b.to_lowercase())
}

/// Marks it to be gone when closed. A folder that is not empty refuses.
fn dispose(file: &File) -> bool {
    let info = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    let size = size_of::<FILE_DISPOSITION_INFO>() as u32;
    unsafe { SetFileInformationByHandle(HANDLE(file.as_raw_handle()), FileDispositionInfo, &info as *const _ as *const _, size) }.is_ok()
}

fn remove(path: &Path, found: &Found, out: &mut Outcome) -> bool {
    let opened = hold(path).and_then(|f| f.metadata().map(|m| (f, m)));
    match opened {
        Ok((file, meta)) => {
            let same = !meta.is_dir()
                && meta.file_attributes() & REPARSE == 0
                && meta.file_size() == found.size
                && meta.last_write_time() == found.written
                && is_at(&file, path);
            if !same {
                out.changed += 1;
            } else if dispose(&file) {
                out.removed += 1;
                out.freed += found.size;
                return true;
            } else {
                out.failed += 1;
            }
        }
        Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32) => out.in_use += 1,
        Err(e) if e.kind() == io::ErrorKind::NotFound => out.changed += 1,
        Err(_) => out.failed += 1,
    }
    false
}

/// Removes these folders if they are empty, deepest first.
fn prune(root_of: &[PathBuf], folders: HashSet<(usize, PathBuf)>) {
    let mut folders: Vec<_> = folders.into_iter().collect();
    folders.sort_by_key(|(_, p)| std::cmp::Reverse(p.components().count()));
    for (root, rel) in folders {
        let path = root_of[root].join(rel);
        if let Ok(dir) = hold(&path)
            && dir.metadata().is_ok_and(|m| m.is_dir() && m.file_attributes() & REPARSE == 0)
            && is_at(&dir, &path)
        {
            dispose(&dir);
        }
    }
}

/// Removes exactly the files listed in `groups`, checking each one again first.
pub fn clean(places: &Places, groups: &[Group], progress: &Progress) -> Outcome {
    let mut out = Outcome::default();
    for group in groups {
        if progress.stop.load(Relaxed) {
            break;
        }
        if group.kind == Kind::RecycleBin {
            let same = |b: &Bin| (b.look)() == Some((group.count as u64, group.bytes));
            match places.bin.filter(same) {
                Some(bin) if (bin.empty)() => {
                    out.removed += group.count;
                    out.freed += group.bytes;
                }
                Some(_) => out.failed += group.count,
                None => out.changed += group.count,
            }
            progress.files.fetch_add(group.count, Relaxed);
            continue;
        }
        if busy(places, group.kind) {
            out.in_use += group.files.len();
            progress.files.fetch_add(group.files.len(), Relaxed);
            continue;
        }
        // The group is not trusted: its folders must be on the closed list now.
        let allowed = roots(&places.local, group.kind);
        let mut folders = HashSet::new();
        for found in &group.files {
            if progress.stop.load(Relaxed) {
                return out;
            }
            progress.files.fetch_add(1, Relaxed);
            let root = group.roots.get(found.root).filter(|r| allowed.contains(r));
            let inside = found.path.components().all(|c| matches!(c, Component::Normal(_)));
            let Some(root) = root.filter(|_| inside) else {
                out.changed += 1;
                continue;
            };
            if remove(&root.join(&found.path), found, &mut out) && group.kind == Kind::Temp {
                let parents = found.path.ancestors().skip(1).filter(|p| !p.as_os_str().is_empty());
                folders.extend(parents.map(|p| (found.root, p.to_path_buf())));
            }
        }
        prune(&group.roots, folders);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::FileTimes, os::windows::fs::FileTimesExt, sync::atomic::AtomicU64};

    fn nothing() -> Vec<String> {
        vec![]
    }

    fn places(name: &str) -> Places {
        Places { local: crate::sys::test_dir(name), bin: None, running: nothing }
    }

    fn age(path: &Path, days: u64) {
        let then = SystemTime::now() - Duration::from_secs(days * 86_400);
        File::options().write(true).open(path).unwrap().set_times(FileTimes::new().set_created(then).set_modified(then)).unwrap();
    }

    /// A file of `size` bytes, ten days old.
    fn make(dir: &Path, rel: &str, size: usize) -> PathBuf {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![1; size]).unwrap();
        age(&path, 10);
        path
    }

    fn junction(link: &Path, target: &Path) {
        // mklink reads a forward slash as a switch.
        let link: PathBuf = link.components().collect();
        let done = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    fn run(places: &Places) -> Vec<Group> {
        analyze(places, 1, &Progress::default())
    }

    fn wipe(places: &Places, groups: &[Group]) -> Outcome {
        clean(places, groups, &Progress::default())
    }

    fn done(places: Places) {
        fs::remove_dir_all(places.local).unwrap();
    }

    #[test]
    fn only_the_closed_list() {
        let p = places("list");
        let chrome = "Google/Chrome/User Data/Default";
        let wanted = [
            "Temp/a", "CrashDumps/b", "Microsoft/Windows/WER/ReportQueue/x/c", "D3DSCache/d", "Intel/ShaderCache/e",
            "Google/Chrome/User Data/Default/Cache/f", "Google/Chrome/User Data/Profile 1/Code Cache/js/g",
            "Opera Software/Opera Stable/GPUCache/h", "Mozilla/Firefox/Profiles/x.default/cache2/entries/i",
        ]
        .map(|f| make(&p.local, f, 3));
        let kept = [
            format!("{chrome}/Cookies"), format!("{chrome}/History"), format!("{chrome}/Sessions/s"),
            format!("{chrome}/Service Worker/CacheStorage/s"), format!("{chrome}/Local Storage/s"),
            "Mozilla/Firefox/Profiles/x.default/cookies.sqlite".into(), "Other/Cache/o".into(), "loose".into(),
        ]
        .map(|f| make(&p.local, &f, 3));
        let groups = run(&p);
        assert_eq!(groups.iter().map(|g| g.count).sum::<usize>(), wanted.len());
        assert!(groups.iter().all(|g| !g.busy && g.bytes == 3 * g.count as u64));
        assert_eq!(wipe(&p, &groups), Outcome { removed: 9, freed: 27, ..Default::default() });
        assert!(wanted.iter().all(|f| !f.exists()) && kept.iter().all(|f| f.exists()));
        done(p);
    }

    #[test]
    fn temp_keeps_recent_files_and_drops_emptied_folders() {
        let p = places("temp");
        let small = make(&p.local, "Temp/one/two/small", 1);
        let big = make(&p.local, "Temp/one/big", 9);
        let new = p.local.join("Temp/kept/new");
        fs::create_dir_all(new.parent().unwrap()).unwrap();
        fs::write(&new, "n").unwrap();
        // Old contents, but it arrived here today.
        let copied = make(&p.local, "Temp/copied", 1);
        let file = File::options().write(true).open(&copied).unwrap();
        file.set_times(FileTimes::new().set_created(SystemTime::now())).unwrap();
        drop(file);
        fs::create_dir_all(p.local.join("Temp/empty-before")).unwrap();

        let groups = run(&p);
        assert_eq!(groups[0].files.iter().map(|f| f.size).collect::<Vec<_>>(), [9, 1]);
        // Added after the analysis.
        let late = make(&p.local, "Temp/one/late", 1);
        assert_eq!(wipe(&p, &groups).removed, 2);
        assert!(!small.exists() && !big.exists() && new.exists() && copied.exists() && late.exists());
        assert!(!p.local.join("Temp/one/two").exists() && p.local.join("Temp/empty-before").exists());

        fs::remove_file(late).unwrap();
        make(&p.local, "Temp/one/last", 1);
        fs::remove_file(new).unwrap();
        fs::remove_file(copied).unwrap();
        wipe(&p, &run(&p));
        assert!(!p.local.join("Temp/one").exists() && p.local.join("Temp").exists());
        done(p);
    }

    #[test]
    fn links_are_neither_entered_nor_followed() {
        let p = places("link");
        let other = crate::sys::test_dir("link-target");
        let precious = make(&other, "file", 4);
        let mine = make(&p.local, "Temp/sub/file", 4);
        // Same size and date, so only where it is tells them apart.
        let times = fs::metadata(&precious).unwrap();
        let file = File::options().write(true).open(&mine).unwrap();
        file.set_times(FileTimes::new().set_modified(times.modified().unwrap())).unwrap();
        drop(file);
        junction(&p.local.join("Temp/link"), &other);
        junction(&p.local.join("CrashDumps"), &other);

        let groups = run(&p);
        assert_eq!((groups.len(), groups[0].count), (1, 1));
        fs::rename(p.local.join("Temp/sub"), p.local.join("moved")).unwrap();
        junction(&p.local.join("Temp/sub"), &other);
        assert_eq!(wipe(&p, &groups), Outcome { changed: 1, ..Default::default() });
        assert!(precious.exists() && p.local.join("moved/file").exists());
        done(p);
        fs::remove_dir_all(other).unwrap();
    }

    #[test]
    fn open_or_modified_files_survive() {
        let p = places("held");
        let open = make(&p.local, "Temp/open", 2);
        let edited = make(&p.local, "Temp/edited", 2);
        let gone = make(&p.local, "Temp/gone", 2);
        let groups = run(&p);
        let held = File::open(&open).unwrap();
        fs::write(&edited, "longer").unwrap();
        fs::remove_file(gone).unwrap();
        assert_eq!(wipe(&p, &groups), Outcome { in_use: 1, changed: 2, ..Default::default() });
        assert!(open.exists() && edited.exists());
        drop(held);
        done(p);
    }

    #[test]
    fn a_running_browser_is_left_alone() {
        static OPEN: AtomicBool = AtomicBool::new(false);
        let mut p = places("busy");
        p.running = || if OPEN.load(Relaxed) { vec!["msedge.exe".into()] } else { vec![] };
        let cached = make(&p.local, "Microsoft/Edge/User Data/Default/Cache/a", 1);
        let groups = run(&p);
        assert!(!groups[0].busy);
        OPEN.store(true, Relaxed);
        assert!(run(&p)[0].busy);
        assert_eq!(wipe(&p, &groups), Outcome { in_use: 1, ..Default::default() });
        assert!(cached.exists());
        done(p);
    }

    #[test]
    fn the_bin_is_emptied_only_if_unchanged() {
        static ITEMS: AtomicU64 = AtomicU64::new(2);
        static EMPTIED: AtomicUsize = AtomicUsize::new(0);
        let mut p = places("bin");
        p.bin = Some(Bin { look: || Some((ITEMS.load(Relaxed), 50)), empty: || EMPTIED.fetch_add(1, Relaxed) == 0 });
        let groups = run(&p);
        assert_eq!((groups[0].kind, groups[0].count, groups[0].bytes), (Kind::RecycleBin, 2, 50));
        ITEMS.store(3, Relaxed);
        assert_eq!(wipe(&p, &groups), Outcome { changed: 2, ..Default::default() });
        assert_eq!(EMPTIED.load(Relaxed), 0);
        ITEMS.store(2, Relaxed);
        assert_eq!(wipe(&p, &groups), Outcome { removed: 2, freed: 50, ..Default::default() });
        assert_eq!(wipe(&p, &groups), Outcome { failed: 2, ..Default::default() });
        ITEMS.store(0, Relaxed);
        assert!(run(&p).is_empty());
        done(p);
    }

    #[test]
    fn a_forged_group_removes_nothing() {
        let p = places("forged");
        make(&p.local, "Temp/real", 1);
        let outside = make(&p.local, "Documents/mine", 1);
        let groups = run(&p);
        let meta = fs::metadata(&outside).unwrap();
        let entry = |path: &str| Found { root: 0, path: path.into(), size: 1, written: meta.last_write_time() };

        let mut forged = groups[0].clone();
        forged.roots = vec![fs::canonicalize(p.local.join("Documents")).unwrap()];
        forged.files = vec![entry("mine")];
        assert_eq!(wipe(&p, &[forged]), Outcome { changed: 1, ..Default::default() });

        let mut forged = groups[0].clone();
        forged.files = vec![entry(r"..\Documents\mine"), entry(outside.to_str().unwrap())];
        assert_eq!(wipe(&p, &[forged]), Outcome { changed: 2, ..Default::default() });
        assert!(outside.exists());
        done(p);
    }

    #[test]
    fn stop_and_long_paths() {
        let p = places("long");
        let long = fs::canonicalize(&p.local).unwrap().join("Temp").join("d".repeat(150)).join("e".repeat(150));
        let file = make(&long, "file", 1);
        let groups = run(&p);
        let progress = Progress::default();
        progress.stop.store(true, Relaxed);
        assert!(analyze(&p, 1, &progress).is_empty());
        assert_eq!(clean(&p, &groups, &progress), Outcome::default());
        assert!(file.exists() && file.as_os_str().len() > 300);
        assert_eq!(wipe(&p, &groups).removed, 1);
        assert!(!file.exists());
        done(p);
    }
}
