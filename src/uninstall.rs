//! Installed apps, their uninstallers and what they leave behind.
use std::path::Path;

#[derive(Clone)]
pub struct Places {}

impl Places {
    #[cfg(not(test))]
    pub fn real() -> Option<Self> {
        None
    }
    /// A folder that stands for the PC, and a private registry inside.
    pub fn inside(_dir: &Path, _registry: &crate::startup::Hive) -> Self {
        Self {}
    }
}
