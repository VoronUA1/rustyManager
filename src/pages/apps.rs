//! Apps: the ways to processes, startup apps and uninstalling.
use super::*;

/// How many programs with a window there are, read when the page opens.
#[derive(Default)]
pub struct State {
    pub open: Option<usize>,
    reading: Option<Job<usize>>,
}

impl State {
    /// Counts them the first time.
    pub fn count(&mut self, ui: &Ui, live: bool) -> Option<usize> {
        if let Some(n) = self.reading.as_ref().and_then(Job::take) {
            (self.open, self.reading) = (Some(n), None);
        }
        if live && self.open.is_none() && self.reading.is_none() {
            self.reading = Some(Job::start(ui, || crate::procs::Lister::default().list().iter().filter(|p| p.section == crate::procs::Section::App).count()));
        }
        self.open
    }
}

/// "24 open".
pub fn how_many(n: usize) -> String {
    count(n, ("app open", "app abierta"), ("apps open", "apps abiertas"))
}

impl App {
    pub(super) fn apps(&mut self, ui: &mut Ui, c: &mut Col) {
        let open_now = self.apps.count(ui, self.live).map(how_many);
        let list = [
            (Page::Processes, '\u{E9F5}', tr("Processes", "Procesos"), open_now.as_deref().unwrap_or(tr("See what is open and close it", "Mira qué está abierto y ciérralo"))),
            (Page::Startup, '\u{E7E8}', tr("Startup apps", "Programas de inicio"), tr("Choose what starts with Windows", "Elige qué arranca con Windows")),
            (Page::Uninstall, '\u{E74D}', tr("Uninstall apps", "Desinstalar apps"), tr("Also what they leave behind", "También lo que dejan atrás")),
        ];
        let mut go = None;
        for (page, glyph, title, desc) in list {
            if cards::link_card(ui, c, Card { glyph: Some(glyph), title, desc, control: 0. }, '\u{E76C}') {
                go = Some(page);
            }
        }
        if cards::link_card(ui, c, Card { glyph: Some('\u{E719}'), title: "Microsoft Store", desc: tr("Find and update apps", "Busca y actualiza apps"), control: 0. }, '\u{E8A7}') {
            super::open("ms-windows-store:");
        }
        if let Some(page) = go {
            self.go(ui, page);
        }
    }
}
