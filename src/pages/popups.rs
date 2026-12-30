//! Pop-ups: which windows of other apps are closed as they appear.
use super::*;

#[derive(Default)]
pub struct State {}

#[cfg(test)]
impl State {
    /// Made-up data for the pictures and for checking that everything fits.
    pub fn sample() -> Self {
        Self::default()
    }
}

impl App {
    pub(super) fn popups(&mut self, _ui: &mut Ui, _c: &mut Col) {}
}
