//! Settings: a list of parts, each with a page of its own.
use super::*;
use crate::{lang::Lang, settings::{AGES, PACES}};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Look,
    Language,
    Live,
    Cleanup,
    Privacy,
    About,
}

impl Part {
    pub const ALL: [Self; 6] = [Self::Look, Self::Language, Self::Live, Self::Cleanup, Self::Privacy, Self::About];

    fn glyph(self) -> char {
        match self {
            Self::Look => '\u{E790}',
            Self::Language => '\u{F2B7}',
            Self::Live => '\u{E9D9}',
            Self::Cleanup => '\u{E74D}',
            Self::Privacy => '\u{E72E}',
            Self::About => '\u{E946}',
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Look => tr("Appearance", "Aspecto"),
            Self::Language => tr("Language", "Idioma"),
            Self::Live => tr("Live data", "Datos en vivo"),
            Self::Cleanup => tr("Cleanup", "Limpieza"),
            Self::Privacy => tr("Privacy", "Privacidad"),
            Self::About => tr("About", "Acerca de"),
        }
    }
    fn desc(self) -> &'static str {
        match self {
            Self::Look => tr("Theme and background of the window", "Tema y fondo de la ventana"),
            Self::Language => "English, Español",
            Self::Live => tr("How often the PC is read", "Cada cuánto se lee el PC"),
            Self::Cleanup => tr("Which temporary files count as old", "Qué archivos temporales se consideran antiguos"),
            Self::Privacy => tr("What is kept, and where", "Qué se guarda y dónde"),
            Self::About => tr("Version and source code", "Versión y código fuente"),
        }
    }
}

const REPOSITORY: &str = "https://github.com/iagoesteevezz/rustyManager";

impl App {
    pub(super) fn settings(&mut self, ui: &mut Ui, c: &mut Col) {
        for part in Part::ALL {
            if cards::link_card(ui, c, Card { glyph: Some(part.glyph()), title: part.title(), desc: part.desc(), control: 0. }, '\u{E76C}') {
                self.go(ui, Page::Settings(Some(part)));
            }
        }
    }

    pub(super) fn part(&mut self, ui: &mut Ui, c: &mut Col, part: Part) {
        let now = self.settings.clone();
        match part {
            Part::Look => {
                const THEMES: [Mode; 3] = [Mode::System, Mode::Light, Mode::Dark];
                let what = Card { glyph: Some('\u{E793}'), title: tr("Theme", "Tema"), desc: tr("Windows' own follows the colors you chose in Windows.", "El de Windows sigue los colores que elegiste en Windows."), control: 0. };
                let names = [tr("Windows' own", "El de Windows"), tr("Light", "Claro"), tr("Dark", "Oscuro")];
                if let Some(i) = cards::choice(ui, c, what, &names, THEMES.iter().position(|t| *t == now.theme).unwrap_or(0)) {
                    self.change(|s| s.theme = THEMES[i]);
                }
                const MATERIALS: [Material; 4] = [Material::Mica, Material::MicaAlt, Material::Acrylic, Material::Solid];
                let what = Card { glyph: Some('\u{E81E}'), title: tr("Background", "Fondo"), desc: tr("Mica takes the color of your wallpaper; acrylic lets what is behind show through.", "Mica toma el color del fondo de escritorio; el acrílico deja ver lo que hay detrás."), control: 0. };
                let names = ["Mica", "Mica Alt", tr("Acrylic", "Acrílico"), tr("Solid", "Liso")];
                if let Some(i) = cards::choice(ui, c, what, &names, MATERIALS.iter().position(|m| *m == now.material).unwrap_or(0)) {
                    self.change(|s| s.material = MATERIALS[i]);
                }
                c.y += 10.;
                cards::note(ui, c, tr("The accent color, the size of the text, animations and high contrast are the ones set in Windows.", "El color de énfasis, el tamaño del texto, las animaciones y el contraste alto son los de Windows."));
            }
            Part::Language => {
                const LANGS: [Lang; 3] = [Lang::English, Lang::Spanish, Lang::System];
                let what = Card { glyph: Some('\u{F2B7}'), title: tr("Language of RustyManager", "Idioma de RustyManager"), ..Default::default() };
                let names = ["English", "Español", tr("Windows' own", "El de Windows")];
                if let Some(i) = cards::choice(ui, c, what, &names, LANGS.iter().position(|l| *l == now.lang).unwrap_or(0)) {
                    self.change(|s| s.lang = LANGS[i]);
                }
            }
            Part::Live => {
                let names = PACES.map(|n| count(n as usize, ("second", "segundo"), ("seconds", "segundos")));
                let what = Card { glyph: Some('\u{E916}'), title: tr("Read every", "Leer cada"), desc: tr("For Overview. The list of processes is read every 2 seconds at most.", "Para el Resumen. La lista de procesos se lee cada 2 segundos como mucho."), control: 0. };
                if let Some(i) = cards::choice(ui, c, what, &names.each_ref().map(|s| s.as_str()), PACES.iter().position(|p| *p == now.pace).unwrap_or(0)) {
                    self.change(|s| s.pace = PACES[i]);
                }
                c.y += 10.;
                cards::note(ui, c, tr("The PC is only read while the window can be seen. Minimized or behind another window, it reads nothing; closed, nothing of it is left running.", "El PC solo se lee mientras se ve la ventana. Minimizada o detrás de otra, no lee nada; cerrada, no queda nada en marcha."));
            }
            Part::Cleanup => {
                let names = AGES.map(|n| count(n as usize, ("day", "día"), ("days", "días")));
                let what = Card { glyph: Some('\u{E823}'), title: tr("Offer temporary files untouched for", "Ofrecer archivos temporales sin tocar desde hace"), desc: tr("More recent ones may still be needed, so they are never offered.", "Los más recientes pueden hacer falta todavía, así que nunca se ofrecen."), control: 0. };
                if let Some(i) = cards::choice(ui, c, what, &names.each_ref().map(|s| s.as_str()), AGES.iter().position(|a| *a == now.temp_days).unwrap_or(0)) {
                    self.change(|s| s.temp_days = AGES[i]);
                    // What was found was for the other choice.
                    self.cleanup.stop();
                    self.cleanup = Default::default();
                }
            }
            Part::Privacy => {
                cards::note(ui, c, tr("RustyManager does not connect to the Internet and does not collect anything. Only these choices are kept, in a folder of yours:", "RustyManager no se conecta a Internet ni recopila nada. Solo se guardan estas opciones, en una carpeta tuya:"));
                let dir = self.world.dir.display().to_string();
                if cards::link_card(ui, c, Card { glyph: Some('\u{E8B7}'), title: tr("Open its folder", "Abrir su carpeta"), desc: &dir, control: 0. }, '\u{E8A7}') {
                    // It is made the first time something is saved.
                    let _ = std::fs::create_dir_all(Path::new(&dir));
                    super::open(&dir);
                }
            }
            Part::About => {
                let version = format!("{} {}", tr("Version", "Versión"), env!("CARGO_PKG_VERSION"));
                cards::card(ui, c, &Card { glyph: Some('\u{E946}'), title: "RustyManager", desc: &version, control: 0. });
                ui.label = Default::default();
                if cards::link_card(ui, c, Card { glyph: Some('\u{E943}'), title: tr("Source code", "Código fuente"), desc: REPOSITORY, control: 0. }, '\u{E8A7}') {
                    super::open(REPOSITORY);
                }
                c.y += 10.;
                cards::note(ui, c, tr("Not affiliated with Microsoft. Windows is a trademark of Microsoft.", "Sin relación con Microsoft. Windows es una marca de Microsoft."));
            }
        }
    }
}
