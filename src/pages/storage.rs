//! Storage: what fills the disk and the ways to make room.
use super::*;
use crate::files::{self, Breakdown, Progress};
use std::sync::{Arc, atomic::Ordering::Relaxed};

#[derive(Default)]
pub struct State {
    /// Total and free bytes of the system disk.
    space: Option<(u64, u64)>,
    job: Option<(Job<Option<Breakdown>>, Arc<Progress>)>,
    parts: Option<Breakdown>,
}

impl State {
    /// Stops measuring; it starts again on the next visit.
    pub fn leave(&mut self) {
        if let Some((_, p)) = self.job.take() {
            p.stop.store(true, Relaxed);
        }
        self.space = None;
    }
}

#[cfg(test)]
impl State {
    /// Made-up data for the pictures and for checking that everything fits.
    pub fn sample() -> Self {
        const GB: u64 = 1 << 30;
        let parts = Breakdown { total: 930 * GB, free: 412 * GB, parts: [236 * GB, 171 * GB, 58 * GB, 3 * GB, 50 * GB] };
        Self { space: Some((parts.total, parts.free)), job: None, parts: Some(parts) }
    }
}

/// Icon, name and color of each part of `Breakdown`, in its order.
pub(super) fn kinds(th: &Theme) -> [(char, &'static str, Argb); 5] {
    let [yours, apps, system, bin, other] = th.parts;
    [
        ('\u{E8B7}', tr("Your files", "Tus archivos"), yours),
        ('\u{E74C}', tr("Apps", "Aplicaciones"), apps),
        ('\u{E770}', tr("System", "Sistema"), system),
        ('\u{E74D}', tr("Recycle Bin", "Papelera"), bin),
        ('\u{E712}', tr("Other", "Otros"), other),
    ]
}

/// The disk as one strip: a slice for each part, or one for all that is used while there are none.
pub(super) fn bar(ui: &mut Ui, id: Id, r: Rect, (total, free): (u64, u64), parts: Option<&Breakdown>) {
    ui.fill(r, 4., ui.th.control);
    let total = total.max(1) as f64;
    let colors = kinds(&ui.th).map(|k| k.2);
    ui.clipped(r, |ui| {
        let mut x = r.x;
        let slices = match parts {
            Some(b) => b.parts,
            None => [0, 0, 0, 0, (total as u64).saturating_sub(free)],
        };
        for (i, (bytes, color)) in slices.into_iter().zip(colors).enumerate() {
            let w = ui.anim(id_of(id, i), (bytes as f64 / total) as f32, 500.) * r.w;
            // A gap tells neighbors apart without color.
            ui.fill(rect(x, r.y, (w - 1.5).max(0.), r.h), 0., color);
            x += w;
        }
    });
    ui.stroke(r, 4., ui.th.line, 1.);
}

impl App {
    pub(super) fn storage(&mut self, ui: &mut Ui, c: &mut Col) {
        self.disk_card(ui, c);
        let link = |glyph, title, desc| Card { glyph: Some(glyph), title, desc, control: 0. };
        if cards::link_card(ui, c, link('\u{EA99}', tr("Deep cleanup", "Limpieza a fondo"), tr("Temporary files and caches", "Archivos temporales y cachés")), '\u{E76C}') {
            self.go(ui, Page::Cleanup);
        }
        for (page, glyph, desc) in [
            (Page::Downloads, '\u{E896}', tr("What is in Downloads, and where it came from", "Lo que hay en Descargas y de dónde vino")),
            (Page::Large, '\u{E7C3}', tr("The files that take up the most", "Los archivos que más ocupan")),
            (Page::Duplicates, '\u{E8C8}', tr("The same content more than once", "El mismo contenido más de una vez")),
        ] {
            if cards::link_card(ui, c, link(glyph, page.title(), desc), '\u{E8A7}') {
                self.files_window(page);
            }
        }
        cards::group(ui, c, "Windows");
        if cards::link_card(ui, c, link('\u{E713}', tr("Storage Sense", "Sensor de almacenamiento"), tr("Windows can free space on its own", "Windows puede liberar espacio solo")), '\u{E8A7}') {
            super::open("ms-settings:storagepolicies");
        }
    }

    fn disk_card(&mut self, ui: &mut Ui, c: &mut Col) {
        let state = &mut self.storage;
        if let Some((job, _)) = &state.job
            && let Some(parts) = job.take()
        {
            (state.parts, state.job) = (parts, None);
        }
        if self.live
            && state.space.is_none()
            && let Some(places) = &self.world.files
        {
            state.space = files::space(&places.disk);
            if state.parts.is_none() {
                let (places, progress) = (places.clone(), Arc::new(Progress::default()));
                let shared = progress.clone();
                state.job = Some((Job::start(ui, move || files::breakdown(&places, &shared)), progress));
            }
        }
        let Some((total, free)) = state.space else { return };
        let disk = self.world.files.as_ref().map(|f| f.disk.to_string_lossy().into_owned()).unwrap_or_default();
        let title = format!("{} {}", tr("Disk", "Disco"), disk.trim_end_matches('\\'));
        let title = if disk.is_empty() || disk.len() > 3 { tr("System disk", "Disco del sistema").to_string() } else { title };
        let used = format!("{} {} {}", size(total.saturating_sub(free)), tr("used of", "usados de"), size(total));
        let free_text = format!("{} {}", size(free), tr("free", "libres"));
        let line = format!("{used}, {free_text}");
        // Large text takes it to two lines.
        let line_h = ui.paragraph_height(&line, CAPTION, c.w - 32.);
        let row = CAPTION.line() + 6.;
        let measuring = state.job.as_ref().map(|j| j.1.clone());
        if measuring.is_some() {
            ui.wake_at(ui.now + 80.);
        }
        // What has been counted so far, while there is more to come.
        let parts = state.parts.or_else(|| Some(measuring.as_ref()?.so_far((total, free))));
        let rows = if parts.is_some() { 5. } else { 0. };
        let height = 16. + BODY.line() + line_h + 10. + 12. + 14. + rows * row + 40.;
        let r = cards::panel(ui, c, height);
        let (x, w) = (r.x + 16., r.w - 32.);
        let mut y = r.y + 14.;
        ui.heading(&title, HEADING, x, y + BODY.line() / 2., w);
        y += BODY.line() + 2.;
        ui.paragraph(&line, CAPTION, x, y, w, ui.th.ink2);
        ui.node(id_of(1, "space"), rect(x, y, w, line_h), Role::Text, &line, true, 0);
        y += line_h + 10.;
        bar(ui, id_of(1, "strip"), rect(x, y, w, 14.), (total, free), parts.as_ref());
        y += 26.;
        if let Some(b) = &parts {
            for (i, ((_, name, color), bytes)) in kinds(&ui.th).into_iter().zip(b.parts).enumerate() {
                let cy = y + row / 2.;
                ui.fill(rect(x, cy - 5., 10., 10.), 3., color);
                ui.say(name, CAPTION, x + 18., cy, w - 110., ui.th.ink);
                let bytes = size(bytes);
                let bw = ui.measure(&bytes, CAPTION);
                ui.say(&bytes, CAPTION, x + w - bw, cy, bw + 1., ui.th.ink2);
                ui.node(id_of(1, ("part", i)), rect(x, y, w, row), Role::Text, &format!("{name}, {bytes}"), true, 0);
                y += row;
            }
        }
        ui.label = Default::default();
        if state.job.is_some() {
            ui.busy_ring(x + w - 8., y + 20., 7., 2., None);
            ui.node(id_of(1, "measuring"), rect(x + w - 16., y + 12., 16., 16.), Role::Text, tr("Measuring what is on it…", "Midiendo lo que contiene…"), true, 0);
        }
        if ui.link(id_of(1, "fills"), x, y + 20., tr("See what fills it", "Ver qué lo ocupa")) {
            self.files_window(Page::Disk);
        }
        c.y += 8.;
    }
}
