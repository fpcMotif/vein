//! Video and audio. Every player is a thread in the page's locked-down process: it reads the file piece by piece, unpacks it, and keeps some pictures and sound ready ahead of time.
//! Only sound that is ready to play leaves the process.
use crate::canvas;
use crate::link::{Heard, Link};
use crate::mp4::{self, Bits, Codec, Movie, Sample, Track};
use crate::wire::{ToBrowser, ToPage};
use blitz_traits::net::Bytes;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, well_known as sound};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::codecs::video::well_known as sight;
use symphonia::core::common::Tier;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::units::Time;
use vello_cpu::Pixmap;

static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut r = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut r);
    r.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
    r
});

/// Why a player stopped, with the numbers of `MediaError`
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    Network = 2,
    Broken = 3,
    Unknown = 4,
}

// ---- the file

const BLOCK: u64 = 512 << 10;
/// How many blocks of a file stay in memory
const KEEP: usize = 16;

fn collect_heap() {
    crate::collect_memory(false);
}

/// A file on the web, read block by block, or one that is already here.
struct File {
    web: Option<(Arc<Link>, Mutex<Receiver<Heard>>, String)>,
    cors: bool,
    closed: Arc<AtomicBool>,
    blocks: BTreeMap<u64, Bytes>,
    used: VecDeque<u64>,
    whole: Option<Bytes>,
    len: Option<u64>,
    at: u64,
}
impl File {
    fn load(&mut self, block: u64) -> std::io::Result<()> {
        let fail = |s: &str| std::io::Error::other(s.to_string());
        let Some((link, inbox, url)) = &self.web else { return Err(fail("past the end")) };
        let from = block * BLOCK;
        link.tell(ToBrowser::Fetch { id: link.id(1), url: url.clone(), method: "GET".into(), headers: format!("Range: bytes={from}-{}", from + BLOCK - 1), body: false, cors: self.cors, cred: if self.cors { 1 } else { 2 } });
        let start = Instant::now();
        loop {
            if self.closed.load(Ordering::Acquire) || start.elapsed() > Duration::from_secs(60) { return Err(fail("closed")); }
            let Ok(Heard::Said(ToPage::Reply { status, headers, .. }, body)) = inbox.lock().unwrap().recv_timeout(Duration::from_millis(100)) else { continue };
            match status {
                206 => {
                    let total = headers.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("content-range")).and_then(|(_, v)| v.rsplit('/').next()?.trim().parse().ok());
                    self.len = total.or(self.len).or((body.len() < BLOCK as usize).then_some(from + body.len() as u64));
                    self.blocks.insert(block, body);
                    self.used.push_back(block);
                    if self.used.len() > KEEP { let old = self.used.pop_front().unwrap(); self.blocks.remove(&old); }
                }
                // The server does not do parts, and sent all of it
                200 => { self.len = Some(body.len() as u64); self.whole = Some(body); }
                416 => { self.len = self.len.or(Some(from)); self.blocks.insert(block, Bytes::new()); }
                _ => return Err(fail("not found")),
            }
            return Ok(());
        }
    }
    fn exact(&mut self, at: u64, n: usize) -> std::io::Result<Vec<u8>> {
        // A length in a broken file says nothing about how much is there
        let mut v = Vec::with_capacity(n.min(1 << 20));
        self.at = at;
        if self.by_ref().take(n as u64).read_to_end(&mut v)? < n { return Err(std::io::ErrorKind::UnexpectedEof.into()); }
        Ok(v)
    }
    /// How far the file is here without a hole, from `at` on.
    fn here(&self, at: u64) -> u64 {
        if let Some(w) = &self.whole { return w.len() as u64; }
        let mut b = at / BLOCK;
        while self.blocks.contains_key(&b) { b += 1; }
        (b * BLOCK).min(self.len.unwrap_or(u64::MAX))
    }
}
impl Drop for File {
    fn drop(&mut self) {
        if let Some((l, ..)) = &self.web { l.hub().leave(l.lane); }
    }
}
impl Read for File {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() || self.len.is_some_and(|l| self.at >= l) { return Ok(0); }
        let b = self.at / BLOCK;
        if self.whole.is_none() && !self.blocks.contains_key(&b) { self.load(b)?; }
        let (from, all) = match &self.whole { Some(w) => (0, w), None => (b * BLOCK, &self.blocks[&b]) };
        let rest = all.get((self.at - from) as usize..).unwrap_or(&[]);
        let n = rest.len().min(out.len());
        out[..n].copy_from_slice(&rest[..n]);
        self.at += n as u64;
        Ok(n)
    }
}
impl Seek for File {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to { SeekFrom::Start(n) => Some(n), SeekFrom::Current(d) => self.at.checked_add_signed(d), SeekFrom::End(d) => self.len.and_then(|l| l.checked_add_signed(d)) };
        self.at = at.ok_or(std::io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}
impl MediaSource for File {
    fn is_seekable(&self) -> bool { self.len.is_some() }
    fn byte_len(&self) -> Option<u64> { self.len }
}

// ---- packets

/// What a decoder needs to know about the packets it gets
pub struct Kind {
    codec: Codec,
    size: (u32, u32),
    turn: u8,
    sound: Option<AudioCodecParameters>,
}
struct Packet {
    pts: f64,
    dur: f64,
    key: bool,
    data: Vec<u8>,
    kind: Arc<Kind>,
}
enum Next {
    Packet(Packet),
    /// Nothing is here yet, but more may come
    Wait,
    End,
}
trait Feed: Send {
    fn has(&self, video: bool) -> bool;
    fn size(&self) -> (u32, u32);
    fn duration(&self) -> f64;
    fn next(&mut self, video: bool) -> std::io::Result<Next>;
    /// Goes to the last picture before `t` that does not need earlier ones.
    fn seek(&mut self, t: f64) -> std::io::Result<()>;
    /// The stretches of time that can play without the network
    fn here(&self, now: f64) -> Vec<(f64, f64)>;
}

fn kind_of(t: &Track) -> Kind {
    let sound = (!t.video).then(|| {
        let mut p = AudioCodecParameters::new();
        let (id, extra) = match &t.codec {
            Codec::Aac(x) => (sound::CODEC_ID_AAC, x.clone()),
            Codec::Opus(x) => (sound::CODEC_ID_OPUS, x.clone()),
            Codec::Flac(x) => (sound::CODEC_ID_FLAC, x.clone()),
            Codec::Mp3 => (sound::CODEC_ID_MP3, vec![]),
            _ => return None,
        };
        p.for_codec(id).with_sample_rate(t.rate.max(1)).with_extra_data(extra.into());
        if let Some(c) = symphonia::core::audio::layouts::CHANNEL_LAYOUT_STEREO.into_channels(t.channels) { p.with_channels(c); }
        Some(p)
    });
    Kind { codec: t.codec.clone(), size: t.size, turn: t.turn, sound: sound.flatten() }
}
trait Layout { fn into_channels(self, n: u16) -> Option<symphonia::core::audio::Channels>; }
impl Layout for symphonia::core::audio::Channels {
    fn into_channels(self, n: u16) -> Option<symphonia::core::audio::Channels> {
        match n { 1 => Some(symphonia::core::audio::layouts::CHANNEL_LAYOUT_MONO), 2 => Some(self), _ => None }
    }
}

/// An MP4 file
struct Mp4 {
    file: File,
    movie: Movie,
    kinds: Vec<Arc<Kind>>,
    /// The track and the next sample, for sound and for pictures
    pick: [Option<usize>; 2],
    at: [usize; 2],
    /// Where the next piece of a file in pieces starts
    scan: u64,
    clock: HashMap<u32, u64>,
}
impl Mp4 {
    fn open(mut file: File) -> std::io::Result<Self> {
        let mut at = 0;
        loop {
            let h = file.exact(at, 8).and_then(|h| if h[..4] == [0, 0, 0, 1] { file.exact(at, 16) } else { Ok(h) })?;
            let (kind, head, size) = mp4::head(&h).ok_or(std::io::ErrorKind::InvalidData)?;
            if &kind == b"moov" {
                let body = file.exact(at + head as u64, usize::try_from(size.saturating_sub(head as u64)).unwrap_or(0))?;
                let movie = mp4::movie(Bits(&body)).ok_or(std::io::ErrorKind::InvalidData)?;
                let kinds = movie.tracks.iter().map(|t| Arc::new(kind_of(t))).collect();
                let pick = [false, true].map(|v| movie.tracks.iter().position(|t| t.video == v && !matches!(t.codec, Codec::Other(_))));
                let mut m = Mp4 { file, movie, kinds, pick, at: [0, 0], scan: at.checked_add(size).ok_or(std::io::ErrorKind::InvalidData)?, clock: HashMap::new() };
                if m.movie.pieces && m.movie.duration == 0.0 { m.measure()?; }
                return Ok(m);
            }
            if size == 0 { return Err(std::io::ErrorKind::InvalidData.into()); }
            at = at.checked_add(size).ok_or(std::io::ErrorKind::InvalidData)?;
        }
    }
    /// Finds out how long a file in pieces is: from its index, or by looking at all pieces when it is small.
    fn measure(&mut self) -> std::io::Result<()> {
        if self.file.len.is_some_and(|l| l <= 8 << 20) {
            while self.more()? {}
            self.movie.pieces = false;
        } else if let Ok(h) = self.file.exact(self.scan, 8) && let Some((kind, head, size)) = mp4::head(&h) && &kind == b"sidx" {
            let body = self.file.exact(self.scan + head as u64, (size as usize).saturating_sub(head).min(1 << 20))?;
            self.movie.duration = mp4::index(Bits(&body)).unwrap_or(0.0);
        }
        Ok(())
    }
    /// Reads the head of the next piece. Returns whether there was one.
    fn more(&mut self) -> std::io::Result<bool> {
        while self.movie.pieces {
            let Ok(h) = self.file.exact(self.scan, 8).and_then(|h| if h[..4] == [0, 0, 0, 1] { self.file.exact(self.scan, 16) } else { Ok(h) }) else { self.movie.pieces = false; break };
            let Some((kind, head, size)) = mp4::head(&h).filter(|h| h.2 > 0) else { self.movie.pieces = false; break };
            let at = self.scan;
            self.scan = at.checked_add(size).ok_or(std::io::ErrorKind::InvalidData)?;
            if &kind == b"moof" {
                let body = self.file.exact(at + head as u64, size as usize - head)?;
                for (id, new) in mp4::piece(Bits(&body), at, &self.movie.tracks, &mut self.clock) {
                    if let Some(t) = self.movie.tracks.iter_mut().find(|t| t.id == id) { t.samples.extend(new); }
                }
                let end = self.movie.tracks.iter().filter_map(|t| t.samples.last()).map(|s| s.pts + s.dur).fold(0.0, f64::max);
                self.movie.duration = self.movie.duration.max(end);
                return Ok(true);
            }
        }
        Ok(false)
    }
}
impl Feed for Mp4 {
    fn has(&self, video: bool) -> bool { self.pick[video as usize].is_some() }
    fn size(&self) -> (u32, u32) {
        self.pick[1].map_or((0, 0), |i| { let t = &self.movie.tracks[i]; if t.turn & 1 == 1 { (t.size.1, t.size.0) } else { t.size } })
    }
    fn duration(&self) -> f64 { self.movie.duration }
    fn next(&mut self, video: bool) -> std::io::Result<Next> {
        let v = video as usize;
        let Some(i) = self.pick[v] else { return Ok(Next::End) };
        while self.at[v] >= self.movie.tracks[i].samples.len() {
            if !self.more()? { return Ok(Next::End); }
        }
        let s = self.movie.tracks[i].samples[self.at[v]];
        self.at[v] += 1;
        let data = self.file.exact(s.at, s.size as usize)?;
        Ok(Next::Packet(Packet { pts: s.pts, dur: s.dur, key: s.key, data, kind: self.kinds[i].clone() }))
    }
    fn seek(&mut self, t: f64) -> std::io::Result<()> {
        while self.movie.pieces && self.pick.iter().flatten().any(|i| self.movie.tracks[*i].samples.last().is_none_or(|s| s.pts < t)) && self.more()? {}
        for v in 0..2 {
            let Some(i) = self.pick[v] else { continue };
            let all = &self.movie.tracks[i].samples;
            let to = all.partition_point(|s| s.dts <= t);
            self.at[v] = (0..to).rev().find(|k| all[*k].key && all[*k].pts <= t + 1e-6).unwrap_or(0);
        }
        Ok(())
    }
    fn here(&self, _: f64) -> Vec<(f64, f64)> {
        let Some(i) = self.pick[1].or(self.pick[0]) else { return vec![] };
        let all = &self.movie.tracks[i].samples;
        let Some(first) = all.get(self.at[self.movie.tracks[i].video as usize].saturating_sub(1)) else { return vec![] };
        let end = self.file.here(first.at);
        let n = all.partition_point(|s| s.at + s.size as u64 <= end);
        // Everything from the first missing block back to the start of this one
        let start = if self.file.whole.is_some() || self.file.here(0) >= first.at { 0.0 } else { first.pts };
        if n == 0 { vec![] } else { vec![(start, if n == all.len() && !self.movie.pieces { self.movie.duration } else { all[n - 1].pts + all[n - 1].dur })] }
    }
}

/// Everything that is not an MP4: WebM, Ogg, MP3, WAV and FLAC
struct Stream {
    format: Box<dyn FormatReader>,
    pick: [Option<(u32, Arc<Kind>, f64)>; 2],
    ready: [VecDeque<Packet>; 2],
    ended: bool,
    duration: f64,
}
impl Stream {
    fn open(file: File) -> Result<Self, symphonia::core::errors::Error> {
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let format = symphonia::default::get_probe().probe(&Default::default(), mss, Default::default(), Default::default())?;
        let info = format.media_info();
        let mut duration = info.time_base.zip(info.duration).and_then(|(b, d)| b.calc_duration(d)).map_or(0.0, |t| t.as_secs_f64());
        let mut pick = [None, None];
        for t in format.tracks() {
            let step = t.time_base.map_or(0.001, |b| b.numer.get() as f64 / b.denom.get() as f64);
            let long = t.duration.map(|d| d.get()).or(t.num_frames).map_or(0.0, |d| d as f64 * step);
            let (v, kind) = match &t.codec_params {
                Some(CodecParameters::Audio(p)) if CODECS.get_audio_decoder(p.codec).is_some() => (0, Kind { codec: Codec::Other(String::new()), size: (0, 0), turn: 0, sound: Some(p.clone()) }),
                Some(CodecParameters::Video(p)) => {
                    let extra = p.extra_data.first().map_or(vec![], |x| x.data.to_vec());
                    let codec = match p.codec {
                        sight::CODEC_ID_VP9 => Codec::Vp9,
                        sight::CODEC_ID_AV1 => Codec::Av1(extra.get(4..).unwrap_or(&[]).to_vec()),
                        sight::CODEC_ID_H264 => match mp4::avc(Bits(&extra)) { Some(c) => c, None => continue },
                        _ => continue,
                    };
                    (1, Kind { codec, size: (p.width.unwrap_or(0) as u32, p.height.unwrap_or(0) as u32), turn: 0, sound: None })
                }
                _ => continue,
            };
            if pick[v].is_none() { duration = duration.max(long); pick[v] = Some((t.id, Arc::new(kind), step)); }
        }
        Ok(Stream { format, pick, ready: Default::default(), ended: false, duration })
    }
}
impl Feed for Stream {
    fn has(&self, video: bool) -> bool { self.pick[video as usize].is_some() }
    fn size(&self) -> (u32, u32) { self.pick[1].as_ref().map_or((0, 0), |p| p.1.size) }
    fn duration(&self) -> f64 { if self.duration > 0.0 { self.duration } else { f64::INFINITY } }
    fn next(&mut self, video: bool) -> std::io::Result<Next> {
        let v = video as usize;
        while self.pick[v].is_some() && self.ready[v].is_empty() && !self.ended {
            let p = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) | Err(symphonia::core::errors::Error::ResetRequired) => { self.ended = true; break }
                Err(symphonia::core::errors::Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => { self.ended = true; break }
                Err(e) => return Err(std::io::Error::other(e.to_string())),
            };
            for (i, q) in self.pick.iter().enumerate() {
                if let Some((id, kind, step)) = q && *id == p.track_id {
                    let pts = p.pts.get() as f64 * step;
                    // Someone who looks at one track only does not need the other one kept for ever
                    if self.ready[i].len() > 5000 { self.ready[i].pop_front(); }
                    self.ready[i].push_back(Packet { pts, dur: p.dur.get() as f64 * step, key: i == 0 || key(&kind.codec, &p.data), data: p.data.into(), kind: kind.clone() });
                    break;
                }
            }
        }
        Ok(self.ready[v].pop_front().map_or(Next::End, Next::Packet))
    }
    fn seek(&mut self, t: f64) -> std::io::Result<()> {
        let track_id = self.pick[1].as_ref().or(self.pick[0].as_ref()).map(|p| p.0);
        let time = Time::try_from_secs_f64(t).ok_or(std::io::ErrorKind::InvalidInput)?;
        let r = self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id });
        self.ready = Default::default();
        self.ended = false;
        match r {
            Ok(_) => Ok(()),
            Err(symphonia::core::errors::Error::SeekError(_)) => { self.ended = true; Ok(()) }
            Err(e) => Err(std::io::Error::other(e.to_string())),
        }
    }
    fn here(&self, now: f64) -> Vec<(f64, f64)> {
        let end = if self.ended { self.duration } else { self.ready.iter().filter_map(|q| q.back()).map(|p| p.pts + p.dur).fold(now, f64::max) };
        vec![(0.0, end)]
    }
}

/// Whether a picture stands on its own
fn key(c: &Codec, d: &[u8]) -> bool {
    match c {
        // The frame marker, then the profile, "show again", and "not a key frame"
        Codec::Vp9 => d.first().is_some_and(|b| { let p = (b >> 5 & 1) | (b >> 3 & 2); let s = if p == 3 { 1 } else { 0 }; b >> (3 - s) & 1 == 0 && b >> (2 - s) & 1 == 0 }),
        _ => true,
    }
}

/// What a script appended to a `SourceBuffer`
#[derive(Default)]
struct Appended {
    rest: Vec<u8>,
    movie: Option<Movie>,
    kinds: Vec<Arc<Kind>>,
    clock: HashMap<u32, u64>,
    /// By the time it is decoded, in microseconds, for sound and for pictures
    samples: [BTreeMap<i64, (Sample, Arc<Kind>, Arc<Vec<u8>>)>; 2],
    pub shift: f64,
}
#[derive(Default)]
pub struct Store {
    buffers: Vec<Appended>,
    duration: f64,
    ended: bool,
}
const MICRO: f64 = 1e6;
impl Store {
    /// Adds bytes, and says whether they made sense.
    pub fn append(&mut self, i: usize, bytes: &[u8]) -> bool {
        let Some(b) = self.buffers.get_mut(i) else { return false };
        b.rest.extend(bytes);
        let all = std::mem::take(&mut b.rest);
        let mut at = 0;
        let mut waiting: Vec<(u32, Vec<Sample>)> = vec![];
        while let Some((kind, head, size)) = mp4::head(&all[at..]) {
            let size = usize::try_from(size).unwrap_or(usize::MAX);
            if size == 0 || size < head || !kind.iter().all(|c| c.is_ascii_graphic() || *c == b' ') { return false; }
            let Some(body) = at.checked_add(size).and_then(|e| all.get(at + head..e)) else { break };
            match &kind {
                b"moov" => {
                    let Some(m) = mp4::movie(Bits(body)) else { return false };
                    if m.duration > 0.0 && self.duration == 0.0 { self.duration = m.duration; }
                    b.kinds = m.tracks.iter().map(|t| Arc::new(kind_of(t))).collect();
                    b.movie = Some(m);
                    b.clock.clear();
                }
                b"moof" => {
                    let Some(m) = &b.movie else { return false };
                    // Positions count from the start of this box
                    waiting.extend(mp4::piece(Bits(body), 0, &m.tracks, &mut b.clock));
                    waiting.retain(|w| !w.1.is_empty());
                }
                b"mdat" => {
                    let Some(m) = &b.movie else { return false };
                    // The box with the positions may lie before this one by some distance, so its start is found again
                    let from = moof_before(&all, at);
                    for (id, list) in waiting.drain(..) {
                        let Some(k) = m.tracks.iter().position(|t| t.id == id) else { continue };
                        let v = m.tracks[k].video as usize;
                        let time = |t: f64| ((t + b.shift) * MICRO).round() as i64;
                        // New samples take the place of what was there
                        if let (Some(a), Some(z)) = (list.first(), list.last()) {
                            let old: Vec<i64> = b.samples[v].range(time(a.dts)..time(z.dts + z.dur)).map(|x| *x.0).collect();
                            for o in old { b.samples[v].remove(&o); }
                        }
                        for mut s in list {
                            let Some(d) = usize::try_from(s.at).ok().and_then(|p| p.checked_add(from)).and_then(|p| all.get(p..p.checked_add(s.size as usize)?)) else { return false };
                            s.pts += b.shift;
                            s.dts += b.shift;
                            b.samples[v].insert((s.dts * MICRO).round() as i64, (s, b.kinds[k].clone(), Arc::new(d.to_vec())));
                        }
                    }
                }
                _ => {}
            }
            at += size;
        }
        // A `moof` waits for its `mdat`
        let keep = if waiting.is_empty() { at } else { moof_before(&all, at) };
        b.rest = all[keep..].to_vec();
        true
    }
    pub fn add(&mut self) -> usize { self.buffers.push(Appended::default()); self.buffers.len() - 1 }
    /// Forgets a part of a segment that never came to its end.
    pub fn abort(&mut self, i: usize) { if let Some(b) = self.buffers.get_mut(i) { b.rest.clear(); } }
    pub fn shift(&mut self, i: usize, s: f64) { if let Some(b) = self.buffers.get_mut(i) { b.shift = s; } }
    pub fn remove(&mut self, i: usize, from: f64, to: f64) {
        if let Some(b) = self.buffers.get_mut(i) {
            for s in &mut b.samples {
                // What follows needs a picture that stands on its own
                let end = s.range((to * MICRO) as i64..).find(|x| x.1.0.key).map_or(i64::MAX, |x| *x.0);
                s.retain(|k, _| (*k as f64) < from * MICRO || *k >= end);
            }
        }
    }
    pub fn end(&mut self, on: bool) { self.ended = on; if on { self.duration = self.ranges(None).last().map_or(self.duration, |r| r.1); } }
    pub fn set_duration(&mut self, d: f64) { self.duration = d; }
    pub fn duration(&self) -> f64 { self.duration }
    /// What one buffer has, or what all of them have
    pub fn ranges(&self, only: Option<usize>) -> Vec<(f64, f64)> {
        let mut all: Option<Vec<(f64, f64)>> = None;
        for (i, b) in self.buffers.iter().enumerate() {
            if only.is_some_and(|o| o != i) { continue; }
            for s in b.samples.iter().filter(|s| !s.is_empty() || only.is_some()) {
                if s.is_empty() { continue; }
                let mut r: Vec<(f64, f64)> = vec![];
                for (_, (x, ..)) in s {
                    match r.last_mut() { Some(l) if x.dts <= l.1 + 0.1 => l.1 = l.1.max(x.dts + x.dur), _ => r.push((x.dts, x.dts + x.dur)) }
                }
                all = Some(match all { None => r, Some(a) => a.iter().flat_map(|x| r.iter().map(move |y| (x.0.max(y.0), x.1.min(y.1)))).filter(|x| x.0 < x.1).collect() });
            }
            if only.is_none() && b.samples.iter().all(|s| s.is_empty()) { return vec![]; }
        }
        all.unwrap_or_default().into_iter().map(|(a, b)| (a.max(0.0), b)).collect()
    }
    fn first(&self, video: bool) -> Option<&Track> {
        self.buffers.iter().filter_map(|b| b.movie.as_ref()).flat_map(|m| &m.tracks).find(|t| t.video == video && !matches!(t.codec, Codec::Other(_)))
    }
}
/// Where the last `moof` before this box starts
fn moof_before(all: &[u8], at: usize) -> usize {
    let (mut p, mut last) = (0, at);
    while p < at {
        let Some((kind, _, size)) = mp4::head(&all[p..]) else { break };
        if &kind == b"moof" { last = p; }
        p += size as usize;
    }
    last
}
struct Fed {
    store: Arc<Mutex<Store>>,
    /// The time of the last sample, for sound and for pictures
    last: [Option<(i64, f64)>; 2],
    from: f64,
}
impl Feed for Fed {
    fn has(&self, video: bool) -> bool { self.store.lock().unwrap().first(video).is_some() }
    fn size(&self) -> (u32, u32) { self.store.lock().unwrap().first(true).map_or((0, 0), |t| t.size) }
    fn duration(&self) -> f64 { let d = self.store.lock().unwrap().duration; if d == 0.0 { f64::NAN } else { d } }
    fn next(&mut self, video: bool) -> std::io::Result<Next> {
        let (st, v) = (self.store.lock().unwrap(), video as usize);
        let Some(all) = st.buffers.iter().map(|b| &b.samples[v]).find(|s| !s.is_empty()) else { return Ok(if st.ended { Next::End } else { Next::Wait }) };
        let found = match self.last[v] {
            Some((k, end)) => all.range(k + 1..).next().filter(|x| x.1.0.dts <= end + 0.3),
            None => all.range(..=((self.from + 0.1) * MICRO) as i64).rev().find(|x| x.1.0.key).filter(|x| {
                // It only helps if nothing is missing between it and the place to start at
                x.1.0.dts + 20.0 > self.from
            }),
        };
        let Some((k, (s, kind, data))) = found else { return Ok(if st.ended && self.last[v].is_some_and(|l| all.range(l.0 + 1..).next().is_none()) { Next::End } else { Next::Wait }) };
        self.last[v] = Some((*k, s.dts + s.dur));
        Ok(Next::Packet(Packet { pts: s.pts, dur: s.dur, key: s.key, data: data.to_vec(), kind: kind.clone() }))
    }
    fn seek(&mut self, t: f64) -> std::io::Result<()> { (self.last, self.from) = ([None, None], t); Ok(()) }
    fn here(&self, _: f64) -> Vec<(f64, f64)> { self.store.lock().unwrap().ranges(None) }
}

// ---- decoders

pub struct Planes<'a> {
    pub data: [&'a [u8]; 3],
    pub stride: [usize; 3],
    pub size: (usize, usize),
    /// How many times fewer rows and columns the colours have, as shifts
    pub sub: (usize, usize),
    pub depth: u32,
}

enum Eye {
    Avc { d: Box<openh264::decoder::Decoder>, head: Vec<u8>, len: usize, times: BinaryHeap<Reverse<i64>> },
    Vp9(Box<rusty_vp9::Vp9Decoder>),
    Av1(av1::Decoder),
}
impl Eye {
    fn new(k: &Kind) -> Option<Self> {
        Some(match &k.codec {
            Codec::Avc { head, len } => {
                let c = openh264::decoder::DecoderConfig::new().flush_after_decode(openh264::decoder::Flush::NoFlush);
                Eye::Avc { d: Box::new(openh264::decoder::Decoder::with_api_config(openh264::OpenH264API::from_source(), c).ok()?), head: head.clone(), len: *len, times: BinaryHeap::new() }
            }
            Codec::Vp9 => Eye::Vp9(Box::new(rusty_vp9::Vp9Decoder::new())),
            Codec::Av1(head) => { let mut d = av1::Decoder::new()?; d.send(head, 0); Eye::Av1(d) }
            _ => return None,
        })
    }
    /// Decodes one packet, or with nothing gives the pictures that are still inside.
    fn decode(&mut self, p: Option<&Packet>, mut show: impl FnMut(f64, &Planes)) {
        let time = |t: i64| t as f64 / MICRO;
        match self {
            Eye::Avc { d, head, len, times } => {
                use openh264::formats::YUVSource;
                let mut out = |y: &openh264::decoder::DecodedYUV, times: &mut BinaryHeap<Reverse<i64>>| {
                    let (w, h) = y.dimensions();
                    let (a, b, c) = y.strides();
                    // Pictures come out in the order they are shown
                    if let Some(Reverse(t)) = times.pop() { show(time(t), &Planes { data: [y.y(), y.u(), y.v()], stride: [a, b, c], size: (w, h), sub: (1, 1), depth: 8 }); }
                };
                let Some(p) = p else {
                    if let Ok(l) = d.flush_remaining() { for y in &l { out(y, times); } }
                    return;
                };
                let mut b = Vec::with_capacity(p.data.len() + 64);
                if p.key { b.extend(&*head); }
                let mut rest = &p.data[..];
                while rest.len() > *len {
                    let n = rest[..*len].iter().fold(0usize, |a, b| a << 8 | *b as usize);
                    let Some(nal) = rest.get(*len..len.saturating_add(n)) else { break };
                    b.extend([0, 0, 0, 1]);
                    b.extend(nal);
                    rest = &rest[*len + n..];
                }
                times.push(Reverse((p.pts * MICRO) as i64));
                if let Ok(Some(y)) = d.decode(&b) { out(&y, times); }
            }
            Eye::Vp9(d) => {
                let Some(p) = p else { return };
                if d.push(&p.data, Some((p.pts * MICRO) as i64)).is_err() { return; }
                while let Ok(f) = d.next_frame() {
                    if f.planes.len() < 3 { continue; }
                    show(f.pts.map_or(p.pts, time), &Planes { data: [&f.planes[0], &f.planes[1], &f.planes[2]], stride: [f.strides[0], f.strides[1], f.strides[2]], size: (f.width as usize, f.height as usize), sub: (f.subsampling_x as usize, f.subsampling_y as usize), depth: f.bit_depth });
                }
            }
            Eye::Av1(d) => {
                match p { Some(p) => d.send(&p.data, (p.pts * MICRO) as i64), None => d.drain() }
                d.pictures(|t, p| show(time(t), p));
            }
        }
    }
}

/// The part of dav1d that Vein uses. This is its translation to Rust, which kept the C interface.
mod av1 {
    use super::Planes;
    use rav1d::include::dav1d::{data::Dav1dData, dav1d::{Dav1dContext, Dav1dSettings}, picture::Dav1dPicture};
    use rav1d::src::lib::*;
    use std::mem::MaybeUninit;
    use std::ptr::NonNull;

    pub struct Decoder(Option<Dav1dContext>, Vec<(Vec<u8>, i64)>);
    // The decoder has its own threads and locks
    unsafe impl Send for Decoder {}
    impl Decoder {
        pub fn new() -> Option<Self> {
            unsafe {
                let mut s = MaybeUninit::<Dav1dSettings>::zeroed();
                dav1d_default_settings(NonNull::new_unchecked(s.as_mut_ptr()));
                let mut s = s.assume_init();
                s.n_threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(2)) as i32;
                s.max_frame_delay = 2;
                // It would write about broken files
                std::ptr::write_bytes(&mut s.logger, 0, 1);
                s.frame_size_limit = 8192 * 4352;
                let mut c = None;
                (dav1d_open(Some(NonNull::from(&mut c)), Some(NonNull::from(&mut s))).0 == 0).then_some(Decoder(c, vec![]))
            }
        }
        pub fn send(&mut self, b: &[u8], time: i64) {
            if !b.is_empty() { self.1.push((b.to_vec(), time)); }
        }
        pub fn drain(&mut self) {}
        pub fn pictures(&mut self, mut show: impl FnMut(i64, &Planes)) {
            unsafe {
                for (b, time) in std::mem::take(&mut self.1) {
                    let mut d = MaybeUninit::<Dav1dData>::zeroed().assume_init();
                    let p = dav1d_data_create(Some(NonNull::from(&mut d)), b.len());
                    if p.is_null() { return; }
                    std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
                    d.m.timestamp = time;
                    // The decoder takes the data once it has room, and it has room after a picture was taken out
                    for _ in 0..64 {
                        let r = dav1d_send_data(self.0, Some(NonNull::from(&mut d))).0;
                        let got = self.one(&mut show);
                        if d.sz == 0 || r != 0 && !got { break; }
                    }
                    if d.sz > 0 { dav1d_data_unref(Some(NonNull::from(&mut d))); }
                }
                while self.one(&mut show) {}
            }
        }
        unsafe fn one(&mut self, show: &mut impl FnMut(i64, &Planes)) -> bool {
            unsafe {
                let mut p = MaybeUninit::<Dav1dPicture>::zeroed().assume_init();
                if dav1d_get_picture(self.0, Some(NonNull::from(&mut p))).0 != 0 { return false; }
                let (w, h) = (p.p.w as usize, p.p.h as usize);
                // 0 has no colours, 1 is 4:2:0, 2 is 4:2:2, 3 is 4:4:4
                let sub = match p.p.layout { 1 => (1, 1), 2 => (1, 0), _ => (0, 0) };
                let wide = if p.p.bpc > 8 { 2 } else { 1 };
                let plane = |i: usize| p.data[i].map_or(&[][..], |d| {
                    let (s, w, h) = if i == 0 { (p.stride[0], w, h) } else { (p.stride[1], (w + sub.0) >> sub.0, (h + sub.1) >> sub.1) };
                    std::slice::from_raw_parts(d.as_ptr() as *const u8, s as usize * (h - 1) + w * wide)
                });
                if w > 0 && h > 0 && p.stride[0] > 0 { show(p.m.timestamp, &Planes { data: [plane(0), plane(1), plane(2)], stride: [p.stride[0] as usize, p.stride[1] as usize, p.stride[1] as usize], size: (w, h), sub, depth: p.p.bpc as u32 }); }
                dav1d_picture_unref(Some(NonNull::from(&mut p)));
                true
            }
        }
    }
    impl Drop for Decoder {
        fn drop(&mut self) { unsafe { dav1d_close(Some(NonNull::from(&mut self.0))) } }
    }
}

/// Turns a decoded picture into colours for the screen.
pub fn paint(p: &Planes, turn: u8) -> Option<Pixmap> {
    let (w, h) = p.size;
    if w == 0 || h == 0 || w > 16384 || h > 16384 { return None; }
    let mut out = vec![255u8; w * h * 4];
    let wide = p.depth > 8;
    let row = |k: usize, y: usize, n: usize, to: &mut [u8]| {
        let at = p.stride[k] * y;
        if wide {
            let Some(r) = p.data[k].get(at..at + n * 2) else { return };
            for (o, b) in to.iter_mut().zip(r.chunks_exact(2)) { *o = (u16::from_le_bytes([b[0], b[1]]) >> (p.depth - 8)) as u8; }
        } else if let Some(r) = p.data[k].get(at..at + n) { to[..n].copy_from_slice(r); }
    };
    // How colours are written differs between small and large pictures
    let [rv, gu, gv, bu] = if h >= 720 || w >= 1280 { [1836, 218, 546, 2163] } else { [1634, 401, 832, 2066] };
    let half = (w + p.sub.0) >> p.sub.0;
    let (mut y, mut c, mut u, mut v) = (vec![0u8; w], vec![128u8; half], vec![128u8; w + 1], vec![128u8; w + 1]);
    for (i, block) in out.chunks_mut(w * 4 * 16).enumerate() {
        for (j, line) in block.chunks_exact_mut(w * 4).enumerate() {
            let at = i * 16 + j;
            row(0, at, w, &mut y);
            for (k, full) in [(1, &mut u), (2, &mut v)] {
                c.fill(128);
                row(k, at >> p.sub.1, half, &mut c);
                if p.sub.0 == 1 { for (d, s) in full.chunks_exact_mut(2).zip(&c) { d[0] = *s; d[1] = *s; } if w & 1 == 1 { full[w - 1] = c[half - 1]; } } else { full[..w].copy_from_slice(&c[..w]); }
            }
            for (((px, y), u), v) in line.chunks_exact_mut(4).zip(&y).zip(&u).zip(&v) {
                let (y, u, v) = ((*y as i32 - 16) * 1192 + 512, *u as i32 - 128, *v as i32 - 128);
                px[0] = ((y + rv * v) >> 10).clamp(0, 255) as u8;
                px[1] = ((y - gu * u - gv * v) >> 10).clamp(0, 255) as u8;
                px[2] = ((y + bu * u) >> 10).clamp(0, 255) as u8;
            }
        }
    }
    if turn == 0 { return canvas::pixmap(w as u32, h as u32, out); }
    let (tw, th) = if turn & 1 == 1 { (h, w) } else { (w, h) };
    let mut t = vec![255u8; out.len()];
    for y in 0..h {
        for x in 0..w {
            let (a, b) = match turn { 1 => (h - 1 - y, x), 2 => (w - 1 - x, h - 1 - y), _ => (y, w - 1 - x) };
            t[(b * tw + a) * 4..][..4].copy_from_slice(&out[(y * w + x) * 4..][..4]);
        }
    }
    canvas::pixmap(tw as u32, th as u32, t)
}

/// Turns packets into sound for two ears.
struct Ear(Box<dyn AudioDecoder>);
impl Ear {
    fn new(k: &Kind) -> Option<Self> {
        CODECS.make_audio_decoder(k.sound.as_ref()?, &Default::default()).ok().map(Ear)
    }
    fn decode(&mut self, p: &Packet) -> Option<(u32, Vec<f32>)> {
        use symphonia::core::packet::Packet as Raw;
        use symphonia::core::units::{Duration as Ticks, Timestamp};
        let b = self.0.decode(&Raw::new(0, Timestamp::ZERO, Ticks::ZERO, p.data.clone())).ok()?;
        let (rate, n) = (b.spec().rate(), b.spec().channels().count());
        let mut all: Vec<f32> = vec![];
        b.copy_to_vec_interleaved(&mut all);
        if n == 2 { return Some((rate, all)); }
        if n == 0 { return None; }
        // The front of a cinema, with its middle and its sides mixed in
        let two = all.chunks_exact(n).flat_map(|c| {
            if n == 1 { return [c[0], c[0]]; }
            let (mid, side) = (c[2] * 0.7, [c.get(n - 2).unwrap_or(&0.0) * 0.5, c[n - 1] * 0.5]);
            [c[0] + mid + side[0], c[1] + mid + side[1]].map(|v| (v * 0.6).clamp(-1.0, 1.0))
        }).collect();
        Some((rate, two))
    }
}

// ---- the player

struct Frame {
    pts: f64,
    px: Arc<Pixmap>,
}
/// What the page sees of a player
#[derive(Default)]
struct State {
    /// The same numbers as `readyState`
    ready: u8,
    error: Option<Trouble>,
    size: (u32, u32),
    duration: f64,
    has: [bool; 2],
    here: Vec<(f64, f64)>,
    /// The page wants it to play
    play: bool,
    meta_only: bool,
    rate: f64,
    /// The time, and since when it runs
    base: f64,
    since: Option<Instant>,
    seeking: bool,
    /// Where to go, until the thread has seen it
    to: Option<f64>,
    ended: bool,
    frames: VecDeque<Frame>,
    /// Goes up with every picture that is due
    shown: u64,
}
impl State {
    fn now(&self) -> f64 {
        self.base + self.since.map_or(0.0, |s| s.elapsed().as_secs_f64() * self.rate)
    }
    fn stop(&mut self) {
        self.base = self.now();
        self.since = None;
    }
}

pub struct Player {
    state: Arc<Mutex<State>>,
    /// Wakes the thread
    wake: Sender<()>,
    closed: Arc<AtomicBool>,
    link: Arc<Link>,
    id: u32,
    pub store: Option<Arc<Mutex<Store>>>,
    /// The picture that is on the page
    drawn: u64,
}

pub enum From {
    /// An address, and whether its site has to allow reading it
    Web(String, bool),
    Here(Vec<u8>),
    /// `MediaSource`
    Script,
}

impl Player {
    pub fn new(page: &Arc<Link>, id: u32, from: From, meta_only: bool) -> Self {
        let state = Arc::new(Mutex::new(State { rate: 1.0, duration: f64::NAN, meta_only, ..Default::default() }));
        let (wake, hear) = channel();
        let closed = Arc::new(AtomicBool::new(false));
        let store = matches!(from, From::Script).then(|| Arc::new(Mutex::new(Store::default())));
        let w = Work { state: state.clone(), hear, closed: closed.clone(), page: page.clone(), id };
        let s = store.clone();
        let _ = std::thread::Builder::new().name("player".into()).stack_size(2 << 20).spawn(move || w.run(from, s));
        Player { state, wake, closed, link: page.clone(), id, store, drawn: 0 }
    }
    pub fn play(&self, on: bool) {
        {
            let mut s = self.state.lock().unwrap();
            s.play = on;
            if on { s.meta_only = false; } else { s.stop(); }
        }
        self.link.tell(ToBrowser::SoundPause(self.id, !on));
        self.look();
        if !on { collect_heap(); }
    }
    pub fn seek(&self, t: f64) {
        {
            let mut s = self.state.lock().unwrap();
            (s.base, s.since, s.seeking, s.to, s.ended, s.meta_only) = (t, None, true, Some(t), false, false);
        }
        self.link.tell(ToBrowser::SoundClear(self.id));
        self.look();
    }
    pub fn rate(&self, r: f64) {
        let mut s = self.state.lock().unwrap();
        s.base = s.now();
        if s.since.is_some() { s.since = Some(Instant::now()); }
        s.rate = r;
        self.link.tell(ToBrowser::SoundRate(self.id, r as f32));
    }
    pub fn volume(&self, v: f64) {
        self.link.tell(ToBrowser::SoundVolume(self.id, v as f32));
    }
    pub fn look(&self) {
        let _ = self.wake.send(());
    }
    /// `readyState`, the duration, the time, the size, what goes on as bits, the error, and then the stretches that are here
    pub fn read(&self) -> Vec<f64> {
        let s = self.state.lock().unwrap();
        let bits = [s.since.is_some(), s.ended, s.seeking, s.has[1], s.has[0]].iter().enumerate().fold(0, |a, (i, b)| a | (*b as u32) << i);
        let mut v = vec![s.ready as f64, s.duration, s.now().max(0.0).min(if s.duration.is_nan() { f64::MAX } else { s.duration }), s.size.0 as f64, s.size.1 as f64, bits as f64, s.error.map_or(0.0, |e| e as i32 as f64)];
        v.extend(s.here.iter().flat_map(|r| [r.0, r.1]));
        v
    }
    /// The picture for this moment, if it is another one than before.
    pub fn fresh(&mut self) -> Option<Arc<Pixmap>> {
        let mut s = self.state.lock().unwrap();
        due(&mut s);
        if s.shown == self.drawn || s.frames.is_empty() { return None; }
        self.drawn = s.shown;
        s.frames.front().map(|f| f.px.clone())
    }
    /// The picture has to be put on the page again.
    pub fn again(&mut self) { self.drawn = 0; }
    pub fn picture(&self) -> Option<Arc<Pixmap>> {
        let mut s = self.state.lock().unwrap();
        due(&mut s);
        s.frames.front().filter(|_| s.shown > 0).map(|f| f.px.clone())
    }
    /// How long until another picture is due
    pub fn wait(&self) -> Option<Duration> {
        let mut s = self.state.lock().unwrap();
        due(&mut s);
        if s.shown != self.drawn && !s.frames.is_empty() { return Some(Duration::ZERO); }
        s.since?;
        let next = s.frames.get(1)?;
        Some(Duration::from_secs_f64(((next.pts - s.now()) / s.rate.max(0.01)).clamp(0.001, 1.0)))
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        self.link.tell(ToBrowser::SoundClose(self.id));
        self.look();
        collect_heap();
    }
}
/// Puts the picture for this moment in front.
fn due(s: &mut State) {
    let now = s.now() + 0.002;
    while s.frames.len() > 1 && s.frames[1].pts <= now {
        s.frames.pop_front();
        s.shown += 1;
    }
    if s.shown == 0 && !s.frames.is_empty() { s.shown = 1; }
}

struct Work {
    state: Arc<Mutex<State>>,
    hear: Receiver<()>,
    closed: Arc<AtomicBool>,
    page: Arc<Link>,
    id: u32,
}
/// How much sound the browser gets ahead of time, in seconds. It is also how far off a stop can be noticed
const AHEAD: f64 = 0.35;

impl Work {
    fn news(&self) {
        self.page.hub().tell(self.page.lane, Heard::Media(self.id));
    }
    fn fail(&self, e: Trouble) {
        {
            let mut s = self.state.lock().unwrap();
            s.stop();
            s.error = Some(e);
        }
        self.news();
    }
    fn open(&self, from: From, store: Option<Arc<Mutex<Store>>>) -> Result<Box<dyn Feed>, Trouble> {
        let file = match from {
            From::Script => {
                let store = store.ok_or(Trouble::Unknown)?;
                // Nothing is known until the first segments are here
                loop {
                    if self.closed.load(Ordering::Acquire) { return Err(Trouble::Network); }
                    { let s = store.lock().unwrap(); if !s.buffers.is_empty() && s.buffers.iter().all(|b| b.movie.is_some()) { break; } }
                    let _ = self.hear.recv_timeout(Duration::from_secs(5));
                }
                return Ok(Box::new(Fed { store, last: [None, None], from: 0.0 }));
            }
            From::Here(b) => File { web: None, cors: false, closed: self.closed.clone(), blocks: BTreeMap::new(), used: VecDeque::new(), len: Some(b.len() as u64), whole: Some(b.into()), at: 0 },
            From::Web(url, cors) => {
                let (link, inbox) = self.page.helper();
                File { web: Some((link, Mutex::new(inbox), url)), cors, closed: self.closed.clone(), blocks: BTreeMap::new(), used: VecDeque::new(), whole: None, len: None, at: 0 }
            }
        };
        Self::look_inside(file)
    }
    fn look_inside(mut file: File) -> Result<Box<dyn Feed>, Trouble> {
        let start = file.exact(0, 12).map_err(|_| Trouble::Unknown)?;
        file.at = 0;
        let feed: Box<dyn Feed> = if matches!(&start[4..8], b"ftyp" | b"moov" | b"styp" | b"mdat" | b"free" | b"wide") { Box::new(Mp4::open(file).map_err(|_| Trouble::Unknown)?) } else { Box::new(Stream::open(file).map_err(|_| Trouble::Unknown)?) };
        if feed.has(false) || feed.has(true) { Ok(feed) } else { Err(Trouble::Unknown) }
    }

    fn run(self, from: From, store: Option<Arc<Mutex<Store>>>) {
        let mut feed = match self.open(from, store) { Ok(f) => f, Err(e) => return if !self.closed.load(Ordering::Acquire) { self.fail(e) } };
        {
            let mut s = self.state.lock().unwrap();
            (s.duration, s.size, s.has, s.ready) = (feed.duration(), feed.size(), [feed.has(false), feed.has(true)], 1);
        }
        self.news();
        let has = [feed.has(false), feed.has(true)];
        let (mut eye, mut ear): (Option<(Arc<Kind>, Eye)>, Option<(Arc<Kind>, Ear)>) = (None, None);
        // Whether each track is at its end, for sound and for pictures
        let mut done = has.map(|h| !h);
        // Sound that waits to be sent, and where it ends
        let mut sound: VecDeque<(f64, u32, Vec<f32>)> = VecDeque::new();
        let (mut heard, mut seen) = (0.0f64, 0.0f64);
        let mut from = 0.0;
        let mut looked = Instant::now();
        let (mut was_playing, mut collected) = (false, false);
        let mut need_reseek = false;
        let mut paused_since: Option<Instant> = None;
        loop {
            if self.closed.load(Ordering::Acquire) { break; }
            // Only the last place to go to counts
            while self.hear.try_recv().is_ok() {}
            let to = self.state.lock().unwrap().to.take();
            if let Some(t) = to {
                self.page.tell(ToBrowser::SoundClear(self.id));
                if feed.seek(t).is_err() { return self.fail(Trouble::Network); }
                (eye, ear, done, from, heard, seen) = (None, None, has.map(|h| !h), t, t, t);
                need_reseek = false;
                paused_since = None;
                sound.clear();
                let mut s = self.state.lock().unwrap();
                s.frames.clear();
                s.shown = s.shown.max(1);
            }
            let (now, want_play, playing, n, room, meta_only) = {
                let mut s = self.state.lock().unwrap();
                due(&mut s);
                let meta_only = s.meta_only && !s.play && s.since.is_none() && s.to.is_none();
                let room = if meta_only {
                    0
                } else if s.play || s.since.is_some() {
                    (16_000_000 / (s.size.0 as usize * s.size.1 as usize * 4).max(1)).clamp(2, 6)
                } else {
                    1
                };
                (s.now(), s.play, s.since.is_some(), s.frames.len(), room, meta_only)
            };
            if need_reseek && (want_play || playing || (!meta_only && !done[1] && n < room)) {
                need_reseek = false;
                self.page.tell(ToBrowser::SoundClear(self.id));
                if feed.seek(now).is_err() { return self.fail(Trouble::Network); }
                (eye, ear, done, from, heard, seen) = (None, None, has.map(|h| !h), now, now, now);
                sound.clear();
            }
            let mut busy = false;
            if !done[1] && n < room {
                match feed.next(true) {
                    Ok(Next::Packet(p)) => {
                        busy = true;
                        if eye.as_ref().is_none_or(|e| !Arc::ptr_eq(&e.0, &p.kind)) {
                            if let Some((k, e)) = &mut eye { let turn = k.turn; self.see(e, None, turn, from, &mut seen); }
                            // A decoder starts with a picture that stands on its own
                            if p.key { match Eye::new(&p.kind) { Some(e) => eye = Some((p.kind.clone(), e)), None => return self.fail(Trouble::Broken) } }
                        }
                        if let Some((k, e)) = &mut eye && Arc::ptr_eq(k, &p.kind) { let turn = k.turn; self.see(e, Some(&p), turn, from, &mut seen); }
                    }
                    Ok(Next::End) => { if let Some((k, e)) = &mut eye { let turn = k.turn; self.see(e, None, turn, from, &mut seen); } done[1] = true; }
                    Ok(Next::Wait) => {}
                    Err(_) => return if self.closed.load(Ordering::Acquire) { } else { self.fail(Trouble::Network) },
                }
            }
            if !done[0] && !meta_only && heard < now + 2.0 * AHEAD {
                match feed.next(false) {
                    Ok(Next::Packet(p)) => {
                        busy = true;
                        if ear.as_ref().is_none_or(|e| !Arc::ptr_eq(&e.0, &p.kind)) { ear = Ear::new(&p.kind).map(|e| (p.kind.clone(), e)); }
                        if let Some((rate, mut b)) = ear.as_mut().and_then(|e| e.1.decode(&p)) {
                            let mut pts = p.pts;
                            let end = pts + b.len() as f64 / 2.0 / rate as f64;
                            if pts < from { let cut = (((from - pts) * rate as f64) as usize * 2).min(b.len()); b.drain(..cut); pts = from; }
                            if !b.is_empty() { sound.push_back((pts, rate, b)); }
                            heard = heard.max(end);
                        } else { heard = heard.max(p.pts + p.dur); }
                    }
                    Ok(Next::End) => done[0] = true,
                    Ok(Next::Wait) => {}
                    Err(_) => return if self.closed.load(Ordering::Acquire) { } else { self.fail(Trouble::Network) },
                }
            }
            if playing {
                while sound.front().is_some_and(|s| s.0 < now + AHEAD) {
                    let (_, rate, b) = sound.pop_front().unwrap();
                    self.page.send(ToBrowser::Sound(self.id, rate), bytemuck::cast_slice(&b));
                }
            }
            if self.judge(&*feed, done, heard, seen, busy, room, &mut looked) { self.news(); }
            let seekable = !feed.duration().is_infinite();
            // While nothing plays there is nothing to do until someone asks
            let (playing, drop_eye, want_play) = {
                let mut s = self.state.lock().unwrap();
                let playing = s.since.is_some();
                let idle_paused = !busy && !playing && !s.play && s.to.is_none() && (done[1] || !s.frames.is_empty()) && seekable;
                let mut drop_eye = false;
                if idle_paused && eye.is_some() {
                    let since = *paused_since.get_or_insert_with(Instant::now);
                    if s.size.0 as usize * s.size.1 as usize > 1_000_000 || since.elapsed() >= Duration::from_secs(2) {
                        drop_eye = true;
                        if s.frames.len() > 1 {
                            s.frames.truncate(1);
                            need_reseek = true;
                        } else if !done[1] {
                            need_reseek = true;
                        }
                    }
                } else if !idle_paused {
                    paused_since = None;
                }
                (playing, drop_eye, s.play || s.to.is_some())
            };
            if drop_eye {
                eye = None;
                paused_since = None;
                collect_heap();
                collected = true;
            }
            if !busy {
                if !playing && (was_playing || !collected) {
                    collect_heap();
                    collected = true;
                }
                let wait = if playing {
                    12
                } else if eye.is_some() && !want_play && paused_since.is_some() {
                    paused_since.map_or(2_000, |t| 2_000u64.saturating_sub(t.elapsed().as_millis() as u64).max(1))
                } else {
                    10_000
                };
                let _ = self.hear.recv_timeout(Duration::from_millis(wait));
            } else {
                collected = false;
            }
            was_playing = playing;
        }
        drop((feed, eye, ear, sound));
        collect_heap();
    }
    fn see(&self, e: &mut Eye, p: Option<&Packet>, turn: u8, from: f64, seen: &mut f64) {
        let dur = p.map_or(0.04, |p| if p.dur > 0.0 { p.dur } else { 0.04 });
        e.decode(p, |pts, y| {
            let skip = {
                let s = self.state.lock().unwrap();
                (s.since.is_some() && s.now() > pts + dur + 0.1) || s.frames.iter().any(|f| (f.pts - pts).abs() < 1e-4)
            };
            *seen = seen.max(pts + dur);
            // Pictures before the place to start at, and ones nobody will see any more, are not worth painting
            if pts + dur <= from + 1e-6 || skip { return; }
            if let Some(px) = paint(y, turn) {
                let mut s = self.state.lock().unwrap();
                s.size = (px.width() as u32, px.height() as u32);
                let i = s.frames.partition_point(|f| f.pts <= pts);
                s.frames.insert(i, Frame { pts, px: Arc::new(px) });
            }
        });
    }
    /// Starts and stops the clock, and says whether the page should hear about it.
    fn judge(&self, feed: &dyn Feed, done: [bool; 2], heard: f64, seen: f64, busy: bool, room: usize, looked: &mut Instant) -> bool {
        let mut s = self.state.lock().unwrap();
        let was = (s.ready, s.since.is_some(), s.ended, s.seeking, s.duration.to_bits());
        let now = s.now();
        let meta_only = s.meta_only && !s.play && s.since.is_none() && s.to.is_none();
        let end = [heard, seen].into_iter().zip(s.has).filter(|x| x.1).map(|x| x.0).fold(0.0, f64::max);
        // How far every track that goes on is ready
        let ready = [(heard, done[0]), (seen, done[1])].iter().filter(|x| !x.1).map(|x| x.0).fold(f64::INFINITY, f64::min);
        let (all, picture) = (done[0] && done[1], !s.has[1] || !s.frames.is_empty() || done[1]);
        let audio_ok = !s.has[0] || done[0] || heard > now + 0.15;
        let video_ok = !s.has[1] || done[1] || seen > now + 0.15 || (!s.frames.is_empty() && s.frames.len() >= room);
        let play_ok = picture && (all || (audio_ok && video_ok) || ready.is_infinite());
        let enough = play_ok || (was.0 == 4 && !s.seeking && picture && audio_ok && busy);
        s.ready = if meta_only { 1 } else if enough { 4 } else if picture && ready >= now { 2 } else { 1 };
        if s.seeking && s.to.is_none() && s.ready >= 2 { s.seeking = false; if s.has[1] { s.shown += 1; } }
        let look = looked.elapsed() > Duration::from_millis(250) || was.0 != s.ready || !busy && s.since.is_none();
        if look {
            *looked = Instant::now();
            s.here = feed.here(now);
            let d = feed.duration();
            if !(d.is_infinite() && all) { s.duration = d; }
        }
        // Some files do not say how long they are, and others are wrong about it
        if all && (s.duration.is_infinite() || s.duration.is_nan() || (s.duration - end).abs() < 0.5) && end > 0.0 { s.duration = end; }
        if s.since.is_some() {
            if all && now >= end - 1e-3 {
                s.stop();
                (s.base, s.ended) = (s.duration, true);
            } else if !all && now > ready {
                s.stop();
                s.base = ready.min(now);
                self.page.tell(ToBrowser::SoundPause(self.id, true));
            }
        } else if s.play && !s.ended && !s.seeking && play_ok {
            if all && now >= end - 1e-3 { s.ended = true } else {
                s.since = Some(Instant::now());
                self.page.tell(ToBrowser::SoundPause(self.id, false));
            }
        }
        look && s.since.is_some() || was != (s.ready, s.since.is_some(), s.ended, s.seeking, s.duration.to_bits())
    }
}

/// What `canPlayType` answers: 0 no, 1 maybe, 2 probably
pub fn plays(kind: &str) -> u8 {
    let (mime, rest) = kind.split_once(';').unwrap_or((kind, ""));
    let codecs: Vec<String> = rest.split_once("codecs=").map_or(vec![], |c| c.1.trim_matches(['"', '\'', ' ']).split(',').map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect());
    let (known, sure): (&[&str], bool) = match mime.trim().to_ascii_lowercase().as_str() {
        "video/mp4" | "audio/mp4" | "audio/x-m4a" | "video/x-m4v" | "video/quicktime" => (&["avc1", "avc3", "mp4a", "av01", "vp09", "opus", "flac", "mp3"], false),
        "video/webm" | "audio/webm" => (&["vp9", "vp09", "av01", "av1", "opus", "vorbis"], false),
        "audio/ogg" | "application/ogg" => (&["opus", "vorbis", "flac"], false),
        "audio/wav" | "audio/x-wav" | "audio/wave" => (&["1"], false),
        "audio/mpeg" | "audio/mp3" | "audio/flac" | "audio/x-flac" | "audio/aac" => (&["mp3", "flac", "mp4a"], true),
        _ => return 0,
    };
    if codecs.is_empty() { return if sure { 2 } else { 1 }; }
    // 10 bits of H.264 are beyond the decoder
    let fine = |c: &String| known.iter().any(|k| c == k || c.starts_with(&format!("{k}."))) && !c.starts_with("avc1.6e") && !c.starts_with("avc1.7a") && !c.starts_with("avc1.f4");
    if codecs.iter().all(fine) { 2 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> File {
        let b = std::fs::read(format!("{}/tests/media/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        File { web: None, cors: false, closed: Default::default(), blocks: BTreeMap::new(), used: VecDeque::new(), len: Some(b.len() as u64), whole: Some(b.into()), at: 0 }
    }
    /// The times of all pictures, the length of the sound in seconds, and how often it goes up through zero
    fn all(feed: &mut dyn Feed) -> (Vec<f64>, f64, usize) {
        let (mut times, mut long, mut waves, mut last) = (vec![], 0.0, 0, 0.0);
        let mut eye = None;
        while let Ok(Next::Packet(p)) = feed.next(true) {
            eye.get_or_insert_with(|| Eye::new(&p.kind).unwrap()).decode(Some(&p), |t, y| { assert_eq!(y.size, (320, 180)); times.push(t) });
        }
        if let Some(e) = &mut eye { e.decode(None, |t, _| times.push(t)); }
        let mut ear = None;
        while let Ok(Next::Packet(p)) = feed.next(false) {
            let Some((rate, b)) = ear.get_or_insert_with(|| Ear::new(&p.kind).unwrap()).decode(&p) else { continue };
            long += b.len() as f64 / 2.0 / rate as f64;
            for s in b.chunks_exact(2) { if last < 0.0 && s[0] >= 0.0 { waves += 1; } last = s[0]; }
        }
        (times, long, waves)
    }
    #[test]
    fn decodes() {
        for (name, pictures) in [("a.mp4", 75), ("frag.mp4", 75), ("a.webm", 75), ("av1.webm", 75), ("av1.mp4", 75), ("a.mp3", 0), ("a.ogg", 0), ("a.opus", 0), ("a.flac", 0), ("a.wav", 0)] {
            let mut feed = Work::look_inside(file(name)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let d = feed.duration();
            assert!((d - 3.0).abs() < 0.1, "{name}: {d}");
            let (times, long, waves) = all(&mut *feed);
            assert_eq!(times.len(), pictures, "{name}");
            for (i, t) in times.iter().enumerate() { assert!((t - times[0] - i as f64 * 0.04).abs() < 0.021, "{name}: picture {i} at {t}"); }
            assert!((long - 3.0).abs() < 0.15, "{name}: {long}");
            assert!((1300..=1360).contains(&waves), "{name}: {waves}");
            feed.seek(2.0).unwrap();
            let v = pictures > 0;
            let Ok(Next::Packet(p)) = feed.next(v) else { panic!("{name}") };
            assert!(p.pts <= 2.001 && p.pts > 0.9 && p.key, "{name}: {}", p.pts);
        }
    }
    #[test]
    fn appends() {
        let b = std::fs::read(format!("{}/tests/media/frag.mp4", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut s = Store::default();
        s.add();
        for part in b.chunks(1000) { assert!(s.append(0, part)); }
        s.end(true);
        let r = s.ranges(None);
        assert!(r.len() == 1 && r[0].0 < 0.05 && (r[0].1 - 3.0).abs() < 0.1, "{r:?}");
        let mut f = Fed { store: Arc::new(Mutex::new(s)), last: [None, None], from: 0.0 };
        assert_eq!(all(&mut f).0.len(), 75);
    }
    /// Broken files give errors, not crashes.
    #[test]
    fn survives() {
        let mut x = 1u32;
        let mut dice = || { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as usize };
        for name in ["a.mp4", "frag.mp4", "a.webm", "av1.mp4", "a.ogg", "a.mp3"] {
            let good = std::fs::read(format!("{}/tests/media/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
            for round in 0..25 {
                let mut b = good.clone();
                let within = if round % 2 == 0 { b.len().min(4000) } else { b.len() };
                for _ in 0..8 { let i = dice() % within; b[i] = dice() as u8; }
                if round % 5 == 0 { b.truncate(dice() % good.len()); }
                let f = File { web: None, cors: false, closed: Default::default(), blocks: BTreeMap::new(), used: VecDeque::new(), len: Some(b.len() as u64), whole: Some(b.clone().into()), at: 0 };
                let Ok(mut feed) = Work::look_inside(f) else { continue };
                let (mut eye, mut n): (Option<Eye>, _) = (None, 0);
                while let Ok(Next::Packet(p)) = feed.next(true) { if n > 40 { break; } n += 1; if let Some(e) = eye.as_mut() { e.decode(Some(&p), |_, y| { paint(y, 0); }) } else { eye = Eye::new(&p.kind); } }
                let (mut ear, mut n): (Option<Ear>, _) = (None, 0);
                while let Ok(Next::Packet(p)) = feed.next(false) { if n > 40 { break; } n += 1; if let Some(e) = ear.as_mut() { e.decode(&p); } else { ear = Ear::new(&p.kind); } }
                let mut s = Store::default(); s.add(); s.append(0, &b); s.ranges(None);
            }
        }
    }
}
