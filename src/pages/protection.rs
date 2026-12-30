//! Protection: Windows Security, updates, drivers, the network and the rest of what keeps the PC safe.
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
    pub(super) fn protection(&mut self, _ui: &mut Ui, _c: &mut Col) {}

    pub(super) fn network(&mut self, _ui: &mut Ui, _c: &mut Col) {}

    pub(super) fn drivers(&mut self, _ui: &mut Ui, _c: &mut Col) {}
}
