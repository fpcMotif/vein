//! The page's side of the wire: asks the browser for everything the page needs.
use crate::wire::{Area, Pipe, ToBrowser, ToPage, receive};
use crate::worker::{Hub, LANE, Mail};
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use blitz_traits::shell::{ClipboardError, ShellProvider};
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;
use vello_cpu::Pixmap;

pub enum Heard {
    Said(ToPage, Bytes),
    /// A style sheet, image or font is ready
    Asset,
    /// A message for one end of a channel
    Mail(u32, Mail),
    /// A message for every `BroadcastChannel` with this name
    Shout(String, Mail),
    /// What a worker drew for a canvas of the page
    Drawing(u32, Arc<Pixmap>),
    /// Something changed at the player with this number
    Media(u32),
}

/// The page's end of the pipe to the browser, which its workers use too
struct Wire {
    pipe: Pipe,
    waiting: Mutex<HashMap<u32, (Arc<Link>, Box<dyn NetHandler>)>>,
    next: AtomicU32,
    /// Answers to questions that wait
    answers: Mutex<Receiver<ToPage>>,
    hub: Hub,
}

/// The connection of one heap: the page's own, or a worker's
pub struct Link {
    wire: Arc<Wire>,
    pub lane: u32,
    to: Sender<Heard>,
    busy: AtomicUsize,
    finished: AtomicUsize,
    /// The layout side wants another picture, for a blinking cursor for example
    pub redraw: AtomicBool,
    sockets: Mutex<HashSet<u32>>,
}

const ID: u32 = (1 << LANE) - 1;

type DecodeJob = Box<dyn FnOnce() + Send>;

fn decode_spawn(job: DecodeJob) {
    static POOL: LazyLock<Arc<(Mutex<VecDeque<DecodeJob>>, Condvar)>> = LazyLock::new(|| {
        let pool = Arc::new((Mutex::new(VecDeque::<DecodeJob>::new()), Condvar::new()));
        for _ in 0..2 {
            let pool = pool.clone();
            let _ = std::thread::Builder::new()
                .name("decode".into())
                .stack_size(2 << 20)
                .spawn(move || {
                    let (lock, cvar) = &*pool;
                    loop {
                        let job = {
                            let mut q = lock.lock().unwrap();
                            if let Some(job) = q.pop_front() {
                                job
                            } else {
                                drop(q);
                                crate::collect_memory(false);
                                let q = lock.lock().unwrap();
                                let (mut q, _) = cvar
                                    .wait_timeout_while(q, Duration::from_secs(1), |q| q.is_empty())
                                    .unwrap();
                                if let Some(job) = q.pop_front() {
                                    job
                                } else {
                                    drop(q);
                                    crate::collect_memory(true);
                                    let q = lock.lock().unwrap();
                                    let mut q = cvar.wait_while(q, |q| q.is_empty()).unwrap();
                                    q.pop_front().unwrap()
                                }
                            }
                        };
                        job();
                    }
                });
        }
        pool
    });
    let (lock, cvar) = &**POOL;
    lock.lock().unwrap().push_back(job);
    cvar.notify_one();
}

impl Link {
    pub fn new(s: UnixStream) -> (Arc<Self>, Receiver<Heard>) {
        let (answer, answers) = channel();
        let wire = Arc::new(Wire { pipe: Pipe::new(s.try_clone().expect("socket")), waiting: Default::default(), next: AtomicU32::new(1), answers: Mutex::new(answers), hub: Hub::default() });
        let (link, inbox, _) = Self::on(wire.clone(), false);
        std::thread::spawn(move || {
            let mut from = std::io::BufReader::with_capacity(1 << 16, s);
            while let Ok((m, body)) = receive::<ToPage>(&mut from) {
                match m {
                    ToPage::Asset { id, url, ok } => {
                        let Some((link, done)) = wire.waiting.lock().unwrap().remove(&id) else { continue };
                        if !ok { link.log(2, &format!("Not loaded: {url} ({})", String::from_utf8_lossy(&body))); }
                        // Unpacking an image takes a while, so others need not wait for it
                        decode_spawn(Box::new(move || {
                            if ok { done.bytes(url, body) } else { done.error(url, String::from_utf8_lossy(&body).into_owned()) }
                            link.finished.fetch_add(1, Ordering::AcqRel);
                            link.busy.fetch_sub(1, Ordering::AcqRel);
                            let _ = link.to.send(Heard::Asset);
                        }));
                    }
                    m @ (ToPage::Items(_) | ToPage::Cookies(_)) => { let _ = answer.send(m); }
                    ToPage::Reply { id, status, url, headers } => wire.hub.tell(id >> LANE, Heard::Said(ToPage::Reply { id: id & ID, status, url, headers }, body)),
                    ToPage::Socket(id, what) => wire.hub.tell(id >> LANE, Heard::Said(ToPage::Socket(id & ID, what), body)),
                    ToPage::Shout(name) => {
                        let text = body.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
                        wire.hub.shout(u32::MAX, &name, &Mail { text, parts: vec![] });
                    }
                    m => wire.hub.tell(0, Heard::Said(m, body)),
                }
            }
            // The browser is gone, so nobody needs this page
            unsafe { libc::_exit(0) }
        });
        (link, inbox)
    }
    fn on(wire: Arc<Wire>, helper: bool) -> (Arc<Self>, Receiver<Heard>, Arc<AtomicBool>) {
        let (to, inbox) = channel();
        let (lane, stop) = wire.hub.join(to.clone(), helper);
        (Arc::new(Link { wire, lane, to, busy: AtomicUsize::new(0), finished: AtomicUsize::new(0), redraw: AtomicBool::new(false), sockets: Default::default() }), inbox, stop)
    }
    /// The connection of a new worker
    pub fn branch(&self) -> (Arc<Self>, Receiver<Heard>, Arc<AtomicBool>) {
        Self::on(self.wire.clone(), false)
    }
    /// The connection of something that only loads files
    pub fn helper(&self) -> (Arc<Self>, Receiver<Heard>) {
        let (link, inbox, _) = Self::on(self.wire.clone(), true);
        (link, inbox)
    }
    pub fn hub(&self) -> &Hub {
        &self.wire.hub
    }
    pub fn id(&self, id: u32) -> u32 {
        self.lane << LANE | id & ID
    }
    pub fn tell(&self, m: ToBrowser) {
        self.send(m, &[]);
    }
    /// Puts a line into the console of the window.
    pub fn log(&self, level: u8, text: &str) {
        if !crate::page::ALONE.load(Ordering::Acquire) { self.tell(ToBrowser::Log(level, text.chars().take(4000).collect())); }
    }
    pub fn send(&self, m: ToBrowser, body: &[u8]) {
        match &m {
            ToBrowser::SocketOpen { id, .. } => { self.sockets.lock().unwrap().insert(*id); }
            ToBrowser::SocketClose(id, ..) => { self.sockets.lock().unwrap().remove(id); }
            _ => {}
        }
        let _ = self.wire.pipe.send(&m, body);
    }
    /// Closes what a worker left open.
    pub fn hang_up(&self) {
        let open = std::mem::take(&mut *self.sockets.lock().unwrap());
        for id in open {
            self.tell(ToBrowser::SocketClose(id, None, String::new()));
        }
    }
    pub fn items(&self, area: Area) -> Vec<(String, String)> {
        let answers = self.wire.answers.lock().unwrap();
        self.tell(ToBrowser::Items(area));
        match answers.recv() { Ok(ToPage::Items(v)) => v, _ => vec![] }
    }
    pub fn cookies(&self) -> String {
        let answers = self.wire.answers.lock().unwrap();
        self.tell(ToBrowser::Cookies);
        match answers.recv() { Ok(ToPage::Cookies(s)) => s, _ => String::new() }
    }
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Acquire) > 0
    }
    /// Goes up whenever a style sheet, image or font has arrived
    pub fn finished(&self) -> usize {
        self.finished.load(Ordering::Acquire)
    }
}

/// Style sheets, images and fonts, which the layout code asks for itself
pub struct Assets(pub Arc<Link>);
impl NetProvider for Assets {
    fn fetch(&self, _: usize, r: Request, done: Box<dyn NetHandler>) {
        let l = &self.0;
        let id = l.wire.next.fetch_add(1, Ordering::Relaxed);
        l.busy.fetch_add(1, Ordering::AcqRel);
        l.wire.waiting.lock().unwrap().insert(id, (l.clone(), done));
        l.tell(ToBrowser::Asset { id, url: r.url.to_string() });
    }
}

/// What the page wants from the window
pub struct Shell(pub Arc<Link>);
impl ShellProvider for Shell {
    fn request_redraw(&self) {
        self.0.redraw.store(true, Ordering::Release);
    }
    fn set_cursor(&self, icon: Option<cursor_icon::CursorIcon>) {
        self.0.tell(ToBrowser::Cursor(icon.map(|i| i.name().to_string())));
    }
    fn set_ime_enabled(&self, on: bool) {
        self.0.tell(ToBrowser::Ime(on));
    }
    fn set_ime_cursor_area(&self, x: f32, y: f32, w: f32, h: f32) {
        self.0.tell(ToBrowser::ImeAt(x, y, w, h));
    }
    /// The browser pastes when you press the keys for it, so a page never has to ask
    fn request_clipboard_text(&self) -> Result<(), ClipboardError> {
        Ok(())
    }
    fn set_clipboard_text(&self, text: String) -> Result<(), ClipboardError> {
        self.0.tell(ToBrowser::Copy(text));
        Ok(())
    }
}
