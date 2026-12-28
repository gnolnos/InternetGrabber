// The download engine: ask the server for the file, cut it into byte ranges,
// transfer them in parallel and pick up where it left off after a stop.
//
// Every rule implemented here has its source recorded in app/MECHANICS.md.

use crate::model::{Config, Item, PartMeta, Segment, Status};
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const CHUNK: usize = 64 * 1024;
/// Below this size, cutting the file costs more than it saves.
pub const MIN_SPLIT: u64 = 256 * 1024;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) InternetGrabber/1.0";
const ACCEPT: &str = "*/*";

/// Writes `buf` at `offset` without moving a shared file cursor.
/// On failure it reports how many bytes did land, so the caller can trim the
/// half-written tail instead of trusting it.
fn write_at(file: &std::fs::File, buf: &[u8], offset: u64) -> std::io::Result<usize> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut written = 0usize;
        while written < buf.len() {
            match file.seek_write(&buf[written..], offset + written as u64) {
                Ok(0) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::WriteZero,
                        format!("no bytes written after {}", written),
                    ))
                }
                Ok(n) => written += n,
                Err(e) => {
                    if written == 0 {
                        return Err(e);
                    }
                    return Err(std::io::Error::new(
                        e.kind(),
                        format!("{} (after {} of {} bytes)", e, written, buf.len()),
                    ));
                }
            }
        }
        Ok(written)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.write_at(buf, offset)
    }
}

// ---------------------------------------------------------------------------
// Speed limiter, shared by every connection of every file
// ---------------------------------------------------------------------------

pub struct SpeedLimiter {
    pub limit: AtomicU64, // bytes per second, 0 = no limit
    state: Mutex<(Instant, f64)>,
}

impl SpeedLimiter {
    pub fn new() -> Self {
        Self {
            limit: AtomicU64::new(0),
            state: Mutex::new((Instant::now(), 0.0)),
        }
    }

    pub fn set_limit(&self, bps: u64) {
        self.limit.store(bps, Ordering::Relaxed);
    }

    /// Blocks long enough to keep the global rate under the limit.
    pub fn throttle(&self, bytes: usize) {
        let limit = self.limit.load(Ordering::Relaxed);
        if limit == 0 || bytes == 0 {
            return;
        }
        let wait = {
            let mut st = self.state.lock().unwrap();
            let (last, tokens) = &mut *st;
            let now = Instant::now();
            let elapsed = now.duration_since(*last).as_secs_f64();
            *last = now;
            *tokens = (*tokens + elapsed * limit as f64).min(limit as f64);
            *tokens -= bytes as f64;
            if *tokens < 0.0 {
                (-*tokens / limit as f64).min(0.5)
            } else {
                0.0
            }
        };
        if wait > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(wait));
        }
    }
}

// ---------------------------------------------------------------------------
// Start and stop
// ---------------------------------------------------------------------------

/// Starts, or resumes, one item on its own thread. Returns immediately.
pub fn start(item: Arc<Item>, cfg: Config, limiter: Arc<SpeedLimiter>) {
    item.shared.cancel.store(false, Ordering::SeqCst);
    item.set_status(Status::Connecting);
    *item.shared.error.lock().unwrap() = None;
    std::thread::spawn(move || {
        match run(&item, &cfg, &limiter) {
            Ok(()) => {
                item.shared.connections.store(0, Ordering::Relaxed);
                item.shared.rate_bps.store(0, Ordering::Relaxed);
                item.set_status(Status::Complete);
            }
            Err(Abort::Stopped) => {
                item.shared.connections.store(0, Ordering::Relaxed);
                item.shared.rate_bps.store(0, Ordering::Relaxed);
                item.set_status(Status::Stopped);
            }
            Err(Abort::Busy(msg)) | Err(Abort::Failed(msg)) => {
                item.shared.connections.store(0, Ordering::Relaxed);
                item.shared.rate_bps.store(0, Ordering::Relaxed);
                *item.shared.error.lock().unwrap() = Some(msg);
                item.set_status(Status::Failed);
            }
        }
    });
}

pub fn stop(item: &Item) {
    item.shared.cancel.store(true, Ordering::SeqCst);
}

enum Abort {
    Stopped,
    Failed(String),
    /// The server asked for fewer connections (HTTP 429).
    Busy(String),
}

// ---------------------------------------------------------------------------
// The item thread
// ---------------------------------------------------------------------------

/// Seconds of silence a connection tolerates, straight from the original's
/// state machine — FUN_00595410 (0x595410) line 469 and FUN_005ad2e0
/// (0x5ad2e0) case 6 use the same expression:
///
/// ```text
/// ((-(uint)(*(int *)(conn + 0x14c) != 2) & 0xfffffef2) + 300)
/// ```
///
/// The mask is -270, so the wait is 300 s while the connection sits in state 2
/// (waiting for the server's answer) and 30 s in every other state, which is
/// the same 0x1e the plain `if (iVar10 < 0x1e)` comparisons test on those paths.
pub fn wait_seconds(state_two: bool) -> u64 {
    let adjust: i64 = if state_two { 0 } else { 0xffff_fef2u32 as i32 as i64 };
    (adjust + 300) as u64
}

fn build_agent(cfg: &Config) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(USER_AGENT)
        .timeout_connect(Duration::from_secs(cfg.connect_timeout_s.max(1)))
        // Restarts the wait after every read: a silent connection is dropped
        // after this many seconds.
        .timeout_read(Duration::from_secs(cfg.idle_timeout_s.max(1)))
        .redirects(10)
        .build()
}

struct Probe {
    total: u64,
    resumable: bool,
}

fn probe(agent: &ureq::Agent, url: &str) -> Result<Probe, Abort> {
    let resp = agent
        .get(url)
        .set("Range", "bytes=0-")
        .set("Accept-Encoding", "identity")
        .set("Accept", ACCEPT)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(429, _) => {
                Abort::Busy("The server is busy (HTTP 429, too many connections)".to_string())
            }
            ureq::Error::Status(code, _) => {
                Abort::Failed(format!("The server answered HTTP {}", code))
            }
            other => Abort::Failed(format!("Cannot connect to the server: {}", other)),
        })?;

    let status = resp.status();
    let resumable = status == 206;
    let mut total = 0u64;
    if resumable {
        if let Some(cr) = resp.header("content-range") {
            if let Some((_, rest)) = cr.split_once('/') {
                total = rest.trim().parse::<u64>().unwrap_or(0);
            }
        }
    }
    if total == 0 {
        if let Some(len) = resp.header("content-length") {
            total = len.trim().parse::<u64>().unwrap_or(0);
        }
    }
    Ok(Probe { total, resumable })
}

fn run(item: &Arc<Item>, cfg: &Config, limiter: &Arc<SpeedLimiter>) -> Result<(), Abort> {
    let _ = std::fs::create_dir_all(&item.folder);
    // A private copy: when a host refuses connections the engine files the
    // number it tolerated (FUN_00503180, 0x503180) and saves the settings.
    let mut cfg = cfg.clone();
    let agent = Arc::new(build_agent(&cfg));

    let mut wanted = cfg.connections_for(&item.url) as usize;
    let mut busy_waits = 0u32;
    let mut total;
    let mut resumable;

    // A server that answers 429 asks for fewer connections: the transfer is
    // restarted with half as many, keeping every byte already received.
    loop {
        let mut meta: Option<PartMeta> = std::fs::read_to_string(item.meta_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
        if let Some(m) = &meta {
            if !item.data_path().exists() || m.url != item.url {
                meta = None;
            }
        }

        match &meta {
            Some(m) => {
                total = m.total;
                resumable = m.resumable;
            }
            None => {
                match probe(&agent, &item.url) {
                    Ok(p) => {
                        total = p.total;
                        resumable = p.resumable;
                    }
                    Err(Abort::Busy(msg)) => {
                        item.shared.cancel.store(false, Ordering::SeqCst);
                        if wanted > 1 {
                            wanted = (wanted / 2).max(1);
                            std::thread::sleep(Duration::from_millis(600));
                            continue;
                        }
                        if busy_waits < 3 {
                            busy_waits += 1;
                            let wait = 2u64 << busy_waits;
                            std::thread::sleep(Duration::from_secs(wait.min(30)));
                            continue;
                        }
                        return Err(Abort::Failed(msg));
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        item.shared.total.store(total, Ordering::Relaxed);
        item.shared.resumable.store(resumable, Ordering::Relaxed);
        if total == 0 {
            return Err(Abort::Failed(
                "The server did not report the file size".to_string(),
            ));
        }
        // The host refused connections, so the number that finally worked is
        // the one to remember for it (FUN_00503180, 0x503180).
        if wanted < cfg.connections_for(&item.url) as usize {
            cfg.record_server_cap(&item.url, wanted as u32);
            cfg.save();
        }

        let segments: Vec<Segment> = match meta {
            Some(m) => m.segments,
            None => {
                let conns = if resumable && total >= MIN_SPLIT {
                    wanted as u32
                } else {
                    1
                };
                split(total, conns)
            }
        };
        let connection_count = segments.len().max(1) as u32;

        *item.shared.segments.lock().unwrap() = segments.clone();
        if !item.data_path().exists() {
            let f = std::fs::File::create(item.data_path())
                .map_err(|e| Abort::Failed(format!("Cannot create the part file: {}", e)))?;
            f.set_len(total)
                .map_err(|e| Abort::Failed(format!("Cannot size the part file: {}", e)))?;
        }
        let done_before: u64 = segments.iter().map(|s| s.done).sum();
        item.shared.done.store(done_before, Ordering::Relaxed);
        write_meta(item, total, resumable, connection_count, &segments);

        if item.shared.cancel.load(Ordering::SeqCst) {
            return Err(Abort::Stopped);
        }

        item.set_status(Status::Downloading);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(item.data_path())
            .map_err(|e| Abort::Failed(format!("Cannot open the part file: {}", e)))?;

        match transfer(item, &agent, limiter, &cfg, &file, segments, total, resumable) {
            Ok(()) => {
                if wanted < cfg.connections_for(&item.url) as usize {
                    cfg.record_server_cap(&item.url, wanted as u32);
                    cfg.save();
                }
                break;
            }
            Err(Abort::Busy(msg)) => {
                // The server asked for fewer connections: keep every byte
                // already received, reset the stop flag the failure set and
                // try again with half as many connections.
                item.shared.cancel.store(false, Ordering::SeqCst);
                if wanted > 1 {
                    wanted = (wanted / 2).max(1);
                    std::thread::sleep(Duration::from_millis(600));
                    continue;
                }
                // A single connection is still refused: wait it out a few
                // times before calling the download failed.
                if busy_waits < 3 {
                    busy_waits += 1;
                    let wait = 2u64 << busy_waits;
                    std::thread::sleep(Duration::from_secs(wait.min(30)));
                    continue;
                }
                return Err(Abort::Failed(msg));
            }
            Err(e) => return Err(e),
        }
    }

    // Done: drop the part markers and keep the real file.
    let final_path = item.final_path();
    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(item.data_path(), &final_path)
        .map_err(|e| Abort::Failed(format!("Cannot keep the finished file: {}", e)))?;
    let _ = std::fs::remove_file(item.meta_path());
    item.shared.done.store(total, Ordering::Relaxed);
    Ok(())
}

/// Runs every byte range once, with `segments.len()` connections.
#[allow(clippy::too_many_arguments)]
fn transfer(
    item: &Arc<Item>,
    agent: &Arc<ureq::Agent>,
    limiter: &Arc<SpeedLimiter>,
    cfg: &Config,
    file: &std::fs::File,
    segments: Vec<Segment>,
    total: u64,
    resumable: bool,
) -> Result<(), Abort> {
    let connection_count = segments.len().max(1) as u32;
    let file = Arc::new(file.try_clone().map_err(|e| {
        Abort::Failed(format!("Cannot open the part file: {}", e))
    })?);
    let segments_shared = Arc::new(Mutex::new(segments));

    // Keeps the part file description current while data flows.
    let watcher_stop = Arc::new(AtomicU64::new(0));
    {
        let item = item.clone();
        let segs = segments_shared.clone();
        let flag = watcher_stop.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(900));
            if flag.load(Ordering::Relaxed) != 0 {
                break;
            }
            let snapshot = segs.lock().unwrap().clone();
            write_meta(&item, total, resumable, connection_count, &snapshot);
        });
    }

    let mut handles = Vec::new();
    for worker in 0..connection_count as usize {
        let item = item.clone();
        let agent = agent.clone();
        let limiter = limiter.clone();
        let file = file.clone();
        let segs = segments_shared.clone();
        let cfg = cfg.clone();
        handles.push(std::thread::spawn(move || {
            item.shared.connections.fetch_add(1, Ordering::Relaxed);
            let result = worker_loop(&item, &agent, &limiter, &file, &segs, &cfg, worker);
            item.shared.connections.fetch_sub(1, Ordering::Relaxed);
            result
        }));
    }

    let mut failure: Option<Abort> = None;
    for h in handles {
        match h.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                item.shared.cancel.store(true, Ordering::SeqCst);
                if failure.is_none() {
                    failure = Some(e);
                }
            }
            Err(_) => {
                if failure.is_none() {
                    failure = Some(Abort::Failed("A connection stopped unexpectedly".into()));
                }
            }
        }
    }
    watcher_stop.store(1, Ordering::Relaxed);

    let snapshot = segments_shared.lock().unwrap().clone();
    *item.shared.segments.lock().unwrap() = snapshot.clone();
    write_meta(item, total, resumable, connection_count, &snapshot);

    if let Some(e) = failure {
        return Err(e);
    }
    if item.shared.cancel.load(Ordering::SeqCst) {
        return Err(Abort::Stopped);
    }
    if snapshot.iter().any(|s| s.remaining() > 0) {
        return Err(Abort::Stopped);
    }
    Ok(())
}

fn split(total: u64, connections: u32) -> Vec<Segment> {
    let n = connections.clamp(1, 32) as u64;
    if total == 0 {
        return vec![Segment {
            start: 0,
            end: 0,
            done: 0,
        }];
    }
    let mut out = Vec::new();
    let mut start = 0u64;
    for i in 0..n {
        let remaining = total - start;
        let parts_left = n - i;
        if remaining == 0 {
            break;
        }
        let size = remaining / parts_left;
        let end = if i + 1 == n { total - 1 } else { start + size - 1 };
        out.push(Segment {
            start,
            end,
            done: 0,
        });
        start = end + 1;
    }
    out
}

fn write_meta(item: &Item, total: u64, resumable: bool, connections: u32, segments: &[Segment]) {
    let meta = PartMeta {
        url: item.url.clone(),
        total,
        resumable,
        connections,
        segments: segments.to_vec(),
    };
    if let Ok(text) = serde_json::to_string(&meta) {
        let tmp = item.folder.join(format!("{}.idmpart.json.tmp", item.file_name));
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(tmp, item.meta_path());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn worker_loop(
    item: &Arc<Item>,
    agent: &ureq::Agent,
    limiter: &Arc<SpeedLimiter>,
    file: &std::fs::File,
    segs: &Arc<Mutex<Vec<Segment>>>,
    cfg: &Config,
    worker: usize,
) -> Result<(), Abort> {
    let count = segs.lock().unwrap().len().max(1);
    let mut idx = worker;
    while idx < count {
        if item.shared.cancel.load(Ordering::SeqCst) {
            return Err(Abort::Stopped);
        }
        let (start, end, done) = {
            let s = segs.lock().unwrap();
            let seg = s[idx];
            (seg.start, seg.end, seg.done)
        };
        if done < end.saturating_sub(start) + 1 {
            let mut attempt = 0u32;
            loop {
                if item.shared.cancel.load(Ordering::SeqCst) {
                    return Err(Abort::Stopped);
                }
                match fetch_range(item, agent, limiter, file, segs, idx, start, end) {
                    Ok(()) => break,
                    Err(Abort::Stopped) => return Err(Abort::Stopped),
                    Err(Abort::Busy(msg)) => return Err(Abort::Busy(msg)),
                    Err(Abort::Failed(msg)) => {
                        attempt += 1;
                        if attempt > cfg.max_retries {
                            return Err(Abort::Failed(msg));
                        }
                        // The original numbers its restarts: "Connection
                        // restarted because of timeout (1)" .. "(3)"
                        // (state machine at 0x595410, three variants).
                        eprintln!(
                            "Connection restarted because of timeout ({})",
                            attempt
                        );
                        // The wait between restarts is our own choice; the
                        // original's back-off length was not recovered.
                        let wait = (1u64 << attempt.min(5)).min(30);
                        std::thread::sleep(Duration::from_secs(wait));
                    }
                }
            }
        }
        idx += count;
    }
    Ok(())
}

fn fetch_range(
    item: &Arc<Item>,
    agent: &ureq::Agent,
    limiter: &Arc<SpeedLimiter>,
    file: &std::fs::File,
    segs: &Arc<Mutex<Vec<Segment>>>,
    idx: usize,
    start: u64,
    end: u64,
) -> Result<(), Abort> {
    let mut offset = start + segs.lock().unwrap()[idx].done;
    if offset > end {
        return Ok(());
    }
    // `Range: bytes=%I64d-%I64d`
    let range = format!("bytes={}-{}", offset, end);
    let resp = agent
        .get(&item.url)
        .set("Range", &range)
        .set("Accept-Encoding", "identity")
        .set("Accept", ACCEPT)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(429, _) => Abort::Busy(
                "The server is busy (HTTP 429, too many connections)".to_string(),
            ),
            ureq::Error::Status(503, _) => {
                Abort::Failed("The server is not available (HTTP 503)".to_string())
            }
            other => Abort::Failed(format!("Connection restarted because of timeout: {}", other)),
        })?;

    if resp.status() == 200 && offset > 0 {
        return Err(Abort::Failed(
            "The server does not support resume".to_string(),
        ));
    }
    let mut reader = resp.into_reader();
    let mut buf = vec![0u8; CHUNK];
    // A block counts only once it is on disk in full: the original keeps the
    // same boundary and, when a connection dies, logs
    // "Truncate file, delete %ld bytes" for the part it had not committed
    // (0x5ad2e0, state 6, committed position in +0xc89). Bytes that arrived
    // and were written whole are kept, so a timeout resumes where it stopped.
    let mut committed = start + segs.lock().unwrap()[idx].done;
    loop {
        if item.shared.cancel.load(Ordering::SeqCst) {
            return Err(Abort::Stopped);
        }
        let want = (end - offset + 1).min(CHUNK as u64) as usize;
        let n = match reader.read(&mut buf[..want]) {
            Ok(n) => n,
            Err(e) => {
                return Err(Abort::Failed(format!(
                    "The data transfer was interrupted: {}",
                    e
                )));
            }
        };
        if n == 0 {
            break;
        }
        match write_at(file, &buf[..n], offset) {
            Ok(written) if written == n => {
                offset += n as u64;
                committed = offset;
                segs.lock().unwrap()[idx].done = committed - start;
                item.shared.done.fetch_add(n as u64, Ordering::Relaxed);
                limiter.throttle(n);
            }
            Ok(written) => {
                // A short write: drop the tail so the retry rewrites it.
                rollback(segs, idx, start, committed, (n - written) as u64);
                return Err(Abort::Failed(
                    "Cannot write the file: the disk accepted only part of the block".to_string(),
                ));
            }
            Err(e) => {
                // The block may have landed half-way before the disk failed.
                let landed = parse_landed(&e);
                rollback(segs, idx, start, committed, landed);
                return Err(Abort::Failed(format!("Cannot write the file: {}", e)));
            }
        }
        if offset > end {
            break;
        }
    }
    Ok(())
}

/// Rewinds the part to `committed` and says so, the way the original logs
/// `Truncate file, delete %ld bytes`. The bytes stay in the shared file until
/// the retry overwrites them — truncating a file that other connections are
/// still writing into would throw their data away too.
fn rollback(
    segs: &Arc<Mutex<Vec<Segment>>>,
    idx: usize,
    start: u64,
    committed: u64,
    tail: u64,
) {
    if tail > 0 {
        eprintln!("Truncate file, delete {} bytes", tail);
    }
    segs.lock().unwrap()[idx].done = committed - start;
}

/// Bytes the failed write had already put on disk, when the message says so.
fn parse_landed(e: &std::io::Error) -> u64 {
    let text = e.to_string();
    text.split("after ")
        .nth(1)
        .and_then(|rest| rest.split(" of ").next())
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_waits_30_or_300_seconds() {
        // FUN_00595410 (0x595410) and FUN_005ad2e0 (0x5ad2e0): 300 s while the
        // connection waits for the server, 30 s in every other state.
        assert_eq!(wait_seconds(true), 300);
        assert_eq!(wait_seconds(false), 30);

        let cfg = crate::model::Config::default();
        assert_eq!(cfg.connect_timeout_s, 300);
        assert_eq!(cfg.idle_timeout_s, 30);
    }
}
