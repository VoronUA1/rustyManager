//! A small window without a frame around a `Panel`, over everything else. Several can live on one thread.
use super::Panel;
use crate::{capture::Area, sys, ui::{Ev, Ui, access, gfx::Renderer, theme::{Mode, Theme}, window::{WM_ACTIONS, Waker}}};
use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::SystemInformation::GetTickCount64,
        UI::{Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};

const T_PAINT: usize = 1;

#[derive(Clone, Copy)]
pub struct Look {
    pub theme: Mode,
}

pub struct Options {
    pub owner: Option<HWND>,
    /// Takes the keyboard. Without it, the program the user is in keeps it.
    pub activate: bool,
    pub drag: bool,
    pub look: Look,
}

struct Float {
    ui: Ui,
    view: Box<dyn Panel>,
    renderer: Option<Renderer>,
    /// Top left corner, for a size in pixels.
    at: Box<dyn Fn(i32, i32) -> (i32, i32)>,
    activate: bool,
    drag: bool,
    over: bool,
    dragging: bool,
}

fn state(hwnd: HWND) -> Option<&'static RefCell<Float>> {
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<Float>).as_ref() }
}

/// Nothing while the window is busy, as in messages sent by our own calls.
fn with<R>(hwnd: HWND, f: impl FnOnce(&mut Float) -> R) -> Option<R> {
    state(hwnd)?.try_borrow_mut().ok().map(|mut s| f(&mut s))
}

fn scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.
}

fn repaint(hwnd: HWND) {
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

impl Float {
    fn paint(&mut self, hwnd: HWND) {
        let k = scale(hwnd);
        (self.ui.scale, self.ui.now) = (k, unsafe { GetTickCount64() } as f64);
        let size = self.view.size(&mut self.ui);
        let (w, h) = ((size.0 * k).round() as i32, (size.1 * k).round() as i32);
        if !self.dragging {
            let (x, y) = (self.at)(w, h);
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(hwnd, &mut r) };
            if (r.left, r.top, r.right - r.left, r.bottom - r.top) != (x, y, w, h) {
                let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE) };
                // On a screen of another scale, it is measured again.
                if scale(hwnd) != k {
                    repaint(hwnd);
                }
            }
        }
        self.ui.size = size;
        self.ui.pass(&mut *self.view);
        let back = self.ui.th.flyout.solid();
        for _ in 0..2 {
            if self.renderer.is_none() {
                match Renderer::for_window(hwnd, (w as u32, h as u32)) {
                    Ok(r) => self.renderer = Some(r),
                    Err(e) => return sys::log_err::<(), _>("create the graphics device", Err(e)),
                }
            }
            let r = self.renderer.as_mut().unwrap();
            match r.resize((w as u32, h as u32)).and_then(|_| r.draw(self.ui.layers(), back, k)) {
                Ok(()) => break,
                Err(e) => {
                    sys::log_err::<(), _>("draw", Err(e));
                    self.renderer = None;
                }
            }
        }
        match self.ui.next_paint() {
            Some(t) if t <= self.ui.now => repaint(hwnd),
            Some(t) => drop(unsafe { SetTimer(Some(hwnd), T_PAINT, (t - self.ui.now).max(10.) as u32, None) }),
            None => drop(unsafe { KillTimer(Some(hwnd), T_PAINT) }),
        }
        access::update(hwnd, &self.ui);
    }

    fn pointer(&mut self, over: bool) -> bool {
        if self.over == over {
            return false;
        }
        self.over = over;
        self.view.hover(unsafe { GetTickCount64() } as f64, over);
        true
    }
}

fn input(hwnd: HWND, f: impl FnOnce(&mut Ui, &mut dyn Panel)) {
    with(hwnd, |s| {
        s.ui.now = unsafe { GetTickCount64() } as f64;
        f(&mut s.ui, &mut *s.view);
    });
    repaint(hwnd);
}

fn track(hwnd: HWND, flags: TRACKMOUSEEVENT_FLAGS) {
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | flags, hwndTrack: hwnd, dwHoverTime: 0 };
    let _ = unsafe { TrackMouseEvent(&mut t) };
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let default = || unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    let point = || POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
    let client = || {
        let (p, k) = (point(), scale(hwnd));
        (p.x as f32 / k, p.y as f32 / k)
    };
    match msg {
        WM_PAINT => {
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            with(hwnd, |s| s.paint(hwnd));
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_TIMER => {
            let _ = unsafe { KillTimer(Some(hwnd), T_PAINT) };
            repaint(hwnd);
        }
        WM_DPICHANGED => repaint(hwnd),
        WM_MOUSEACTIVATE if with(hwnd, |s| s.activate) == Some(false) => return LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => {
            let mut p = point();
            let _ = unsafe { ScreenToClient(hwnd, &mut p) };
            let k = scale(hwnd);
            let free = with(hwnd, |s| s.drag && s.ui.node_at((p.x as f32 / k, p.y as f32 / k)).is_none());
            return if free == Some(true) { LRESULT(HTCAPTION as isize) } else { default() };
        }
        WM_MOUSEMOVE => {
            track(hwnd, Default::default());
            let changed = with(hwnd, |s| {
                s.ui.now = unsafe { GetTickCount64() } as f64;
                let came = s.pointer(true);
                s.ui.mouse_move(&mut *s.view, client()) | came
            });
            if changed == Some(true) {
                repaint(hwnd);
            }
        }
        WM_NCMOUSEMOVE => {
            track(hwnd, TME_NONCLIENT);
            let changed = with(hwnd, |s| {
                s.ui.mouse_leave();
                s.pointer(true)
            });
            if changed == Some(true) {
                repaint(hwnd);
            }
            return default();
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            let (mut p, mut r) = (POINT::default(), RECT::default());
            let _ = unsafe { GetCursorPos(&mut p).and_then(|()| GetWindowRect(hwnd, &mut r)) };
            let still = unsafe { PtInRect(&r, p) }.as_bool();
            with(hwnd, |s| {
                s.ui.mouse_leave();
                if !still {
                    s.pointer(false);
                }
            });
            repaint(hwnd);
        }
        WM_ENTERSIZEMOVE => drop(with(hwnd, |s| s.dragging = true)),
        WM_EXITSIZEMOVE => {
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(hwnd, &mut r) };
            with(hwnd, |s| {
                s.dragging = false;
                s.view.moved(Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top });
            });
            repaint(hwnd);
        }
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            input(hwnd, |ui, v| ui.mouse_down(v, client(), false));
        }
        WM_LBUTTONUP => {
            input(hwnd, |ui, v| ui.mouse_up(v, client()));
            let _ = unsafe { ReleaseCapture() };
        }
        WM_CAPTURECHANGED => drop(with(hwnd, |s| s.ui.mouse_cancel())),
        WM_KEYDOWN => input(hwnd, |ui, v| {
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
            if !ui.key(v, wp.0 as u16, crate::ui::Mods { ctrl, shift, alt: false }) {
                v.key(wp.0 as u16, shift);
            }
        }),
        WM_ACTIONS => {
            for ev in access::take_actions() {
                match ev {
                    Ev::Click(id) => input(hwnd, |ui, v| ui.click(v, id)),
                    Ev::Press { id, .. } => input(hwnd, |ui, v| ui.focus_to(v, id, true)),
                    ev => input(hwnd, |ui, v| ui.set_value(v, ev)),
                }
            }
        }
        WM_GETOBJECT => {
            // shortcut: assistive programs follow one of our windows at a time, the last painted; keep a picture of each if two ever have to be used at once.
            let answer = state(hwnd).and_then(|s| access::answer(hwnd, wp, lp, s.try_borrow().ok().as_ref().map(|s| &s.ui)));
            return answer.unwrap_or_else(default);
        }
        WM_NCDESTROY => {
            let p = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) } as *mut RefCell<Float>;
            if !p.is_null() {
                drop(unsafe { Box::from_raw(p) });
            }
            return default();
        }
        _ => return default(),
    }
    LRESULT(0)
}

/// Creates and shows it. It must not be destroyed from inside its own view.
pub fn show(view: Box<dyn Panel>, at: Box<dyn Fn(i32, i32) -> (i32, i32)>, o: Options) -> Result<HWND> {
    let mut ui = Ui::new(Theme::load(o.look.theme))?;
    ui.mode = o.look.theme;
    let class = w!("RustyManager.Float");
    let hwnd = unsafe {
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: sys::instance(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        // Registered the first time; later calls fail and that is fine.
        RegisterClassW(&wc);
        let mut ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        if !o.activate {
            ex |= WS_EX_NOACTIVATE;
        }
        // On the right screen from the start, so it is measured with its scale.
        let (x, y) = at(1, 1);
        CreateWindowExW(ex, class, w!("RustyManager"), WS_POPUP, x, y, 1, 1, o.owner, None, Some(sys::instance()), None)?
    };
    ui.waker = Waker::default();
    let float = Box::new(RefCell::new(Float { ui, view, renderer: None, at, activate: o.activate, drag: o.drag, over: false, dragging: false }));
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(float) as isize);
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, size_of_val(&round) as u32);
        // Ours are never part of a picture of the screen.
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        with(hwnd, |s| s.paint(hwnd));
        let _ = ShowWindow(hwnd, if o.activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
        if o.activate {
            let _ = SetForegroundWindow(hwnd);
        }
    }
    Ok(hwnd)
}
