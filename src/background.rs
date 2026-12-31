//! What works while no window is open, only if the user asked for it: closing pop-ups, counting how long apps are
//! used, and telling about downloaded documents and leftovers. All of it sleeps until Windows says something happened.
mod documents;
mod leftovers;
pub mod popups;
mod use_time;

pub use popups::closed_last_month;
pub use use_time::{Used, usage};

use crate::{lang::tr, pages::World, settings::{Flag, Settings}, sys};
use std::{path::{Path, PathBuf}, thread::JoinHandle, time::Duration};
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::{SystemInformation::GetLocalTime, Threading::{CreateEventW, SetEvent}, Time::SystemTimeToFileTime},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL}},
    },
    core::{Owned, PCWSTR, w},
};

/// Something to tell the user.
#[derive(Clone, PartialEq, Debug)]
pub enum News {
    /// A document finished downloading.
    Document(PathBuf),
    /// An app was uninstalled and left things behind.
    Leftovers(String),
    /// There is a newer version of this program.
    Update(String),
}

impl News {
    /// Title and text of the notification.
    pub fn words(&self) -> (String, String) {
        match self {
            Self::Document(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                (tr("A document has been downloaded", "Se ha descargado un documento").into(), format!("{name}\n{}", tr("Click to open it.", "Haz clic para abrirlo.")))
            }
            Self::Leftovers(app) => (
                tr("An uninstalled app left files behind", "Una app desinstalada dejó archivos").into(),
                format!("{app}\n{}", tr("Click to open Uninstall apps.", "Haz clic para abrir Desinstalar apps.")),
            ),
            Self::Update(version) => (
                format!("RustyManager {version}"),
                tr("There is a new version. Click to see it.", "Hay una versión nueva. Haz clic para verla.").into(),
            ),
        }
    }

    /// What clicking the notification does.
    pub fn open(&self, world: &World) {
        // The window this opens must be able to come to the front.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        match self {
            Self::Document(path) => {
                let path = sys::wide(&path.to_string_lossy());
                unsafe { ShellExecuteW(None, w!("open"), PCWSTR(path.as_ptr()), None, None, SW_SHOWNORMAL) };
            }
            Self::Leftovers(_) => drop(world.launch(&["--panel", "uninstall"])),
            Self::Update(_) => drop(world.launch(&["--panel", "settings"])),
        }
    }
}

/// Lives on the thread of the tray icon, which has a message loop. Dropping it stops everything.
#[derive(Default)]
pub struct Watch {
    _documents: Option<Worker>,
    _leftovers: Option<Worker>,
    // Hooks of this thread, so they are only real outside tests.
    #[cfg(not(test))]
    _popups: Option<popups::Hook>,
    #[cfg(not(test))]
    _usage: Option<use_time::Hook>,
}

impl Watch {
    /// Starts what `settings` says. `tell` may be called from any thread.
    pub fn start(world: &World, settings: &Settings, tell: impl Fn(News) + Send + Clone + 'static) -> Self {
        let mut watch = Self::default();
        if settings.on(Flag::RemindDocuments)
            && let Some(files) = &world.files
        {
            watch._documents = documents::watch(&files.downloads, Duration::from_millis(1500), tell.clone());
        }
        if settings.on(Flag::RemindLeftovers)
            && let Some(roots) = &world.roots
        {
            watch._leftovers = leftovers::watch(roots, Duration::from_secs(10), tell);
        }
        #[cfg(not(test))]
        {
            watch._popups = settings.on(Flag::BlockPopups).then(|| popups::Hook::new(&world.dir, world.sandbox.as_deref())).flatten();
            watch._usage = settings.on(Flag::Usage).then(|| use_time::Hook::new(&world.dir)).flatten();
        }
        watch
    }
}

/// A thread that waits for Windows until it is told to stop, which dropping it does.
struct Worker {
    stop: Owned<HANDLE>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// `run` gets the event that says stop, and must wait on it along with its own.
    fn start(run: impl FnOnce(HANDLE) + Send + 'static) -> Option<Self> {
        let stop = event()?;
        let raw = stop.0 as usize;
        Some(Self { stop, thread: Some(std::thread::spawn(move || run(HANDLE(raw as _)))) })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Without the signal, waiting for the thread would hang.
        if unsafe { SetEvent(*self.stop) }.is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

/// An event that goes back to unset when a wait sees it.
fn event() -> Option<Owned<HANDLE>> {
    unsafe { CreateEventW(None, false, false, None).ok().map(|h| Owned::new(h)) }
}

/// The local date, counted in days.
pub(crate) fn today() -> u32 {
    let mut time = Default::default();
    let _ = unsafe { SystemTimeToFileTime(&GetLocalTime(), &mut time) };
    (((time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64) / 864_000_000_000) as u32
}

/// Written apart and then renamed, as two processes may read and write the same file.
fn save_json(path: &Path, value: &serde_json::Value) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let new = path.with_extension(format!("{}.new", std::process::id()));
    std::fs::write(&new, value.to_string())?;
    std::fs::rename(&new, path)
}

/// `None` if there is no file yet. A damaged one is set aside; one that cannot be read is an error, so it is not lost.
fn load_json(path: &Path) -> std::io::Result<Option<serde_json::Value>> {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice(&data) {
        Ok(value) => Ok(Some(value)),
        Err(_) => {
            std::fs::rename(path, path.with_extension("json.bad"))?;
            Ok(None)
        }
    }
}
