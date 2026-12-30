//! What works while no window is open, only if the user asked for it: closing pop-ups, counting how long apps are
//! used, and telling about downloaded documents and leftovers.
use crate::{pages::World, settings::Settings};
use std::path::PathBuf;

/// Something to tell the user.
#[derive(Clone, PartialEq, Debug)]
pub enum News {
    /// A document finished downloading.
    Document(PathBuf),
    /// An app was uninstalled and left things behind.
    Leftovers(String),
}

impl News {
    /// Title and text of the notification.
    pub fn words(&self) -> (String, String) {
        todo!()
    }
    /// What clicking the notification does.
    pub fn open(&self, _world: &World) {}
}

/// Lives on the thread of the tray icon, which has a message loop. Dropping it stops everything.
pub struct Watch;

impl Watch {
    /// Starts what `settings` says. `tell` may be called from any thread.
    pub fn start(_world: &World, _settings: &Settings, _tell: impl Fn(News) + Send + Clone + 'static) -> Self {
        Self
    }
}
