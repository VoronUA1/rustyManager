//! Cleanup, in two steps: look, then remove only what was ticked and confirmed.
use super::*;
use crate::clean::{self, Browser, Group, Kind as What, Outcome, Progress};
use std::sync::{Arc, atomic::Ordering::Relaxed};

pub struct Found {
    pub groups: Vec<Group>,
    pub ticked: Vec<bool>,
    /// The group whose files are listed.
    open: Option<usize>,
}

impl Found {
    pub fn new(groups: Vec<Group>) -> Self {
        // Nothing is ticked beforehand: choosing is up to the user.
        Self { ticked: vec![false; groups.len()], groups, open: None }
    }
    fn chosen(&self) -> impl Iterator<Item = &Group> {
        self.groups.iter().zip(&self.ticked).filter(|(g, t)| **t && !g.busy).map(|(g, _)| g)
    }
}

#[derive(Default)]
pub enum Phase {
    #[default]
    Idle,
    Looking(Job<Vec<Group>>, Arc<Progress>),
    Ready(Found),
    Cleaning(Job<Outcome>, Arc<Progress>, usize),
}

#[derive(Default)]
pub struct State {
    pub phase: Phase,
    pub outcome: Option<Outcome>,
}

impl State {
    pub fn stop(&mut self) {
        if let Phase::Looking(_, p) | Phase::Cleaning(_, p, _) = &self.phase {
            p.stop.store(true, Relaxed);
        }
    }
    fn poll(&mut self) {
        match &self.phase {
            Phase::Looking(job, p) => {
                if let Some(groups) = job.take() {
                    self.phase = if p.stop.load(Relaxed) { Phase::Idle } else { Phase::Ready(Found::new(groups)) };
                }
            }
            Phase::Cleaning(job, ..) => {
                if let Some(outcome) = job.take() {
                    (self.phase, self.outcome) = (Phase::Idle, Some(outcome));
                }
            }
            _ => {}
        }
    }
}

fn browser(b: Browser) -> &'static str {
    match b {
        Browser::Edge => "Microsoft Edge",
        Browser::Chrome => "Google Chrome",
        Browser::Brave => "Brave",
        Browser::Vivaldi => "Vivaldi",
        Browser::Opera => "Opera",
        Browser::Firefox => "Firefox",
    }
}

fn files(n: usize) -> String {
    count(n, ("file", "archivo"), ("files", "archivos"))
}

/// Icon, title and what losing it means.
fn describe(kind: What, days: u32) -> (char, String, String) {
    match kind {
        What::Temp => (
            '\u{E823}',
            tr("Temporary files", "Archivos temporales").into(),
            if lang::spanish() {
                format!("Los que dejaron las apps y nadie ha tocado en {}.", count(days as usize, ("", "día"), ("", "días")))
            } else {
                format!("Left behind by apps and untouched for {}.", count(days as usize, ("day", ""), ("days", "")))
            },
        ),
        What::CrashReports => ('\u{E9D9}', tr("Crash reports", "Informes de errores").into(), tr("Saved when an app fails. Only useful to investigate that failure.", "Se guardan cuando falla una app. Solo sirven para investigar ese fallo.").into()),
        What::ShaderCache => ('\u{E7FC}', tr("Graphics cache", "Caché de gráficos").into(), tr("Games and apps make it again, so they may start slower the first time.", "Los juegos y las apps la vuelven a crear, así que la primera vez pueden tardar más.").into()),
        What::BrowserCache(b) => ('\u{E774}', format!("{} {}", tr("Cache of", "Caché de"), browser(b)), tr("Copies of web pages. Your history, passwords and sessions stay.", "Copias de páginas web. El historial, las contraseñas y las sesiones se quedan.").into()),
        What::RecycleBin => ('\u{E74D}', tr("Recycle Bin", "Papelera de reciclaje").into(), tr("What you deleted and can still get back. Emptying it is final.", "Lo que borraste y aún puedes recuperar. Al vaciarla se pierde.").into()),
    }
}

fn outcome(ui: &mut Ui, c: &mut Col, o: &Outcome) {
    let mut text = if o.removed == 0 { tr("Nothing was removed.", "No se ha borrado nada.").to_string() } else { format!("{} {}, {}.", tr("Removed:", "Borrado:"), size(o.freed), count(o.removed, ("item", "elemento"), ("items", "elementos"))) };
    for (n, why) in [
        (o.in_use, tr("in use, so they stay.", "en uso, así que se quedan.")),
        (o.changed, tr("changed since the analysis, so they stay.", "cambiados desde el análisis, así que se quedan.")),
        (o.failed, tr("that Windows did not let us remove.", "que Windows no ha dejado borrar.")),
    ] {
        if n > 0 {
            text += &format!(" {} {why}", files(n));
        }
    }
    cards::info(ui, c, if o.removed > 0 { Tone::Good } else { Tone::Info }, &text);
}

/// The files of a group, in a box of its own that scrolls. Only the ones in sight are laid out.
fn listing(ui: &mut Ui, c: &mut Col, g: &Group) {
    let row = CAPTION.line() + 7.;
    let r = cards::panel(ui, c, (g.files.len() as f32 * row + 12.).min(row * 9.5));
    let id = ui.id(("files", g.kind));
    ui.scroll_area(id, r.inset(1., 1.), |ui, top| {
        let top = top + 5.;
        let seen = ui.clip_rect();
        let first = ((seen.y - top) / row).max(0.) as usize;
        for (i, f) in g.files.iter().enumerate().skip(first).take_while(|(i, _)| top + *i as f32 * row < seen.bottom()) {
            let cy = top + (i as f32 + 0.5) * row;
            let bytes = size(f.size);
            let bw = ui.measure(&bytes, CAPTION);
            ui.say(&bytes, CAPTION, r.right() - 20. - bw, cy, bw + 1., ui.th.ink2);
            // The end of the folder it hangs from is enough to place it.
            let mut from: Vec<_> = g.roots[f.root].components().rev().take(2).map(|p| p.as_os_str().to_string_lossy().into_owned()).collect();
            from.reverse();
            let name = format!("{}\\{}", from.join("\\"), f.path.display());
            let l = ui.text.layout(&name, CAPTION, r.w - 70. - bw);
            ui.put(&l, r.x + 18., cy - l.h / 2., ui.th.ink);
            ui.node(id_of(id, i), rect(r.x + 18., cy - row / 2., r.w - 36., row), Role::Text, &format!("{name}, {bytes}"), true, 0);
        }
        top + g.files.len() as f32 * row + 5.
    });
}

impl App {
    pub(super) fn cleanup(&mut self, ui: &mut Ui, c: &mut Col) {
        self.cleanup.poll();
        let days = self.settings.temp_days;
        cards::note(ui, c, tr("First it looks and shows what could go. Nothing is deleted until you tick it and confirm.", "Primero mira y te enseña qué se podría borrar. No se borra nada hasta que lo marques y lo confirmes."));
        if let Some(o) = &self.cleanup.outcome {
            outcome(ui, c, o);
        }
        let (mut look, mut stop) = (false, false);
        let ask = id_of(1, "clean?");
        match &mut self.cleanup.phase {
            Phase::Idle => {
                let label = if self.cleanup.outcome.is_some() { tr("Analyze again", "Analizar otra vez") } else { tr("Analyze", "Analizar") };
                let w = ui.button_width(label, Some('\u{E721}')) + 16.;
                look = ui.button(id_of(1, "look"), rect(c.x, c.y, w, ROW.max(BODY.line() + 12.)), label, Some('\u{E721}'), Kind::Accent, true);
                c.y += ROW.max(BODY.line() + 12.) + 8.;
            }
            Phase::Looking(_, p) | Phase::Cleaning(_, p, _) => {
                let n = files(p.files.load(Relaxed));
                let (text, desc) = match &self.cleanup.phase {
                    Phase::Cleaning(_, _, total) => (tr("Deleting…", "Borrando…"), format!("{n} {} {}", tr("of", "de"), lang::grouped(*total))),
                    _ => (tr("Looking…", "Mirando…"), n),
                };
                let label = tr("Stop", "Parar");
                let control = ui.button_width(label, None);
                let at = cards::card(ui, c, &Card { glyph: Some('\u{E721}'), title: text, desc: &desc, control });
                ui.label = Default::default();
                stop = ui.button(id_of(1, "stop"), at, label, None, Kind::Standard, true);
                ui.wake_at(ui.now + 200.);
            }
            Phase::Ready(found) => {
                look = found.show(ui, c, ask, days);
                if found.confirm(ui, ask) {
                    let groups: Vec<Group> = found.chosen().cloned().collect();
                    let total = groups.iter().map(|g| g.count).sum();
                    let (places, progress) = (self.world.places.clone(), Arc::new(Progress::default()));
                    let shared = progress.clone();
                    self.cleanup.outcome = None;
                    self.cleanup.phase = Phase::Cleaning(Job::start(ui, move || clean::clean(&places, &groups, &shared)), progress, total);
                }
            }
        }
        if stop {
            self.cleanup.stop();
        }
        if look {
            let (places, progress) = (self.world.places.clone(), Arc::new(Progress::default()));
            let shared = progress.clone();
            self.cleanup.outcome = None;
            self.cleanup.phase = Phase::Looking(Job::start(ui, move || clean::analyze(&places, days, &shared)), progress);
        }
    }
}

impl Found {
    /// Returns whether to look again.
    fn show(&mut self, ui: &mut Ui, c: &mut Col, ask: Id, days: u32) -> bool {
        if self.groups.is_empty() {
            cards::info(ui, c, Tone::Good, tr("There is nothing to clean.", "No hay nada que limpiar."));
        }
        let (bytes, n) = self.chosen().fold((0, 0), |(b, n), g| (b + g.bytes, n + g.count));
        // Actions.
        let h = ROW.max(BODY.line() + 12.);
        let mut x = c.x;
        if !self.groups.is_empty() {
            let label = if n == 0 { tr("Delete…", "Borrar…").to_string() } else { format!("{} {}…", tr("Delete", "Borrar"), size(bytes)) };
            let w = ui.button_width(&label, Some('\u{E74D}')) + 16.;
            if ui.button(id_of(1, "clean"), rect(x, c.y, w, h), &label, Some('\u{E74D}'), Kind::Accent, n > 0) {
                ui.open(ask, false);
                // Enter must not delete by accident.
                ui.set_focus(id_of(ask, ("button", 1usize)), ui.focus_ring);
            }
            x += w + 8.;
        }
        let label = tr("Analyze again", "Analizar otra vez");
        let w = ui.button_width(label, None);
        let again = ui.button(id_of(1, "look"), rect(x, c.y, w, h), label, None, Kind::Standard, true);
        c.y += h + 14.;
        if self.groups.is_empty() {
            return again;
        }
        // What is in the Recycle Bin is the user's own, so it is only ticked by hand.
        let easy = |g: &Group| !g.busy && g.kind != What::RecycleBin;
        let bin = self.groups.iter().any(|g| g.kind == What::RecycleBin);
        let all = n > 0 && self.groups.iter().zip(&self.ticked).all(|(g, t)| *t || !easy(g));
        let total: u64 = self.groups.iter().filter(|g| !g.busy).map(|g| g.bytes).sum();
        let found = format!("{} {}", tr("Can be removed:", "Se puede borrar:"), size(total));
        let label = match (all, bin) {
            (true, _) => tr("Untick all", "Desmarcar todo"),
            (_, true) => tr("Tick all but the bin", "Marcar todo menos la Papelera"),
            _ => tr("Tick all", "Marcar todo"),
        };
        let w = ui.measure(label, BODY);
        let beside = ui.measure(&found, HEADING) + w + 24. < c.w;
        ui.heading(&found, HEADING, c.x + 1., c.y + 10., if beside { c.w - w - 24. } else { c.w });
        if !beside {
            c.y += HEADING.line() + 4.;
        }
        if ui.link(id_of(1, "all"), c.x + c.w - w - 2., c.y + 10., label) {
            self.ticked.iter_mut().zip(&self.groups).for_each(|(t, g)| *t = !all && easy(g));
        }
        c.y += HEADING.line().max(22.) + 8.;

        for i in 0..self.groups.len() {
            let g = &self.groups[i];
            let (glyph, title, mut desc) = describe(g.kind, days);
            if let (What::BrowserCache(b), true) = (g.kind, g.busy) {
                desc = if lang::spanish() { format!("{0} está abierto. Ciérralo y analiza otra vez para limpiarla.", browser(b)) } else { format!("{0} is open. Close it and analyze again to clean this.", browser(b)) };
            }
            let bytes = size(g.bytes);
            let number = if g.kind == What::RecycleBin { count(g.count, ("item", "elemento"), ("items", "elementos")) } else { files(g.count) };
            let nw = ui.measure(&bytes, STRONG).max(ui.measure(&number, CAPTION)).ceil();
            let tw = c.w - 92. - nw - 72.;
            let (h1, h2) = (ui.paragraph_height(&title, BODY, tw), ui.paragraph_height(&desc, CAPTION, tw));
            let r = cards::panel(ui, c, (h1 + h2 + 26.).max(66.));
            ui.label = (title.clone(), format!("{bytes}, {number}. {desc}"));
            // The texts tick it too.
            let words = id_of(1, ("words", i));
            ui.node(words, rect(r.x, r.y, r.w - 56., r.h), Role::Handle, "", !g.busy, 0);
            if ui.checkbox(id_of(1, ("tick", i)), r.x + 18., r.cy(), self.ticked[i] && !g.busy, !g.busy) | ui.clicked(words) {
                self.ticked[i] = !self.ticked[i];
            }
            let dim = if g.busy && !ui.th.contrast { 0.6 } else { 1. };
            ui.icon(glyph, 18., r.x + 66., r.cy(), ui.th.ink.alpha(dim));
            let y = r.cy() - (h1 + h2) / 2.;
            ui.paragraph(&title, BODY, r.x + 92., y, tw, ui.th.ink.alpha(dim));
            ui.paragraph(&desc, CAPTION, r.x + 92., y + h1, tw, ui.th.ink2);
            let (right, half) = (r.right() - 60., CAPTION.line() / 2.);
            let w = ui.measure(&bytes, STRONG);
            ui.say(&bytes, STRONG, right - w, r.cy() - half, w + 1., ui.th.ink.alpha(dim));
            let w = ui.measure(&number, CAPTION);
            ui.say(&number, CAPTION, right - w, r.cy() + STRONG.line() / 2., w + 1., ui.th.ink2);
            let open = self.open == Some(i);
            let bin = g.kind == What::RecycleBin;
            let name = if bin { tr("Open the Recycle Bin", "Abrir la Papelera") } else if open { tr("Hide the files", "Ocultar los archivos") } else { tr("See the files", "Ver los archivos") };
            ui.label = (title, String::new());
            let more = id_of(1, ("more", i));
            if ui.button(more, rect(r.right() - 48., r.cy() - 16., 32., 32.), "", Some(if bin { '\u{E8A7}' } else if open { '\u{E70E}' } else { '\u{E70D}' }), Kind::Subtle, true) {
                if bin { super::open("shell:RecycleBinFolder") } else { self.open = (!open).then_some(i) }
            }
            if let Some(node) = ui.nodes.iter_mut().rfind(|n| n.id == more) {
                node.name = format!("{}: {name}", node.name);
            }
            ui.label = Default::default();
            ui.tip(more, name);
            if open {
                listing(ui, c, &self.groups[i]);
            }
        }
        again
    }

    /// The question before deleting. Returns whether the answer was yes.
    fn confirm(&self, ui: &mut Ui, ask: Id) -> bool {
        if !ui.is_open(ask) {
            return false;
        }
        let rows: Vec<(String, String)> = self.chosen().map(|g| (describe(g.kind, 1).1, size(g.bytes))).collect();
        let bytes: u64 = self.chosen().map(|g| g.bytes).sum();
        let title = if lang::spanish() { format!("¿Borrar {}?", size(bytes)) } else { format!("Delete {}?", size(bytes)) };
        let mut text = tr("This cannot be undone: the files do not go to the Recycle Bin. Any that is in use or has changed is left alone.", "No se puede deshacer: los archivos no van a la Papelera. Los que estén en uso o hayan cambiado se quedan.").to_string();
        if self.chosen().any(|g| g.kind == What::RecycleBin) {
            text += tr(" You also chose to empty the Recycle Bin: you will not be able to get back anything in it.", " También has elegido vaciar la Papelera: no podrás recuperar nada de lo que hay en ella.");
        }
        let text = text.as_str();
        let w = 460f32.min(ui.size.0 - 32.);
        let (line, th) = (BODY.line() + 4., ui.paragraph_height(text, BODY, w - 48.));
        let buttons = [(tr("Delete", "Borrar"), Kind::Accent, true), (tr("Cancel", "Cancelar"), Kind::Standard, true)];
        let hit = ui.dialog(ask, &title, w, th + 12. + rows.len() as f32 * line, &buttons, |ui, r| {
            ui.scroll_area(id_of(ask, "rows"), r, |ui, mut y| {
                ui.paragraph(text, BODY, r.x, y, r.w, ui.th.ink);
                ui.node(id_of(ask, "text"), rect(r.x, y, r.w, th), Role::Text, text, true, 0);
                y += th + 12.;
                for (name, bytes) in &rows {
                    let bw = ui.measure(bytes, BODY);
                    ui.say(name, BODY, r.x, y + line / 2., r.w - bw - 16., ui.th.ink2);
                    ui.say(bytes, BODY, r.right() - bw - 4., y + line / 2., bw + 1., ui.th.ink);
                    ui.node(id_of(ask, name), rect(r.x, y, r.w, line), Role::Text, &format!("{name}, {bytes}"), true, 0);
                    y += line;
                }
                y
            });
        });
        if hit.is_some() {
            ui.close_popup();
        }
        hit == Some(0)
    }
}
