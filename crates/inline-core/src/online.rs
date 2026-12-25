//! Getting one file from the internet, with what Windows has for it (WinHTTP): its own certificates and the
//! proxy it's set to. Only the update check uses this. It sends the address it asks for and the word
//! "Inline", no cookies, and nothing else.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::Result;

/// How far a download is, for whoever shows it, and a way to stop it.
#[derive(Debug, Default)]
pub struct Download {
    got: AtomicU64,
    /// 0 until the other side has said how much it is.
    all: AtomicU64,
    stop: AtomicBool,
}

impl Download {
    /// From 0 to 100, once it's known how much there is.
    pub fn percent(&self) -> Option<u64> {
        let all = self.all.load(Ordering::Relaxed);
        (all > 0).then(|| (self.got.load(Ordering::Relaxed) * 100 / all).min(100))
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// An address in its parts. Only `https`; a debug build also takes `http`, for a server in a test.
#[derive(Debug, PartialEq, Eq)]
struct Address {
    secure: bool,
    host: String,
    port: u16,
    path: String,
}

fn address(url: &str) -> Option<Address> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None if cfg!(debug_assertions) => (false, url.strip_prefix("http://")?),
        None => return None,
    };
    let (server, path) = rest.split_at(rest.find('/')?);
    let (host, port) = match server.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (server, if secure { 443 } else { 80 }),
    };
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_graphic());
    (plain(host) && plain(path) && !host.contains('@')).then(|| Address {
        secure,
        host: host.to_string(),
        port,
        path: path.to_string(),
    })
}

/// What's at `url`, at most `most` bytes of it. [`crate::Error::Io`] when it couldn't be reached.
pub fn get(url: &str, most: u64, download: &Download) -> Result<Vec<u8>> {
    let at = address(url)
        .ok_or_else(|| crate::Error::Invalid(format!("{url} isn't an address Inline opens.")))?;
    ask::get(&at, most, download)
}

#[cfg(windows)]
mod ask {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::Ordering;

    use windows_sys::Win32::Networking::WinHttp::*;

    use super::{Address, Download};
    use crate::{Error, Result};

    /// Milliseconds to find the server, to connect, to send, and to wait for the next piece.
    const PATIENCE: [i32; 4] = [15_000, 15_000, 15_000, 30_000];

    /// A WinHTTP handle, closed when it goes.
    struct Handle(*mut c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: only made in `open`, from a handle that isn't null, and closed once, here.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn unreached(at: &Address) -> Error {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        Error::Io(format!(
            "Couldn't reach {}. Check your connection and try again. (Windows says {code}.)",
            at.host
        ))
    }

    fn open(handle: *mut c_void, at: &Address) -> Result<Handle> {
        if handle.is_null() {
            Err(unreached(at))
        } else {
            Ok(Handle(handle))
        }
    }

    pub(super) fn get(at: &Address, most: u64, download: &Download) -> Result<Vec<u8>> {
        let (name, host, path, verb) =
            (wide("Inline"), wide(&at.host), wide(&at.path), wide("GET"));
        // SAFETY: the name is a wide string that ends in 0 and outlives the call; the others may be null.
        let session = unsafe {
            WinHttpOpen(
                name.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            )
        };
        let session = open(session, at)?;
        let [find, connect, send, receive] = PATIENCE;
        // SAFETY: the session is open. Without these it only waits longer.
        unsafe { WinHttpSetTimeouts(session.0, find, connect, send, receive) };
        // SAFETY: the session is open and the host ends in 0.
        let server = unsafe { WinHttpConnect(session.0, host.as_ptr(), at.port, 0) };
        let server = open(server, at)?;
        let flags = WINHTTP_FLAG_REFRESH | if at.secure { WINHTTP_FLAG_SECURE } else { 0 };
        // SAFETY: the connection is open, both strings end in 0, and the rest may be null.
        let request = unsafe {
            WinHttpOpenRequest(
                server.0,
                verb.as_ptr(),
                path.as_ptr(),
                null(),
                null(),
                null(),
                flags,
            )
        };
        let request = open(request, at)?;
        let no_cookies = WINHTTP_DISABLE_COOKIES;
        // SAFETY: the request is open; the option is a u32 and its size is given.
        let ok = unsafe {
            WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const no_cookies).cast(),
                size_of::<u32>() as u32,
            )
        };
        if ok == 0 {
            return Err(unreached(at));
        }
        // SAFETY: the request is open, and nothing of ours goes along.
        let ok = unsafe {
            WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) != 0
                && WinHttpReceiveResponse(request.0, null_mut()) != 0
        };
        if !ok {
            return Err(unreached(at));
        }
        match number(&request, WINHTTP_QUERY_STATUS_CODE) {
            Some(200) => {}
            Some(404) => {
                return Err(Error::NotFound(format!("{} has no such file.", at.host)));
            }
            // Busy, or a gate in between: another time it may answer.
            said => {
                return Err(Error::Io(format!(
                    "{} didn't give the file (it answered {}). Try again later.",
                    at.host,
                    said.unwrap_or(0)
                )));
            }
        }
        let all = number(&request, WINHTTP_QUERY_CONTENT_LENGTH);
        let too_big = || Error::Invalid(format!("{} sent more than fits an update.", at.host));
        if all.is_some_and(|all| all > most) {
            return Err(too_big());
        }
        download.all.store(all.unwrap_or(0), Ordering::Relaxed);
        let mut bytes = Vec::new();
        let mut piece = vec![0u8; 64 * 1024];
        loop {
            if download.stopped() {
                return Err(Error::Conflict("The download was stopped.".into()));
            }
            let mut read = 0u32;
            // SAFETY: the request is open and `piece` is writable for the length given.
            let ok = unsafe {
                WinHttpReadData(
                    request.0,
                    piece.as_mut_ptr().cast(),
                    piece.len() as u32,
                    &mut read,
                )
            };
            if ok == 0 {
                return Err(unreached(at));
            }
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&piece[..read as usize]);
            if bytes.len() as u64 > most {
                return Err(too_big());
            }
            download.got.store(bytes.len() as u64, Ordering::Relaxed);
        }
        if all.is_some_and(|all| all != bytes.len() as u64) {
            return Err(Error::Io(format!(
                "{} stopped halfway. Try again.",
                at.host
            )));
        }
        Ok(bytes)
    }

    /// A number the answer starts with, such as its length.
    fn number(request: &Handle, what: u32) -> Option<u64> {
        let mut value = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: the request is open and has its answer; `value` is as big as `size` says.
        let ok = unsafe {
            WinHttpQueryHeaders(
                request.0,
                what | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut value).cast(),
                &mut size,
                null_mut(),
            )
        };
        (ok != 0).then_some(u64::from(value))
    }
}

#[cfg(not(windows))]
mod ask {
    pub(super) fn get(at: &super::Address, _: u64, _: &super::Download) -> crate::Result<Vec<u8>> {
        Err(crate::Error::Io(format!("Couldn't reach {}.", at.host)))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Error;
    use std::io::{Read, Write};

    /// A server on this PC that gives `files` out by their path. Returns its address and what it was asked.
    pub(crate) fn serve(
        files: Vec<(String, Vec<u8>)>,
    ) -> (String, std::sync::mpsc::Receiver<String>) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let here = format!("http://{}", server.local_addr().expect("its address"));
        let (asked, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_string();
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                let found = files.iter().find(|(p, _)| *p == path);
                let (code, body) = match found {
                    Some((_, body)) => ("200 OK", body.as_slice()),
                    None => ("404 Not Found", &b""[..]),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {code}\r\nContent-Length: {}\r\nSet-Cookie: who=you\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(body);
                let _ = asked.send(head);
            }
        });
        (here, heard)
    }

    #[test]
    fn an_address_is_https_with_a_host_and_a_path() {
        let at = address("https://github.com/a/b?c").expect("fine");
        assert_eq!((at.secure, at.port), (true, 443));
        assert_eq!(
            (at.host.as_str(), at.path.as_str()),
            ("github.com", "/a/b?c")
        );
        for bad in [
            "ftp://github.com/a",
            "https://github.com",
            "https:///a",
            "https://github.com/a b",
            "https://github.com/a\r\nCookie:x",
            "https://you@github.com/a",
            "https://github.com:port/a",
        ] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_file_comes_whole_and_nothing_of_yours_goes_along() {
        let big = vec![7u8; 300_000];
        let (here, asked) = serve(vec![("/big".into(), big.clone())]);
        let download = Download::default();
        assert_eq!(download.percent(), None);
        let got = get(&format!("{here}/big"), 1_000_000, &download).expect("the file");
        assert!(got == big);
        assert_eq!(download.percent(), Some(100));
        get(&format!("{here}/big"), 1_000_000, &Download::default()).expect("again");
        for _ in 0..2 {
            let head = asked.recv().expect("asked").to_ascii_lowercase();
            let names: Vec<&str> = head
                .lines()
                .skip(1)
                .filter_map(|l| l.split_once(':').map(|(name, _)| name))
                .collect();
            assert!(head.contains("user-agent: inline\r\n"), "{head}");
            assert!(
                names.iter().all(|n| [
                    "user-agent",
                    "host",
                    "connection",
                    "cache-control",
                    "pragma"
                ]
                .contains(n)),
                "{head}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn what_goes_wrong_is_told_apart() {
        let (here, _asked) = serve(vec![("/big".into(), vec![7u8; 300_000])]);
        let big = format!("{here}/big");
        let gone = get(&format!("{here}/other"), 10, &Download::default());
        assert!(matches!(gone, Err(Error::NotFound(_))), "{gone:?}");
        let much = get(&big, 1000, &Download::default());
        assert!(matches!(much, Err(Error::Invalid(_))));
        let stopped = Download::default();
        stopped.stop();
        assert!(matches!(
            get(&big, 1_000_000, &stopped),
            Err(Error::Conflict(_))
        ));
        // Nobody listens on port 9 here.
        let away = get("http://127.0.0.1:9/a", 10, &Download::default());
        assert!(matches!(away, Err(Error::Io(_))), "{away:?}");
    }
}
