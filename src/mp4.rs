//! Reads MP4 files: whole ones, and the pieces that streaming sites append. Every number in a file can be a lie, so nothing here trusts one.

/// What a track holds, and what its decoder needs to start.
#[derive(Clone, Debug, PartialEq)]
pub enum Codec {
    /// H.264, with the stream's parameters and how many bytes the length of a piece takes
    Avc { head: Vec<u8>, len: usize },
    Vp9,
    /// AV1, with the sequence header
    Av1(Vec<u8>),
    Aac(Vec<u8>),
    Opus(Vec<u8>),
    Flac(Vec<u8>),
    Mp3,
    Other(String),
}
#[derive(Clone, Debug)]
pub struct Track {
    pub id: u32,
    pub video: bool,
    pub codec: Codec,
    /// Ticks in a second
    pub scale: f64,
    pub size: (u32, u32),
    pub rate: u32,
    pub channels: u16,
    /// Quarter turns to the right
    pub turn: u8,
    /// How much later the track starts than its samples say, in seconds
    pub shift: f64,
    pub samples: Vec<Sample>,
    /// Defaults for the samples of later pieces: length, size and flags
    defaults: (u32, u32, u32),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub at: u64,
    pub size: u32,
    /// When it is decoded and shown, in seconds
    pub dts: f64,
    pub pts: f64,
    pub dur: f64,
    pub key: bool,
}
#[derive(Clone, Debug, Default)]
pub struct Movie {
    pub tracks: Vec<Track>,
    pub duration: f64,
    /// More samples follow in pieces
    pub pieces: bool,
}

/// A stretch of bytes. Reading past its end gives `None`.
#[derive(Clone, Copy)]
pub struct Bits<'a>(pub &'a [u8]);
impl<'a> Bits<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Option<u64> {
        Some((self.u32()? as u64) << 32 | self.u32()? as u64)
    }
    fn wide(&mut self, version: u8) -> Option<u64> {
        if version == 1 { self.u64() } else { self.u32().map(u64::from) }
    }
    /// The version and flags that many boxes start with
    fn full(&mut self) -> Option<(u8, u32)> {
        let v = self.u32()?;
        Some(((v >> 24) as u8, v & 0xff_ffff))
    }
    /// The next box: its name, what is in it, and how long it is with its head
    fn next(&mut self) -> Option<([u8; 4], Bits<'a>)> {
        let (kind, head, size) = head(self.0)?;
        let size = if size == 0 { self.0.len() } else { usize::try_from(size).ok()? };
        let all = self.take(size.min(self.0.len()))?;
        Some((kind, Bits(all.get(head..)?)))
    }
    fn find(&self, want: &[u8; 4]) -> Option<Bits<'a>> {
        let mut b = *self;
        while let Some((k, inner)) = b.next() {
            if &k == want { return Some(inner); }
        }
        None
    }
}

/// The name of the box that starts here, the length of its head, and its whole length. 0 means up to the end.
pub fn head(b: &[u8]) -> Option<([u8; 4], usize, u64)> {
    let mut r = Bits(b);
    let size = r.u32()? as u64;
    let kind: [u8; 4] = r.take(4)?.try_into().ok()?;
    let (head, size) = if size == 1 { (16, r.u64()?) } else { (8, size) };
    (size == 0 || size >= head as u64).then_some((kind, head, size))
}

/// No file has more samples than this in one track
const MOST: usize = 8_000_000;

/// Reads a `moov` box.
pub fn movie(moov: Bits) -> Option<Movie> {
    let mut m = Movie::default();
    let mut b = moov;
    let mut scale = 1000.0;
    while let Some((kind, mut inner)) = b.next() {
        match &kind {
            b"mvhd" => {
                let (v, _) = inner.full()?;
                inner.skip(if v == 1 { 16 } else { 8 })?;
                scale = inner.u32()?.max(1) as f64;
                m.duration = inner.wide(v)? as f64 / scale;
            }
            b"trak" => if let Some(t) = track(inner, scale) { m.tracks.push(t) },
            _ => {}
        }
    }
    if let Some(mut x) = moov.find(b"mvex") {
        m.pieces = true;
        while let Some((kind, mut t)) = x.next() {
            match &kind {
                b"trex" => {
                    t.full()?;
                    let id = t.u32()?;
                    t.u32()?;
                    let d = (t.u32()?, t.u32()?, t.u32()?);
                    for k in m.tracks.iter_mut().filter(|k| k.id == id) { k.defaults = d; }
                }
                b"mehd" => { let (v, _) = t.full()?; m.duration = t.wide(v)? as f64 / scale; }
                _ => {}
            }
        }
    }
    let end = m.tracks.iter().filter_map(|t| t.samples.last()).map(|s| s.pts + s.dur).fold(0.0, f64::max);
    if m.duration == 0.0 || m.duration > 1e9 { m.duration = end; }
    (!m.tracks.is_empty()).then_some(m)
}

fn track(trak: Bits, movie_scale: f64) -> Option<Track> {
    let mut tk = trak.find(b"tkhd")?;
    let (v, _) = tk.full()?;
    tk.skip(if v == 1 { 16 } else { 8 })?;
    let id = tk.u32()?;
    tk.skip(4 + if v == 1 { 8 } else { 4 } + 8 + 8)?;
    let m: Vec<i32> = (0..9).map(|_| tk.u32().map(|v| v as i32)).collect::<Option<_>>()?;
    let turn = match (m[0].signum(), m[1].signum(), m[3].signum(), m[4].signum()) { (0, 1, -1, 0) => 1, (-1, 0, 0, -1) => 2, (0, -1, 1, 0) => 3, _ => 0 };
    let media = trak.find(b"mdia")?;
    let mut mh = media.find(b"mdhd")?;
    let (v, _) = mh.full()?;
    mh.skip(if v == 1 { 16 } else { 8 })?;
    let scale = mh.u32()?.max(1) as f64;
    let kind = media.find(b"hdlr")?.0.get(8..12)?;
    let video = match kind { b"vide" => true, b"soun" => false, _ => return None };
    let table = media.find(b"minf")?.find(b"stbl")?;
    let mut t = Track { id, video, codec: Codec::Other(String::new()), scale, size: (0, 0), rate: 0, channels: 0, turn, shift: 0.0, samples: vec![], defaults: (0, 0, 0) };
    let mut sd = table.find(b"stsd")?;
    sd.skip(8)?;
    let (name, e) = sd.next()?;
    entry(&mut t, &name, e);
    // An edit list can leave out the start of a track, or begin with a pause
    if let Some(mut l) = trak.find(b"edts").and_then(|e| e.find(b"elst")) {
        let (v, _) = l.full()?;
        for _ in 0..l.u32()?.min(16) {
            let (dur, at) = (l.wide(v)? as f64, if v == 1 { l.u64()? as i64 } else { l.u32()? as i32 as i64 });
            l.skip(4)?;
            if at < 0 { t.shift += dur / movie_scale; } else { t.shift -= at as f64 / scale; break; }
        }
    }
    t.samples = samples(table, scale, t.shift).unwrap_or_default();
    Some(t)
}

fn entry(t: &mut Track, name: &[u8; 4], mut e: Bits) -> Option<()> {
    t.codec = Codec::Other(String::from_utf8_lossy(name).into());
    if t.video {
        e.skip(24)?;
        t.size = (e.u16()? as u32, e.u16()? as u32);
        e.skip(50)?;
        t.codec = match name {
            b"avc1" | b"avc3" => avc(e.find(b"avcC")?)?,
            b"vp09" => Codec::Vp9,
            b"av01" => Codec::Av1(e.find(b"av1C")?.0.get(4..)?.to_vec()),
            _ => return None,
        };
        return Some(());
    }
    e.skip(8)?;
    let version = e.u16()?;
    e.skip(6)?;
    t.channels = e.u16()?;
    e.skip(6)?;
    t.rate = e.u32()? >> 16;
    e.skip(match version { 1 => 16, 2 => 36, _ => 0 })?;
    t.codec = match name {
        b"mp4a" => {
            let es = e.find(b"esds").or_else(|| e.find(b"wave")?.find(b"esds"))?;
            let (kind, info) = esds(es)?;
            match kind { 0x40 | 0x66..=0x68 => Codec::Aac(info), 0x69 | 0x6b => Codec::Mp3, _ => return None }
        }
        b"Opus" => {
            // The same as the head of an Ogg stream, but with the bytes of its numbers the other way round
            let mut d = e.find(b"dOps")?;
            d.u8()?;
            let (channels, skip, rate, gain) = (d.u8()?, d.u16()?, d.u32()?, d.u16()?);
            let mut h = b"OpusHead\x01".to_vec();
            h.push(channels);
            h.extend(skip.to_le_bytes());
            h.extend(rate.to_le_bytes());
            h.extend(gain.to_le_bytes());
            h.extend(d.0);
            t.rate = 48_000;
            Codec::Opus(h)
        }
        b"fLaC" => Codec::Flac(e.find(b"dfLa")?.0.get(8..)?.to_vec()),
        b".mp3" => Codec::Mp3,
        _ => return None,
    };
    Some(())
}

/// Turns the parameters of H.264 into the form a decoder reads
pub fn avc(mut c: Bits) -> Option<Codec> {
    c.skip(4)?;
    let len = (c.u8()? & 3) as usize + 1;
    let mut head = vec![];
    for mask in [31, 255] {
        for _ in 0..c.u8()? & mask {
            let n = c.u16()? as usize;
            head.extend([0, 0, 0, 1]);
            head.extend(c.take(n)?);
        }
    }
    Some(Codec::Avc { head, len })
}
/// The kind of sound, and what its decoder needs
fn esds(mut e: Bits) -> Option<(u8, Vec<u8>)> {
    fn part<'a>(b: &mut Bits<'a>) -> Option<(u8, Bits<'a>)> {
        let tag = b.u8()?;
        let mut n = 0usize;
        for _ in 0..4 {
            let v = b.u8()?;
            n = n << 7 | (v & 127) as usize;
            if v < 128 { break; }
        }
        Some((tag, Bits(b.take(n.min(b.0.len()))?)))
    }
    e.skip(4)?;
    let (_, mut es) = part(&mut e)?;
    es.skip(2)?;
    let flags = es.u8()?;
    if flags & 0x80 != 0 { es.skip(2)?; }
    if flags & 0x40 != 0 { let n = es.u8()? as usize; es.skip(n)?; }
    if flags & 0x20 != 0 { es.skip(2)?; }
    let (_, mut d) = part(&mut es)?;
    let kind = d.u8()?;
    d.skip(12)?;
    Some((kind, part(&mut d).map(|(_, i)| i.0.to_vec()).unwrap_or_default()))
}

fn samples(table: Bits, scale: f64, shift: f64) -> Option<Vec<Sample>> {
    let mut sz = table.find(b"stsz")?;
    sz.full()?;
    let (same, count) = (sz.u32()?, sz.u32()? as usize);
    if count > MOST || same == 0 && sz.0.len() < count * 4 { return None; }
    let (mut co, wide) = match table.find(b"stco") { Some(c) => (c, false), None => (table.find(b"co64")?, true) };
    co.full()?;
    let chunks = co.u32()? as usize;
    let mut sc = table.find(b"stsc")?;
    sc.full()?;
    let runs: Vec<(u32, u32)> = (0..sc.u32()?).map_while(|_| { let r = (sc.u32()?, sc.u32()?); sc.u32()?; Some(r) }).collect();
    let mut all = Vec::with_capacity(count);
    let mut run = 0;
    for c in 0..chunks {
        if all.len() == count { break; }
        let mut at = if wide { co.u64()? } else { co.u32()? as u64 };
        while runs.get(run + 1).is_some_and(|r| r.0 as usize <= c + 1) { run += 1; }
        for _ in 0..runs.get(run)?.1 {
            if all.len() == count { break; }
            let size = if same > 0 { same } else { sz.u32()? };
            all.push(Sample { at, size, dts: 0.0, pts: 0.0, dur: 0.0, key: true });
            at = at.checked_add(size as u64)?;
        }
    }
    let mut ts = table.find(b"stts")?;
    ts.full()?;
    let (mut i, mut now) = (0, 0u64);
    for _ in 0..ts.u32()? {
        let (Some(n), Some(d)) = (ts.u32(), ts.u32()) else { break };
        for _ in 0..n {
            let Some(s) = all.get_mut(i) else { break };
            s.dts = now as f64 / scale + shift;
            s.pts = s.dts;
            s.dur = d as f64 / scale;
            now += d as u64;
            i += 1;
        }
    }
    if let Some(mut ct) = table.find(b"ctts") {
        ct.full()?;
        let mut i = 0;
        for _ in 0..ct.u32()? {
            let (Some(n), Some(o)) = (ct.u32(), ct.u32()) else { break };
            for _ in 0..n {
                let Some(s) = all.get_mut(i) else { break };
                s.pts += o as i32 as f64 / scale;
                i += 1;
            }
        }
    }
    if let Some(mut ss) = table.find(b"stss") {
        ss.full()?;
        for s in &mut all { s.key = false; }
        for _ in 0..ss.u32()? {
            let Some(n) = ss.u32() else { break };
            if let Some(s) = all.get_mut((n as usize).wrapping_sub(1)) { s.key = true; }
        }
    }
    Some(all)
}

/// How long all pieces are together, from a `sidx` box.
pub fn index(mut b: Bits) -> Option<f64> {
    let (v, _) = b.full()?;
    b.u32()?;
    let scale = b.u32()?.max(1) as f64;
    b.wide(v)?;
    b.wide(v)?;
    b.skip(2)?;
    let mut all = 0u64;
    for _ in 0..b.u16()? {
        b.u32()?;
        all += b.u32()? as u64;
        b.u32()?;
    }
    Some(all as f64 / scale)
}

/// Reads a `moof` box that starts at `from`, and gives the new samples of each track.
pub fn piece(moof: Bits, from: u64, tracks: &[Track], next: &mut std::collections::HashMap<u32, u64>) -> Vec<(u32, Vec<Sample>)> {
    let mut out = vec![];
    let mut b = moof;
    while let Some((kind, traf)) = b.next() {
        if &kind == b"traf" && let Some(s) = fragment(traf, from, tracks, next) { out.push(s); }
    }
    out
}
fn fragment(traf: Bits, from: u64, tracks: &[Track], next: &mut std::collections::HashMap<u32, u64>) -> Option<(u32, Vec<Sample>)> {
    let mut h = traf.find(b"tfhd")?;
    let (_, f) = h.full()?;
    let id = h.u32()?;
    let t = tracks.iter().find(|t| t.id == id)?;
    let base = if f & 1 != 0 { h.u64()? } else { from };
    if f & 2 != 0 { h.u32()?; }
    let dur = if f & 8 != 0 { h.u32()? } else { t.defaults.0 };
    let size = if f & 16 != 0 { h.u32()? } else { t.defaults.1 };
    let flags = if f & 32 != 0 { h.u32()? } else { t.defaults.2 };
    let mut now = *next.get(&id).unwrap_or(&0);
    if let Some(mut d) = traf.find(b"tfdt") { let (v, _) = d.full()?; now = d.wide(v)?; }
    let (mut all, mut at, mut b) = (vec![], base, traf);
    while let Some((kind, mut r)) = b.next() {
        if &kind != b"trun" { continue; }
        let (_, f) = r.full()?;
        let n = r.u32()?;
        if f & 1 != 0 { at = base.checked_add_signed(r.u32()? as i32 as i64)?; }
        let first = if f & 4 != 0 { Some(r.u32()?) } else { None };
        for i in 0..n {
            if all.len() > MOST { return None; }
            let dur = if f & 0x100 != 0 { r.u32()? } else { dur };
            let size = if f & 0x200 != 0 { r.u32()? } else { size };
            let own = if f & 0x400 != 0 { r.u32()? } else { flags };
            let flags = if i == 0 { first.unwrap_or(own) } else { own };
            let later = if f & 0x800 != 0 { r.u32()? as i32 as f64 } else { 0.0 };
            // A run without sizes, lengths or flags could claim billions of samples
            if f & 0xf00 == 0 && size == 0 { return None; }
            let dts = now as f64 / t.scale + t.shift;
            all.push(Sample { at, size, dts, pts: dts + later / t.scale, dur: dur as f64 / t.scale, key: flags & 0x1_0000 == 0 });
            at = at.checked_add(size as u64)?;
            now = now.checked_add(dur as u64)?;
        }
    }
    next.insert(id, now);
    Some((id, all))
}
