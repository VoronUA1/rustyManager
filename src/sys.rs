//! Small pieces of Windows used in several places.
use std::{fmt::Display, io::Write, path::PathBuf, sync::OnceLock};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
        UI::WindowsAndMessaging::*,
    },
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Up to the first zero.
pub fn from_wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None) }.unwrap_or_default().into()
}

static LOG: OnceLock<PathBuf> = OnceLock::new();

/// Errors go to this file from now on.
pub fn log_to(path: PathBuf) {
    // shortcut: starts over past 256 KB, keep the previous one if errors ever need a history.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 << 10) {
        let _ = std::fs::remove_file(&path);
    }
    let _ = LOG.set(path);
}

pub fn log_err<T, E: Display>(what: &str, r: std::result::Result<T, E>) {
    if let (Err(e), Some(path)) = (r, LOG.get())
        && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path)
    {
        let _ = writeln!(f, "{what}: {e}");
    }
}

/// Waits for a process to end, if it is still there.
pub fn wait_for(pid: u32, ms: u32) {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    if let Ok(process) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        let process = unsafe { windows::core::Owned::new(process) };
        unsafe { WaitForSingleObject(*process, ms) };
    }
}

pub fn set_clipboard(text: &str) {
    const CF_UNICODETEXT: u32 = 13;
    let data = wide(text);
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2) {
            let p = GlobalLock(mem) as *mut u16;
            if !p.is_null() {
                p.copy_from_nonoverlapping(data.as_ptr(), data.len());
                let _ = GlobalUnlock(mem);
                let _ = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(mem.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

/// One argument of a command line. None if it has a quote, which no name we pass needs.
pub fn quoted(arg: &str) -> Option<String> {
    // A backslash before the closing quote has to be doubled.
    let extra = arg.len() - arg.trim_end_matches('\\').len();
    (!arg.contains('"')).then(|| format!("\"{arg}{}\"", "\\".repeat(extra)))
}

/// The pixels of an icon, premultiplied ARGB, and its size. The icon is still the caller's.
pub fn icon_pixels(icon: HICON) -> Option<((u32, u32), Vec<u32>)> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let mut bmp = BITMAP::default();
        let got = GetObjectW(info.hbmColor.into(), size_of::<BITMAP>() as i32, Some(&mut bmp as *mut _ as *mut _));
        let (w, h) = (bmp.bmWidth, bmp.bmHeight);
        let mut out = None;
        if got != 0 && (1..=256).contains(&w) && (1..=256).contains(&h) {
            let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
            let read = |b: HBITMAP| {
                let mut px = vec![0u32; (w * h) as usize];
                let dc = GetDC(None);
                let lines = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS);
                ReleaseDC(None, dc);
                (lines == h).then_some(px)
            };
            if let (Some(mut px), Some(mask)) = (read(info.hbmColor), read(info.hbmMask)) {
                // Old icons have no transparency of their own, only the mask.
                let plain = px.iter().all(|p| p >> 24 == 0);
                for (p, m) in px.iter_mut().zip(mask) {
                    let a = if plain { if m & 0xFFFFFF == 0 { 255 } else { 0 } } else { *p >> 24 };
                    let f = |shift: u32| ((*p >> shift & 0xFF) * a / 255) << shift;
                    *p = a << 24 | f(16) | f(8) | f(0);
                }
                out = Some(((w as u32, h as u32), px));
            }
        }
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        out
    }
}

/// An empty folder of its own for a test, inside the temporary one.
#[cfg(test)]
pub fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rustymanager-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // The temporary folder may come in its short form, `RUNNER~1`.
    dir.canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\").into()
}
