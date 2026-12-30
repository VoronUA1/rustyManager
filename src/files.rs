//! Large, duplicate and downloaded files, what fills the disk, and moving files to the Recycle Bin. The folders
//! always come from outside: `Places::real` and the real bin do not exist in tests.
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Read},
    os::windows::{fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::{Component, Path, PathBuf},
    sync::{Mutex, atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed}},
};
use crate::walk::{Entry, Walk, each};
use windows::{
    Win32::{Foundation::*, Security::Cryptography::*, Storage::FileSystem::*, UI::Shell::*},
    core::{PCWSTR, Ref, implement},
};

#[derive(Clone)]
pub struct Places {
    /// The disk to measure, such as "C:\\".
    pub disk: PathBuf,
    /// The user's folder.
    pub home: PathBuf,
    pub downloads: PathBuf,
}

impl Places {
    #[cfg(not(test))]
    pub fn real() -> Option<Self> {
        use std::os::windows::ffi::OsStringExt;
        use windows::Win32::System::Com::CoTaskMemFree;
        let known = |id| unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let path = std::ffi::OsString::from_wide(p.as_wide());
            CoTaskMemFree(Some(p.0 as *const _));
            Some(PathBuf::from(path))
        };
        let windows = known(&FOLDERID_Windows)?;
        let disk = windows.ancestors().last()?.to_path_buf();
        Some(Self { disk, home: known(&FOLDERID_Profile)?, downloads: known(&FOLDERID_Downloads)? })
    }
    /// A folder that stands for the PC.
    pub fn inside(dir: &Path) -> Self {
        Self { disk: dir.into(), home: dir.join("home"), downloads: dir.join("home").join("Downloads") }
    }
}

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
const REPARSE: u32 = 0x400;
/// Offline, or in the cloud: reading it would download it.
const AWAY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
const MB: u64 = 1 << 20;

/// Shared with the window while it works.
#[derive(Default)]
pub struct Progress {
    pub stop: AtomicBool,
    pub files: AtomicUsize,
    pub bytes: AtomicU64,
    /// What has been added to each part of `Breakdown` so far.
    pub parts: [AtomicU64; 5],
    /// The folder being read.
    pub at: Mutex<PathBuf>,
}

impl Progress {
    fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }
    /// What `breakdown` has added up until now, of a disk with this total and free bytes.
    pub fn so_far(&self, (total, free): (u64, u64)) -> Breakdown {
        Breakdown { total, free, parts: std::array::from_fn(|i| self.parts[i].load(Relaxed)) }
    }
}

/// One file as it was when it was found.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub size: u64,
    /// Last write, as Windows counts it.
    pub written: u64,
}

impl Item {
    fn of(path: PathBuf, file: &Entry) -> Self {
        Self { path, size: file.size, written: file.written }
    }
}

/// Every file under `root` that is here: links are not followed and cloud files are not touched. `enter` gets the
/// path of a folder from `root` and what it answered for the one above; `file`, the path from `root` too.
fn walk<D: Send, T: Default + Send>(
    root: &Path,
    first: D,
    progress: &Progress,
    enter: impl Fn(&Path, &D, &Entry) -> Option<D> + Sync,
    file: impl Fn(&mut T, &Path, &D, &Entry) + Sync,
) -> Vec<T> {
    let walk = Walk {
        stop: &progress.stop,
        enter: |path: &Path, above: &D, e: &Entry| {
            if e.attributes & AWAY != 0 {
                return None;
            }
            if let Ok(mut at) = progress.at.try_lock() {
                *at = root.join(path);
            }
            enter(path, above, e)
        },
        file: |all: &mut T, dir: &Path, about: &D, e: Entry| {
            if e.attributes & AWAY == 0 {
                progress.files.fetch_add(1, Relaxed);
                progress.bytes.fetch_add(e.size, Relaxed);
                file(all, dir, about, &e);
            }
        },
    };
    // A folder that cannot be read is left out, so the disk counts it as "other".
    walk.run(root, first).0
}

// ---- what fills the disk ----------------------------------------------------

/// Total and free bytes of the disk that `disk` is on.
pub fn space(disk: &Path) -> Option<(u64, u64)> {
    let wide = crate::sys::wide(&disk.to_string_lossy());
    let (mut total, mut free) = (0, 0);
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), None, Some(&mut total), Some(&mut free)) }.ok()?;
    Some((total, free))
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Breakdown {
    pub total: u64,
    pub free: u64,
    /// Yours, apps, system, Recycle Bin and other, in this order. They add up to what is used.
    pub parts: [u64; 5],
}

const YOURS: usize = 0;
const APPS: usize = 1;
const WINDOWS: usize = 2;
const BIN: usize = 3;
const OTHER: usize = 4;

/// Which part a file is, by its path from the top of the disk. `home` is the user's folder, the same way.
fn part(rel: &Path, home: &[String]) -> usize {
    let names: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    let name = |i: usize| names.get(i).map_or("", |n| n.as_str());
    if !home.is_empty() && names.starts_with(home) {
        return if name(home.len()) == "appdata" { APPS } else { YOURS };
    }
    match name(0) {
        "$recycle.bin" => BIN,
        "windows" | "windows.old" | "recovery" => WINDOWS,
        "pagefile.sys" | "hiberfil.sys" | "swapfile.sys" if names.len() == 1 => WINDOWS,
        "program files" | "program files (x86)" | "programdata" => APPS,
        "users" if name(1) == "public" => YOURS,
        _ => OTHER,
    }
}

/// What was added up may count a file twice (links, compression), so no part takes more than is left.
fn split(total: u64, free: u64, mut sums: [u64; 5]) -> Breakdown {
    let mut left = total.saturating_sub(free);
    for i in [BIN, YOURS, APPS, WINDOWS] {
        sums[i] = sums[i].min(left);
        left -= sums[i];
    }
    sums[OTHER] = left;
    Breakdown { total, free, parts: sums }
}

/// None if stopped or the disk cannot be asked.
pub fn breakdown(places: &Places, progress: &Progress) -> Option<Breakdown> {
    let (total, free) = space(&places.disk)?;
    let home: Vec<String> = places
        .home
        .strip_prefix(&places.disk)
        .map(|h| h.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect())
        .unwrap_or_default();
    // shortcut: WinSxS is mostly second names of files counted elsewhere, so it is not read; its own files
    // end up in "other". Count by file id if the figures must be exact.
    let enter = |rel: &Path, above: &usize, _: &Entry| {
        let decided = rel.components().count() > home.len() + 1;
        (!rel.as_os_str().eq_ignore_ascii_case(r"Windows\WinSxS")).then(|| if decided { *above } else { part(rel, &home) })
    };
    let sums = walk(&places.disk, OTHER, progress, enter, |sums: &mut [u64; 5], dir, above, e| {
        let i = if dir.as_os_str().is_empty() { part(Path::new(&e.name), &home) } else { *above };
        // What it takes, not what it says: compressed and sparse files take less.
        sums[i] += e.allocated;
        progress.parts[i].fetch_add(e.allocated, Relaxed);
    });
    (!progress.stopped()).then(|| split(total, free, std::array::from_fn(|i| sums.iter().map(|s| s[i]).sum())))
}

// ---- large files ------------------------------------------------------------

pub const SMALLEST_LARGE: u64 = 50 * MB;

fn app_data(rel: &Path) -> bool {
    rel.as_os_str().eq_ignore_ascii_case("AppData")
}

/// The user's files of `at_least` bytes, the largest first.
pub fn large(places: &Places, at_least: u64, progress: &Progress) -> Vec<Item> {
    let found = walk(&places.home, (), progress, |rel, _, _| (!app_data(rel)).then_some(()), |all: &mut Vec<Item>, dir, _, e| {
        if e.size >= at_least && e.attributes & (HIDDEN | SYSTEM) == 0 {
            all.push(Item::of(places.home.join(dir).join(&e.name), e));
        }
    });
    let mut found: Vec<_> = found.into_iter().flatten().collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.size));
    found
}

// ---- downloads --------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Type {
    Document,
    Picture,
    Compressed,
    Video,
    Audio,
    App,
    Other,
}

impl Type {
    pub const ALL: [Self; 7] = [Self::Document, Self::Picture, Self::Compressed, Self::Video, Self::Audio, Self::App, Self::Other];

    pub fn of(path: &Path) -> Self {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let lists = [
            (Self::Document, "pdf doc docx xls xlsx ppt pptx odt ods odp txt rtf csv md epub"),
            (Self::Picture, "jpg jpeg png gif bmp webp svg tif tiff heic avif ico psd"),
            (Self::Compressed, "zip rar 7z gz tar bz2 xz zst tgz cab"),
            (Self::Video, "mp4 mkv avi mov wmv webm m4v mpg mpeg flv"),
            (Self::Audio, "mp3 wav flac aac ogg m4a wma opus"),
            (Self::App, "exe msi msix msixbundle appx appxbundle apk iso img"),
        ];
        lists.iter().find(|(_, l)| l.split(' ').any(|e| e == ext)).map_or(Self::Other, |l| l.0)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Download {
    pub item: Item,
    pub kind: Type,
    /// The web site, if the browser wrote it down.
    pub from: Option<String>,
}

/// The web site in the text of a `Zone.Identifier` stream.
fn host_of(zone: &str) -> Option<String> {
    ["HostUrl=", "ReferrerUrl="].iter().find_map(|key| {
        let url = zone.lines().find_map(|l| l.trim().strip_prefix(key))?;
        let (scheme, rest) = url.split_once("://")?;
        if !matches!(scheme, "http" | "https" | "ftp") {
            return None;
        }
        let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.split(':').next()?.to_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host);
        let fine = !host.is_empty() && host.len() <= 253 && host.chars().all(|c| c.is_alphanumeric() || "-._".contains(c));
        fine.then(|| host.to_string())
    })
}

fn source(path: &Path) -> Option<String> {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let mut text = vec![];
    File::open(stream).ok()?.take(8192).read_to_end(&mut text).ok()?;
    host_of(&String::from_utf8_lossy(&text))
}

/// The files directly in Downloads, the newest first. What is inside its folders stays out: an unpacked folder
/// only makes sense whole.
pub fn downloads(places: &Places, progress: &Progress) -> Vec<Download> {
    let found = walk(&places.downloads, (), progress, |_, _, _| None, |all: &mut Vec<Item>, _, _, e| {
        if e.attributes & (HIDDEN | SYSTEM) == 0 {
            all.push(Item::of(places.downloads.join(&e.name), e));
        }
    });
    let found: Vec<Item> = found.into_iter().flatten().collect();
    let from = each(&found, |item| source(&item.path));
    let mut found: Vec<_> = found.into_iter().zip(from).map(|(item, from)| Download { kind: Type::of(&item.path), from, item }).collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.item.written));
    found
}

// ---- duplicates -------------------------------------------------------------

const SMALLEST_COPY: u64 = MB;

/// Opens to read, never asking the cloud for it.
fn open(path: &Path) -> io::Result<File> {
    File::options().read(true).custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL).0).open(path)
}

/// The same for every name of one file (hard links).
fn identity(file: &File) -> Option<(u32, u64)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.ok()?;
    Some((info.dwVolumeSerialNumber, (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64))
}

/// SHA-256 of the first `limit` bytes.
pub(crate) fn hash(path: &Path, limit: u64, progress: &Progress) -> Option<[u8; 32]> {
    let mut from = open(path).ok()?.take(limit);
    let mut handle = BCRYPT_HASH_HANDLE::default();
    unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut handle, None, None, 0) }.ok().ok()?;
    let mut buf = vec![0; (limit as usize).min(1 << 20)];
    let mut out = [0; 32];
    let done = loop {
        if progress.stopped() {
            break false;
        }
        match from.read(&mut buf) {
            Ok(0) => break unsafe { BCryptFinishHash(handle, &mut out, 0) }.is_ok(),
            Ok(n) if unsafe { BCryptHashData(handle, &buf[..n], 0) }.is_ok() => {}
            _ => break false,
        }
    };
    let _ = unsafe { BCryptDestroyHash(handle) };
    done.then_some(out)
}

/// Groups of files with the same size and the same hash of their first `limit` bytes, read by several threads.
fn alike(files: Vec<Item>, limit: u64, progress: &Progress) -> Vec<Vec<Item>> {
    let hashes = each(&files, |f| {
        if let Ok(mut at) = progress.at.try_lock() {
            at.clone_from(&f.path);
        }
        hash(&f.path, limit, progress)
    });
    let mut by: HashMap<(u64, [u8; 32]), Vec<Item>> = HashMap::new();
    for (f, h) in files.into_iter().zip(hashes) {
        if let Some(h) = h {
            by.entry((f.size, h)).or_default().push(f);
        }
    }
    by.into_values().filter(|g| g.len() > 1).collect()
}

/// Groups of the user's files with the same content, the one that wastes most first; in each, the newest first.
/// Empty if stopped.
pub fn duplicates(places: &Places, progress: &Progress) -> Vec<Vec<Item>> {
    let enter = |rel: &Path, _: &(), e: &Entry| {
        let name = e.name.to_string_lossy().to_lowercase();
        (!app_data(rel) && e.attributes & (HIDDEN | SYSTEM) == 0 && !name.starts_with('.') && !["node_modules", "__pycache__", "$recycle.bin"].contains(&name.as_str())).then_some(())
    };
    let found = walk(&places.home, (), progress, enter, |all: &mut Vec<Item>, dir, _, e| {
        if e.size >= SMALLEST_COPY && e.attributes & (HIDDEN | SYSTEM) == 0 {
            all.push(Item::of(places.home.join(dir).join(&e.name), e));
        }
    });
    let mut sizes: HashMap<u64, Vec<Item>> = HashMap::new();
    for item in found.into_iter().flatten() {
        sizes.entry(item.size).or_default().push(item);
    }
    let mut same: Vec<Item> = sizes.into_values().filter(|g| g.len() > 1).flatten().collect();
    // By path, so that of several names of one file the same one always stays.
    same.sort_by(|a, b| a.path.cmp(&b.path));
    let ids = each(&same, |f| if progress.stopped() { None } else { identity(&open(&f.path).ok()?) });
    let mut seen = HashSet::new();
    let mut ids = ids.into_iter();
    same.retain(|_| ids.next().flatten().is_some_and(|id| seen.insert(id)));
    // The start first: most files of one size already differ there. The longest first, so none is left for the end.
    let mut whole: Vec<Item> = alike(same, 1 << 16, progress).into_iter().flatten().collect();
    whole.sort_by_key(|f| std::cmp::Reverse(f.size));
    let mut groups = alike(whole, u64::MAX, progress);
    for g in &mut groups {
        g.sort_by(|a, b| b.written.cmp(&a.written).then_with(|| a.path.cmp(&b.path)));
    }
    groups.sort_by(|a, b| (b[0].size * (b.len() as u64 - 1)).cmp(&(a[0].size * (a.len() as u64 - 1))).then_with(|| a[0].path.cmp(&b[0].path)));
    if progress.stopped() { vec![] } else { groups }
}

// ---- to the Recycle Bin -----------------------------------------------------

/// Where deleted files go.
#[derive(Clone)]
pub enum Bin {
    #[cfg(not(test))]
    Windows,
    /// A folder that stands for it.
    Folder(PathBuf),
}

impl Bin {
    fn take(&self, item: &Item) -> bool {
        match self {
            #[cfg(not(test))]
            Self::Windows => recycle_in_windows(&item.path, item.size),
            Self::Folder(dir) => {
                let name = item.path.file_name().unwrap_or_default().to_string_lossy();
                let free = (0..).map(|n| dir.join(format!("{n}-{name}"))).find(|p| !p.exists());
                fs::create_dir_all(dir).is_ok() && free.is_some_and(|to| fs::rename(&item.path, to).is_ok())
            }
        }
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Outcome {
    /// The ones that are in the bin now.
    pub moved: Vec<PathBuf>,
    pub bytes: u64,
    pub in_use: usize,
    /// They changed since they were listed, or are not where they were.
    pub changed: usize,
    /// Windows could not put them in the bin, so they stay.
    pub refused: usize,
    /// The last copy of something.
    pub kept: usize,
}

/// Still the file that was listed, inside one of `roots`, with no link on the way.
fn unchanged(roots: &[PathBuf], item: &Item) -> bool {
    let inside = roots.iter().any(|root| {
        item.path.strip_prefix(root).is_ok_and(|rel| {
            let mut step = root.clone();
            let mut parts = rel.components().peekable();
            while let Some(part) = parts.next() {
                if !matches!(part, Component::Normal(_)) {
                    return false;
                }
                step.push(part);
                let Ok(meta) = step.symlink_metadata() else { return false };
                if meta.file_attributes() & (REPARSE | AWAY) != 0 || meta.is_dir() != parts.peek().is_some() {
                    return false;
                }
            }
            step != *root
        })
    });
    inside && item.path.symlink_metadata().is_ok_and(|m| m.file_size() == item.size && m.last_write_time() == item.written)
}

fn in_use(path: &Path) -> bool {
    let held = File::options().access_mode(DELETE.0).share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(path);
    held.is_err_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32))
}

fn send(roots: &[PathBuf], item: &Item, bin: &Bin, out: &mut Outcome) {
    if !unchanged(roots, item) {
        out.changed += 1;
    } else if in_use(&item.path) {
        out.in_use += 1;
    } else if bin.take(item) {
        out.bytes += item.size;
        out.moved.push(item.path.clone());
    } else {
        out.refused += 1;
    }
}

/// Moves these files to the bin, checking each one again first.
pub fn recycle(roots: &[PathBuf], items: &[Item], bin: &Bin, progress: &Progress) -> Outcome {
    let mut out = Outcome::default();
    for item in items {
        if progress.stopped() {
            break;
        }
        send(roots, item, bin, &mut out);
        progress.files.fetch_add(1, Relaxed);
    }
    out
}

/// The same for copies: in each group one that was not chosen has to be there still, or none of it goes.
pub fn recycle_copies(roots: &[PathBuf], groups: &[Vec<Item>], chosen: &HashSet<PathBuf>, bin: &Bin, progress: &Progress) -> Outcome {
    let mut out = Outcome::default();
    for group in groups {
        let going: Vec<Item> = group.iter().filter(|i| chosen.contains(&i.path)).cloned().collect();
        if progress.stopped() || going.is_empty() {
            continue;
        }
        if !group.iter().any(|i| !chosen.contains(&i.path) && unchanged(roots, i)) {
            out.kept += going.len();
            continue;
        }
        for item in &going {
            send(roots, item, bin, &mut out);
            progress.files.fetch_add(1, Relaxed);
        }
    }
    out
}

/// Stops the shell before it deletes for good what it cannot put in the bin.
#[implement(IFileOperationProgressSink)]
struct OnlyToTheBin;

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for OnlyToTheBin_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> windows::core::Result<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 { Err(E_ABORT.into()) } else { Ok(()) }
    }
    fn StartOperations(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: windows::core::HRESULT) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: windows::core::HRESULT, _: Ref<IShellItem>) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: windows::core::HRESULT, _: Ref<IShellItem>) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: windows::core::HRESULT, _: Ref<IShellItem>) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, _: windows::core::HRESULT, _: Ref<IShellItem>) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: windows::core::HRESULT, _: Ref<IShellItem>) -> windows::core::Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Whether the disk of this file has a bin that takes a file this big.
#[cfg(not(test))]
fn has_bin(path: &Path, size: u64) -> bool {
    use windows::{Win32::System::Registry::*, core::w};
    let Some(root) = path.ancestors().last() else { return false };
    let root = crate::sys::wide(&root.to_string_lossy());
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    let mut volume = [0u16; 64];
    // A network disk has no volume name of its own, and no bin.
    if unsafe { SHQueryRecycleBinW(PCWSTR(root.as_ptr()), &mut info) }.is_err() || unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut volume) }.is_err() {
        return false;
    }
    let volume = crate::sys::from_wide(&volume);
    let Some(guid) = volume.find('{').map(|at| volume[at..].trim_end_matches('\\')) else { return false };
    let key = crate::sys::wide(&format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}"));
    let number = |name: PCWSTR| {
        let (mut value, mut len) = (0u32, 4u32);
        unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut len)) }.is_ok().then_some(value)
    };
    number(w!("NukeOnDelete")).unwrap_or(0) == 0 && number(w!("MaxCapacity")).is_none_or(|mb| size <= u64::from(mb) * MB)
}

/// Never deletes for good: the bin is checked first, the sink refuses what would not go to it, and Windows
/// still warns if it were about to destroy something.
#[cfg(not(test))]
pub fn recycle_in_windows(path: &Path, size: u64) -> bool {
    use windows::Win32::System::Com::*;
    if !has_bin(path, size) {
        return false;
    }
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let done = (|| -> windows::core::Result<bool> {
        let name = crate::sys::wide(&path.to_string_lossy());
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            // What needs an administrator asks for it, for that item only.
            op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE | FOFX_SHOWELEVATIONPROMPT)?;
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None)?;
            let sink: IFileOperationProgressSink = OnlyToTheBin.into();
            op.DeleteItem(&item, &sink)?;
            op.PerformOperations()?;
            Ok(!op.GetAnyOperationsAborted()?.as_bool() && !path.exists())
        }
    })();
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
    crate::sys::log_err("recycle", done.as_ref().map(|_| ()));
    done.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::test_dir;

    fn make(dir: &Path, rel: &str, data: &[u8]) -> PathBuf {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }

    fn sized(dir: &Path, rel: &str, size: u64) -> PathBuf {
        let path = make(dir, rel, b"");
        File::options().write(true).open(&path).unwrap().set_len(size).unwrap();
        path
    }

    fn attributes(path: &Path, value: u32) {
        let name = crate::sys::wide(path.to_str().unwrap());
        unsafe { SetFileAttributesW(PCWSTR(name.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(value)) }.unwrap();
    }

    fn junction(link: &Path, target: &Path) {
        // mklink reads a forward slash as a switch.
        let link: PathBuf = link.components().collect();
        let done = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    fn item(path: &Path) -> Item {
        let meta = fs::metadata(path).unwrap();
        Item { path: path.into(), size: meta.file_size(), written: meta.last_write_time() }
    }

    fn names(items: &[Item]) -> Vec<String> {
        items.iter().map(|i| i.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn the_disk_is_split_and_never_exceeds_what_is_used() {
        // Small files take no clusters, and here it is what they take that counts.
        const CLUSTER: u64 = 64 << 10;
        let dir = test_dir("files-split");
        let places = Places::inside(&dir);
        for (rel, size) in [
            ("home/Documents/a", 10), ("home/AppData/b", 20), ("Program Files/c", 30), ("Windows/d", 40), ("Windows/WinSxS/e", 999),
            ("$Recycle.Bin/f", 50), ("pagefile.sys", 5), ("Elsewhere/g", 7), ("Users/Public/h", 3), ("home/cloud", 1000),
        ] {
            sized(&dir, rel, size * CLUSTER);
        }
        attributes(&dir.join("home/cloud"), 0x1000);
        let got = breakdown(&places, &Progress::default()).unwrap();
        assert_eq!(got.parts[..4], [13, 50, 45, 50].map(|n| n * CLUSTER));
        assert_eq!(got.parts.iter().sum::<u64>(), got.total - got.free);
        let stopped = Progress::default();
        stopped.stop.store(true, Relaxed);
        assert_eq!(breakdown(&places, &stopped), None);
        // Hard links can add up to more than the disk holds.
        assert_eq!(split(100, 40, [50, 50, 50, 5, 0]).parts, [50, 5, 0, 5, 0]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn large_files_leave_out_what_is_not_the_users_to_judge() {
        let dir = test_dir("files-large");
        let places = Places::inside(&dir);
        for (rel, size) in [("home/small", 9), ("home/x/big", 100), ("home/bigger", 200), ("home/AppData/no", 300), ("home/secret", 400), ("home/cloud", 500)] {
            sized(&dir, rel, size);
        }
        attributes(&dir.join("home/secret"), HIDDEN);
        attributes(&dir.join("home/cloud"), 0x1000);
        let other = test_dir("files-large-target");
        sized(&other, "far", 900);
        junction(&places.home.join("link"), &other);
        assert_eq!(names(&large(&places, 100, &Progress::default())), ["bigger", "big"]);
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(other).unwrap();
    }

    #[test]
    fn copies_are_the_same_content_and_not_the_same_file() {
        let dir = test_dir("files-copies");
        let places = Places::inside(&dir);
        let data = vec![7u8; SMALLEST_COPY as usize + 5];
        let a = make(&places.home, "a", &data);
        make(&places.home, "sub/b", &data);
        // Same size and same start, different end.
        let mut other = data.clone();
        *other.last_mut().unwrap() = 8;
        make(&places.home, "other", &other);
        fs::hard_link(&a, places.home.join("link-of-a")).unwrap();
        for hidden in [".git/c", "node_modules/d", "AppData/e"] {
            make(&places.home, hidden, &data);
        }
        make(&places.home, "tiny1", b"same");
        make(&places.home, "tiny2", b"same");
        let groups = duplicates(&places, &Progress::default());
        assert_eq!(groups.len(), 1);
        let mut got = names(&groups[0]);
        got.sort();
        assert_eq!(got, ["a", "b"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_site_is_read_from_the_zone_stream() {
        let zone = "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://ref.example/\r\nHostUrl=https://user@WWW.Files.Example:8080/a/b?c\r\n";
        assert_eq!(host_of(zone).as_deref(), Some("files.example"));
        assert_eq!(host_of("HostUrl=about:internet\nReferrerUrl=http://ref.example/x").as_deref(), Some("ref.example"));
        for bad in ["", "[ZoneTransfer]\nZoneId=3", "HostUrl=", "HostUrl=https://", "HostUrl=https://<x>/", "\u{fffd}\0\0"] {
            assert_eq!(host_of(bad), None, "{bad}");
        }
        let dir = test_dir("files-downloads");
        let places = Places::inside(&dir);
        let file = make(&places.downloads, "setup.EXE", b"x");
        fs::write(format!("{}:Zone.Identifier", file.display()), zone).unwrap();
        make(&places.downloads, "notes.pdf", b"x");
        make(&places.downloads, "unpacked/inner.txt", b"x");
        let mut got: Vec<_> = downloads(&places, &Progress::default()).into_iter().map(|d| (names(&[d.item])[0].clone(), d.kind, d.from)).collect();
        got.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(got, [("notes.pdf".into(), Type::Document, None), ("setup.EXE".into(), Type::App, Some("files.example".into()))]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_unchanged_files_inside_the_roots_go_to_the_bin() {
        let dir = test_dir("files-recycle");
        let root = dir.join("home");
        let roots = [root.clone()];
        let bin = Bin::Folder(dir.join("bin"));
        let (ok, edited, held, gone) = (make(&root, "a/ok", b"1"), make(&root, "edited", b"1"), make(&root, "held", b"1"), make(&root, "gone", b"1"));
        let outside = make(&dir, "outside", b"1");
        let other = test_dir("files-recycle-target");
        let precious = make(&other, "file", b"1");
        junction(&root.join("link"), &other);
        let mut list: Vec<Item> = [&ok, &edited, &held, &gone, &outside].map(|p| item(p)).into();
        list.push(item(&root.join("link/file")));
        list.push(Item { path: root.join("..").join("outside"), ..item(&outside) });
        fs::write(&edited, "longer").unwrap();
        fs::remove_file(&gone).unwrap();
        let open = File::options().read(true).share_mode(1).open(&held).unwrap();
        let out = recycle(&roots, &list, &bin, &Progress::default());
        assert_eq!(out, Outcome { moved: vec![ok.clone()], bytes: 1, in_use: 1, changed: 5, ..Default::default() });
        assert!(!ok.exists() && dir.join("bin/0-ok").exists() && precious.exists() && outside.exists() && edited.exists());
        drop(open);
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(other).unwrap();
    }

    #[test]
    fn one_copy_of_each_group_always_stays() {
        let dir = test_dir("files-keep");
        let roots = [dir.clone()];
        let bin = Bin::Folder(dir.join("bin"));
        let (a, b) = (make(&dir, "a", b"1"), make(&dir, "b", b"1"));
        let groups = [vec![item(&a), item(&b)]];
        let all: HashSet<PathBuf> = [a.clone(), b.clone()].into();
        assert_eq!(recycle_copies(&roots, &groups, &all, &bin, &Progress::default()), Outcome { kept: 2, ..Default::default() });
        // The one to keep has gone meanwhile.
        fs::remove_file(&a).unwrap();
        let one: HashSet<PathBuf> = [b.clone()].into();
        assert_eq!(recycle_copies(&roots, &groups, &one, &bin, &Progress::default()), Outcome { kept: 1, ..Default::default() });
        assert!(b.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_shell_may_not_destroy() {
        let sink: IFileOperationProgressSink = OnlyToTheBin.into();
        unsafe {
            assert!(sink.PreDeleteItem(0, None).is_err());
            assert!(sink.PreDeleteItem(TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32, None).is_ok());
        }
    }
}
