//! Tools: quick ways to what Windows already has, and the bar over the desktop.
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
    pub(super) fn tools(&mut self, _ui: &mut Ui, _c: &mut Col) {}
}
