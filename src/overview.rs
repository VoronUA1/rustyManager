//! What Overview shows: processor, memory and disks. Reads only when asked and never writes.
use crate::sys::{from_wide, log_err, wide};
use windows::{
    Win32::{
        Foundation::FILETIME,
        Storage::FileSystem::*,
        System::{Diagnostics::Debug::*, Registry::*, SystemInformation::*, Threading::*},
    },
    core::{PCWSTR, w},
};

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
pub struct Sampler {
    /// Idle and total processor time, in 100 ns.
    previous: Option<(u64, u64)>,
}

impl Sampler {
    pub fn read(&mut self) -> Reading {
        let times = processor_times();
        let cpu = self.previous.zip(times).and_then(|(was, is)| cpu_share(is.0.saturating_sub(was.0), is.1.saturating_sub(was.1)));
        self.previous = times;
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        log_err("memory", unsafe { GlobalMemoryStatusEx(&mut memory) });
        Reading {
            cpu,
            memory_used: memory.ullTotalPhys.saturating_sub(memory.ullAvailPhys),
            memory_total: memory.ullTotalPhys,
            disks: disks(),
            uptime: unsafe { GetTickCount64() } / 1000,
        }
    }
}

fn processor_times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = Default::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    // Kernel time already includes idle time.
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

fn cpu_share(idle: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| (1.0 - idle as f64 / total as f64).clamp(0.0, 1.0) as f32)
}

fn disks() -> Vec<Disk> {
    const DRIVE_FIXED: u32 = 3;
    let mut windows = [0u16; 260];
    unsafe { GetSystemWindowsDirectoryW(Some(&mut windows)) };
    let system = from_wide(&windows).chars().next().map(|c| c.to_ascii_uppercase());
    let mut mode = THREAD_ERROR_MODE::default();
    // A sleeping or missing disk must fail quietly instead of showing a dialog.
    let quiet = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&mut mode)) }.is_ok();
    let mask = unsafe { GetLogicalDrives() };
    let mut disks: Vec<Disk> = ('A'..='Z')
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .filter_map(|(_, c)| {
            let root = wide(&format!("{c}:\\"));
            let root = PCWSTR(root.as_ptr());
            if unsafe { GetDriveTypeW(root) } != DRIVE_FIXED {
                return None;
            }
            let (mut free, mut total) = (0, 0);
            unsafe { GetDiskFreeSpaceExW(root, Some(&mut free), Some(&mut total), None) }.ok()?;
            let mut label = [0u16; 261];
            let _ = unsafe { GetVolumeInformationW(root, Some(&mut label), None, None, None, None) };
            Some(Disk { letter: format!("{c}:"), label: from_wide(&label), total, free, system: Some(c) == system })
        })
        .collect();
    if quiet {
        let _ = unsafe { SetThreadErrorMode(mode, None) };
    }
    disks.sort_by_key(|d| !d.system);
    disks
}

pub fn about() -> About {
    const VERSION: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let cpu = text(w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"), w!("ProcessorNameString"));
    About {
        cpu: tidy(&cpu),
        threads: unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) },
        windows: windows_name(
            &text(VERSION, w!("ProductName")),
            &text(VERSION, w!("DisplayVersion")),
            &text(VERSION, w!("CurrentBuildNumber")),
            number(VERSION, w!("UBR")),
        ),
    }
}

/// A text of HKEY_LOCAL_MACHINE; empty if it is not there.
fn text(key: PCWSTR, name: PCWSTR) -> String {
    let mut buf = [0u16; 256];
    let mut size = size_of_val(&buf) as u32;
    let read = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
    if read.is_ok() { from_wide(&buf) } else { String::new() }
}

fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of_val(&value) as u32;
    let read = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
    read.is_ok().then_some(value)
}

fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn windows_name(product: &str, version: &str, build: &str, ubr: Option<u32>) -> String {
    // The registry still says "Windows 10" on Windows 11.
    let product = match build.parse::<u32>() {
        Ok(n) if n >= 22000 => product.replacen("Windows 10", "Windows 11", 1),
        _ => product.into(),
    };
    let build = match ubr {
        _ if build.is_empty() => String::new(),
        Some(ubr) => format!("({build}.{ubr})"),
        None => format!("({build})"),
    };
    tidy(&format!("{product} {version} {build}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor_share() {
        assert_eq!(cpu_share(75, 100), Some(0.25));
        assert_eq!(cpu_share(100, 100), Some(0.0));
        assert_eq!(cpu_share(120, 100), Some(0.0));
        assert_eq!(cpu_share(0, 100), Some(1.0));
        assert_eq!(cpu_share(0, 0), None);
    }

    #[test]
    fn names() {
        assert_eq!(tidy("  AMD   Ryzen 5  "), "AMD Ryzen 5");
        assert_eq!(windows_name("Windows 10 Pro", "25H2", "26200", Some(1234)), "Windows 11 Pro 25H2 (26200.1234)");
        assert_eq!(windows_name("Windows 10 Pro", "22H2", "19045", Some(1)), "Windows 10 Pro 22H2 (19045.1)");
        assert_eq!(windows_name("Windows 10 Home", "", "22000", None), "Windows 11 Home (22000)");
        assert_eq!(windows_name("", "25H2", "", Some(1)), "25H2");
        assert_eq!(windows_name("", "", "", None), "");
    }

    #[test]
    fn real_reading_is_sane_and_fast() {
        let mut sampler = Sampler::default();
        let first = sampler.read();
        assert_eq!(first.cpu, None);
        assert!(first.memory_total > 0 && first.memory_used <= first.memory_total);
        assert!(first.disks.first().is_some_and(|d| d.system));
        assert!(first.disks.iter().all(|d| d.free <= d.total));
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(sampler.read().cpu.is_some_and(|c| (0.0..=1.0).contains(&c)));

        let start = std::time::Instant::now();
        for _ in 0..10 {
            sampler.read();
        }
        println!("ten readings: {:?}, disks: {}", start.elapsed(), first.disks.len());

        let about = about();
        assert!(!about.cpu.is_empty() && about.threads > 0 && about.windows.starts_with("Windows"));
        println!("{about:?}");
    }
}
