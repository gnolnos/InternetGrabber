// Catching video while a browser plays it.
//
// The original sees the browser's traffic by hooking it. A small proxy on
// this machine is the way to do the same without asking the person to install
// anything in the browser: point the browser's proxy setting at the address
// this window shows, and every video that comes back is copied here.
//
// Only plain addresses (http) can be looked into. A browser's https traffic
// arrives as a blind tunnel, so it passes through untouched and is counted in
// `skipped` instead of being copied (MECHANICS.md, section 12).

use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::flv::{self, Report};

/// The most requests the window lists; older ones drop off.
pub const KEEP: usize = 40;
/// The address the proxy asks for first.
pub const PORT: u16 = 8090;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// Bytes are still arriving.
    Catching,
    /// The file is saved; `report.complete` says whether it looks whole.
    Saved,
    /// The transfer stopped part way, or the file could not be read.
    Broken,
}

/// One video the proxy saw.
#[derive(Clone, Debug)]
pub struct Entry {
    pub url: String,
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub at: String,
    pub report: Option<Report>,
    pub state: State,
    pub note: String,
}

impl Entry {
    /// "H.264 640x360 · AAC · 2:31", or the reason there is nothing to show.
    pub fn about(&self) -> String {
        match (&self.report, self.state) {
            (Some(r), _) if r.summary().is_empty() => String::new(),
            (Some(r), _) => r.summary(),
            _ => String::new(),
        }
    }
}

/// The listener, its address, and what it has caught.
pub struct Sniffer {
    pub port: u16,
    pub folder: PathBuf,
    pub list: Arc<Mutex<Vec<Entry>>>,
    pub seen: Arc<Mutex<(u64, u64)>>,
    stop: Arc<AtomicBool>,
}

impl Sniffer {
    /// Starts listening on 127.0.0.1. Port 0 asks the system for a free one.
    pub fn start(port: u16, folder: PathBuf) -> std::io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        std::fs::create_dir_all(&folder).ok();
        let stop = Arc::new(AtomicBool::new(false));
        let list: Arc<Mutex<Vec<Entry>>> = Arc::new(Mutex::new(Vec::new()));
        let seen: Arc<Mutex<(u64, u64)>> = Arc::new(Mutex::new((0, 0)));
        {
            let stop = stop.clone();
            let list = list.clone();
            let seen = seen.clone();
            let folder = folder.clone();
            std::thread::spawn(move || serve(listener, stop, list, seen, folder));
        }
        Ok(Self { port, folder, list, seen, stop })
    }

    pub fn address(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub fn running(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }

    pub fn halt(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn entries(&self) -> Vec<Entry> {
        self.list.lock().map(|l| l.clone()).unwrap_or_default()
    }

    /// Videos copied, and https tunnels passed through.
    pub fn counts(&self) -> (u64, u64) {
        self.seen.lock().map(|s| *s).unwrap_or((0, 0))
    }
}

impl Drop for Sniffer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn serve(
    listener: TcpListener,
    stop: Arc<AtomicBool>,
    list: Arc<Mutex<Vec<Entry>>>,
    seen: Arc<Mutex<(u64, u64)>>,
    folder: PathBuf,
) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let list = list.clone();
                let seen = seen.clone();
                let folder = folder.clone();
                std::thread::spawn(move || {
                    let _ = handle(stream, &folder, &list, &seen);
                });
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(_) => break,
        }
    }
}

/// One connection from the browser.
fn handle(
    mut client: TcpStream,
    folder: &PathBuf,
    list: &Arc<Mutex<Vec<Entry>>>,
    seen: &Arc<Mutex<(u64, u64)>>,
) -> std::io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(120)))?;
    let _ = client.set_nodelay(true);
    let head = read_head(&mut client)?;
    if head.is_empty() {
        return Ok(());
    }
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("").to_string();
    if target.is_empty() {
        return Ok(());
    }

    if method.eq_ignore_ascii_case("CONNECT") {
        // https: nothing can be read inside, so it is only passed on.
        if let Ok(mut origin) = connect(&target) {
            client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
            if let Ok(mut n) = seen.lock() {
                n.1 += 1;
            }
            let mut up_client = client.try_clone()?;
            let mut up_origin = origin.try_clone()?;
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut up_client, &mut up_origin);
            });
            let _ = std::io::copy(&mut origin, &mut client);
        }
        return Ok(());
    }

    // Where the request is really going. A browser sends the whole address;
    // a plain request sends only the path, with the name in Host.
    let (url, host, port, path) = match split_target(&target, &head) {
        Some(parts) => parts,
        None => {
            let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
            return Ok(());
        }
    };
    let mut origin = match connect(&format!("{host}:{port}")) {
        Ok(s) => s,
        Err(_) => {
            let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n");
            return Ok(());
        }
    };
    origin.set_read_timeout(Some(Duration::from_secs(120)))?;

    // The same request, in the form a server expects, asking to close when
    // the answer is done so the end of it is known.
    let mut ask = String::new();
    ask.push_str(&format!("{method} {path} HTTP/1.1\r\n"));
    let mut has_host = false;
    for line in head.split("\r\n").skip(1) {
        if line.is_empty() {
            continue;
        }
        let name = line.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
        if name == "proxy-connection" || name == "connection" || name == "keep-alive" {
            continue;
        }
        if name == "host" {
            has_host = true;
        }
        ask.push_str(line);
        ask.push_str("\r\n");
    }
    if !has_host {
        ask.push_str(&format!("Host: {host}\r\n"));
    }
    ask.push_str("Connection: close\r\n\r\n");
    origin.write_all(ask.as_bytes())?;

    let mut back = BufReader::new(origin);
    let reply = read_head(&mut back)?;
    if reply.is_empty() {
        return Ok(());
    }
    client.write_all(reply.as_bytes())?;

    let status = reply.lines().next().unwrap_or("").to_string();
    let content_type = field(&reply, "content-type").unwrap_or_default();
    let chunked = field(&reply, "transfer-encoding")
        .map(|v| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false);
    let length = field(&reply, "content-length").and_then(|v| v.trim().parse::<u64>().ok());
    let is_video = flv::looks_like(&url, &content_type);

    if !is_video || !status.contains('2') {
        // Anything else goes back untouched.
        let mut sink = None;
        let _ = pump(&mut back, &mut client, length, chunked, &mut sink);
        return Ok(());
    }

    let name = capture_name(folder, &url);
    let path = folder.join(&name);
    let at = chrono::Local::now().format("%H:%M:%S").to_string();
    let entry = Entry {
        url: url.clone(),
        name: name.clone(),
        path: path.clone(),
        bytes: 0,
        at: at.clone(),
        report: None,
        state: State::Catching,
        note: String::new(),
    };
    let place = push(list, entry);
    let mut file = File::create(&path).ok();

    let got = pump(&mut back, &mut client, length, chunked, &mut file);
    if let Some(f) = file.as_mut() {
        let _ = f.flush();
    }
    let bytes = got.unwrap_or(0);

    let (state, report, note) = match flv::inspect(&path) {
        Ok(r) => {
            let state = if r.complete { State::Saved } else { State::Broken };
            (state, Some(r), String::new())
        }
        Err(e) => (State::Broken, None, e),
    };
    if let Ok(mut l) = list.lock() {
        if let Some(e) = l.get_mut(place) {
            e.bytes = bytes;
            e.report = report;
            e.state = state;
            e.note = note;
        }
    }
    if let Ok(mut n) = seen.lock() {
        n.0 += 1;
    }
    Ok(())
}

/// Adds an entry and returns where it sits, dropping the oldest finished one.
fn push(list: &Arc<Mutex<Vec<Entry>>>, entry: Entry) -> usize {
    let Ok(mut l) = list.lock() else { return 0 };
    l.push(entry);
    if l.len() > KEEP {
        l.remove(0);
        return l.len() - 1;
    }
    l.len() - 1
}

/// `http://host:port/path` out of what the browser sent.
fn split_target(target: &str, head: &str) -> Option<(String, String, u16, String)> {
    if let Some(rest) = target.strip_prefix("http://") {
        let (authority, path) = match rest.find('/') {
            Some(at) => (&rest[..at], rest[at..].to_string()),
            None => (rest, "/".to_string()),
        };
        let (host, port) = split_authority(authority, 80)?;
        return Some((target.to_string(), host, port, path));
    }
    if target.starts_with('/') {
        let authority = field(head, "host")?.to_string();
        let (host, port) = split_authority(&authority, 80)?;
        return Some((format!("http://{authority}{target}"), host, port, target.to_string()));
    }
    None
}

fn split_authority(authority: &str, fallback: u16) -> Option<(String, u16)> {
    if authority.is_empty() {
        return None;
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if !host.contains(']') || host.ends_with(']') => {
            let port = port.parse::<u16>().ok()?;
            Some((host.to_string(), port))
        }
        _ => Some((authority.to_string(), fallback)),
    }
}

fn connect(where_to: &str) -> std::io::Result<TcpStream> {
    let mut addrs = where_to.to_socket_addrs()?;
    let addr = addrs.next().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::AddrNotAvailable, "no address"))?;
    TcpStream::connect_timeout(&addr, Duration::from_secs(20))
}

/// Reads a request or a reply up to its empty line.
fn read_head(stream: &mut impl Read) -> std::io::Result<String> {
    let mut out: Vec<u8> = Vec::new();
    let mut one = [0u8; 1];
    loop {
        match stream.read(&mut one) {
            Ok(0) => break,
            Ok(_) => {
                out.push(one[0]);
                if out.len() >= 4 && out.ends_with(b"\r\n\r\n") {
                    break;
                }
                if out.len() > 65536 {
                    break;
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(e) => return Err(e),
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn field<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.split("\r\n").skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn read_line(stream: &mut impl Read) -> std::io::Result<String> {
    let mut out: Vec<u8> = Vec::new();
    let mut one = [0u8; 1];
    loop {
        match stream.read(&mut one) {
            Ok(0) => break,
            Ok(_) => {
                out.push(one[0]);
                if one[0] == b'\n' {
                    break;
                }
                if out.len() > 8192 {
                    break;
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Passes a body on, keeping a copy when asked. Returns the bytes kept.
fn pump(
    origin: &mut impl Read,
    client: &mut TcpStream,
    length: Option<u64>,
    chunked: bool,
    sink: &mut Option<File>,
) -> std::io::Result<u64> {
    let mut kept = 0u64;
    if chunked {
        loop {
            let line = read_line(origin)?;
            if line.is_empty() {
                break;
            }
            let size = u64::from_str_radix(line.trim().split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
            let _ = client.write_all(line.as_bytes());
            if size == 0 {
                // The end chunk is followed by optional trailers and a blank line.
                loop {
                    let tail = read_line(origin)?;
                    let _ = client.write_all(tail.as_bytes());
                    if tail.trim().is_empty() {
                        break;
                    }
                }
                break;
            }
            let mut left = size;
            while left > 0 {
                let want = left.min(32768) as usize;
                let mut buf = vec![0u8; want];
                origin.read_exact(&mut buf)?;
                if client.write_all(&buf).is_err() {
                    // The browser stopped listening; the copy still gets the rest.
                    if let Some(f) = sink.as_mut() {
                        f.write_all(&buf)?;
                    }
                    left -= want as u64;
                    kept += want as u64;
                    continue;
                }
                if let Some(f) = sink.as_mut() {
                    f.write_all(&buf)?;
                }
                left -= want as u64;
                kept += want as u64;
            }
            let tail = read_line(origin)?;
            let _ = client.write_all(b"\r\n");
            let _ = tail;
        }
        return Ok(kept);
    }

    match length {
        Some(total) => {
            let mut left = total;
            while left > 0 {
                let want = left.min(65536) as usize;
                let mut buf = vec![0u8; want];
                let n = origin.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                let _ = client.write_all(&buf[..n]);
                if let Some(f) = sink.as_mut() {
                    f.write_all(&buf[..n])?;
                }
                left -= n as u64;
                kept += n as u64;
            }
        }
        None => {
            let mut buf = vec![0u8; 65536];
            loop {
                let n = origin.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                let _ = client.write_all(&buf[..n]);
                if let Some(f) = sink.as_mut() {
                    f.write_all(&buf[..n])?;
                }
                kept += n as u64;
            }
        }
    }
    Ok(kept)
}

/// A file name for a caught video, never the same twice.
fn capture_name(folder: &PathBuf, url: &str) -> String {
    let mut name = crate::model::name_from_url(url);
    if name.is_empty() {
        name = "video.flv".to_string();
    }
    if !name.to_ascii_lowercase().ends_with(".flv") {
        name.push_str(".flv");
    }
    if !folder.join(&name).exists() {
        return name;
    }
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name.as_str(), "flv"));
    for n in 2..1000 {
        let candidate = format!("{stem} ({n}).{ext}");
        if !folder.join(&candidate).exists() {
            return candidate;
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn sample(count: u32) -> Vec<u8> {
        // The same shape as the reader's tests: header, metadata, two tags.
        fn tag(kind: u8, stamp: u32, body: &[u8]) -> Vec<u8> {
            let mut out = vec![kind];
            out.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
            out.extend_from_slice(&stamp.to_be_bytes()[1..]);
            out.push(0);
            out.extend_from_slice(&[0, 0, 0]);
            out.extend_from_slice(body);
            out.extend_from_slice(&((body.len() + 11) as u32).to_be_bytes());
            out
        }
        let mut meta = vec![0x02, 0x00, 0x0a];
        meta.extend_from_slice(b"onMetaData");
        meta.push(0x08);
        meta.extend_from_slice(&2u32.to_be_bytes());
        meta.extend_from_slice(&[0x00, 0x08]);
        meta.extend_from_slice(b"duration");
        meta.push(0x00);
        meta.extend_from_slice(&(count as f64).to_be_bytes());
        meta.extend_from_slice(&[0x00, 0x05]);
        meta.extend_from_slice(b"width");
        meta.push(0x00);
        meta.extend_from_slice(&640.0f64.to_be_bytes());
        meta.extend_from_slice(&[0, 0, 9]);

        let mut out = b"FLV\x01\x05\0\0\0\x09".to_vec();
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&tag(18, 0, &meta));
        for i in 0..4 {
            let stamp = i * (count * 1000 / 4);
            out.extend_from_slice(&tag(9, stamp, &[0x17, 0, 0, 0]));
            out.extend_from_slice(&tag(8, stamp, &[0xaf, 0, 0, 0]));
        }
        out.extend_from_slice(&tag(9, count * 1000, &[0x17, 0, 0, 0]));
        out
    }

    /// A server that answers with one body, whatever is asked.
    fn origin(body: Vec<u8>, kind: &'static str) -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let _ = read_head(&mut s);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
                let _ = s.flush();
            }
        });
        port
    }

    fn ask(proxy: u16, url: &str) -> Vec<u8> {
        let mut s = TcpStream::connect(("127.0.0.1", proxy)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let ask = format!("GET {url} HTTP/1.1\r\nHost: ignored\r\n\r\n");
        s.write_all(ask.as_bytes()).unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        out
    }

    #[test]
    fn copies_an_flv_and_leaves_other_files_alone() {
        let folder = std::env::temp_dir().join(format!("ig-catch-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let body = sample(4);
        let port = origin(body.clone(), "video/x-flv");
        let sniffer = Sniffer::start(0, folder.clone()).unwrap();

        let answer = ask(sniffer.port, &format!("http://127.0.0.1:{port}/films/clip.flv"));
        assert!(answer.starts_with(b"HTTP/1.1 200"), "{}", String::from_utf8_lossy(&answer[..40]));
        assert!(answer.len() >= body.len(), "the answer must reach the browser whole");

        // Wait for the file to be inspected in the connection's thread.
        let mut found = None;
        for _ in 0..200 {
            if let Some(e) = sniffer.entries().into_iter().find(|e| e.state != State::Catching) {
                found = Some(e);
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let entry = found.expect("a catch was recorded");
        assert_eq!(entry.name, "clip.flv");
        assert_eq!(entry.bytes, body.len() as u64);
        let report = entry.report.expect("the file was read");
        assert_eq!(report.width, 640);
        assert!(report.complete, "{}", report.why);
        assert!(entry.path.exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn other_files_are_passed_on_but_not_kept() {
        let folder = std::env::temp_dir().join(format!("ig-pass-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let port = origin(b"<html>hello</html>".to_vec(), "text/html");
        let sniffer = Sniffer::start(0, folder.clone()).unwrap();
        let answer = ask(sniffer.port, &format!("http://127.0.0.1:{port}/page.html"));
        assert!(answer.ends_with(b"<html>hello</html>"));
        std::thread::sleep(Duration::from_millis(150));
        assert!(sniffer.entries().is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn names_never_repeat() {
        let folder = std::env::temp_dir().join(format!("ig-name-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = capture_name(&folder, "http://a/b/clip.flv");
        File::create(folder.join(&first)).unwrap();
        let second = capture_name(&folder, "http://a/b/clip.flv");
        assert_ne!(first, second);
        assert!(second.contains("(2)"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn finds_the_place_a_request_is_going() {
        let got = split_target("http://example.org:8080/a/b.flv", "").unwrap();
        assert_eq!(got.1, "example.org");
        assert_eq!(got.2, 8080);
        assert_eq!(got.3, "/a/b.flv");
        let got = split_target("/a/b.flv", "GET /a/b.flv HTTP/1.1\r\nHost: example.org\r\n").unwrap();
        assert_eq!(got.1, "example.org");
        assert_eq!(got.2, 80);
    }
}
