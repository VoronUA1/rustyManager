use super::*;
use crate::ui::theme::{Mode, Theme};
use std::{cell::Cell, cell::RefCell};
fn com() {
    // Again on the same thread is fine.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

const SCREEN: Area = Area { x: 0, y: 0, w: 1000, h: 600 };

#[test]
fn a_rectangle_can_be_dragged_any_way_and_moved_with_keys() {
    let want = Area { x: 10, y: 20, w: 30, h: 40 };
    for (p, q) in [((10, 20), (40, 60)), ((40, 60), (10, 20)), ((40, 20), (10, 60))] {
        assert_eq!(Area::between(p, q, SCREEN), want);
    }
    assert_eq!(Area::between((-50, 590), (2000, 900), SCREEN), Area { x: 0, y: 590, w: 1000, h: 10 });
    assert_eq!(Area::middle(SCREEN), Area { x: 250, y: 150, w: 500, h: 300 });
    assert_eq!(want.nudge(VK_LEFT, false, 100, SCREEN), Area { x: 0, ..want });
    assert_eq!(want.nudge(VK_DOWN, false, 10, SCREEN), Area { y: 30, ..want });
    assert_eq!(want.nudge(VK_LEFT, true, 100, SCREEN), Area { w: 1, ..want });
    assert_eq!(want.nudge(VK_DOWN, true, 10_000, SCREEN), Area { h: 580, ..want });
}

#[test]
fn the_bar_stays_on_the_screen() {
    let size = (300, 60);
    assert_eq!(Area { x: 500, y: 100, w: 100, h: 100 }.beside(size, 8, SCREEN), (300, 208));
    // No room under it, then none above either.
    assert_eq!(Area { x: 0, y: 400, w: 100, h: 190 }.beside(size, 8, SCREEN), (0, 332));
    assert_eq!(SCREEN.beside(size, 8, SCREEN), (700, 532));
    // A second screen to the left.
    let left = Area { x: -800, y: 0, w: 800, h: 600 };
    assert_eq!(Area { x: -100, y: 10, w: 50, h: 50 }.beside(size, 8, left), (-350, 68));
}

fn sample_pic() -> Pic {
    Pic { w: 3, h: 2, px: (0..24).map(|i| if i % 4 == 3 { 255 } else { i * 9 }).collect() }
}

#[test]
fn a_picture_becomes_dib_and_png_without_loss() {
    com();
    let pic = sample_pic();
    let dib = pic.dib();
    assert_eq!(dib.len(), 40 + 24);
    assert_eq!((dib[4], dib[8], dib[14]), (3, 2, 32));
    // Bottom row first.
    assert_eq!(dib[40..52], pic.px[12..24]);
    assert_eq!(pic.crop(Area { x: 1, y: 1, w: 9, h: 9 }), Pic { w: 2, h: 1, px: pic.px[16..24].to_vec() });
    assert_eq!(pic.resize(3, 2), pic);
    assert_eq!(pic.resize(6, 4).px.len(), 96);
    let png = pic.png().unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    let back = unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let stream = SHCreateMemStream(Some(&png)).unwrap();
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).unwrap();
        let convert = factory.CreateFormatConverter().unwrap();
        convert.Initialize(&decoder.GetFrame(0).unwrap(), &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom).unwrap();
        let mut px = vec![0; pic.px.len()];
        convert.CopyPixels(std::ptr::null(), 12, &mut px).unwrap();
        px
    };
    assert_eq!(back, pic.px);
}

#[test]
fn a_saved_picture_never_replaces_another() {
    let dir = sys::test_dir("screenshots");
    let a = save_new(&dir.join("new"), "Shot", b"one").unwrap();
    let b = save_new(&dir.join("new"), "Shot", b"two").unwrap();
    assert_eq!(b.file_name().unwrap(), "Shot (2).png");
    assert_eq!((fs::read(a).unwrap(), fs::read(b).unwrap()), (b"one".to_vec(), b"two".to_vec()));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn addresses_carry_the_text_encoded_and_not_all_of_it() {
    assert_eq!(address("x?q=", " a b&c=1\né "), "x?q=a%20b%26c%3D1%0A%C3%A9");
    assert_eq!(address("", &"ñ".repeat(5000)).len(), SENT * 6);
}

fn words(rows: &[&[(f32, &str)]]) -> Vec<Word> {
    let word = |y: usize, x: f32, text: &str| Word { x, y: y as f32 * 30., w: text.len() as f32 * 8., h: 16., text: text.into() };
    rows.iter().enumerate().flat_map(|(y, r)| r.iter().map(move |(x, t)| word(y, *x, t))).collect()
}

#[test]
fn columns_are_told_from_sentences() {
    let price = words(&[&[(0., "Item"), (200., "Price")], &[(0., "Green"), (48., "tea"), (216., "3.5")], &[(0., "Bread"), (208., "12.0")]]);
    assert_eq!(table(price).unwrap(), "Item\tPrice\nGreen tea\t3.5\nBread\t12.0");
    let prose = words(&[&[(0., "Just"), (38., "some"), (76., "words")], &[(0., "and"), (30., "more")]]);
    assert_eq!(table(prose), None);
    // Gaps in places that do not line up.
    assert_eq!(table(words(&[&[(0., "a"), (100., "b")], &[(0., "a"), (300., "b")]])), None);
    assert_eq!(table(vec![]), None);
}

/// Text drawn in memory, black on white.
fn written(text: &str) -> Pic {
    let mut ui = Ui::new(Theme::plain(false, Argb::rgb(0x005FB8))).unwrap();
    let l = ui.text.layout(text, Style { size: 32. / text_scale(), ..BODY }, 600.);
    ui.size = (640., 100.);
    struct Text(Rc<Layout>);
    impl View for Text {
        fn view(&mut self, ui: &mut Ui) {
            ui.put(&self.0, 20., 20., Argb::rgb(0));
        }
    }
    ui.pass(&mut Text(l));
    drawn(&ui, Argb::rgb(0xFFFFFF), 1.)
}

fn drawn(ui: &Ui, back: Argb, scale: f32) -> Pic {
    let size = ((ui.size.0 * scale) as u32, (ui.size.1 * scale) as u32);
    let mut r = Renderer::offscreen(size).unwrap();
    r.draw(ui.layers(), back, scale).unwrap();
    let mut px = r.pixels().unwrap();
    px.chunks_mut(4).for_each(|p| p.swap(0, 2));
    Pic { w: size.0, h: size.1, px }
}

#[test]
fn text_in_a_picture_is_read() {
    com();
    match read_text(&written("Sample words 2026")).unwrap() {
        Some(text) => assert!(text.contains("Sample") && text.contains("2026"), "{text}"),
        None => eprintln!("skipped: no language for reading text is installed"),
    }
}

thread_local!(static OPENED: RefCell<Vec<String>> = const { RefCell::new(vec![]) });

fn result(reading: Reading, search: bool) -> Panelled {
    Panelled { reading, text: String::new(), search, theme: Mode::System, material: Material::Solid, open: |a| OPENED.with_borrow_mut(|o| o.push(a.into())) }
}

fn start(view: &mut dyn View, size: (f32, f32)) -> Ui {
    let mut ui = Ui::new(Theme::plain(false, Argb::rgb(0x005FB8))).unwrap();
    ui.clipboard = Clipboard::Local(String::new());
    ui.size = size;
    ui.now = 1000.;
    ui.pass(view);
    ui
}

fn press(ui: &mut Ui, view: &mut dyn View, name: &str) {
    let id = ui.nodes.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("no {name}")).id;
    ui.click(view, id);
}

#[test]
fn the_text_read_can_be_corrected_copied_and_only_sent_when_asked() {
    lang::set(lang::Lang::English);
    let (tx, rx) = std::sync::mpsc::channel();
    let mut view = result(Reading::Running(rx), false);
    let mut ui = start(&mut view, (560., 440.));
    tx.send(Ok(Some("one two".to_string()))).unwrap();
    ui.pass(&mut view);
    assert!(OPENED.with_borrow(|o| o.is_empty()));
    let id = ui.nodes.iter().find(|n| matches!(n.role, Role::Edit(_))).unwrap().id;
    ui.focus_to(&mut view, id, true);
    ui.set_value(&mut view, Ev::SetText(id, "one three".into()));
    press(&mut ui, &mut view, "Copy all");
    assert!(matches!(&ui.clipboard, Clipboard::Local(c) if c == "one three"));
    press(&mut ui, &mut view, "Search web");
    assert_eq!(OPENED.with_borrow(|o| o.clone()), ["https://duckduckgo.com/?q=one%20three"]);
    // Asked to search from the start.
    OPENED.with_borrow_mut(Vec::clear);
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Ok(Some("x".to_string()))).unwrap();
    start(&mut result(Reading::Running(rx), true), (560., 440.));
    assert_eq!(OPENED.with_borrow(|o| o.len()), 1);
}

#[test]
fn the_bar_saves_nothing_until_pressed_and_closes_after_saying_so() {
    lang::set(lang::Lang::English);
    let got = Rc::new(Cell::new(None));
    let to = got.clone();
    let said = Rc::new(RefCell::new(None));
    let mut bar = Bar { send: Box::new(move |a| to.set(Some(a))), said: said.clone(), closing: None, focused: false };
    let mut ui = start(&mut bar, (400., 70.));
    assert_eq!(got.get(), None);
    press(&mut ui, &mut bar, "Save the picture");
    assert_eq!(got.replace(None), Some(Act::Save));
    *said.borrow_mut() = Some(("Saved".into(), true));
    ui.pass(&mut bar);
    assert_eq!(got.get(), None);
    ui.now += 2000.;
    ui.pass(&mut bar);
    assert_eq!(got.get(), Some(Act::Close));
}

/// `cargo test capture -- --ignored` leaves pictures of the bars and the text window in `target/captures`.
#[test]
#[ignore = "writes pictures to look at"]
fn capture_bars() {
    com();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/captures");
    fs::create_dir_all(&dir).unwrap();
    for (language, code) in [(lang::Lang::English, "en"), (lang::Lang::Spanish, "es")] {
        lang::set(language);
        let dark = code == "es";
        let shoot = |name: &str, view: &mut dyn View, size: (f32, f32), over: bool| {
            let theme = if dark { Theme::plain(true, Argb::rgb(0x4CC2FF)) } else { Theme::plain(false, Argb::rgb(0x005FB8)) };
            let back = if over { theme.flyout.solid() } else { theme.back };
            let mut ui = Ui::new(theme).unwrap();
            ui.mode = Mode::System;
            ui.size = size;
            ui.now = 1000.;
            ui.pass(view);
            assert!(ui.cut.is_empty(), "{name}: {:?}", ui.cut);
            fs::write(dir.join(format!("{name}-{code}.png")), drawn(&ui, back, 1.5).png().unwrap()).unwrap();
        };
        let mut measure = Ui::new(Theme::plain(false, Argb::rgb(0))).unwrap();
        measure.now = 1000.;
        let mut bar = Bar { send: Box::new(|_| {}), said: Default::default(), closing: None, focused: false };
        let size = bar.size(&mut measure);
        shoot("bar-capture", &mut bar, size, true);
        let mut selected = crate::toolbar::Selected { send: Box::new(|_| {}) };
        let size = selected.size(&mut measure);
        shoot("bar-selected", &mut selected, size, true);
        let mut desk = crate::toolbar::Desk::new(Box::new(|_| {}), || Some(63), Box::new(|_| {}));
        let size = desk.size(&mut measure);
        shoot("bar-handle", &mut desk, size, true);
        desk.hover(1000., true);
        let size = desk.size(&mut measure);
        shoot("bar-desktop", &mut desk, size, true);
        for (name, size) in [("text", (560., 440.)), ("text-small", (420., 340.))] {
            let mut view = result(Reading::Done(Ok(Some(String::new()))), false);
            view.text = "Item\tPrice\nGreen tea\t3.5\nBread\t12.0\nAn invented line that is long enough to wrap onto the next one in this window.".into();
            shoot(name, &mut view, size, false);
        }
    }
}
