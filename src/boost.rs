//! Boost: removes old temporary files and asks Windows to take back memory that the user's programs are not using.
use crate::{clean::{self, Kind, Places, Progress}, procs};
use std::path::Path;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Done {
    /// Bytes of temporary files removed.
    pub files: u64,
    /// Bytes of memory that programs gave back. Windows brings back what they need again.
    pub memory: u64,
}

/// Bytes of temporary files that could go. Reads the disk.
pub fn temporary(places: &Places, days: u32) -> u64 {
    clean::analyze_only(places, days, &[Kind::Temp], &Progress::default()).iter().map(|g| g.bytes).sum()
}

/// `only_under` limits the memory part to programs inside a folder, for trying things out.
pub fn run(places: &Places, days: u32, only_under: Option<&Path>) -> Done {
    let progress = Progress::default();
    let groups = clean::analyze_only(places, days, &[Kind::Temp], &progress);
    Done { files: clean::clean(places, &groups, &progress).freed, memory: procs::trim(only_under) }
}
