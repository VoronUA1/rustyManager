//! Health check: everything worth a look, in one list to choose from.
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
    pub(super) fn health(&mut self, _ui: &mut Ui, _c: &mut Col) {}
}
