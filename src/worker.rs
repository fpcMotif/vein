//! Workers and message ports. A worker is a thread with a JavaScript heap of its own, inside the page's locked-down process.
//! Heaps share nothing: a message is text, plus bytes and pictures that go along with it.
use crate::link::{Heard, Link};
use crate::page::Page;
use blitz_dom::FontContext;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vello_cpu::Pixmap;

/// A message between two heaps, as written by `pack` in messages.js.
#[derive(Clone)]
pub struct Mail {
    pub text: Vec<u16>,
    pub parts: Vec<Part>,
}
#[derive(Clone)]
pub enum Part {
    Bytes(Arc<Vec<u8>>),
    Picture(Arc<Pixmap>),
}

/// One end of a channel. The other end has the same number with the last bit flipped.
struct Port {
    /// The heap that has this end, or nothing while it is on its way to another heap
    lane: Option<u32>,
    waiting: Vec<Mail>,
}

struct Lane {
    to: Sender<Heard>,
    stop: Arc<AtomicBool>,
    idle: bool,
    /// Not a heap, but something that loads files
    helper: bool,
}

/// A blob that has an address, so that every heap can read it
type Blob = (String, Arc<Vec<u8>>);

/// What the heaps of one page have in common. A lane is the number of a heap, and the page's own is 0.
#[derive(Default)]
pub struct Hub {
    lanes: Mutex<HashMap<u32, Lane>>,
    ports: Mutex<HashMap<u32, Port>>,
    next_port: AtomicU32,
    next_lane: AtomicU32,
    /// Messages that no heap has read yet
    unread: AtomicUsize,
    pub blobs: Mutex<HashMap<String, Blob>>,
}

/// Requests of every lane go through one pipe, so their numbers start with the lane
pub const LANE: u32 = 22;
const LANES: u32 = 1 << (32 - LANE);

impl Hub {
    pub fn join(&self, to: Sender<Heard>, helper: bool) -> (u32, Arc<AtomicBool>) {
        let mut lanes = self.lanes.lock().unwrap();
        let mut lane = 0;
        while lanes.contains_key(&lane) || lane == 0 && !lanes.is_empty() {
            lane = 1 + self.next_lane.fetch_add(1, Ordering::Relaxed) % (LANES - 1);
        }
        let stop = Arc::new(AtomicBool::new(false));
        lanes.insert(lane, Lane { to, stop: stop.clone(), idle: lane == 0 || helper, helper });
        (lane, stop)
    }
    pub fn leave(&self, lane: u32) {
        self.lanes.lock().unwrap().remove(&lane);
        self.ports.lock().unwrap().retain(|_, p| p.lane != Some(lane));
    }
    pub fn room(&self) -> bool {
        self.lanes.lock().unwrap().len() < LANES as usize / 2
    }
    pub fn tell(&self, lane: u32, h: Heard) {
        if let Some(l) = self.lanes.lock().unwrap().get(&lane) {
            let _ = l.to.send(h);
        }
    }
    /// Stops a worker, even in the middle of a script.
    pub fn stop(&self, lane: u32) {
        if let Some(l) = self.lanes.lock().unwrap().get(&lane) {
            l.stop.store(true, Ordering::Release);
            let _ = l.to.send(Heard::Asset);
        }
    }
    fn idle(&self, lane: u32, idle: bool) {
        if let Some(l) = self.lanes.lock().unwrap().get_mut(&lane) {
            l.idle = idle;
        }
    }
    /// Whether a worker still does something, or a message is still on its way.
    pub fn working(&self) -> bool {
        self.unread.load(Ordering::Acquire) > 0 || self.lanes.lock().unwrap().values().any(|l| !l.idle)
    }

    pub fn pair(&self, lane: u32) -> u32 {
        let id = self.next_port.fetch_add(2, Ordering::Relaxed);
        let mut ports = self.ports.lock().unwrap();
        for i in [id, id + 1] {
            ports.insert(i, Port { lane: Some(lane), waiting: vec![] });
        }
        id
    }
    fn mail(&self, lane: u32, port: u32, m: Mail) {
        self.unread.fetch_add(1, Ordering::AcqRel);
        self.tell(lane, Heard::Mail(port, m));
    }
    /// Sends a message from `port` to its other end.
    pub fn post(&self, port: u32, m: Mail) {
        let mut ports = self.ports.lock().unwrap();
        if let Some(p) = ports.get_mut(&(port ^ 1)) {
            match p.lane {
                Some(l) => self.mail(l, port ^ 1, m),
                None => p.waiting.push(m),
            }
        }
    }
    /// The heap that had this end sends it away, with the messages it did not read.
    pub fn send_off(&self, port: u32, unread: Vec<Mail>) {
        if let Some(p) = self.ports.lock().unwrap().get_mut(&port) {
            p.lane = None;
            p.waiting.splice(0..0, unread);
        }
    }
    pub fn claim(&self, port: u32, lane: u32) {
        let mut ports = self.ports.lock().unwrap();
        if let Some(p) = ports.get_mut(&port) {
            p.lane = Some(lane);
            for m in std::mem::take(&mut p.waiting) {
                self.mail(lane, port, m);
            }
        }
    }
    /// A message came for an end that has moved on in the meantime.
    pub fn forward(&self, port: u32, m: Mail) {
        self.post(port ^ 1, m);
    }
    pub fn read(&self) {
        self.unread.fetch_sub(1, Ordering::AcqRel);
    }
    pub fn close(&self, port: u32) {
        self.ports.lock().unwrap().remove(&port);
    }
    /// Tells every other heap of the page something.
    pub fn shout(&self, from: u32, name: &str, m: &Mail) {
        for (_, l) in self.lanes.lock().unwrap().iter().filter(|(k, l)| **k != from && !l.helper) {
            self.unread.fetch_add(1, Ordering::AcqRel);
            let _ = l.to.send(Heard::Shout(name.into(), m.clone()));
        }
    }
}

pub struct Job {
    pub url: String,
    pub code: Option<String>,
    pub name: String,
    pub module: bool,
    pub port: u32,
}

/// Starts a worker, and returns its lane.
pub fn start(page: &Arc<Link>, job: Job, fonts: FontContext, quiet: bool) -> u32 {
    let (link, inbox, stop) = page.branch();
    let lane = link.lane;
    let work = move || {
        let hub = link.hub();
        if let Ok(mut p) = Page::worker(&job, link.clone(), inbox, stop.clone(), fonts, quiet) {
            let mut last = Instant::now();
            while !stop.load(Ordering::Acquire) {
                let frame = last.elapsed() >= Duration::from_millis(15);
                if frame { last = Instant::now(); }
                let sleep = p.run(frame, Duration::from_millis(50));
                if stop.load(Ordering::Acquire) { break; }
                if sleep == Some(Duration::ZERO) { continue; }
                p.show_canvases();
                hub.idle(lane, sleep.is_none_or(|d| d > Duration::from_millis(500)));
                p.hear(Some(sleep.unwrap_or(Duration::from_secs(3600))));
                hub.idle(lane, false);
            }
        }
        link.hang_up();
        hub.leave(lane);
    };
    if std::thread::Builder::new().name("worker".into()).stack_size(8 << 20).spawn(work).is_err() {
        page.hub().leave(lane);
    }
    lane
}
