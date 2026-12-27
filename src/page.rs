//! One page: the native tree with its styles and layout, and the JavaScript heap that owns the DOM.
use crate::crypt;
use crate::js::{Ctx, Js, Obj, Val};
use crate::broker::AGENT;
use crate::canvas::{self, Canvases};
use crate::media::{self, Player};
use crate::link::{Assets, Heard, Link, Shell};
use crate::worker::{self, Mail, Part};
use crate::wire::{Area, How, Socket, ToBrowser, ToPage, View};
use anyrender::{ImageRenderer as _, PaintScene as _};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::node::{Attribute, ImageData, RasterImageData, SpecialElementData};
use blitz_dom::{DEFAULT_CSS, UserAgentStylesheet, BaseDocument, DocGuard, DocGuardMut, EventDriver, EventHandler, NoopEventHandler, DocumentConfig, FontContext, NodeData, NodeId, QualName, ScrollBehavior};
use blitz_html::{HtmlDocument, HtmlProvider, SCRIPTS};
use blitz_traits::net::Bytes;
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::events::{DomEvent, DomEventData, EventState, UiEvent};
use blitz_traits::time::Timestamp;
use keyboard_types::{Key, Modifiers, NamedKey};
use markup5ever::{LocalName, Namespace, Prefix, ns};
use peniko::{Fill, color::palette::css::WHITE, kurbo::Rect};
use reqwest::Url;
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering, Ordering::Relaxed};
use std::sync::{Arc, LazyLock};
use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BandWait {
    Shown,
    Cancel,
    Timeout,
    Closed,
}

pub struct Page {
    pub doc: BaseDocument,
    pub js: Option<Script>,
    pub net: Arc<Link>,
    canvases: Canvases,
    /// The players, and the element each belongs to
    players: HashMap<u32, (Player, u32)>,
    pub url: Url,
    view: (u32, u32),
    inbox: Receiver<Heard>,
    /// Set when a worker has to end
    stop: Option<Arc<AtomicBool>>,
    /// What came while a script waited for an answer
    later: Vec<Heard>,
    /// Messages for the window side, which came while scripts were waiting for something else
    pub held: VecDeque<ToPage>,
    painter: Option<(VelloCpuImageRenderer, u32, u32)>,
    /// The page has blurs, which only one thread can draw
    filters: bool,
    /// A thread that starts JavaScript while the page is still on its way
    early: Option<Early>,
    /// Native node of each id the DOM uses
    ids: Vec<Option<NodeId>>,
    names: Vec<LocalName>,
    pub dirty: bool,
    seen: usize,
    quiet: bool,
    loaded: bool,
    win_id: u64,
    opener: u64,
    win_name: String,
    /// Where a script or a click wants to go, with the form data to send
    pub leave: Option<(String, Option<String>, How)>,
}
#[derive(Clone, Copy)]
pub struct Script {
    pub js: Js,
    hooks: Obj,
}

/// JavaScript with the DOM loaded, made before the page is there
struct Ready(Option<Script>);
// JavaScriptCore locks its heap, so it may move between threads that do not use it at the same time
unsafe impl Send for Ready {}
impl Ready {
    fn take(mut self) -> Script {
        self.0.take().unwrap()
    }
}
impl Drop for Ready {
    fn drop(&mut self) {
        if let Some(s) = self.0.take() {
            unsafe { s.js.release() }
        }
    }
}

pub struct Early(JoinHandle<Ready>);
impl Early {
    pub fn start() -> Self {
        Early(std::thread::Builder::new().stack_size(4 << 20).spawn(|| Ready(Some(prepare(None)))).expect("a thread"))
    }
}

static NOJS_SHEET: LazyLock<UserAgentStylesheet> = LazyLock::new(|| {
    UserAgentStylesheet::parse(&DEFAULT_CSS.replace("noscript { display: none !important; }", ""))
});

/// Nobody looks at this page, so nobody is bothered when it plays something
pub static ALONE: AtomicBool = AtomicBool::new(false);
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

pub fn elapsed() -> Duration {
    START.elapsed()
}

fn prepare(worker: Option<Arc<AtomicBool>>) -> Script {
    let js = Js::new();
    let n = js.object();
    for (k, f) in NATIVE {
        js.func(n, k, *f);
    }
    js.set(n, "agent", js.str(AGENT));
    js.set(n, "alone", js.bool(ALONE.load(Ordering::Acquire)));
    js.set(n, "work", js.bool(worker.is_some()));
    match worker { Some(stop) => js.stop_when(stop), None => js.limit(25.0) }
    js.set(js.global(), "__vein", n);
    js.eval(include_str!("dom.js"), "vein:dom").unwrap_or_else(|e| panic!("{} {}", js.to_string(e), js.to_string(js.get(e as Obj, "stack"))));
    let hooks = js.get(n, "hooks") as Obj;
    js.protect(hooks);
    js.on_rejection(js.get(hooks, "rejected"));
    Script { js, hooks }
}

thread_local!(static PAGE: Cell<*mut Page> = const { Cell::new(null_mut()) });
/// The page of the running script. Native functions keep it only while no script runs.
#[allow(clippy::mut_from_ref)]
fn page<'a>() -> &'a mut Page {
    unsafe { &mut *PAGE.get() }
}

fn html_name(l: LocalName) -> QualName {
    QualName::new(None, ns!(html), l)
}
fn attr_name(l: &LocalName) -> QualName {
    match l.strip_prefix("xlink:") {
        Some(r) => QualName::new(Some(Prefix::from("xlink")), ns!(xlink), LocalName::from(r)),
        None => QualName::new(None, ns!(), l.clone()),
    }
}

/// Writes a tree in the form `build` in dom.js reads.
struct Writer<'a> {
    doc: &'a BaseDocument,
    ints: Vec<i32>,
    text: Vec<u16>,
    names: Vec<String>,
    index: HashMap<String, i32>,
    ids: Option<&'a mut Vec<Option<NodeId>>>,
}
impl Writer<'_> {
    fn name(&mut self, prefix: Option<&str>, local: &str) -> i32 {
        let full = prefix.map(|p| format!("{p}:{local}"));
        let key = full.as_deref().unwrap_or(local);
        if let Some(i) = self.index.get(key) {
            return *i;
        }
        let i = self.names.len() as i32;
        self.names.push(key.into());
        self.index.insert(key.into(), i);
        i
    }
    fn str(&mut self, s: &str) {
        let n = self.text.len();
        self.text.extend(s.encode_utf16());
        self.ints.push((self.text.len() - n) as i32);
    }
    fn kids(&mut self, parent: NodeId) {
        let doc = self.doc;
        let kids = &doc.get_node(parent).unwrap().children;
        self.ints.push(kids.len() as i32);
        for id in kids.iter().copied() {
            if let Some(ids) = &mut self.ids {
                ids.push(Some(id));
            }
            match &doc.get_node(id).unwrap().data {
                NodeData::Element(e) | NodeData::AnonymousBlock(e) => {
                    self.ints.push(if e.name.ns == ns!(html) { 1 } else { 2 });
                    let n = self.name(None, &e.name.local);
                    self.ints.extend([n, e.attrs.len() as i32]);
                    for a in e.attrs.iter() {
                        let n = self.name(a.name.prefix.as_deref(), &a.name.local);
                        self.ints.push(n);
                        self.str(&a.value);
                    }
                    match e.template_contents {
                        Some(t) => {
                            self.ints.push(1);
                            let keep = self.ids.take();
                            self.kids(t);
                            self.ids = keep;
                        }
                        None => self.ints.push(0),
                    }
                    self.kids(id);
                }
                NodeData::Text(t) => {
                    self.ints.push(3);
                    self.str(&t.content);
                }
                NodeData::Comment { contents } => {
                    self.ints.push(8);
                    self.str(contents);
                }
                NodeData::Document(_) => unreachable!("a document is never a child"),
            }
        }
    }
    fn write(doc: &BaseDocument, from: NodeId, ids: Option<&mut Vec<Option<NodeId>>>, js: Js) -> Val {
        let mut w = Writer { doc, ints: vec![], text: vec![], names: vec![], index: HashMap::new(), ids };
        w.kids(from);
        js.array(&[js.ints(&w.ints), js.str16(&w.text), js.str(&w.names.join("\n"))])
    }
}

impl Page {
    #[allow(clippy::too_many_arguments)]
    pub fn build(url: &str, kind: &str, bytes: Bytes, win_id: u64, opener: u64, win_name: &str, net: Arc<Link>, inbox: Receiver<Heard>, early: Option<Early>, fonts: FontContext, view: View, quiet: bool) -> Result<Box<Page>, String> {
        LazyLock::force(&START);
        let url = Url::parse(url).map_err(|e| e.to_string())?;
        let body_len = bytes.len();
        let html = decode(&bytes, kind);
        drop(bytes);
        let html = if kind.starts_with("text/plain") || kind.contains("json") { format!("<pre>{}", html.replace('&', "&amp;").replace('<', "&lt;")) } else { html };
        // Without scripts, `<noscript>` is part of the page
        SCRIPTS.store(early.is_some(), Relaxed);
        let sheet = if early.is_some() { UserAgentStylesheet::default_sheet() } else { NOJS_SHEET.clone() };
        let config = DocumentConfig {
            ua_stylesheets: vec![sheet],
            viewport: Some(viewport(view)),
            base_url: Some(url.to_string()),
            net_provider: Some(Arc::new(Assets(net.clone()))),
            shell_provider: Some(Arc::new(Shell(net.clone()))),
            html_parser_provider: Some(Arc::new(HtmlProvider)),
            font_ctx: Some(fonts),
            ..Default::default()
        };
        let doc: BaseDocument = HtmlDocument::from_html(&html, config).into();
        let needs_js = early.is_some() && has_script(&html);
        let large = body_len > 65_536 || html.len() > 65_536;
        drop(html);
        if large {
            crate::collect_memory(true);
        }
        let mut p = Box::new(Page { doc, js: None, net, canvases: Canvases::default(), players: HashMap::new(), url, view: (0, 0), inbox, stop: None, later: vec![], held: VecDeque::new(), painter: None, filters: true, early, ids: vec![None], names: vec![], dirty: true, seen: 0, quiet, loaded: false, win_id, opener, win_name: win_name.into(), leave: None });
        PAGE.set(&mut *p);
        // A page without scripts never starts JavaScript
        if p.early.is_some() {
            if needs_js {
                p.start_scripts();
            } else if let Some(e) = p.early.take() {
                let _ = e.0.join();
                crate::release_memory();
            }
        }
        Ok(p)
    }

    /// The page of a worker has nothing to show. It is there for the fonts and colors that a canvas needs.
    pub fn worker(job: &worker::Job, net: Arc<Link>, inbox: Receiver<Heard>, stop: Arc<AtomicBool>, fonts: FontContext, quiet: bool) -> Result<Box<Page>, String> {
        let view = View { width: 0, height: 0, scale: 1.0, dark: false };
        let mut p = Page::build(&job.url, "text/html", Bytes::new(), 0, 0, "", net, inbox, None, fonts, view, quiet)?;
        p.stop = Some(stop.clone());
        let s = prepare(Some(stop));
        (p.js, p.loaded) = (Some(s), true);
        let js = s.js;
        s.hook("work", &[js.str(&job.url), job.code.as_deref().map_or(js.null(), |c| js.str(c)), js.str(&job.name), js.bool(job.module), js.num(job.port as f64)]);
        Ok(p)
    }

    /// Runs what is due, for up to `budget`. Returns how long the page can sleep, or `None` when only a message can wake it.
    pub fn run(&mut self, frame: bool, budget: Duration) -> Option<Duration> {
        PAGE.set(self);
        self.hear(None);
        if self.js.is_none() {
            return None;
        }
        self.notice_size();
        let (end, mut frame) = (Instant::now() + budget, frame);
        loop {
            let (step, ran_frame) = self.step_tick(frame);
            if ran_frame {
                frame = false;
            }
            match step {
                Some(d) if d.is_zero() => {}
                d => {
                    if !self.loaded && self.ready() { self.fire_load(); continue; }
                    return d.map(|d| d.max(Duration::from_micros(500)));
                }
            }
            if Instant::now() > end { return Some(Duration::ZERO); }
        }
    }
    fn notice_size(&mut self) {
        let size = self.doc.viewport().window_size;
        if self.view != size {
            if self.view != (0, 0) && let Some(s) = self.js { s.hook("changed", &[s.js.str("resize")]); }
            self.view = size;
        }
    }
    pub fn wait_band(&mut self, wait: Duration) -> BandWait {
        let deadline = Instant::now() + wait;
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return BandWait::Timeout;
            }
            match self.inbox.recv_timeout(rem) {
                Ok(Heard::Said(ToPage::Shown, _)) => return BandWait::Shown,
                Ok(h @ Heard::Said(ToPage::View(_) | ToPage::Front(false), _)) => {
                    self.later.push(h);
                    return BandWait::Cancel;
                }
                Ok(h) => self.later.push(h),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return BandWait::Timeout,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return BandWait::Closed,
            }
        }
    }
    /// Whether the page would look different if it were drawn now.
    pub fn stale(&self) -> bool {
        self.dirty || self.seen != self.net.finished() || self.net.redraw.load(Ordering::Acquire) || self.doc.is_animating() || self.next_picture() == Some(Duration::ZERO) || self.js.is_some_and(|s| s.js.to_bool(s.hook("wants", &[])))
    }
    /// Takes the browser's messages, and waits for the first one if there is none yet.
    pub fn hear(&mut self, wait: Option<Duration>) {
        PAGE.set(self);
        let wait = if self.later.is_empty() { wait } else { None };
        let mut next = match wait {
            Some(d) if !d.is_zero() => self.inbox.recv_timeout(d).ok(),
            _ => self.inbox.try_recv().ok(),
        };
        for h in std::mem::take(&mut self.later) { self.heard(h); }
        while let Some(h) = next {
            self.heard(h);
            next = self.inbox.try_recv().ok();
        }
    }
    fn heard(&mut self, h: Heard) {
        match (h, self.js) {
            (Heard::Said(m, body), _) => self.take(m, body),
            (Heard::Mail(port, m), Some(s)) => {
                let v = self.open_mail(&m, s.js);
                // A port that has moved on takes its messages along
                if !s.js.to_bool(s.hook("mail", &[s.js.num(port as f64), v[0], v[1]])) { self.net.hub().forward(port, m); }
                self.net.hub().read();
            }
            (Heard::Shout(name, m), Some(s)) => {
                let v = self.open_mail(&m, s.js);
                s.hook("shout", &[s.js.str(&name), v[0], v[1]]);
                self.net.hub().read();
            }
            (Heard::Drawing(id, px), _) => { self.canvases.place(id, px); if let Some(s) = self.js { s.hook("drawing", &[s.js.num(id as f64)]); } }
            (Heard::Mail(..) | Heard::Shout(..), None) => self.net.hub().read(),
            (Heard::Media(id), Some(s)) => { s.hook("media", &[s.js.num(id as f64)]); }
            (Heard::Asset | Heard::Media(_), _) => {}
        }
    }
    /// The text and the parts of a message. A picture becomes its number, width and height.
    fn open_mail(&mut self, m: &Mail, js: Js) -> [Val; 2] {
        let parts: Vec<Val> = m.parts.iter().map(|p| match p {
            Part::Bytes(b) => js.bytes(b),
            Part::Picture(px) => {
                let size = [px.width(), px.height()];
                let id = self.canvases.keep(px.clone());
                js.array(&[js.num(id as f64), js.num(size[0] as f64), js.num(size[1] as f64)])
            }
        }).collect();
        [js.str16(&m.text), js.array(&parts)]
    }
    fn take(&mut self, m: ToPage, body: Bytes) {
        let some = |js: Js, s: &Option<String>| s.as_ref().map_or(js.null(), |s| js.str(s));
        match (m, self.js) {
            (ToPage::Reply { id, status, url, headers }, Some(s)) => {
                if !(1..400).contains(&status) { self.net.log(2, &format!("Request failed: {url} ({})", if status > 0 { format!("status {status}") } else { headers.clone() })); }
                let js = s.js;
                let args = [js.num(id as f64), js.num(status as f64), js.str(&url), js.str(&headers), js.bytes(&body)];
                drop(body);
                s.hook("reply", &args);
            }
            (ToPage::Stored { key, new, url }, Some(s)) => { s.hook("stored", &[some(s.js, &key), some(s.js, &new), s.js.str(&url)]); }
            (ToPage::Socket(id, what), Some(s)) => {
                let js = s.js;
                let (a, b, c) = match what {
                    Socket::Open(p) => (0.0, js.str(&p), js.null()),
                    Socket::Message(true) => (1.0, js.str(&String::from_utf8_lossy(&body)), js.null()),
                    Socket::Message(false) => (1.0, js.bytes(&body), js.null()),
                    Socket::Closed(code, why, clean) => (if clean { 2.0 } else { 3.0 }, js.num(code as f64), js.str(&why)),
                };
                s.hook("socket", &[js.num(id as f64), js.num(a), b, c]);
            }
            (ToPage::Travel(d), Some(s)) => { s.hook("travel", &[s.js.num(d as f64)]); }
            (ToPage::Front(on), Some(s)) => { s.hook("front", &[s.js.bool(on)]); self.held.push_back(ToPage::Front(on)); }
            (ToPage::WinPost { from, origin, ports, text, parts }, Some(s)) => {
                let js = s.js;
                let p_arr = js.array(&ports.into_iter().map(|x| js.num(x as f64)).collect::<Vec<_>>());
                let b_arr = js.array(&parts.iter().map(|b| js.bytes(b)).collect::<Vec<_>>());
                s.hook("winPost", &[js.num(from as f64), js.str(&origin), p_arr, js.str16(&text), b_arr]);
            }
            (ToPage::WinClosed(id), Some(s)) => { s.hook("winClosed", &[s.js.num(id as f64)]); }
            (ToPage::PortBridge { id, ports, text, parts }, Some(s)) => {
                let js = s.js;
                let p_arr = js.array(&ports.into_iter().map(|x| js.num(x as f64)).collect::<Vec<_>>());
                let b_arr = js.array(&parts.iter().map(|b| js.bytes(b)).collect::<Vec<_>>());
                s.hook("portBridge", &[js.num(id as f64), p_arr, js.str16(&text), b_arr]);
            }
            (ToPage::View(v), _) => { self.doc.set_viewport(viewport(v)); self.dirty = true; self.held.push_back(ToPage::View(v)); }
            (m, _) => self.held.push_back(m),
        }
    }

    /// Gives back memory that a page which nobody looks at, or that has come to rest, does not need.
    pub fn rest(&mut self, _hidden: bool) {
        self.painter = None;
        self.canvases.rest();
        self.doc.prune_caches();
        if let Some(s) = self.js {
            s.js.tidy();
        }
        crate::release_memory();
    }

    pub fn frame_prepare(&mut self) -> (u32, u32) {
        PAGE.set(self);
        self.run(true, Duration::from_millis(8));
        self.net.redraw.store(false, Ordering::Release);
        self.flush();
        self.show_canvases();
        self.seen = self.net.finished();
        self.doc.handle_messages();
        self.dirty = false;
        self.doc.resolve_frame(Timestamp::from_duration(START.elapsed()));
        self.doc.clear_changes();
        self.doc.viewport().window_size
    }
    pub fn paint_band(&mut self, px: &mut [u8], w: u32, y: u32, bh: u32) {
        let row_bytes = w as usize * 4;
        if w == 0 || bh == 0 || row_bytes == 0 || px.len() % row_bytes != 0 {
            self.dirty = true;
            return;
        }
        let rh = (px.len() / row_bytes) as u32;
        if rh < bh {
            self.dirty = true;
            return;
        }
        if self.doc.has_changes() {
            self.doc.resolve_frame(Timestamp::from_duration(START.elapsed()));
            self.doc.clear_changes();
        }
        match &mut self.painter {
            Some((p, x, py)) if (*x, *py) == (w, rh) => p.reset(),
            Some((p, x, py)) => {
                p.resize(w, rh);
                (*x, *py) = (w, rh);
            }
            None => {
                self.painter = Some((if self.filters { VelloCpuImageRenderer::single(w, rh) } else { VelloCpuImageRenderer::new(w, rh) }, w, rh));
            }
        }
        let (doc, (p, ..)) = (&mut self.doc, self.painter.as_mut().unwrap());
        p.render(
            |scene| {
                scene.fill(Fill::NonZero, Default::default(), WHITE, Default::default(), &Rect::new(0.0, 0.0, w as f64, bh as f64), Default::default());
                blitz_paint::paint_scene_band(scene, doc, 1.0, w, bh, y);
            },
            px,
        );
        if p.filters_missed() {
            (self.filters, self.painter) = (true, None);
            self.paint_band(px, w, y, bh);
        }
    }
    fn paint(&mut self, px: &mut [u8], w: u32, h: u32) {
        self.paint_band(px, w, 0, h);
    }

    pub fn start_scripts(&mut self) -> Script {
        if let Some(s) = self.js {
            return s;
        }
        let s = self.early.take().and_then(|t| t.0.join().ok()).map_or_else(|| prepare(None), Ready::take);
        let js = s.js;
        self.js = Some(s);
        let root = self.doc.root_node().id;
        self.ids = vec![None, Some(root)];
        let tree = Writer::write(&self.doc, root, Some(&mut self.ids), js);
        let url = js.str(self.url.as_str());
        s.hook("open", &[url, tree, js.num(self.win_id as f64), js.num(self.opener as f64), js.str(&self.win_name)]);
        if SCRIPTS.load(Relaxed) {
            s.hook("scripts", &[]);
        }
        s
    }

    fn now(&self) -> f64 {
        START.elapsed().as_secs_f64() * 1000.0
    }

    /// Brings styles and layout up to date. Waits for style sheets that block drawing.
    pub fn layout(&mut self) {
        let done = self.net.finished();
        if !self.dirty && self.seen == done && !self.doc.has_changes() {
            return;
        }
        self.seen = done;
        self.doc.handle_messages();
        let limit = Instant::now() + Duration::from_secs(10);
        while self.doc.has_pending_critical_resources() && self.net.busy() && Instant::now() < limit {
            self.hear(Some(Duration::from_millis(100)));
            self.seen = self.net.finished();
            self.doc.handle_messages();
        }
        let now = Timestamp::from_duration(START.elapsed());
        self.doc.resolve_frame(now);
        self.doc.clear_changes();
        self.dirty = false;
    }

    /// Puts what scripts drew on canvases on the page.
    pub fn show_canvases(&mut self) {
        if let Some(s) = self.js {
            s.hook("canvases", &[]);
        }
        for (p, node) in self.players.values_mut() {
            let node = self.ids.get(*node as usize).copied().flatten();
            if let Some(n) = node.and_then(|n| self.doc.get_node_mut(n)) && let Some(px) = p.fresh() {
                n.set_picture(raster(px));
                self.dirty = true;
            }
        }
    }
    /// How long until a video on the page has another picture
    pub fn next_picture(&self) -> Option<Duration> {
        self.players.values().filter(|p| self.native(p.1 as f64).is_some()).filter_map(|p| p.0.wait()).min()
    }

    pub fn flush(&mut self) {
        if let Some(s) = self.js {
            s.hook("flush", &[]);
        }
    }

    fn step_tick(&mut self, frame: bool) -> (Option<Duration>, bool) {
        let Some(s) = self.js else { return (self.net.busy().then_some(Duration::from_millis(100)), false) };
        let mut wait = s.js.to_num(s.hook("tick", &[s.js.num(self.now()), s.js.bool(frame)]));
        let ran_frame = frame && s.js.to_bool(s.hook("ranFrame", &[]));
        if ran_frame && wait != 0.0 {
            wait = s.js.to_num(s.hook("tick", &[s.js.num(self.now()), s.js.bool(false)]));
        }
        if wait == 0.0 {
            return (Some(Duration::ZERO), ran_frame);
        }
        let busy = s.js.to_num(s.hook("busy", &[])) > 0.0 || self.net.busy();
        let sleep = match (wait, busy) {
            // Whatever arrives ends the sleep
            (w, true) if w < 0.0 => Some(Duration::from_millis(100)),
            (w, false) if w < 0.0 => None,
            (w, _) => Some(Duration::from_secs_f64(w / 1000.0)),
        };
        (sleep, ran_frame)
    }

    /// Waits for scripts, style sheets, images and short timers. A page that never rests is left after `limit`.
    /// With `draw`, styles and layout are done too, along with the images they ask for.
    pub fn settle(&mut self, limit: Duration, draw: bool) {
        const PACE: Duration = Duration::from_millis(16);
        let end = Instant::now() + limit;
        let mut last_frame: Option<Instant> = None;
        let mut post_load_frames = 0u32;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.leave.is_some() {
                break;
            }
            self.hear(None);
            let frame = last_frame.is_none_or(|t| t.elapsed() >= PACE);
            let (step, ran_frame) = self.step_tick(frame);
            if ran_frame {
                last_frame = Some(Instant::now());
                if self.loaded {
                    post_load_frames += 1;
                }
            }
            match step {
                Some(d) if d.is_zero() => continue,
                Some(d) if d <= Duration::from_millis(500) || !self.loaded => {
                    if !self.loaded && self.ready() { self.fire_load(); continue; }
                    if self.loaded {
                        let busy = self.net.busy() || self.net.hub().working() || self.js.is_some_and(|s| s.js.to_num(s.hook("busy", &[])) > 0.0);
                        let now = self.now();
                        if busy || self.js.is_some_and(|s| s.js.to_bool(s.hook("active", &[s.js.num(now)]))) {
                            post_load_frames = 0;
                        } else if post_load_frames >= 2 && d >= Duration::from_millis(15) {
                            break;
                        }
                    }
                    let mut wait = d;
                    if !frame && let Some(t) = last_frame {
                        let rem = PACE.saturating_sub(t.elapsed());
                        if rem < wait && self.js.is_some_and(|s| s.js.to_bool(s.hook("wants", &[]))) {
                            wait = rem;
                        }
                    }
                    self.hear(Some(wait.min(left).max(Duration::from_micros(100))));
                }
                _ if !self.loaded => self.fire_load(),
                // A worker may still answer
                _ if self.net.hub().working() => self.hear(Some(left.min(Duration::from_millis(5)))),
                _ => break,
            }
        }
        if !self.loaded {
            self.fire_load();
        }
        if !draw {
            return;
        }
        self.flush();
        // Changes the last scripts made can still ask for images
        self.layout();
        while self.net.busy() && Instant::now() < end {
            self.hear(Some(Duration::from_millis(100)));
        }
        self.layout();
    }
    fn ready(&mut self) -> bool {
        !self.net.busy() && self.js.is_none_or(|s| s.js.to_num(s.hook("busy", &[])) == 0.0 && s.js.to_bool(s.hook("ready", &[])))
    }
    fn fire_load(&mut self) {
        self.loaded = true;
        if let Some(s) = self.js {
            s.hook("loaded", &[]);
        }
    }

    /// Runs some code and waits for the promise it returns, if it does.
    pub fn eval(&mut self, code: &str, limit: Duration) -> Result<String, String> {
        const PACE: Duration = Duration::from_millis(16);
        let s = self.start_scripts();
        let v = match s.js.eval(code, "eval") {
            Ok(v) => s.hook("waitFor", &[v]),
            Err(e) => return Err(s.js.to_string(s.hook("show", &[e]))),
        };
        let (o, end) = (v as Obj, Instant::now() + limit);
        s.js.protect(v);
        let mut last_frame: Option<Instant> = None;
        while !s.js.to_bool(s.js.get(o, "done")) {
            if Instant::now() > end {
                s.js.unprotect(v);
                return Err("the promise did not settle in time".into());
            }
            self.hear(None);
            let frame = last_frame.is_none_or(|t| t.elapsed() >= PACE);
            let (step, ran_frame) = self.step_tick(frame);
            if ran_frame {
                last_frame = Some(Instant::now());
            }
            let mut d = step.unwrap_or(Duration::from_millis(100)).min(Duration::from_millis(100));
            if !frame && let Some(t) = last_frame {
                let rem = PACE.saturating_sub(t.elapsed());
                if rem < d && s.js.to_bool(s.hook("wants", &[])) {
                    d = rem;
                }
            }
            if !d.is_zero() { self.hear(Some(d)); }
        }
        let text = s.js.to_string(s.hook("show", &[s.js.get(o, "value")]));
        let ok = s.js.to_bool(s.js.get(o, "ok"));
        s.js.unprotect(v);
        if ok { Ok(text) } else { Err(text) }
    }
    pub fn html(&mut self) -> String {
        if self.js.is_none() && self.early.is_none() {
            return serialize_doc(&self.doc);
        }
        let s = self.start_scripts();
        s.js.to_string(s.hook("html", &[]))
    }
    /// Runs a line from the console, and shows what it gives.
    pub fn run_line(&mut self, code: &str) {
        PAGE.set(self);
        let s = self.start_scripts();
        let (level, v) = match s.js.eval(code, "console") { Ok(v) => (3, v), Err(e) => (2, e) };
        let text = s.js.to_string(s.hook("show", &[v]));
        self.net.log(level, &text);
    }
    pub fn scroll_to(&mut self, y: f64) {
        let x = self.doc.viewport_scroll().x;
        self.doc.set_viewport_scroll(blitz_dom::Point { x, y });
        self.dirty = true;
    }
    pub fn title(&mut self) -> String {
        match self.js {
            Some(s) => s.js.to_string(s.hook("title", &[])),
            None => self.doc.find_title_node().map(|n| n.text_content()).unwrap_or_default(),
        }
    }

    /// Draws the page, or only what fits the window. Returns the pixels with their width and height.
    pub fn draw(&mut self, full: bool) -> (Vec<u8>, u32, u32) {
        self.show_canvases();
        self.layout();
        let v = self.doc.viewport();
        let (scale, (w, h)) = (v.scale() as f64, v.window_size);
        let tall = (self.doc.try_root_element().map_or(0.0, |n| n.final_layout().size.height) as f64 * scale) as u32;
        // Vello counts pixels with 16 bits
        let h = if full { tall.max(h).min(32_000) } else { h };
        let mut px = vec![0; w as usize * h as usize * 4];
        self.paint(&mut px, w, h);
        (px, w, h)
    }

    /// Whether this is a worker that has to end
    fn ended(&self) -> bool {
        self.stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire))
    }
    fn native(&self, id: f64) -> Option<NodeId> {
        self.ids.get(id as usize).copied().flatten().filter(|n| self.doc.get_node(*n).is_some())
    }

    /// Applies a batch from `flush` in dom.js.
    fn sync(&mut self, ops: &[i32], text: &[u16], new_names: &str, count: usize) {
        if count > 0 {
            self.names.extend(new_names.split('\n').map(LocalName::from));
        }
        self.dirty = true;
        let (mut i, mut c) = (0, 0);
        let mut m = self.doc.mutate();
        let (ids, names) = (&mut self.ids, &self.names);
        let mut take = |n: i32| {
            let s = String::from_utf16_lossy(&text[c..c + n as usize]);
            c += n as usize;
            s
        };
        fn put(ids: &mut Vec<Option<NodeId>>, id: i32, n: NodeId) {
            let id = id as usize;
            if id >= ids.len() {
                ids.resize(id + 1, None);
            }
            ids[id] = Some(n);
        }
        while i < ops.len() {
            match ops[i] {
                1 => {
                    let (id, tag, space, n) = (ops[i + 1], &names[ops[i + 2] as usize], ops[i + 3], ops[i + 4]);
                    i += 5;
                    let mut attrs = Vec::with_capacity(n as usize);
                    for _ in 0..n {
                        attrs.push(Attribute { name: attr_name(&names[ops[i] as usize]), value: take(ops[i + 1]) });
                        i += 2;
                    }
                    let space: Namespace = match space {
                        1 => ns!(svg),
                        2 => ns!(mathml),
                        _ => ns!(html),
                    };
                    let node = m.create_element(QualName::new(None, space, tag.clone()), attrs);
                    put(ids, id, node);
                }
                k @ (2 | 3) => {
                    let s = take(ops[i + 2]);
                    let node = if k == 2 { m.create_text_node(&s) } else { m.create_comment_node(&s) };
                    put(ids, ops[i + 1], node);
                    i += 3;
                }
                4 => {
                    let n = ops[i + 2] as usize;
                    let want: Vec<NodeId> = ops[i + 3..i + 3 + n].iter().filter_map(|k| ids[*k as usize]).collect();
                    if let Some(p) = ids[ops[i + 1] as usize].filter(|p| m.doc.get_node(*p).is_some()) {
                        set_children(&mut m, p, &want);
                    }
                    i += 3 + n;
                }
                5 => {
                    let (node, name, n) = (ids[ops[i + 1] as usize], attr_name(&names[ops[i + 2] as usize]), ops[i + 3]);
                    let v = (n >= 0).then(|| take(n));
                    if let Some(node) = node.filter(|n| m.doc.get_node(*n).is_some()) {
                        match v {
                            Some(v) => m.set_attribute(node, name, &v),
                            None => m.clear_attribute(node, name),
                        }
                    }
                    i += 4;
                }
                6 => {
                    let s = take(ops[i + 2]);
                    if let Some(node) = ids[ops[i + 1] as usize].filter(|n| m.doc.get_node(*n).is_some()) {
                        m.set_node_text(node, &s);
                    }
                    i += 3;
                }
                7 => {
                    if let Some(node) = ids[ops[i + 1] as usize].take().filter(|n| m.doc.get_node(*n).is_some()) {
                        m.remove_and_drop_node(node);
                    }
                    i += 2;
                }
                k => unreachable!("unknown change {k}"),
            }
        }
    }
}

/// Makes `want` the children of `p`, and moves as few nodes as possible.
fn set_children(m: &mut blitz_dom::DocumentMutator<'_>, p: NodeId, want: &[NodeId]) {
    let have = m.doc.get_node(p).unwrap().children.clone();
    let a = have.iter().zip(want).take_while(|(x, y)| x == y).count();
    if a == have.len() {
        if a < want.len() {
            m.append_children(p, &want[a..]);
        }
        return;
    }
    let z = have[a..].iter().rev().zip(want[a..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (old, new) = (&have[a..have.len() - z], &want[a..want.len() - z]);
    let after = (z > 0).then(|| have[have.len() - z]);
    let place: HashMap<NodeId, usize> = new.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    // The longest run of children that is already in order can stay where it is
    let mut at = vec![];
    for n in old {
        match place.get(n) {
            Some(i) => at.push(*i),
            None => m.remove_node(*n),
        }
    }
    let mut stay = vec![false; new.len()];
    let (mut tails, mut prev): (Vec<usize>, Vec<Option<usize>>) = (vec![], vec![None; at.len()]);
    for i in 0..at.len() {
        let k = tails.partition_point(|t| at[*t] < at[i]);
        prev[i] = k.checked_sub(1).map(|k| tails[k]);
        if k == tails.len() { tails.push(i) } else { tails[k] = i }
    }
    let mut t = tails.last().copied();
    while let Some(i) = t {
        stay[at[i]] = true;
        t = prev[i];
    }
    // Put the others in, from the back, a run at a time
    let (mut end, mut next) = (new.len(), after);
    while end > 0 {
        if stay[end - 1] {
            next = Some(new[end - 1]);
            end -= 1;
            continue;
        }
        let from = (0..end).rev().find(|i| stay[*i]).map_or(0, |i| i + 1);
        match next {
            Some(n) => m.insert_nodes_before(n, &new[from..end]),
            None => m.append_children(p, &new[from..end]),
        }
        next = Some(new[from]);
        end = from;
    }
}

fn raster(px: Arc<vello_cpu::Pixmap>) -> RasterImageData {
    RasterImageData { width: px.width() as u32, height: px.height() as u32, data: peniko::Blob::new(Arc::new(canvas::Picture(px))), premultiplied: true }
}

fn viewport(v: View) -> Viewport {
    Viewport::new(v.width, v.height, v.scale, if v.dark { ColorScheme::Dark } else { ColorScheme::Light })
}

fn esc_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            _ => out.push(c),
        }
    }
}

fn esc_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            _ => out.push(c),
        }
    }
}

fn serialize_children(doc: &BaseDocument, parent: NodeId, raw: bool, out: &mut String) {
    let Some(node) = doc.get_node(parent) else { return };
    for &id in &node.children {
        let Some(child) = doc.get_node(id) else { continue };
        match &child.data {
            NodeData::Element(e) | NodeData::AnonymousBlock(e) => {
                out.push('<');
                out.push_str(&e.name.local);
                for a in e.attrs.iter() {
                    out.push(' ');
                    if let Some(p) = a.name.prefix.as_deref() {
                        out.push_str(p);
                        out.push(':');
                    }
                    out.push_str(&a.name.local);
                    out.push_str("=\"");
                    esc_attr(&a.value, out);
                    out.push('"');
                }
                out.push('>');
                if matches!(
                    e.name.local.as_ref(),
                    "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "source" | "track" | "wbr"
                ) {
                    continue;
                }
                if let Some(t) = e.template_contents {
                    serialize_children(doc, t, false, out);
                } else {
                    let child_raw = matches!(
                        e.name.local.as_ref(),
                        "style" | "script" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext"
                    ) || (&*e.name.local == "noscript" && SCRIPTS.load(Relaxed));
                    serialize_children(doc, id, child_raw, out);
                }
                out.push_str("</");
                out.push_str(&e.name.local);
                out.push('>');
            }
            NodeData::Text(t) => {
                if raw {
                    out.push_str(&t.content);
                } else {
                    esc_text(&t.content, out);
                }
            }
            NodeData::Comment { contents } => {
                out.push_str("<!--");
                out.push_str(contents);
                out.push_str("-->");
            }
            NodeData::Document(_) => serialize_children(doc, id, false, out),
        }
    }
}

fn serialize_doc(doc: &BaseDocument) -> String {
    let mut out = String::from("<!DOCTYPE html>");
    serialize_children(doc, doc.root_node().id, false, &mut out);
    out
}

fn has_script(html: &str) -> bool {
    let b = html.as_bytes();
    b.windows(6).any(|w| w[0] == b'<' && (w.eq_ignore_ascii_case(b"<scrip") || w.eq_ignore_ascii_case(b"<video") || w.eq_ignore_ascii_case(b"<audio"))) || b.windows(4).any(|w| w[0] == b' ' && w[1..3].eq_ignore_ascii_case(b"on") && w[3].is_ascii_alphabetic())
}

/// The page's text, by its byte order mark, the server's header, or its own meta tag.
fn decode(b: &[u8], kind: &str) -> String {
    let named = |s: &str| encoding_rs::Encoding::for_label(s.split("charset=").nth(1)?.trim_start_matches(['"', '\'']).split(['"', '\'', ';', ' ', '>', '/']).next()?.as_bytes());
    let start = String::from_utf8_lossy(&b[..b.len().min(1024)]).to_ascii_lowercase();
    named(kind).or_else(|| named(&start)).unwrap_or(encoding_rs::UTF_8).decode(b).0.into_owned()
}

impl Script {
    /// Calls one of the functions dom.js returned.
    pub fn hook(self, name: &str, args: &[Val]) -> Val {
        let js = self.js;
        js.call(js.get(self.hooks, name), args).unwrap_or_else(|e| {
            if page().ended() { return js.undefined() }
            let text = format!("vein: {name}: {} {}", js.to_string(e), js.to_string(js.get(e as Obj, "stack")));
            eprintln!("{text}");
            page().net.log(2, &text);
            js.undefined()
        })
    }
}

// ---- what dom.js can call
type Args<'a> = &'a [Val];
macro_rules! native {
    ($($name:literal => |$js:ident, $a:ident, $exc:ident| $body:expr;)*) => {
        const NATIVE: &[(&str, crate::js::Native)] = &[$(($name, {
            unsafe extern "C" fn f(c: Ctx, _: Obj, _: Obj, n: usize, a: *const Val, exc: *mut Val) -> Val {
                let $js = Js(c);
                // Arguments that were left out are undefined
                let mut all = [$js.undefined(); 12];
                let $a: Args = if n >= all.len() { unsafe { std::slice::from_raw_parts(a, n) } } else {
                    for (i, v) in all.iter_mut().enumerate() { *v = if i < n { unsafe { *a.add(i) } } else { $js.undefined() }; }
                    &all
                };
                let $exc = exc;
                let _ = $exc;
                $body
            }
            f
        })),*];
    };
}
fn area(js: Js, v: Val) -> Area {
    if js.to_bool(v) { Area::Session } else { Area::Local }
}
fn url_parts(js: Js, u: &Url) -> Val {
    let q = |s: Option<&str>, c: char| s.filter(|s| !s.is_empty()).map_or(String::new(), |s| format!("{c}{s}"));
    let host = u.host_str().unwrap_or("");
    let port = u.port().map_or(String::new(), |p| p.to_string());
    let full = if port.is_empty() { host.to_string() } else { format!("{host}:{port}") };
    js.array(&[u.as_str(), &format!("{}:", u.scheme()), u.username(), u.password().unwrap_or(""), &full, host, &port, u.path(), &q(u.query(), '?'), &q(u.fragment(), '#'), &u.origin().ascii_serialization()].map(|s| js.str(s)))
}
/// Reads a message that `pack` made. A part is a typed array, or the number of a picture.
fn mail(js: Js, text: Val, parts: Val) -> Mail {
    let n = js.to_num(js.get(parts as Obj, "length")) as usize;
    let parts = (0..n).filter_map(|i| {
        let v = js.get(parts as Obj, &i.to_string());
        if js.is_num(v) { page().canvases.picture(js.to_num(v) as u32).map(Part::Picture) } else { Some(Part::Bytes(Arc::new(unsafe { js.view::<u8>(v) }.to_vec()))) }
    }).collect();
    Mail { text: js.with_utf16(text, |t| t.to_vec()), parts }
}
fn cross_pack(js: Js, ports_val: Val, text_val: Val, parts_val: Val) -> (Vec<u64>, Vec<u16>, Vec<Vec<u8>>) {
    let pn = js.to_num(js.get(ports_val as Obj, "length")) as usize;
    let ports = (0..pn).map(|i| js.to_num(js.get(ports_val as Obj, &i.to_string())) as u64).collect();
    let text = js.with_utf16(text_val, |t| t.to_vec());
    let bn = js.to_num(js.get(parts_val as Obj, "length")) as usize;
    let parts = (0..bn).map(|i| unsafe { js.view::<u8>(js.get(parts_val as Obj, &i.to_string())) }.to_vec()).collect();
    (ports, text, parts)
}
fn zip_bytes(data: &[u8], kind: u8, decompress: bool) -> Option<Vec<u8>> {
    use std::io::{Read, Write};
    let mut out = Vec::new();
    if decompress {
        let ok = match kind {
            0 => flate2::read::GzDecoder::new(data).read_to_end(&mut out).is_ok(),
            1 => flate2::read::ZlibDecoder::new(data).read_to_end(&mut out).is_ok(),
            _ => flate2::read::DeflateDecoder::new(data).read_to_end(&mut out).is_ok(),
        };
        ok.then_some(out)
    } else {
        match kind {
            0 => { let mut e = flate2::write::GzEncoder::new(&mut out, flate2::Compression::default()); e.write_all(data).ok()?; e.finish().ok()?; }
            1 => { let mut e = flate2::write::ZlibEncoder::new(&mut out, flate2::Compression::default()); e.write_all(data).ok()?; e.finish().ok()?; }
            _ => { let mut e = flate2::write::DeflateEncoder::new(&mut out, flate2::Compression::default()); e.write_all(data).ok()?; e.finish().ok()?; }
        }
        Some(out)
    }
}
native! {
    "log" => |js, a, _e| {
        let (p, level, text) = (page(), js.to_num(a[0]) as u8, js.to_string(a[1]));
        if !p.quiet || level == 2 { eprintln!("{text}"); }
        p.net.log(level, &text);
        js.undefined()
    };
    "now" => |js, _a, _e| js.num(START.elapsed().as_secs_f64() * 1000.0);
    "sync" => |js, a, _e| {
        let ops: &mut [i32] = unsafe { js.view(a[0]) };
        let (n, names) = (js.to_num(a[1]) as usize, js.to_string(a[3]));
        js.with_utf16(a[2], |t| page().sync(&ops[..n], t, &names, js.to_num(a[4]) as usize));
        js.undefined()
    };
    "parse" => |js, a, _e| {
        let (html, tag) = (js.to_string(a[0]), js.to_string(a[1]));
        let doc = &mut page().doc;
        if tag == "#document" {
            // A document that a script parses runs no scripts
            let on = SCRIPTS.swap(false, Relaxed);
            let d: BaseDocument = HtmlDocument::from_html(&html, DocumentConfig::default()).into();
            SCRIPTS.store(on, Relaxed);
            return Writer::write(&d, d.root_node().id, None, js);
        }
        let mut m = doc.mutate();
        let holder = m.create_element(html_name(LocalName::from(tag)), vec![]);
        m.set_inner_html(holder, &html);
        drop(m);
        let v = Writer::write(doc, holder, None, js);
        doc.mutate().remove_and_drop_node(holder);
        v
    };
    "measure" => |js, a, _e| {
        let p = page();
        let (what, out) = (js.to_num(a[1]) as i32, unsafe { js.view::<f64>(a[2]) });
        out.fill(0.0);
        p.layout();
        let Some(id) = p.native(js.to_num(a[0])) else { return js.bool(false) };
        let n = p.doc.get_node(id).unwrap();
        match what {
            0 => match p.doc.get_client_bounding_rect(id) {
                Some(r) => out[..4].copy_from_slice(&[r.x, r.y, r.width, r.height]),
                None => return js.bool(false),
            },
            1 => {
                let (l, s) = (n.final_layout(), n.scroll_offset());
                let v = [n.client_width(), n.client_height(), l.border.left, l.border.top, n.scroll_width(), n.scroll_height()].map(|v| v.round() as f64);
                out[4..10].copy_from_slice(&v);
                out[10..12].copy_from_slice(&[s.x, s.y]);
            }
            2 => if let Some(r) = p.doc.offset_rect(id) { out[12..14].copy_from_slice(&[r.x, r.y]) },
            _ => if let Some(i) = n.element_data().and_then(|e| e.raster_image_data()) { out[14..16].copy_from_slice(&[i.width as f64, i.height as f64]) },
        }
        js.bool(true)
    };
    "computed" => |js, a, _e| {
        let p = page();
        p.layout();
        match p.native(js.to_num(a[0])) {
            Some(id) => js.str(&p.doc.resolved_style_value(id, &js.to_string(a[1]))),
            None => js.str(""),
        }
    };
    "styleValid" => |js, a, _e| js.bool(page().doc.css_declaration_is_valid(&js.to_string(a[0]), &js.to_string(a[1])));
    "styleValue" => |js, a, _e| js.str(&page().doc.style_attr_get_property(&js.to_string(a[0]), &js.to_string(a[1])));
    "styleRemove" => |js, a, _e| { let css = js.to_string(a[0]); js.str(&page().doc.style_attr_remove_property(&css, &js.to_string(a[1])).map_or(css, |r| r.0)) };
    "scroll" => |js, a, _e| {
        let p = page();
        p.layout();
        let (id, x, y) = (js.to_num(a[0]), js.to_num(a[1]), js.to_num(a[2]));
        let pick = |v: f64, old: f64| if v.is_nan() { old } else { v };
        if id == 0.0 {
            let o = p.doc.viewport_scroll();
            let (rw, rh) = p.doc.try_root_element().map_or((0.0, 0.0), |n| { let s = n.final_layout().size; (s.width, s.height) });
            let v = p.doc.viewport();
            let max = |all: f32, win: u32| (all as f64 - win as f64 / v.scale() as f64).max(0.0);
            let to = blitz_dom::Point { x: pick(x, o.x).clamp(0.0, max(rw, v.window_size.0)), y: pick(y, o.y).clamp(0.0, max(rh, v.window_size.1)) };
            p.doc.set_viewport_scroll(to);
        } else if let Some(n) = p.native(id) {
            let o = *p.doc.get_node(n).unwrap().scroll_offset();
            p.doc.scroll_to(n, pick(x, o.x), pick(y, o.y), ScrollBehavior::Instant);
        }
        js.undefined()
    };
    "view" => |js, a, _e| {
        let (d, out) = (&page().doc, unsafe { js.view::<f64>(a[0]) });
        let (v, s) = (d.viewport(), d.viewport_scroll());
        let k = v.scale() as f64;
        out[..5].copy_from_slice(&[(v.window_size.0 as f64 / k).round(), (v.window_size.1 as f64 / k).round(), k, s.x, s.y]);
        js.undefined()
    };
    "hit" => |js, a, _e| {
        let p = page();
        p.layout();
        let mut n = p.doc.element_from_point(js.to_num(a[0]) as f32, js.to_num(a[1]) as f32);
        while let Some(id) = n {
            if let Some(i) = p.id_of(id) { return js.num(i as f64); }
            n = p.doc.get_node(id).and_then(|x| x.parent);
        }
        js.num(0.0)
    };
    "focus" => |js, a, _e| {
        let p = page();
        match p.native(js.to_num(a[0])) {
            Some(id) => { p.doc.set_focus_to(id); }
            None => p.doc.clear_focus(),
        }
        p.dirty = true;
        js.undefined()
    };
    "value" => |js, a, _e| {
        let p = page();
        let v = js.to_string(a[1]);
        if let Some(id) = p.native(js.to_num(a[0])) {
            p.doc.with_text_input(id, |mut d| { d.select_all(); if v.is_empty() { d.delete_selection() } else { d.insert_or_replace_selection(&v) } });
            p.dirty = true;
        }
        js.undefined()
    };
    "check" => |js, a, _e| {
        let p = page();
        if let Some(id) = p.native(js.to_num(a[0])) {
            let on = js.to_bool(a[1]);
            p.doc.snapshot_node_state_only(id);
            if let Some(e) = p.doc.get_node_mut(id).and_then(|n| n.element_data_mut()) && matches!(e.special_data, SpecialElementData::CheckboxInput(_)) { e.set_checkbox_input_checked(on); }
            p.dirty = true;
        }
        js.undefined()
    };
    "media" => |js, a, _e| js.bool(blitz_dom::parse_media_query(&js.to_string(a[0])).matches(&mut page().doc));
    "url" => |js, a, _e| {
        let (u, b) = (js.to_string(a[0]), js.to_string(a[1]));
        let r = if b.is_empty() { Url::parse(&u) } else { Url::parse(&b).and_then(|b| b.join(&u)) };
        r.map_or(js.null(), |u| url_parts(js, &u))
    };
    "urlSet" => |js, a, _e| {
        let Ok(mut u) = Url::parse(&js.to_string(a[0])) else { return js.null() };
        let v = js.to_string(a[2]);
        let tail = |c: char| { let t = v.strip_prefix(c).unwrap_or(&v); (!t.is_empty()).then_some(t) };
        match js.to_string(a[1]).as_str() {
            "href" => match Url::parse(&v) { Ok(n) => u = n, Err(_) => return js.null() },
            "protocol" => { let _ = u.set_scheme(v.trim_end_matches(':')); }
            "username" => { let _ = u.set_username(&v); }
            "password" => { let _ = u.set_password((!v.is_empty()).then_some(v.as_str())); }
            "host" => { let (h, p) = v.split_once(':').unwrap_or((&v, "")); let _ = u.set_host(Some(h)); if let Ok(p) = p.parse() { let _ = u.set_port(Some(p)); } }
            "hostname" => { let _ = u.set_host(Some(&v)); }
            "port" => { let _ = u.set_port(v.parse().ok()); }
            "pathname" => u.set_path(&v),
            "search" => u.set_query(tail('?')),
            "hash" => u.set_fragment(tail('#')),
            _ => {}
        }
        url_parts(js, &u)
    };
    "fetch" => |js, a, _e| {
        let p = page();
        let body = (!js.is_nullish(a[4])).then(|| &*unsafe { js.view::<u8>(a[4]) });
        let cred = if js.is_nullish(a[6]) { 1 } else { js.to_num(a[6]) as u8 };
        p.net.send(ToBrowser::Fetch { id: p.net.id(js.to_num(a[0]) as u32), url: js.to_string(a[1]), method: js.to_string(a[2]), headers: js.to_string(a[3]), body: body.is_some(), cors: js.to_bool(a[5]), cred }, body.unwrap_or(&[]));
        js.undefined()
    };
    // Asks and waits, and gives the same as an answer to `fetch`
    "fetchNow" => |js, a, _e| {
        const WAITS: u32 = (1 << worker::LANE) - 1;
        let p = page();
        let body = (!js.is_nullish(a[3])).then(|| &*unsafe { js.view::<u8>(a[3]) });
        let cred = if js.is_nullish(a[5]) { 1 } else { js.to_num(a[5]) as u8 };
        p.net.send(ToBrowser::Fetch { id: p.net.id(WAITS), url: js.to_string(a[0]), method: js.to_string(a[1]), headers: js.to_string(a[2]), body: body.is_some(), cors: js.to_bool(a[4]), cred }, body.unwrap_or(&[]));
        loop {
            match p.inbox.recv_timeout(Duration::from_secs(60)) {
                Ok(Heard::Said(ToPage::Reply { id: WAITS, status, url, headers }, body)) => return js.array(&[js.num(status as f64), js.str(&url), js.str(&headers), js.bytes(&body)]),
                Ok(Heard::Asset) => if p.ended() { return js.array(&[js.num(-1.0), js.str(""), js.str(""), js.bytes(&[])]) },
                Ok(h) => p.later.push(h),
                Err(_) => return js.array(&[js.num(-1.0), js.str(""), js.str(""), js.bytes(&[])]),
            }
        }
    };
    "worker" => |js, a, _e| {
        let p = page();
        if !p.net.hub().room() { return js.num(0.0) }
        let job = worker::Job { url: js.to_string(a[0]), code: (!js.is_nullish(a[1])).then(|| js.to_string(a[1])), name: js.to_string(a[2]), module: js.to_bool(a[3]), port: js.to_num(a[4]) as u32 };
        let fonts = p.doc.font_ctx.lock().unwrap().clone();
        js.num(worker::start(&p.net, job, fonts, p.quiet) as f64)
    };
    "workerStop" => |js, a, _e| { page().net.hub().stop(js.to_num(a[0]) as u32); js.undefined() };
    // A worker ends itself
    "workerEnd" => |js, _a, _e| { let l = &page().net; l.hub().stop(l.lane); js.undefined() };
    "portPair" => |js, _a, _e| { let l = &page().net; js.num(l.hub().pair(l.lane) as f64) };
    "portPost" => |js, a, _e| { page().net.hub().post(js.to_num(a[0]) as u32, mail(js, a[1], a[2])); js.undefined() };
    // Takes messages that were not read yet, as a list of a text and its parts
    "portSend" => |js, a, _e| {
        let n = js.to_num(js.get(a[1] as Obj, "length")) as usize;
        let unread = (0..n).map(|i| { let m = js.get(a[1] as Obj, &i.to_string()) as Obj; mail(js, js.get(m, "0"), js.get(m, "1")) }).collect();
        page().net.hub().send_off(js.to_num(a[0]) as u32, unread);
        js.undefined()
    };
    "portClaim" => |js, a, _e| { let l = &page().net; l.hub().claim(js.to_num(a[0]) as u32, l.lane); js.undefined() };
    "portClose" => |js, a, _e| { page().net.hub().close(js.to_num(a[0]) as u32); js.undefined() };
    "shout" => |js, a, _e| {
        let (l, name, m) = (&page().net, js.to_string(a[0]), mail(js, a[1], a[2]));
        l.hub().shout(l.lane, &name, &m);
        // Other tabs get plain messages only
        if m.parts.is_empty() { l.send(ToBrowser::Shout(name), &m.text.iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<_>>()); }
        js.undefined()
    };
    "blobPut" => |js, a, _e| { page().net.hub().blobs.lock().unwrap().insert(js.to_string(a[0]), (js.to_string(a[1]), Arc::new(unsafe { js.view::<u8>(a[2]) }.to_vec()))); js.undefined() };
    "blobGet" => |js, a, _e| match page().net.hub().blobs.lock().unwrap().get(&js.to_string(a[0])) { Some((kind, b)) => js.array(&[js.str(kind), js.bytes(b)]), None => js.null() };
    "blobDrop" => |js, a, _e| { page().net.hub().blobs.lock().unwrap().remove(&js.to_string(a[0])); js.undefined() };
    // Shows what a worker drew on a canvas that the page gave it
    "canvasSend" => |js, a, _e| {
        let p = page();
        if let Some(px) = p.canvases.picture(js.to_num(a[1]) as u32) { p.net.hub().tell(js.to_num(a[2]) as u32, Heard::Drawing(js.to_num(a[0]) as u32, px)); }
        js.undefined()
    };
    "lane" => |js, _a, _e| js.num(page().net.lane as f64);
    "navigate" => |js, a, _e| {
        let (to, form) = (js.to_string(a[0]), (!js.is_nullish(a[1])).then(|| js.to_string(a[1])));
        match js.to_num(a[2]) {
            // Another tab does not end this page
            1.0 => {
                let pid = js.to_num(a[3]);
                let how = if pid > 0.0 {
                    let name = if js.is_nullish(a[4]) { String::new() } else { js.to_string(a[4]) };
                    How::Popup(pid as u64, name)
                } else {
                    How::NewTab
                };
                page().net.tell(ToBrowser::Go(to, form, how));
            }
            2.0 => page().leave = Some((to, form, How::Replace)),
            _ => page().leave = Some((to, form, How::Step)),
        }
        js.undefined()
    };
    "close" => |js, _a, _e| { page().net.tell(ToBrowser::Close); js.undefined() };
    "winClose" => |js, a, _e| { page().net.tell(ToBrowser::WinClose(js.to_num(a[0]) as u64)); js.undefined() };
    "winPost" => |js, a, _e| {
        let (ports, text, parts) = cross_pack(js, a[2], a[3], a[4]);
        page().net.tell(ToBrowser::WinPost { to: js.to_num(a[0]) as u64, target: js.to_string(a[1]), ports, text, parts });
        js.undefined()
    };
    "portBridge" => |js, a, _e| {
        let (ports, text, parts) = cross_pack(js, a[1], a[2], a[3]);
        page().net.tell(ToBrowser::PortBridge { id: js.to_num(a[0]) as u64, ports, text, parts });
        js.undefined()
    };
    "zip" => |js, a, _e| match zip_bytes(unsafe { js.view::<u8>(a[0]) }, js.to_num(a[1]) as u8, js.to_bool(a[2])) {
        Some(b) => js.bytes(&b),
        None => js.null(),
    };
    "items" => |js, a, _e| {
        let all = page().net.items(area(js, a[0]));
        js.array(&all.iter().flat_map(|(k, v)| [js.str(k), js.str(v)]).collect::<Vec<_>>())
    };
    "store" => |js, a, _e| {
        let some = |v: Val| (!js.is_nullish(v)).then(|| js.to_string(v));
        page().net.tell(ToBrowser::Store(area(js, a[0]), some(a[1]), some(a[2])));
        js.undefined()
    };
    "cookies" => |js, _a, _e| js.str(&page().net.cookies());
    "setCookie" => |js, a, _e| { page().net.tell(ToBrowser::SetCookie(js.to_string(a[0]))); js.undefined() };
    "moved" => |js, a, _e| {
        let (p, to) = (page(), js.to_string(a[0]));
        if let Ok(u) = Url::parse(&to) { p.url = u; }
        p.net.tell(ToBrowser::Moved(to, js.to_bool(a[1])));
        js.undefined()
    };
    "travel" => |js, a, _e| { page().net.tell(ToBrowser::Travel(js.to_num(a[0]) as i32)); js.undefined() };
    "copy" => |js, a, _e| { page().net.tell(ToBrowser::Copy(js.to_string(a[0]))); js.undefined() };
    "socketOpen" => |js, a, _e| {
        let list = js.to_string(a[2]);
        page().net.tell(ToBrowser::SocketOpen { id: page().net.id(js.to_num(a[0]) as u32), url: js.to_string(a[1]), protocols: list.split(',').filter(|s| !s.is_empty()).map(Into::into).collect() });
        js.undefined()
    };
    "socketSend" => |js, a, _e| {
        let (id, text) = (page().net.id(js.to_num(a[0]) as u32), js.to_bool(a[2]));
        let m = ToBrowser::SocketSend(id, text);
        if text { page().net.send(m, js.to_string(a[1]).as_bytes()) } else { page().net.send(m, unsafe { js.view::<u8>(a[1]) }) }
        js.undefined()
    };
    "socketClose" => |js, a, _e| {
        let code = (!js.is_nullish(a[1])).then(|| js.to_num(a[1]) as u16);
        page().net.tell(ToBrowser::SocketClose(page().net.id(js.to_num(a[0]) as u32), code, js.to_string(a[2])));
        js.undefined()
    };
    "run" => |js, a, exc| {
        let mut code = js.take_bytes_utf8(a[0]).unwrap_or_else(|| js.to_string(a[0]));
        let (url, is_module) = (js.to_string(a[1]), js.to_bool(a[2]));
        if code.len() > 131_072 {
            let p = page();
            p.painter = None;
            p.canvases.rest();
            p.doc.prune_caches();
            js.pre_compile_gc();
        }
        if !is_module && let Some(rewritten) = crate::module::script(&code) {
            code = rewritten;
        }
        match js.eval_owned_allow_gc(code, &url) {
            Ok(v) => v,
            // JavaScriptCore gives up if the end of a worker is thrown again
            Err(_) if page().ended() => js.undefined(),
            Err(e) => { unsafe { *exc = e }; js.undefined() }
        }
    };
    "module" => |js, a, exc| {
        let mut src = js.take_bytes_utf8(a[0]).unwrap_or_else(|| js.to_string(a[0]));
        if js.to_bool(a[1]) {
            src.insert_str(0, "export default ");
        }
        let res = crate::module::module(&src);
        drop(src);
        match res {
            Ok(m) => {
                let body = js.str(&m.body);
                drop(m.body);
                let deps = js.str(&m.deps.join("\n"));
                js.array(&[body, deps])
            }
            Err(e) => {
                unsafe { *exc = js.make_syntax_error(&e) };
                js.undefined()
            }
        }
    };
    "digest" => |js, a, _e| js.bytes(&crypt::hash(js.to_num(a[0]) as u32, unsafe { js.view(a[1]) }));
    "hmac" => |js, a, _e| js.bytes(&crypt::sign(js.to_num(a[0]) as u32, unsafe { js.view(a[1]) }, unsafe { js.view(a[2]) }));
    "seal" => |js, a, _e| match unsafe { crypt::gcm(js.to_bool(a[0]), js.view(a[1]), js.view(a[2]), js.view(a[3]), js.view(a[4])) } {
        Some(b) => js.bytes(&b),
        None => js.null(),
    };
    "derive" => |js, a, _e| match unsafe { crypt::derive(js.to_num(a[0]) as u32, js.view(a[1]), js.view(a[2]), js.view(a[3]), js.to_num(a[4]) as u32, js.to_num(a[5]) as usize) } {
        Some(b) => js.bytes(&b),
        None => js.null(),
    };
    "utf8" => |js, a, _e| js.bytes(js.to_string(a[0]).as_bytes());
    "fromUtf8" => |js, a, _e| js.str(&String::from_utf8_lossy(unsafe { js.view::<u8>(a[0]) }));
    "decode" => |js, a, _e| {
        let b: &mut [u8] = unsafe { js.view(a[0]) };
        let Some(enc) = encoding_rs::Encoding::for_label(js.to_string(a[1]).as_bytes()) else { return js.null() };
        let (s, bad) = enc.decode_without_bom_handling(b);
        if bad && js.to_bool(a[2]) { js.null() } else { js.str(&s) }
    };
    "lib" => |js, a, _e| match js.to_string(a[0]).as_str() {
        "crypto" => js.eval(include_str!("crypto.js"), "vein:crypto").unwrap_or_else(|e| { eprintln!("vein: {}", js.to_string(e)); js.undefined() }),
        "media" => js.eval(include_str!("media.js"), "vein:media").unwrap_or_else(|e| { eprintln!("vein: {}", js.to_string(e)); js.undefined() }),
        "canvas" => js.eval(include_str!("canvas.js"), "vein:canvas").unwrap_or_else(|e| { eprintln!("vein: {}", js.to_string(e)); js.undefined() }),
        "messages" => js.eval(include_str!("messages.js"), "vein:messages").unwrap_or_else(|e| { eprintln!("vein: {}", js.to_string(e)); js.undefined() }),
        "animate" => js.eval(include_str!("animate.js"), "vein:animate").unwrap_or(js.undefined()),
        "streams" => js.eval(include_str!("streams.js"), "vein:streams").unwrap_or(js.undefined()),
        _ => js.undefined(),
    };
    // The parts of a color, 0 to 255 and the opacity, and how it is written
    "color" => |js, a, _e| match page().doc.parse_color(&js.to_string(a[0]), &js.to_string(a[1])) {
        Some((c, text)) => js.array(&[js.num(c[0] as f64 * 255.0), js.num(c[1] as f64 * 255.0), js.num(c[2] as f64 * 255.0), js.num(c[3] as f64), js.str(&text)]),
        None => js.null(),
    };
    "busy" => |js, _a, _e| js.bool(page().net.busy());
    // A player for an address, for bytes that are here, or for what a script appends
    "mediaNew" => |js, a, _e| {
        let (p, id) = (page(), js.to_num(a[0]) as u32);
        let from = match js.to_num(a[1]) { 0.0 => media::From::Web(js.to_string(a[2]), js.to_bool(a[3])), 1.0 => media::From::Here(unsafe { js.view::<u8>(a[2]) }.to_vec()), _ => media::From::Script };
        p.players.insert(id, (Player::new(&p.net, id, from, js.to_bool(a[4])), 0));
        js.undefined()
    };
    "mediaDo" => |js, a, _e| {
        let (all, id, v) = (&mut page().players, js.to_num(a[0]) as u32, js.to_num(a[2]));
        if js.to_num(a[1]) == 0.0 { all.remove(&id); }
        if let Some((p, node)) = all.get_mut(&id) {
            match js.to_num(a[1]) as u8 { 1 => p.play(v != 0.0), 2 => p.seek(v), 3 => p.rate(v), 4 => p.volume(v), _ => if *node != v as u32 { *node = v as u32; p.again() } }
        }
        js.undefined()
    };
    "mediaRead" => |js, a, _e| match page().players.get(&(js.to_num(a[0]) as u32)) { Some((p, _)) => js.array(&p.read().into_iter().map(|v| js.num(v)).collect::<Vec<_>>()), None => js.null() };
    "mediaPlays" => |js, a, _e| js.num(media::plays(&js.to_string(a[0])) as f64);
    "mediaPicture" => |js, a, _e| {
        let p = page();
        let Some(px) = p.players.get(&(js.to_num(a[0]) as u32)).and_then(|p| p.0.picture()) else { return js.null() };
        let (w, h) = (px.width(), px.height());
        js.array(&[js.num(p.canvases.keep(px) as f64), js.num(w as f64), js.num(h as f64)])
    };
    // Gives a video its size before there is a picture
    "mediaSize" => |js, a, _e| {
        let (p, w, h) = (page(), js.to_num(a[1]) as u16, js.to_num(a[2]) as u16);
        if w > 0 && h > 0 && let Some(n) = p.native(js.to_num(a[0])).and_then(|n| p.doc.get_node_mut(n)) {
            let same = match n.element_data().and_then(|e| e.image_data()) {
                Some(ImageData::Raster(i)) => (i.width, i.height) == (w as u32, h as u32),
                Some(ImageData::Svg(s)) => (s.tree.size().width() as u32, s.tree.size().height() as u32) == (w as u32, h as u32),
                _ => false,
            };
            if !same && let Ok(svg) = blitz_dom::node::SvgImageData::from_data(format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"/>").as_bytes(), &Default::default(), &Default::default()) {
                n.clear_image_data();
                n.set_picture(raster(Arc::new(vello_cpu::Pixmap::new(1, 1))));
                if let Some(e) = n.element_data_mut() { e.special_data = SpecialElementData::Image(Box::new(ImageData::Svg(svg))); }
                p.dirty = true;
            }
        }
        js.undefined()
    };
    // Puts controls over a video, or takes them away
    "mediaOver" => |js, a, _e| {
        let p = page();
        let px = p.canvases.picture(js.to_num(a[1]) as u32);
        if let Some(e) = p.native(js.to_num(a[0])).and_then(|n| p.doc.get_node_mut(n)).and_then(|n| n.element_data_mut()) { e.over = px.map(|px| Box::new(raster(px))); p.dirty = true; }
        js.undefined()
    };
    // What a script does with the bytes it appends
    "mediaStore" => |js, a, _e| {
        let Some((p, _)) = page().players.get(&(js.to_num(a[0]) as u32)) else { return js.null() };
        let Some(store) = &p.store else { return js.null() };
        let mut s = store.lock().unwrap();
        let (i, x, y) = (js.to_num(a[2]) as usize, js.to_num(a[3]), js.to_num(a[4]));
        let v = match js.to_num(a[1]) as u8 {
            0 => js.num(s.add() as f64),
            1 => js.bool(s.append(i, unsafe { js.view::<u8>(a[3]) })),
            2 => { s.remove(i, x, y); js.undefined() }
            3 => { s.abort(i); js.undefined() }
            4 => { s.shift(i, x); js.undefined() }
            5 => { s.end(x != 0.0); js.undefined() }
            6 => { s.set_duration(x); js.undefined() }
            7 => js.num(s.duration()),
            _ => js.array(&s.ranges((!js.is_nullish(a[2])).then_some(i)).into_iter().flat_map(|r| [js.num(r.0), js.num(r.1)]).collect::<Vec<_>>()),
        };
        drop(s);
        p.look();
        v
    };
    // Checks a font a script brought, and adds it if the last value says so
    "fontAdd" => |js, a, _e| {
        let bytes = unsafe { js.view::<u8>(a[3]) }.to_vec();
        let p = page();
        let ok = p.doc.add_font(&js.to_string(a[0]), &js.to_string(a[1]), &js.to_string(a[2]), bytes, js.to_bool(a[4]));
        if ok && js.to_bool(a[4]) { p.canvases.new_fonts(); p.dirty = true; }
        js.bool(ok)
    };
    "canvas" => |js, a, _e| {
        let p = page();
        let text = js.to_string(a[2]);
        let strings: Vec<&str> = text.split('\0').collect();
        p.canvases.news(p.net.finished());
        let fonts = p.doc.font_ctx.clone();
        p.canvases.run(js.to_num(a[0]) as u32, unsafe { js.view::<f64>(a[1]) }, &strings, &fonts);
        js.undefined()
    };
    "canvasSize" => |js, a, _e| { page().canvases.size(js.to_num(a[0]) as u32, js.to_num(a[1]) as u32, js.to_num(a[2]) as u32); js.undefined() };
    // The page may be gone when the last ones are thrown away
    "canvasFree" => |js, a, _e| { if !PAGE.get().is_null() { page().canvases.free(js.to_num(a[0]) as u32); } js.undefined() };
    "canvasShow" => |js, a, _e| {
        let p = page();
        if let (Some(node), Some(px)) = (p.native(js.to_num(a[0])), p.canvases.picture(js.to_num(a[1]) as u32)) {
            let (width, height) = (px.width() as u32, px.height() as u32);
            if let Some(n) = p.doc.get_node_mut(node) {
                if width * height > 0 { n.set_picture(raster(px)) } else if let Some(e) = n.element_data_mut() { e.special_data = SpecialElementData::Image(Box::new(ImageData::None)) }
            }
            p.dirty = true;
        }
        js.undefined()
    };
    "canvasHit" => |js, a, _e| js.bool(page().canvases.hit(js.to_num(a[0]) as u32, js.to_num(a[1]), js.to_num(a[2]), js.to_bool(a[3]), js.to_bool(a[4])));
    "canvasText" => |js, a, _e| {
        let p = page();
        p.doc.handle_messages();
        p.canvases.news(p.net.finished());
        let fonts = p.doc.font_ctx.clone();
        let v = p.canvases.measure(&js.to_string(a[0]), &js.to_string(a[1]), js.to_num(a[2]) as u8, js.to_num(a[3]) as u8, js.to_bool(a[4]), js.to_num(a[5]) as f32, js.to_num(a[6]) as f32, js.to_num(a[7]) as u8, &fonts);
        js.array(&v.map(|v| js.num(v)))
    };
    "fontOk" => |js, a, _e| js.bool(canvas::valid_font(&js.to_string(a[0])));
    "canvasGet" => |js, a, _e| {
        let [id, x, y, w, h] = [0, 1, 2, 3, 4].map(|i| js.to_num(a[i]) as i64);
        if let Some(px) = page().canvases.picture(id as u32) { canvas::read(&px, x, y, w, h, unsafe { js.view(a[5]) }); }
        js.undefined()
    };
    "canvasPut" => |js, a, _e| {
        let [id, wide] = [0, 1].map(|i| js.to_num(a[i]) as usize);
        let [sx, sy, w, h, x, y] = [3, 4, 5, 6, 7, 8].map(|i| js.to_num(a[i]) as i64);
        if let Some(px) = page().canvases.pixels(id as u32) { canvas::write(px, unsafe { js.view(a[2]) }, wide, [sx, sy, w, h, x, y]); }
        js.undefined()
    };
    "canvasCopy" => |js, a, _e| {
        let [to, from] = [0, 1].map(|i| js.to_num(a[i]) as u32);
        page().canvases.copy(to, from, [2, 3, 4, 5].map(|i| js.to_num(a[i])), [6, 7].map(|i| js.to_num(a[i]) as u32), js.to_bool(a[8]), js.to_bool(a[9]));
        js.undefined()
    };
    "canvasFile" => |js, a, _e| js.bytes(&page().canvases.picture(js.to_num(a[0]) as u32).and_then(|p| canvas::encode(&p, js.to_num(a[1]))).unwrap_or_default());
    "canvasDecode" => |js, a, _e| match canvas::decode(unsafe { js.view(a[1]) }) {
        Some(px) => { let size = [px.width(), px.height()]; page().canvases.put(js.to_num(a[0]) as u32, px); js.array(&size.map(|v| js.num(v as f64))) }
        None => js.null(),
    };
    // Copies the picture of an `<img>`
    "canvasImage" => |js, a, _e| {
        let p = page();
        let Some(node) = p.native(js.to_num(a[1])) else { return js.null() };
        let px = match p.doc.get_node(node).and_then(|n| n.element_data()).and_then(|e| e.image_data()) {
            Some(ImageData::Raster(i)) => canvas::pixmap(i.width, i.height, i.data.data().to_vec()),
            Some(ImageData::Svg(s)) => canvas::svg(s),
            _ => None,
        };
        match px { Some(px) => { let size = [px.width(), px.height()]; p.canvases.put(js.to_num(a[0]) as u32, px); js.array(&size.map(|v| js.num(v as f64))) } None => js.null() }
    };
    "finished" => |js, _a, _e| js.num(page().net.finished() as f64);
    // For each `<img>`: its width and height, or 0 while it is on its way and -1 if it did not come
    "images" => |js, a, _e| {
        let p = page();
        p.doc.handle_messages();
        let (ids, out) = (unsafe { js.view::<i32>(a[0]) }, unsafe { js.view::<f64>(a[1]) });
        let none = if p.net.busy() { 0.0 } else { -1.0 };
        for (i, id) in ids.iter().enumerate() {
            let elem = p.native(*id as f64).and_then(|n| p.doc.get_node(n)).and_then(|n| n.element_data());
            let v = match elem {
                Some(e) if matches!(e.special_data, SpecialElementData::Stylesheet(_)) => [1.0, 1.0],
                Some(e) => match e.image_data() {
                    Some(ImageData::Raster(r)) => [r.width as f64, r.height as f64],
                    Some(ImageData::Svg(s)) => { let z = s.tree.size(); [z.width() as f64, z.height() as f64] }
                    _ => [none, none],
                },
                None => [none, none],
            };
            out[i * 2..i * 2 + 2].copy_from_slice(&v);
        }
        js.undefined()
    };
    "random" => |js, a, _e| { let _ = getrandom::fill(unsafe { js.view::<u8>(a[0]) }); js.undefined() };
    "htmldda" => |js, a, _e| { js.mark_htmldda(a[0]); a[0] };
}

impl Page {
    pub fn id_of(&self, n: NodeId) -> Option<usize> {
        self.ids.iter().position(|x| *x == Some(n))
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        if PAGE.get() == self as *mut Page {
            PAGE.set(null_mut());
        }
        if let Some(s) = self.js.take() {
            unsafe { s.js.release() }
        }
    }
}

/// Passes what the user does on to the page's scripts.
struct ToScripts(Script);
impl EventHandler for ToScripts {
    fn handle_event(&mut self, _: &[NodeId], e: &mut DomEvent, _: &mut dyn blitz_dom::Document, state: &mut EventState) {
        use DomEventData as D;
        let (s, js) = (self.0, self.0.js);
        let id = js.num(page().id_of(e.target).unwrap_or(0) as f64);
        let o = js.object();
        let flags = |m: &Modifiers| for (k, f) in [("ctrlKey", Modifiers::CONTROL), ("shiftKey", Modifiers::SHIFT), ("altKey", Modifiers::ALT), ("metaKey", Modifiers::META)] { js.set(o, k, js.bool(m.contains(f))); };
        let name = e.name();
        let ok = match &e.data {
            D::PointerMove(p) | D::PointerDown(p) | D::PointerUp(p) | D::MouseMove(p) | D::MouseDown(p) | D::MouseUp(p) | D::Click(p) | D::DoubleClick(p) | D::ContextMenu(p) => {
                flags(&p.mods);
                for (k, v) in [("clientX", p.client_x() as f64), ("clientY", p.client_y() as f64), ("screenX", p.screen_x() as f64), ("screenY", p.screen_y() as f64), ("button", p.button as u8 as f64), ("buttons", p.buttons.bits() as f64), ("detail", 1.0)] { js.set(o, k, js.num(v)); }
                let ok = js.to_bool(s.hook("input", &[js.str(name), id, o]));
                // The script side follows links, ticks boxes and sends forms, so the native side must not do it again
                ok && !matches!(e.data, D::Click(_))
            }
            D::Wheel(w) => {
                flags(&w.mods);
                let (x, y) = w.delta.to_pixels(20.0);
                for (k, v) in [("clientX", w.client_x() as f64), ("clientY", w.client_y() as f64), ("deltaX", -x), ("deltaY", -y)] { js.set(o, k, js.num(v)); }
                js.to_bool(s.hook("input", &[js.str(name), id, o]))
            }
            D::KeyDown(k) | D::KeyUp(k) => {
                flags(&k.modifiers);
                js.set(o, "key", js.str(&k.key.to_string()));
                js.set(o, "code", js.str(&k.code.to_string()));
                js.set(o, "repeat", js.bool(k.is_auto_repeating));
                js.set(o, "isComposing", js.bool(k.is_composing));
                let old = match &k.key {
                    Key::Character(c) => c.chars().next().map_or(0, |c| c.to_ascii_uppercase() as u32),
                    Key::Named(n) => match n { NamedKey::Enter => 13, NamedKey::Tab => 9, NamedKey::Escape => 27, NamedKey::Backspace => 8, NamedKey::Delete => 46, NamedKey::ArrowLeft => 37, NamedKey::ArrowUp => 38, NamedKey::ArrowRight => 39, NamedKey::ArrowDown => 40, NamedKey::Home => 36, NamedKey::End => 35, NamedKey::PageUp => 33, NamedKey::PageDown => 34, NamedKey::Shift => 16, NamedKey::Control => 17, NamedKey::Alt => 18, NamedKey::Meta => 91, _ => 0 },
                };
                js.set(o, "keyCode", js.num(old as f64));
                js.set(o, "which", js.num(old as f64));
                js.to_bool(s.hook("input", &[js.str(name), id, o]))
            }
            D::AnimationStart(a) | D::AnimationIteration(a) | D::AnimationEnd(a) | D::AnimationCancel(a) => {
                js.set(o, "animationName", js.str(&a.animation_name.to_string()));
                js.set(o, "elapsedTime", js.num(a.elapsed_time as f64));
                js.to_bool(s.hook("told", &[js.str(name), id, o]))
            }
            D::TransitionRun(t) | D::TransitionStart(t) | D::TransitionEnd(t) | D::TransitionCancel(t) => {
                js.set(o, "propertyName", js.str(&t.property_name.to_string()));
                js.set(o, "elapsedTime", js.num(t.elapsed_time as f64));
                js.to_bool(s.hook("told", &[js.str(name), id, o]))
            }
            D::Input(i) => { s.hook("typed", &[id, js.str(&i.value)]); true }
            D::Scroll(_) => { s.hook("changed", &[js.str("scroll")]); true }
            _ => return,
        };
        if !ok {
            state.prevent_default();
        }
        page().flush();
    }
}

impl blitz_dom::Document for Page {
    fn inner(&self) -> DocGuard<'_> {
        DocGuard::Ref(&self.doc)
    }
    fn inner_mut(&mut self) -> DocGuardMut<'_> {
        DocGuardMut::Ref(&mut self.doc)
    }
    fn handle_ui_event(&mut self, e: UiEvent) {
        PAGE.set(self);
        match self.js {
            Some(s) => EventDriver::new(self, ToScripts(s)).handle_ui_event(e),
            None => EventDriver::new(self, NoopEventHandler).handle_ui_event(e),
        }
    }
    fn poll(&mut self, _: Option<std::task::Context<'_>>) -> bool {
        PAGE.set(self);
        if !self.doc.has_pending_events() {
            return false;
        }
        match self.js {
            Some(s) => EventDriver::new(self, ToScripts(s)).flush_pending_events(),
            None => EventDriver::new(self, NoopEventHandler).flush_pending_events(),
        }
        true
    }
}
