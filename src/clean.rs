//! Finds files that can be removed and, apart, removes the ones chosen. The places are a closed list, and the
//! folders they hang from always come from outside: `Places::real` does not exist in tests.
use std::{path::PathBuf, sync::atomic::{AtomicBool, AtomicUsize}};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Browser {
    Edge,
    Chrome,
    Brave,
    Vivaldi,
    Opera,
    Firefox,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Temp,
    CrashReports,
    ShaderCache,
    BrowserCache(Browser),
    RecycleBin,
}

/// Items and bytes in the Recycle Bin.
pub type BinState = (u64, u64);

#[derive(Clone, Copy)]
pub struct Bin {
    pub look: fn() -> Option<BinState>,
    /// Whether it worked.
    pub empty: fn() -> bool,
}

#[derive(Clone)]
pub struct Places {
    /// The user's Local AppData.
    pub local: PathBuf,
    /// None if the Recycle Bin must not be touched.
    pub bin: Option<Bin>,
    /// Names of the programs that are running, in lower case ("chrome.exe").
    pub running: fn() -> Vec<String>,
}

/// One file as it was when it was found.
#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    /// Which of `Group::roots` it hangs from, and the path from there.
    pub root: usize,
    pub path: PathBuf,
    pub size: u64,
    /// Last write, as Windows counts it.
    pub written: u64,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Group {
    pub kind: Kind,
    /// Resolved, without links.
    pub roots: Vec<PathBuf>,
    /// The largest first. Empty for the Recycle Bin.
    pub files: Vec<Found>,
    /// Files, or things in the Recycle Bin.
    pub count: usize,
    pub bytes: u64,
    /// Its browser is open, so it cannot be cleaned now.
    pub busy: bool,
}

/// Shared with the window while it works.
#[derive(Default)]
pub struct Progress {
    pub stop: AtomicBool,
    pub files: AtomicUsize,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Outcome {
    pub removed: usize,
    pub freed: u64,
    /// Another program was using them.
    pub in_use: usize,
    /// They changed since the analysis, or are not where they were.
    pub changed: usize,
    pub failed: usize,
}

/// Looks and changes nothing. Groups with nothing in them are left out.
pub fn analyze(_places: &Places, _temp_days: u32, _progress: &Progress) -> Vec<Group> {
    vec![]
}

/// Removes exactly the files listed in `groups`, checking each one again first.
pub fn clean(_places: &Places, _groups: &[Group], _progress: &Progress) -> Outcome {
    Default::default()
}
