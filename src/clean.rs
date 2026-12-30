//! Finds files that can be removed and, apart, removes the ones chosen. The places are a closed list, and the
//! folders they hang from always come from outside: `Places::real` does not exist in tests.
//!
//! Left out on purpose: Prefetch, WinSxS, Windows\\Installer and Windows.old (Windows needs them or the way back),
//! the logs programs write, Delivery Optimization (it empties itself) and thumbnails (Explorer holds them).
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
    AppCache(Software),
    RecycleBin,
    // These need an administrator.
    WindowsTemp,
    UpdateDownloads,
    SystemReports,
    MemoryDumps,
}

/// Apps whose cache can go.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Software {
    Discord,
    Slack,
    Teams,
    Spotify,
    VsCode,
    Steam,
}

/// The only words the helper takes.
const WORDS: [(&str, Kind); 4] = [("windows-temp", Kind::WindowsTemp), ("update-downloads", Kind::UpdateDownloads), ("system-reports", Kind::SystemReports), ("memory-dumps", Kind::MemoryDumps)];

impl Kind {
    pub fn needs_admin(self) -> bool {
        self.word().is_some()
    }
    pub fn word(self) -> Option<&'static str> {
        WORDS.iter().find(|w| w.1 == self).map(|w| w.0)
    }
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
    /// The user's Roaming AppData.
    pub roaming: Option<PathBuf>,
    /// The folders of Windows and of ProgramData. None if they must not be touched.
    pub windows: Option<PathBuf>,
    pub program_data: Option<PathBuf>,
    /// None if the Recycle Bin must not be touched.
    pub bin: Option<Bin>,
    /// Names of the programs that are running, in lower case ("chrome.exe").
    pub running: fn() -> Vec<String>,
    /// Neither Windows Update nor its downloader is working.
    pub update_idle: fn() -> bool,
    /// Runs this program as administrator with these arguments and returns its exit code.
    pub elevate: fn(&[&str]) -> io::Result<u32>,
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
    /// Its program is running, so it cannot be cleaned now.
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

const KINDS: [Kind; 19] = {
    use Browser::*;
    use Kind::*;
    use Software::*;
    [
        Temp, CrashReports, ShaderCache, WindowsTemp, UpdateDownloads, SystemReports, MemoryDumps,
        AppCache(Discord), AppCache(Slack), AppCache(Teams), AppCache(Spotify), AppCache(VsCode), AppCache(Steam),
        BrowserCache(Edge), BrowserCache(Chrome), BrowserCache(Brave), BrowserCache(Vivaldi), BrowserCache(Opera), BrowserCache(Firefox),
    ]
};

#[cfg(not(test))]
fn known(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = std::ffi::OsString::from_wide(p.as_wide());
        CoTaskMemFree(Some(p.0 as *const _));
        Some(PathBuf::from(path))
    }
}

#[cfg(not(test))]
impl Places {
    /// The places of the user running the program.
    pub fn real() -> Option<Self> {
        use windows::Win32::UI::Shell::*;
        Some(Self {
            local: known(&FOLDERID_LocalAppData)?,
            roaming: known(&FOLDERID_RoamingAppData),
            bin: Some(Bin { look: look_bin, empty: empty_bin }),
            elevate: crate::app::elevated_code,
            ..Self::computer()
        })
    }

    /// Only what belongs to the whole computer, for the helper: nothing of any user. Asks Windows, not the environment.
    pub fn computer() -> Self {
        use windows::Win32::UI::Shell::*;
        Self {
            local: PathBuf::new(),
            roaming: None,
            windows: known(&FOLDERID_Windows),
            program_data: known(&FOLDERID_ProgramData),
            bin: None,
            running: crate::procs::running,
            update_idle,
            elevate: |_| Err(io::ErrorKind::PermissionDenied.into()),
        }
    }
}

#[cfg(not(test))]
fn update_idle() -> bool {
    use windows::{Win32::System::Services::*, core::w};
    unsafe {
        let Ok(manager) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else { return false };
        let stopped = [w!("wuauserv"), w!("bits")].into_iter().all(|name| {
            let Ok(service) = OpenServiceW(manager, name, SERVICE_QUERY_STATUS) else { return false };
            let mut status = SERVICE_STATUS::default();
            let ok = QueryServiceStatus(service, &mut status).is_ok() && status.dwCurrentState == SERVICE_STOPPED;
            let _ = CloseServiceHandle(service);
            ok
        });
        let _ = CloseServiceHandle(manager);
        stopped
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

/// The programs that keep a cache in use.
fn programs(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::BrowserCache(Browser::Edge) => &["msedge.exe"],
        Kind::BrowserCache(Browser::Chrome) => &["chrome.exe"],
        Kind::BrowserCache(Browser::Brave) => &["brave.exe"],
        Kind::BrowserCache(Browser::Vivaldi) => &["vivaldi.exe"],
        Kind::BrowserCache(Browser::Opera) => &["opera.exe"],
        Kind::BrowserCache(Browser::Firefox) => &["firefox.exe"],
        Kind::AppCache(Software::Discord) => &["discord.exe"],
        Kind::AppCache(Software::Slack) => &["slack.exe"],
        Kind::AppCache(Software::Teams) => &["teams.exe", "ms-teams.exe"],
        Kind::AppCache(Software::Spotify) => &["spotify.exe"],
        Kind::AppCache(Software::VsCode) => &["code.exe"],
        Kind::AppCache(Software::Steam) => &["steam.exe", "steamwebhelper.exe"],
        _ => &[],
    }
}

fn busy(places: &Places, kind: Kind) -> bool {
    if kind == Kind::UpdateDownloads {
        return !(places.update_idle)();
    }
    let open = programs(kind);
    !open.is_empty() && (places.running)().iter().any(|p| open.contains(&p.as_str()))
}

/// `base` joined with `rel`, if every step below `base` is a real folder and not a link. Only `base` is resolved, so
/// a folder swapped for a link later shows up in `is_at`.
fn plain(base: &Path, rel: &Path) -> Option<PathBuf> {
    if !base.is_absolute() {
        return None;
    }
    let mut path = fs::canonicalize(base).ok()?;
    for part in rel.components() {
        path.push(part);
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_dir() || meta.file_attributes() & REPARSE != 0 {
            return None;
        }
    }
    Some(path)
}

/// The folders directly inside one of ours, as paths from `base`.
fn inside(base: &Path, rel: &str) -> Vec<PathBuf> {
    let Some(dir) = plain(base, Path::new(rel)) else { return vec![] };
    let Ok(entries) = fs::read_dir(dir) else { return vec![] };
    entries.flatten().map(|e| Path::new(rel).join(e.file_name())).collect()
}

/// What Chromium, and the apps built on it, make again. Nothing else in their folders is a cache.
const CHROMIUM: [&str; 3] = ["Cache", "Code Cache", "GPUCache"];

fn caches(folders: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    folders.into_iter().flat_map(|p| CHROMIUM.map(|c| p.join(c))).collect()
}

/// The closed list: every folder of this kind that is there now.
fn roots(places: &Places, kind: Kind) -> Vec<PathBuf> {
    let local = places.local.as_path();
    let fixed = |list: &[&str]| -> Vec<PathBuf> { list.iter().map(PathBuf::from).collect() };
    let under = |base: Option<&Path>, rels: Vec<PathBuf>| -> Vec<PathBuf> { base.map_or(vec![], |b| rels.iter().filter_map(|rel| plain(b, rel)).collect()) };
    let roaming = |folders: &[&str]| under(places.roaming.as_deref(), caches(fixed(folders)));
    let windows = places.windows.as_deref();
    // Each profile has its own.
    let chromium = |data: &str| caches(inside(local, data));
    let rels: Vec<PathBuf> = match kind {
        Kind::Temp => fixed(&["Temp"]),
        Kind::CrashReports => fixed(&["CrashDumps", "Microsoft/Windows/WER/ReportArchive", "Microsoft/Windows/WER/ReportQueue"]),
        Kind::ShaderCache => fixed(&["D3DSCache", "NVIDIA/DXCache", "NVIDIA/GLCache", "AMD/DxCache", "AMD/DxcCache", "AMD/GLCache", "Intel/ShaderCache"]),
        Kind::BrowserCache(Browser::Edge) => chromium("Microsoft/Edge/User Data"),
        Kind::BrowserCache(Browser::Chrome) => chromium("Google/Chrome/User Data"),
        Kind::BrowserCache(Browser::Brave) => chromium("BraveSoftware/Brave-Browser/User Data"),
        Kind::BrowserCache(Browser::Vivaldi) => chromium("Vivaldi/User Data"),
        Kind::BrowserCache(Browser::Opera) => caches(fixed(&["Opera Software/Opera Stable"])),
        Kind::BrowserCache(Browser::Firefox) => inside(local, "Mozilla/Firefox/Profiles").iter().map(|p| p.join("cache2")).collect(),
        Kind::AppCache(Software::Discord) => return roaming(&["discord"]),
        Kind::AppCache(Software::Slack) => return roaming(&["Slack"]),
        Kind::AppCache(Software::VsCode) => {
            // CachedData is the compiled code of the editor, made again on the next start.
            let mut all = roaming(&["Code"]);
            all.extend(under(places.roaming.as_deref(), fixed(&["Code/CachedData"])));
            return all;
        }
        Kind::AppCache(Software::Teams) => {
            // The classic one, then the new one, which keeps a browser profile per account.
            let mut all = roaming(&["Microsoft/Teams"]);
            let new = chromium("Packages/MSTeams_8wekyb3d8bbwe/LocalCache/Microsoft/MSTeams/EBWebView");
            all.extend(under(Some(local), new));
            return all;
        }
        // Not `Storage` nor `Data`: the music kept to play without a connection is there.
        Kind::AppCache(Software::Spotify) => caches(fixed(&["Spotify/Browser", "Spotify/Browser/Default"])),
        // The rest of htmlcache holds the sign-in of the store.
        Kind::AppCache(Software::Steam) => caches(fixed(&["Steam/htmlcache", "Steam/htmlcache/Default"])),
        Kind::WindowsTemp => return under(windows, fixed(&["Temp"])),
        Kind::UpdateDownloads => return under(windows, fixed(&["SoftwareDistribution/Download"])),
        Kind::SystemReports => return under(places.program_data.as_deref(), fixed(&["Microsoft/Windows/WER/ReportArchive", "Microsoft/Windows/WER/ReportQueue"])),
        // The folder of Windows itself is only there for MEMORY.DMP: see `only`.
        Kind::MemoryDumps => return under(windows, fixed(&["Minidump", ""])),
        Kind::RecycleBin => vec![],
    };
    under(Some(local), rels)
}

/// The one file that may go from this folder, if not all of it may.
fn only(kind: Kind, root: &Path) -> Option<&'static str> {
    (kind == Kind::MemoryDumps && !root.ends_with("Minidump")).then_some("MEMORY.DMP")
}

/// Adds the files under `root`; with `before`, only those created and written earlier than that. Returns whether
/// Windows did not let it look somewhere.
fn walk(root: &Path, index: usize, only: Option<&str>, before: Option<SystemTime>, progress: &Progress, files: &mut Vec<Found>) -> bool {
    let mut hidden = false;
    let mut add = |path: PathBuf, meta: &fs::Metadata| {
        let old = |time: io::Result<SystemTime>| before.is_none_or(|b| time.is_ok_and(|t| t < b));
        if old(meta.created()) && old(meta.modified()) {
            files.push(Found { root: index, path, size: meta.file_size(), written: meta.last_write_time() });
            progress.files.fetch_add(1, Relaxed);
        }
    };
    if let Some(name) = only {
        if let Ok(meta) = root.join(name).symlink_metadata()
            && !meta.is_dir()
            && meta.file_attributes() & REPARSE == 0
        {
            add(name.into(), &meta);
        }
        return false;
    }
    let mut stack = vec![PathBuf::new()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(root.join(&dir)) {
            Ok(entries) => entries,
            Err(e) => {
                hidden |= e.kind() == io::ErrorKind::PermissionDenied;
                continue;
            }
        };
        for entry in entries.flatten() {
            if progress.stop.load(Relaxed) {
                return hidden;
            }
            // On Windows this comes with the listing: the file is not opened.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_attributes() & REPARSE != 0 {
                continue;
            }
            let path = dir.join(entry.file_name());
            if meta.is_dir() {
                stack.push(path);
            } else {
                add(path, &meta);
            }
        }
    }
    hidden
}

/// Temporary folders: only what has been left alone goes, and emptied folders with it.
fn temporary(kind: Kind) -> bool {
    matches!(kind, Kind::Temp | Kind::WindowsTemp)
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
        let roots = roots(places, kind);
        let mut files = vec![];
        let mut hidden = false;
        for (i, root) in roots.iter().enumerate() {
            hidden |= walk(root, i, only(kind, root), temporary(kind).then_some(cutoff), progress, &mut files);
        }
        // A folder only an administrator can list is offered anyway, with nothing counted.
        if !files.is_empty() || hidden && kind.needs_admin() {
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
        let allowed = roots(places, group.kind);
        let mut folders = HashSet::new();
        for found in &group.files {
            if progress.stop.load(Relaxed) {
                return out;
            }
            progress.files.fetch_add(1, Relaxed);
            let root = group.roots.get(found.root).filter(|r| allowed.contains(r));
            let inside = found.path.components().all(|c| matches!(c, Component::Normal(_)));
            let Some(root) = root.filter(|r| inside && only(group.kind, r).is_none_or(|name| found.path == Path::new(name))) else {
                out.changed += 1;
                continue;
            };
            if remove(&root.join(&found.path), found, &mut out) && temporary(group.kind) {
                let parents = found.path.ancestors().skip(1).filter(|p| !p.as_os_str().is_empty());
                folders.extend(parents.map(|p| (found.root, p.to_path_buf())));
            }
        }
        prune(&group.roots, folders);
    }
    out
}

/// The argument that starts the elevated helper: `--clean-windows <word,word> <days>`.
pub const HELPER: &str = "--clean-windows";

/// What the helper was asked, if it is something it does. No paths come from outside.
pub fn request(args: &[String]) -> Option<(Vec<Kind>, u32)> {
    let [flag, words, days] = args else { return None };
    let days = crate::settings::AGES.into_iter().find(|a| *days == a.to_string()).filter(|_| flag == HELPER)?;
    let kinds = words.split(',').map(|w| WORDS.iter().find(|k| k.0 == w).map(|k| k.1)).collect::<Option<Vec<_>>>()?;
    Some((kinds, days))
}

// The answer goes in the exit code, so the elevated process writes nowhere. The high bits tell it from a crash or a
// refusal; then one for "something stayed" and the kilobytes freed.
const ANSWER: u32 = 0x4000_0000;
const STAYED: u32 = 1 << 29;

/// What the helper does, with places it worked out itself. Returns its exit code.
pub fn helper(places: &Places, kinds: &[Kind], days: u32) -> u32 {
    let progress = Progress::default();
    let out = clean(places, &analyze_only(places, days, kinds, &progress), &progress);
    let stayed = out.in_use + out.changed + out.failed > 0;
    ANSWER | if stayed { STAYED } else { 0 } | out.freed.div_ceil(1024).min(u64::from(STAYED) - 1) as u32
}

/// Bytes freed and whether something stayed. None if that is not an answer of the helper.
pub fn answer(code: u32) -> Option<(u64, bool)> {
    (code & 0xC000_0000 == ANSWER).then_some((u64::from(code & (STAYED - 1)) * 1024, code & STAYED != 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::FileTimes, os::windows::fs::FileTimesExt, sync::atomic::AtomicU64};

    fn nothing() -> Vec<String> {
        vec![]
    }

    fn places(name: &str) -> Places {
        let dir = crate::sys::test_dir(name);
        Places { local: dir, roaming: None, windows: None, program_data: None, bin: None, running: nothing, update_idle: || true, elevate: |_| Err(io::ErrorKind::PermissionDenied.into()) }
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

    /// All the places, inside one temporary folder.
    fn whole(name: &str) -> (Places, PathBuf) {
        let mut p = places(name);
        let dir = p.local.clone();
        (p.local, p.roaming) = (dir.join("local"), Some(dir.join("roaming")));
        (p.windows, p.program_data) = (Some(dir.join("windows")), Some(dir.join("data")));
        (p, dir)
    }

    #[test]
    fn only_the_caches_of_apps() {
        let (p, dir) = whole("apps");
        let teams = "local/Packages/MSTeams_8wekyb3d8bbwe/LocalCache/Microsoft/MSTeams";
        let wanted = [
            "roaming/discord/Cache/Cache_Data/a".into(), "roaming/Slack/Code Cache/js/b".into(), "roaming/Code/CachedData/x/c".into(),
            "roaming/Code/GPUCache/d".into(), "roaming/Microsoft/Teams/Cache/e".into(), format!("{teams}/EBWebView/WV2Profile_tfw/Cache/f"),
            "local/Spotify/Browser/Cache/g".into(), "local/Steam/htmlcache/Code Cache/h".into(), "local/Steam/htmlcache/Default/Cache/i".into(),
        ]
        .map(|f: String| make(&dir, &f, 3));
        let kept = [
            "roaming/discord/Local Storage/leveldb/a".into(), "roaming/discord/Cookies".into(), "roaming/discord/settings.json".into(),
            "roaming/Slack/storage/root-state.json".into(), "roaming/Slack/Service Worker/CacheStorage/a".into(), "roaming/Code/User/settings.json".into(),
            "roaming/Code/Backups/a".into(), "roaming/Code/CachedExtensionVSIXs/a".into(), "roaming/Microsoft/Teams/desktop-config.json".into(),
            format!("{teams}/EBWebView/WV2Profile_tfw/Cookies"), format!("{teams}/app_settings.json"), "local/Spotify/Storage/offline".into(),
            "local/Spotify/Data/a".into(), "local/Steam/htmlcache/Cookies".into(), "local/Steam/htmlcache/Local Storage/a".into(),
        ]
        .map(|f: String| make(&dir, &f, 3));
        let groups = run(&p);
        assert_eq!(groups.len(), 6);
        assert!(groups.iter().all(|g| matches!(g.kind, Kind::AppCache(_)) && !g.busy));
        assert_eq!(wipe(&p, &groups), Outcome { removed: 9, freed: 27, ..Default::default() });
        assert!(wanted.iter().all(|f| !f.exists()) && kept.iter().all(|f| f.exists()));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_running_app_is_left_alone() {
        let (mut p, dir) = whole("app-busy");
        p.running = || vec!["ms-teams.exe".into(), "discord.exe".into()];
        let files = ["roaming/discord/Cache/a", "roaming/Microsoft/Teams/Cache/b", "roaming/Slack/Cache/c"].map(|f| make(&dir, f, 1));
        let groups = run(&p);
        assert_eq!(groups.iter().map(|g| g.busy).collect::<Vec<_>>(), [true, false, true]);
        assert_eq!(wipe(&p, &groups), Outcome { removed: 1, freed: 1, in_use: 2, ..Default::default() });
        assert!(files[0].exists() && files[1].exists() && !files[2].exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_needs_an_administrator() {
        let (p, dir) = whole("admin");
        let wanted = [
            "windows/Temp/x/old", "windows/SoftwareDistribution/Download/y/update", "data/Microsoft/Windows/WER/ReportArchive/r",
            "data/Microsoft/Windows/WER/ReportQueue/q", "windows/Minidump/m.dmp", "windows/MEMORY.DMP",
        ]
        .map(|f| make(&dir, f, 2000));
        let recent = dir.join("windows/Temp/recent");
        fs::write(&recent, "new").unwrap();
        let kept = [
            "windows/notepad.exe", "windows/Prefetch/a.pf", "windows/Logs/CBS/cbs.log", "windows/SoftwareDistribution/DataStore/db",
            "windows/Installer/a.msi", "data/Microsoft/Windows/WER/Temp/t", "data/Other/o",
        ]
        .map(|f| make(&dir, f, 3));
        let groups = run(&p);
        assert!(groups.iter().all(|g| g.kind.needs_admin() && !g.busy));
        assert_eq!(groups.iter().map(|g| g.count).sum::<usize>(), wanted.len());

        // The folder of Windows is a root only for its one file.
        let mut forged = groups.iter().find(|g| g.kind == Kind::MemoryDumps).unwrap().clone();
        let meta = fs::metadata(&kept[0]).unwrap();
        forged.files = vec![Found { root: forged.roots.len() - 1, path: "notepad.exe".into(), size: 3, written: meta.last_write_time() }];
        assert_eq!(wipe(&p, &[forged]), Outcome { changed: 1, ..Default::default() });

        let kinds: Vec<Kind> = WORDS.iter().map(|w| w.1).collect();
        assert_eq!(answer(helper(&p, &kinds, 1)), Some((12_288, false)));
        assert!(wanted.iter().all(|f| !f.exists()) && kept.iter().all(|f| f.exists()) && recent.exists());
        assert!(dir.join("windows/Temp").exists() && !dir.join("windows/Temp/x").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn downloads_of_updates_stay_while_windows_works_on_them() {
        let (mut p, dir) = whole("updates");
        p.update_idle = || false;
        let file = make(&dir, "windows/SoftwareDistribution/Download/a", 1);
        assert!(run(&p)[0].busy);
        assert_eq!(answer(helper(&p, &[Kind::UpdateDownloads], 1)), Some((0, true)));
        assert!(file.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_helper_does_not_follow_planted_junctions() {
        let (p, dir) = whole("planted");
        let other = crate::sys::test_dir("planted-target");
        let precious = make(&other, "file", 4);
        fs::create_dir_all(dir.join("windows/Temp")).unwrap();
        fs::create_dir_all(dir.join("data/Microsoft/Windows/WER")).unwrap();
        junction(&dir.join("windows/Temp/link"), &other);
        junction(&dir.join("windows/Minidump"), &other);
        junction(&dir.join("data/Microsoft/Windows/WER/ReportQueue"), &other);
        let kinds: Vec<Kind> = WORDS.iter().map(|w| w.1).collect();
        assert_eq!(answer(helper(&p, &kinds, 1)), Some((0, false)));
        assert!(precious.exists());
        // Swapped in after looking, by the folder that is a root itself.
        let mine = make(&dir, "data/Microsoft/Windows/WER/ReportArchive/file", 4);
        let groups = run(&p);
        fs::rename(mine.parent().unwrap(), dir.join("moved")).unwrap();
        junction(&dir.join("data/Microsoft/Windows/WER/ReportArchive"), &other);
        assert_eq!(wipe(&p, &groups), Outcome { changed: 1, ..Default::default() });
        assert!(precious.exists());
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(other).unwrap();
    }

    #[test]
    fn the_helper_takes_nothing_but_its_words() {
        let ask = |line: &str| request(&line.split('|').map(String::from).collect::<Vec<_>>());
        assert_eq!(ask("--clean-windows|windows-temp,memory-dumps|7"), Some((vec![Kind::WindowsTemp, Kind::MemoryDumps], 7)));
        for line in [
            "--clean-windows|temp|1", r"--clean-windows|C:\Windows|1", "--clean-windows|windows-temp,|1", "--clean-windows||1",
            "--clean-windows|windows-temp|0", "--clean-windows|windows-temp|2", "--clean-windows|windows-temp|x", "--clean-windows|windows-temp",
            "--clean-windows|windows-temp|1|x", "--other|windows-temp|1",
        ] {
            assert_eq!(ask(line), None, "{line}");
        }
        for code in [0, 1, 3, 0xC000_0409, 0x8000_0003] {
            assert_eq!(answer(code), None, "{code}");
        }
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
