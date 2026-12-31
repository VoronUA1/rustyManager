//! Small requests over HTTPS with what Windows has. They only say the name of this program.
use crate::sys::wide;
use windows::{
    Win32::Networking::WinHttp::*,
    core::{Error, HRESULT, PCWSTR, Result, w},
};

/// A WinHTTP handle, closed when dropped.
pub struct Net(pub *mut core::ffi::c_void);

impl Net {
    pub fn new(handle: *mut core::ffi::c_void) -> Result<Self> {
        if handle.is_null() { Err(Error::from_thread()) } else { Ok(Self(handle)) }
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// One connection to a server.
pub struct Server {
    connection: Net,
    _session: Net,
}

impl Server {
    /// `wait` is the most each step may take, in milliseconds.
    pub fn new(host: &str, wait: i32) -> Result<Self> {
        let host = wide(host);
        unsafe {
            let session = Net::new(WinHttpOpen(w!("RustyManager"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
            WinHttpSetTimeouts(session.0, wait, wait, wait, wait)?;
            let connection = Net::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))?;
            Ok(Self { connection, _session: session })
        }
    }

    /// Sends the headers of a request; `body` bytes are to follow.
    pub fn start(&self, verb: PCWSTR, path: &str, body: u32) -> Result<Net> {
        unsafe {
            let path = wide(path);
            let request = Net::new(WinHttpOpenRequest(self.connection.0, verb, PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
            WinHttpSendRequest(request.0, None, None, 0, body, 0)?;
            Ok(request)
        }
    }

    /// Waits for the answer and fails unless it is a good one.
    pub fn answer(request: &Net) -> Result<()> {
        unsafe {
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
            let (mut status, mut len) = (0u32, 4u32);
            WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut status).cast()), &mut len, std::ptr::null_mut())?;
            if status == 200 { Ok(()) } else { Err(Error::new(HRESULT(-1), format!("HTTP {status}"))) }
        }
    }

    pub fn read(request: &Net, buffer: &mut [u8]) -> Result<u32> {
        let mut got = 0;
        unsafe { WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut got) }?;
        Ok(got)
    }
}

/// The whole answer, which must not be longer than `most`.
pub fn get(host: &str, path: &str, most: usize) -> Result<Vec<u8>> {
    let server = Server::new(host, 15_000)?;
    let request = server.start(w!("GET"), path, 0)?;
    Server::answer(&request)?;
    let (mut all, mut buffer) = (vec![], vec![0; 64 << 10]);
    loop {
        match Server::read(&request, &mut buffer)? as usize {
            0 => return Ok(all),
            n if all.len() + n > most => return Err(Error::new(HRESULT(-1), "too long")),
            n => all.extend_from_slice(&buffer[..n]),
        }
    }
}
