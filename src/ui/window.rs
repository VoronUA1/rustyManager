//! The real window around a `View`: messages, title bar, backdrop, painting and the message loop.
use super::{access, gfx::Renderer, theme::Theme, *};
use crate::sys::{self, log_err};
use std::{cell::RefCell, mem::size_of_val};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{DataExchange::*, Memory::*},
        UI::{Controls::WM_MOUSELEAVE, HiDpi::*, Input::Ime::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub const CAPTION: f32 = 48.;
pub const CAP_MIN: Id = 2;
pub const CAP_MAX: Id = 4;
pub const CAP_CLOSE: Id = 6;
pub(crate) const WM_ACTIONS: u32 = WM_APP + 10;
const WM_WAKE: u32 = WM_APP + 11;
/// Another copy of the program asks for a page, by its number.
pub const WM_SHOW: u32 = WM_APP + 12;
const T_PAINT: usize = 1;

pub struct Options {
    pub class: PCWSTR,
    pub title: String,
    /// In device-independent pixels.
    pub size: (f32, f32),
    pub min: (f32, f32),
    pub icon: HICON,
    /// Always the same size, next to the notification area; otherwise in the middle and resizable.
    pub corner: bool,
    /// Never shown to the user nor activated: for tests.
    pub hidden: bool,
}

struct Window {
    ui: Ui,
    view: Box<dyn View>,
    renderer: Option<Renderer>,
    min: (f32, f32),
    /// What shows behind what we leave transparent; `Solid` is nothing.
    material: Material,
    themed: Option<(bool, Material)>,
}

thread_local!(static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) });

/// None while the window is already busy, as in messages sent by our own calls.
fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

pub(super) fn clipboard_text() -> String {
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(None).is_err() {
            return String::new();
        }
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|h| {
            let mem = HGLOBAL(h.0);
            let p = GlobalLock(mem) as *const u16;
            if p.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(p, GlobalSize(mem) / 2);
            let s = String::from_utf16_lossy(&all[..all.iter().position(|c| *c == 0).unwrap_or(all.len())]);
            let _ = GlobalUnlock(mem);
            Some(s)
        });
        let _ = CloseClipboard();
        text.unwrap_or_default()
    }
}

fn set_attribute<T>(hwnd: HWND, which: DWMWINDOWATTRIBUTE, v: T) -> bool {
    unsafe { DwmSetWindowAttribute(hwnd, which, &v as *const _ as *const _, size_of_val(&v) as u32) }.is_ok()
}

impl Window {
    /// Matches the frame and the backdrop to the theme the view chose.
    fn dress(&mut self, hwnd: HWND) {
        let material = if self.ui.th.contrast || system_plain() { Material::Solid } else { self.ui.material };
        let look = (self.ui.th.dark, material);
        if self.themed.replace(look) == Some(look) {
            return;
        }
        set_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, BOOL::from(look.0));
        let backdrop = match material {
            Material::Mica => DWMSBT_MAINWINDOW,
            Material::MicaAlt => DWMSBT_TABBEDWINDOW,
            Material::Acrylic => DWMSBT_TRANSIENTWINDOW,
            Material::Solid => DWMSBT_NONE,
        };
        // Fails before Windows 11 22H2: then the background is solid.
        self.material = if set_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, backdrop) { material } else { Material::Solid };
    }

    /// The color under everything that is drawn.
    fn background(&self) -> Argb {
        let back = self.ui.th.back;
        match self.material {
            // Our own blue, with a hint of what is behind.
            Material::Mica => back.alpha(0.86),
            Material::MicaAlt => back.alpha(0.76),
            Material::Acrylic => back.alpha(0.7),
            Material::Solid => back,
        }
    }

    fn paint(&mut self, hwnd: HWND) {
        self.ui.now = clock();
        if unsafe { IsIconic(hwnd) }.as_bool() {
            return;
        }
        self.ui.visible = on_screen(hwnd);
        self.ui.pass(&mut *self.view);
        self.dress(hwnd);
        let size = ((self.ui.size.0 * self.ui.scale).round() as u32, (self.ui.size.1 * self.ui.scale).round() as u32);
        let back = self.background();
        // A lost graphics device is replaced once; if that fails too, the next paint tries again.
        for _ in 0..2 {
            if self.renderer.is_none() {
                match Renderer::for_window(hwnd, size) {
                    Ok(r) => self.renderer = Some(r),
                    Err(e) => return log_err::<(), _>("create the graphics device", Err(e)),
                }
            }
            let r = self.renderer.as_mut().unwrap();
            match r.resize(size).and_then(|_| r.draw(self.ui.layers(), back, self.ui.scale)) {
                Ok(()) => break,
                Err(e) => {
                    log_err::<(), _>("draw", Err(&e));
                    self.renderer = None;
                }
            }
        }
        unsafe {
            match self.ui.next_paint() {
                Some(t) if t <= self.ui.now => {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                Some(t) => {
                    SetTimer(Some(hwnd), T_PAINT, (t - self.ui.now).max(10.) as u32, None);
                }
                None => {
                    let _ = KillTimer(Some(hwnd), T_PAINT);
                }
            }
        }
    }

    fn resized(&mut self, hwnd: HWND) {
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(hwnd, &mut r) };
        self.ui.scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.;
        self.ui.size = (r.right as f32 / self.ui.scale, r.bottom as f32 / self.ui.scale);
        self.ui.maximized = unsafe { IsZoomed(hwnd) }.as_bool();
    }
}

/// Milliseconds. `GetTickCount64` moves in steps of 16, which makes anything that moves stutter.
fn clock() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    1000. + START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.
}

fn point(lp: LPARAM) -> POINT {
    POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 }
}

fn mods() -> Mods {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    Mods { ctrl: down(VK_CONTROL), shift: down(VK_SHIFT), alt: down(VK_MENU) }
}

fn track_leave(hwnd: HWND, flags: TRACKMOUSEEVENT_FLAGS) {
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | flags, hwndTrack: hwnd, dwHoverTime: 0 };
    let _ = unsafe { TrackMouseEvent(&mut t) };
}

fn repaint(hwnd: HWND) {
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

/// Caption button under a hit-test code.
fn caption_id(hit: u32) -> Option<(Id, u32)> {
    match hit {
        HTMINBUTTON => Some((CAP_MIN, SC_MINIMIZE)),
        HTMAXBUTTON => Some((CAP_MAX, SC_MAXIMIZE)),
        HTCLOSE => Some((CAP_CLOSE, SC_CLOSE)),
        _ => None,
    }
}

fn system_command(hwnd: HWND, mut command: u32) {
    if command == SC_MAXIMIZE && unsafe { IsZoomed(hwnd) }.as_bool() {
        command = SC_RESTORE;
    }
    let _ = unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
}

/// Input for the view, in its own coordinates.
fn input(hwnd: HWND, f: impl FnOnce(&mut Ui, &mut dyn View)) {
    let close = with(|w| {
        w.ui.now = clock();
        f(&mut w.ui, &mut *w.view);
        std::mem::take(&mut w.ui.close)
    });
    repaint(hwnd);
    if close == Some(true) {
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

fn hit_test(hwnd: HWND, screen: POINT, normal: LRESULT) -> LRESULT {
    if normal.0 != HTCLIENT as isize {
        return normal;
    }
    let mut p = screen;
    let _ = unsafe { ScreenToClient(hwnd, &mut p) };
    let hit = with(|w| {
        let at = (p.x as f32 / w.ui.scale, p.y as f32 / w.ui.scale);
        match w.ui.node_at(at).map(|n| n.id) {
            // The thin top border goes first: it is the only way to grab it.
            Some(CAP_CLOSE | CAP_MAX | CAP_MIN) | None if at.1 < 5. && !w.ui.maximized && !w.ui.fixed => HTTOP,
            Some(CAP_CLOSE) => HTCLOSE,
            // Windows shows its Snap Layouts over this one.
            Some(CAP_MAX) => HTMAXBUTTON,
            Some(CAP_MIN) => HTMINBUTTON,
            Some(_) => HTCLIENT,
            None if at.1 < CAPTION && !w.ui.light_popup() => HTCAPTION,
            None => HTCLIENT,
        }
    });
    LRESULT(hit.unwrap_or(HTCLIENT) as isize)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let default = || unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    let scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.;
    let client = |p: POINT| (p.x as f32 / scale, p.y as f32 / scale);
    let from_screen = |mut p: POINT| {
        let _ = unsafe { ScreenToClient(hwnd, &mut p) };
        client(p)
    };
    match msg {
        WM_NCCALCSIZE if wp.0 != 0 => {
            // The normal frame, except that our title bar takes the place of Windows'.
            let r = unsafe { &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] };
            let top = r.top;
            default();
            r.top = top;
            if unsafe { IsZoomed(hwnd) }.as_bool() {
                // A maximized window hangs over the edges of the screen.
                let dpi = unsafe { GetDpiForWindow(hwnd) };
                r.top += unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
            }
        }
        WM_NCHITTEST => return hit_test(hwnd, point(lp), default()),
        WM_GETMINMAXINFO => {
            let (w, h) = with(|w| w.min).unwrap_or_default();
            let info = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
            info.ptMinTrackSize = POINT { x: (w * scale) as i32, y: (h * scale) as i32 };
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            with(|w| w.paint(hwnd));
            with(|w| access::update(hwnd, &w.ui));
        }
        WM_SIZE if wp.0 as u32 == SIZE_MINIMIZED => {
            // Nothing is read nor drawn until it comes back, so what drawing needs is let go too.
            let _ = unsafe { KillTimer(Some(hwnd), T_PAINT) };
            with(|w| {
                w.renderer = None;
                w.ui.text.forget();
            });
        }
        WM_WAKE => input(hwnd, |ui, v| v.notice(ui, Notice::Signal)),
        WM_SHOW => input(hwnd, |ui, v| v.notice(ui, Notice::Show(wp.0))),
        WM_SIZE => {
            with(|w| w.resized(hwnd));
            repaint(hwnd);
            // Painted now, so the contents follow the edge being dragged.
            let _ = unsafe { UpdateWindow(hwnd) };
        }
        WM_DPICHANGED => {
            let r = unsafe { &*(lp.0 as *const RECT) };
            let _ = unsafe { SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE) };
            with(|w| w.resized(hwnd));
            repaint(hwnd);
        }
        WM_TIMER => {
            let _ = unsafe { KillTimer(Some(hwnd), T_PAINT) };
            repaint(hwnd);
        }
        WM_MOUSEMOVE => {
            let released = wp.0 & 1 == 0;
            let changed = with(|w| {
                w.ui.now = clock();
                if released {
                    w.ui.mouse_cancel();
                }
                w.ui.mouse_move(&mut *w.view, client(point(lp)))
            });
            track_leave(hwnd, Default::default());
            if changed == Some(true) {
                repaint(hwnd);
            }
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            with(|w| w.ui.mouse_leave());
            repaint(hwnd);
        }
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            input(hwnd, |ui, v| ui.mouse_down(v, client(point(lp)), wp.0 & 4 != 0));
        }
        WM_LBUTTONUP => {
            input(hwnd, |ui, v| ui.mouse_up(v, client(point(lp))));
            let _ = unsafe { ReleaseCapture() };
        }
        WM_CAPTURECHANGED => {
            with(|w| w.ui.mouse_cancel());
        }
        WM_NCMOUSEMOVE => {
            let on_button = caption_id(wp.0 as u32).is_some();
            let changed = with(|w| if on_button { w.ui.mouse_move(&mut *w.view, from_screen(point(lp))) } else { w.ui.mouse_move(&mut *w.view, (-1., -1.)) });
            track_leave(hwnd, TME_NONCLIENT);
            if changed == Some(true) {
                repaint(hwnd);
            }
            return default();
        }
        WM_NCLBUTTONDOWN => {
            if caption_id(wp.0 as u32).is_none() {
                return default();
            }
            input(hwnd, |ui, v| ui.mouse_down(v, from_screen(point(lp)), false));
        }
        WM_NCLBUTTONUP => {
            let Some((id, command)) = caption_id(wp.0 as u32) else { return default() };
            if with(|w| std::mem::take(&mut w.ui.active) == id) == Some(true) {
                system_command(hwnd, command);
            }
            repaint(hwnd);
        }
        WM_MOUSEWHEEL => {
            let mut lines = 3u32;
            let _ = unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut lines as *mut _ as *mut _), Default::default()) };
            let notches = (wp.0 >> 16) as i16 as f32 / 120.;
            input(hwnd, |ui, _| ui.wheel(from_screen(point(lp)), notches * lines.min(20) as f32));
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let mut used = false;
            input(hwnd, |ui, v| {
                let mods = mods();
                used = ui.key(v, wp.0 as u16, mods);
            });
            if !used {
                return default();
            }
        }
        WM_CHAR => input(hwnd, |ui, v| ui.char(v, wp.0 as u16)),
        WM_IME_STARTCOMPOSITION => {
            if let Some(Some(c)) = with(|w| w.ui.caret) {
                unsafe {
                    let ime = ImmGetContext(hwnd);
                    let at = POINT { x: (c.x * scale) as i32, y: (c.y * scale) as i32 };
                    let _ = ImmSetCompositionWindow(ime, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: at, ..Default::default() });
                    let _ = ImmReleaseContext(hwnd, ime);
                }
            }
            return default();
        }
        WM_SETCURSOR if lp.0 as u32 & 0xFFFF == HTCLIENT => {
            let shape = match with(|w| w.ui.hot_role().cloned()).flatten() {
                Some(Role::Edit(_)) => IDC_IBEAM,
                Some(Role::Link) => IDC_HAND,
                _ => IDC_ARROW,
            };
            unsafe { SetCursor(LoadCursorW(None, shape).ok()) };
            return LRESULT(1);
        }
        WM_ACTIVATE => {
            let on = wp.0 & 0xFFFF != 0;
            input(hwnd, |ui, v| {
                ui.active_window = on;
                v.notice(ui, Notice::Active(on));
            });
            return default();
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => {
            input(hwnd, |ui, v| {
                ui.motion = animations();
                ui.th = Theme::load(ui.mode);
                v.notice(ui, Notice::SystemColors);
            });
            with(|w| w.themed = None);
            return default();
        }
        WM_ACTIONS => {
            for ev in access::take_actions() {
                match ev {
                    Ev::Click(CAP_MIN) => system_command(hwnd, SC_MINIMIZE),
                    Ev::Click(CAP_MAX) => system_command(hwnd, SC_MAXIMIZE),
                    Ev::Click(CAP_CLOSE) => system_command(hwnd, SC_CLOSE),
                    Ev::Click(id) => input(hwnd, |ui, v| ui.click(v, id)),
                    // How assistive programs ask for the focus.
                    Ev::Press { id, .. } => input(hwnd, |ui, v| ui.focus_to(v, id, true)),
                    ev => input(hwnd, |ui, v| ui.set_value(v, ev)),
                }
            }
        }
        WM_GETOBJECT => {
            let answer = WINDOW.with(|w| match w.try_borrow() {
                Ok(w) => access::answer(hwnd, wp, lp, w.as_ref().map(|w| &w.ui)),
                Err(_) => access::answer(hwnd, wp, lp, None),
            });
            return answer.unwrap_or_else(default);
        }
        WM_CLOSE => {
            input(hwnd, |ui, v| v.notice(ui, Notice::Closing));
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        // Windows is shutting down: nothing may be left unsaved.
        WM_ENDSESSION if wp.0 != 0 => input(hwnd, |ui, v| v.notice(ui, Notice::Closing)),
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return default(),
    }
    LRESULT(0)
}

/// Where a window of this size goes: the middle of the screen in use.
fn place(o: &Options, scale: f32, monitor: HMONITOR) -> RECT {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut mi) };
    let work = mi.rcWork;
    let (w, h) = ((o.size.0 * scale) as i32, (o.size.1 * scale) as i32);
    let (w, h) = (w.min(work.right - work.left), h.min(work.bottom - work.top));
    let gap = (24. * scale) as i32;
    let (x, y) = if o.hidden { (-20_000, 0) } else if o.corner { (work.right - w - gap, work.bottom - h - gap) } else { ((work.left + work.right - w) / 2, (work.top + work.bottom - h) / 2) };
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

/// Creates the window and runs until it is closed.
pub fn run(o: Options, th: Theme, view: Box<dyn View>) -> Result<()> {
    let mut ui = Ui::new(th)?;
    ui.motion = animations();
    ui.fixed = o.corner;
    let mut near = POINT::default();
    let _ = unsafe { GetCursorPos(&mut near) };
    let monitor = unsafe { MonitorFromPoint(near, MONITOR_DEFAULTTOPRIMARY) };
    let (mut dx, mut dy) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
    let r = place(&o, dx as f32 / 96., monitor);
    let title = sys::wide(&o.title);
    let hwnd = unsafe {
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: sys::instance(), lpszClassName: o.class, hIcon: o.icon, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        WINDOW.set(Some(Window { ui, view, renderer: None, min: o.min, material: Material::Solid, themed: None }));
        let mut ex = WS_EX_NOREDIRECTIONBITMAP;
        if o.hidden {
            ex |= WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        }
        let style = if o.corner { WS_OVERLAPPEDWINDOW & !(WS_THICKFRAME | WS_MAXIMIZEBOX) } else { WS_OVERLAPPEDWINDOW };
        CreateWindowExW(ex, o.class, PCWSTR(title.as_ptr()), style, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(sys::instance()), None)?
    };
    with(|w| w.ui.waker = Waker(hwnd.0 as isize));
    with(|w| {
        w.resized(hwnd);
        w.dress(hwnd);
    });
    unsafe {
        // The frame is recalculated without Windows' title bar.
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        // Drawn before it is shown, so it never appears empty.
        with(|w| {
            w.resized(hwnd);
            w.paint(hwnd);
        });
        let _ = ShowWindow(hwnd, if o.hidden { SW_SHOWNOACTIVATE } else { SW_SHOW });
        if !o.hidden {
            let _ = SetForegroundWindow(hwnd);
        }
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    WINDOW.set(None);
    Ok(())
}

/// Whether Windows asks for no transparency: the switch in Personalization, or battery saver.
fn system_plain() -> bool {
    use windows::Win32::System::{Power::*, Registry::*};
    let (mut v, mut n) = (1u32, 4u32);
    let _ = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("EnableTransparency"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n)) };
    let mut power = SYSTEM_POWER_STATUS::default();
    v == 0 || unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.SystemStatusFlag == 1
}

/// Whether the user wants animations in Windows.
fn animations() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), Default::default()) };
    on.as_bool()
}

fn cloaked(hwnd: HWND) -> bool {
    let mut v = 0u32;
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut v as *mut _ as *mut _, 4) }.is_ok() && v != 0
}

/// Whether the user can see some of the window: it is not on another desktop, nor whole under another window.
fn on_screen(hwnd: HWND) -> bool {
    let mut me = RECT::default();
    if cloaked(hwnd) || unsafe { GetWindowRect(hwnd, &mut me) }.is_err() {
        return false;
    }
    // shortcut: several windows that cover it only between them all are not noticed, add up their areas if that matters.
    let mut above = hwnd;
    while let Ok(w) = unsafe { GetWindow(above, GW_HWNDPREV) } {
        above = w;
        let (mut r, ex) = (RECT::default(), unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) } as u32);
        let see_through = ex & (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP).0 != 0;
        if !see_through && unsafe { IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() && GetWindowRect(w, &mut r).is_ok() } && r.left <= me.left && r.top <= me.top && r.right >= me.right && r.bottom >= me.bottom && !cloaked(w) {
            return false;
        }
    }
    true
}

/// Lets another thread tell the view that it has news (`Notice::Signal`). By default there is nobody to tell.
#[derive(Clone, Copy, Default)]
pub struct Waker(isize);

impl Waker {
    pub fn wake(self) {
        if self.0 != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(self.0 as *mut _)), WM_WAKE, WPARAM(0), LPARAM(0)) };
        }
    }
}
