//! Tells when an app leaves Windows' list of installed programs and its folder stays. The thread sleeps until the
//! registry changes.
use super::{News, Worker, event};
use crate::startup::{Hive, Key, Roots, text};
use std::{
    collections::HashMap,
    os::windows::fs::MetadataExt,
    path::Path,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*,
    System::{Registry::*, Threading::{INFINITE, WaitForMultipleObjects}},
};

const PLACES: [(bool, &str); 3] = [
    (false, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
    (true, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
    (true, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
];

#[derive(Clone, PartialEq, Debug)]
struct App {
    name: String,
    /// Its folder, in lower case without quotes or the last backslash.
    folder: String,
}

/// The entries of one list that say where they are, by the name of their key.
type Listed = HashMap<String, App>;

fn read(hive: &Hive, path: &str) -> Listed {
    let value = |key: &Key, name: &str| key.value(name).map(|(_, data)| text(&data)).unwrap_or_default();
    let keys = hive.open(path).map(|k| k.subkeys()).unwrap_or_default();
    keys.into_iter()
        .filter_map(|sub| {
            let key = hive.open(&format!("{path}\\{sub}"))?;
            let folder = value(&key, "InstallLocation").trim_matches([' ', '"']).trim_end_matches('\\').to_lowercase();
            let name = value(&key, "DisplayName");
            (!name.is_empty() && !folder.is_empty()).then_some((sub, App { name, folder }))
        })
        .collect()
}

/// Whether what left is really gone, and not replaced by another entry, as updates do.
fn gone(app: &App, now: &[Listed]) -> bool {
    let inside = |other: &str| other == app.folder || other.starts_with(&format!("{}\\", app.folder));
    !now.iter().flat_map(HashMap::values).any(|a| a.name.eq_ignore_ascii_case(&app.name) || inside(&a.folder))
}

/// A folder of its own, not a link, with something inside. A drive or a folder right under it is nobody's leftovers.
fn left_behind(folder: &str) -> bool {
    const REPARSE: u32 = 0x400;
    let path = Path::new(folder);
    path.is_absolute()
        && path.components().count() > 3
        && std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && m.file_attributes() & REPARSE == 0)
        && std::fs::read_dir(path).is_ok_and(|mut d| d.next().is_some())
}

pub(super) fn watch(roots: &Roots, after: Duration, tell: impl Fn(News) + Send + 'static) -> Option<Worker> {
    let roots = roots.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let worker = Worker::start(move |stop| {
        let roots = roots;
        let mut lists = vec![];
        for (machine, path) in PLACES {
            let hive = if machine { &roots.machine } else { &roots.user };
            let (Some(key), Some(changed)) = (hive.open(path), event()) else { continue };
            if !arm(&key, *changed) {
                continue;
            }
            lists.push((hive.clone(), path, key, changed, read(hive, path)));
        }
        let _ = ready_tx.send(());
        let mut waiting: Vec<(App, Instant)> = vec![];
        loop {
            let handles: Vec<HANDLE> = [stop].into_iter().chain(lists.iter().map(|l| *l.3)).collect();
            let now = Instant::now();
            let timeout = waiting.iter().map(|w| w.1.saturating_duration_since(now)).min().map_or(INFINITE, |d| d.as_millis() as u32 + 1);
            let woke = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
            let changed = woke.0.wrapping_sub(WAIT_OBJECT_0.0 + 1) as usize;
            if let Some((hive, path, key, event, listed)) = lists.get_mut(changed) {
                // Asked again before reading, so nothing slips in between.
                arm(key, **event);
                let new = read(hive, path);
                for (sub, app) in listed.iter() {
                    if !new.contains_key(sub) {
                        waiting.push((app.clone(), Instant::now() + after));
                    }
                }
                *listed = new;
            } else if woke != WAIT_TIMEOUT {
                return;
            }
            let now = Instant::now();
            if waiting.iter().all(|w| w.1 > now) {
                continue;
            }
            let all: Vec<Listed> = lists.iter().map(|l| l.4.clone()).collect();
            let (due, later): (Vec<_>, Vec<_>) = waiting.drain(..).partition(|w| w.1 <= now);
            waiting = later;
            let mut told = vec![];
            for (app, _) in due {
                if !told.contains(&app.name) && gone(&app, &all) && left_behind(&app.folder) {
                    told.push(app.name.clone());
                    tell(News::Leftovers(app.name));
                }
            }
        }
    })?;
    // What is removed from now on is noticed.
    let _ = ready_rx.recv();
    Some(worker)
}

fn arm(key: &Key, changed: HANDLE) -> bool {
    unsafe { RegNotifyChangeKeyValue(key.0, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, Some(changed), true) == ERROR_SUCCESS }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::{self, wide};
    use std::{fs, path::PathBuf, sync::mpsc::{RecvTimeoutError, channel}};
    use windows::core::PCWSTR;

    #[test]
    fn only_a_removed_app_with_files_left_is_told() {
        let dir = sys::test_dir("leftovers");
        let file = wide(dir.join("registry.dat").to_str().unwrap());
        let mut key = HKEY::default();
        unsafe { RegLoadAppKeyW(PCWSTR(file.as_ptr()), &mut key, KEY_ALL_ACCESS.0, 0, None) }.ok().unwrap();
        let hive = |under: &str| Hive { key, under: under.into() };
        let roots = Roots { user: hive("User"), machine: hive("Machine"), user_folder: PathBuf::new(), machine_folder: PathBuf::new() };
        let list = PLACES[0].1;
        let path = |sub: &str| wide(&format!("User\\{list}\\{sub}"));
        let add = |sub: &str, name: &str, folder: &Path| {
            let k = roots.user.create(&format!("{list}\\{sub}")).unwrap();
            for (value, data) in [("DisplayName", name), ("InstallLocation", folder.to_str().unwrap())] {
                let data: Vec<u8> = wide(data).iter().flat_map(|c| c.to_le_bytes()).collect();
                k.put(value, REG_SZ, &data).unwrap();
            }
        };
        let remove = |sub: &str| unsafe { RegDeleteTreeW(key, PCWSTR(path(sub).as_ptr())) }.ok().unwrap();
        let folder = |name: &str, full: bool| {
            let p = dir.join(name);
            fs::create_dir_all(&p).unwrap();
            if full {
                fs::write(p.join("left.txt"), "x").unwrap();
            }
            p
        };
        let (left, clean, updated) = (folder("left", true), folder("clean", false), folder("updated", true));
        add("left", "Left App", &left);
        add("clean", "Clean App", &clean);
        add("old-version", "Updated App", &updated);
        let (tx, rx) = channel();
        let worker = watch(&roots, Duration::from_millis(300), move |n| drop(tx.send(n))).unwrap();

        remove("clean");
        remove("old-version");
        add("new-version", "Updated App 2", &updated);
        remove("left");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), News::Leftovers("Left App".into()));
        assert_eq!(rx.recv_timeout(Duration::from_millis(600)), Err(RecvTimeoutError::Timeout));
        drop(worker);
        assert_eq!(rx.recv_timeout(Duration::ZERO), Err(RecvTimeoutError::Disconnected));
        unsafe { RegCloseKey(key) }.ok().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_that_others_share_is_not_leftovers() {
        let app = |name: &str, folder: &str| App { name: name.into(), folder: folder.into() };
        let now = [Listed::from([("k".into(), app("Other", r"c:\sample\suite\other"))])];
        assert!(!gone(&app("Suite", r"c:\sample\suite"), &now) && !gone(&app("other", r"c:\x\y\z"), &now));
        assert!(gone(&app("Suite", r"c:\sample\sui"), &now));
        assert!(!left_behind(r"c:\windows") && !left_behind("c:") && !left_behind("relative"));
    }
}
