//! What the window shows. Each page keeps its own state; what is slow runs in a `Job`.
mod cards;
mod cleanup;
mod home;
mod options;
mod processes;
mod startups;
#[cfg(test)]
mod tests;

use crate::{
    clean::Places,
    lang::{self, count, size, tr},
    settings::Settings,
    startup::Roots,
    sys,
    ui::{gfx::*, theme::{Mode, Theme}, widgets::*, *},
};
use cards::{Card, Col};
use std::{collections::HashMap, path::{Path, PathBuf}, sync::mpsc::{Receiver, channel}};

/// The PC the window works on: the real one, or a folder that stands for it.
pub struct World {
    /// Where the settings are.
    pub dir: PathBuf,
    pub places: Places,
    pub roots: Option<Roots>,
    /// The folder, if it is not the real one. Then only programs inside it can be closed.
    pub sandbox: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Cleanup,
    Processes,
    Startup,
    /// The list of parts, or one of them.
    Settings(Option<options::Part>),
}

/// Work on another thread. The window is woken when it ends.
struct Job<T>(Receiver<T>);

impl<T: Send + 'static> Job<T> {
    fn start(ui: &Ui, f: impl FnOnce() -> T + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let waker = ui.waker;
        std::thread::spawn(move || {
            let _ = tx.send(f());
            waker.wake();
        });
        Self(rx)
    }
    fn take(&self) -> Option<T> {
        self.0.try_recv().ok()
    }
}

pub struct App {
    world: World,
    settings: Settings,
    page: Page,
    /// Reads the PC as time passes. Not in tests, which bring their own data.
    live: bool,
    logo: Option<Image>,
    /// Why the settings could not be saved.
    error: Option<String>,
    home: home::State,
    cleanup: cleanup::State,
    processes: processes::State,
    startup: startups::State,
}

/// Width of the navigation, and of the window from which it shows names and not only icons.
const PANE: f32 = 220.;
const RAIL: f32 = 56.;
const WIDE: f32 = 820.;

impl App {
    pub fn new(world: World, logo: Option<Image>) -> Self {
        let settings = Settings::load(&world.dir);
        lang::set(settings.lang);
        Self { world, settings, page: Page::Home, live: true, logo, error: None, home: Default::default(), cleanup: Default::default(), processes: Default::default(), startup: Default::default() }
    }

    fn go(&mut self, ui: &mut Ui, page: Page) {
        if page == self.page {
            return;
        }
        self.page = page;
        self.processes.leave();
        self.startup = Default::default();
        ui.scroll_to(id_of(1, "page"), 0.);
    }

    fn change(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings);
        lang::set(self.settings.lang);
        self.error = self.settings.save(&self.world.dir).err().map(|e| e.to_string());
    }

    fn navigation(&mut self, ui: &mut Ui, area: Rect) {
        let step = (BODY.line() + 20.).max(40.);
        let (x, w) = (area.x + 6., area.w - 12.);
        let mut go = None;
        let mut item = |ui: &mut Ui, y: f32, glyph: char, label: &str, page: Page, current: bool| {
            if ui.nav(id_of(1, ("nav", glyph)), rect(x, y, w, step - 4.), glyph, label, current, id_of(1, "nav")) {
                go = Some(page);
            }
        };
        let pages = [
            ('\u{E9D9}', tr("Overview", "Resumen"), Page::Home),
            ('\u{E74D}', tr("Cleanup", "Limpieza"), Page::Cleanup),
            ('\u{E9F5}', tr("Processes", "Procesos"), Page::Processes),
            ('\u{E7E8}', tr("Startup", "Inicio"), Page::Startup),
        ];
        for (i, (glyph, label, page)) in pages.into_iter().enumerate() {
            item(ui, area.y + 2. + i as f32 * step, glyph, label, page, self.page == page);
        }
        item(ui, area.bottom() - step - 4., '\u{E713}', tr("Settings", "Configuración"), Page::Settings(None), matches!(self.page, Page::Settings(_)));
        if let Some(page) = go {
            self.go(ui, page);
        }
    }

    fn title_bar(&mut self, ui: &mut Ui) {
        let cy = window::CAPTION / 2.;
        if let Some(logo) = &self.logo {
            ui.image(rect(18., cy - 10., 20., 20.), logo);
        }
        let w = ui.say("RustyManager", CAPTION, 50., cy, 160., ui.th.ink);
        let test = tr("Test folder", "Carpeta de pruebas");
        // Three buttons of 46 at the right.
        if self.world.sandbox.is_some() && 62. + w + ui.measure(test, CAPTION) + 40. < ui.size.0 - 138. {
            ui.pill(62. + w, cy, test, Some(ui.th.warn), false);
        }
        ui.caption_buttons();
    }

    /// The title of the page. A part of Settings has the way back before it.
    fn title(&mut self, ui: &mut Ui, x: f32, cy: f32, w: f32) {
        let big = Style { size: 28., ..TITLE };
        let mut x0 = x;
        let text = match self.page {
            Page::Home => tr("Overview", "Resumen"),
            Page::Cleanup => tr("Cleanup", "Limpieza"),
            Page::Processes => tr("Processes", "Procesos"),
            Page::Startup => tr("Startup apps", "Programas de inicio"),
            Page::Settings(None) => tr("Settings", "Configuración"),
            Page::Settings(Some(part)) => {
                ui.label = (tr("Back to Settings", "Volver a Configuración").into(), String::new());
                if ui.button(id_of(1, "back"), rect(x - 4., cy - 17., 36., 34.), "", Some('\u{E72B}'), Kind::Subtle, true) {
                    self.go(ui, Page::Settings(None));
                }
                x0 += 44.;
                part.title()
            }
        };
        ui.label = Default::default();
        ui.heading(text, big, x0, cy, w - (x0 - x));
    }
}

impl View for App {
    fn view(&mut self, ui: &mut Ui) {
        ui.set_mode(self.settings.theme);
        ui.material = self.settings.material;
        let (w, h) = ui.size;
        let side = if w >= WIDE { PANE } else { RAIL };
        ui.label = Default::default();
        self.navigation(ui, rect(0., window::CAPTION, side, h - window::CAPTION));
        let head = Style { size: 28., ..TITLE }.line().max(40.);
        let cw = (w - side - 40.).min(1000.);
        let x = side + (w - side - cw) / 2.;
        self.title(ui, x, window::CAPTION + 4. + head / 2., cw);
        let top = window::CAPTION + head + 14.;
        ui.scroll_area(id_of(1, "page"), rect(side, top, w - side, h - top), |ui, top| {
            let mut c = Col { x, y: top + 2., w: cw };
            if let Some(e) = &self.error {
                cards::info(ui, &mut c, Tone::Bad, &format!("{} {e}", tr("The change could not be saved:", "No se pudo guardar el cambio:")));
            }
            match self.page {
                Page::Home => self.home(ui, &mut c),
                Page::Cleanup => self.cleanup(ui, &mut c),
                Page::Processes => self.processes(ui, &mut c),
                Page::Startup => self.startups(ui, &mut c),
                Page::Settings(None) => self.settings(ui, &mut c),
                Page::Settings(Some(part)) => self.part(ui, &mut c, part),
            }
            c.y + 24.
        });
        ui.label = Default::default();
        self.title_bar(ui);
    }

    fn notice(&mut self, ui: &mut Ui, n: Notice) {
        match n {
            Notice::SystemColors => ui.th = Theme::load(ui.mode),
            Notice::Closing => self.cleanup.stop(),
            Notice::Active(_) | Notice::Signal => {}
        }
    }
}

/// Opens a folder, a page of Windows' settings or a web page.
fn open(what: &str) {
    use windows::{Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL}, core::{PCWSTR, w}};
    let what = sys::wide(what);
    unsafe { ShellExecuteW(None, w!("open"), PCWSTR(what.as_ptr()), None, None, SW_SHOWNORMAL) };
}

/// The icon of a program, or a plain one while there is none.
fn program_icon(ui: &mut Ui, icon: Option<&Image>, side: f32, cx: f32, cy: f32) {
    match icon {
        Some(i) => ui.image(rect(cx - side / 2., cy - side / 2., side, side), i),
        None => ui.icon('\u{ECAA}', side * 0.8, cx, cy, ui.th.ink2),
    }
}

/// What was read from a program's file, ready to draw.
struct Look {
    name: Option<String>,
    icon: Option<Image>,
}

impl From<crate::procs::Details> for Look {
    fn from(d: crate::procs::Details) -> Self {
        Self { name: d.name, icon: d.icon.map(|(size, pixels)| Image { size, pixels: std::rc::Rc::new(pixels) }) }
    }
}
