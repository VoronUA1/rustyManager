//! What is running, gathered by program, and how to close it. Windows' own processes, services and other
//! people's are never offered.
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    /// Has a window.
    App,
    Background,
    /// Windows, its services and what belongs to other users. Never closed.
    Windows,
}

/// A process told from any later one with the same number.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Id {
    pub pid: u32,
    /// When it started, as Windows counts it.
    pub started: u64,
}

/// The processes of one program.
#[derive(Clone, PartialEq, Debug)]
pub struct Program {
    /// Its path in lower case, or its file name when the path cannot be known.
    pub key: String,
    /// The file name without its extension, until `details` tells a better one.
    pub name: String,
    pub path: Option<PathBuf>,
    pub section: Section,
    pub ids: Vec<Id>,
    /// Bytes only it uses (private working set).
    pub memory: u64,
    /// 0 to 1 of the whole processor since the previous list; 0 the first time.
    pub cpu: f32,
    /// Runs as administrator, so closing it from here is not possible.
    pub elevated: bool,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Details {
    /// The description its file has, such as "Google Chrome".
    pub name: Option<String>,
    /// Size and premultiplied ARGB pixels of its icon.
    pub icon: Option<((u32, u32), Vec<u32>)>,
}

/// Remembers the previous processor times, and the paths already known.
#[derive(Default)]
pub struct Lister {}

impl Lister {
    pub fn list(&mut self) -> Vec<Program> {
        vec![]
    }
}

/// Reads the program's file, so it is for another thread. `size` is the side of the icon in pixels.
pub fn details(_path: &std::path::Path, _size: u32) -> Details {
    Default::default()
}

/// Names of the programs that are running, in lower case ("chrome.exe").
pub fn running() -> Vec<String> {
    vec![]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// Like pressing the X of its windows: it can ask to save.
    Ask,
    /// At once, and what was not saved is lost.
    Force,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Closed {
    /// Asked, or ended.
    pub done: usize,
    /// It was over already.
    pub gone: usize,
    /// Protected, or Windows did not allow it.
    pub refused: usize,
}

/// Closes these processes. `only_under` limits it to programs inside a folder, for trying things out.
pub fn close(_ids: &[Id], _way: Way, _only_under: Option<&std::path::Path>) -> Closed {
    Default::default()
}
