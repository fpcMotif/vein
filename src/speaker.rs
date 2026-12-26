//! Plays the sound of pages. It runs in the browser itself, because a page's process cannot reach the speakers.
//! What pages say is not trusted: there are limits on how many sounds one page has, and on how much waits.
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

/// A page and the number of one of its players
type Key = (usize, u32);
const PLAYERS: usize = 64;
/// How many seconds of sound can wait. A page sends about a third of a second ahead
const WAITING: usize = 4;

struct Voice {
    sound: VecDeque<[f32; 2]>,
    /// How many samples there are in a second
    rate: f32,
    speed: f32,
    volume: f32,
    paused: bool,
    /// How far the next sample is between the first two that wait
    at: f32,
}
#[derive(Default)]
struct Mixer(HashMap<Key, Voice>);
impl Mixer {
    fn voice(&mut self, k: Key) -> Option<&mut Voice> {
        if !self.0.contains_key(&k) && self.0.keys().filter(|x| x.0 == k.0).count() >= PLAYERS { return None; }
        Some(self.0.entry(k).or_insert(Voice { sound: VecDeque::new(), rate: 48_000.0, speed: 1.0, volume: 1.0, paused: false, at: 0.0 }))
    }
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    fn fill(&mut self, out: &mut [f32], channels: usize, rate: f32) {
        out.fill(0.0);
        for v in self.0.values_mut().filter(|v| !v.paused) {
            let step = v.rate * v.speed / rate;
            for frame in out.chunks_exact_mut(channels) {
                let Some(a) = v.sound.front().copied() else { break };
                let b = v.sound.get(1).copied().unwrap_or(a);
                let s = [0, 1].map(|i| (a[i] + (b[i] - a[i]) * v.at) * v.volume);
                if channels == 1 { frame[0] += (s[0] + s[1]) / 2.0 } else { frame[0] += s[0]; frame[1] += s[1]; }
                v.at += step;
                while v.at >= 1.0 { v.at -= 1.0; v.sound.pop_front(); }
            }
        }
        for s in out { *s = s.clamp(-1.0, 1.0); }
    }
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn silent(&self) -> bool {
        self.0.values().all(|v| v.paused || v.sound.is_empty())
    }
}

#[derive(Default)]
pub struct Speaker {
    mixer: Arc<Mutex<Mixer>>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    open: Arc<Mutex<bool>>,
}
impl Speaker {
    pub fn play(&self, k: Key, rate: u32, bytes: &[u8]) {
        if !(4_000..=384_000).contains(&rate) { return; }
        {
            let mut m = self.mixer.lock().unwrap();
            let Some(v) = m.voice(k) else { return };
            v.rate = rate as f32;
            let room = (rate as usize * WAITING).saturating_sub(v.sound.len());
            v.sound.extend(bytes.chunks_exact(8).take(room).map(|b| [&b[..4], &b[4..]].map(|b| { let s = f32::from_le_bytes(b.try_into().unwrap()); if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 } })));
        }
        #[cfg(target_os = "macos")]
        self.start();
    }
    pub fn pause(&self, k: Key, on: bool) {
        if let Some(v) = self.mixer.lock().unwrap().voice(k) { v.paused = on; }
    }
    /// Throws away what waits.
    pub fn clear(&self, k: Key) {
        if let Some(v) = self.mixer.lock().unwrap().0.get_mut(&k) { v.sound.clear(); }
    }
    pub fn speed(&self, k: Key, s: f32) {
        if let Some(v) = self.mixer.lock().unwrap().voice(k) { v.speed = if s.is_finite() { s.clamp(0.0, 16.0) } else { 1.0 }; }
    }
    pub fn volume(&self, k: Key, s: f32) {
        if let Some(v) = self.mixer.lock().unwrap().voice(k) { v.volume = if s.is_finite() { s.clamp(0.0, 1.0) } else { 0.0 }; }
    }
    pub fn close(&self, k: Key) {
        self.mixer.lock().unwrap().0.remove(&k);
    }
    /// Whether the page has a player, so it may be playing something
    pub fn has(&self, page: usize) -> bool {
        self.mixer.lock().unwrap().0.keys().any(|k| k.0 == page)
    }
    /// The page is gone.
    pub fn leave(&self, page: usize) {
        self.mixer.lock().unwrap().0.retain(|k, _| k.0 != page);
    }

    /// Opens the speakers. They are closed again after some seconds of silence, because an open one takes power.
    #[cfg(target_os = "macos")]
    fn start(&self) {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let mut open = self.open.lock().unwrap();
        if std::mem::replace(&mut *open, true) { return; }
        let (mixer, open) = (self.mixer.clone(), self.open.clone());
        std::thread::spawn(move || {
            let run = || -> Result<(), Box<dyn std::error::Error>> {
                let device = cpal::default_host().default_output_device().ok_or("no speakers")?;
                let config: cpal::StreamConfig = device.default_output_config()?.into();
                let (channels, rate) = (config.channels as usize, u32::from(config.sample_rate) as f32);
                let (m, lost) = (mixer.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
                let gone = lost.clone();
                let stream = device.build_output_stream(&config, move |out: &mut [f32], _: &_| m.lock().unwrap().fill(out, channels, rate), move |_| gone.store(true, std::sync::atomic::Ordering::Release), None)?;
                stream.play()?;
                let mut quiet = 0;
                while quiet < 5 && !lost.load(std::sync::atomic::Ordering::Acquire) {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    quiet = if mixer.lock().unwrap().silent() { quiet + 1 } else { 0 };
                }
                Ok(())
            };
            if let Err(e) = run() {
                eprintln!("vein: no sound: {e}");
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
            *open.lock().unwrap() = false;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixes() {
        let s = Speaker::default();
        let loud: Vec<u8> = [0.5f32, -0.5].repeat(100).iter().flat_map(|v| v.to_le_bytes()).collect();
        s.play((1, 1), 24_000, &loud);
        s.play((1, 2), 48_000, &loud);
        s.volume((1, 2), 0.5);
        let mut out = vec![9.0; 600];
        s.mixer.lock().unwrap().fill(&mut out, 2, 48_000.0);
        // The first lasts 200 frames at this speed, and the second one 100
        assert_eq!((out[0], out[1], out[198], out[300], out[500]), (0.75, -0.75, 0.75, 0.5, 0.0));
        assert!(s.mixer.lock().unwrap().silent());
        s.play((1, 1), 48_000, &f32::NAN.to_le_bytes().repeat(2_000_000));
        assert_eq!(s.mixer.lock().unwrap().0[&(1, 1)].sound.len(), 48_000 * WAITING);
        for i in 0..1000 { s.play((1, i), 48_000, &loud); }
        assert_eq!(s.mixer.lock().unwrap().0.len(), PLAYERS);
        s.leave(1);
        assert!(s.mixer.lock().unwrap().0.is_empty());
    }
}
