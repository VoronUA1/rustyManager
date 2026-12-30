//! Windows Security, Windows Update, drivers and the network: mostly reading, and handing over to Windows.
use std::{
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
};

#[cfg(not(test))]
pub use real::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Health {
    Good,
    Poor,
    Paused,
    NotWatched,
}

#[derive(Clone, Debug, Default)]
pub struct Antivirus {
    pub health: Option<Health>,
    /// The ones registered with Windows Security, and whether each is on.
    pub products: Vec<(String, bool)>,
}

impl Antivirus {
    /// The antivirus in charge, if it is not Defender.
    pub fn other(&self) -> Option<&str> {
        if self.products.iter().any(|(name, on)| *on && name.contains("Defender")) {
            return None;
        }
        self.products.iter().find(|(name, on)| *on && !name.contains("Defender")).map(|p| p.0.as_str())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ScanEnd {
    Clean,
    /// Threats that are still there, or a scan that hit errors: Defender uses one code for both.
    Attention,
    Failed,
}

pub fn scan_result(code: Option<i32>, output: &str) -> ScanEnd {
    match code {
        Some(0) => ScanEnd::Clean,
        // The tool says so when it could not even scan.
        Some(2) if !output.contains("hr = 0x") => ScanEnd::Attention,
        _ => ScanEnd::Failed,
    }
}

/// Defender's command line tool: the newest platform, or the one that came with Windows.
pub fn mpcmdrun(program_data: &Path, program_files: &Path) -> Option<PathBuf> {
    let version = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().split(['.', '-']).map(|n| n.parse().unwrap_or(0)).collect::<Vec<u64>>();
    let platforms = std::fs::read_dir(program_data.join(r"Microsoft\Windows Defender\Platform"));
    platforms
        .into_iter()
        .flatten()
        .filter_map(|d| Some(d.ok()?.path()))
        .filter(|d| d.join("MpCmdRun.exe").is_file())
        .max_by_key(|d| version(d))
        .into_iter()
        .chain([program_files.join("Windows Defender")])
        .map(|d| d.join("MpCmdRun.exe"))
        .find(|exe| exe.is_file())
}

pub type Date = (i64, u32, u32);

/// Year, month and day of a count of days since 1970.
fn civil(days: i64) -> Date {
    let z = days + 719_468;
    let (era, day) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
    let in_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * in_year + 2) / 153;
    let d = (in_year - (153 * month + 2) / 5 + 1) as u32;
    let m = if month < 10 { month + 3 } else { month - 9 } as u32;
    (year + era * 400 + (m <= 2) as i64, m, d)
}

/// The date of an automation `DATE`: days since the end of 1899. Zero means never.
pub fn ole_date(days: f64) -> Option<Date> {
    (days >= 1.).then(|| civil(days as i64 - 25_569))
}

/// The date of a `FILETIME`: hundreds of nanoseconds since 1601.
pub fn file_date(ticks: u64) -> Option<Date> {
    (ticks > 0).then(|| civil((ticks / 864_000_000_000) as i64 - 134_774))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Updates {
    pub last: Option<Date>,
    /// As of the last time Windows looked; nothing if it could not be told.
    pub pending: Option<usize>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Driver {
    pub name: String,
    pub provider: String,
    pub version: String,
    pub date: Option<Date>,
    pub class: String,
    /// The problem code of Device Manager; 0 if it works.
    pub problem: u32,
}

#[derive(Default)]
pub struct Drivers {
    pub problems: Vec<Driver>,
    /// Those not made by Microsoft, by class, each once with how many there are.
    pub classes: Vec<(String, Vec<(Driver, usize)>)>,
}

pub fn arrange(mut all: Vec<Driver>) -> Drivers {
    all.sort_by_cached_key(|d| (d.class.to_lowercase(), d.name.to_lowercase(), d.version.clone()));
    let problems = all.iter().filter(|d| d.problem != 0).cloned().collect();
    let mut classes: Vec<(String, Vec<(Driver, usize)>)> = vec![];
    for mut d in all {
        if d.provider.is_empty() || d.provider.to_lowercase().starts_with("microsoft") {
            continue;
        }
        d.problem = 0;
        if classes.last().is_none_or(|c| c.0 != d.class) {
            classes.push((d.class.clone(), vec![]));
        }
        let rows = &mut classes.last_mut().unwrap().1;
        match rows.iter_mut().find(|r| r.0 == d) {
            Some(row) => row.1 += 1,
            None => rows.push((d, 1)),
        }
    }
    Drivers { problems, classes }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Link {
    Wifi,
    Ethernet,
    Other,
}

#[derive(Clone, Debug)]
pub struct Adapter {
    pub name: String,
    pub kind: Link,
    pub up: bool,
    pub ips: Vec<IpAddr>,
    pub gateways: Vec<IpAddr>,
    pub dns: Vec<IpAddr>,
    /// Bits per second.
    pub speed: u64,
    /// Lower is preferred by Windows; 0 is the one its routes to the Internet use.
    pub metric: u32,
}

/// Whether the address is good for more than talking to the cable.
pub fn usable(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => !a.is_link_local() && !a.is_unspecified() && !a.is_loopback(),
        IpAddr::V6(a) => !a.is_unicast_link_local() && !a.is_unspecified() && !a.is_loopback(),
    }
}

/// The one that leads out: connected, with a gateway, and preferred by Windows.
pub fn pick(all: Vec<Adapter>) -> Option<Adapter> {
    all.into_iter().min_by_key(|a| (!a.up, a.gateways.is_empty(), !a.ips.iter().any(usable), a.metric))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Adapter,
    Address,
    Gateway,
    Names,
    Internet,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outcome {
    Passed,
    Failed,
    Skipped,
}

/// Goes through the steps. Without an adapter or an address there is no point in the rest.
pub fn check(adapter: Option<&Adapter>, ping: impl FnOnce(Ipv4Addr) -> bool, resolve: impl FnOnce() -> bool, internet: impl FnOnce() -> bool) -> Vec<(Step, Outcome)> {
    use Outcome::*;
    let done = |ok| if ok { Passed } else { Failed };
    let up = adapter.filter(|a| a.up);
    let addressed = up.filter(|a| a.ips.iter().any(usable));
    let mut all = vec![(Step::Adapter, done(up.is_some()))];
    all.push((Step::Address, if up.is_none() { Skipped } else { done(addressed.is_some()) }));
    let Some(a) = addressed else {
        all.extend([Step::Gateway, Step::Names, Step::Internet].map(|s| (s, Skipped)));
        return all;
    };
    let v4 = a.gateways.iter().find_map(|g| match g {
        IpAddr::V4(g) => Some(*g),
        _ => None,
    });
    let gateway = match v4 {
        Some(g) => done(ping(g)),
        None if a.gateways.is_empty() => Failed,
        None => Skipped,
    };
    all.extend([(Step::Gateway, gateway), (Step::Names, done(resolve())), (Step::Internet, done(internet()))]);
    all
}

/// Megabits per second.
pub fn mbps(bytes: u64, seconds: f64) -> f64 {
    if seconds > 0. { bytes as f64 * 8. / 1e6 / seconds } else { 0. }
}

/// The middle value, which one slow answer does not move.
pub fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

#[derive(Clone, Copy, Debug)]
pub struct Speed {
    pub latency_ms: f64,
    pub down: f64,
    pub up: f64,
}

/// The most the speed test moves each way, in bytes.
pub const DOWN_LIMIT: u64 = 40_000_000;
pub const UP_LIMIT: u64 = 16_000_000;

/// Takes a piece of what is left to move. False once it is all taken.
pub fn reserve(taken: &std::sync::atomic::AtomicU64, piece: u64, limit: u64) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    taken.try_update(Relaxed, Relaxed, |t| (t + piece <= limit).then_some(t + piece)).is_ok()
}

/// What the window reads while the speed test runs.
#[derive(Default)]
pub struct Progress {
    pub cancel: std::sync::atomic::AtomicBool,
    pub down: std::sync::atomic::AtomicU64,
    pub up: std::sync::atomic::AtomicU64,
}

// What reads or touches this PC. Tests do not have it.
#[cfg(not(test))]
mod real {
    use super::*;
    use crate::sys::{self, from_wide, wide};
    use std::{
        io::{Read, Write},
        net::{Ipv6Addr, TcpStream, ToSocketAddrs},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        sync::{
            OnceLock,
            atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        },
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            Devices::{DeviceAndDriverInstallation::*, Properties::*},
            Foundation::{DEVPROPKEY, VARIANT_FALSE},
            NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
            Networking::{NetworkListManager::*, WinHttp::*},
            System::{Com::*, SecurityCenter::*, UpdateAgent::*, Variant::*},
            UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW},
        },
        core::{BSTR, PCWSTR, PWSTR, w},
    };

    const NO_WINDOW: u32 = 0x0800_0000;

    fn com<T>(f: impl FnOnce() -> T) -> T {
        let started = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let out = f();
        if started {
            unsafe { CoUninitialize() };
        }
        out
    }

    pub fn antivirus() -> Antivirus {
        com(|| unsafe {
            let mut health = WSC_SECURITY_PROVIDER_HEALTH::default();
            let health = WscGetSecurityProviderHealth(WSC_SECURITY_PROVIDER_ANTIVIRUS.0 as u32, &mut health).ok().map(|()| match health {
                WSC_SECURITY_PROVIDER_HEALTH_GOOD => Health::Good,
                WSC_SECURITY_PROVIDER_HEALTH_POOR => Health::Poor,
                WSC_SECURITY_PROVIDER_HEALTH_SNOOZE => Health::Paused,
                _ => Health::NotWatched,
            });
            let products = || -> windows::core::Result<Vec<(String, bool)>> {
                let list: IWSCProductList = CoCreateInstance(&WSCProductList, None, CLSCTX_INPROC_SERVER)?;
                list.Initialize(WSC_SECURITY_PROVIDER_ANTIVIRUS)?;
                (0..list.Count()?).map(|i| list.get_Item(i as u32).and_then(|p| Ok((String::from_utf16_lossy(&p.ProductName()?), p.ProductState()? == WSC_SECURITY_PRODUCT_STATE_ON)))).collect()
            };
            Antivirus { health, products: products().unwrap_or_default() }
        })
    }

    pub fn defender() -> Option<PathBuf> {
        mpcmdrun(Path::new(&std::env::var_os("ProgramData")?), Path::new(&std::env::var_os("ProgramFiles")?))
    }

    /// A quick scan. Nothing if it was cancelled.
    pub fn scan(exe: &Path, cancel: &AtomicBool) -> Option<ScanEnd> {
        let run = |args: &[&str]| Command::new(exe).args(args).creation_flags(NO_WINDOW).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
        let mut child = match run(&["-Scan", "-ScanType", "1"]) {
            Ok(c) => c,
            Err(e) => {
                sys::log_err::<(), _>("start a Defender scan", Err(e));
                return Some(ScanEnd::Failed);
            }
        };
        loop {
            if cancel.load(Relaxed) {
                // Ending the tool does not stop the scan itself, so it is asked to.
                sys::log_err("cancel the scan", run(&["-Scan", "-Cancel"]).and_then(|mut c| c.wait()));
                sys::log_err("end the scan tool", child.kill().and_then(|()| child.wait()));
                return None;
            }
            match child.try_wait() {
                Ok(None) => std::thread::sleep(Duration::from_millis(200)),
                _ => break,
            }
        }
        Some(child.wait_with_output().map_or(ScanEnd::Failed, |o| scan_result(o.status.code(), &String::from_utf8_lossy(&o.stdout))))
    }

    pub fn updates() -> Updates {
        com(|| unsafe {
            let last = || -> windows::core::Result<Option<Date>> {
                let auto: IAutomaticUpdates2 = CoCreateInstance(&AutomaticUpdates, None, CLSCTX_INPROC_SERVER)?;
                let mut v = auto.Results()?.LastInstallationSuccessDate()?;
                let date = if v.Anonymous.Anonymous.vt == VT_DATE { ole_date(v.Anonymous.Anonymous.Anonymous.date) } else { None };
                let _ = VariantClear(&mut v);
                Ok(date)
            };
            let pending = || -> windows::core::Result<usize> {
                let session: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER)?;
                let searcher = session.CreateUpdateSearcher()?;
                // Only what Windows already knows: this does not go out to look.
                searcher.SetOnline(VARIANT_FALSE)?;
                Ok(searcher.Search(&BSTR::from("IsInstalled=0 and IsHidden=0 and Type='Software'"))?.Updates()?.Count()? as usize)
            };
            Updates { last: last().ok().flatten(), pending: pending().ok() }
        })
    }

    pub fn default_browser() -> Option<String> {
        let mut name = [0u16; 260];
        let mut len = name.len() as u32;
        unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_FRIENDLYAPPNAME, w!("http"), PCWSTR::null(), Some(PWSTR(name.as_mut_ptr())), &mut len) }.ok().ok()?;
        Some(from_wide(&name)).filter(|n| !n.is_empty())
    }

    /// What Windows itself says about reaching the Internet.
    pub fn online() -> Option<bool> {
        com(|| unsafe {
            let manager: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).ok()?;
            let c = manager.GetConnectivity().ok()?;
            Some(c.0 & (NLM_CONNECTIVITY_IPV4_INTERNET.0 | NLM_CONNECTIVITY_IPV6_INTERNET.0) != 0)
        })
    }

    unsafe fn ip(a: &windows::Win32::Networking::WinSock::SOCKET_ADDRESS) -> Option<IpAddr> {
        if a.lpSockaddr.is_null() {
            return None;
        }
        let b = unsafe { std::slice::from_raw_parts(a.lpSockaddr as *const u8, a.iSockaddrLength as usize) };
        // The family and then, for IPv4 after the port, for IPv6 after the port and the flow, the address.
        match b.first()? {
            2 => Some(Ipv4Addr::from(<[u8; 4]>::try_from(b.get(4..8)?).ok()?).into()),
            23 => Some(Ipv6Addr::from(<[u8; 16]>::try_from(b.get(8..24)?).ok()?).into()),
            _ => None,
        }
    }

    pub fn adapter() -> Option<Adapter> {
        const LOOPBACK: u32 = 24;
        const TUNNEL: u32 = 131;
        let mut len = 16 << 10;
        // Aligned for the structures that go in it.
        let mut buffer;
        let mut tries = 0;
        loop {
            buffer = vec![0u64; len as usize / 8 + 1];
            let e = unsafe { GetAdaptersAddresses(0, GAA_FLAG_INCLUDE_GATEWAYS, None, Some(buffer.as_mut_ptr().cast()), &mut len) };
            tries += 1;
            match e {
                0 => break,
                // ERROR_BUFFER_OVERFLOW: `len` says how much is needed.
                111 if tries < 4 => {}
                _ => return None,
            }
        }
        // A VPN can have the lowest metric and not be the way out. This reads the routes and sends nothing.
        let mut way_out = 0;
        let known = unsafe { GetBestInterface(u32::from_ne_bytes([1, 1, 1, 1]), &mut way_out) } == 0;
        let mut all = vec![];
        let mut next = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        // Every pointer leads inside `buffer`, which outlives the loop.
        while let Some(a) = unsafe { next.as_ref() } {
            next = a.Next;
            if a.IfType == LOOPBACK || a.IfType == TUNNEL {
                continue;
            }
            macro_rules! list {
                ($first:expr) => {{
                    let mut out = vec![];
                    let mut p = $first;
                    while let Some(x) = unsafe { p.as_ref() } {
                        out.extend(unsafe { ip(&x.Address) });
                        p = x.Next;
                    }
                    out
                }};
            }
            all.push(Adapter {
                name: unsafe { a.FriendlyName.to_string() }.unwrap_or_default(),
                kind: match a.IfType {
                    71 => Link::Wifi,
                    6 => Link::Ethernet,
                    _ => Link::Other,
                },
                up: a.OperStatus == IfOperStatusUp,
                ips: list!(a.FirstUnicastAddress),
                gateways: list!(a.FirstGatewayAddress),
                // Windows fills in three addresses of its own when there is no IPv6 server.
                dns: list!(a.FirstDnsServerAddress).into_iter().filter(|d| !matches!(d, IpAddr::V6(v) if v.segments()[0] == 0xfec0)).collect(),
                speed: if a.TransmitLinkSpeed == u64::MAX { 0 } else { a.TransmitLinkSpeed },
                metric: if known && unsafe { a.Anonymous1.Anonymous.IfIndex } == way_out { 0 } else { a.Ipv4Metric },
            });
        }
        pick(all)
    }

    fn ping(to: Ipv4Addr) -> bool {
        unsafe {
            let Ok(handle) = IcmpCreateFile() else { return false };
            let data = [0u8; 8];
            // Room for one reply, its data and an error.
            let mut reply = [0u64; 16];
            let n = IcmpSendEcho(handle, u32::from_ne_bytes(to.octets()), data.as_ptr().cast(), 8, None, reply.as_mut_ptr().cast(), size_of_val(&reply) as u32, 1500);
            let ok = n > 0 && (*(reply.as_ptr() as *const ICMP_ECHO_REPLY)).Status == 0;
            let _ = IcmpCloseHandle(handle);
            ok
        }
    }

    const PROBE: &str = "www.msftconnecttest.com";

    /// The page Windows itself asks for to know whether it is online.
    fn probe() -> bool {
        let get = || -> std::io::Result<bool> {
            let time = Duration::from_secs(4);
            let to = (PROBE, 80).to_socket_addrs()?.next().ok_or(std::io::ErrorKind::NotFound)?;
            let mut s = TcpStream::connect_timeout(&to, time)?;
            s.set_read_timeout(Some(time))?;
            write!(s, "GET /connecttest.txt HTTP/1.1\r\nHost: {PROBE}\r\nUser-Agent: RustyManager\r\nConnection: close\r\n\r\n")?;
            let mut answer = String::new();
            s.take(4096).read_to_string(&mut answer)?;
            Ok(answer.contains("Microsoft Connect Test"))
        };
        get().unwrap_or(false)
    }

    pub fn diagnose() -> (Option<Adapter>, Vec<(Step, Outcome)>) {
        let a = adapter();
        let steps = check(a.as_ref(), ping, || (PROBE, 80).to_socket_addrs().is_ok_and(|mut a| a.next().is_some()), || online() == Some(true) || probe());
        (a, steps)
    }

    pub fn flush_dns() -> bool {
        let Some(root) = std::env::var_os("SystemRoot") else { return false };
        let done = Command::new(Path::new(&root).join(r"System32\ipconfig.exe")).arg("/flushdns").creation_flags(NO_WINDOW).output();
        done.is_ok_and(|o| o.status.success())
    }

    /// A WinHTTP handle, closed when dropped.
    struct Net(*mut core::ffi::c_void);

    impl Net {
        fn new(handle: *mut core::ffi::c_void) -> windows::core::Result<Self> {
            if handle.is_null() { Err(windows::core::Error::from_thread()) } else { Ok(Self(handle)) }
        }
    }

    impl Drop for Net {
        fn drop(&mut self) {
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    /// One connection to Cloudflare's speed test. Nothing about the user is sent.
    struct Server {
        connection: Net,
        _session: Net,
    }

    impl Server {
        fn new() -> windows::core::Result<Self> {
            unsafe {
                let session = Net::new(WinHttpOpen(w!("RustyManager"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
                WinHttpSetTimeouts(session.0, 4000, 4000, 4000, 4000)?;
                let connection = Net::new(WinHttpConnect(session.0, w!("speed.cloudflare.com"), 443, 0))?;
                Ok(Self { connection, _session: session })
            }
        }

        /// Sends the headers of a request; `body` bytes are to follow.
        fn start(&self, verb: PCWSTR, path: &str, body: u32) -> windows::core::Result<Net> {
            unsafe {
                let path = wide(path);
                let request = Net::new(WinHttpOpenRequest(self.connection.0, verb, PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
                WinHttpSendRequest(request.0, None, None, 0, body, 0)?;
                Ok(request)
            }
        }

        /// Waits for the answer and fails unless it is a good one.
        fn answer(request: &Net) -> windows::core::Result<()> {
            unsafe {
                WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
                let (mut status, mut len) = (0u32, 4u32);
                WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut status).cast()), &mut len, std::ptr::null_mut())?;
                if status == 200 { Ok(()) } else { Err(windows::core::Error::new(windows::core::HRESULT(-1), format!("HTTP {status}"))) }
            }
        }

        fn read(request: &Net, buffer: &mut [u8]) -> windows::core::Result<u32> {
            let mut got = 0;
            unsafe { WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut got) }?;
            Ok(got)
        }
    }

    const TIME: Duration = Duration::from_secs(8);
    const CONNECTIONS: usize = 4;

    /// Moves data one way over several connections until the time or the limit is reached.
    fn measure(cancel: &AtomicBool, moved: &AtomicU64, upload: bool) -> Result<f64, String> {
        let (piece, limit) = if upload { (1_000_000, UP_LIMIT) } else { (5_000_000, DOWN_LIMIT) };
        let taken = AtomicU64::new(0);
        let first = OnceLock::new();
        let begun = Instant::now();
        let over = || cancel.load(Relaxed) || begun.elapsed() >= TIME;
        let one = || -> windows::core::Result<()> {
            let server = Server::new()?;
            let mut buffer = vec![0u8; 64 << 10];
            while !over() && reserve(&taken, piece, limit) {
                if upload {
                    let request = server.start(w!("POST"), "/__up", piece as u32)?;
                    let mut left = piece as usize;
                    while left > 0 && !over() {
                        first.get_or_init(Instant::now);
                        let n = left.min(buffer.len());
                        let mut sent = 0;
                        unsafe { WinHttpWriteData(request.0, Some(buffer.as_ptr().cast()), n as u32, &mut sent) }?;
                        left -= sent as usize;
                        moved.fetch_add(sent as u64, Relaxed);
                    }
                    if left == 0 {
                        Server::answer(&request)?;
                    }
                } else {
                    let request = server.start(w!("GET"), &format!("/__down?bytes={piece}"), 0)?;
                    Server::answer(&request)?;
                    while !over() {
                        let n = Server::read(&request, &mut buffer)?;
                        if n == 0 {
                            break;
                        }
                        first.get_or_init(Instant::now);
                        moved.fetch_add(n as u64, Relaxed);
                    }
                }
            }
            Ok(())
        };
        let failed = std::thread::scope(|s| {
            let all: Vec<_> = (0..CONNECTIONS).map(|_| s.spawn(one)).collect();
            all.into_iter().filter_map(|t| t.join().ok()?.err()).next()
        });
        let (bytes, seconds) = (moved.load(Relaxed), first.get().map_or(0., |f: &Instant| f.elapsed().as_secs_f64()));
        match failed {
            _ if bytes > 0 && seconds > 0. => Ok(mbps(bytes, seconds)),
            Some(e) => Err(e.to_string()),
            None => Err("no data".into()),
        }
    }

    /// shortcut: on very fast lines the data limit ends the test in under a second and reads low; raise the limits
    /// if people with such lines want a closer figure.
    pub fn speed(p: &Progress) -> Result<Speed, String> {
        let latency = || -> windows::core::Result<Vec<f64>> {
            let server = Server::new()?;
            let mut times = vec![];
            for i in 0..6 {
                let from = Instant::now();
                let request = server.start(w!("GET"), "/__down?bytes=0", 0)?;
                Server::answer(&request)?;
                while Server::read(&request, &mut [0; 64])? > 0 {}
                // The first one also connects.
                if i > 0 {
                    times.push(from.elapsed().as_secs_f64() * 1000.);
                }
            }
            Ok(times)
        };
        let latency_ms = median(latency().map_err(|e| e.to_string())?).unwrap_or_default();
        let down = measure(&p.cancel, &p.down, false)?;
        let up = measure(&p.cancel, &p.up, true)?;
        Ok(Speed { latency_ms, down, up })
    }

    fn property(set: HDEVINFO, info: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<Vec<u8>> {
        let mut kind = DEVPROPTYPE::default();
        let mut buffer = vec![0u8; 1024];
        let mut len = 0;
        unsafe { SetupDiGetDevicePropertyW(set, info, key, &mut kind, Some(&mut buffer), Some(&mut len), 0) }.ok()?;
        buffer.truncate(len as usize);
        Some(buffer)
    }

    fn string(set: HDEVINFO, info: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<String> {
        let data = property(set, info, key)?;
        Some(from_wide(&data.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())).filter(|s| !s.is_empty())
    }

    /// The devices present now. Only reads.
    pub fn drivers() -> Drivers {
        let mut all = vec![];
        unsafe {
            let set = match SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_ALLCLASSES | DIGCF_PRESENT) {
                Ok(set) => set,
                Err(e) => {
                    sys::log_err::<(), _>("list the devices", Err(e));
                    return Drivers::default();
                }
            };
            let mut info = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            for i in 0.. {
                if SetupDiEnumDeviceInfo(set, i, &mut info).is_err() {
                    break;
                }
                let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS::default(), CM_PROB::default());
                let known = CM_Get_DevNode_Status(&mut status, &mut problem, info.DevInst, 0) == CR_SUCCESS;
                let guid = info.ClassGuid;
                let mut class = [0u16; 256];
                let class = if SetupDiGetClassDescriptionW(&guid, &mut class, None).is_ok() { from_wide(&class) } else { String::new() };
                all.push(Driver {
                    name: string(set, &info, &DEVPKEY_Device_FriendlyName).or_else(|| string(set, &info, &DEVPKEY_Device_DeviceDesc)).unwrap_or_default(),
                    provider: string(set, &info, &DEVPKEY_Device_DriverProvider).unwrap_or_default(),
                    version: string(set, &info, &DEVPKEY_Device_DriverVersion).unwrap_or_default(),
                    date: property(set, &info, &DEVPKEY_Device_DriverDate).and_then(|d| file_date(u64::from_le_bytes(d.try_into().ok()?))),
                    class,
                    problem: if known && status.0 & DN_HAS_PROBLEM.0 != 0 { problem.0 } else { 0 },
                });
            }
            let _ = SetupDiDestroyDeviceInfoList(set);
        }
        arrange(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn scan_codes_and_who_scans() {
        assert_eq!(scan_result(Some(0), ""), ScanEnd::Clean);
        assert_eq!(scan_result(Some(2), "Scan finished."), ScanEnd::Attention);
        assert_eq!(scan_result(Some(2), "CmdTool: Failed with hr = 0x800106ba."), ScanEnd::Failed);
        assert_eq!(scan_result(None, ""), ScanEnd::Failed);
        let av = |products: &[(&str, bool)]| Antivirus { health: None, products: products.iter().map(|p| (p.0.into(), p.1)).collect() };
        assert_eq!(av(&[("Microsoft Defender Antivirus", true)]).other(), None);
        assert_eq!(av(&[("Microsoft Defender Antivirus", false), ("Sample Guard", true)]).other(), Some("Sample Guard"));
        assert_eq!(av(&[]).other(), None);
    }

    #[test]
    fn the_newest_defender_is_found() {
        let dir = crate::sys::test_dir("mpcmdrun");
        let (data, files) = (dir.join("data"), dir.join("files"));
        assert_eq!(mpcmdrun(&data, &files), None);
        let make = |d: PathBuf| {
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("MpCmdRun.exe"), "x").unwrap();
            d.join("MpCmdRun.exe")
        };
        let inbox = make(files.join("Windows Defender"));
        assert_eq!(mpcmdrun(&data, &files), Some(inbox));
        let platform = data.join(r"Microsoft\Windows Defender\Platform");
        make(platform.join("4.18.9.5-0"));
        let newest = make(platform.join("4.18.25000.11-0"));
        // Newer, but empty.
        std::fs::create_dir_all(platform.join("4.19.1.1-0")).unwrap();
        assert_eq!(mpcmdrun(&data, &files), Some(newest));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn dates() {
        assert_eq!(ole_date(0.), None);
        assert_eq!(ole_date(45_351.5), Some((2024, 2, 29)));
        assert_eq!(file_date(0), None);
        assert_eq!(file_date(116_444_736_000_000_000), Some((1970, 1, 1)));
        assert_eq!(file_date(133_485_408_000_000_000), Some((2024, 1, 1)));
    }

    #[test]
    fn drivers_are_grouped_once() {
        let d = |name: &str, provider: &str, class: &str, problem| Driver { name: name.into(), provider: provider.into(), class: class.into(), problem, ..Default::default() };
        let got = arrange(vec![d("Hub", "Sample", "USB", 0), d("Card", "Sample", "Display", 0), d("Hub", "Sample", "USB", 43), d("Disk", "Microsoft", "Disks", 28), d("None", "", "USB", 0)]);
        assert_eq!(got.problems.iter().map(|d| d.problem).collect::<Vec<_>>(), [28, 43]);
        let rows: Vec<_> = got.classes.iter().map(|(c, r)| (c.as_str(), r.len(), r[0].1)).collect();
        assert_eq!(rows, [("Display", 1, 1), ("USB", 1, 2)]);
    }

    fn adapter(name: &str, up: bool, ip: &str, gateway: &str, metric: u32) -> Adapter {
        let list = |s: &str| s.parse().into_iter().collect();
        Adapter { name: name.into(), kind: Link::Ethernet, up, ips: list(ip), gateways: list(gateway), dns: vec![], speed: 0, metric }
    }

    #[test]
    fn the_network_is_checked_step_by_step() {
        use Outcome::*;
        let good = adapter("good", true, "192.168.1.20", "192.168.1.1", 20);
        let all = vec![adapter("off", false, "10.0.0.2", "10.0.0.1", 1), adapter("virtual", true, "172.20.0.1", "", 5), good.clone()];
        assert_eq!(pick(all).unwrap().name, "good");
        let outcomes = |a: Option<&Adapter>, ping, names, net| check(a, |_| ping, || names, || net).into_iter().map(|s| s.1).collect::<Vec<_>>();
        assert_eq!(outcomes(Some(&good), true, true, true), [Passed; 5]);
        assert_eq!(outcomes(Some(&good), false, false, true), [Passed, Passed, Failed, Failed, Passed]);
        assert_eq!(outcomes(None, true, true, true), [Failed, Skipped, Skipped, Skipped, Skipped]);
        assert_eq!(outcomes(Some(&adapter("a", true, "169.254.3.4", "", 1)), true, true, true), [Passed, Failed, Skipped, Skipped, Skipped]);
        assert_eq!(outcomes(Some(&adapter("a", true, "192.168.1.2", "", 1)), true, true, true)[2], Failed);
        assert_eq!(outcomes(Some(&adapter("a", true, "2001:db8::2", "fe80::1", 1)), true, true, true)[2], Skipped);
    }

    #[test]
    fn speed_arithmetic() {
        assert_eq!(mbps(1_000_000, 1.), 8.);
        assert_eq!(mbps(5, 0.), 0.);
        assert_eq!(median(vec![9., 1., 400., 3., 2.]), Some(3.));
        assert_eq!(median(vec![]), None);
        let taken = AtomicU64::new(0);
        assert_eq!((0..5).filter(|_| reserve(&taken, 5, 17)).count(), 3);
    }
}
