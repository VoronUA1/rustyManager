//! What starts with Windows. Nothing is ever removed: an entry is switched off with the same mark as Task
//! Manager's, so it can be switched on again, here or there.
use std::{io, path::PathBuf};
use windows::Win32::System::Registry::HKEY;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Source {
    /// `Run` of the user.
    UserRun,
    /// `Run` of the computer, for 64-bit programs. Changing it needs an administrator.
    MachineRun,
    /// The same for 32-bit programs.
    MachineRun32,
    /// Startup folder of the user.
    UserFolder,
    /// Startup folder of the computer. Changing it needs an administrator.
    MachineFolder,
    /// A Store app; Windows decides, so it is only shown.
    Package,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub source: Source,
    /// Name of the value or of the file; for a package, "FAMILY\\TASK".
    pub id: String,
    /// What to show: `id` without extension, or the name of the app.
    pub name: String,
    /// The command as it is written; empty for a package.
    pub command: String,
    /// The program it starts, if it could be told and exists.
    pub program: Option<PathBuf>,
    pub on: bool,
}

/// A registry key and what hangs from it in place of the real one.
#[derive(Clone)]
pub struct Hive {
    pub key: HKEY,
    /// "" for the real one; for tests, a path inside a private file.
    pub under: String,
}

// Registry keys can be used from any thread.
unsafe impl Send for Hive {}

/// Where to look. `Roots::real` does not exist in tests.
#[derive(Clone)]
pub struct Roots {
    pub user: Hive,
    pub machine: Hive,
    pub user_folder: PathBuf,
    pub machine_folder: PathBuf,
}

/// Sorted by name.
pub fn list(_roots: &Roots) -> Vec<Entry> {
    vec![]
}

impl Source {
    pub fn needs_admin(self) -> bool {
        matches!(self, Self::MachineRun | Self::MachineRun32 | Self::MachineFolder)
    }
    /// The word for the command line.
    pub fn word(self) -> &'static str {
        match self {
            Self::UserRun => "user-run",
            Self::MachineRun => "machine-run",
            Self::MachineRun32 => "machine-run32",
            Self::UserFolder => "user-folder",
            Self::MachineFolder => "machine-folder",
            Self::Package => "package",
        }
    }
    pub fn from_word(word: &str) -> Option<Self> {
        [Self::UserRun, Self::MachineRun, Self::MachineRun32, Self::UserFolder, Self::MachineFolder].into_iter().find(|s| s.word() == word)
    }
}

/// Switches an entry that exists on or off. Fails for a package, and with `PermissionDenied` without the rights it needs.
pub fn set(_roots: &Roots, _source: Source, _id: &str, _on: bool) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
