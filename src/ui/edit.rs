//! Text being edited: contents, selection and undo. It knows nothing about how it is drawn.
use std::ops::Range;

#[derive(Default)]
pub struct Edit {
    /// UTF-16, like everything DirectWrite and the clipboard speak. Lines end in `\n`.
    pub text: Vec<u16>,
    pub caret: usize,
    /// Other end of the selection.
    pub anchor: usize,
    undo: Vec<(Vec<u16>, usize)>,
    redo: Vec<(Vec<u16>, usize)>,
    /// Caret after the last typed character, so that a word is undone at once.
    typing: Option<usize>,
}

fn class(c: u16) -> u8 {
    match char::from_u32(c as u32) {
        Some(c) if c.is_whitespace() => 0,
        Some(c) if !c.is_alphanumeric() && c != '_' => 1,
        _ => 2,
    }
}

impl Edit {
    pub fn new(text: &str) -> Self {
        let text: Vec<u16> = text.replace("\r\n", "\n").replace('\r', "\n").encode_utf16().collect();
        Self { caret: text.len(), anchor: text.len(), text, ..Default::default() }
    }
    pub fn string(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }
    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }
    pub fn selected(&self) -> String {
        String::from_utf16_lossy(&self.text[self.selection()])
    }
    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
    }
    pub fn move_to(&mut self, at: usize, extend: bool) {
        self.caret = at.min(self.text.len());
        if !extend {
            self.anchor = self.caret;
        }
        self.typing = None;
    }

    /// Position one character or word away. Never stops inside a surrogate pair.
    pub fn step(&self, from: usize, forward: bool, word: bool) -> usize {
        let (t, mut i) = (&self.text, from);
        if word && forward {
            let start = t.get(i).map(|c| class(*c));
            while i < t.len() && Some(class(t[i])) == start && start != Some(0) {
                i += 1;
            }
            while i < t.len() && class(t[i]) == 0 {
                i += 1;
            }
            return i;
        }
        if word {
            while i > 0 && class(t[i - 1]) == 0 {
                i -= 1;
            }
            let kind = i.checked_sub(1).map(|j| class(t[j]));
            while i > 0 && Some(class(t[i - 1])) == kind {
                i -= 1;
            }
            return i;
        }
        i = if forward { (i + 1).min(t.len()) } else { i.saturating_sub(1) };
        if t.get(i).is_some_and(|c| (0xDC00..0xE000).contains(c)) {
            i = if forward { i + 1 } else { i.saturating_sub(1) };
        }
        i
    }
    /// Left and right arrows: without Shift a selection collapses to its edge.
    pub fn arrow(&mut self, forward: bool, word: bool, extend: bool) {
        let s = self.selection();
        let to = match (s.is_empty() || extend, forward) {
            (true, _) => self.step(self.caret, forward, word),
            (_, true) => s.end,
            (_, false) => s.start,
        };
        self.move_to(to, extend);
    }
    /// Start and end of the line (of text, not of screen) at `at`.
    pub fn line(&self, at: usize) -> Range<usize> {
        let start = self.text[..at].iter().rposition(|c| *c == 10).map_or(0, |i| i + 1);
        start..self.text[at..].iter().position(|c| *c == 10).map_or(self.text.len(), |i| at + i)
    }
    pub fn select_word(&mut self, at: usize) {
        let at = at.min(self.text.len().saturating_sub(1));
        let Some(kind) = self.text.get(at).map(|c| class(*c)) else { return };
        let start = self.text[..at].iter().rposition(|c| class(*c) != kind).map_or(0, |i| i + 1);
        let end = self.text[at..].iter().position(|c| class(*c) != kind).map_or(self.text.len(), |i| at + i);
        (self.anchor, self.caret) = (start, end);
    }

    pub fn insert(&mut self, new: &[u16]) {
        let s = self.selection();
        let typed = new.len() == 1 && s.is_empty() && class(new[0]) != 0;
        if !(typed && self.typing == Some(self.caret)) {
            self.undo.push((self.text.clone(), self.caret));
        }
        self.redo.clear();
        self.text.splice(s.clone(), new.iter().copied());
        self.move_to(s.start + new.len(), false);
        self.typing = typed.then_some(self.caret);
    }
    pub fn erase(&mut self, forward: bool, word: bool) {
        if self.selection().is_empty() {
            self.anchor = self.step(self.caret, forward, word);
        }
        if !self.selection().is_empty() {
            self.insert(&[]);
        }
    }
    pub fn undo(&mut self, again: bool) {
        let (from, to) = if again { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        if let Some((text, caret)) = from.pop() {
            to.push((std::mem::replace(&mut self.text, text), self.caret));
            self.move_to(caret, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn moves_by_character_and_word() {
        let mut e = Edit::new("foo.exe  bár 😀x");
        e.move_to(0, false);
        let stops: Vec<usize> = std::iter::successors(Some(0), |i| Some(e.step(*i, true, true)).filter(|n| n != i)).collect();
        assert_eq!(stops, [0, 3, 4, 9, 13, 16]);
        assert_eq!(e.step(9, false, true), 4);
        // The emoji takes two units and is crossed at once.
        assert_eq!((e.step(13, true, false), e.step(15, false, false)), (15, 13));
        e.arrow(true, true, true);
        assert_eq!(e.selected(), "foo");
        e.arrow(false, false, false);
        assert_eq!((e.caret, e.anchor), (0, 0));
    }

    #[test]
    fn edits_and_undoes() {
        let mut e = Edit::new("a\r\nb\rc");
        assert_eq!(e.string(), "a\nb\nc");
        assert_eq!((e.line(0), e.line(2), e.line(5)), (0..1, 2..3, 4..5));
        for c in w("xyz") {
            e.insert(&[c]);
        }
        assert_eq!(e.string(), "a\nb\ncxyz");
        e.undo(false);
        assert_eq!(e.string(), "a\nb\nc");
        e.undo(true);
        assert_eq!((e.string().as_str(), e.caret), ("a\nb\ncxyz", 8));
        e.move_to(8, false);
        e.erase(false, true);
        assert_eq!(e.string(), "a\nb\n");
        e.select_all();
        e.insert(&w("ñ"));
        assert_eq!((e.string().as_str(), e.caret, e.anchor), ("ñ", 1, 1));
        e.erase(true, false);
        assert_eq!(e.string(), "ñ");
    }

    #[test]
    fn double_click_takes_the_word() {
        let mut e = Edit::new("one two.exe");
        e.select_word(5);
        assert_eq!(e.selected(), "two");
        e.select_word(99);
        assert_eq!(e.selected(), "exe");
        Edit::new("").select_word(0);
    }
}
