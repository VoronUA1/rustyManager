//! What Overview shows: processor, memory and disks. Reads only when asked and never writes.

/// One fixed disk.
#[derive(Clone, PartialEq, Debug)]
pub struct Disk {
    /// "C:"
    pub letter: String,
    /// The name the user gave it; may be empty.
    pub label: String,
    pub total: u64,
    /// What the user can still fill.
    pub free: u64,
    /// Windows is on it.
    pub system: bool,
}

/// What does not change while the window is open.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct About {
    /// "AMD Ryzen 5 7600X 6-Core Processor", trimmed.
    pub cpu: String,
    /// Logical processors.
    pub threads: u32,
    /// "Windows 11 Pro 25H2 (26200.1234)"
    pub windows: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Reading {
    /// 0 to 1 since the previous reading; None the first time.
    pub cpu: Option<f32>,
    /// Bytes.
    pub memory_used: u64,
    pub memory_total: u64,
    /// The disk with Windows goes first.
    pub disks: Vec<Disk>,
    /// Seconds since Windows started.
    pub uptime: u64,
}

/// Remembers the previous processor times.
#[derive(Default)]
pub struct Sampler {}

impl Sampler {
    pub fn read(&mut self) -> Reading {
        Default::default()
    }
}

pub fn about() -> About {
    Default::default()
}
