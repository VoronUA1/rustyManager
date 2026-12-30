//! Overview: processor, memory and disks. Read only while this page can be seen.
use super::{cards::link_card, *};
use crate::overview::{About, Disk, Reading, Sampler, about};
use std::collections::VecDeque;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows_numerics::Vector2;

/// Readings kept for the lines.
const KEPT: usize = 60;

#[derive(Default)]
pub struct State {
    sampler: Sampler,
    pub about: Option<About>,
    pub now: Reading,
    pub cpu: VecDeque<f32>,
    pub memory: VecDeque<f32>,
    /// When the last reading was and when the next one goes.
    last: f64,
    next: f64,
}

impl State {
    fn tick(&mut self, now: f64, pace: f64) {
        if now < self.next {
            return;
        }
        // After a while without looking, the lines start again instead of joining both moments.
        if now - self.last > pace * 3. {
            *self = Self { about: self.about.take(), ..Default::default() };
        }
        self.now = self.sampler.read();
        self.keep();
        // The share of the processor needs two readings, so the second one comes soon.
        (self.last, self.next) = (now, now + if self.now.cpu.is_none() { 250. } else { pace });
    }
    pub fn keep(&mut self) {
        let memory = self.now.memory_used as f32 / self.now.memory_total.max(1) as f32;
        for (line, v) in [(&mut self.cpu, self.now.cpu), (&mut self.memory, Some(memory))] {
            line.extend(v);
            while line.len() > KEPT {
                line.pop_front();
            }
        }
    }
}

fn percent(v: f32) -> String {
    format!("{:.0} %", v * 100.)
}

/// "3 days 4 h", "4 h 12 min", "12 min".
pub fn time(seconds: u64) -> String {
    let (d, h, m) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60);
    match (d, h) {
        (0, 0) => format!("{m} min"),
        (0, _) => format!("{h} h {m} min"),
        _ => format!("{} {h} h", count(d as usize, ("day", "día"), ("days", "días"))),
    }
}

struct Tile<'a> {
    glyph: char,
    title: &'a str,
    value: String,
    detail: String,
}

impl Tile<'_> {
    fn height() -> f32 {
        BODY.line() + BIG.line() + CAPTION.line() + 100.
    }
    /// Returns the place for its picture.
    fn draw(&self, ui: &mut Ui, r: Rect) -> Rect {
        ui.card(r);
        let (x, w) = (r.x + 16., r.w - 32.);
        let mut y = r.y + 14.;
        ui.icon(self.glyph, 16., x + 8., y + BODY.line() / 2., ui.th.ink2);
        ui.say(self.title, BODY, x + 26., y + BODY.line() / 2., w - 26., ui.th.ink2);
        y += BODY.line() + 6.;
        ui.say(&self.value, BIG, x, y + BIG.line() / 2., w, ui.th.ink);
        y += BIG.line() + 2.;
        // The name of a processor can be longer than its tile.
        let l = ui.text.layout(&self.detail, CAPTION, w);
        ui.put(&l, x, y, ui.th.ink2);
        y += CAPTION.line() + 12.;
        ui.node(ui.id(self.title), r, Role::Text, &format!("{}: {}. {}", self.title, self.value, self.detail), true, 0);
        rect(x, y, w, r.bottom() - 16. - y)
    }
}

const BIG: Style = Style { size: 30., ..TITLE };

/// A line of values from 0 to 1, the newest at the right edge.
fn line(ui: &mut Ui, r: Rect, values: &VecDeque<f32>) {
    ui.fill(rect(r.x, r.bottom() - 1., r.w, 1.), 0., ui.th.line);
    if values.len() < 2 {
        return;
    }
    let step = r.w / (KEPT - 1) as f32;
    let points: Vec<Vector2> = values.iter().rev().enumerate().map(|(i, v)| Vector2 { x: r.right() - i as f32 * step, y: r.bottom() - 1. - v.clamp(0., 1.) * (r.h - 3.) }).collect();
    let look: Vec<u32> = points.iter().flat_map(|p| [p.x.to_bits(), p.y.to_bits()]).chain([ui.th.accent.r, ui.th.accent.g, ui.th.accent.b].map(u32::from)).collect();
    let c = ui.th.accent;
    ui.custom_as(r, look, move |ctx| unsafe {
        let color = |a: f32| D2D1_COLOR_F { r: c.r as f32 / 255., g: c.g as f32 / 255., b: c.b as f32 / 255., a };
        let factory = ctx.GetFactory()?;
        for filled in [true, false] {
            let shape = factory.CreatePathGeometry()?;
            let sink = shape.Open()?;
            sink.BeginFigure(points[0], if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
            sink.AddLines(&points[1..]);
            if filled {
                sink.AddLines(&[Vector2 { x: points[points.len() - 1].x, y: r.bottom() }, Vector2 { x: points[0].x, y: r.bottom() }]);
            }
            sink.EndFigure(if filled { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            sink.Close()?;
            let brush = ctx.CreateSolidColorBrush(&color(if filled { 0.14 } else { 1. }), None)?;
            if filled { ctx.FillGeometry(&shape, &brush, None) } else { ctx.DrawGeometry(&shape, &brush, 1.75, None) }
        }
        Ok(())
    });
}

fn meter(ui: &mut Ui, r: Rect, v: f32) {
    let bar = rect(r.x, r.y, r.w, 6.);
    ui.fill(bar, 3., ui.th.strong_line.alpha(0.35));
    ui.fill(Rect { w: (r.w * v.clamp(0., 1.)).max(6.), ..bar }, 3., ui.th.accent);
}

fn used(d: &Disk) -> f32 {
    (d.total - d.free.min(d.total)) as f32 / d.total.max(1) as f32
}

fn free_of(d: &Disk) -> String {
    if lang::spanish() { format!("{} libres de {}", size(d.free), size(d.total)) } else { format!("{} free of {}", size(d.free), size(d.total)) }
}

fn disk_name(d: &Disk) -> String {
    if d.label.is_empty() { format!("{} {}", tr("Disk", "Disco"), d.letter) } else { format!("{} ({})", d.label, d.letter) }
}

impl App {
    pub(super) fn home(&mut self, ui: &mut Ui, c: &mut Col) {
        let pace = self.settings.pace as f64 * 1000.;
        let s = &mut self.home;
        if self.live {
            if ui.visible {
                s.tick(ui.now, pace);
                ui.wake_at(s.next);
            } else {
                // Only to know whether it can be seen again.
                ui.wake_at(ui.now + 1000.);
            }
            s.about.get_or_insert_with(about);
        }
        let (now, about) = (&s.now, s.about.clone().unwrap_or_default());
        let of = tr("of", "de");
        let mut tiles = vec![
            Tile { glyph: '\u{E950}', title: tr("Processor", "Procesador"), value: now.cpu.map_or("–".into(), percent), detail: about.cpu.clone() },
            Tile {
                glyph: '\u{EEA0}',
                title: tr("Memory", "Memoria"),
                value: if now.memory_total == 0 { "–".into() } else { percent(now.memory_used as f32 / now.memory_total as f32) },
                detail: format!("{} {of} {}", size(now.memory_used), size(now.memory_total)),
            },
        ];
        tiles.extend(now.disks.first().map(|d| Tile { glyph: '\u{EDA2}', title: tr("Disk with Windows", "Disco de Windows"), value: percent(used(d)), detail: free_of(d) }));
        let columns = if c.w >= 660. { tiles.len() } else { 1 };
        let (tw, th) = ((c.w - 8. * (columns - 1) as f32) / columns as f32, Tile::height());
        for (i, tile) in tiles.iter().enumerate() {
            let r = rect(c.x + (i % columns) as f32 * (tw + 8.), c.y + (i / columns) as f32 * (th + 8.), tw, th);
            let at = tile.draw(ui, r);
            match i {
                0 => line(ui, at, &s.cpu),
                1 => line(ui, at, &s.memory),
                _ => meter(ui, rect(at.x, at.bottom() - 6., at.w, 6.), used(&now.disks[0])),
            }
        }
        c.y += tiles.len().div_ceil(columns) as f32 * (th + 8.);

        if now.disks.len() > 1 {
            cards::group(ui, c, tr("Other disks", "Otros discos"));
            for d in &now.disks[1..] {
                let (name, detail) = (disk_name(d), free_of(d));
                let at = cards::card(ui, c, &Card { glyph: Some('\u{EDA2}'), title: &name, desc: &detail, control: 160. });
                ui.label = Default::default();
                meter(ui, rect(at.x, at.cy() - 3., at.w, 6.), used(d));
            }
        }
        cards::group(ui, c, tr("What you can do", "Qué puedes hacer"));
        let go = [
            (Page::Cleanup, '\u{E74D}', tr("Clean up files", "Limpiar archivos"), tr("See what can be removed, and choose. Nothing is deleted before you confirm.", "Mira qué se puede borrar y elige. Nada se borra sin tu confirmación.")),
            (Page::Processes, '\u{E9F5}', tr("See what is running", "Ver qué está abierto"), tr("Memory and processor used by each app, and a way to close it.", "Memoria y procesador que usa cada app, y cómo cerrarla.")),
            (Page::Startup, '\u{E7E8}', tr("Choose what starts with Windows", "Elegir qué arranca con Windows"), tr("Switch apps off, and back on whenever you want.", "Desactiva apps y vuelve a activarlas cuando quieras.")),
        ];
        let mut chosen = None;
        for (page, glyph, title, desc) in go {
            if link_card(ui, c, Card { glyph: Some(glyph), title, desc, control: 0. }, '\u{E76C}') {
                chosen = Some(page);
            }
        }
        let mut last = about.windows.clone();
        if now.uptime > 0 {
            last += &format!("{}{} {}", if last.is_empty() { "" } else { "  ·  " }, tr("On for", "Encendido desde hace"), time(now.uptime));
        }
        c.y += 14.;
        if !last.is_empty() {
            cards::note(ui, c, &last);
        }
        if let Some(page) = chosen {
            self.go(ui, page);
        }
    }
}
