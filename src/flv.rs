// Reading FLV files: what the picture and the sound are, how long they run,
// and whether the file is whole. The numbers and the rule for "whole" come
// from the original's own checks (see MECHANICS.md, section 12).

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

/// Every FLV file starts with these three bytes; the original compares three
/// bytes with the text at 0x779aa4 (`0x59e570`).
pub const SIGNATURE: &[u8; 3] = b"FLV";
/// The first tag starts after the 9-byte header and its 4-byte size, at 13
/// (`0x59e570`: `mov esi,0xd`).
pub const FIRST_TAG: u64 = 13;
/// A tag's own header is 11 bytes (`0x59e570`: `push 0xb`).
pub const TAG_HEAD: u64 = 11;
/// Tag kinds: sound, picture, and the block that carries the metadata.
pub const AUDIO: u8 = 8;
pub const VIDEO: u8 = 9;
pub const SCRIPT: u8 = 18;
/// The metadata is looked for in the first 5 MB only
/// (`0x59e570`: `cmp esi,0x500000`).
pub const SCAN_LIMIT: u64 = 5 * 1024 * 1024;
/// A metadata block bigger than this is skipped (`0x59e360`: `cmp edi,0x7d000`).
pub const SCRIPT_LIMIT: usize = 512_000;

/// What one file turned out to be.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub version: u8,
    /// Bytes covered by whole tags; less than `file` means the end is cut.
    pub bytes: u64,
    pub file: u64,
    pub tags: u32,
    pub audio_tags: u32,
    pub video_tags: u32,
    pub script_tags: u32,
    pub keyframes: u32,
    /// The timestamp of the last tag, in milliseconds.
    pub last_ms: u32,
    /// The length the file itself claims, from its metadata.
    pub duration_ms: Option<u32>,
    pub width: u32,
    pub height: u32,
    pub framerate: f32,
    pub video_codec: String,
    pub audio_codec: String,
    pub live: bool,
    pub complete: bool,
    pub why: String,
}

impl Report {
    /// "2:31", or "1:04:09" when it runs past the hour.
    pub fn length(&self) -> String {
        let ms = self.duration_ms.unwrap_or(self.last_ms);
        clock(ms)
    }

    /// "FLV 1" — the container version the file declares.
    pub fn container(&self) -> String {
        format!("FLV {}", self.version)
    }

    /// "640x360" when the metadata says.
    pub fn picture(&self) -> String {
        if self.width > 0 && self.height > 0 {
            format!("{}x{}", self.width, self.height)
        } else {
            String::new()
        }
    }

    /// "H.264 640x360 · AAC · 2:31", for a row in a list.
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let kind = match (self.video_codec.is_empty(), self.audio_codec.is_empty()) {
            (false, _) => self.video_codec.clone(),
            (true, false) => self.audio_codec.clone(),
            _ => String::new(),
        };
        if !kind.is_empty() {
            let picture = self.picture();
            parts.push(if picture.is_empty() { kind } else { format!("{kind} {picture}") });
        }
        if !self.video_codec.is_empty() && !self.audio_codec.is_empty() {
            parts.push(self.audio_codec.clone());
        }
        if self.tags > 0 {
            parts.push(self.length());
        }
        parts.join(" · ")
    }
}

pub fn clock(ms: u32) -> String {
    let total = ms / 1000;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Whether an address or a server's answer says "this is a video file".
/// The original knows the two names and the ending (MECHANICS.md, section 12).
pub fn looks_like(url: &str, content_type: &str) -> bool {
    let kind = content_type.to_ascii_lowercase();
    if kind.contains("flv") {
        return true;
    }
    let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    path.ends_with(".flv")
}

/// Whether the first bytes are an FLV header. A server sometimes sends video
/// without saying what it is; the first three bytes still do.
#[cfg_attr(not(test), allow(dead_code))]
pub fn is_flv(head: &[u8]) -> bool {
    head.len() >= 3 && &head[..3] == SIGNATURE
}

/// Reads a file on disk.
pub fn inspect(path: &Path) -> Result<Report, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    parse(&mut file)
}

/// Reads an FLV held in memory.
#[cfg_attr(not(test), allow(dead_code))]
pub fn parse_bytes(bytes: &[u8]) -> Result<Report, String> {
    parse(&mut Cursor::new(bytes))
}

/// Walks the tags of an FLV from any reader that can seek.
///
/// The bodies are skipped, not read, so a long file costs one seek per tag.
/// Only the metadata block is read, and only while it can still be the first
/// one, inside the first 5 MB.
pub fn parse<R: Read + Seek>(r: &mut R) -> Result<Report, String> {
    let end = r.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    if end < FIRST_TAG {
        return Err("The file is too short to be a video".to_string());
    }
    r.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut head = [0u8; 9];
    r.read_exact(&mut head).map_err(|e| e.to_string())?;
    if &head[..3] != SIGNATURE {
        return Err("This is not an FLV file".to_string());
    }

    let mut report = Report {
        version: head[3],
        file: end,
        complete: false,
        ..Default::default()
    };

    // The 4-byte size that follows the header says where the first tag starts.
    let offset = u32::from_be_bytes([head[5], head[6], head[7], head[8]]) as u64;
    let mut at = if offset >= 9 && offset + 4 <= end { offset + 4 } else { FIRST_TAG };

    let mut meta: Option<Meta> = None;
    let mut whole = true;

    while at < end {
        if at + TAG_HEAD > end {
            // Fewer than eleven bytes left over: the file was cut mid-header.
            whole = false;
            break;
        }
        let mut tag = [0u8; TAG_HEAD as usize];
        r.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
        if r.read_exact(&mut tag).is_err() {
            whole = false;
            break;
        }
        let kind = tag[0] & 0x1f;
        let size = u24(&tag[1..4]);
        let stamp = u24(&tag[4..7]) | ((tag[7] as u32) << 24);
        let body = at + TAG_HEAD;
        let next = body + size as u64 + 4;
        if next > end {
            // The body or its trailing size is missing.
            whole = false;
            break;
        }

        report.tags += 1;
        report.last_ms = stamp;
        match kind {
            AUDIO => {
                report.audio_tags += 1;
                if report.audio_codec.is_empty() && size > 0 {
                    let mut one = [0u8; 1];
                    r.seek(SeekFrom::Start(body)).ok();
                    if r.read_exact(&mut one).is_ok() {
                        report.audio_codec = audio_codec(one[0] >> 4).to_string();
                    }
                }
            }
            VIDEO => {
                report.video_tags += 1;
                if size > 0 {
                    let mut one = [0u8; 1];
                    r.seek(SeekFrom::Start(body)).ok();
                    if r.read_exact(&mut one).is_ok() {
                        // The high four bits say whether this is a key frame.
                        if one[0] >> 4 == 1 {
                            report.keyframes += 1;
                        }
                        if report.video_codec.is_empty() {
                            report.video_codec = video_codec(one[0] & 0x0f).to_string();
                        }
                    }
                }
            }
            SCRIPT => {
                report.script_tags += 1;
                if meta.is_none() && at < SCAN_LIMIT && (size as usize) <= SCRIPT_LIMIT {
                    let mut body_bytes = vec![0u8; size as usize];
                    r.seek(SeekFrom::Start(body)).ok();
                    if r.read_exact(&mut body_bytes).is_ok() {
                        meta = read_meta(&body_bytes);
                    }
                }
            }
            _ => {}
        }

        report.bytes = next;
        at = next;
    }

    if report.tags == 0 {
        return Err("The file holds no video yet".to_string());
    }

    if let Some(m) = meta {
        report.duration_ms = m.duration.map(|s| (s * 1000.0).max(0.0) as u32);
        report.width = m.width;
        report.height = m.height;
        report.framerate = m.framerate;
        report.live = m.live;
        if report.video_codec.is_empty() {
            if let Some(id) = m.video_id {
                report.video_codec = video_codec(id).to_string();
            }
        }
        if report.audio_codec.is_empty() {
            if let Some(id) = m.audio_id {
                report.audio_codec = audio_codec(id).to_string();
            }
        }
    }

    // The original's rule (0x59e6f0): a file with no length to compare is
    // taken as whole; otherwise the last tag has to reach all but one
    // hundredth of the length the metadata claims.
    report.complete = match report.duration_ms {
        _ if !whole => {
            report.why = "The file ends in the middle of a tag".to_string();
            false
        }
        None | Some(0) => true,
        Some(claimed) => {
            let allowed = claimed.saturating_sub(claimed / 100);
            let reached = report.last_ms >= allowed;
            if !reached {
                let short = claimed.saturating_sub(report.last_ms) as f64 / 1000.0;
                report.why = format!("{short:.1} s of it are missing");
            }
            reached
        }
    };
    Ok(report)
}

struct Meta {
    duration: Option<f64>,
    width: u32,
    height: u32,
    framerate: f32,
    video_id: Option<u8>,
    audio_id: Option<u8>,
    live: bool,
}

/// Reads the `onMetaData` block: the length, the picture size and the codecs
/// the file declares. The original looks these names up (0x785868 "duration",
/// 0x7acd04 "isLive", 0x7acd0c "onMetaData").
fn read_meta(body: &[u8]) -> Option<Meta> {
    let mut at = 0;
    match amf(body, &mut at)? {
        Amf::Text(name) if name == "onMetaData" => {}
        _ => return None,
    }
    let fields = match amf(body, &mut at)? {
        Amf::Object(fields) => fields,
        _ => return None,
    };
    let number = |name: &str| {
        fields.iter().find(|(n, _)| n == name).and_then(|(_, v)| match v {
            Amf::Number(x) => Some(*x),
            Amf::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        })
    };
    Some(Meta {
        duration: number("duration"),
        width: number("width").unwrap_or(0.0).max(0.0) as u32,
        height: number("height").unwrap_or(0.0).max(0.0) as u32,
        framerate: number("framerate").unwrap_or(0.0) as f32,
        video_id: number("videocodecid").map(|v| v as u8),
        audio_id: number("audiocodecid").map(|v| v as u8),
        live: number("isLive").is_some_and(|v| v != 0.0),
    })
}

enum Amf {
    Number(f64),
    Bool(bool),
    Text(String),
    Object(Vec<(String, Amf)>),
}

/// One value of the format FLV uses for its metadata blocks.
fn amf(b: &[u8], at: &mut usize) -> Option<Amf> {
    let kind = *b.get(*at)?;
    *at += 1;
    match kind {
        0x00 => {
            let raw: [u8; 8] = b.get(*at..*at + 8)?.try_into().ok()?;
            *at += 8;
            Some(Amf::Number(f64::from_be_bytes(raw)))
        }
        0x01 => {
            let v = *b.get(*at)? != 0;
            *at += 1;
            Some(Amf::Bool(v))
        }
        0x02 => {
            let n = u16::from_be_bytes([*b.get(*at)?, *b.get(*at + 1)?]) as usize;
            *at += 2;
            let text = String::from_utf8_lossy(b.get(*at..*at + n)?).into_owned();
            *at += n;
            Some(Amf::Text(text))
        }
        0x0c => {
            let raw: [u8; 4] = b.get(*at..*at + 4)?.try_into().ok()?;
            let n = u32::from_be_bytes(raw) as usize;
            *at += 4;
            let text = String::from_utf8_lossy(b.get(*at..*at + n)?).into_owned();
            *at += n;
            Some(Amf::Text(text))
        }
        0x03 => pairs(b, at),
        // An ECMA array is the same key/value run, behind a four-byte count.
        0x08 => {
            *at += 4;
            pairs(b, at)
        }
        0x05 | 0x06 => Some(Amf::Object(Vec::new())),
        0x0a => {
            let raw: [u8; 4] = b.get(*at..*at + 4)?.try_into().ok()?;
            let n = u32::from_be_bytes(raw);
            *at += 4;
            for _ in 0..n.min(4096) {
                amf(b, at)?;
            }
            Some(Amf::Object(Vec::new()))
        }
        0x0b => {
            *at += 10;
            Some(Amf::Number(0.0))
        }
        _ => None,
    }
}

/// The key/value run of an object, ended by a short empty key and a 9.
fn pairs(b: &[u8], at: &mut usize) -> Option<Amf> {
    let mut out: Vec<(String, Amf)> = Vec::new();
    loop {
        let n = u16::from_be_bytes([*b.get(*at)?, *b.get(*at + 1)?]) as usize;
        if n == 0 {
            *at += 3;
            return Some(Amf::Object(out));
        }
        let name = String::from_utf8_lossy(b.get(*at + 2..*at + 2 + n)?).into_owned();
        *at += 2 + n;
        let value = amf(b, at)?;
        out.push((name, value));
        if out.len() > 512 {
            return Some(Amf::Object(out));
        }
    }
}

fn u24(b: &[u8]) -> u32 {
    ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32
}

/// The sound formats an FLV names in the top four bits of its first byte.
fn audio_codec(id: u8) -> &'static str {
    match id {
        0 => "PCM",
        1 => "ADPCM",
        2 => "MP3",
        3 => "PCM",
        4..=6 => "Nellymoser",
        7 => "A-law",
        8 => "mu-law",
        10 => "AAC",
        11 => "Speex",
        14 => "MP3",
        _ => "",
    }
}

/// The picture formats an FLV names in the bottom four bits.
fn video_codec(id: u8) -> &'static str {
    match id {
        2 => "Sorenson H.263",
        3 => "Screen video",
        4 => "VP6",
        5 => "VP6 alpha",
        6 => "Screen video 2",
        7 => "H.264",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn text(s: &str) -> Vec<u8> {
        let mut out = vec![0x02];
        out.extend_from_slice(&(s.len() as u16).to_be_bytes());
        out.extend_from_slice(s.as_bytes());
        out
    }

    fn number(v: f64) -> Vec<u8> {
        let mut out = vec![0x00];
        out.extend_from_slice(&v.to_be_bytes());
        out
    }

    fn meta_block(fields: &[(&str, f64)]) -> Vec<u8> {
        let mut out = text("onMetaData");
        out.push(0x08);
        out.extend_from_slice(&(fields.len() as u32).to_be_bytes());
        for (name, value) in fields {
            out.extend_from_slice(&(name.len() as u16).to_be_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&number(*value));
        }
        out.extend_from_slice(&[0, 0, 9]);
        out
    }

    fn file(meta: Option<&[(&str, f64)]>, stamps: &[u32]) -> Vec<u8> {
        let mut out = b"FLV\x01\x05\0\0\0\x09".to_vec();
        out.extend_from_slice(&[0, 0, 0, 0]);
        if let Some(fields) = meta {
            out.extend_from_slice(&tag(SCRIPT, 0, &meta_block(fields)));
        }
        for (n, stamp) in stamps.iter().enumerate() {
            // A key frame every fifth picture, then sound.
            let video = vec![if n % 5 == 0 { 0x17 } else { 0x27 }, 0, 0, 0];
            out.extend_from_slice(&tag(VIDEO, *stamp, &video));
            out.extend_from_slice(&tag(AUDIO, *stamp, &[0xaf, 0, 0, 0]));
        }
        out
    }

    #[test]
    fn reads_the_metadata_of_a_whole_file() {
        let bytes = file(Some(&[("duration", 31.5), ("width", 640.0), ("height", 360.0)]), &[0, 1000, 31500]);
        let r = parse_bytes(&bytes).unwrap();
        assert_eq!(r.duration_ms, Some(31500));
        assert_eq!(r.width, 640);
        assert_eq!(r.height, 360);
        assert_eq!(r.video_codec, "H.264");
        assert_eq!(r.audio_codec, "AAC");
        assert_eq!(r.last_ms, 31500);
        assert_eq!(r.video_tags, 3);
        assert_eq!(r.audio_tags, 3);
        assert_eq!(r.script_tags, 1);
        assert_eq!(r.keyframes, 1);
        assert!(r.complete, "{}", r.why);
        assert_eq!(r.length(), "0:31");
    }

    #[test]
    fn the_last_timestamp_has_to_reach_the_claimed_length() {
        // 99% of 10 s reached: whole.
        let good = file(Some(&[("duration", 10.0)]), &[0, 5000, 9900]);
        assert!(parse_bytes(&good).unwrap().complete);
        // Only 90% reached: still downloading.
        let short = file(Some(&[("duration", 10.0)]), &[0, 5000, 9000]);
        let r = parse_bytes(&short).unwrap();
        assert!(!r.complete);
        assert!(r.why.contains("1.0 s"), "{}", r.why);
    }

    #[test]
    fn a_file_without_a_length_is_taken_as_whole() {
        let bytes = file(Some(&[("duration", 0.0)]), &[0, 1000]);
        assert!(parse_bytes(&bytes).unwrap().complete);
        let bytes = file(None, &[0, 1000]);
        let r = parse_bytes(&bytes).unwrap();
        assert!(r.complete);
        assert_eq!(r.duration_ms, None);
    }

    #[test]
    fn a_cut_file_is_not_whole_even_with_a_length() {
        let mut bytes = file(Some(&[("duration", 10.0)]), &[0, 9900]);
        bytes.truncate(bytes.len() - 6);
        let r = parse_bytes(&bytes).unwrap();
        assert!(!r.complete);
        assert!(r.why.contains("middle of a tag"), "{}", r.why);
    }

    #[test]
    fn refuses_what_is_not_a_video() {
        assert!(parse_bytes(b"hello world, not a video at all").is_err());
        assert!(!is_flv(b"FL"));
        assert!(is_flv(b"FLV\x01"));
    }

    #[test]
    fn knows_the_names_and_endings_that_mean_video() {
        assert!(looks_like("http://a/b/c.flv", "application/octet-stream"));
        assert!(looks_like("http://a/b", "video/x-flv"));
        assert!(looks_like("http://a/b", "video/flv"));
        assert!(!looks_like("http://a/b.mp4", "video/mp4"));
    }

    #[test]
    fn short_files_still_report_the_picture() {
        let bytes = file(Some(&[("duration", 2.0), ("width", 320.0), ("height", 240.0)]), &[0, 2000]);
        let r = parse_bytes(&bytes).unwrap();
        assert!(r.summary().contains("H.264 320x240"), "{}", r.summary());
        assert!(r.summary().contains("AAC"), "{}", r.summary());
    }
}
