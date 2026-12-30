//! The real screen, clipboard and windows of a capture.
use super::*;
use crate::{pages::World, settings::Settings, toolbar::float, ui::{theme::Theme, window}};
use std::cell::{Cell, RefCell};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{Com::CoTaskMemFree, DataExchange::*, Memory::*, SystemInformation::GetLocalTime, Threading::*},
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

const WM_ACT: u32 = WM_APP + 20;

/// Where Windows keeps screenshots, or a folder of the test folder.
pub fn screenshots(world: &World) -> Option<PathBuf> {
    if let Some(dir) = &world.sandbox {
        return Some(dir.join("Screenshots"));
    }
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_CREATE, None).ok()?;
        let path = p.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(p.0 as *const _));
        path
    }
}

/// A bitmap of ours that can be drawn from.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u8,
}

impl Surface {
    fn new(w: i32, h: i32) -> Result<Self> {
        unsafe {
            let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(dc, bitmap.into());
            Ok(Self { dc, bitmap, bits: bits as *mut u8 })
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

struct Shot {
    pic: Pic,
    bright: Surface,
    dim: Surface,
    back: Surface,
    /// Of the virtual screen, in screen pixels. The rest counts from here.
    origin: (i32, i32),
    sel: Area,
    /// Where the drag began, and what was chosen before it.
    from: Option<((i32, i32), Area)>,
    bar: Option<HWND>,
    said: Rc<RefCell<Option<(String, bool)>>>,
    /// Where the bar should be, read by it.
    bar_for: Rc<Cell<Area>>,
    text_only: bool,
    /// The text is wanted: and then whether to search it.
    read: Option<bool>,
    done: bool,
}

thread_local!(static SHOT: RefCell<Option<Shot>> = const { RefCell::new(None) });

fn with<R>(f: impl FnOnce(&mut Shot) -> R) -> Option<R> {
    SHOT.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

fn hint() -> &'static str {
    tr(
        "Drag to choose. Arrows move, Shift + arrows resize, Enter accepts, Esc cancels.",
        "Arrastra para elegir. Flechas mueven, Mayús + flechas cambian el tamaño, Intro acepta, Esc cancela.",
    )
}

/// The monitor under a point of the virtual screen, in our coordinates, and its scale.
fn monitor(origin: (i32, i32), at: (i32, i32)) -> (Area, f32) {
    unsafe {
        let m = MonitorFromPoint(POINT { x: at.0 + origin.0, y: at.1 + origin.1 }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut mi);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let r = mi.rcMonitor;
        (Area { x: r.left - origin.0, y: r.top - origin.1, w: r.right - r.left, h: r.bottom - r.top }, dx as f32 / 96.)
    }
}

fn grab() -> Result<Shot> {
    unsafe {
        let origin = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let (bright, dim, back) = (Surface::new(w, h)?, Surface::new(w, h)?, Surface::new(w, h)?);
        let screen = GetDC(None);
        let got = BitBlt(bright.dc, 0, 0, w, h, Some(screen), origin.0, origin.1, SRCCOPY | CAPTUREBLT);
        ReleaseDC(None, screen);
        got?;
        let _ = GdiFlush();
        let len = w as usize * h as usize * 4;
        let mut px = std::slice::from_raw_parts(bright.bits, len).to_vec();
        // The screen leaves the fourth byte empty, which would make a transparent picture.
        px.chunks_mut(4).for_each(|p| p[3] = 255);
        let dark = std::slice::from_raw_parts_mut(dim.bits, len);
        dark.iter_mut().zip(&px).for_each(|(d, s)| *d = *s / 2);
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let sel = Area::middle(monitor(origin, (at.x - origin.0, at.y - origin.1)).0);
        Ok(Shot { pic: Pic { w: w as u32, h: h as u32, px }, bright, dim, back, origin, sel, from: None, bar: None, said: Default::default(), bar_for: Default::default(), text_only: false, read: None, done: false })
    }
}

fn frame(dc: HDC, a: Area, width: i32, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color));
        let (l, t, r, b) = (a.x - width, a.y - width, a.right() + width, a.bottom() + width);
        for r in [
            RECT { left: l, top: t, right: r, bottom: a.y },
            RECT { left: l, top: a.bottom(), right: r, bottom: b },
            RECT { left: l, top: a.y, right: a.x, bottom: a.bottom() },
            RECT { left: a.right(), top: a.y, right: r, bottom: a.bottom() },
        ] {
            FillRect(dc, &r, brush);
        }
        let _ = DeleteObject(brush.into());
    }
}

fn paint(s: &mut Shot, to: HDC, part: RECT) {
    unsafe {
        let back = s.back.dc;
        let (w, h) = (part.right - part.left, part.bottom - part.top);
        let saved = SaveDC(back);
        IntersectClipRect(back, part.left, part.top, part.right, part.bottom);
        let _ = BitBlt(back, part.left, part.top, w, h, Some(s.dim.dc), part.left, part.top, SRCCOPY);
        let a = s.sel;
        let _ = BitBlt(back, a.x, a.y, a.w, a.h, Some(s.bright.dc), a.x, a.y, SRCCOPY);
        let (screen, scale) = monitor(s.origin, (a.x + a.w / 2, a.y + a.h / 2));
        let line = (scale.round() as i32).max(1);
        frame(back, a, 2 * line, 0x00FF_FFFF);
        frame(back, Area { x: a.x - 2 * line, y: a.y - 2 * line, w: a.w + 4 * line, h: a.h + 4 * line }, line, 0);
        // What to do, on top of the screen being chosen from.
        let font = CreateFontW(-(14. * scale * text_scale()) as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        let old = SelectObject(back, font.into());
        let mut text: Vec<u16> = hint().encode_utf16().collect();
        let pad = (10. * scale) as i32;
        let mut r = RECT { right: screen.w - 4 * pad, ..Default::default() };
        DrawTextW(back, &mut text, &mut r, DT_CALCRECT | DT_WORDBREAK | DT_CENTER);
        let (tw, th) = (r.right - r.left, r.bottom - r.top);
        let (x, y) = (screen.x + (screen.w - tw) / 2, screen.y + 3 * pad);
        let box_ = RECT { left: x - pad, top: y - pad, right: x + tw + pad, bottom: y + th + pad };
        let brush = CreateSolidBrush(COLORREF(0x0020_2020));
        FillRect(back, &box_, brush);
        let _ = DeleteObject(brush.into());
        SetBkMode(back, TRANSPARENT);
        SetTextColor(back, COLORREF(0x00FF_FFFF));
        DrawTextW(back, &mut text, &mut RECT { left: x, top: y, right: x + tw, bottom: y + th }, DT_WORDBREAK | DT_CENTER);
        SelectObject(back, old);
        let _ = DeleteObject(font.into());
        let _ = RestoreDC(back, saved);
        let _ = BitBlt(to, part.left, part.top, w, h, Some(back), part.left, part.top, SRCCOPY);
    }
}

/// Paints again what two rectangles and their frames cover.
fn changed(hwnd: HWND, a: Area, b: Area) {
    const M: i32 = 12;
    let r = RECT { left: a.x.min(b.x) - M, top: a.y.min(b.y) - M, right: a.right().max(b.right()) + M, bottom: a.bottom().max(b.bottom()) + M };
    let _ = unsafe { InvalidateRect(Some(hwnd), Some(&r), false) };
}

fn drop_bar() {
    if let Some(bar) = with(|s| s.bar.take()).flatten() {
        let _ = unsafe { DestroyWindow(bar) };
    }
}

fn finish(overlay: HWND) {
    with(|s| s.done = true);
    let _ = unsafe { PostMessageW(Some(overlay), WM_NULL, WPARAM(0), LPARAM(0)) };
}

/// The rectangle is chosen.
fn accept(overlay: HWND, look: float::Look) {
    let Some((text_only, origin, said, bar_for)) = with(|s| {
        s.bar_for.set(s.sel);
        (s.text_only, s.origin, s.said.clone(), s.bar_for.clone())
    }) else {
        return;
    };
    if text_only {
        with(|s| s.read = Some(false));
        return finish(overlay);
    }
    drop_bar();
    *said.borrow_mut() = None;
    let owner = overlay.0 as isize;
    let send = move |act: Act| {
        let code = match act {
            Act::Copy => (0, 0),
            Act::Save => (1, 0),
            Act::Read => (2, 0),
            Act::Search => (3, 0),
            Act::Close => (4, 0),
            Act::Arrow(k, shift) => (5 + shift as usize, k.0 as isize),
        };
        let _ = unsafe { PostMessageW(Some(HWND(owner as _)), WM_ACT, WPARAM(code.0), LPARAM(code.1)) };
    };
    let view = Bar { send: Box::new(send), said, closing: None, focused: false };
    let place = Box::new(move |w: i32, h: i32| {
        let sel = bar_for.get();
        let (screen, scale) = monitor(origin, (sel.right() - 1, sel.bottom() - 1));
        let (x, y) = sel.beside((w, h), (8. * scale) as i32, screen);
        (x + origin.0, y + origin.1)
    });
    match float::show(Box::new(view), place, float::Options { owner: Some(overlay), activate: true, drag: false, look }) {
        Ok(bar) => drop(with(|s| s.bar = Some(bar))),
        Err(e) => sys::log_err::<(), _>("show the bar of the capture", Err(e)),
    }
}

/// Puts the picture on the clipboard in the two forms programs ask for.
fn copy_picture(owner: HWND, pic: &Pic) -> Result<()> {
    const CF_DIB: u32 = 8;
    let png = pic.png();
    unsafe {
        let mut open = OpenClipboard(Some(owner));
        // Another program may have it open for a moment.
        for _ in 0..10 {
            if open.is_ok() {
                break;
            }
            Sleep(20);
            open = OpenClipboard(Some(owner));
        }
        open?;
        let put = |format: u32, data: &[u8]| -> Result<()> {
            let mem = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
            let p = GlobalLock(mem) as *mut u8;
            if p.is_null() {
                let _ = GlobalFree(Some(mem));
                return Err(Error::from_thread());
            }
            p.copy_from_nonoverlapping(data.as_ptr(), data.len());
            let _ = GlobalUnlock(mem);
            SetClipboardData(format, Some(HANDLE(mem.0))).map(drop).inspect_err(|_| drop(GlobalFree(Some(mem))))
        };
        let done = EmptyClipboard().and_then(|()| put(CF_DIB, &pic.dib()));
        if let Ok(png) = &png {
            sys::log_err("copy as PNG", put(RegisterClipboardFormatW(w!("PNG")), png));
        }
        let _ = CloseClipboard();
        done
    }
}

fn save(world_dir: Option<PathBuf>, pic: &Pic) -> std::result::Result<String, String> {
    let dir = world_dir.ok_or_else(|| tr("There is no folder for screenshots.", "No hay carpeta de capturas.").to_string())?;
    let t = unsafe { GetLocalTime() };
    let stem = format!("{} {}-{:02}-{:02} {:02}{:02}{:02}", tr("Screenshot", "Captura"), t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    let png = pic.png().map_err(|e| e.message())?;
    let path = save_new(&dir, &stem, &png).map_err(|e| e.to_string())?;
    Ok(format!("{} {}", tr("Saved as", "Guardada como"), path.file_name().unwrap_or_default().to_string_lossy()))
}

fn act(overlay: HWND, code: usize, key: isize, folder: &Option<PathBuf>) {
    match code {
        0 | 1 => {
            let Some((pic, said)) = with(|s| (s.pic.crop(s.sel), s.said.clone())) else { return };
            if code == 0 {
                match copy_picture(overlay, &pic) {
                    Ok(()) => return finish(overlay),
                    Err(e) => *said.borrow_mut() = Some((format!("{} {}", tr("Could not copy:", "No se pudo copiar:"), e.message()), false)),
                }
            } else {
                *said.borrow_mut() = Some(match save(folder.clone(), &pic) {
                    Ok(text) => (text, true),
                    Err(e) => (format!("{} {e}", tr("Could not save:", "No se pudo guardar:")), false),
                });
            }
            if let Some(bar) = with(|s| s.bar).flatten() {
                let _ = unsafe { InvalidateRect(Some(bar), None, false) };
            }
        }
        2 | 3 => {
            with(|s| s.read = Some(code == 3));
            finish(overlay);
        }
        4 => finish(overlay),
        _ => {
            let vk = VIRTUAL_KEY(key as u16);
            let Some((old, new)) = with(|s| {
                let old = s.sel;
                s.sel = old.nudge(vk, code == 6, 10, Area { x: 0, y: 0, w: s.pic.w as i32, h: s.pic.h as i32 });
                s.bar_for.set(s.sel);
                (old, s.sel)
            }) else {
                return;
            };
            changed(overlay, old, new);
            if let Some(bar) = with(|s| s.bar).flatten() {
                let _ = unsafe { InvalidateRect(Some(bar), None, false) };
            }
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = || (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let bounds = |s: &Shot| Area { x: 0, y: 0, w: s.pic.w as i32, h: s.pic.h as i32 };
    // What needs the settings is left to the loop.
    let post = |code: usize| drop(unsafe { PostMessageW(Some(hwnd), WM_ACT, WPARAM(code), LPARAM(0)) });
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        // It covers screens of several scales, and stays as it is.
        WM_DPICHANGED => {}
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            with(|s| paint(s, dc, ps.rcPaint));
            let _ = EndPaint(hwnd, &ps);
        },
        WM_LBUTTONDOWN => {
            drop_bar();
            unsafe { SetCapture(hwnd) };
            with(|s| s.from = Some((at(), s.sel)));
        }
        WM_MOUSEMOVE => {
            if let Some((old, new)) = with(|s| {
                let (from, _) = s.from?;
                let old = s.sel;
                s.sel = Area::between(from, at(), bounds(s));
                Some((old, s.sel))
            })
            .flatten()
            {
                changed(hwnd, old, new);
            }
        }
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            if let Some((old, new, chosen)) = with(|s| {
                let (_, before) = s.from.take()?;
                let old = s.sel;
                // A click without a drag chooses nothing.
                let chosen = old.w >= 4 && old.h >= 4;
                if !chosen {
                    s.sel = before;
                }
                Some((old, s.sel, chosen))
            })
            .flatten()
            {
                changed(hwnd, old, new);
                if chosen {
                    post(100);
                }
            }
        }
        WM_RBUTTONUP => finish(hwnd),
        WM_KEYDOWN => {
            let vk = VIRTUAL_KEY(wp.0 as u16);
            let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
            match vk {
                VK_ESCAPE => finish(hwnd),
                VK_RETURN => post(100),
                VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                    if let Some((old, new)) = with(|s| {
                        let old = s.sel;
                        s.sel = old.nudge(vk, down(VK_SHIFT), if down(VK_CONTROL) { 1 } else { 10 }, bounds(s));
                        s.bar_for.set(s.sel);
                        (old, s.sel)
                    }) {
                        changed(hwnd, old, new);
                        if let Some(bar) = with(|s| s.bar).flatten() {
                            let _ = unsafe { InvalidateRect(Some(bar), None, false) };
                        }
                    }
                }
                _ => {}
            }
        }
        WM_CLOSE => finish(hwnd),
        WM_SETCURSOR => unsafe {
            SetCursor(LoadCursorW(None, IDC_CROSS).ok());
            return LRESULT(1);
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Shows the frozen screen until something is chosen or it is cancelled.
fn choose(text_only: bool, folder: Option<PathBuf>, look: float::Look) -> Result<Option<(Pic, bool)>> {
    let mut shot = grab()?;
    shot.text_only = text_only;
    let (origin, w, h) = (shot.origin, shot.pic.w as i32, shot.pic.h as i32);
    SHOT.set(Some(shot));
    let title = sys::wide(hint());
    let overlay = unsafe {
        let class = w!("RustyManager.Overlay");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: sys::instance(), lpszClassName: class, ..Default::default() };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, class, PCWSTR(title.as_ptr()), WS_POPUP, origin.0, origin.1, w, h, None, None, Some(sys::instance()), None)?
    };
    unsafe {
        let _ = ShowWindow(overlay, SW_SHOW);
        let _ = SetForegroundWindow(overlay);
        let mut msg = MSG::default();
        while with(|s| !s.done) == Some(true) && GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_ACT && msg.hwnd == overlay {
                if msg.wParam.0 == 100 {
                    accept(overlay, look);
                } else {
                    act(overlay, msg.wParam.0, msg.lParam.0, &folder);
                }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        drop_bar();
        let _ = DestroyWindow(overlay);
    }
    Ok(SHOT.take().and_then(|s| Some((s.pic.crop(s.sel), s.read?))))
}

fn show_text(pic: Pic, search: bool, settings: &Settings) -> Result<()> {
    let view = Panelled { reading: Reading::Waiting(pic), text: String::new(), search, theme: settings.theme, material: settings.material, open: crate::pages::open };
    let dpi = unsafe { GetDpiForSystem() } as i32;
    let title = tr("RustyManager: text", "RustyManager: texto");
    let options = window::Options { class: w!("RustyManager.Text"), title: title.into(), size: (560., 440.), min: (420., 340.), icon: crate::app::icon(32 * dpi / 96).unwrap_or_default(), corner: false, hidden: false };
    window::run(options, Theme::load(settings.theme), Box::new(view))
}

/// `text`: straight to reading the text of the part chosen.
pub fn run(world: World, text: bool) -> Result<()> {
    let name = sys::wide(if world.sandbox.is_some() { "Local\\RustyManager.Capture.Sandbox" } else { "Local\\RustyManager.Capture" });
    let one = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(());
    }
    let settings = Settings::load(&world.dir);
    lang::set(settings.lang);
    // The window that asked for this needs a moment to be gone from the screen.
    unsafe { Sleep(350) };
    let chosen = choose(text, screenshots(&world), float::Look { theme: settings.theme })?;
    // Another capture can start while the text is on screen.
    let _ = unsafe { CloseHandle(one) };
    match chosen {
        Some((pic, search)) => show_text(pic, search, &settings),
        None => Ok(()),
    }
}
