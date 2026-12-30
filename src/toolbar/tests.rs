use super::*;
use crate::ui::theme::Theme;
use std::{cell::RefCell, rc::Rc};

const MAIN: Area = Area { x: 0, y: 0, w: 1000, h: 560 };

#[test]
fn the_bar_returns_to_its_place_or_to_the_top_of_the_main_screen() {
    let size = (200, 50);
    assert_eq!(place(None, size, None, MAIN), (400, 0));
    assert_eq!(place(Some((-500, 300)), size, Some(Area { x: -800, ..MAIN }), MAIN), (-600, 300));
    assert_eq!(place(Some((990, 900)), size, Some(MAIN), MAIN), (800, 510));
    // The screen it was on is gone.
    assert_eq!(place(Some((5000, 40)), size, None, MAIN), (400, 0));
    let dir = crate::sys::test_dir("toolbar-place");
    assert_eq!(saved_place(&dir), None);
    keep_place(&dir, (-500, 12)).unwrap();
    assert_eq!(saved_place(&dir), Some((-500, 12)));
    fs::write(dir.join("toolbar.json"), "{").unwrap();
    assert_eq!(saved_place(&dir), None);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_what_can_select_text_brings_the_small_bar() {
    let still = ((10, 10), 5000);
    assert!(selecting(None, still, (80, 10), 4, 500), "a drag");
    assert!(!selecting(None, still, (12, 10), 4, 500), "a click");
    assert!(selecting(Some(((11, 10), 4800)), still, (10, 10), 4, 500), "a double click");
    assert!(!selecting(Some(((11, 10), 100)), still, (10, 10), 4, 500), "two clicks apart in time");
    assert!(!selecting(Some(((300, 10), 4800)), still, (10, 10), 4, 500), "two clicks apart in place");
    assert!(near(&[100., 100., 50., 20.], (160, 125), 10.) && !near(&[100., 100., 50., 20.], (200, 110), 10.) && !near(&[], (0, 0), 10.));
    assert!(full_screen(MAIN, MAIN, false) && !full_screen(MAIN, MAIN, true) && !full_screen(Area { h: 500, ..MAIN }, MAIN, false));
    assert_eq!(by_pointer((500, 300), (100, 40), 10, MAIN), (510, 250));
    assert_eq!(by_pointer((990, 5), (100, 40), 10, MAIN), (900, 25));
}

#[test]
fn memory_is_read_only_while_the_bar_is_open() {
    thread_local!(static READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    crate::lang::set(crate::lang::Lang::English);
    let pressed = Rc::new(RefCell::new(vec![]));
    let to = pressed.clone();
    let memory = || {
        READS.set(READS.get() + 1);
        Some(63)
    };
    let mut bar = Desk::new(Box::new(move |a| to.borrow_mut().push(a)), memory, Box::new(|_| {}));
    let mut ui = Ui::new(Theme::plain(false, Argb::rgb(0))).unwrap();
    let pass = |ui: &mut Ui, bar: &mut Desk, now: f64| {
        ui.now = now;
        ui.size = bar.size(ui);
        ui.pass(bar);
    };
    pass(&mut ui, &mut bar, 1000.);
    assert_eq!((READS.get(), ui.size, ui.next_paint()), (0, HANDLE, None));
    bar.hover(2000., true);
    pass(&mut ui, &mut bar, 2000.);
    pass(&mut ui, &mut bar, 3000.);
    assert_eq!(READS.get(), 1);
    assert_eq!(ui.next_paint(), Some(7000.));
    pass(&mut ui, &mut bar, 7000.);
    assert_eq!(READS.get(), 2);
    for name in ["Capture part of the screen", "Read text on the screen", "Remove the bar (it is switched on again in Tools)"] {
        let id = ui.nodes.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("no {name}")).id;
        ui.click(&mut bar, id);
    }
    assert_eq!(*pressed.borrow(), [Act::Capture, Act::Text, Act::Off]);
    bar.hover(8000., false);
    pass(&mut ui, &mut bar, 9600.);
    assert_eq!((READS.get(), ui.size, ui.next_paint()), (2, HANDLE, None));
}
