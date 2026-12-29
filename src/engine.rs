// The transfer: open the file on the server, let several connections fill
// different parts of it at once, and hand a finished connection half of the
// largest part that is still missing.
//
// The numbers here come from app/MECHANICS.md. This file shares nothing with
// the window except `Run`.

use crate::model::{clean_name, extension, numbered_name, part_path, percent_decode, Item, Segment};
use base64::Engine as _;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

/// One connection per this many missing bytes.
pub const BYTES_PER_CONNECTION: u64 = 0x2800;
/// Never more than this many connections for one file.
pub const CONNECTION_CEILING: u32 = 32;
/// A missing part smaller than this isn't shared out.
pub const MIN_SPLIT: u64 = 0x5b43;
/// Bytes per read; this rebuild's own choice.
const CHUNK: usize = 64 * 1024;
/// End of a part whose size the server didn't tell.
const OPEN_END: u64 = u64::MAX - 1;

/// How many connections a file with `missing` bytes gets.
pub fn connections_for_size(missing: u64, wanted: u32) -> u32 {
    if missing <= BYTES_PER_CONNECTION {
        return 1;
    }
    let by_size = (missing / BYTES_PER_CONNECTION).min(CONNECTION_CEILING as u64) as u32;
    by_size.min(wanted).clamp(1, CONNECTION_CEILING)
}

// ---------------------------------------------------------------------------
// What a transfer needs, and what it reports
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct Net {
    pub user_agent: String,
    pub proxy: Option<String>,
    pub connect_timeout: u64,
    pub idle_timeout: u64,
    pub retries: u32,
}

#[derive(Clone)]
pub struct Job {
    pub url: String,
    pub folder: PathBuf,
    pub file_name: String,
    pub login: String,
    pub password: String,
    pub referer: String,
    pub cookie: String,
    pub net: Net,
    pub connections: u32,
    pub segments: Vec<Segment>,
    pub total: u64,
    pub etag: String,
    pub last_modified: String,
    pub overwrite: bool,
    pub server_date: bool,
    /// Only download again when the server has a newer file.
    pub only_if_changed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Complete { file_name: String },
    Unchanged,
    Failed(String),
}

#[derive(Clone, Default)]
pub struct Conn {
    pub info: &'static str,
    pub downloaded: u64,
}

/// The live state of one transfer, shared by its threads and the window.
#[derive(Default)]
pub struct Run {
    cancel: AtomicBool,
    /// Held while a file is being touched, so nothing is written after a stop.
    gate: RwLock<()>,
    pub segments: Mutex<Vec<Segment>>,
    pub conns: Mutex<Vec<Conn>>,
    total: AtomicU64,
    /// 0 unknown, 1 no, 2 yes.
    resumable: AtomicUsize,
    /// Bytes per second, 0 = no limit. The window changes it while running.
    pub limit: AtomicU64,
    next_slot: Mutex<Option<Instant>>,
    remote: Mutex<(String, String)>,
    outcome: Mutex<Option<Outcome>>,
    alive: AtomicUsize,
}

impl Run {
    /// Once this returns, this transfer never touches its files again, even if
    /// one of its connections is still waiting for the server.
    pub fn stop(&self) {
        let _nobody_writes = self.gate.write().unwrap();
        self.cancel.store(true, SeqCst);
    }
    /// Permission to touch the files, `None` after a stop.
    fn pass(&self) -> Option<RwLockReadGuard<'_, ()>> {
        let guard = self.gate.read().unwrap();
        (!self.stopped()).then_some(guard)
    }
    fn stopped(&self) -> bool {
        self.cancel.load(SeqCst)
    }
    pub fn done(&self) -> u64 {
        self.segments.lock().unwrap().iter().map(|s| s.done).sum()
    }
    pub fn total(&self) -> u64 {
        self.total.load(SeqCst)
    }
    pub fn resumable(&self) -> Option<bool> {
        match self.resumable.load(SeqCst) {
            0 => None,
            n => Some(n == 2),
        }
    }
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome.lock().unwrap().clone()
    }
    pub fn copy_into(&self, item: &mut Item) {
        item.segments = self.segments.lock().unwrap().clone();
        item.segments.iter_mut().for_each(|s| s.owner = None);
        if self.resumable().is_some() {
            item.resumable = self.resumable();
            item.total = self.total();
            (item.etag, item.last_modified) = self.remote.lock().unwrap().clone();
        }
    }
    /// A transfer that only looks busy, for pictures of the window.
    pub fn sample(total: u64, segments: Vec<Segment>) -> Arc<Run> {
        let run = Run::default();
        run.total.store(total, SeqCst);
        run.resumable.store(2, SeqCst);
        *run.conns.lock().unwrap() = segments
            .iter()
            .map(|s| Conn { info: "Receiving data...", downloaded: s.done })
            .collect();
        *run.segments.lock().unwrap() = segments;
        Arc::new(run)
    }
    fn info(&self, conn: usize, info: &'static str) {
        if let Some(c) = self.conns.lock().unwrap().get_mut(conn) {
            c.info = info;
        }
    }
    /// Sleeps in short steps so Pause works at once. False when stopped.
    fn sleep(&self, mut left: Duration) -> bool {
        while !left.is_zero() {
            if self.stopped() {
                return false;
            }
            let step = left.min(Duration::from_millis(50));
            std::thread::sleep(step);
            left -= step;
        }
        !self.stopped()
    }
    /// Keeps all connections of this file together under its speed limit.
    fn throttle(&self, bytes: usize) {
        let limit = self.limit.load(SeqCst);
        if limit == 0 {
            return;
        }
        let wait = {
            let mut slot = self.next_slot.lock().unwrap();
            let now = Instant::now();
            let from = slot.map_or(now, |t| t.max(now));
            let until = from + Duration::from_secs_f64(bytes as f64 / limit as f64);
            *slot = Some(until);
            until - now
        };
        self.sleep(wait);
    }
}

pub fn start(job: Job, limit: u64, wake: impl Fn() + Send + 'static) -> Arc<Run> {
    let run = Arc::new(Run::default());
    run.limit.store(limit, SeqCst);
    run.total.store(job.total, SeqCst);
    *run.segments.lock().unwrap() = job.segments.clone();
    let shared = run.clone();
    std::thread::spawn(move || {
        let result = transfer(&job, &shared);
        let outcome = match result {
            Ok(o) => o,
            Err(e) => Outcome::Failed(e),
        };
        shared.outcome.lock().unwrap().get_or_insert(outcome);
        wake();
    });
    run
}

// ---------------------------------------------------------------------------
// Asking the server
// ---------------------------------------------------------------------------

struct Opened {
    reader: Box<dyn Read + Send + Sync>,
    partial: bool,
    total: u64,
    etag: String,
    last_modified: String,
    name: String,
}

struct Refused {
    text: String,
    status: u16,
}

impl Refused {
    /// Worth another try after a moment.
    fn passing(&self) -> bool {
        self.status == 0 || self.status == 408 || self.status == 429 || self.status >= 500
    }
}

fn agent(net: &Net) -> Result<ureq::Agent, String> {
    let mut b = ureq::AgentBuilder::new()
        .user_agent(&net.user_agent)
        .timeout_connect(Duration::from_secs(net.connect_timeout.max(1)))
        .timeout_read(Duration::from_secs(net.idle_timeout.max(1)))
        .redirects(10)
        .redirect_auth_headers(ureq::RedirectAuthHeaders::SameHost);
    if let Some(p) = &net.proxy {
        b = b.proxy(ureq::Proxy::new(p).map_err(|e| format!("Proxy: {e}"))?);
    }
    Ok(b.build())
}

fn request(agent: &ureq::Agent, job: &Job, range: Option<(u64, u64)>) -> Result<Opened, Refused> {
    let mut req = agent
        .get(&job.url)
        .set("Accept", "*/*")
        .set("Accept-Encoding", "identity");
    if let Some((from, to)) = range {
        let value = if to >= OPEN_END { format!("bytes={from}-") } else { format!("bytes={from}-{to}") };
        req = req.set("Range", &value);
    }
    if !job.referer.is_empty() {
        req = req.set("Referer", &job.referer);
    }
    if !job.cookie.is_empty() {
        req = req.set("Cookie", &job.cookie);
    }
    if !job.login.is_empty() {
        let pair = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", job.login, job.password));
        req = req.set("Authorization", &format!("Basic {pair}"));
    }
    let resp = req.call().map_err(|e| match e {
        ureq::Error::Status(code, r) => Refused {
            text: match code {
                401 | 407 => "The server asks for a login and password (401)".into(),
                403 => "The server refused access to this file (403)".into(),
                404 | 410 => format!("The file was not found on the server ({code})"),
                _ => format!("The server answered {code} {}", r.status_text()),
            },
            status: code,
        },
        ureq::Error::Transport(t) => Refused {
            text: format!("Cannot connect: {t}"),
            status: 0,
        },
    })?;

    let partial = resp.status() == 206;
    let header = |n: &str| resp.header(n).unwrap_or("").trim().to_string();
    let total = if partial {
        header("content-range").rsplit('/').next().and_then(|t| t.parse().ok()).unwrap_or(0)
    } else {
        header("content-length").parse().unwrap_or(0)
    };
    let mut name = disposition_name(&header("content-disposition"))
        .unwrap_or_else(|| crate::model::name_from_url(resp.get_url()));
    if extension(&name).is_empty() && resp.content_type() == "text/html" {
        name.push_str(".html");
    }
    Ok(Opened {
        partial,
        total,
        etag: header("etag"),
        last_modified: header("last-modified"),
        name,
        reader: resp.into_reader(),
    })
}

/// `filename*=UTF-8''…` first, then `filename="…"`.
pub fn disposition_name(value: &str) -> Option<String> {
    let mut plain = None;
    for part in value.split(';').skip(1) {
        let Some((key, val)) = part.split_once('=') else { continue };
        let val = val.trim().trim_matches('"');
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                let encoded = val.rsplit('\'').next().unwrap_or(val);
                return Some(clean_name(&percent_decode(encoded)));
            }
            "filename" if !val.is_empty() => plain = Some(clean_name(val)),
            _ => {}
        }
    }
    plain
}

/// The first request for a file. Servers that can't do ranges, and empty
/// files (which answer 416), get asked again without one.
fn open_first(agent: &ureq::Agent, job: &Job, from: u64) -> Result<Opened, Refused> {
    match request(agent, job, Some((from, OPEN_END))) {
        Err(r) if r.status == 416 => request(agent, job, None),
        other => other,
    }
}

pub struct Found {
    pub name: String,
    pub total: u64,
    pub resumable: bool,
}

/// Looks at a link without downloading it, for the file information window.
pub fn look_up(job: &Job) -> Result<Found, String> {
    let agent = agent(&job.net)?;
    let o = open_first(&agent, job, 0).map_err(|r| r.text)?;
    Ok(Found { name: o.name, total: o.total, resumable: o.partial })
}

// ---------------------------------------------------------------------------
// The transfer
// ---------------------------------------------------------------------------

struct Shared<'a> {
    job: &'a Job,
    run: &'a Run,
    agent: &'a ureq::Agent,
    file: &'a File,
    splittable: bool,
    fatal: Mutex<Option<String>>,
    last_error: Mutex<String>,
}

fn transfer(job: &Job, run: &Run) -> Result<Outcome, String> {
    std::fs::create_dir_all(&job.folder).map_err(|e| format!("Cannot create the folder: {e}"))?;
    let agent = agent(&job.net)?;
    let part = part_path(&job.folder, &job.file_name);
    *run.conns.lock().unwrap() = vec![Conn { info: "Connecting...", downloaded: 0 }];

    let mut have = part.exists() && job.total > 0 && !job.segments.is_empty() && !job.only_if_changed;
    let mut tries = 0;
    let first = loop {
        if !have {
            run.segments.lock().unwrap().clear();
        }
        let from = {
            let segs = run.segments.lock().unwrap();
            if have && segs.iter().all(|s| s.remaining() == 0) {
                drop(segs);
                return finish(job, run, &part);
            }
            segs.iter().find(|s| s.remaining() > 0).map_or(0, Segment::pos)
        };
        match open_first(&agent, job, from) {
            Ok(o) => {
                let same = o.total == job.total && o.etag == job.etag && o.last_modified == job.last_modified;
                if job.only_if_changed && same && job.total > 0 {
                    return Ok(Outcome::Unchanged);
                }
                if have && !(o.partial && same) {
                    // The file changed on the server, or it can't resume:
                    // download it from the beginning.
                    have = false;
                    if o.partial {
                        continue;
                    }
                }
                break o;
            }
            Err(r) if r.passing() && tries < job.net.retries => {
                tries += 1;
                run.info(0, "Connecting...");
                // The original restarts on the timer tick after the timeout
                // check (0x5ad2e0), with no growing wait.
                if !run.sleep(Duration::from_secs(1)) {
                    return Err("Stopped".into());
                }
            }
            Err(r) => return Err(r.text),
        }
    };

    run.total.store(first.total, SeqCst);
    run.resumable.store(if first.partial { 2 } else { 1 }, SeqCst);
    *run.remote.lock().unwrap() = (first.etag.clone(), first.last_modified.clone());

    let Some(pass) = run.pass() else { return Err("Stopped".into()) };
    let file = if have {
        std::fs::OpenOptions::new().write(true).open(&part)
    } else {
        File::create(&part)
    }
    .map_err(|e| format!("Cannot write to the folder: {e}"))?;
    if !have {
        let end = if first.total == 0 { OPEN_END } else { first.total - 1 };
        *run.segments.lock().unwrap() = vec![Segment { start: 0, end, ..Default::default() }];
        if first.total > 0 {
            make_sparse(&file);
            file.set_len(first.total).map_err(|e| format!("Not enough space for the file: {e}"))?;
        }
    }

    drop(pass);

    let shared = Shared {
        job,
        run,
        agent: &agent,
        file: &file,
        splittable: first.partial && first.total > 0,
        fatal: Mutex::new(None),
        last_error: Mutex::new(String::new()),
    };
    let mut reader = Some(first.reader);
    let mut idle_rounds = 0;
    loop {
        let before = run.done();
        fill(&shared, reader.take());
        if run.stopped() {
            return Err("Stopped".into());
        }
        if let Some(text) = shared.fatal.lock().unwrap().take() {
            return Err(text);
        }
        if run.segments.lock().unwrap().iter().all(|s| s.remaining() == 0) {
            break;
        }
        // Something is still missing: every connection gave up on it.
        idle_rounds = if run.done() > before { 0 } else { idle_rounds + 1 };
        if idle_rounds >= job.net.retries.max(1) || !shared.splittable {
            return Err(shared.last_error.lock().unwrap().clone());
        }
        run.sleep(Duration::from_secs(1 << idle_rounds.min(4)));
    }
    drop(file);
    run.total.store(run.done(), SeqCst);
    finish(job, run, &part)
}

/// Runs the connections until none of them has anything left to do.
fn fill(shared: &Shared, first: Option<Box<dyn Read + Send + Sync>>) {
    let run = shared.run;
    let missing: u64 = {
        let mut segs = run.segments.lock().unwrap();
        segs.iter_mut().for_each(|s| s.owner = None);
        segs.iter().map(Segment::remaining).sum()
    };
    let count = if shared.splittable { connections_for_size(missing, shared.job.connections) } else { 1 } as usize;
    *run.conns.lock().unwrap() = vec![Conn { info: "Connecting...", downloaded: 0 }; count];
    run.alive.store(count, SeqCst);
    // The answer that is already open belongs to the first missing part.
    let first = first.and_then(|r| claim(shared, 0).map(|i| (i, r)));
    std::thread::scope(|scope| {
        let mut first = first;
        for conn in 0..count {
            let opened = first.take();
            scope.spawn(move || {
                connection(shared, conn, opened);
                run.info(conn, "Disconnect.");
                run.alive.fetch_sub(1, SeqCst);
            });
        }
    });
}

/// Finds work for a connection: a part nobody fills, or else the second half
/// of the largest missing stretch.
fn claim(shared: &Shared, conn: usize) -> Option<usize> {
    let mut segs = shared.run.segments.lock().unwrap();
    if let Some(i) = segs.iter().position(|s| s.owner.is_none() && s.remaining() > 0) {
        segs[i].owner = Some(conn);
        return Some(i);
    }
    if !shared.splittable {
        return None;
    }
    let i = (0..segs.len()).max_by_key(|&i| segs[i].remaining())?;
    let new = split(&mut segs[i])?;
    segs.push(Segment { owner: Some(conn), ..new });
    Some(segs.len() - 1)
}

pub fn split(seg: &mut Segment) -> Option<Segment> {
    let gap = seg.remaining();
    if gap < MIN_SPLIT {
        return None;
    }
    // The last half goes to the new connection (end - gap / 2).
    let middle = seg.end - gap / 2;
    let new = Segment { start: middle, end: seg.end, ..Default::default() };
    seg.end = middle - 1;
    Some(new)
}

type Body = Box<dyn Read + Send + Sync>;

fn connection(shared: &Shared, conn: usize, mut opened: Option<(usize, Body)>) {
    let run = shared.run;
    loop {
        let (index, mut body) = match opened.take() {
            Some((i, b)) => (i, Some(b)),
            None => match claim(shared, conn) {
                Some(i) => (i, None),
                None => return,
            },
        };
        let mut tries = 0;
        loop {
            let before = run.segments.lock().unwrap()[index].done;
            let result = match body.take() {
                Some(b) => receive(shared, conn, index, b),
                None => reopen(shared, conn, index).and_then(|b| match b {
                    Some(b) => receive(shared, conn, index, b),
                    None => Ok(()),
                }),
            };
            if run.stopped() || shared.fatal.lock().unwrap().is_some() {
                return;
            }
            let Err(r) = result else { break };
            *shared.last_error.lock().unwrap() = r.text;
            if run.segments.lock().unwrap()[index].done > before {
                tries = 0;
            }
            tries += 1;
            // A server that turns this connection away while others work gets
            // left alone; its part waits for one of them.
            let turned_away = r.status != 0 && run.alive.load(SeqCst) > 1;
            if turned_away || tries > shared.job.net.retries {
                run.segments.lock().unwrap()[index].owner = None;
                return;
            }
            run.info(conn, "Connecting...");
            if !run.sleep(Duration::from_secs(1)) {
                return;
            }
        }
    }
}

/// Asks for the rest of a part. `None` when there is nothing left of it.
fn reopen(shared: &Shared, conn: usize, index: usize) -> Result<Option<Body>, Refused> {
    let seg = shared.run.segments.lock().unwrap()[index];
    if seg.remaining() == 0 {
        return Ok(None);
    }
    if !shared.splittable {
        // No ranges here: the only way on is from the beginning.
        shared.run.segments.lock().unwrap()[index].done = 0;
    }
    shared.run.info(conn, "Send GET...");
    let range = shared.splittable.then_some((seg.pos(), seg.end));
    let o = request(shared.agent, shared.job, range)?;
    let total = shared.run.total();
    if shared.splittable && (!o.partial || o.total != total || o.etag != shared.run.remote.lock().unwrap().0) {
        return Err(Refused {
            text: "The server sent a different file than before".into(),
            status: 1,
        });
    }
    Ok(Some(o.reader))
}

fn receive(shared: &Shared, conn: usize, index: usize, mut body: Body) -> Result<(), Refused> {
    let run = shared.run;
    let broken = |text: String| Refused { text, status: 0 };
    run.info(conn, "Receiving data...");
    let mut buf = vec![0u8; CHUNK];
    loop {
        // The end may have moved closer: another connection took the rest.
        let seg = run.segments.lock().unwrap()[index];
        if seg.remaining() == 0 {
            return Ok(());
        }
        let mut want = seg.remaining().min(CHUNK as u64) as usize;
        let limit = run.limit.load(SeqCst);
        if limit > 0 {
            want = want.min((limit / 16).clamp(512, CHUNK as u64) as usize);
        }
        let n = body.read(&mut buf[..want]).map_err(|e| broken(format!("The connection was lost: {e}")))?;
        if run.stopped() {
            return Ok(());
        }
        if n == 0 {
            if seg.end == OPEN_END {
                // Unknown size: the end of the answer is the end of the file.
                let mut segs = run.segments.lock().unwrap();
                if segs[index].done == 0 {
                    segs.clear();
                } else {
                    segs[index].end = seg.pos() - 1;
                }
                return Ok(());
            }
            return Err(broken("The server closed the connection too early".into()));
        }
        let Some(pass) = run.pass() else { return Ok(()) };
        if let Err(e) = write_at(shared.file, &buf[..n], seg.pos()) {
            *shared.fatal.lock().unwrap() = Some(format!("Cannot write the file: {e}"));
            return Ok(());
        }
        {
            // Bytes count only once they are on disk.
            let mut segs = run.segments.lock().unwrap();
            let s = &mut segs[index];
            s.done += (n as u64).min(s.remaining());
        }
        drop(pass);
        if let Some(c) = run.conns.lock().unwrap().get_mut(conn) {
            c.downloaded += n as u64;
        }
        run.throttle(n);
    }
}

fn finish(job: &Job, run: &Run, part: &std::path::Path) -> Result<Outcome, String> {
    let mut name = job.file_name.clone();
    if !job.overwrite && !job.only_if_changed {
        name = numbered_name(&name, |n| job.folder.join(n).exists());
    }
    let target = job.folder.join(&name);
    // A virus scanner may hold the file for a moment.
    let mut last = String::new();
    for _ in 0..10 {
        let Some(_pass) = run.pass() else { return Err("Stopped".into()) };
        match std::fs::rename(part, &target) {
            Ok(()) => {
                if job.server_date {
                    let when = run.remote.lock().unwrap().1.clone();
                    if let (Ok(t), Ok(f)) = (
                        chrono::DateTime::parse_from_rfc2822(&when),
                        std::fs::OpenOptions::new().write(true).open(&target),
                    ) {
                        let _ = f.set_modified(t.into());
                    }
                }
                let done = Outcome::Complete { file_name: name };
                // Said before a stop can come in between.
                *run.outcome.lock().unwrap() = Some(done.clone());
                return Ok(done);
            }
            Err(e) => last = e.to_string(),
        }
        drop(_pass);
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(format!("The file is complete but can't be renamed: {last}"))
}

// ---------------------------------------------------------------------------
// Disk
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn write_at(file: &File, mut buf: &[u8], mut at: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        match file.seek_write(buf, at)? {
            0 => return Err(std::io::ErrorKind::WriteZero.into()),
            n => {
                buf = &buf[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, buf, at)
}

/// Without this, Windows fills the file with zeros up to the first far write,
/// which stalls big downloads at the start. macOS and Linux don't need it.
#[cfg(windows)]
fn make_sparse(file: &File) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::{Ioctl::FSCTL_SET_SPARSE, IO::DeviceIoControl};
    let mut out = 0u32;
    // SAFETY: the handle is open for the whole call and no buffers are passed.
    unsafe {
        DeviceIoControl(
            file.as_raw_handle() as _,
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut out,
            std::ptr::null_mut(),
        );
    }
}

#[cfg(not(windows))]
fn make_sparse(_: &File) {}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn connection_count_follows_the_missing_bytes() {
        assert_eq!(connections_for_size(0x2800, 8), 1);
        assert_eq!(connections_for_size(0x2800 * 3, 8), 3);
        assert_eq!(connections_for_size(1 << 30, 8), 8);
        assert_eq!(connections_for_size(1 << 30, 99), 32);
    }

    #[test]
    fn a_part_is_halved_only_when_it_is_big_enough() {
        let mut s = Segment { start: 0, end: 99_999, done: 20_000, owner: None };
        let new = split(&mut s).unwrap();
        assert_eq!((s.end, new.start, new.end), (59_998, 59_999, 99_999));
        assert_eq!(s.remaining() + new.remaining(), 80_000);
        let mut small = Segment { start: 0, end: MIN_SPLIT - 2, ..Default::default() };
        assert!(split(&mut small).is_none());
    }

    #[test]
    fn names_from_the_server() {
        let n = |v: &str| disposition_name(v);
        assert_eq!(n("attachment; filename=\"a b.zip\"").unwrap(), "a b.zip");
        assert_eq!(n("attachment; filename=x.zip; filename*=UTF-8''%E1%BA%A3nh.zip").unwrap(), "ảnh.zip");
        assert_eq!(n("attachment; filename=\"../../x.exe\"").unwrap(), "x.exe");
        assert!(n("inline").is_none());
    }

    #[derive(Clone, Copy, Default)]
    pub struct Server {
        pub no_ranges: bool,
        pub no_length: bool,
        /// Close the connection after this many bytes.
        pub cut: usize,
        /// Turn away requests beyond this many at once.
        pub max: usize,
        /// Milliseconds between 16 KB blocks.
        pub slow: u64,
        pub etag: u32,
    }

    /// A small web server on this computer for the tests below.
    pub fn serve(data: Arc<Vec<u8>>, o: Server) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file.bin", listener.local_addr().unwrap());
        let peak = Arc::new(AtomicUsize::new(0));
        let open = Arc::new(AtomicUsize::new(0));
        let seen = peak.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (Ok(mut stream), data) = (stream, data.clone()) else { continue };
                let (open, peak) = (open.clone(), peak.clone());
                std::thread::spawn(move || {
                    let mut range = None;
                    for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                        let line = line.unwrap_or_default().to_ascii_lowercase();
                        if let Some(r) = line.strip_prefix("range: bytes=") {
                            let (a, b) = r.split_once('-').unwrap();
                            let b = b.parse().unwrap_or(data.len() - 1);
                            range = Some((a.parse::<usize>().unwrap(), b));
                        }
                        if line.is_empty() {
                            break;
                        }
                    }
                    let now = open.fetch_add(1, SeqCst) + 1;
                    peak.fetch_max(now, SeqCst);
                    if o.max > 0 && now > o.max {
                        let _ = stream.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    } else {
                        let (body, head) = match range.filter(|_| !o.no_ranges) {
                            Some((a, b)) => (
                                &data[a..=b],
                                format!("206 Partial\r\nContent-Range: bytes {a}-{b}/{}", data.len()),
                            ),
                            None => (&data[..], "200 OK".to_string()),
                        };
                        let length = if o.no_length { String::new() } else { format!("Content-Length: {}\r\n", body.len()) };
                        let _ = write!(
                            stream,
                            "HTTP/1.1 {head}\r\n{length}ETag: \"{}\"\r\nConnection: close\r\n\r\n",
                            o.etag
                        );
                        let body = if o.cut > 0 { &body[..body.len().min(o.cut)] } else { body };
                        for block in body.chunks(16 * 1024) {
                            if stream.write_all(block).is_err() {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(o.slow));
                        }
                    }
                    open.fetch_sub(1, SeqCst);
                });
            }
        });
        (url, seen)
    }

    pub fn data(len: usize) -> Arc<Vec<u8>> {
        let mut x = 0x1234_5678u32;
        Arc::new(
            (0..len)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x as u8
                })
                .collect(),
        )
    }

    fn job(url: &str, test: &str) -> Job {
        let folder = std::env::temp_dir().join(format!("ig-test-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        Job {
            url: url.into(),
            folder,
            file_name: "file.bin".into(),
            login: String::new(),
            password: String::new(),
            referer: String::new(),
            cookie: String::new(),
            net: Net { user_agent: "test".into(), proxy: None, connect_timeout: 5, idle_timeout: 5, retries: 3 },
            connections: 8,
            segments: Vec::new(),
            total: 0,
            etag: String::new(),
            last_modified: String::new(),
            overwrite: false,
            server_date: false,
            only_if_changed: false,
        }
    }

    fn wait(run: &Run) -> Outcome {
        for _ in 0..3000 {
            if let Some(o) = run.outcome() {
                return o;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the transfer never ended");
    }

    fn check(job: &Job, run: &Run, data: &[u8]) {
        let done = wait(run);
        assert_eq!(done, Outcome::Complete { file_name: "file.bin".into() });
        assert!(std::fs::read(job.folder.join("file.bin")).unwrap() == data, "the bytes differ");
        assert!(!part_path(&job.folder, "file.bin").exists());
        let _ = std::fs::remove_dir_all(&job.folder);
    }

    /// Carries what a stopped transfer had into the next one, as the window does.
    fn carry(job: &mut Job, run: &Run) {
        let mut item = Item::default();
        run.copy_into(&mut item);
        job.segments = item.segments;
        job.total = item.total;
        job.etag = item.etag;
        job.last_modified = item.last_modified;
    }

    #[test]
    fn eight_connections_build_the_same_file() {
        let d = data(3_000_000);
        let (url, peak) = serve(d.clone(), Server { slow: 5, ..Default::default() });
        let j = job(&url, "eight");
        let run = start(j.clone(), 0, || {});
        check(&j, &run, &d);
        assert_eq!(run.conns.lock().unwrap().len(), 8);
        // The server still counts a connection for a moment after it was
        // closed here, so it may see a few more than eight.
        assert!(peak.load(SeqCst) >= 8);
        assert!(run.segments.lock().unwrap().len() >= 8);
    }

    #[test]
    fn stop_and_resume_keeps_what_was_downloaded() {
        let d = data(2_000_000);
        let (url, _) = serve(d.clone(), Server { slow: 20, ..Default::default() });
        let mut j = job(&url, "resume");
        let run = start(j.clone(), 0, || {});
        std::thread::sleep(Duration::from_millis(300));
        run.stop();
        carry(&mut j, &run);
        let kept: u64 = j.segments.iter().map(|s| s.done).sum();
        assert!(kept > 0 && kept < d.len() as u64, "kept {kept}");
        let again = start(j.clone(), 0, || {});
        check(&j, &again, &d);
        let new: u64 = again.conns.lock().unwrap().iter().map(|c| c.downloaded).sum();
        assert!(new <= d.len() as u64 - kept + 8 * CHUNK as u64, "downloaded {new} again after {kept}");
    }

    #[test]
    fn a_changed_file_starts_over() {
        let old = data(1_000_000);
        let (url, _) = serve(old, Server { slow: 80, etag: 1, ..Default::default() });
        let mut j = job(&url, "changed");
        let run = start(j.clone(), 0, || {});
        std::thread::sleep(Duration::from_millis(200));
        run.stop();
        assert!(run.done() > 0 && run.outcome() != Some(Outcome::Complete { file_name: "file.bin".into() }));
        carry(&mut j, &run);
        let new = Arc::new(vec![7u8; 1_000_000]);
        let (url, _) = serve(new.clone(), Server { etag: 2, ..Default::default() });
        j.url = url;
        let again = start(j.clone(), 0, || {});
        check(&j, &again, &new);
    }

    #[test]
    fn nothing_is_written_after_a_stop() {
        let d = data(2_000_000);
        let (url, _) = serve(d.clone(), Server { slow: 1, ..Default::default() });
        for round in 0..10 {
            let j = job(&url, &format!("after{round}"));
            let run = start(j.clone(), 0, || {});
            std::thread::sleep(Duration::from_millis(10 + round * 6));
            run.stop();
            // Another transfer may own the file from here on.
            std::fs::create_dir_all(&j.folder).unwrap();
            let part = part_path(&j.folder, "file.bin");
            std::fs::write(&part, vec![0u8; d.len()]).unwrap();
            std::thread::sleep(Duration::from_millis(120));
            assert!(std::fs::read(&part).unwrap().iter().all(|b| *b == 0), "round {round}");
            let _ = std::fs::remove_dir_all(&j.folder);
        }
    }

    #[test]
    fn lost_connections_pick_up_where_they_were() {
        let d = data(1_500_000);
        let (url, _) = serve(d.clone(), Server { cut: 120_000, ..Default::default() });
        let mut j = job(&url, "cut");
        j.connections = 4;
        let run = start(j.clone(), 0, || {});
        check(&j, &run, &d);
    }

    #[test]
    fn a_busy_server_is_served_with_fewer_connections() {
        let d = data(1_000_000);
        let (url, _) = serve(d.clone(), Server { max: 2, slow: 5, ..Default::default() });
        let j = job(&url, "busy");
        let run = start(j.clone(), 0, || {});
        check(&j, &run, &d);
    }

    #[test]
    fn servers_without_ranges_or_sizes_work() {
        let d = data(400_000);
        for (name, o) in [
            ("noranges", Server { no_ranges: true, ..Default::default() }),
            ("nolength", Server { no_ranges: true, no_length: true, ..Default::default() }),
        ] {
            let (url, _) = serve(d.clone(), o);
            let j = job(&url, name);
            let run = start(j.clone(), 0, || {});
            check(&j, &run, &d);
            assert_eq!(run.total(), d.len() as u64);
            assert_eq!(run.resumable(), Some(false));
        }
    }

    #[test]
    fn the_speed_limit_holds() {
        let d = data(300_000);
        let (url, _) = serve(d.clone(), Server::default());
        let j = job(&url, "limit");
        let begin = Instant::now();
        let run = start(j.clone(), 150_000, || {});
        check(&j, &run, &d);
        let s = begin.elapsed().as_secs_f64();
        assert!((1.6..3.5).contains(&s), "300 KB at 150 KB/s took {s:.2} s");
    }

    #[test]
    fn an_existing_file_is_never_replaced_silently() {
        let d = data(50_000);
        let (url, _) = serve(d.clone(), Server::default());
        let j = job(&url, "exists");
        std::fs::create_dir_all(&j.folder).unwrap();
        std::fs::write(j.folder.join("file.bin"), b"mine").unwrap();
        let run = start(j.clone(), 0, || {});
        assert_eq!(wait(&run), Outcome::Complete { file_name: "file_2.bin".into() });
        assert_eq!(std::fs::read(j.folder.join("file.bin")).unwrap(), b"mine");
        let _ = std::fs::remove_dir_all(&j.folder);
    }

    #[test]
    fn synchronizing_skips_a_file_that_did_not_change() {
        let d = data(60_000);
        let (url, _) = serve(d.clone(), Server { etag: 5, ..Default::default() });
        let mut j = job(&url, "sync");
        let run = start(j.clone(), 0, || {});
        wait(&run);
        carry(&mut j, &run);
        j.only_if_changed = true;
        assert_eq!(wait(&start(j.clone(), 0, || {})), Outcome::Unchanged);
        j.etag = "\"4\"".into();
        check(&j, &start(j.clone(), 0, || {}), &d);
    }
}
