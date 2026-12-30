//! Settings of the taskbar that other programs change, and how to put them back.
//! Nothing is written before the old values are in `restore.json`, so it can be undone.
use crate::startup::Hive;
use serde_json::{Map, Value, json};
use std::{fs, io, path::Path};
use windows::Win32::System::Registry::{REG_DWORD, REG_VALUE_TYPE};

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const SEARCH: &str = r"Software\Microsoft\Windows\CurrentVersion\Search";
const FILE: &str = "restore.json";
/// The name of the one setting that is not in the registry, in the file.
const AUTO_HIDE: &str = "AutoHide";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Alignment,
    Search,
    TaskView,
    Widgets,
    AutoHide,
}

impl Item {
    pub const ALL: [Self; 5] = [Self::Alignment, Self::Search, Self::TaskView, Self::Widgets, Self::AutoHide];

    /// The key and value it is kept in.
    fn place(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Alignment => Some((ADVANCED, "TaskbarAl")),
            Self::Search => Some((SEARCH, "SearchboxTaskbarMode")),
            Self::TaskView => Some((ADVANCED, "ShowTaskViewButton")),
            Self::Widgets => Some((ADVANCED, "TaskbarDa")),
            Self::AutoHide => None,
        }
    }

    fn name(self) -> &'static str {
        self.place().map_or(AUTO_HIDE, |p| p.1)
    }

    /// What a new Windows 11 has. An absent value means this too.
    pub fn windows(self) -> u32 {
        match self {
            Self::Alignment | Self::TaskView | Self::Widgets => 1,
            Self::Search => 2,
            Self::AutoHide => 0,
        }
    }
}

/// Asks the taskbar whether it hides by itself, and tells it to.
#[derive(Clone, Copy)]
pub struct Bar {
    pub get: fn() -> bool,
    pub set: fn(bool),
}

/// Where the taskbar's settings are. Without a `bar`, hiding by itself is not offered.
#[derive(Clone)]
pub struct Taskbar {
    pub user: Hive,
    pub bar: Option<Bar>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Setting {
    pub item: Item,
    /// What is in force; Windows' own if nothing is written.
    pub now: u32,
}

impl Setting {
    pub fn changed(&self) -> bool {
        self.now != self.item.windows()
    }
}

fn stored(t: &Taskbar, item: Item) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
    let (key, name) = item.place()?;
    t.user.open(key)?.value(name)
}

fn number(data: &[u8]) -> Option<u32> {
    data.try_into().ok().map(u32::from_le_bytes)
}

pub fn read(t: &Taskbar) -> Vec<Setting> {
    Item::ALL
        .into_iter()
        .filter_map(|item| {
            let now = match item {
                Item::AutoHide => (t.bar?.get)() as u32,
                // A value of another kind is not one Windows reads.
                _ => stored(t, item).filter(|v| v.0 == REG_DWORD).and_then(|v| number(&v.1)).unwrap_or(item.windows()),
            };
            Some(Setting { item, now })
        })
        .collect()
}

/// What the value was before: null if there was none.
fn old(t: &Taskbar, item: Item) -> Value {
    match item {
        Item::AutoHide => json!({ "on": t.bar.is_some_and(|b| (b.get)()) }),
        _ => stored(t, item).map_or(Value::Null, |(kind, data)| json!({ "type": kind.0, "data": data })),
    }
}

fn write(t: &Taskbar, item: Item, value: Option<(REG_VALUE_TYPE, &[u8])>) -> io::Result<()> {
    let Some((key, name)) = item.place() else { return Ok(()) };
    let key = t.user.create(key)?;
    match value {
        Some((kind, data)) => key.put(name, kind, data)?,
        None => match key.delete(name) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        },
    }
    // Windows protects some of these and may say yes without doing it.
    if key.value(name) == value.map(|(k, d)| (k, d.to_vec())) { Ok(()) } else { Err(io::ErrorKind::PermissionDenied.into()) }
}

fn load(dir: &Path) -> io::Result<Map<String, Value>> {
    let text = match fs::read_to_string(dir.join(FILE)) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e),
    };
    let v: Value = serde_json::from_str(&text).unwrap_or_default();
    Ok(v["taskbar"].as_object().cloned().unwrap_or_default())
}

fn store(dir: &Path, saved: Map<String, Value>) -> io::Result<()> {
    let path = dir.join(FILE);
    if saved.is_empty() {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    fs::create_dir_all(dir)?;
    let new = path.with_extension("json.new");
    fs::write(&new, format!("{:#}", json!({ "taskbar": saved })))?;
    fs::rename(&new, &path)
}

/// Whether there is something to undo.
pub fn can_undo(dir: &Path) -> bool {
    load(dir).is_ok_and(|s| !s.is_empty())
}

/// Gives those of `items` that were changed Windows' own value. Returns the ones Windows did not let us change.
pub fn put_back(t: &Taskbar, dir: &Path, items: &[Item]) -> io::Result<Vec<Item>> {
    let changed: Vec<Item> = read(t).into_iter().filter(|s| s.changed() && items.contains(&s.item)).map(|s| s.item).collect();
    let before = load(dir)?;
    let mut saved = before.clone();
    for &item in &changed {
        saved.insert(item.name().into(), old(t, item));
    }
    store(dir, saved.clone())?;
    let mut refused = vec![];
    for item in changed {
        let done = match (item, t.bar) {
            (Item::AutoHide, Some(bar)) => {
                (bar.set)(false);
                !(bar.get)()
            }
            _ => write(t, item, Some((REG_DWORD, &item.windows().to_le_bytes()))).is_ok(),
        };
        if !done {
            // Nothing changed, so there is nothing new to undo.
            match before.get(item.name()) {
                Some(v) => saved.insert(item.name().into(), v.clone()),
                None => saved.remove(item.name()),
            };
            refused.push(item);
        }
    }
    store(dir, saved)?;
    Ok(refused)
}

/// Leaves everything as it was before `put_back`. What cannot be restored stays to be tried again.
pub fn undo(t: &Taskbar, dir: &Path) -> io::Result<Vec<Item>> {
    let mut saved = load(dir)?;
    let mut refused = vec![];
    for item in Item::ALL {
        let Some(v) = saved.get(item.name()) else { continue };
        let done = match (item, t.bar) {
            (Item::AutoHide, Some(bar)) => {
                let on = v["on"] == true;
                (bar.set)(on);
                (bar.get)() == on
            }
            (Item::AutoHide, None) => false,
            _ if v.is_null() => write(t, item, None).is_ok(),
            _ => {
                let kind = v["type"].as_u64().map(|k| REG_VALUE_TYPE(k as u32));
                let data: Option<Vec<u8>> = v["data"].as_array().and_then(|a| a.iter().map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok())).collect());
                matches!((kind, data), (Some(k), Some(d)) if write(t, item, Some((k, &d))).is_ok())
            }
        };
        if done {
            saved.remove(item.name());
        } else {
            refused.push(item);
        }
    }
    store(dir, saved)?;
    Ok(refused)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows::Win32::System::Registry::*;

    thread_local!(static HIDES: std::cell::Cell<bool> = const { std::cell::Cell::new(true) });

    /// A private registry file in `dir`; nothing of this PC.
    pub(crate) fn private(dir: &Path) -> Hive {
        let file = crate::sys::wide(dir.join("registry.dat").to_str().unwrap());
        let mut key = HKEY::default();
        unsafe { RegLoadAppKeyW(windows::core::PCWSTR(file.as_ptr()), &mut key, KEY_ALL_ACCESS.0, 0, None) }.ok().unwrap();
        Hive { key, under: "User".into() }
    }

    fn raw(t: &Taskbar) -> Vec<Option<(REG_VALUE_TYPE, Vec<u8>)>> {
        Item::ALL.into_iter().map(|i| stored(t, i)).collect()
    }

    #[test]
    fn taskbar_is_put_back_and_undone_exactly() {
        let dir = crate::sys::test_dir("restore");
        let bar = Bar { get: || HIDES.get(), set: |on| HIDES.set(on) };
        let t = Taskbar { user: private(&dir), bar: Some(bar) };
        let settings = dir.join("settings");
        assert!(read(&t).iter().all(|s| s.changed() == (s.item == Item::AutoHide)), "absent is Windows' own");

        write(&t, Item::Alignment, Some((REG_DWORD, &0u32.to_le_bytes()))).unwrap();
        write(&t, Item::Search, Some((REG_DWORD, &0u32.to_le_bytes()))).unwrap();
        // Not a number: left alone, and counted as Windows' own.
        write(&t, Item::TaskView, Some((REG_SZ, &[b'0', 0, 0, 0]))).unwrap();
        let before = raw(&t);
        let changed: Vec<Item> = read(&t).iter().filter(|s| s.changed()).map(|s| s.item).collect();
        assert_eq!(changed, [Item::Alignment, Item::Search, Item::AutoHide]);
        assert!(!can_undo(&settings));

        assert_eq!(put_back(&t, &settings, &[Item::Alignment]).unwrap(), []);
        assert_eq!(put_back(&t, &settings, &Item::ALL).unwrap(), []);
        assert!(read(&t).iter().all(|s| !s.changed()) && !HIDES.get() && can_undo(&settings));
        assert_eq!(raw(&t)[2], before[2], "what was not changed is not written");

        assert_eq!(undo(&t, &settings).unwrap(), []);
        assert_eq!((raw(&t), HIDES.get()), (before, true));
        assert!(!can_undo(&settings) && !settings.join(FILE).exists());

        // Undo removes what was not there before.
        fs::write(settings.join(FILE), r#"{"taskbar":{"ShowTaskViewButton":null}}"#).unwrap();
        write(&t, Item::TaskView, Some((REG_DWORD, &1u32.to_le_bytes()))).unwrap();
        assert_eq!(undo(&t, &settings).unwrap(), []);
        assert_eq!(stored(&t, Item::TaskView), None);
        unsafe { RegCloseKey(t.user.key) }.ok().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(not(test))]
pub use real::*;

// What asks and tells this PC's taskbar. Tests do not have it.
#[cfg(not(test))]
mod real {
    use super::Bar;
    use windows::{
        Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::{Shell::*, WindowsAndMessaging::*},
        },
        core::{PCWSTR, w},
    };

    pub const BAR: Bar = Bar { get: hides, set: hide };

    fn data() -> APPBARDATA {
        let hwnd = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.unwrap_or_default();
        APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, ..Default::default() }
    }

    fn hides() -> bool {
        unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data()) as u32 & ABS_AUTOHIDE != 0 }
    }

    fn hide(on: bool) {
        let mut d = data();
        d.lParam = LPARAM(if on { ABS_AUTOHIDE } else { ABS_ALWAYSONTOP } as isize);
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
    }

    /// Has the taskbar read its settings again. On a thread of its own: a hung window would hold it.
    pub fn announce() {
        std::thread::spawn(|| unsafe {
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("TraySettings").as_ptr() as isize), SMTO_ABORTIFHUNG, 1000, None);
        });
    }
}
