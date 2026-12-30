//! How long each program is in front. Only the program and the seconds of each day, never window titles, and nothing
//! leaves the PC.
use super::{load_json, save_json, today};
use crate::{procs, sys};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Without keys or mouse for this long, what came after is not use.
const AWAY: u64 = 5 * 60_000;
const DAYS: u32 = 30;

/// What keeps the time from counting.
#[derive(Clone, Copy)]
pub(super) enum Stop {
    Locked = 1,
    ScreenOff = 2,
}

#[derive(Default)]
struct Tracker {
    /// The program in front.
    app: Option<String>,
    /// Since when it counts; none while stopped.
    since: Option<u64>,
    stopped: u8,
    /// Milliseconds not saved yet, by day and program.
    pending: HashMap<(u32, String), u64>,
}

impl Tracker {
    /// Adds what has passed, up to the last input if the user is away.
    // shortcut: a stretch over midnight counts for the day it ends on, and an absence with the screen on that ends
    // before anything else changes counts too; split the stretch or watch the input if the numbers ever matter that much.
    fn close(&mut self, now: u64, idle: u64, day: u32) {
        let (Some(since), Some(app)) = (self.since.take(), &self.app) else { return };
        let end = if idle > AWAY { now.saturating_sub(idle) } else { now };
        if end > since {
            *self.pending.entry((day, app.clone())).or_default() += end - since;
        }
    }

    /// Another program, or none of interest, came to the front. Times in milliseconds.
    fn front(&mut self, app: Option<String>, now: u64, idle: u64, day: u32) {
        self.close(now, idle, day);
        self.app = app;
        self.since = (self.stopped == 0).then_some(now);
    }

    fn stop(&mut self, why: Stop, on: bool, now: u64, idle: u64, day: u32) {
        let was = self.stopped;
        self.stopped = if on { was | why as u8 } else { was & !(why as u8) };
        if was == 0 && self.stopped != 0 {
            self.close(now, idle, day);
        } else if was != 0 && self.stopped == 0 {
            self.since = Some(now);
        }
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("usage.json")
}

/// Seconds by day of each program.
type Stored = HashMap<String, HashMap<u32, u64>>;

fn parse(v: &Value) -> Stored {
    let days = |v: &Value| v.as_object().into_iter().flatten().filter_map(|(d, s)| Some((d.parse().ok()?, s.as_u64()?))).collect();
    v["apps"].as_object().into_iter().flatten().map(|(path, v)| (path.clone(), days(v))).collect()
}

/// Adds what is pending to the file and forgets what is older than a month. What could not be saved stays pending.
fn save(dir: &Path, pending: &mut HashMap<(u32, String), u64>, today: u32) {
    if pending.is_empty() {
        return;
    }
    let saved = load_json(&file(dir)).and_then(|v| {
        let mut apps = parse(&v.unwrap_or_default());
        for ((day, path), ms) in pending.iter() {
            *apps.entry(path.clone()).or_default().entry(*day).or_default() += (ms + 500) / 1000;
        }
        apps.retain(|_, days| {
            days.retain(|day, seconds| day + DAYS > today && *seconds > 0);
            !days.is_empty()
        });
        let apps: serde_json::Map<_, _> = apps.into_iter().map(|(path, days)| (path, days.into_iter().map(|(d, s)| (d.to_string(), json!(s))).collect::<serde_json::Map<_, _>>().into())).collect();
        save_json(&file(dir), &json!({ "apps": apps }))
    });
    if saved.is_ok() {
        pending.clear();
    }
    sys::log_err("save usage", saved);
}

#[derive(Clone, PartialEq, Debug)]
pub struct Used {
    pub path: PathBuf,
    pub name: String,
    pub seconds: u64,
}

/// The programs used in the last `days` days, the most used first. It reads their files for the names, so it is for
/// another thread.
pub fn usage(dir: &Path, days: u32) -> Vec<Used> {
    let now = today();
    let apps = load_json(&file(dir)).ok().flatten().map(|v| parse(&v)).unwrap_or_default();
    let mut used: Vec<Used> = apps
        .into_iter()
        .filter_map(|(path, by_day)| {
            let seconds: u64 = by_day.iter().filter(|(day, _)| **day + days.min(DAYS) > now).map(|d| d.1).sum();
            let path = PathBuf::from(path);
            let name = procs::name(&path).unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
            (seconds > 0).then_some(Used { path, name, seconds })
        })
        .collect();
    used.sort_by(|a, b| b.seconds.cmp(&a.seconds).then_with(|| a.path.cmp(&b.path)));
    used
}

#[cfg(not(test))]
pub(super) use hook::Hook;

// It reads what the user is doing, so tests do not have it.
#[cfg(not(test))]
mod hook {
    use super::*;
    use std::cell::RefCell;
    use windows::{
        Win32::{
            Foundation::*,
            System::{Power::*, RemoteDesktop::*, SystemInformation::GetTickCount, SystemServices::GUID_SESSION_DISPLAY_STATUS, WindowsProgramming::QueryUnbiasedInterruptTime},
            UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
        },
        core::w,
    };

    /// Between two saves.
    const SAVE_EVERY: u64 = 5 * 60_000;

    struct Live {
        dir: PathBuf,
        tracker: Tracker,
        saved: u64,
    }

    thread_local!(static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) });

    /// Milliseconds the PC has been awake, and since the last key or mouse movement.
    fn clock() -> (u64, u64) {
        let mut time = 0;
        let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, ..Default::default() };
        unsafe {
            let _ = QueryUnbiasedInterruptTime(&mut time);
            let idle = if GetLastInputInfo(&mut last).as_bool() { GetTickCount().wrapping_sub(last.dwTime) } else { 0 };
            (time / 10_000, idle as u64)
        }
    }

    fn change(f: impl FnOnce(&mut Tracker, u64, u64, u32)) {
        LIVE.with(|l| {
            let Ok(mut l) = l.try_borrow_mut() else { return };
            let Some(l) = l.as_mut() else { return };
            let ((now, idle), day) = (clock(), today());
            f(&mut l.tracker, now, idle, day);
            // On the back of what happens anyway, so no timer wakes the PC.
            if now - l.saved >= SAVE_EVERY {
                l.saved = now;
                save(&l.dir, &mut l.tracker.pending, day);
            }
        });
    }

    fn class(window: HWND) -> String {
        let mut class = [0u16; 64];
        unsafe { GetClassNameW(window, &mut class) };
        sys::from_wide(&class)
    }

    /// The program of the window in front; none for the desktop, the taskbar and the like.
    fn program(window: HWND) -> Option<String> {
        let class = class(window);
        if window.is_invalid() || ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class.as_str()) {
            return None;
        }
        // A Store app's frame belongs to Windows; the app is the window inside it.
        let window = if class == "ApplicationFrameWindow" { unsafe { FindWindowExW(Some(window), None, w!("Windows.UI.Core.CoreWindow"), None) }.ok()? } else { window };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        let path = procs::image(pid)?.to_string_lossy().into_owned();
        let lower = path.to_lowercase();
        (!lower.contains("\\windows\\systemapps\\") && !lower.ends_with("\\lockapp.exe")).then_some(path)
    }

    unsafe extern "system" fn foreground(_: HWINEVENTHOOK, _: u32, window: HWND, _: i32, _: i32, _: u32, _: u32) {
        let app = program(window);
        change(|t, now, idle, day| t.front(app, now, idle, day));
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match (msg, wp.0 as u32) {
            (WM_WTSSESSION_CHANGE, what @ (WTS_SESSION_LOCK | WTS_SESSION_UNLOCK)) => change(|t, now, idle, day| t.stop(Stop::Locked, what == WTS_SESSION_LOCK, now, idle, day)),
            (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE) => {
                let setting = unsafe { &*(lp.0 as *const POWERBROADCAST_SETTING) };
                if setting.PowerSetting == GUID_SESSION_DISPLAY_STATUS {
                    // 0 is off; on and dimmed still count.
                    let off = setting.Data[0] == 0;
                    change(|t, now, idle, day| t.stop(Stop::ScreenOff, off, now, idle, day));
                }
            }
            _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
        LRESULT(1)
    }

    pub struct Hook {
        event: HWINEVENTHOOK,
        /// Hidden, to hear that the session is locked or the screen off.
        window: HWND,
        power: Option<HPOWERNOTIFY>,
    }

    impl Hook {
        pub fn new(dir: &Path) -> Option<Self> {
            let name = w!("RustyManager.Usage");
            let (window, event) = unsafe {
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: sys::instance(), lpszClassName: name, ..Default::default() });
                let window = CreateWindowExW(WS_EX_TOOLWINDOW, name, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(sys::instance()), None);
                sys::log_err("count usage", window.as_ref().map(|_| ()));
                let window = window.ok()?;
                (window, SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(foreground), 0, 0, WINEVENT_OUTOFCONTEXT))
            };
            let now = clock().0;
            let mut tracker = Tracker::default();
            tracker.front(program(unsafe { GetForegroundWindow() }), now, 0, today());
            LIVE.set(Some(Live { dir: dir.into(), tracker, saved: now }));
            let power = unsafe {
                sys::log_err("hear of the session", WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION));
                RegisterPowerSettingNotification(HANDLE(window.0), &GUID_SESSION_DISPLAY_STATUS, DEVICE_NOTIFY_WINDOW_HANDLE).ok()
            };
            Some(Self { event, window, power })
        }
    }

    impl Drop for Hook {
        fn drop(&mut self) {
            unsafe {
                let _ = UnhookWinEvent(self.event);
                let _ = WTSUnRegisterSessionNotification(self.window);
                if let Some(power) = self.power {
                    let _ = UnregisterPowerSettingNotification(power);
                }
                let _ = DestroyWindow(self.window);
            }
            if let Some(mut l) = LIVE.take() {
                let ((now, idle), day) = (clock(), today());
                l.tracker.close(now, idle, day);
                save(&l.dir, &mut l.tracker.pending, day);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const MIN: u64 = 60_000;

    #[test]
    fn only_the_time_someone_is_there_counts() {
        let mut t = Tracker::default();
        let app = |n: &str| Some(n.to_string());
        t.front(app("a"), 0, 0, 1);
        t.front(app("b"), 10 * MIN, MIN, 1);
        // Away for half an hour before something else came to the front.
        t.front(app("a"), 50 * MIN, 30 * MIN, 1);
        t.stop(Stop::Locked, true, 52 * MIN, 0, 1);
        t.stop(Stop::ScreenOff, true, 60 * MIN, 8 * MIN, 1);
        t.front(app("c"), 100 * MIN, 0, 1);
        t.stop(Stop::Locked, false, 100 * MIN, 0, 1);
        t.front(None, 101 * MIN, 0, 1);
        assert_eq!(t.pending.values().sum::<u64>(), (10 + 10 + 2) * MIN, "nothing with the screen still off");
        t.stop(Stop::ScreenOff, false, 110 * MIN, 0, 1);
        t.front(app("c"), 111 * MIN, 0, 2);
        t.front(None, 113 * MIN, 0, 2);
        let got = |day, name: &str| t.pending.get(&(day, name.to_string())).copied();
        assert_eq!((got(1, "a"), got(1, "b"), got(2, "c")), (Some(12 * MIN), Some(10 * MIN), Some(2 * MIN)));
    }

    #[test]
    fn a_month_is_kept_and_added_up() {
        let dir = sys::test_dir("usage");
        let now = today();
        let add = |entries: &[(u32, &str, u64)]| {
            let mut pending = entries.iter().map(|(d, p, s)| ((*d, p.to_string()), s * 1000)).collect();
            save(&dir, &mut pending, now);
            assert!(pending.is_empty());
        };
        add(&[(now - 30, r"C:\Sample\Old.exe", 9), (now - 8, r"C:\Sample\Editor.exe", 100), (now, r"C:\Sample\Browser.exe", 60)]);
        add(&[(now, r"C:\Sample\Editor.exe", 5)]);
        let short = |days| usage(&dir, days).into_iter().map(|u| (u.name, u.seconds)).collect::<Vec<_>>();
        assert_eq!(short(30), [("Editor".into(), 105), ("Browser".into(), 60)]);
        assert_eq!(short(7), [("Browser".into(), 60), ("Editor".into(), 5)]);
        assert!(!fs::read_to_string(file(&dir)).unwrap().contains("Old.exe"));
        fs::remove_dir_all(dir).unwrap();
    }
}
