//! How the program starts: the window, or the small helper that Windows runs as administrator.
use crate::{startup::Source, sys};
use std::io;
use windows::{
    Win32::{
        Foundation::*,
        System::Threading::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

/// Asks for one change in the startup apps of the whole computer, and ends.
const SET: &str = "--set-startup";

/// Runs this program as administrator for one change, and waits for it. Windows asks the user first.
pub fn set_as_administrator(source: Source, id: &str, on: bool) -> io::Result<()> {
    let id = sys::quoted(id).ok_or(io::ErrorKind::InvalidInput)?;
    let exe = sys::wide(&std::env::current_exe()?.to_string_lossy());
    let args = sys::wide(&format!("{SET} {} {} {id}", source.word(), if on { "on" } else { "off" }));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let mut code = 1;
    unsafe {
        // Refusing is not an error to explain: it is the user's answer.
        ShellExecuteExW(&mut info).map_err(|_| io::ErrorKind::PermissionDenied)?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let got = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        got?;
    }
    match code {
        0 => Ok(()),
        2 => Err(io::ErrorKind::NotFound.into()),
        3 => Err(io::ErrorKind::PermissionDenied.into()),
        n => Err(io::Error::other(format!("code {n}"))),
    }
}

/// What the helper was asked, if it is something it does.
fn request(args: &[String]) -> Option<(Source, bool, &str)> {
    let [flag, source, on, id] = args else { return None };
    let source = Source::from_word(source).filter(|s| s.needs_admin() && flag == SET)?;
    let on = match on.as_str() {
        "on" => true,
        "off" => false,
        _ => return None,
    };
    Some((source, on, id))
}

// Tests cannot reach the real places, so they do not have this part.
#[cfg(not(test))]
mod real {
    use super::*;
    use crate::{
        clean::Places,
        pages::{App, World},
        startup::{self, Hive, Roots},
        ui::{gfx::Image, theme::{Mode, Theme}, window},
    };
    use std::path::{Path, PathBuf};
    use windows::Win32::{System::{Com::*, Registry::*}, UI::HiDpi::*};

    /// A folder that stands for the PC: its files, its startup folders and its registry are all inside.
    fn sandbox(dir: &Path) -> io::Result<World> {
        let make = |name: &str| std::fs::create_dir_all(dir.join(name)).map(|_| dir.join(name));
        std::fs::create_dir_all(dir)?;
        let dir = &std::path::absolute(dir)?;
        let file = sys::wide(&dir.join("registry.dat").to_string_lossy());
        let mut key = HKEY::default();
        unsafe { RegLoadAppKeyW(PCWSTR(file.as_ptr()), &mut key, KEY_ALL_ACCESS.0, 0, None) }.ok()?;
        let hive = |under: &str| Hive { key, under: under.into() };
        Ok(World {
            dir: make("settings")?,
            places: Places { local: make("local")?, bin: None, running: crate::procs::running },
            roots: Some(Roots { user: hive("User"), machine: hive("Machine"), user_folder: make("startup")?, machine_folder: make("startup-everyone")? }),
            sandbox: Some(dir.clone()),
        })
    }

    fn message(text: &str) {
        let text = sys::wide(text);
        unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), w!("RustyManager"), MB_ICONINFORMATION) };
    }

    /// The window of another copy, if there is one, comes to the front.
    fn already(class: PCWSTR) -> bool {
        let Ok(other) = (unsafe { FindWindowW(class, None) }) else { return false };
        unsafe {
            if IsIconic(other).as_bool() {
                let _ = ShowWindow(other, SW_RESTORE);
            }
            let _ = SetForegroundWindow(other);
        }
        true
    }

    fn icon(size: i32) -> Option<HICON> {
        unsafe { LoadImageW(Some(sys::instance()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_DEFAULTCOLOR) }.ok().map(|h| HICON(h.0))
    }

    fn show(world: World, class: PCWSTR) -> Result<()> {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        let dpi = unsafe { GetDpiForSystem() } as i32;
        let logo = icon(20 * dpi / 96).and_then(|i| {
            let pixels = sys::icon_pixels(i);
            let _ = unsafe { DestroyIcon(i) };
            pixels
        });
        let logo = logo.map(|(size, pixels)| Image { size, pixels: std::rc::Rc::new(pixels) });
        let options = window::Options { class, title: "RustyManager".into(), size: (1060., 740.), min: (480., 420.), icon: icon(32 * dpi / 96).unwrap_or_default(), hidden: false };
        window::run(options, Theme::load(Mode::System), Box::new(App::new(world, logo)))
    }

    pub fn run() -> i32 {
        let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        if args.first().is_some_and(|a| a == SET) {
            let (Some((source, on, id)), Some(roots)) = (request(&args), Roots::real()) else { return 1 };
            return match startup::set(&roots, source, id, on).map_err(|e| e.kind()) {
                Ok(()) => 0,
                Err(io::ErrorKind::NotFound) => 2,
                Err(io::ErrorKind::PermissionDenied) => 3,
                Err(_) => 1,
            };
        }
        let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(PathBuf::from);
        let (world, class) = match after("--sandbox") {
            Some(dir) => (sandbox(&dir), w!("RustyManager.Sandbox")),
            None if already(w!("RustyManager.Window")) => return 0,
            None => {
                let places = Places::real().ok_or(io::Error::other("no Local AppData"));
                (places.map(|places| World { dir: after("--settings-dir").unwrap_or_else(|| places.local.join("RustyManager")), places, roots: Roots::real(), sandbox: None }), w!("RustyManager.Window"))
            }
        };
        let done = world.map_err(|e| e.to_string()).and_then(|world| {
            sys::log_to(world.dir.join("errors.log"));
            show(world, class).map_err(|e| e.to_string())
        });
        match done {
            Ok(()) => 0,
            Err(e) => {
                message(&format!("RustyManager: {e}"));
                1
            }
        }
    }
}
#[cfg(not(test))]
pub use real::run;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_only_does_what_needs_it() {
        let ask = |line: &str| request(&line.split('|').map(String::from).collect::<Vec<_>>()).map(|(s, on, id)| (s, on, id.to_string()));
        assert_eq!(ask("--set-startup|machine-run|off|Some App"), Some((Source::MachineRun, false, "Some App".into())));
        assert_eq!(ask("--set-startup|machine-folder|on|a.lnk"), Some((Source::MachineFolder, true, "a.lnk".into())));
        for line in ["--set-startup|user-run|off|x", "--set-startup|machine-run|maybe|x", "--set-startup|machine-run|off", "--other|machine-run|off|x", "--set-startup|package|off|x"] {
            assert_eq!(ask(line), None, "{line}");
        }
    }
}
