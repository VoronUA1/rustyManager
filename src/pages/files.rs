//! The window of files: what fills the disk, and downloaded, large and duplicate files.
use super::*;

pub struct FilesWindow {}

impl FilesWindow {
    pub fn new(_world: World, _page: Page, _logo: Option<Image>) -> Self {
        Self {}
    }
}

impl View for FilesWindow {
    fn view(&mut self, _ui: &mut Ui) {}
}
