//! Tools: quick ways to what Windows already has, and the bar over the desktop.
use super::*;
use crate::toolbar::{tile, tile_height, wrap};

#[derive(Default)]
pub struct State {
    options: bool,
    editing: bool,
    form: Option<Form>,
}

/// The link being added or changed.
struct Form {
    at: Option<usize>,
    name: String,
    url: String,
}

/// Longest name of a link.
const NAME: usize = 40;

#[cfg(test)]
impl State {
    /// Made-up data for the pictures and for checking that everything fits.
    pub fn sample() -> Self {
        Self { options: true, ..Default::default() }
    }
}

/// The address as it is kept and opened: only web pages. None if it is not one.
pub fn web_link(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let (scheme, rest) = typed.split_once("://").unwrap_or(("https", typed));
    let scheme = scheme.to_ascii_lowercase();
    let host = rest.split(['/', '?', '#']).next()?;
    let (name, port) = host.split_once(':').map_or((host, None), |(n, p)| (n, Some(p)));
    let fine = matches!(scheme.as_str(), "http" | "https")
        && !typed.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '\\'))
        && name.chars().any(char::is_alphanumeric)
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && port.is_none_or(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    fine.then(|| format!("{scheme}://{rest}"))
}

/// What a tile does.
#[derive(Clone, Copy)]
enum Go {
    Ours(&'static [&'static str]),
    Open(&'static str),
    Web(&'static str),
    Screenshots,
}

/// Square buttons, three to a row unless a word needs more room. Returns the one pressed.
fn grid(ui: &mut Ui, c: &mut Col, group: &str, tiles: &[(char, &str, &str)]) -> Option<usize> {
    const GAP: f32 = 6.;
    let width = |n: usize| (c.w - GAP * (n - 1) as f32) / n as f32;
    let columns = [3, 2].into_iter().find(|n| tiles.iter().all(|t| t.1.split_whitespace().all(|word| ui.measure(word, CAPTION) <= width(*n) - 8.))).unwrap_or(1);
    let w = width(columns);
    let mut picked = None;
    for (row, line) in tiles.chunks(columns).enumerate() {
        let lines = line.iter().map(|t| wrap(ui, t.1, w - 8.).len()).max().unwrap_or(1);
        let h = tile_height(lines).max(76.);
        for (i, (glyph, label, help)) in line.iter().enumerate() {
            let at = row * columns + i;
            let r = rect(c.x + i as f32 * (w + GAP), c.y, w, h);
            ui.card(r);
            ui.label = (label.to_string(), help.to_string());
            if tile(ui, id_of(8, (group, at)), r, *glyph, label) {
                picked = Some(at);
            }
            ui.label = Default::default();
        }
        c.y += h + GAP;
    }
    picked
}

impl App {
    pub(super) fn tools(&mut self, ui: &mut Ui, c: &mut Col) {
        self.tool_options(ui, c);
        let browser = tr("Opens in your browser.", "Se abre en tu navegador.");
        let groups = [
            (tr("Screen", "Pantalla"), vec![
                ('\u{E722}', tr("Capture", "Captura"), Go::Ours(&["--capture"])),
                ('\u{E8D2}', tr("Read text", "Leer texto"), Go::Ours(&["--capture", "text"])),
                ('\u{E8B7}', tr("Screenshots folder", "Carpeta de capturas"), Go::Screenshots),
                // The link that starts a recording directly is only for packaged apps.
                ('\u{E714}', tr("Record with Snipping Tool", "Grabar con Recortes"), Go::Open("SnippingTool.exe")),
                ('\u{E7F0}', tr("Live captions", "Subtítulos en directo"), Go::Open("LiveCaptions.exe")),
            ]),
            ("Windows", vec![
                ('\u{E70F}', tr("Notepad", "Bloc de notas"), Go::Open("notepad.exe")),
                ('\u{E8EF}', tr("Calculator", "Calculadora"), Go::Open("calculator:")),
                ('\u{E823}', tr("Clock", "Reloj"), Go::Open("ms-clock:")),
            ]),
            (tr("On the web", "En la web"), vec![
                ('\u{F2B7}', tr("Translator", "Traductor"), Go::Web("https://translate.google.com/")),
                ('\u{E8C7}', tr("Currency converter", "Conversor de divisas"), Go::Web("https://www.xe.com/currencyconverter/")),
                ('\u{E706}', tr("Weather", "El tiempo"), Go::Web("https://www.windy.com/")),
                ('\u{E91B}', tr("Image search", "Buscar imágenes"), Go::Web("https://images.google.com/")),
                ('\u{E787}', tr("Calendar", "Calendario"), Go::Web("https://calendar.google.com/")),
            ]),
        ];
        for (title, tools) in groups {
            cards::group(ui, c, title);
            let tiles: Vec<_> = tools.iter().map(|t| (t.0, t.1, if matches!(t.2, Go::Web(_)) { browser } else { "" })).collect();
            if let Some(i) = grid(ui, c, title, &tiles) {
                self.go_to(ui, tools[i].2);
            }
        }
        self.links(ui, c);
    }

    fn tool_options(&mut self, ui: &mut Ui, c: &mut Col) {
        self.tools.options = cards::expander(ui, c, Card { glyph: Some('\u{E713}'), title: tr("Options", "Opciones"), ..Default::default() }, self.tools.options);
        if !self.tools.options {
            return;
        }
        for (flag, title, desc) in [
            (Flag::Toolbar, tr("Bar on the desktop", "Barra en el escritorio"), tr("A small bar at the top of the screen with the memory in use and capturing.", "Una barrita arriba de la pantalla con la memoria en uso y las capturas.")),
            (Flag::SelectToolbar, tr("Tools for selected text", "Útiles para el texto elegido"), tr("Select text with the mouse to copy, search or translate it. Not in every program.", "Selecciona texto con el ratón para copiarlo, buscarlo o traducirlo. No en todos los programas.")),
            (Flag::CaptureKey, tr("Capture with Ctrl + Alt + C", "Capturar con Ctrl + Alt + C"), tr("From any program.", "Desde cualquier programa.")),
        ] {
            let on = self.settings.on(flag);
            if cards::switch(ui, c, Card { title, desc, ..Default::default() }, on, true) {
                self.change(|s| s.turn(flag, !on));
            }
        }
    }

    fn go_to(&mut self, ui: &mut Ui, go: Go) {
        match go {
            Go::Ours(args) => {
                self.world.launch(args);
                // Out of the way of the picture.
                ui.close = true;
            }
            Go::Open(what) | Go::Web(what) => super::open(what),
            Go::Screenshots => {
                #[cfg(not(test))]
                if let Some(dir) = crate::capture::screenshots(&self.world) {
                    sys::log_err("make the folder of screenshots", std::fs::create_dir_all(&dir));
                    super::open(&dir.to_string_lossy());
                }
            }
        }
    }

    fn links(&mut self, ui: &mut Ui, c: &mut Col) {
        cards::group(ui, c, tr("My links", "Mis enlaces"));
        let dialog = id_of(8, "form");
        let mut tiles: Vec<(char, &str, &str)> = self.settings.links.iter().map(|(name, url)| (if self.tools.editing { '\u{E70F}' } else { '\u{E71B}' }, name.as_str(), url.as_str())).collect();
        tiles.push(('\u{E710}', tr("Add link", "Añadir enlace"), ""));
        if let Some(i) = grid(ui, c, "links", &tiles) {
            let link = self.settings.links.get(i);
            match link {
                Some((_, url)) if !self.tools.editing => {
                    // Checked again: the file may have been written by hand.
                    if let Some(url) = web_link(url) {
                        super::open(&url);
                    }
                }
                _ => {
                    let (name, url) = link.cloned().unwrap_or_default();
                    self.tools.form = Some(Form { at: link.map(|_| i), name, url });
                    ui.open(dialog, false);
                }
            }
        }
        if !self.settings.links.is_empty() {
            c.y += 4.;
            let label = if self.tools.editing { tr("Done", "Listo") } else { tr("Change or remove", "Cambiar o quitar") };
            let w = ui.button_width(label, None).min(c.w);
            if ui.button(id_of(8, "edit"), rect(c.x + c.w - w, c.y, w, ROW), label, None, Kind::Standard, true) {
                self.tools.editing = !self.tools.editing;
            }
            c.y += ROW + 4.;
        } else {
            self.tools.editing = false;
        }
        self.link_dialog(ui, dialog);
    }

    fn link_dialog(&mut self, ui: &mut Ui, owner: Id) {
        if !ui.is_open(owner) {
            self.tools.form = None;
        }
        let Some(mut form) = self.tools.form.take() else { return };
        let url = web_link(&form.url);
        let ready = !form.name.trim().is_empty() && url.is_some();
        let title = if form.at.is_some() { tr("Change link", "Cambiar enlace") } else { tr("Add link", "Añadir enlace") };
        let only = tr("Only web pages: http or https.", "Solo páginas web: http o https.");
        let buttons = [(tr("Cancel", "Cancelar"), Kind::Standard, true), (tr("Remove", "Quitar"), Kind::Standard, true), (tr("Save", "Guardar"), Kind::Accent, ready)];
        let buttons = if form.at.is_some() { buttons.to_vec() } else { vec![buttons[0], buttons[2]] };
        let only_h = ui.paragraph_height(only, CAPTION, 320f32.min(ui.size.0 - 80.));
        let line = BODY.line();
        let body = 2. * (line + 4. + ROW + 10.) + only_h;
        let hit = ui.dialog(owner, title, 368., body, &buttons, |ui, r| {
            let mut y = r.y;
            for (i, (label, value)) in [(tr("Name", "Nombre"), &mut form.name), (tr("Address", "Dirección"), &mut form.url)].into_iter().enumerate() {
                ui.say(label, BODY, r.x, y + line / 2., r.w, ui.th.ink);
                y += line + 4.;
                ui.label = (label.to_string(), String::new());
                if let Typed::Changed(t) | Typed::Done(t) = ui.text_box(id_of(owner, ("box", i)), rect(r.x, y, r.w, ROW), value, BoxOpts::default()) {
                    *value = if i == 0 { t.chars().take(NAME).collect() } else { t };
                }
                ui.label = Default::default();
                y += ROW + 10.;
            }
            ui.paragraph(only, CAPTION, r.x, y, r.w, ui.th.ink2);
        });
        // Cancel, then Remove if there is something to remove, then Save.
        let save = buttons.len() - 1;
        match hit {
            None => self.tools.form = Some(form),
            Some(i) => {
                ui.close_popup();
                let url = web_link(&form.url);
                let name = form.name.trim().to_string();
                if i == save && let Some(url) = url {
                    self.change(|s| match form.at.filter(|at| *at < s.links.len()) {
                        Some(at) => s.links[at] = (name, url),
                        None => s.links.push((name, url)),
                    });
                } else if i == 1 && save == 2 {
                    self.change(|s| {
                        if let Some(at) = form.at.filter(|at| *at < s.links.len()) {
                            s.links.remove(at);
                        }
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::{click, find, find_any, sample, start}, *};
    use crate::lang::Lang;

    #[test]
    fn only_web_addresses_are_links() {
        assert_eq!(web_link(" example.com/a?b=1 ").as_deref(), Some("https://example.com/a?b=1"));
        assert_eq!(web_link("HTTP://localhost:8080").as_deref(), Some("http://localhost:8080"));
        for bad in ["", "   ", "file:///c:/x.exe", "javascript:alert(1)", "ms-settings:", r"c:\x.exe", "calc.exe -x", "https://", "https://user@host", "ftp://host", "a\"b.com"] {
            assert_eq!(web_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_link_is_added_changed_and_removed() {
        let dir = sys::test_dir("links");
        let mut view = sample(&dir, Lang::English);
        view.page = Page::Tools;
        view.settings.links.clear();
        let mut ui = start(&mut view, (456., 1600.));
        click(&mut ui, &mut view, "Add link");
        assert!(!find_any(&ui, "Save").enabled);
        for (name, text) in [("Name", "Sample"), ("Address", "example.com")] {
            let id = find(&ui, name).id;
            ui.focus_to(&mut view, id, true);
            ui.set_value(&mut view, Ev::SetText(id, text.into()));
        }
        ui.pass(&mut view);
        click(&mut ui, &mut view, "Save");
        assert_eq!(Settings::load(&view.world.dir).links, [("Sample".to_string(), "https://example.com".to_string())]);
        click(&mut ui, &mut view, "Change or remove");
        click(&mut ui, &mut view, "Sample");
        ui.size.1 = 664.;
        ui.pass(&mut view);
        assert!(ui.cut.is_empty(), "{:?}", ui.cut);
        click(&mut ui, &mut view, "Remove");
        assert!(Settings::load(&view.world.dir).links.is_empty() && !ui.any_popup());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
