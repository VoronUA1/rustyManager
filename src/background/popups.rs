//! Pop-ups: windows of other apps that look like advertising are noted down, and closed only once the user says so.
//! `popups.json` is written by the process in the notification area and by the panel, so both read it before writing.
use super::{load_json, save_json, today};
use crate::sys;
use serde_json::{Value, json};
use std::{
    io,
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::*,
    Graphics::{Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute}, Gdi::*},
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

const DAYS: u32 = 30;
/// Titles of one kind of window before they stop being told apart.
const TITLES: usize = 3;
const MOST: usize = 100;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Rule {
    /// File name of the program, in lower case.
    pub program: String,
    pub class: String,
    /// Exact, or empty for any.
    pub title: String,
    /// What the app is called.
    pub name: String,
    pub on: bool,
    /// Day it was last seen.
    pub seen: u32,
    /// The day of each time it was closed.
    pub blocked: Vec<u32>,
}

impl Rule {
    pub fn key(&self) -> (&str, &str, &str) {
        (&self.program, &self.class, &self.title)
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("popups.json")
}

/// The part of a class of window that stays the same: .NET adds another ending each time a program starts.
fn kind(class: &str) -> &str {
    let end = if class.starts_with("HwndWrapper[") { class.find(';') } else if class.starts_with("WindowsForms10.") { class.find(".app.") } else { None };
    &class[..end.unwrap_or(class.len())]
}

fn parse(v: &Value) -> Vec<Rule> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let day = |v: &Value| v.as_u64().and_then(|d| u32::try_from(d).ok());
    v["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let rule = Rule {
                program: text(&r["program"]),
                class: kind(&text(&r["class"])).into(),
                title: text(&r["title"]),
                name: text(&r["name"]),
                on: r["on"].as_bool().unwrap_or(false),
                seen: day(&r["seen"]).unwrap_or(0),
                blocked: r["blocked"].as_array().into_iter().flatten().filter_map(day).collect(),
            };
            (!rule.program.is_empty() && !rule.class.is_empty()).then_some(rule)
        })
        .collect()
}

/// Closings older than a month go, and what was only seen that long ago.
fn prune(rules: &mut Vec<Rule>, today: u32) {
    rules.iter_mut().for_each(|r| r.blocked.retain(|d| d + DAYS > today));
    rules.retain(|r| r.on || r.seen + DAYS > today);
}

fn read(dir: &Path) -> io::Result<Vec<Rule>> {
    let mut rules = load_json(&file(dir))?.map(|v| parse(&v)).unwrap_or_default();
    prune(&mut rules, today());
    Ok(rules)
}

/// What was seen and chosen.
pub fn load(dir: &Path) -> Vec<Rule> {
    let rules = read(dir);
    sys::log_err("read the pop-ups", rules.as_ref().map(|_| ()));
    rules.unwrap_or_default()
}

/// Reads the list, changes it and saves it. Returns it as saved.
pub fn edit(dir: &Path, change: impl FnOnce(&mut Vec<Rule>)) -> io::Result<Vec<Rule>> {
    let mut rules = read(dir)?;
    change(&mut rules);
    let list: Vec<Value> = rules.iter().map(|r| json!({"program": r.program, "class": r.class, "title": r.title, "name": r.name, "on": r.on, "seen": r.seen, "blocked": r.blocked})).collect();
    save_json(&file(dir), &json!({ "rules": list }))?;
    Ok(rules)
}

pub fn closed_last_month(dir: &Path) -> usize {
    load(dir).iter().map(|r| r.blocked.len()).sum()
}

/// The rule for a window: the one with its title, or the one for any title.
fn find(rules: &[Rule], program: &str, class: &str, title: &str) -> Option<usize> {
    let of = |title: &str| rules.iter().position(|r| r.key() == (program, class, title));
    of(title).or_else(|| of(""))
}

/// Notes that a window appeared. True if it has to be closed.
fn sight(rules: &mut Vec<Rule>, program: &str, class: &str, title: &str, name: impl FnOnce() -> String, day: u32) -> bool {
    if let Some(i) = find(rules, program, class, title) {
        let rule = &mut rules[i];
        rule.seen = day;
        if rule.on {
            rule.blocked.push(day);
        }
        return rule.on;
    }
    let same = |r: &Rule| !r.on && r.program == program && r.class == class;
    let mut title = title;
    // Titles that change every time would fill the list.
    if rules.iter().filter(|r| same(r)).count() >= TITLES {
        rules.retain(|r| !same(r));
        title = "";
    }
    if rules.len() >= MOST
        && let Some(oldest) = rules.iter().enumerate().filter(|r| !r.1.on).min_by_key(|r| r.1.seen).map(|r| r.0)
    {
        rules.remove(oldest);
    }
    rules.push(Rule { program: program.into(), class: class.into(), title: title.into(), name: name(), seen: day, ..Default::default() });
    false
}

/// What is known about a window. Sizes and distances in device-independent pixels.
#[derive(Clone, Debug, Default)]
struct Facts {
    top_level: bool,
    visible: bool,
    /// By a window that is seen, as dialogs are. Some programs hang all of theirs from a hidden one.
    owned: bool,
    cloaked: bool,
    minimized: bool,
    foreground: bool,
    topmost: bool,
    tool: bool,
    /// Asks to be in the taskbar even as a tool window.
    app_window: bool,
    /// Can be maximized or resized.
    resizable: bool,
    /// The mouse goes through it.
    click_through: bool,
    class: String,
    width: f32,
    height: f32,
    /// From its right edge to that of the work area, and the same at the bottom; negative if it goes past.
    from_right: f32,
    from_bottom: f32,
}

/// Menus, tooltips, shadows and the like.
const NOT_POPUPS: [&str; 6] = ["#32768", "#32771", "tooltips_class32", "SysShadow", "IME", "MSCTFIME UI"];

/// Whether a window looks like an advertising pop-up: small, on top, by the clock, and without having been asked for.
// shortcut: judged as it is when shown, and a program's dialogs never count; also follow moves if pop-ups that slide in slip by.
fn looks_like_one(f: &Facts) -> bool {
    let in_taskbar = !f.tool || f.app_window;
    f.top_level && f.visible && !f.owned && !f.cloaked && !f.minimized && !f.foreground && !f.click_through
        && (f.topmost || f.tool)
        // A program's main window is never closed.
        && !(f.resizable && in_taskbar)
        && !NOT_POPUPS.contains(&f.class.as_str())
        && (150. ..=600.).contains(&f.width) && (60. ..=500.).contains(&f.height)
        && (-20. ..=100.).contains(&f.from_right) && (-80. ..=100.).contains(&f.from_bottom)
}

/// Whether the windows of a program may be offered at all. Windows' own and elevated ones are already left out.
fn offered(program: &Path) -> bool {
    const SECURITY: [&str; 16] = [
        "windows defender", "windows security", "microsoft defender", "kaspersky", "bitdefender", "avast", "avg", "eset",
        "norton", "mcafee", "malwarebytes", "sophos", "trend micro", "avira", "f-secure", "panda security",
    ];
    let parts: Vec<String> = program.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    let security = parts.iter().any(|p| SECURITY.iter().any(|s| p.strip_prefix(s).is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '.']))));
    let store_host = parts.windows(2).any(|w| w[0] == "windowsapps" && w[1].starts_with("microsoft"));
    let ours = parts.last().is_none_or(|p| p.starts_with("rustymanager"));
    !security && !store_host && !ours
}

fn gather(window: HWND) -> Option<Facts> {
    unsafe {
        let style = GetWindowLongW(window, GWL_STYLE) as u32;
        let ex = GetWindowLongW(window, GWL_EXSTYLE) as u32;
        let mut r = RECT::default();
        GetWindowRect(window, &mut r).ok()?;
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
        // Of the screen, as the window may not know about scaling.
        let (mut dpi, mut unused) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused);
        let dip = |px: i32| px as f32 * 96. / dpi.max(1) as f32;
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        let mut class = [0u16; 256];
        GetClassNameW(window, &mut class);
        Some(Facts {
            top_level: GetAncestor(window, GA_ROOT) == window,
            visible: IsWindowVisible(window).as_bool(),
            owned: GetWindow(window, GW_OWNER).is_ok_and(|o| IsWindowVisible(o).as_bool()),
            cloaked: cloaked != 0,
            minimized: IsIconic(window).as_bool(),
            foreground: GetForegroundWindow() == window,
            topmost: ex & WS_EX_TOPMOST.0 != 0,
            tool: ex & WS_EX_TOOLWINDOW.0 != 0,
            app_window: ex & WS_EX_APPWINDOW.0 != 0,
            resizable: style & (WS_MAXIMIZEBOX.0 | WS_THICKFRAME.0) != 0,
            click_through: ex & WS_EX_TRANSPARENT.0 != 0,
            class: kind(&sys::from_wide(&class)).into(),
            width: dip(r.right - r.left),
            height: dip(r.bottom - r.top),
            from_right: dip(info.rcWork.right - r.right),
            from_bottom: dip(info.rcWork.bottom - r.bottom),
        })
    }
}

#[cfg(not(test))]
pub(super) use hook::Hook;

// It looks at and closes other programs' windows, so tests do not have it.
#[cfg(not(test))]
mod hook {
    use super::*;
    use crate::procs;
    use std::cell::RefCell;
    use windows::Win32::UI::Accessibility::*;

    struct Live {
        dir: PathBuf,
        only_under: Option<PathBuf>,
    }

    thread_local!(static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) });

    fn appeared(window: HWND, live: &Live) {
        // The cheap questions first: this runs for every window that is shown.
        unsafe {
            let ex = GetWindowLongW(window, GWL_EXSTYLE) as u32;
            if ex & (WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0) == 0 || !IsWindowVisible(window).as_bool() || GetAncestor(window, GA_ROOT) != window {
                return;
            }
        }
        let Some(facts) = gather(window).filter(looks_like_one) else { return };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        let Some(path) = procs::closable(pid) else { return };
        // Our own, whatever the file was renamed to.
        let ours = std::env::current_exe().is_ok_and(|exe| procs::inside(&path, &exe));
        if ours || !offered(&path) || live.only_under.as_deref().is_some_and(|folder| !procs::inside(&path, folder)) {
            return;
        }
        let Some(program) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return };
        let mut title = [0u16; 256];
        // Reads what Windows keeps, without waiting for the other program.
        unsafe { GetWindowTextW(window, &mut title) };
        let title = sys::from_wide(&title);
        let day = today();
        // Nothing to write for one already noted today.
        let rules = load(&live.dir);
        if find(&rules, &program, &facts.class, &title).is_some_and(|i| !rules[i].on && rules[i].seen == day) {
            return;
        }
        let name = || procs::name(&path).unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
        let mut close = false;
        let saved = edit(&live.dir, |rules| close = sight(rules, &program, &facts.class, &title, name, day));
        sys::log_err("save the pop-ups", saved);
        if close {
            // Like its own close button: the program decides what that means.
            sys::log_err("close a pop-up", unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) });
        }
    }

    unsafe extern "system" fn shown(_: HWINEVENTHOOK, _: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
        if object != OBJID_WINDOW.0 || child != 0 || window.is_invalid() {
            return;
        }
        LIVE.with(|l| {
            if let Ok(l) = l.try_borrow()
                && let Some(live) = l.as_ref()
            {
                appeared(window, live);
            }
        });
    }

    pub struct Hook(HWINEVENTHOOK);

    impl Hook {
        pub fn new(dir: &Path, only_under: Option<&Path>) -> Option<Self> {
            let hook = unsafe { SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(shown), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
            if hook.is_invalid() {
                sys::log_err::<(), _>("watch for pop-ups", Err(windows::core::Error::from_thread()));
                return None;
            }
            LIVE.set(Some(Live { dir: dir.into(), only_under: only_under.map(Into::into) }));
            Some(Self(hook))
        }
    }

    impl Drop for Hook {
        fn drop(&mut self) {
            let _ = unsafe { UnhookWinEvent(self.0) };
            LIVE.set(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use windows::core::w;

    fn ad() -> Facts {
        Facts { top_level: true, visible: true, topmost: true, tool: true, class: "SampleAd".into(), width: 360., height: 200., from_right: 12., from_bottom: 12., ..Default::default() }
    }

    #[test]
    fn a_window_is_the_same_after_starting_its_program_again() {
        assert_eq!(kind("WindowsForms10.Window.8.app.0.34f5582_r6_ad1"), kind("WindowsForms10.Window.8.app.0.141b42a_r9_ad1"));
        assert_eq!(kind("HwndWrapper[Ad.exe;;5b1f0d52-aaaa]"), "HwndWrapper[Ad.exe");
        assert_eq!(kind("Sample;Ad"), "Sample;Ad");
    }

    #[test]
    fn only_a_small_window_that_butts_in_by_the_clock_is_a_candidate() {
        assert!(looks_like_one(&ad()));
        assert!(looks_like_one(&Facts { tool: false, ..ad() }) && looks_like_one(&Facts { topmost: false, ..ad() }));
        assert!(looks_like_one(&Facts { resizable: true, ..ad() }), "a resizable tool window is not a main window");
        let no: [fn(&mut Facts); 17] = [
            |f| f.top_level = false,
            |f| f.visible = false,
            |f| f.owned = true,
            |f| f.cloaked = true,
            |f| f.minimized = true,
            |f| f.foreground = true,
            |f| f.click_through = true,
            |f| (f.topmost, f.tool) = (false, false),
            |f| (f.resizable, f.tool) = (true, false),
            |f| (f.resizable, f.app_window) = (true, true),
            |f| f.class = "tooltips_class32".into(),
            |f| f.class = "#32768".into(),
            |f| f.width = 900.,
            |f| f.height = 700.,
            |f| f.height = 32.,
            |f| f.from_right = 600.,
            |f| f.from_bottom = 400.,
        ];
        for (i, change) in no.iter().enumerate() {
            let mut facts = ad();
            change(&mut facts);
            assert!(!looks_like_one(&facts), "case {i}: {facts:?}");
        }
    }

    #[test]
    fn security_windows_and_ourselves_are_never_offered() {
        for path in [
            r"C:\Program Files\Windows Defender\MSASCui.exe",
            r"C:\Program Files\AVAST Software\Avast\AvastUI.exe",
            r"C:\Program Files\Kaspersky Lab\sample\avp.exe",
            r"C:\Program Files\ESET\ESET Security\egui.exe",
            r"C:\Program Files\WindowsApps\Microsoft.YourPhone_1\PhoneExperienceHost.exe",
            r"C:\Sample\RustyManager.exe",
        ] {
            assert!(!offered(Path::new(path)), "{path}");
        }
        for path in [r"C:\Program Files\Sample\Updater.exe", r"C:\Sample\Avgraph\avgraph.exe", r"C:\Program Files\WindowsApps\Vendor.Game_1\game.exe"] {
            assert!(offered(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn nothing_closes_until_it_is_switched_on_and_two_writers_keep_both() {
        let dir = sys::test_dir("popups");
        let now = today();
        let see = |title: &str| {
            let mut close = false;
            edit(&dir, |r| close = sight(r, "ad.exe", "SampleAd", title, || "Sample".into(), now)).unwrap();
            close
        };
        assert!(!see("Deal") && !see("Deal"));
        assert_eq!(load(&dir).len(), 1);
        // The panel switches it on; the other keeps adding.
        edit(&dir, |r| r[0].on = true).unwrap();
        assert!(!see("Other"));
        assert!(see("Deal"));
        let rules = load(&dir);
        assert_eq!((rules.len(), rules[0].on, rules[0].blocked.len(), closed_last_month(&dir)), (2, true, 1, 1));
        // Ever changing titles end up as one rule for any title, and what was chosen stays.
        for title in ["2", "3", "4"] {
            see(title);
        }
        let titles: Vec<String> = load(&dir).into_iter().map(|r| r.title).collect();
        assert_eq!(titles, ["Deal", ""]);
        fs::write(file(&dir), "{\"half").unwrap();
        assert!(load(&dir).is_empty() && file(&dir).with_extension("json.bad").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_month_later_only_the_choices_are_left() {
        let rule = |on, seen, blocked: &[u32]| Rule { program: "a".into(), class: "b".into(), on, seen, blocked: blocked.into(), ..Default::default() };
        let mut rules = vec![rule(false, 70, &[]), rule(true, 10, &[10, 71, 100]), rule(false, 71, &[])];
        prune(&mut rules, 100);
        assert_eq!(rules, [rule(true, 10, &[71, 100]), rule(false, 71, &[])]);
    }

    #[test]
    fn a_hidden_window_of_ours_is_read_and_is_no_candidate() {
        let window = unsafe { CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("STATIC"), w!("Sample"), WS_POPUP, -32000, -32000, 300, 150, None, None, None, None) }.unwrap();
        let facts = gather(window).unwrap();
        unsafe { DestroyWindow(window) }.unwrap();
        assert!(facts.top_level && !facts.visible && !facts.owned && facts.topmost && facts.tool && !facts.resizable);
        assert_eq!(facts.class, "Static");
        assert!(facts.width > 0. && !looks_like_one(&facts));
    }
}
