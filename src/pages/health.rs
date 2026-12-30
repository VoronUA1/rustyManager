//! Health check: files that can go and apps that start with Windows, in one list to choose from.
use super::*;
use crate::{background::{Used, usage}, clean::{self, Group, Kind as What, Outcome, Progress}, startup::{self, Entry}};
use std::{io, sync::{Arc, atomic::Ordering::Relaxed}};

/// What Windows and the apps make again by themselves.
const KINDS: [What; 3] = [What::Temp, What::CrashReports, What::ShaderCache];

pub struct Found {
    files: Vec<(Group, bool)>,
    starts: Vec<(Entry, Look, bool)>,
}

/// What was done with the files, how many apps were switched off and the last one that could not be.
type Done = (Outcome, usize, Option<String>);

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Looking(Job<(Vec<Group>, startups::Listed, Vec<Used>)>),
    Ready(Found),
    Working(Job<Done>),
    Done(Done),
}

#[derive(Default)]
pub struct State {
    phase: Phase,
    progress: Arc<Progress>,
    /// The apps used the most this week, if the user wants it counted.
    used: Vec<Used>,
}

impl State {
    pub fn stop(&self) {
        self.progress.stop.store(true, Relaxed);
    }

    fn poll(&mut self) {
        let next = match &self.phase {
            Phase::Looking(job) => job.take().map(|(groups, starts, used)| {
                self.used = used;
                // Deleting still has to be confirmed. Which apps start with Windows is up to the user.
                let files = groups.into_iter().map(|g| (g, true)).collect();
                Phase::Ready(Found { files, starts: starts.into_iter().map(|(e, d)| (e, d.into(), false)).collect() })
            }),
            Phase::Working(job) => job.take().map(Phase::Done),
            _ => None,
        };
        if let Some(next) = next {
            self.phase = next;
        }
    }
}

#[cfg(test)]
impl State {
    /// Made-up data for the pictures and for checking that everything fits.
    pub fn sample() -> Self {
        let group = |kind, mb: u64, count| Group { kind, roots: vec![], files: vec![], count, bytes: mb << 20, busy: false };
        let entry = |name: &str, on| (Entry { source: startup::Source::UserRun, id: name.into(), name: name.into(), command: String::new(), program: None, on: true }, Look { name: None, icon: None }, on);
        let files = vec![(group(What::Temp, 1_350, 4_210), true), (group(What::CrashReports, 12, 2), true), (group(What::ShaderCache, 512, 310), false)];
        let used = [("Code Editor", 41_400), ("A Browser with a Really Long Name That Never Ends", 9_000), ("Notes", 40)].map(|(name, seconds)| Used { path: name.into(), name: name.into(), seconds }).into();
        Self { phase: Phase::Ready(Found { files, starts: vec![entry("Cloud Sync", false), entry("A Music Player with a Really Long Name That Never Ends", true)] }), used, ..Default::default() }
    }
}

fn title(kind: What) -> &'static str {
    match kind {
        What::Temp => tr("Old temporary files", "Archivos temporales antiguos"),
        What::CrashReports => tr("Crash reports", "Informes de errores"),
        _ => tr("Graphics cache", "Caché de gráficos"),
    }
}

fn duration(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => tr("Under a minute", "Menos de un minuto").into(),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// A card with a box to tick, which can be clicked anywhere. Returns whether it was.
fn tick(ui: &mut Ui, c: &mut Col, on: bool, title: &str, value: &str, icon: impl FnOnce(&mut Ui, f32, f32)) -> bool {
    let vw = ui.measure(value, BODY);
    let w = c.w - 92. - vw - if value.is_empty() { 16. } else { 32. };
    let h = ui.paragraph_height(title, BODY, w);
    let r = cards::panel(ui, c, (h + 24.).max(52.));
    let words = ui.id(("words", title));
    ui.node(words, r, Role::Handle, "", true, 0);
    ui.label = (title.into(), value.into());
    let flipped = ui.checkbox(ui.id(("tick", title)), r.x + 16., r.cy(), on, true) | ui.clicked(words);
    ui.label = Default::default();
    icon(ui, r.x + 64., r.cy());
    ui.paragraph(title, BODY, r.x + 92., r.cy() - h / 2., w, ui.th.ink);
    ui.say(value, BODY, r.right() - 16. - vw, r.cy(), vw + 1., ui.th.ink2);
    flipped
}

fn apply(places: &Places, roots: Option<&Roots>, files: &[Group], starts: &[Entry], progress: &Progress) -> Done {
    let (mut off, mut error) = (0, None);
    for e in starts {
        match roots.ok_or(io::Error::from(io::ErrorKind::NotFound)).and_then(|r| startup::set(r, e.source, &e.id, false)) {
            Ok(()) => off += 1,
            Err(why) => error = Some(format!("{}: {why}", e.name)),
        }
    }
    (clean::clean(places, files, progress), off, error)
}

impl App {
    fn check(&mut self, ui: &Ui) {
        let progress = Arc::new(Progress::default());
        self.health.progress = progress.clone();
        let (places, roots, days, side) = (self.world.places.clone(), self.world.roots.clone(), self.settings.temp_days, (24. * ui.scale) as u32);
        let counted = self.settings.on(Flag::Usage).then(|| self.world.dir.clone());
        self.health.phase = Phase::Looking(Job::start(ui, move || {
            let mut starts = roots.map(|r| startups::read(&r, side)).unwrap_or_default();
            starts.retain(|(e, _)| e.on && !e.source.needs_admin() && e.source != startup::Source::Package);
            let mut used = counted.map(|dir| usage(&dir, 7)).unwrap_or_default();
            used.truncate(5);
            (clean::analyze_only(&places, days, &KINDS, &progress), starts, used)
        }));
        self.note_check();
    }

    pub(super) fn health(&mut self, ui: &mut Ui, c: &mut Col) {
        self.health.poll();
        if self.live && matches!(self.health.phase, Phase::Idle) {
            self.check(ui);
        }
        let ask = id_of(1, "health?");
        let (mut again, mut apply_now) = (false, false);
        match &mut self.health.phase {
            Phase::Idle => again = ui.button(id_of(1, "check"), rect(c.x, c.y, c.w, ROW), tr("Check", "Revisar"), None, Kind::Accent, true),
            Phase::Looking(_) => {
                cards::plain(ui, c, tr("Looking… Nothing is changed yet.", "Mirando… Aún no se cambia nada."));
            }
            Phase::Working(_) => cards::plain(ui, c, tr("Working…", "Trabajando…")),
            Phase::Done((files, off, error)) => {
                let mut text = format!("{} {}.", tr("Freed:", "Liberado:"), size(files.freed));
                if *off > 0 {
                    text += &format!(" {} {}.", tr("Will no longer start with Windows:", "Ya no arrancan con Windows:"), count(*off, ("app", "app"), ("apps", "apps")));
                }
                let stay = files.in_use + files.changed + files.failed;
                if stay > 0 {
                    text += &format!(" {} {}", count(stay, ("file", "archivo"), ("files", "archivos")), tr("stay, as they are in use or changed.", "se quedan, por estar en uso o haber cambiado."));
                }
                cards::info(ui, c, Tone::Good, &text);
                if let Some(e) = error {
                    cards::info(ui, c, Tone::Bad, &format!("{} {e}", tr("Could not be switched off:", "No se pudo desactivar:")));
                }
                again = ui.button(id_of(1, "check"), rect(c.x, c.y, c.w, ROW), tr("Check again", "Revisar otra vez"), None, Kind::Standard, true);
                c.y += ROW + 8.;
            }
            Phase::Ready(found) => {
                let bytes: u64 = found.files.iter().map(|(g, _)| g.bytes).sum();
                if found.files.is_empty() && found.starts.is_empty() {
                    cards::info(ui, c, Tone::Good, tr("Nothing to clean or switch off.", "No hay nada que limpiar ni desactivar."));
                } else {
                    cards::note(ui, c, tr("Choose what you want. Nothing changes until you confirm.", "Elige lo que quieras. Nada cambia hasta que lo confirmes."));
                }
                c.y -= 14.;
                if !found.files.is_empty() {
                    cards::group(ui, c, &format!("{}: {}", tr("Files that can go", "Archivos que sobran"), size(bytes)));
                }
                for (g, on) in &mut found.files {
                    let glyph = match g.kind {
                        What::Temp => '\u{E823}',
                        What::CrashReports => '\u{E9D9}',
                        _ => '\u{E7FC}',
                    };
                    *on ^= tick(ui, c, *on, title(g.kind), &size(g.bytes), |ui, x, y| ui.icon(glyph, 18., x, y, ui.th.ink));
                }
                if !found.starts.is_empty() {
                    cards::group(ui, c, tr("Stop from starting with Windows", "Que no arranquen con Windows"));
                }
                for (e, look, on) in &mut found.starts {
                    let name = look.name.as_deref().unwrap_or(&e.name);
                    *on ^= ui.scope(("start", e.source, &e.id), |ui| tick(ui, c, *on, name, "", |ui, x, y| program_icon(ui, look.icon.as_ref(), 24., x, y)));
                }
                c.y += 12.;
                let chosen = found.files.iter().any(|f| f.1) || found.starts.iter().any(|s| s.2);
                let h = ROW.max(BODY.line() + 14.);
                if ui.button(id_of(1, "apply"), rect(c.x, c.y, c.w, h), tr("Carry on…", "Continuar…"), None, Kind::Accent, chosen) {
                    ui.open(ask, false);
                    ui.set_focus(id_of(ask, ("button", 1usize)), ui.focus_ring);
                }
                c.y += h + 8.;
                again = ui.button(id_of(1, "check"), rect(c.x, c.y, c.w, h), tr("Check again", "Revisar otra vez"), None, Kind::Standard, true);
                c.y += h;
                if ui.is_open(ask) {
                    let bytes: u64 = found.files.iter().filter(|f| f.1).map(|(g, _)| g.bytes).sum();
                    let starts = found.starts.iter().filter(|s| s.2).count();
                    let mut text = String::new();
                    if bytes > 0 {
                        text += &if lang::spanish() { format!("Se borran para siempre {}; no van a la Papelera. ", size(bytes)) } else { format!("{} will be deleted for good; they do not go to the Recycle Bin. ", size(bytes)) };
                    }
                    if starts > 0 {
                        text += &format!("{} {}. {}", tr("Will no longer start with Windows:", "Ya no arrancarán con Windows:"), count(starts, ("app", "app"), ("apps", "apps")), tr("You can switch them back on in Startup apps.", "Puedes volver a activarlas en Programas de inicio."));
                    }
                    let w = ui.size.0 - 32.;
                    let th = ui.paragraph_height(&text, BODY, w - 48.);
                    let hit = ui.dialog(ask, tr("Carry on?", "¿Continuar?"), w, th, &[(tr("Carry on", "Continuar"), Kind::Accent, true), (tr("Cancel", "Cancelar"), Kind::Standard, true)], |ui, r| {
                        ui.paragraph(&text, BODY, r.x, r.y, r.w, ui.th.ink);
                        ui.node(id_of(ask, "words"), r, Role::Text, &text, true, 0);
                    });
                    if hit.is_some() {
                        ui.close_popup();
                    }
                    apply_now = hit == Some(0);
                }
            }
        }
        if !self.health.used.is_empty() && matches!(self.health.phase, Phase::Ready(_) | Phase::Done(_)) {
            cards::group(ui, c, tr("Most used this week", "Lo más usado esta semana"));
            for (i, app) in self.health.used.iter().enumerate() {
                let time = duration(app.seconds);
                let r = cards::panel(ui, c, (BODY.line() + 16.).max(40.));
                let w = ui.measure(&time, BODY);
                let l = ui.text.layout(&app.name, BODY, r.w - w - 48.);
                ui.put(&l, r.x + 16., r.cy() - l.h / 2., ui.th.ink);
                ui.say(&time, BODY, r.right() - 16. - w, r.cy(), w + 1., ui.th.ink2);
                ui.node(id_of(1, ("used", i)), r, Role::Text, &format!("{}: {time}", app.name), true, 0);
            }
        }
        if apply_now && let Phase::Ready(found) = std::mem::take(&mut self.health.phase) {
            let files: Vec<_> = found.files.into_iter().filter(|f| f.1).map(|f| f.0).collect();
            let starts: Vec<_> = found.starts.into_iter().filter(|s| s.2).map(|s| s.0).collect();
            let (places, roots, progress) = (self.world.places.clone(), self.world.roots.clone(), Arc::new(Progress::default()));
            self.health.progress = progress.clone();
            self.health.phase = Phase::Working(Job::start(ui, move || apply(&places, roots.as_ref(), &files, &starts, &progress)));
            // Home counts them again.
            (self.home.temporary, self.home.starts) = (None, None);
        }
        if again {
            self.check(ui);
        }
    }

    /// Today, for the button in Home. The tray does not need to know.
    fn note_check(&mut self) {
        let mut now = Settings::load(&self.world.dir);
        now.checked = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.settings.checked = now.checked;
        sys::log_err("save the date of the check", now.save(&self.world.dir));
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::*, *};
    use std::{fs, os::windows::fs::FileTimesExt, time::{Duration, SystemTime}};

    #[test]
    fn a_check_deletes_only_after_confirming() {
        let dir = sys::test_dir("window-health");
        let file = dir.join("local/Temp/old.tmp");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "sample").unwrap();
        let old = SystemTime::now() - Duration::from_secs(5 * 86_400);
        fs::File::options().write(true).open(&file).unwrap().set_times(fs::FileTimes::new().set_created(old).set_modified(old)).unwrap();
        let mut view = App::new(world(&dir), None);
        (view.live, view.page) = (false, Page::Health);
        let mut ui = start(&mut view, (456., 1200.));
        click(&mut ui, &mut view, "Check");
        wait(&mut ui, &mut view, |v| matches!(v.health.phase, Phase::Ready(_)));
        click(&mut ui, &mut view, "Carry on…");
        assert_eq!(ui.focus, find(&ui, "Cancel").id);
        click(&mut ui, &mut view, "Cancel");
        assert!(file.exists() && matches!(view.health.phase, Phase::Ready(_)));
        click(&mut ui, &mut view, "Carry on…");
        click(&mut ui, &mut view, "Carry on");
        wait(&mut ui, &mut view, |v| matches!(v.health.phase, Phase::Done(_)));
        assert!(!file.exists() && Settings::load(&dir.join("settings")).checked > 0);
        fs::remove_dir_all(dir).unwrap();
    }
}
