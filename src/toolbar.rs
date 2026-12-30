//! The bar over the desktop and the one next to selected text, in a process of their own.
use crate::{capture::Area, lang::tr, ui::{gfx::*, widgets::Kind, *}};
use std::{fs, io, path::Path};

/// A view in a small window as big as it needs.
pub trait Panel: View {
    /// In device-independent pixels.
    fn size(&mut self, ui: &mut Ui) -> (f32, f32);
    /// The pointer came over it, or left.
    fn hover(&mut self, _now: f64, _over: bool) {}
    /// A key none of its controls used.
    fn key(&mut self, _vk: u16, _shift: bool) {}
    /// The user dragged it here, in screen pixels.
    fn moved(&mut self, _to: Area) {}
}

// ---- tiles: an icon over its name ------------------------------------------

/// The text in lines no wider than `w`, breaking a word only if it does not fit alone.
pub(crate) fn wrap(ui: &mut Ui, text: &str, w: f32) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for word in text.split_whitespace() {
        if let Some(last) = lines.last_mut() {
            let joined = format!("{last} {word}");
            if ui.measure(&joined, CAPTION) <= w {
                *last = joined;
                continue;
            }
        }
        let mut part = String::new();
        for c in word.chars() {
            part.push(c);
            if ui.measure(&part, CAPTION) > w && part.chars().count() > 1 {
                part.pop();
                lines.push(std::mem::replace(&mut part, c.to_string()));
            }
        }
        lines.push(part);
    }
    lines
}

pub(crate) fn tile_height(lines: usize) -> f32 {
    38. + lines.max(1) as f32 * CAPTION.line()
}

pub(crate) fn tile_width(ui: &mut Ui, label: &str) -> f32 {
    (ui.measure(label, CAPTION).ceil() + 16.).max(52.)
}

/// A button with its icon over its name. `ui.label` names it, if the text under the icon is not enough.
pub(crate) fn tile(ui: &mut Ui, id: Id, r: Rect, glyph: char, label: &str) -> bool {
    let name = if ui.label.0.is_empty() { label } else { "" };
    let st = ui.node(id, r, Role::Button, name, true, 0);
    if st.hover || st.press {
        ui.fill(r, 6., if st.press { ui.th.press } else { ui.th.hover });
    }
    let lines = wrap(ui, label, r.w - 8.);
    let top = r.y + (r.h - 26. - lines.len() as f32 * CAPTION.line()) / 2.;
    ui.icon(glyph, 18., r.cx(), top + 10., ui.th.ink);
    for (i, line) in lines.iter().enumerate() {
        ui.centered(line, CAPTION, rect(r.x + 4., top + 26. + i as f32 * CAPTION.line(), r.w - 8., CAPTION.line()), ui.th.ink);
    }
    ui.ring(st, r, 6.);
    ui.clicked(id)
}

// ---- the bar over the desktop ------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Open,
    Capture,
    Text,
    Off,
}

/// How long it stays open after the pointer leaves, and how often memory is read while it is.
const STAYS: f64 = 1500.;
const READ_EVERY: f64 = 5000.;
const HANDLE: (f32, f32) = (112., 14.);
const GRIP: f32 = 18.;

pub struct Desk {
    pub send: Box<dyn Fn(Act)>,
    /// Percentage of memory in use.
    pub memory: fn() -> Option<u32>,
    pub moved: Box<dyn Fn(Area)>,
    percent: Option<u32>,
    next_read: f64,
    expanded: bool,
    leaving: Option<f64>,
}

impl Desk {
    pub fn new(send: Box<dyn Fn(Act)>, memory: fn() -> Option<u32>, moved: Box<dyn Fn(Area)>) -> Self {
        Self { send, memory, moved, percent: None, next_read: 0., expanded: false, leaving: None }
    }

    fn buttons(&self) -> [(Act, char, String, &'static str); 4] {
        let percent = self.percent.map_or("– %".into(), |p| format!("{p} %"));
        [
            (Act::Open, '\u{E950}', percent, tr("Memory in use. Open RustyManager", "Memoria en uso. Abrir RustyManager")),
            (Act::Capture, '\u{E722}', tr("Capture", "Capturar").into(), tr("Capture part of the screen", "Capturar parte de la pantalla")),
            (Act::Text, '\u{E8D2}', tr("Text", "Texto").into(), tr("Read text on the screen", "Leer texto de la pantalla")),
            (Act::Open, '\u{E80F}', tr("Open", "Abrir").into(), tr("Open RustyManager", "Abrir RustyManager")),
        ]
    }
}

impl Panel for Desk {
    fn size(&mut self, ui: &mut Ui) -> (f32, f32) {
        if self.leaving.is_some_and(|at| ui.now >= at) {
            (self.expanded, self.leaving) = (false, None);
        }
        if !self.expanded {
            return HANDLE;
        }
        if ui.now >= self.next_read {
            (self.percent, self.next_read) = ((self.memory)(), ui.now + READ_EVERY);
        }
        let width: f32 = self.buttons().iter().map(|b| tile_width(ui, &b.2)).sum();
        (GRIP + width + 36. + 6., tile_height(1) + 8.)
    }
    fn hover(&mut self, now: f64, over: bool) {
        if over {
            (self.expanded, self.leaving) = (true, None);
        } else if self.expanded {
            self.leaving = Some(now + STAYS);
        }
    }
    fn moved(&mut self, to: Area) {
        (self.moved)(to);
    }
}

impl View for Desk {
    fn view(&mut self, ui: &mut Ui) {
        let (w, h) = ui.size;
        ui.label = Default::default();
        if !self.expanded {
            let id = id_of(5, "handle");
            let st = ui.node(id, rect(0., 0., w, h), Role::Button, tr("Show the RustyManager bar", "Mostrar la barra de RustyManager"), true, 0);
            ui.fill(rect(w / 2. - 24., h / 2. - 2., 48., 4.), 2., if st.hover { ui.th.ink } else { ui.th.ink2 });
            ui.ring(st, rect(3., 3., w - 6., h - 6.), 4.);
            if ui.clicked(id) {
                self.expanded = true;
            }
            return;
        }
        // Wakes for the next look at the memory, or to close itself.
        ui.wake_at(self.leaving.map_or(self.next_read, |at| at.min(self.next_read)));
        ui.icon('\u{E76F}', 14., 4. + GRIP / 2., h / 2., ui.th.ink2);
        let mut x = 4. + GRIP;
        for (i, (act, glyph, label, name)) in self.buttons().into_iter().enumerate() {
            let width = tile_width(ui, &label);
            ui.label = (name.to_string(), String::new());
            if tile(ui, id_of(5, i), rect(x, 4., width, h - 8.), glyph, &label) {
                (self.send)(act);
            }
            x += width;
        }
        ui.label = (tr("Remove the bar (it is switched on again in Tools)", "Quitar la barra (se vuelve a activar en Herramientas)").into(), String::new());
        let id = id_of(5, "off");
        if ui.button(id, rect(x + 2., h / 2. - 16., 32., 32.), "", Some('\u{E711}'), Kind::Subtle, true) {
            (self.send)(Act::Off);
        }
        ui.label = Default::default();
    }
}

// ---- next to selected text ---------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pick {
    Copy,
    Search,
    Translate,
}

pub struct Selected {
    pub send: Box<dyn Fn(Pick)>,
}

impl Selected {
    fn buttons() -> [(Pick, char, &'static str, &'static str); 3] {
        [
            (Pick::Copy, '\u{E8C8}', tr("Copy", "Copiar"), ""),
            (Pick::Search, '\u{E774}', tr("Search", "Buscar"), tr("Opens your browser with the text.", "Abre tu navegador con el texto.")),
            (Pick::Translate, '\u{F2B7}', tr("Translate", "Traducir"), tr("Opens your browser with the text.", "Abre tu navegador con el texto.")),
        ]
    }
}

impl Panel for Selected {
    fn size(&mut self, ui: &mut Ui) -> (f32, f32) {
        let width: f32 = Self::buttons().iter().map(|b| tile_width(ui, b.2)).sum();
        (width + 8., tile_height(1) + 8.)
    }
}

impl View for Selected {
    fn view(&mut self, ui: &mut Ui) {
        let h = ui.size.1;
        let mut x = 4.;
        for (pick, glyph, label, tip) in Self::buttons() {
            let width = tile_width(ui, label);
            ui.label = (label.to_string(), tip.to_string());
            if tile(ui, id_of(6, label), rect(x, 4., width, h - 8.), glyph, label) {
                (self.send)(pick);
            }
            x += width;
        }
        ui.label = Default::default();
    }
}

// ---- where things go ----------------------------------------------------------

/// Top left corner for the bar: centred on the place it was left, or at the top of the main screen.
/// `work` is the screen under that place, if there is still one.
pub fn place(saved: Option<(i32, i32)>, (w, h): (i32, i32), work: Option<Area>, main: Area) -> (i32, i32) {
    let (area, (cx, y)) = match (saved, work) {
        (Some(s), Some(a)) => (a, s),
        _ => (main, (main.x + main.w / 2, main.y)),
    };
    ((cx - w / 2).clamp(area.x, (area.right() - w).max(area.x)), y.clamp(area.y, (area.bottom() - h).max(area.y)))
}

pub fn saved_place(dir: &Path) -> Option<(i32, i32)> {
    let v: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("toolbar.json")).ok()?).ok()?;
    Some((v["x"].as_i64()?.try_into().ok()?, v["y"].as_i64()?.try_into().ok()?))
}

pub fn keep_place(dir: &Path, (x, y): (i32, i32)) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join("toolbar.json"), serde_json::json!({"x": x, "y": y}).to_string())
}

/// Above and to the right of where the selection ended, or below if there is no room.
pub fn by_pointer((x, y): (i32, i32), (w, h): (i32, i32), gap: i32, work: Area) -> (i32, i32) {
    let top = if y - gap - h >= work.y { y - gap - h } else { y + 2 * gap };
    ((x + gap).clamp(work.x, (work.right() - w).max(work.x)), top.clamp(work.y, (work.bottom() - h).max(work.y)))
}

/// Whether a press and release may have selected text: a drag, or a second click in the same place.
pub fn selecting(before: Option<((i32, i32), u32)>, down: ((i32, i32), u32), up: (i32, i32), slop: i32, double: u32) -> bool {
    let far = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).abs() > slop || (a.1 - b.1).abs() > slop;
    far(down.0, up) || before.is_some_and(|(at, time)| !far(at, down.0) && down.1.wrapping_sub(time) <= double)
}

/// A window without a title bar that takes a whole screen: a game, a film or a presentation.
pub fn full_screen(window: Area, screen: Area, title_bar: bool) -> bool {
    !title_bar && window.x <= screen.x && window.y <= screen.y && window.right() >= screen.right() && window.bottom() >= screen.bottom()
}

/// Whether the point is on or close to one of the rectangles, given as x, y, width and height one after another.
pub fn near(rects: &[f64], (x, y): (i32, i32), margin: f64) -> bool {
    let (x, y) = (x as f64, y as f64);
    rects.as_chunks::<4>().0.iter().any(|[rx, ry, w, h]| x >= rx - margin && x <= rx + w + margin && y >= ry - margin && y <= ry + h + margin)
}

#[cfg(not(test))]
pub(crate) mod float;
#[cfg(not(test))]
mod desktop;
#[cfg(not(test))]
pub use desktop::run;

#[cfg(test)]
mod tests;
