//! Large, duplicate and downloaded files, and what fills the disk.
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Places {
    /// The disk to measure, such as "C:\\".
    pub disk: PathBuf,
    /// The user's folder.
    pub home: PathBuf,
    pub downloads: PathBuf,
}

impl Places {
    #[cfg(not(test))]
    pub fn real() -> Option<Self> {
        None
    }
    /// A folder that stands for the PC.
    pub fn inside(dir: &Path) -> Self {
        Self { disk: dir.into(), home: dir.join("home"), downloads: dir.join("home").join("Downloads") }
    }
}
