//! The process behind the two bars: what is on follows `settings.json`, and it ends with the icon or when both are off.
use super::{float::{self, Look}, *};
use crate::{capture, lang, pages::World, settings::{Flag, Settings}, sys, tray};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex, atomic::{AtomicU32, Ordering}},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::FileSystem::*,
        System::{Com::*, Ole::*, SystemInformation::*, Threading::*},
        UI::{Accessibility::*, HiDpi::*, Input::KeyboardAndMouse::GetDoubleClickTime, WindowsAndMessaging::*},
    },
    core::*,
};

/// From the bars: what was pressed.
const WM_DESK: u32 = WM_APP + 30;
const WM_PICK: u32 = WM_APP + 31;
/// From the hooks: a button went down, a selection may have been made, a key was pressed.
const WM_PRESSED: u32 = WM_APP + 32;
const WM_GESTURE: u32 = WM_APP + 33;
const WM_TYPED: u32 = WM_APP + 34;
/// A thread read the selection.
const WM_READ: u32 = WM_APP + 35;
const T_SELECTED: usize = 1;
const SELECTED_FOR: u32 = 5000;
/// Longest selection offered.
const LONGEST: i32 = 5000;

struct State {
    world: World,
    settings: Settings,
    control: HWND,
    bar: Option<HWND>,
    selected: Option<HWND>,
    text: String,
    mouse: Option<HHOOK>,
    keys: Option<HHOOK>,
    /// The window in front when the button went down, to tell a selection from a window being moved.
    front: (isize, RECT),
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// The hooks only take note of this and post: they hold up the whole mouse and keyboard.
    static CONTROL: Cell<isize> = const { Cell::new(0) };
    static DOWN: Cell<((i32, i32), u32)> = const { Cell::new(((0, 0), 0)) };
    static BEFORE: Cell<Option<((i32, i32), u32)>> = const { Cell::new(None) };
    static SLOP: Cell<(i32, u32)> = const { Cell::new((4, 500)) };
}

/// Readings are numbered; only the answer to the last one counts.
static ASKED: AtomicU32 = AtomicU32::new(0);
static ANSWER: Mutex<Option<Answer>> = Mutex::new(None);
/// Number of the reading, the text and where to show it.
type Answer = (u32, String, (i32, i32));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

fn packed((x, y): (i32, i32)) -> usize {
    (x as u32 as u64 | (y as u32 as u64) << 32) as usize
}

fn unpacked(v: usize) -> (i32, i32) {
    (v as u32 as i32, (v as u64 >> 32) as u32 as i32)
}

fn post(msg: u32, wp: usize, lp: isize) {
    let _ = unsafe { PostMessageW(Some(HWND(CONTROL.get() as _)), msg, WPARAM(wp), LPARAM(lp)) };
}

unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let m = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        let at = (m.pt.x, m.pt.y);
        match wp.0 as u32 {
            WM_LBUTTONDOWN => {
                DOWN.set((at, m.time));
                post(WM_PRESSED, packed(at), 0);
            }
            WM_LBUTTONUP => {
                let (down, (slop, double)) = (DOWN.get(), SLOP.get());
                if selecting(BEFORE.replace(Some(down)), down, at, slop, double) {
                    post(WM_GESTURE, packed(down.0), packed(at) as isize);
                }
            }
            WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL => post(WM_PRESSED, packed(at), 0),
            _ => {}
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Only there while the small bar is, to take it away. Which key it was is not looked at.
unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        post(WM_TYPED, 0, 0);
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

fn screen_at(at: (i32, i32), flags: MONITOR_FROM_FLAGS) -> Option<(Area, Area, f32)> {
    unsafe {
        let m = MonitorFromPoint(POINT { x: at.0, y: at.1 }, flags);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if m.is_invalid() || !GetMonitorInfoW(m, &mut mi).as_bool() {
            return None;
        }
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Some((area(mi.rcMonitor), area(mi.rcWork), dx as f32 / 96.))
    }
}

fn area(r: RECT) -> Area {
    Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

fn memory() -> Option<u32> {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok().map(|()| m.dwMemoryLoad)
}

impl State {
    fn show_bar(&mut self) {
        let control = self.control.0 as isize;
        let at = Rc::new(Cell::new(saved_place(&self.world.dir)));
        let (kept, dir) = (at.clone(), self.world.dir.clone());
        let desk = Desk::new(
            Box::new(move |a| {
                let _ = unsafe { PostMessageW(Some(HWND(control as _)), WM_DESK, WPARAM(a as usize), LPARAM(0)) };
            }),
            memory,
            Box::new(move |r| {
                let top_middle = (r.x + r.w / 2, r.y);
                kept.set(Some(top_middle));
                sys::log_err("keep the place of the bar", keep_place(&dir, top_middle));
            }),
        );
        let place = Box::new(move |w: i32, h: i32| {
            let saved = at.get();
            let work = saved.and_then(|p| screen_at(p, MONITOR_DEFAULTTONULL)).map(|s| s.1);
            let main = screen_at((0, 0), MONITOR_DEFAULTTOPRIMARY).map_or_else(Area::default, |s| s.1);
            super::place(saved, (w, h), work, main)
        });
        let options = float::Options { owner: None, activate: false, drag: true, look: Look { theme: self.settings.theme } };
        self.bar = float::show(Box::new(desk), place, options).map_err(|e| sys::log_err::<(), _>("show the bar", Err(e))).ok();
    }

    /// Makes what is on screen and hooked match the settings. False when nothing is wanted.
    fn apply(&mut self, new: Settings) -> bool {
        let changed = (self.settings.theme, self.settings.lang) != (new.theme, new.lang);
        self.settings = new;
        lang::set(self.settings.lang);
        if let Some(bar) = self.bar.take_if(|_| changed || !self.settings.on(Flag::Toolbar)) {
            let _ = unsafe { DestroyWindow(bar) };
        }
        if self.bar.is_none() && self.settings.on(Flag::Toolbar) {
            self.show_bar();
        }
        if self.settings.on(Flag::SelectToolbar) {
            if self.mouse.is_none() {
                let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), Some(sys::instance()), 0) };
                self.mouse = hook.map_err(|e| sys::log_err::<(), _>("watch the mouse", Err(e))).ok();
            }
        } else {
            self.dismiss();
            if let Some(hook) = self.mouse.take() {
                let _ = unsafe { UnhookWindowsHookEx(hook) };
            }
        }
        self.settings.on(Flag::Toolbar) || self.settings.on(Flag::SelectToolbar)
    }

    fn dismiss(&mut self) {
        // What is being read is no longer wanted either.
        ASKED.fetch_add(1, Ordering::Relaxed);
        self.text.clear();
        unsafe {
            let _ = KillTimer(Some(self.control), T_SELECTED);
            if let Some(hook) = self.keys.take() {
                let _ = UnhookWindowsHookEx(hook);
            }
            if let Some(w) = self.selected.take() {
                let _ = DestroyWindow(w);
            }
        }
    }

    fn on_own(&self, at: (i32, i32)) -> bool {
        self.selected.iter().chain(&self.bar).any(|w| {
            let mut r = RECT::default();
            unsafe { GetWindowRect(*w, &mut r).is_ok() && PtInRect(&r, POINT { x: at.0, y: at.1 }).as_bool() }
        })
    }

    fn gesture(&mut self, down: (i32, i32), up: (i32, i32)) {
        if self.mouse.is_none() || self.on_own(down) {
            return;
        }
        let front = unsafe { GetForegroundWindow() };
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(front, &mut r) };
        // Moved or resized: that drag was not over text.
        if (front.0 as isize, r) == (self.front.0, self.front.1) || self.front.0 != front.0 as isize {
            let mut owner = 0;
            unsafe { GetWindowThreadProcessId(front, Some(&mut owner)) };
            let title_bar = unsafe { GetWindowLongPtrW(front, GWL_STYLE) } as u32 & WS_CAPTION.0 == WS_CAPTION.0;
            if owner == std::process::id() || screen_at(up, MONITOR_DEFAULTTONEAREST).is_some_and(|s| full_screen(area(r), s.0, title_bar)) {
                return;
            }
            read(self.control, down, up);
        }
    }

    fn show_selected(&mut self, text: String, at: (i32, i32)) {
        self.dismiss();
        self.text = text;
        let control = self.control.0 as isize;
        let view = Selected {
            send: Box::new(move |p| {
                let _ = unsafe { PostMessageW(Some(HWND(control as _)), WM_PICK, WPARAM(p as usize), LPARAM(0)) };
            }),
        };
        let place = Box::new(move |w: i32, h: i32| {
            let (_, work, scale) = screen_at(at, MONITOR_DEFAULTTONEAREST).unwrap_or_default();
            by_pointer(at, (w, h), (10. * scale) as i32, work)
        });
        let options = float::Options { owner: None, activate: false, drag: false, look: Look { theme: self.settings.theme } };
        self.selected = float::show(Box::new(view), place, options).map_err(|e| sys::log_err::<(), _>("show the tools for text", Err(e))).ok();
        if self.selected.is_some() {
            unsafe {
                self.keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(sys::instance()), 0).ok();
                SetTimer(Some(self.control), T_SELECTED, SELECTED_FOR, None);
            }
        }
    }

    fn pick(&mut self, what: usize) {
        match what {
            x if x == Pick::Copy as usize => sys::set_clipboard(&self.text),
            x if x == Pick::Search as usize => crate::pages::open(&capture::search_address(&self.text)),
            _ => crate::pages::open(&capture::translate_address(&self.text)),
        }
        self.dismiss();
    }

    fn desk(&mut self, what: usize) {
        // The window this opens must be able to come to the front.
        let open = |world: &World, args: &[&str]| {
            let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
            world.launch(args);
        };
        match what {
            x if x == Act::Open as usize => open(&self.world, &["--panel"]),
            x if x == Act::Capture as usize => open(&self.world, &["--capture"]),
            x if x == Act::Text as usize => open(&self.world, &["--capture", "text"]),
            _ => {
                let mut s = Settings::load(&self.world.dir);
                s.turn(Flag::Toolbar, false);
                sys::log_err("save settings", s.save(&self.world.dir));
                self.world.settings_changed();
                if !self.apply(s) {
                    unsafe { PostQuitMessage(0) };
                }
            }
        }
    }
}

/// The text selected in the control with the keyboard, if it is where the mouse was. Nothing is copied nor typed.
fn selected_text(down: (i32, i32), up: (i32, i32)) -> Result<Option<String>> {
    unsafe {
        let uia: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        uia.SetConnectionTimeout(500)?;
        uia.SetTransactionTimeout(500)?;
        let element = uia.GetFocusedElement()?;
        if element.CurrentIsPassword()?.as_bool() {
            return Ok(None);
        }
        let pattern: IUIAutomationTextPattern = element.GetCurrentPatternAs(UIA_TextPatternId)?;
        let ranges = pattern.GetSelection()?;
        if ranges.Length()? < 1 {
            return Ok(None);
        }
        let range = ranges.GetElement(0)?;
        let array = range.GetBoundingRectangles()?;
        let (low, high) = (SafeArrayGetLBound(array, 1)?, SafeArrayGetUBound(array, 1)?);
        let mut data = std::ptr::null_mut();
        SafeArrayAccessData(array, &mut data)?;
        let rects = std::slice::from_raw_parts(data as *const f64, (high - low + 1).max(0) as usize);
        // A selection left elsewhere must not answer to a drag of a scroll bar or a picture.
        let here = near(rects, down, 40.) || near(rects, up, 40.);
        let _ = SafeArrayUnaccessData(array);
        let _ = SafeArrayDestroy(array);
        if !here {
            return Ok(None);
        }
        let text = String::from_utf16_lossy(&range.GetText(LONGEST)?);
        Ok(Some(text.trim().to_string()).filter(|t| !t.is_empty()))
    }
}

fn read(control: HWND, down: (i32, i32), up: (i32, i32)) {
    let number = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
    let control = control.0 as isize;
    // shortcut: a program that never answers keeps its thread until it does, share one thread if they pile up.
    let running = Arc::new(());
    static RUNNING: Mutex<Vec<std::sync::Weak<()>>> = Mutex::new(Vec::new());
    {
        let Ok(mut all) = RUNNING.lock() else { return };
        all.retain(|w| w.strong_count() > 0);
        if all.len() >= 3 {
            return;
        }
        all.push(Arc::downgrade(&running));
    }
    std::thread::spawn(move || {
        let _running = running;
        // The program needs a moment to mark what was selected.
        unsafe { Sleep(80) };
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            return;
        }
        // Programs without text to give answer with an error: there is nothing to show then.
        if let Ok(Some(text)) = selected_text(down, up)
            && let Ok(mut answer) = ANSWER.lock()
        {
            *answer = Some((number, text, up));
            let _ = unsafe { PostMessageW(Some(HWND(control as _)), WM_READ, WPARAM(0), LPARAM(0)) };
        }
        unsafe { CoUninitialize() };
    });
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_DESK => drop(with(|s| s.desk(wp.0))),
        WM_PICK => drop(with(|s| s.pick(wp.0))),
        WM_PRESSED => drop(with(|s| {
            if s.on_own(unpacked(wp.0)) {
                return;
            }
            s.dismiss();
            let front = unsafe { GetForegroundWindow() };
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(front, &mut r) };
            s.front = (front.0 as isize, r);
        })),
        WM_GESTURE => drop(with(|s| s.gesture(unpacked(wp.0), unpacked(lp.0 as usize)))),
        WM_TYPED => drop(with(|s| s.dismiss())),
        WM_READ => {
            let answer = ANSWER.lock().ok().and_then(|mut a| a.take());
            if let Some((number, text, at)) = answer
                && number == ASKED.load(Ordering::Relaxed)
            {
                with(|s| s.show_selected(text, at));
            }
        }
        WM_TIMER if wp.0 == T_SELECTED => drop(with(|s| {
            let mut p = POINT::default();
            // Not from under the pointer.
            if unsafe { GetCursorPos(&mut p) }.is_err() || !s.on_own((p.x, p.y)) {
                s.dismiss();
            }
        })),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Shows the bar until it is closed or switched off in the settings.
pub fn run(world: World) -> Result<()> {
    let sandbox = world.sandbox.is_some();
    let name = sys::wide(if sandbox { "Local\\RustyManager.Toolbar.Sandbox" } else { "Local\\RustyManager.Toolbar" });
    let _one = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(());
    }
    // Without the icon there is nobody to serve.
    let Some(icon) = tray::find(sandbox) else { return Ok(()) };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(icon, Some(&mut pid)) };
    let tray = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }?;
    std::fs::create_dir_all(&world.dir)?;
    let dir = sys::wide(&world.dir.to_string_lossy());
    let watch = unsafe { FindFirstChangeNotificationW(PCWSTR(dir.as_ptr()), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE) }?;

    let control = unsafe {
        let class = w!("RustyManager.Toolbar");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: sys::instance(), lpszClassName: class, ..Default::default() };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        CreateWindowExW(Default::default(), class, None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(sys::instance()), None)?
    };
    CONTROL.set(control.0 as isize);
    SLOP.set(unsafe { (GetSystemMetrics(SM_CXDRAG).max(4), GetDoubleClickTime()) });
    let settings = Settings::load(&world.dir);
    lang::set(settings.lang);
    STATE.set(Some(State { world, settings: settings.clone(), control, bar: None, selected: None, text: String::new(), mouse: None, keys: None, front: (0, RECT::default()) }));
    let mut wanted = with(|s| s.apply(settings)) == Some(true);

    let handles = [watch, tray];
    let mut msg = MSG::default();
    'run: while wanted {
        let woke = unsafe { MsgWaitForMultipleObjects(Some(&handles), false, INFINITE, QS_ALLINPUT) };
        if woke == WAIT_OBJECT_0 {
            unsafe { FindNextChangeNotification(watch) }?;
            wanted = with(|s| {
                let new = Settings::load(&s.world.dir);
                new == s.settings || s.apply(new)
            }) == Some(true);
        } else if woke.0 == WAIT_OBJECT_0.0 + handles.len() as u32 {
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                if msg.message == WM_QUIT {
                    break 'run;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        } else {
            // The icon is gone, or the wait failed.
            break;
        }
    }
    with(|s| {
        s.dismiss();
        if let Some(hook) = s.mouse.take() {
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
    });
    unsafe {
        let _ = FindCloseChangeNotification(watch);
        let _ = CloseHandle(tray);
    }
    Ok(())
}
