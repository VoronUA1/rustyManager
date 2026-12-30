//! What starts with Windows. Nothing is ever removed: an entry is switched off with the same mark as Task
//! Manager's, so it can be switched on again, here or there.
use crate::sys::{from_wide, wide};
#[cfg(not(test))]
use std::{ffi::OsString, os::windows::ffi::OsStringExt};
use std::{
    io,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
};
#[cfg(not(test))]
use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup, KF_FLAG_DEFAULT, SHGetKnownFolderPath}};
use windows::{
    Win32::{
        Foundation::*,
        Storage::Packaging::Appx::GetPackagesByPackageFamily,
        System::{Com::*, Environment::ExpandEnvironmentStringsW, Registry::*, SystemInformation::GetSystemTimeAsFileTime},
        UI::Shell::{IShellLinkW, SHLoadIndirectString, ShellLink},
    },
    core::{Interface, PCWSTR, PWSTR},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Source {
    /// `Run` of the user.
    UserRun,
    /// `Run` of the computer, for 64-bit programs. Changing it needs an administrator.
    MachineRun,
    /// The same for 32-bit programs.
    MachineRun32,
    /// Startup folder of the user.
    UserFolder,
    /// Startup folder of the computer. Changing it needs an administrator.
    MachineFolder,
    /// A Store app; Windows decides, so it is only shown.
    Package,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub source: Source,
    /// Name of the value or of the file; for a package, "FAMILY\\TASK".
    pub id: String,
    /// What to show: `id` without extension, or the name of the app.
    pub name: String,
    /// The command as it is written; empty for a package.
    pub command: String,
    /// The program it starts, if it could be told and exists.
    pub program: Option<PathBuf>,
    pub on: bool,
}

/// A registry key and what hangs from it in place of the real one.
#[derive(Clone)]
pub struct Hive {
    pub key: HKEY,
    /// "" for the real one; for tests, a path inside a private file.
    pub under: String,
}

// Registry keys can be used from any thread.
unsafe impl Send for Hive {}

/// Where to look. `Roots::real` does not exist in tests.
#[derive(Clone)]
pub struct Roots {
    pub user: Hive,
    pub machine: Hive,
    pub user_folder: PathBuf,
    pub machine_folder: PathBuf,
}

/// Sorted by name.
pub fn list(roots: &Roots) -> Vec<Entry> {
    let mut all = Vec::new();
    for source in [Source::UserRun, Source::MachineRun, Source::MachineRun32, Source::UserFolder, Source::MachineFolder] {
        let Some((hive, place, approved)) = place(roots, source) else { continue };
        let approved = hive.open(&format!("{APPROVED}\\{approved}"));
        let on = |id: &str| approved.as_ref().and_then(|k| k.value(id)).is_none_or(|(_, v)| v.first().is_none_or(|b| b & 1 == 0));
        match place {
            Place::Run(run) => {
                for (id, kind, data) in hive.open(run).map(|k| k.values()).unwrap_or_default() {
                    let command = text(&data);
                    if runs(&id, kind, &command) {
                        let program = program(&command);
                        all.push(Entry { source, name: id.clone(), on: on(&id), id, command, program });
                    }
                }
            }
            Place::Folder(dir) => {
                for (id, path) in files(dir) {
                    let link = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
                    let program = if link { target(&path).filter(|p| p.is_file()) } else { Some(path.clone()) };
                    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    all.push(Entry { source, name, on: on(&id), id, command: path.display().to_string(), program });
                }
            }
        }
    }
    packages(&roots.user, &mut all);
    all.sort_by_cached_key(|e| (e.name.to_lowercase(), e.id.clone()));
    all
}
impl Source {
    pub fn needs_admin(self) -> bool {
        matches!(self, Self::MachineRun | Self::MachineRun32 | Self::MachineFolder)
    }
    /// The word for the command line.
    pub fn word(self) -> &'static str {
        match self {
            Self::UserRun => "user-run",
            Self::MachineRun => "machine-run",
            Self::MachineRun32 => "machine-run32",
            Self::UserFolder => "user-folder",
            Self::MachineFolder => "machine-folder",
            Self::Package => "package",
        }
    }
    pub fn from_word(word: &str) -> Option<Self> {
        [Self::UserRun, Self::MachineRun, Self::MachineRun32, Self::UserFolder, Self::MachineFolder].into_iter().find(|s| s.word() == word)
    }
}

/// Switches an entry that exists on or off. Fails for a package, and with `PermissionDenied` without the rights it needs.
pub fn set(roots: &Roots, source: Source, id: &str, on: bool) -> io::Result<()> {
    let Some((hive, place, approved)) = place(roots, source) else {
        return Err(io::ErrorKind::Unsupported.into());
    };
    let exists = match place {
        Place::Run(run) => hive.open(run).and_then(|k| k.value(id)).is_some_and(|(kind, data)| runs(id, kind, &text(&data))),
        Place::Folder(dir) => !id.contains(['\\', '/']) && files(dir).iter().any(|(name, _)| name == id),
    };
    // A NUL would cut the name short and mark another entry.
    if !exists || id.contains('\0') {
        return Err(io::ErrorKind::NotFound.into());
    }
    let key = hive.create(&format!("{APPROVED}\\{approved}"))?;
    let first = key.value(id).and_then(|(_, v)| v.first().copied()).unwrap_or(2);
    let mut mark = [0u8; 12];
    mark[0] = if on { first & !1 } else { first | 1 };
    if !on {
        let now = unsafe { GetSystemTimeAsFileTime() };
        mark[4..8].copy_from_slice(&now.dwLowDateTime.to_le_bytes());
        mark[8..].copy_from_slice(&now.dwHighDateTime.to_le_bytes());
    }
    key.put(id, REG_BINARY, &mark)?;
    match key.value(id) {
        Some((REG_BINARY, v)) if v == mark => Ok(()),
        _ => Err(io::Error::other("the change did not stick")),
    }
}

#[cfg(not(test))]
impl Roots {
    /// The places of this PC.
    pub fn real() -> Option<Self> {
        let folder = |id| unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let path = PathBuf::from(OsString::from_wide(p.as_wide()));
            CoTaskMemFree(Some(p.0 as *const _));
            Some(path)
        };
        Some(Self {
            user: Hive { key: HKEY_CURRENT_USER, under: String::new() },
            machine: Hive { key: HKEY_LOCAL_MACHINE, under: String::new() },
            user_folder: folder(&FOLDERID_Startup)?,
            machine_folder: folder(&FOLDERID_CommonStartup)?,
        })
    }
}

const OWN: &str = "RustyManager";

/// What Windows runs to start us in the notification area.
fn own_command(exe: &Path) -> String {
    format!("\"{}\" --tray", exe.display())
}

/// Whether Windows starts this very program.
pub fn starts_us(roots: &Roots, exe: &Path) -> bool {
    let command = roots.user.open(RUN).and_then(|k| k.value(OWN)).map(|(_, data)| text(&data));
    command == Some(own_command(exe)) && roots.user.open(&format!("{APPROVED}\\Run")).and_then(|k| k.value(OWN)).is_none_or(|(_, v)| v.first().is_none_or(|b| b & 1 == 0))
}

/// Has Windows start this program, or not. The only entry this app ever adds or removes is its own.
pub fn start_us(roots: &Roots, exe: &Path, on: bool) -> io::Result<()> {
    let forget = |sub: &str| match roots.user.create(sub)?.delete(OWN) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    // A mark left by Task Manager would keep it off.
    forget(&format!("{APPROVED}\\Run"))?;
    if !on {
        return forget(RUN);
    }
    let data: Vec<u8> = wide(&own_command(exe)).iter().flat_map(|c| c.to_le_bytes()).collect();
    roots.user.create(RUN)?.put(OWN, REG_SZ, &data)
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const APP_MODEL: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel";

enum Place<'a> {
    Run(&'static str),
    Folder(&'a Path),
}

/// The hive of a source, where its entries are and its key under `StartupApproved`.
fn place(roots: &Roots, source: Source) -> Option<(&Hive, Place<'_>, &'static str)> {
    let Roots { user, machine, user_folder, machine_folder } = roots;
    Some(match source {
        Source::UserRun => (user, Place::Run(RUN), "Run"),
        Source::MachineRun => (machine, Place::Run(RUN), "Run"),
        Source::MachineRun32 => (machine, Place::Run(RUN32), "Run32"),
        Source::UserFolder => (user, Place::Folder(user_folder), "StartupFolder"),
        Source::MachineFolder => (machine, Place::Folder(machine_folder), "StartupFolder"),
        Source::Package => return None,
    })
}

fn runs(id: &str, kind: REG_VALUE_TYPE, command: &str) -> bool {
    !id.is_empty() && !command.is_empty() && (kind == REG_SZ || kind == REG_EXPAND_SZ)
}

/// An open key, closed when dropped.
pub(crate) struct Key(pub(crate) HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

pub(crate) fn check(e: WIN32_ERROR) -> io::Result<()> {
    if e == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(e.0 as i32)) }
}

/// Up to the first zero of a `REG_SZ`.
pub(crate) fn text(data: &[u8]) -> String {
    from_wide(&data.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())
}

impl Hive {
    pub(crate) fn path(&self, sub: &str) -> Vec<u16> {
        if self.under.is_empty() { wide(sub) } else { wide(&format!("{}\\{sub}", self.under)) }
    }

    pub(crate) fn open(&self, sub: &str) -> Option<Key> {
        let mut key = HKEY::default();
        check(unsafe { RegOpenKeyExW(self.key, PCWSTR(self.path(sub).as_ptr()), None, KEY_READ, &mut key) }).ok()?;
        Some(Key(key))
    }

    /// Opens to read and write values, creating what is missing.
    pub(crate) fn create(&self, sub: &str) -> io::Result<Key> {
        let mut key = HKEY::default();
        let path = self.path(sub);
        let access = KEY_QUERY_VALUE | KEY_SET_VALUE;
        check(unsafe { RegCreateKeyExW(self.key, PCWSTR(path.as_ptr()), None, None, REG_OPTION_NON_VOLATILE, access, None, &mut key, None) })?;
        Ok(Key(key))
    }
}

impl Key {
    pub(crate) fn value(&self, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
        let name = wide(name);
        let (mut kind, mut len) = (REG_VALUE_TYPE::default(), 0u32);
        let name = PCWSTR(name.as_ptr());
        check(unsafe { RegQueryValueExW(self.0, name, None, None, None, Some(&mut len)) }).ok()?;
        let mut data = vec![0u8; len as usize];
        check(unsafe { RegQueryValueExW(self.0, name, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut len)) }).ok()?;
        data.truncate(len as usize);
        Some((kind, data))
    }

    pub(crate) fn put(&self, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> io::Result<()> {
        check(unsafe { RegSetValueExW(self.0, PCWSTR(wide(name).as_ptr()), None, kind, Some(data)) })
    }

    pub(crate) fn delete(&self, name: &str) -> io::Result<()> {
        check(unsafe { RegDeleteValueW(self.0, PCWSTR(wide(name).as_ptr())) })
    }

    pub(crate) fn values(&self) -> Vec<(String, REG_VALUE_TYPE, Vec<u8>)> {
        let (mut name_max, mut data_max) = (0u32, 0u32);
        if check(unsafe { RegQueryInfoKeyW(self.0, None, None, None, None, None, None, None, Some(&mut name_max), Some(&mut data_max), None, None) }).is_err() {
            return Vec::new();
        }
        let mut name = vec![0u16; name_max as usize + 1];
        let mut data = vec![0u8; data_max as usize];
        let mut out = Vec::new();
        for i in 0.. {
            let (mut name_len, mut data_len, mut kind) = (name.len() as u32, data.len() as u32, 0u32);
            let e = unsafe { RegEnumValueW(self.0, i, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut data_len)) };
            // A value that grew since it was measured is left out.
            if e == ERROR_MORE_DATA {
                continue;
            }
            if e != ERROR_SUCCESS {
                break;
            }
            out.push((String::from_utf16_lossy(&name[..name_len as usize]), REG_VALUE_TYPE(kind), data[..data_len as usize].to_vec()));
        }
        out
    }

    pub(crate) fn subkeys(&self) -> Vec<String> {
        // A key name is at most 255 characters.
        let mut name = [0u16; 256];
        let mut out = Vec::new();
        for i in 0.. {
            let mut len = name.len() as u32;
            if unsafe { RegEnumKeyExW(self.0, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) } != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        out
    }
}

/// The files of a startup folder that Windows would open: name and path.
fn files(dir: &Path) -> Vec<(String, PathBuf)> {
    const HIDDEN_SYSTEM: u32 = 0x2 | 0x4;
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    read.filter_map(|f| {
        let f = f.ok()?;
        let meta = f.metadata().ok()?;
        let name = f.file_name().into_string().ok()?;
        let skip = meta.is_dir() || meta.file_attributes() & HIDDEN_SYSTEM == HIDDEN_SYSTEM || name.eq_ignore_ascii_case("desktop.ini");
        (!skip).then(|| (name, f.path()))
    })
    .collect()
}

/// What a shortcut points to, without looking for it if it moved.
pub(crate) fn target(link: &Path) -> Option<PathBuf> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let found = (|| {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let file: Vec<u16> = link.as_os_str().encode_wide().chain([0]).collect();
            shell.cast::<IPersistFile>().ok()?.Load(PCWSTR(file.as_ptr()), STGM_READ).ok()?;
            let mut path = vec![0u16; 32768];
            shell.GetPath(&mut path, std::ptr::null_mut(), 0).ok()?;
            Some(PathBuf::from(from_wide(&path))).filter(|p| !p.as_os_str().is_empty())
        })();
        if com.is_ok() {
            CoUninitialize();
        }
        found
    }
}

pub(crate) fn expand(s: &str) -> String {
    let src = wide(s);
    let src = PCWSTR(src.as_ptr());
    let mut out = vec![0u16; unsafe { ExpandEnvironmentStringsW(src, None) } as usize];
    match unsafe { ExpandEnvironmentStringsW(src, Some(&mut out)) } {
        0 => s.to_string(),
        _ => from_wide(&out),
    }
}

/// The program a command line starts, if it exists.
pub(crate) fn program(command: &str) -> Option<PathBuf> {
    let command = expand(command);
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        return existing(rest.split('"').next()?);
    }
    let ends = command.char_indices().filter(|(_, c)| *c == ' ').map(|(i, _)| i).chain([command.len()]);
    ends.collect::<Vec<_>>().into_iter().rev().find_map(|end| existing(command[..end].trim_end()))
}

/// The file a path means, with or without ".exe"; a bare name is looked for in PATH, never in the current folder.
pub(crate) fn existing(path: &str) -> Option<PathBuf> {
    let found = |p: PathBuf| {
        let mut exe = p.clone().into_os_string();
        exe.push(".exe");
        [p, exe.into()].into_iter().find(|p| p.is_file())
    };
    if Path::new(path).is_absolute() {
        found(path.into())
    } else if path.is_empty() || path.contains(['\\', '/', ':']) {
        None
    } else {
        std::env::split_paths(&std::env::var_os("PATH")?).filter(|d| d.is_absolute()).find_map(|d| found(d.join(path)))
    }
}

/// Startup tasks of Store apps.
fn packages(user: &Hive, all: &mut Vec<Entry>) {
    let data = format!("{APP_MODEL}\\SystemAppData");
    for family in user.open(&data).map(|k| k.subkeys()).unwrap_or_default() {
        let tasks: Vec<(String, bool)> = user
            .open(&format!("{data}\\{family}"))
            .map(|k| k.subkeys())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|task| {
                let (kind, v) = user.open(&format!("{data}\\{family}\\{task}"))?.value("State")?;
                let on = match (kind, *v.first()?) {
                    (REG_DWORD, 2 | 4) => true,
                    (REG_DWORD, 0 | 1 | 3) => false,
                    _ => return None,
                };
                Some((task, on))
            })
            .collect();
        if tasks.is_empty() {
            continue;
        }
        let (result, full) = full_names(&family);
        if gone(result, full.len()) {
            continue;
        }
        let name = full.iter().find_map(|f| display_name(user, f)).unwrap_or_else(|| short_name(&family).to_string());
        for (task, on) in tasks {
            all.push(Entry { source: Source::Package, id: format!("{family}\\{task}"), name: name.clone(), command: String::new(), program: None, on });
        }
    }
}

/// Only a call that worked and found nothing says the package is not installed.
fn gone(result: WIN32_ERROR, found: usize) -> bool {
    result == ERROR_SUCCESS && found == 0
}

fn full_names(family: &str) -> (WIN32_ERROR, Vec<String>) {
    let family = wide(family);
    let family = PCWSTR(family.as_ptr());
    let (mut count, mut len) = (0, 0);
    let e = unsafe { GetPackagesByPackageFamily(family, &mut count, None, &mut len, None) };
    if e != ERROR_INSUFFICIENT_BUFFER {
        return (e, Vec::new());
    }
    let mut names = vec![PWSTR::null(); count as usize];
    let mut buffer = vec![0u16; len as usize];
    let e = unsafe { GetPackagesByPackageFamily(family, &mut count, Some(names.as_mut_ptr()), &mut len, Some(PWSTR(buffer.as_mut_ptr()))) };
    if e != ERROR_SUCCESS {
        return (e, Vec::new());
    }
    (e, names.iter().take(count as usize).filter_map(|n| unsafe { n.to_string() }.ok()).collect())
}

fn display_name(user: &Hive, full: &str) -> Option<String> {
    let (_, data) = user.open(&format!("{APP_MODEL}\\Repository\\Packages\\{full}"))?.value("DisplayName")?;
    let mut name = indirect(full, text(&data));
    if name.starts_with('@') {
        let mut out = [0u16; 512];
        unsafe { SHLoadIndirectString(PCWSTR(wide(&name).as_ptr()), &mut out, None) }.ok()?;
        name = from_wide(&out);
    }
    (!name.is_empty() && !name.starts_with("ms-resource:")).then_some(name)
}

/// A bare "ms-resource:" name only means something next to its package.
fn indirect(full: &str, name: String) -> String {
    let Some(key) = name.strip_prefix("ms-resource:") else { return name };
    let package = full.split('_').next().unwrap_or(full);
    let uri = match key.strip_prefix("//") {
        Some(_) => name.clone(),
        None if key.contains('/') => format!("ms-resource://{package}/{}", key.trim_start_matches('/')),
        None => format!("ms-resource://{package}/Resources/{key}"),
    };
    format!("@{{{full}?{uri}}}")
}

/// "Publisher.App_hash" -> "App".
fn short_name(family: &str) -> &str {
    let name = family.rsplit_once('_').map_or(family, |(name, _)| name);
    name.rsplit('.').next().unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::test_dir;

    /// A registry file of its own, never mounted in the visible registry, and two startup folders.
    struct Fake {
        roots: Roots,
        dir: PathBuf,
    }

    impl Fake {
        fn new(name: &str) -> Self {
            let dir = test_dir(name);
            let file = wide(dir.join("hive.dat").to_str().unwrap());
            let mut key = HKEY::default();
            check(unsafe { RegLoadAppKeyW(PCWSTR(file.as_ptr()), &mut key, KEY_ALL_ACCESS.0, 0, None) }).unwrap();
            let (user_folder, machine_folder) = (dir.join("user"), dir.join("machine"));
            std::fs::create_dir_all(&user_folder).unwrap();
            std::fs::create_dir_all(&machine_folder).unwrap();
            let hive = |under: &str| Hive { key, under: under.into() };
            Self { roots: Roots { user: hive("User"), machine: hive("Machine"), user_folder, machine_folder }, dir }
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            drop(Key(self.roots.user.key));
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn put(hive: &Hive, sub: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) {
        hive.create(sub).unwrap().put(name, kind, data).unwrap();
    }

    fn sz(s: &str) -> Vec<u8> {
        wide(s).iter().flat_map(|c| c.to_le_bytes()).collect()
    }

    fn get(hive: &Hive, sub: &str, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
        hive.open(sub)?.value(name)
    }

    fn approved(leaf: &str) -> String {
        format!("{APPROVED}\\{leaf}")
    }

    fn find(roots: &Roots, source: Source, id: &str) -> Entry {
        list(roots).into_iter().find(|e| e.source == source && e.id == id).unwrap()
    }

    #[test]
    fn every_source_is_listed_and_switched_without_touching_the_entry() {
        let fake = Fake::new("startup-switch");
        let r = &fake.roots;
        put(&r.user, RUN, "beta", REG_SZ, &sz("b.exe"));
        put(&r.machine, RUN, "Alpha", REG_EXPAND_SZ, &sz("%SystemRoot%\\a.exe"));
        put(&r.machine, RUN32, "gamma", REG_SZ, &sz("g.exe"));
        put(&r.user, RUN, "empty", REG_SZ, &sz(""));
        put(&r.user, RUN, "", REG_SZ, &sz("unnamed.exe"));
        put(&r.user, RUN, "number", REG_DWORD, &1u32.to_le_bytes());
        std::fs::write(r.user_folder.join("delta.cmd"), "x").unwrap();
        std::fs::write(r.user_folder.join("desktop.ini"), "x").unwrap();
        std::fs::create_dir(r.user_folder.join("folder")).unwrap();
        std::fs::write(r.machine_folder.join("eps.cmd"), "x").unwrap();
        // Task Manager's own mark for "off", on one entry, and somebody else's value next to it.
        put(&r.machine, &approved("Run32"), "gamma", REG_BINARY, &[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        put(&r.user, &approved("Run"), "other", REG_BINARY, &[7, 7]);

        let seen: Vec<_> = list(r).into_iter().map(|e| (e.name, e.source, e.on)).collect();
        let want = [("Alpha", Source::MachineRun, true), ("beta", Source::UserRun, true), ("delta", Source::UserFolder, true), ("eps", Source::MachineFolder, true), ("gamma", Source::MachineRun32, false)];
        assert_eq!(seen, want.map(|(n, s, on)| (n.to_string(), s, on)));
        assert_eq!(find(r, Source::UserFolder, "delta.cmd").program, Some(r.user_folder.join("delta.cmd")));

        let entry = get(&r.machine, RUN, "Alpha");
        for (_, source, _) in want {
            let e = list(r).into_iter().find(|e| e.source == source).unwrap();
            set(r, source, &e.id, false).unwrap();
            assert!(!find(r, source, &e.id).on);
            set(r, source, &e.id, true).unwrap();
            assert!(find(r, source, &e.id).on);
        }
        assert_eq!(get(&r.machine, RUN, "Alpha"), entry);
        assert_eq!(std::fs::read(r.user_folder.join("delta.cmd")).unwrap(), b"x");
        assert_eq!(get(&r.user, &approved("Run"), "other"), Some((REG_BINARY, vec![7, 7])));
        assert_eq!(get(&r.machine, &approved("Run32"), "gamma").unwrap().1, [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);

        set(r, Source::UserRun, "beta", false).unwrap();
        let mark = get(&r.user, &approved("Run"), "beta").unwrap().1;
        assert_eq!((mark.len(), mark[0]), (12, 3));
        assert_ne!(mark[4..], [0; 8]);
        assert!(get(&r.user, &approved("StartupFolder"), "delta.cmd").is_some());
        assert!(get(&r.machine, &approved("StartupFolder"), "eps.cmd").is_some());
    }

    #[test]
    fn our_own_entry_comes_and_goes() {
        let fake = Fake::new("startup-own");
        let (r, exe) = (&fake.roots, Path::new(r"C:\Some Folder\rustymanager.exe"));
        assert!(!starts_us(r, exe));
        start_us(r, exe, false).unwrap();
        start_us(r, exe, true).unwrap();
        assert!(starts_us(r, exe) && !starts_us(r, Path::new(r"C:\Other\rustymanager.exe")));
        set(r, Source::UserRun, OWN, false).unwrap();
        assert!(!starts_us(r, exe), "switched off in Task Manager");
        start_us(r, exe, true).unwrap();
        assert!(starts_us(r, exe));
        start_us(r, exe, false).unwrap();
        assert!(list(r).is_empty());
    }

    #[test]
    fn an_unknown_id_writes_nothing() {
        let fake = Fake::new("startup-unknown");
        let r = &fake.roots;
        put(&r.user, RUN, "beta", REG_SZ, &sz("b.exe"));
        std::fs::write(r.user_folder.join("delta.cmd"), "x").unwrap();
        for (source, id) in [(Source::UserRun, "nope"), (Source::MachineRun, "beta"), (Source::UserRun, "beta\0x"), (Source::UserRun, ""), (Source::UserFolder, "nope.cmd"), (Source::UserFolder, "..\\user\\delta.cmd"), (Source::UserFolder, "../user/delta.cmd")] {
            assert_eq!(set(r, source, id, false).unwrap_err().kind(), io::ErrorKind::NotFound, "{id}");
        }
        assert!(r.user.open(APPROVED).is_none() && r.machine.open(APPROVED).is_none());
    }

    #[test]
    fn packages_are_shown_and_never_changed() {
        let fake = Fake::new("startup-packages");
        let r = &fake.roots;
        // Without a publisher part the call fails, so the made-up package is not taken as removed.
        let family = "Made.Up.Sample";
        for (task, state) in [("A", 2u32), ("B", 1), ("Unknown", 9)] {
            put(&r.user, &format!("{APP_MODEL}\\SystemAppData\\{family}\\{task}"), "State", REG_DWORD, &state.to_le_bytes());
        }
        put(&r.user, &format!("{APP_MODEL}\\SystemAppData\\{family}\\NotATask"), "Other", REG_DWORD, &[2, 0, 0, 0]);
        let seen: Vec<_> = list(r).into_iter().map(|e| (e.id, e.name, e.on)).collect();
        assert_eq!(seen, [(format!("{family}\\A"), "Sample".to_string(), true), (format!("{family}\\B"), "Sample".to_string(), false)]);
        assert_eq!(set(r, Source::Package, &seen[0].0, false).unwrap_err().kind(), io::ErrorKind::Unsupported);

        put(&r.user, &format!("{APP_MODEL}\\Repository\\Packages\\Full"), "DisplayName", REG_SZ, &sz("Sample App"));
        assert_eq!(display_name(&r.user, "Full").as_deref(), Some("Sample App"));
        assert_eq!(indirect("A.B_1_x64__h", "ms-resource:Name".into()), "@{A.B_1_x64__h?ms-resource://A.B/Resources/Name}");
        assert_eq!(short_name("Made.Up.Sample_0000000000000"), "Sample");
        assert!(gone(ERROR_SUCCESS, 0) && !gone(ERROR_SUCCESS, 1) && !gone(ERROR_INVALID_PARAMETER, 0));
    }

    #[test]
    fn commands() {
        let dir = test_dir("startup-commands");
        let spaced = dir.join("Some App");
        std::fs::create_dir(&spaced).unwrap();
        let exe = spaced.join("run me.exe");
        std::fs::write(&exe, "x").unwrap();
        let path = exe.to_str().unwrap();
        let bare = path.strip_suffix(".exe").unwrap();
        for command in [format!("\"{path}\" -a \"b c\""), format!("{path} /silent now"), path.to_string(), format!("{bare} -x")] {
            assert_eq!(program(&command), Some(exe.clone()), "{command}");
        }
        assert!(program("%SystemRoot%\\System32\\cmd.exe /c x").is_some_and(|p| p.is_file()));
        assert!(program("cmd /c x").is_some_and(|p| p.is_absolute()));
        for command in [format!("\"{path}.no\""), format!("{} -a", dir.join("no.exe").display()), "no-such-program-here -a".into(), "\"".into(), "".into()] {
            assert_eq!(program(&command), None, "{command}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn long_names_and_data() {
        let fake = Fake::new("startup-long");
        let r = &fake.roots;
        let (name, command) = ("n".repeat(5000), "c".repeat(40000));
        put(&r.user, RUN, &name, REG_SZ, &sz(&command));
        set(r, Source::UserRun, &name, false).unwrap();
        let e = find(r, Source::UserRun, &name);
        assert!(e.command == command && !e.on);
    }

    #[test]
    fn a_shortcut_gives_its_target() {
        let fake = Fake::new("startup-link");
        let aim = fake.dir.join("aim.exe");
        std::fs::write(&aim, "x").unwrap();
        let link = fake.roots.user_folder.join("Short cut.lnk");
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            {
                let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                shell.SetPath(PCWSTR(wide(aim.to_str().unwrap()).as_ptr())).unwrap();
                shell.cast::<IPersistFile>().unwrap().Save(PCWSTR(wide(link.to_str().unwrap()).as_ptr()), true).unwrap();
            }
            if com.is_ok() {
                CoUninitialize();
            }
        }
        let e = find(&fake.roots, Source::UserFolder, "Short cut.lnk");
        assert_eq!(e.name, "Short cut");
        assert_eq!(e.program.unwrap().canonicalize().unwrap(), aim.canonicalize().unwrap());
    }
}
