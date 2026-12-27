//! The trusted side: loads what pages ask for, keeps cookies and saved storage, and starts a locked-down process for each page.
//! Whatever a page's process says is checked here, because a page that broke out of JavaScript could say anything.
use crate::speaker::Speaker;
use crate::wire::{Area, BAND_BYTES, HALF, Pipe, Shared, Socket, ToBrowser, ToPage, View, receive};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ORIGIN};
use reqwest::{Client, Method, Url};
use std::collections::{BTreeMap, HashMap};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::task::Waker;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};

pub const AGENT: &str = concat!("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15 Vein/", env!("CARGO_PKG_VERSION"));

/// Status, final address, headers and body
pub type Loaded = (u16, String, HeaderMap, Bytes);
type Items = BTreeMap<String, String>;

pub struct Broker {
    rt: Lazy<tokio::runtime::Runtime>,
    /// With cookies, without any, and for WebSockets, which need HTTP/1.1
    own: Lazy<Client>,
    other: Lazy<Client>,
    socket: Lazy<Client>,
    socket_other: Lazy<Client>,
    jar: Arc<Jar>,
    /// Saved storage of each site, and where it is kept
    saved: Mutex<HashMap<String, Items>>,
    home: Option<PathBuf>,
    unsaved: AtomicBool,
    pages: Mutex<Vec<Weak<Page>>>,
    speaker: Speaker,
    /// Only pages in a window are heard
    pub loud: AtomicBool,
}
/// What the broker knows about one page
struct Page {
    pipe: Pipe,
    url: Mutex<Url>,
    session: Session,
    sockets: Mutex<HashMap<u32, UnboundedSender<Message>>>,
}
/// Storage that lives as long as the tab does, by site
pub type Session = Arc<Mutex<HashMap<String, Items>>>;

struct Jar(Mutex<cookie_store::CookieStore>, Weak<Broker>);
impl reqwest::cookie::CookieStore for Jar {
    fn set_cookies(&self, h: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        let all = h.filter_map(|v| cookie_store::RawCookie::parse(v.to_str().ok()?.to_string()).ok()).filter(|c| allowed_domain(c.domain(), url));
        self.0.lock().unwrap().store_response_cookies(all, url);
        if let Some(b) = self.1.upgrade() { b.save_soon(); }
    }
    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        let s = self.text(url, true);
        if s.is_empty() { None } else { HeaderValue::from_str(&s).ok() }
    }
}
impl Jar {
    fn text(&self, url: &Url, hidden: bool) -> String {
        let jar = self.0.lock().unwrap();
        let mut all: Vec<_> = jar.matches(url).into_iter().filter(|c| hidden || c.http_only() != Some(true)).collect();
        // Longer paths first, as every browser does
        all.sort_by_key(|c| std::cmp::Reverse(c.path.as_ref().len()));
        all.iter().map(|c| format!("{}={}", c.name(), c.value())).collect::<Vec<_>>().join("; ")
    }
}
/// A site must not set cookies for a whole ending such as co.uk or github.io.
fn allowed_domain(d: Option<&str>, url: &Url) -> bool {
    let Some(d) = d.map(|d| d.trim_start_matches('.').to_ascii_lowercase()) else { return true };
    url.host_str() == Some(&d) || psl::domain_str(&d).is_some()
}
/// Whether two addresses belong to the same owner, such as example.com and www.example.com.
fn same_site(a: &Url, b: &Url) -> bool {
    match (a.host_str(), b.host_str()) {
        (Some(x), Some(y)) => x == y || matches!((a.domain().and_then(psl::domain_str), b.domain().and_then(psl::domain_str)), (Some(x), Some(y)) if x == y),
        _ => false,
    }
}

/// Where Vein keeps cookies and saved storage.
pub fn home() -> Option<PathBuf> {
    let dir = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    Some(if cfg!(target_os = "macos") { dir("HOME")?.join("Library/Application Support/Vein") } else { dir("XDG_DATA_HOME").or_else(|| Some(dir("HOME")?.join(".local/share")))?.join("vein") })
}
/// Writes a file so that a crash leaves either the old one or the new one.
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let new = path.with_extension(format!("new.{}", std::process::id()));
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(new, path)
}

async fn load(c: &Client, method: Method, url: Url, headers: HeaderMap, body: Option<Bytes>) -> Result<Loaded, String> {
    match url.scheme() {
        "http" | "https" => {
            let mut r = c.request(method, url).headers(headers);
            if let Some(b) = body {
                r = r.body(b);
            }
            let r = r.send().await.map_err(plain)?;
            let (status, url, headers) = (r.status().as_u16(), r.url().to_string(), r.headers().clone());
            Ok((status, url, headers, r.bytes().await.map_err(plain)?))
        }
        "file" => {
            let path = url.to_file_path().map_err(|_| "not a file path".to_string())?;
            Ok((200, url.to_string(), HeaderMap::new(), tokio::fs::read(path).await.map_err(|e| e.to_string())?.into()))
        }
        "data" => {
            let (mime, data) = data_url::DataUrl::process(url.as_str()).map_err(|e| format!("{e:?}")).and_then(|d| d.decode_to_vec().map(|(b, _)| (d.mime_type().to_string(), b)).map_err(|e| format!("{e:?}")))?;
            let mut h = HeaderMap::new();
            if let Ok(v) = HeaderValue::from_str(&mime) {
                h.insert("content-type", v);
            }
            Ok((200, url.to_string(), h, data.into()))
        }
        "about" => Ok((200, url.to_string(), HeaderMap::new(), Bytes::new())),
        s => Err(format!("{s}: addresses cannot be loaded")),
    }
}
/// The error with what caused it, which is the part that helps
fn plain(e: reqwest::Error) -> String {
    let (mut s, mut e): (String, &dyn std::error::Error) = (e.to_string(), &e);
    while let Some(c) = e.source() {
        s = format!("{s}: {c}");
        e = c;
    }
    s
}

/// A page from the web must not read files, whoever asks.
fn allowed(page: &Url, to: &Url) -> bool {
    match to.scheme() {
        "file" => page.scheme() == "file",
        s => matches!(s, "http" | "https" | "data" | "about"),
    }
}

impl Broker {
    /// With `home`, cookies and storage are kept there. Without it they are gone when the browser ends.
    pub fn new(home: Option<PathBuf>) -> Arc<Self> {
        let mut cookies = cookie_store::CookieStore::default();
        if let Some(h) = &home {
            use std::os::unix::fs::DirBuilderExt;
            let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(h.join("storage"));
            if let Ok(f) = std::fs::File::open(h.join("cookies.json")) && let Ok(s) = cookie_store::serde::json::load(std::io::BufReader::new(f)) {
                cookies = s;
            }
        }
        Arc::new_cyclic(|me| {
        let jar = Arc::new(Jar(Mutex::new(cookies), me.clone()));
        let client = |cookies: bool, old: bool| -> Lazy<Client> {
            let jar = cookies.then(|| jar.clone());
            LazyLock::new(Box::new(move || {
                let mut b = Client::builder()
                    .user_agent(AGENT)
                    .connect_timeout(Duration::from_secs(10))
                    .pool_max_idle_per_host(2)
                    .pool_idle_timeout(Duration::from_secs(15));
                b = if old { b.http1_only() } else { b.timeout(Duration::from_secs(60)) };
                if let Some(j) = jar {
                    b = b.cookie_provider(j);
                }
                b.build().expect("HTTP client")
            }))
        };
        let (own, other, socket, socket_other) = (client(true, false), client(false, false), client(true, true), client(false, true));
        let rt: Lazy<_> = LazyLock::new(Box::new(|| tokio::runtime::Builder::new_multi_thread().worker_threads(1).max_blocking_threads(4).enable_all().build().expect("network threads")));
        Broker { rt, own, other, socket, socket_other, jar, saved: Default::default(), home, unsaved: Default::default(), pages: Default::default(), speaker: Speaker::default(), loud: Default::default() }
        })
    }

    /// Loads a page. `from` is the page that asked for it, if one did.
    pub async fn page(&self, to: Url, form: Option<String>, from: Option<&Url>) -> Result<Loaded, String> {
        if from.is_some_and(|f| !allowed(f, &to)) {
            return Err("a page from the web may not open this address".into());
        }
        let mut h = HeaderMap::new();
        h.insert("accept", HeaderValue::from_static("text/html,application/xhtml+xml,*/*;q=0.8"));
        h.insert("accept-language", HeaderValue::from_static("en-US,en;q=0.9"));
        if form.is_some() {
            h.insert("content-type", HeaderValue::from_static("application/x-www-form-urlencoded"));
            if let Some(o) = from.and_then(|f| HeaderValue::from_str(&f.origin().ascii_serialization()).ok()) {
                h.insert(ORIGIN, o);
            }
        }
        // A form that another site sends goes without cookies, so that it cannot act in your name
        let c = if form.is_some() && from.is_some_and(|f| !same_site(f, &to)) { &*self.other } else { &*self.own };
        load(c, if form.is_some() { Method::POST } else { Method::GET }, to, h, form.map(Into::into)).await
    }
    /// Loads in the background and gives the result to `done`.
    pub fn page_then(self: &Arc<Self>, to: Url, form: Option<String>, from: Option<Url>, done: impl FnOnce(Result<Loaded, String>) + Send + 'static) {
        let me = self.clone();
        self.rt.spawn(async move { done(me.page(to, form, from.as_ref()).await) });
    }

    /// Where the storage of a page is kept, or nothing when the page has no site of its own.
    fn site(url: &Url) -> Option<String> {
        match url.scheme() {
            "file" => Some("file".into()),
            "http" | "https" => Some(format!("{}_{}_{}", url.scheme(), url.host_str()?.replace(':', "-"), url.port_or_known_default()?)),
            _ => None,
        }
    }
    fn items<R>(&self, p: &Page, area: Area, f: impl FnOnce(&mut Items) -> R) -> Option<R> {
        let site = Self::site(&p.url.lock().unwrap())?;
        match area {
            Area::Session => Some(f(p.session.lock().unwrap().entry(site).or_default())),
            Area::Local => {
                let mut saved = self.saved.lock().unwrap();
                let items = saved.entry(site).or_insert_with_key(|site| {
                    let f = self.home.as_ref().and_then(|h| std::fs::read(h.join("storage").join(format!("{site}.json"))).ok());
                    f.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
                });
                Some(f(items))
            }
        }
    }
    fn store(self: &Arc<Self>, from: &Page, area: Area, key: Option<String>, new: Option<String>) {
        let done = self.items(from, area, |items| {
            match (&key, &new) {
                (Some(k), Some(v)) => {
                    let all: usize = items.iter().map(|(k, v)| k.len() + v.len()).sum();
                    // The page has its own limit. This one is for a page that ignores it
                    if all + k.len() + v.len() > 32 << 20 {
                        return false;
                    }
                    items.insert(k.clone(), v.clone());
                }
                (Some(k), None) => { items.remove(k); }
                (None, _) => items.clear(),
            }
            true
        });
        if done != Some(true) || area == Area::Session {
            return;
        }
        let url = from.url.lock().unwrap().clone();
        for p in self.pages.lock().unwrap().iter().filter_map(Weak::upgrade) {
            if !std::ptr::eq(&*p, from) && Self::site(&p.url.lock().unwrap()) == Self::site(&url) {
                let _ = p.pipe.send(&ToPage::Stored { key: key.clone(), new: new.clone(), url: url.to_string() }, &[]);
            }
        }
        self.save_soon();
    }
    fn save_soon(self: &Arc<Self>) {
        if self.home.is_none() || self.unsaved.swap(true, Ordering::AcqRel) {
            return;
        }
        let me = self.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            me.save();
        });
    }
    /// Writes cookies and storage to the disk, if something changed.
    pub fn save(&self) {
        let Some(home) = &self.home else { return };
        if !self.unsaved.swap(false, Ordering::AcqRel) {
            return;
        }
        let say = |what: &str, e: &dyn std::fmt::Display| eprintln!("vein: could not save {what}: {e}");
        let mut out = vec![];
        match cookie_store::serde::json::save(&self.jar.0.lock().unwrap(), &mut out) {
            Ok(_) => if let Err(e) = write(&home.join("cookies.json"), &out) { say("cookies", &e) },
            Err(e) => say("cookies", &e),
        }
        for (site, items) in self.saved.lock().unwrap().iter() {
            let file = home.join("storage").join(format!("{site}.json"));
            let r = if items.is_empty() { std::fs::remove_file(&file).or(Ok(())) } else { serde_json::to_vec(items).map_err(Into::into).and_then(|b| write(&file, &b)) };
            if let Err(e) = r { say("storage", &e) }
        }
    }

    /// Answers what a page's process asks for. What is left concerns the window.
    fn hear(self: &Arc<Self>, p: &Arc<Page>, m: ToBrowser, body: Bytes) -> Option<ToBrowser> {
        match m {
            ToBrowser::Shout(name) => {
                let url = p.url.lock().unwrap().clone();
                for q in self.pages.lock().unwrap().iter().filter_map(Weak::upgrade) {
                    if !Arc::ptr_eq(&q, p) && Self::site(&q.url.lock().unwrap()) == Self::site(&url) {
                        let _ = q.pipe.send(&ToPage::Shout(name.clone()), &body);
                    }
                }
            }
            ToBrowser::Fetch { id, url, method, headers, body: has, cors, cred } => self.fetch(p, id, url, method, headers, has.then_some(body), cors, cred),
            ToBrowser::Asset { id, url } => {
                let (me, p) = (self.clone(), p.clone());
                self.rt.spawn(async move {
                    let page = p.url.lock().unwrap().clone();
                    let r = match Url::parse(&url) {
                        Ok(to) if allowed(&page, &to) => load(me.client(&page, &to), Method::GET, to, HeaderMap::new(), None).await,
                        _ => Err("not allowed".into()),
                    };
                    let (url, ok, body) = match r {
                        Ok((st, url, _, b)) if st < 400 => (url, true, b),
                        Ok((st, url, ..)) => (url, false, format!("status {st}").into()),
                        Err(e) => (url, false, e.into()),
                    };
                    let _ = p.pipe.send(&ToPage::Asset { id, url, ok }, &body);
                    let large = body.len() > 131_072;
                    drop(body);
                    if large {
                        crate::collect_memory(true);
                    }
                });
            }
            ToBrowser::Items(area) => {
                let all = self.items(p, area, |i| i.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
                let _ = p.pipe.send(&ToPage::Items(all.unwrap_or_default()), &[]);
            }
            ToBrowser::Store(area, key, new) => self.store(p, area, key, new),
            ToBrowser::Cookies => {
                let _ = p.pipe.send(&ToPage::Cookies(self.jar.text(&p.url.lock().unwrap(), false)), &[]);
            }
            ToBrowser::SetCookie(c) => {
                let url = p.url.lock().unwrap().clone();
                if let Ok(c) = cookie_store::RawCookie::parse(c) && c.http_only() != Some(true) && allowed_domain(c.domain(), &url) {
                    let _ = self.jar.0.lock().unwrap().insert_raw(&c, &url);
                    self.save_soon();
                }
            }
            ToBrowser::SocketOpen { id, url, protocols } => self.socket(p, id, url, protocols),
            ToBrowser::SocketSend(id, text) => {
                let m = if text { Message::text(String::from_utf8_lossy(&body).into_owned()) } else { Message::binary(body) };
                if let Some(s) = p.sockets.lock().unwrap().get(&id) { let _ = s.send(m); }
            }
            ToBrowser::SocketClose(id, code, why) => {
                let frame = code.map(|c| CloseFrame { code: c.into(), reason: why.into() });
                if let Some(s) = p.sockets.lock().unwrap().get(&id) { let _ = s.send(Message::Close(frame)); }
            }
            ToBrowser::Moved(to, new) => {
                let mut at = p.url.lock().unwrap();
                // A page may only give itself another address on its own site
                let u = Url::parse(&to).ok()?;
                let same = if at.has_host() { u.origin() == at.origin() } else { u.scheme() == at.scheme() && u.path() == at.path() };
                if !same { return None; }
                *at = u;
                return Some(ToBrowser::Moved(to, new));
            }
            ToBrowser::Sound(..) if !self.loud.load(Ordering::Acquire) => {}
            ToBrowser::Sound(id, rate) => self.speaker.play((Arc::as_ptr(p) as usize, id), rate, &body),
            ToBrowser::SoundPause(id, on) => self.speaker.pause((Arc::as_ptr(p) as usize, id), on),
            ToBrowser::SoundClear(id) => self.speaker.clear((Arc::as_ptr(p) as usize, id)),
            ToBrowser::SoundRate(id, v) => self.speaker.speed((Arc::as_ptr(p) as usize, id), v),
            ToBrowser::SoundVolume(id, v) => self.speaker.volume((Arc::as_ptr(p) as usize, id), v),
            ToBrowser::SoundClose(id) => self.speaker.close((Arc::as_ptr(p) as usize, id)),
            m => return Some(m),
        }
        None
    }
    /// Other sites never get cookies, so nobody can follow you from site to site with them.
    fn client(&self, page: &Url, to: &Url) -> &Client {
        if same_site(page, to) { &self.own } else { &self.other }
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch(self: &Arc<Self>, p: &Arc<Page>, id: u32, url: String, method: String, headers: String, body: Option<Bytes>, cors: bool, cred: u8) {
        let (me, p) = (self.clone(), p.clone());
        self.rt.spawn(async move {
            let page = p.url.lock().unwrap().clone();
            let large = match me.answer(&page, &url, &method, &headers, body, cors, cred).await {
                Ok((st, url, h, body)) => {
                    let headers = h.iter().filter(|(k, _)| !k.as_str().starts_with("set-cookie")).map(|(k, v)| format!("{k}: {}\n", String::from_utf8_lossy(v.as_bytes()))).collect();
                    let _ = p.pipe.send(&ToPage::Reply { id, status: st as i32, url, headers }, &body);
                    let large = body.len() > 131_072;
                    drop(body);
                    large
                }
                Err(e) => {
                    let _ = p.pipe.send(&ToPage::Reply { id, status: -1, url, headers: String::new() }, e.as_bytes());
                    false
                }
            };
            if large {
                crate::collect_memory(true);
            }
        });
    }
    #[allow(clippy::too_many_arguments)]
    async fn answer(&self, page: &Url, url: &str, method: &str, headers: &str, body: Option<Bytes>, cors: bool, cred: u8) -> Result<Loaded, String> {
        let (to, method) = (Url::parse(url).map_err(|e| e.to_string())?, Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?);
        if !allowed(page, &to) {
            return Err("not allowed".into());
        }
        let mut h = HeaderMap::new();
        let mut plain = matches!(method, Method::GET | Method::HEAD | Method::POST);
        for (k, v) in headers.lines().filter_map(|l| l.split_once(": ")) {
            let k = k.to_ascii_lowercase();
            // Names a page may not set itself
            if matches!(k.as_str(), "host" | "origin" | "cookie" | "referer" | "content-length" | "connection" | "user-agent") || k.starts_with("sec-") || k.starts_with("proxy-") {
                continue;
            }
            let form = |v: &str| ["text/plain", "multipart/form-data", "application/x-www-form-urlencoded"].iter().any(|t| v.starts_with(t));
            plain &= matches!(k.as_str(), "accept" | "accept-language" | "content-language" | "range") || k == "content-type" && form(v);
            if let (Ok(k), Ok(v)) = (HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(v)) {
                h.append(k, v);
            }
        }
        let web = matches!(to.scheme(), "http" | "https");
        let foreign = page.origin() != to.origin() && web;
        let origin = page.origin().ascii_serialization();
        let c = match cred {
            0 => &*self.other,
            1 if foreign => &*self.other,
            _ => self.client(page, &to),
        };
        let reads = |h: &HeaderMap| h.get("access-control-allow-origin").and_then(|v| v.to_str().ok()).is_some_and(|v| v == "*" || v == origin);
        if web && (foreign && cors || !matches!(method, Method::GET | Method::HEAD)) {
            h.insert(ORIGIN, HeaderValue::from_str(&origin).map_err(|e| e.to_string())?);
        }
        if foreign && cors && !plain {
            let mut ask = HeaderMap::new();
            ask.insert(ORIGIN, h[ORIGIN].clone());
            ask.insert("access-control-request-method", HeaderValue::from_str(method.as_str()).map_err(|e| e.to_string())?);
            let names: Vec<&str> = h.keys().filter(|k| *k != ORIGIN).map(|k| k.as_str()).collect();
            ask.insert("access-control-request-headers", HeaderValue::from_str(&names.join(",")).map_err(|e| e.to_string())?);
            let (st, _, got, _) = load(c, Method::OPTIONS, to.clone(), ask, None).await?;
            let list = |k: &str| got.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
            let (m, n) = (list("access-control-allow-methods"), list("access-control-allow-headers"));
            let has = |l: &str, x: &str| l.split(',').any(|y| y.trim() == "*" || y.trim() == x);
            let methods = matches!(method, Method::GET | Method::HEAD | Method::POST) || has(&m, &method.as_str().to_ascii_lowercase());
            if !(200..300).contains(&st) || !reads(&got) || !methods || !names.iter().all(|x| has(&n, x)) {
                return Err("the other site did not allow this request".into());
            }
        }
        let r = load(c, method, to, h, body).await?;
        // A redirect can end at another site too
        let far = Url::parse(&r.1).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.origin() != page.origin());
        if cors && far && !reads(&r.2) { Err("the other site did not allow reading the answer".into()) } else { Ok(r) }
    }

    fn socket(self: &Arc<Self>, p: &Arc<Page>, id: u32, url: String, protocols: Vec<String>) {
        let (tx, mut out) = unbounded_channel();
        p.sockets.lock().unwrap().insert(id, tx);
        let (me, p) = (self.clone(), p.clone());
        self.rt.spawn(async move {
            let say = |s: Socket, b: &[u8]| { let _ = p.pipe.send(&ToPage::Socket(id, s), b); };
            let gone = |clean, code, why: String| { p.sockets.lock().unwrap().remove(&id); say(Socket::Closed(code, why, clean), &[]); };
            let page = p.url.lock().unwrap().clone();
            let (stream, protocol) = match me.shake(&page, &url, &protocols).await {
                Ok(s) => s,
                Err(e) => return gone(false, 1006, e),
            };
            let config = WebSocketConfig::default().max_message_size(Some(256 << 20)).max_frame_size(Some(256 << 20));
            let (mut write, mut read) = tokio_tungstenite::WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await.split();
            say(Socket::Open(protocol), &[]);
            let mut asked = None;
            loop {
                tokio::select! {
                    m = out.recv(), if asked.is_none() => match m {
                        Some(m) => {
                            if let Message::Close(f) = &m { asked = Some(f.as_ref().map_or(1005, |f| f.code.into())); }
                            if write.send(m).await.is_err() { return gone(false, 1006, String::new()); }
                        }
                        // The page is gone
                        None => { let _ = write.send(Message::Close(None)).await; return; }
                    },
                    m = read.next() => match m {
                        Some(Ok(Message::Text(t))) => say(Socket::Message(true), t.as_bytes()),
                        Some(Ok(Message::Binary(b))) => say(Socket::Message(false), &b),
                        Some(Ok(Message::Close(f))) => {
                            let _ = write.flush().await;
                            let (code, why) = f.map_or((1005, String::new()), |f| (f.code.into(), f.reason.to_string()));
                            return gone(true, code, why);
                        }
                        Some(Ok(_)) => { let _ = write.flush().await; }
                        Some(Err(_)) | None => return gone(false, 1006, String::new()),
                    },
                }
            }
        });
    }
    async fn shake(&self, page: &Url, url: &str, protocols: &[String]) -> Result<(reqwest::Upgraded, String), String> {
        let mut to = Url::parse(url).map_err(|e| e.to_string())?;
        let web = match to.scheme() { "ws" | "http" => "http", "wss" | "https" => "https", _ => return Err("not a WebSocket address".into()) };
        to.set_scheme(web).map_err(|_| "not a WebSocket address")?;
        let key = tokio_tungstenite::tungstenite::handshake::client::generate_key();
        let c = if same_site(page, &to) { &self.socket } else { &self.socket_other };
        let mut r = c.get(to).header("connection", "Upgrade").header("upgrade", "websocket").header("sec-websocket-version", "13").header("sec-websocket-key", &key).header(ORIGIN, page.origin().ascii_serialization());
        if !protocols.is_empty() {
            r = r.header("sec-websocket-protocol", protocols.join(", "));
        }
        let r = r.send().await.map_err(plain)?;
        let head = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let (accept, protocol) = (head("sec-websocket-accept"), head("sec-websocket-protocol"));
        if r.status().as_u16() != 101 || accept != tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes()) {
            return Err(format!("the server answered {} instead of opening the connection", r.status()));
        }
        if !protocol.is_empty() && !protocols.contains(&protocol) {
            return Err("the server chose a protocol nobody asked for".into());
        }
        Ok((r.upgrade().await.map_err(plain)?, protocol))
    }
}
type Lazy<T> = LazyLock<T, Box<dyn FnOnce() -> T + Send>>;

/// What a page's process says that concerns the window
pub enum Said {
    Page(ToBrowser),
    /// The process ended
    Gone,
}

/// The locked-down process of one page
pub struct Child {
    pub said: Receiver<Said>,
    pub shared: Option<Arc<Shared>>,
    page: Arc<Page>,
    process: std::process::Child,
}
impl Child {
    /// Starts a process. It can warm up before it is given a page.
    pub fn start(broker: &Arc<Broker>, args: &[String], file: Option<std::fs::File>, session: Session, waker: Arc<Mutex<Option<Waker>>>, with_shared: bool) -> std::io::Result<Child> {
        use std::os::unix::process::CommandExt;
        let (ours, theirs) = UnixStream::pair()?;
        let shared = with_shared.then(Shared::new).transpose()?.map(Arc::new);
        let fds = [theirs.as_raw_fd(), shared.as_ref().map_or(-1, |s| s.fd.as_raw_fd()), file.as_ref().map_or(-1, |f| f.as_raw_fd())];
        let exe = if cfg!(target_os = "linux") { "/proc/self/exe".into() } else { std::env::current_exe()? };
        let mut c = std::process::Command::new(exe);
        c.arg("--page").args(args).stdin(std::process::Stdio::null());
        // Nothing secret from the environment goes along
        c.env_clear().envs(std::env::vars_os().filter(|(k, _)| matches!(k.to_str(), Some("HOME" | "LANG" | "LC_ALL" | "TMPDIR" | "RUST_BACKTRACE" | "FONTCONFIG_FILE" | "FONTCONFIG_PATH" | "XDG_DATA_HOME" | "XDG_CONFIG_HOME" | "XDG_DATA_DIRS"))));
        unsafe {
            c.pre_exec(move || {
                // First out of the way of 3, 4 and 5, then into place. A copy stays open in the new program
                let mut up = [-1; 3];
                for (u, f) in up.iter_mut().zip(fds) {
                    if f >= 0 {
                        *u = libc::fcntl(f, libc::F_DUPFD_CLOEXEC, 10);
                        if *u < 0 { return Err(std::io::Error::last_os_error()); }
                    }
                }
                for (i, u) in up.iter().enumerate() {
                    if *u >= 0 {
                        if libc::dup2(*u, 3 + i as i32) < 0 { return Err(std::io::Error::last_os_error()); }
                    } else {
                        libc::close(3 + i as i32);
                    }
                }
                Ok(())
            });
        }
        let process = c.spawn()?;
        drop(theirs);
        let page = Arc::new(Page { pipe: Pipe::new(ours.try_clone()?), url: Mutex::new(Url::parse("about:blank").unwrap()), session, sockets: Default::default() });
        {
            let mut pages = broker.pages.lock().unwrap();
            pages.retain(|p| p.strong_count() > 0);
            pages.push(Arc::downgrade(&page));
        }
        let (tx, said): (Sender<Said>, _) = channel();
        let (b, p) = (broker.clone(), page.clone());
        std::thread::spawn(move || {
            let mut from = std::io::BufReader::with_capacity(1 << 16, ours);
            let tell = |m| { let _ = tx.send(m); if let Some(w) = &*waker.lock().unwrap() { w.wake_by_ref(); } };
            while let Ok((m, body)) = receive::<ToBrowser>(&mut from) {
                if let Some(m) = b.hear(&p, m, body) {
                    // A picture that would not fit the shared memory is a lie
                    if matches!(
                        m,
                        ToBrowser::Drawn { half, y, width, height, total_h, .. }
                        if half > 0
                            || (width as usize).checked_mul(height as usize).and_then(|n| n.checked_mul(4)).is_none_or(|n| n > BAND_BYTES)
                            || y.checked_add(height).is_none_or(|end| end > total_h)
                            || (width as usize).checked_mul(total_h as usize).and_then(|n| n.checked_mul(4)).is_none_or(|n| n > HALF)
                    ) { break; }
                    tell(Said::Page(m));
                }
            }
            p.sockets.lock().unwrap().clear();
            b.speaker.leave(Arc::as_ptr(&p) as usize);
            tell(Said::Gone);
        });
        Ok(Child { said, shared, page, process })
    }
    pub fn tell(&self, m: ToPage) {
        // It fails when the process has ended, and the reading side tells that
        let _ = self.page.pipe.send(&m, &[]);
    }
    pub fn shown_notifier(&self) -> Box<dyn FnOnce() + Send> {
        let page = Arc::clone(&self.page);
        Box::new(move || { let _ = page.pipe.send(&ToPage::Shown, &[]); })
    }
    pub fn view(&self, v: View) {
        self.tell(ToPage::View(v));
    }
    pub fn open(&self, l: Loaded, id: u64, opener: u64, name: String) {
        let kind = l.2.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
        if let Ok(u) = Url::parse(&l.1) {
            *self.page.url.lock().unwrap() = u;
        }
        let _ = self.page.pipe.send(&ToPage::Open { url: l.1, kind, id, opener, name }, &l.3);
    }
    pub fn url(&self) -> Url {
        self.page.url.lock().unwrap().clone()
    }
    /// Whether the page does something in the background that would be missed: it plays sound or has a WebSocket open
    pub fn busy(&self, b: &Broker) -> bool {
        !self.page.sockets.lock().unwrap().is_empty() || b.speaker.has(Arc::as_ptr(&self.page) as usize)
    }
    pub fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        self.process.wait()
    }
}
impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
/// The socket and the shared memory that a page's process was started with
pub fn inherited() -> (UnixStream, Option<Shared>, Option<std::fs::File>) {
    unsafe {
        let own = |fd: i32| { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC); OwnedFd::from_raw_fd(fd) };
        let shared = (libc::fcntl(4, libc::F_GETFD) >= 0).then(|| Shared::open(own(4)).expect("shared memory"));
        let file = (libc::fcntl(5, libc::F_GETFD) >= 0).then(|| own(5).into());
        (own(3).into(), shared, file)
    }
}
