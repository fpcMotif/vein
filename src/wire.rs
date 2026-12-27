//! What the browser and a page's process say to each other, over a pair of sockets.
//! The browser holds the network, the disk and the window. The page's process has none of these.
use bytes::Bytes;
use keyboard_types::{Code, Key, Location, Modifiers};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;

/// From the browser to the page. A message can have bytes with it, such as the body of an answer.
#[derive(Serialize, Deserialize, Debug)]
pub enum ToPage {
    View(View),
    /// The page itself, with its address and content type. The bytes are the HTML
    Open { url: String, kind: String, id: u64, opener: u64, name: String },
    /// An answer to `Fetch`
    Reply { id: u32, status: i32, url: String, headers: String },
    /// An answer to `Asset`. When it failed, the bytes are the reason
    Asset { id: u32, url: String, ok: bool },
    /// Answers `ToBrowser::Items` and `ToBrowser::Cookies`, which wait for it
    Items(Vec<(String, String)>),
    Cookies(String),
    /// Another page of this site changed the saved storage. No key means everything was removed
    Stored { key: Option<String>, new: Option<String>, url: String },
    Socket(u32, Socket),
    Input(Input),
    /// The last picture is on the screen, so the next one can be drawn
    Shown,
    /// Back or forward by this many steps, inside this page
    Travel(i32),
    /// JavaScript that somebody typed into the console
    Run(String),
    /// The page is in front, or not
    Front(bool),
    /// Scroll down to here once the page is long enough
    Place(f64),
    /// A message on a `BroadcastChannel` of another page of this site, with its text as the bytes
    Shout(String),
    WinPost { from: u64, origin: String, ports: Vec<u64>, text: Vec<u16>, parts: Vec<Vec<u8>> },
    WinClosed(u64),
    PortBridge { id: u64, ports: Vec<u64>, text: Vec<u16>, parts: Vec<Vec<u8>> },
}

#[derive(Serialize, Deserialize, Debug)]
pub enum ToBrowser {
    /// A request from a script. With `cors`, other sites have to allow the page to read the answer
    Fetch { id: u32, url: String, method: String, headers: String, body: bool, cors: bool, cred: u8 },
    /// A style sheet, image or font
    Asset { id: u32, url: String },
    Items(Area),
    /// Saves a value, removes it, or with no key removes everything
    Store(Area, Option<String>, Option<String>),
    Cookies,
    SetCookie(String),
    SocketOpen { id: u32, url: String, protocols: Vec<String> },
    /// Text, or else binary
    SocketSend(u32, bool),
    SocketClose(u32, Option<u16>, String),
    /// Go to an address, with the form data to send
    Go(String, Option<String>, How),
    /// The page changed its own address, as a new step in the history or in place of the last
    Moved(String, bool),
    /// `history.back()` and `history.forward()`
    Travel(i32),
    /// How far down the page is scrolled, told when it goes to the background
    Place(f64),
    Title(String),
    /// A picture is ready in this half of the shared memory
    Drawn { half: u8, y: u32, width: u32, height: u32, total_h: u32, done: bool },
    Cursor(Option<String>),
    Ime(bool),
    ImeAt(f32, f32, f32, f32),
    Copy(String),
    Close,
    /// A line for the console: 0 is a message, 1 a warning, 2 an error, 3 the answer to `Run`
    Log(u8, String),
    /// A message for the other pages of this site, on the channel with this name
    Shout(String),
    /// Sound for two ears from the player with this number, and how many samples there are in a second. The bytes are the samples
    Sound(u32, u32),
    SoundPause(u32, bool),
    /// Throw away what was not played yet
    SoundClear(u32),
    SoundRate(u32, f32),
    SoundVolume(u32, f32),
    SoundClose(u32),
    WinPost { to: u64, target: String, ports: Vec<u64>, text: Vec<u16>, parts: Vec<Vec<u8>> },
    WinClose(u64),
    PortBridge { id: u64, ports: Vec<u64>, text: Vec<u16>, parts: Vec<Vec<u8>> },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum How {
    /// A new step in the history
    Step,
    NewTab,
    Popup(u64, String),
    /// In place of this page
    Replace,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Area {
    Local,
    Session,
}

#[derive(Serialize, Deserialize, Debug)]
pub enum Socket {
    Open(String),
    /// The bytes are text, or else binary
    Message(bool),
    Closed(u16, String, bool),
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub dark: bool,
}

#[derive(Serialize, Deserialize, Debug)]
pub enum Input {
    Pointer { what: Pointer, x: f32, y: f32, button: u8, buttons: u8, mods: Modifiers },
    Wheel { x: f32, y: f32, dx: f64, dy: f64, lines: bool, buttons: u8, mods: Modifiers },
    Key { down: bool, key: Key, code: Code, mods: Modifiers, place: Location, again: bool, composing: bool, text: Option<String> },
    Compose(String, Option<(usize, usize)>),
    Commit(String),
    Paste(String),
    /// An editing command of macOS, such as "moveWordLeft:"
    Command(String),
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub enum Pointer {
    Move,
    Down,
    Up,
    Cancel,
    Leave,
}

/// No message is longer than this. A page that says otherwise is broken, or means harm.
const MOST: usize = 1 << 30;

pub struct Pipe(Mutex<UnixStream>);
impl Pipe {
    pub fn new(s: UnixStream) -> Self {
        Pipe(Mutex::new(s))
    }
    pub fn send(&self, m: &impl Serialize, body: &[u8]) -> Result<()> {
        let head = postcard::to_stdvec(m).map_err(Error::other)?;
        let mut all = Vec::with_capacity(8 + head.len() + if body.len() < 65536 { body.len() } else { 0 });
        all.extend((head.len() as u32).to_le_bytes());
        all.extend((body.len() as u32).to_le_bytes());
        all.extend(head);
        let mut s = self.0.lock().unwrap();
        if body.len() < 65536 {
            all.extend(body);
            return s.write_all(&all);
        }
        s.write_all(&all)?;
        s.write_all(body)
    }
}
pub fn receive<T: DeserializeOwned>(s: &mut impl Read) -> Result<(T, Bytes)> {
    let mut n = [0; 8];
    s.read_exact(&mut n)?;
    let size = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
    let (head, body) = (size(&n[..4]), size(&n[4..]));
    if head > MOST || body > MOST {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut h = vec![0; head];
    s.read_exact(&mut h)?;
    let mut b = vec![0; body];
    s.read_exact(&mut b)?;
    Ok((postcard::from_bytes(&h).map_err(|_| Error::from(ErrorKind::InvalidData))?, b.into()))
}

/// Memory that the browser and one page share. It holds two pictures: the one on the screen and the next one.
pub struct Shared {
    at: *mut u8,
    pub fd: std::os::fd::OwnedFd,
}
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}
/// Room for one picture of 6144 by 3456 pixels. Memory that is never written takes no space
pub const HALF: usize = 6144 * 3456 * 4;
pub const BAND_H: u32 = 384;
pub const BAND_BYTES: usize = 6144 * BAND_H as usize * 4;
impl Shared {
    pub fn new() -> Result<Self> {
        use std::os::fd::FromRawFd;
        unsafe {
            #[cfg(target_os = "linux")]
            let fd = libc::memfd_create(c"vein".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING);
            #[cfg(not(target_os = "linux"))]
            let fd = {
                use std::sync::atomic::{AtomicU32, Ordering};
                static N: AtomicU32 = AtomicU32::new(0);
                let name = std::ffi::CString::new(format!("/vein-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))).unwrap();
                let fd = libc::shm_open(name.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600);
                libc::shm_unlink(name.as_ptr());
                fd
            };
            if fd < 0 || libc::ftruncate(fd, BAND_BYTES as libc::off_t) < 0 {
                return Err(Error::last_os_error());
            }
            // A page must not make this smaller while the browser reads it
            #[cfg(target_os = "linux")]
            libc::fcntl(fd, libc::F_ADD_SEALS, libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL);
            Self::open(std::os::fd::OwnedFd::from_raw_fd(fd))
        }
    }
    pub fn open(fd: std::os::fd::OwnedFd) -> Result<Self> {
        use std::os::fd::AsRawFd;
        let at = unsafe { libc::mmap(std::ptr::null_mut(), BAND_BYTES, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0) };
        if at == libc::MAP_FAILED { Err(Error::last_os_error()) } else { Ok(Shared { at: at as *mut u8, fd }) }
    }
    /// The first `n` bytes of a half.
    #[allow(clippy::mut_from_ref)]
    pub fn half(&self, half: u8, n: usize) -> &mut [u8] {
        assert!(half == 0 && n <= BAND_BYTES);
        unsafe { std::slice::from_raw_parts_mut(self.at, n) }
    }
    pub fn discard(&self, half: u8) {
        assert!(half == 0);
        #[cfg(target_os = "macos")]
        let advice = libc::MADV_FREE;
        #[cfg(not(target_os = "macos"))]
        let advice = libc::MADV_DONTNEED;
        unsafe {
            libc::madvise(self.at as *mut libc::c_void, BAND_BYTES, advice);
        }
    }
    pub fn discard_all(&self) {
        self.discard(0);
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.at as *mut _, BAND_BYTES) };
    }
}
