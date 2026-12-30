//! Home: how the PC is, Boost, and the ways to the rest. Read only while it can be seen.
use super::*;
use crate::{boost, overview::{Reading, Sampler}, startup};

#[derive(Default)]
pub struct State {
    sampler: Sampler,
    pub now: Reading,
    /// Bytes of old temporary files.
    pub temporary: Option<u64>,
    looking: Option<Job<u64>>,
    boosting: Option<Job<boost::Done>>,
    pub done: Option<boost::Done>,
    pub starts: Option<usize>,
    next: f64,
}

const NUMBER: Style = Style { size: 18., ..TITLE };

impl State {
    fn poll(&mut self) {
        if let Some(bytes) = self.looking.as_ref().and_then(Job::take) {
            (self.temporary, self.looking) = (Some(bytes), None);
        }
        if let Some(done) = self.boosting.as_ref().and_then(Job::take) {
            // The rest are in use or too recent; counted again.
            (self.done, self.boosting, self.temporary, self.next) = (Some(done), None, None, 0.);
        }
    }
    pub fn working(&self) -> bool {
        self.boosting.is_some()
    }
}

/// An upright bar with what it measures at its right.
fn gauge(ui: &mut Ui, r: Rect, share: f32, value: &str, what: &str) {
    let bar = rect(r.x, r.y, 6., r.h);
    ui.fill(bar, 3., ui.th.strong_line.alpha(0.3));
    let h = (r.h * share.clamp(0., 1.)).max(6.);
    ui.fill(rect(bar.x, bar.bottom() - h, 6., h), 3., ui.th.accent);
    let top = r.cy() - (NUMBER.line() + CAPTION.line()) / 2.;
    ui.say(value, NUMBER, r.x + 16., top + NUMBER.line() / 2., r.w - 16., ui.th.ink);
    ui.say(what, CAPTION, r.x + 16., top + NUMBER.line() + CAPTION.line() / 2., r.w - 16., ui.th.ink2);
    ui.node(ui.id(("gauge", what)), r, Role::Text, &format!("{what}: {value}"), true, 0);
}

fn last_check(at: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    match (at, now.saturating_sub(at) / 86_400) {
        (0, _) => tr("Never", "Nunca").into(),
        (_, 0) => tr("Less than a day ago", "Hace menos de un día").into(),
        (_, days) => {
            let days = count(days as usize, ("day", "día"), ("days", "días"));
            if lang::spanish() { format!("Hace {days}") } else { format!("{days} ago") }
        }
    }
}

/// A square of the grid, which is a button.
fn tile(ui: &mut Ui, r: Rect, glyph: char, title: &str, line: &str, value: &str) -> bool {
    let id = ui.id(("tile", title));
    ui.label = (title.into(), format!("{line} {value}"));
    let st = ui.node(id, r, Role::Button, "", true, 0);
    ui.label = Default::default();
    ui.card(r);
    if st.hover {
        ui.fill(r, 4., if st.press { ui.th.press } else { ui.th.hover });
    }
    let (x, w) = (r.x + 16., r.w - 32.);
    ui.say(title, STRONG, x, r.y + 14. + STRONG.line() / 2., w - 26., ui.th.ink);
    ui.icon(glyph, 18., r.right() - 25., r.y + 14. + STRONG.line() / 2., ui.th.ink2);
    let y = r.bottom() - 12. - 2. * CAPTION.line();
    ui.say(line, CAPTION, x, y + CAPTION.line() / 2., w, ui.th.ink2);
    ui.say(value, CAPTION, x, y + CAPTION.line() * 1.5, w, if ui.th.contrast { ui.th.ink } else { ui.th.accent });
    ui.ring(st, r, 4.);
    ui.clicked(id)
}

impl App {
    pub(super) fn home(&mut self, ui: &mut Ui, c: &mut Col) {
        let days = self.settings.temp_days;
        self.home.poll();
        if self.live {
            let s = &mut self.home;
            if !ui.visible {
                // Only to know whether it can be seen again.
                ui.wake_at(ui.now + 1000.);
            } else {
                if ui.now >= s.next {
                    s.now = s.sampler.read();
                    s.next = ui.now + 2000.;
                }
                ui.wake_at(s.next);
                if s.temporary.is_none() && s.looking.is_none() && s.boosting.is_none() {
                    let places = self.world.places.clone();
                    s.looking = Some(Job::start(ui, move || boost::temporary(&places, days)));
                }
                if s.starts.is_none() {
                    // Without the names and icons of the page of startup apps, this is a moment.
                    s.starts = self.world.roots.as_ref().map(|r| startup::list(r).iter().filter(|e| e.on).count());
                }
            }
        }
        let mut go = None;

        // The way to the health check.
        let what = Card { glyph: Some('\u{E95E}'), title: tr("How is your PC?", "¿Cómo está tu PC?"), desc: tr("Health check looks for what can be cleaned or switched off.", "La revisión busca qué se puede limpiar o desactivar."), control: 0. };
        if cards::link_card(ui, c, what, '\u{E76C}') {
            go = Some(Page::Health);
        }
        c.y += 5.;

        self.boost_card(ui, c, &mut go);

        // The grid.
        let open_now = self.apps.count(ui, self.live);
        let s = &self.home;
        let disk = s.now.disks.first();
        let of = tr("of", "de");
        let tiles = [
            (Page::Health, '\u{E95E}', tr("Health check", "Revisión"), tr("Last time", "Última vez").to_string(), last_check(self.settings.checked)),
            (Page::Processes, '\u{E9F5}', tr("Processes", "Procesos"), tr("Running now", "En marcha").to_string(), open_now.map_or("–".into(), apps::how_many)),
            (Page::Cleanup, '\u{E74D}', tr("Deep cleanup", "Limpieza"), disk.map_or(tr("Disk", "Disco").into(), |d| format!("{} {}", tr("Disk", "Disco"), d.letter)), disk.map_or("–".into(), |d| format!("{} {of} {}", size(d.total - d.free.min(d.total)), size(d.total)))),
            (Page::Startup, '\u{E7E8}', tr("Startup", "Arranque"), tr("With Windows", "Con Windows").to_string(), s.starts.map_or("–".into(), |n| count(n, ("app", "app"), ("apps", "apps")))),
        ];
        let (w, h) = ((c.w - 8.) / 2., (STRONG.line() + 2. * CAPTION.line() + 40.).max(94.));
        for (i, (page, glyph, title, line, value)) in tiles.iter().enumerate() {
            let r = rect(c.x + (i % 2) as f32 * (w + 8.), c.y + (i / 2) as f32 * (h + 8.), w, h);
            if tile(ui, r, *glyph, title, line, value) {
                go = Some(*page);
            }
        }
        c.y += 2. * (h + 8.);
        let what = Card { glyph: Some('\u{E7C5}'), title: tr("Capture", "Capturar"), desc: tr("A part of the screen, or its text", "Una parte de la pantalla, o su texto"), control: 0. };
        if cards::link_card(ui, c, what, '\u{E76C}') {
            go = Some(Page::Tools);
        }
        if let Some(page) = go {
            self.go(ui, page);
        }
    }

    fn boost_card(&mut self, ui: &mut Ui, c: &mut Col, go: &mut Option<Page>) {
        let s = &self.home;
        let memory = s.now.memory_used as f32 / s.now.memory_total.max(1) as f32;
        let text = match (s.working(), s.done) {
            (true, _) => tr("Working…", "Trabajando…").to_string(),
            (_, Some(d)) if d.files == 0 && d.memory == 0 => tr("There was nothing to free.", "No había nada que liberar.").into(),
            (_, Some(d)) => format!("{} {}. {} {}.", tr("Temporary files:", "Temporales:"), size(d.files), tr("Memory given back:", "Memoria recuperada:"), size(d.memory)),
            _ => tr("Deletes old temporary files and takes back memory", "Borra temporales antiguos y recupera memoria").into(),
        };
        let button = ROW.max(BODY.line() + 14.);
        let (gauges, th) = ((NUMBER.line() + CAPTION.line()).max(40.), ui.paragraph_height(&text, CAPTION, c.w - 32.));
        let r = cards::panel(ui, c, STRONG.line() + th + gauges + button + 58.);
        let (x, w) = (r.x + 16., r.w - 32.);
        let mut y = r.y + 14.;
        let cy = y + STRONG.line() / 2.;
        ui.icon('\u{E945}', 16., x + 8., cy, ui.th.ink);
        let title = tr("Boost", "Impulso");
        ui.heading(title, STRONG, x + 26., cy, w / 2.);
        let label = tr("Smart boost", "Automático");
        let lw = ui.measure(label, BODY);
        if ui.measure(title, STRONG) + lw + 50. < w && ui.link(id_of(1, "smart"), x + w - lw, cy, label) {
            *go = Some(Page::Settings);
        }
        y += STRONG.line() + 4.;
        ui.paragraph(&text, CAPTION, x, y, w, ui.th.ink2);
        ui.node(id_of(1, "boosted"), rect(x, y, w, th), Role::Text, &text, true, 0);
        y += th + 12.;
        let half = w / 2.;
        let percent = if s.now.memory_total == 0 { "–".into() } else { format!("{:.0} %", memory * 100.) };
        gauge(ui, rect(x, y, half - 8., gauges), memory, &percent, tr("Memory in use", "Memoria en uso"));
        // The bar is full at 4 GB, where cleaning is more than worth it.
        gauge(ui, rect(x + half, y, half, gauges), s.temporary.unwrap_or(0) as f32 / (4u64 << 30) as f32, &s.temporary.map_or("–".into(), size), tr("Temporary files", "Temporales"));
        y += gauges + 14.;
        let ask = id_of(1, "boost?");
        let mut start = false;
        if ui.button(id_of(1, "boost"), rect(x, y, w, button), title, None, Kind::Accent, !s.working()) {
            if self.settings.on(Flag::BoostExplained) {
                start = true;
            } else {
                ui.open(ask, false);
                ui.set_focus(id_of(ask, ("button", 1usize)), ui.focus_ring);
            }
        }
        c.y += 5.;
        if ui.is_open(ask) {
            let days = count(self.settings.temp_days as usize, ("day", "día"), ("days", "días"));
            let text = if lang::spanish() {
                format!("Borra para siempre los archivos temporales sin tocar en {days}, salvo los que estén en uso. También pide a Windows la memoria que tus programas no usan ahora: la volverán a tomar cuando la necesiten, así que el efecto dura poco. No cierra nada. Solo se pregunta esta vez.")
            } else {
                format!("It deletes for good the temporary files untouched for {days}, except those in use. It also asks Windows for the memory your programs are not using now: they will take it again when they need it, so it does not last long. Nothing is closed. This is only asked once.")
            };
            let w = ui.size.0 - 32.;
            let th = ui.paragraph_height(&text, BODY, w - 48.);
            let hit = ui.dialog(ask, tr("What Boost does", "Qué hace el impulso"), w, th, &[(title, Kind::Accent, true), (tr("Cancel", "Cancelar"), Kind::Standard, true)], |ui, r| {
                ui.scroll_area(id_of(ask, "text"), r, |ui, y| {
                    ui.paragraph(&text, BODY, r.x, y, r.w, ui.th.ink);
                    ui.node(id_of(ask, "words"), rect(r.x, y, r.w, th), Role::Text, &text, true, 0);
                    y + th
                });
            });
            if hit.is_some() {
                ui.close_popup();
            }
            if hit == Some(0) {
                self.change(|s| s.turn(Flag::BoostExplained, true));
                start = true;
            }
        }
        if start {
            let (places, days, only) = (self.world.places.clone(), self.settings.temp_days, self.world.sandbox.clone());
            self.home.done = None;
            self.home.boosting = Some(Job::start(ui, move || boost::run(&places, days, only.as_deref())));
        }
    }
}
