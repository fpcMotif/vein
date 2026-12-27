//! One page: the native tree with its styles and layout, and the JavaScript heap that owns the DOM.
use crate::jsc::{Ctx, Js, Obj, Val};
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
    dirty: bool,
    seen: usize,
    quiet: bool,
    loaded: bool,
    /// Where a script or a click wants to go, with the form data to send
    pub leave: Option<(String, Option<String>, How)>,
}
#[derive(Clone, Copy)]
pub struct Script {
    pub js: Js,
    hooks: Obj,
}

/// JavaScript with the DOM loaded, made before the page is there
struct Ready(Script);
// JavaScriptCore locks its heap, so it may move between threads that do not use it at the same time
unsafe impl Send for Ready {}

pub struct Early(JoinHandle<Ready>);
impl Early {
    pub fn start() -> Self {
        Early(std::thread::Builder::new().stack_size(8 << 20).spawn(|| Ready(prepare(None))).expect("a thread"))
    }
}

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
    match worker { Some(stop) => js.stop_when(stop), None => js.limit(5.0) }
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
    pub fn build(url: &str, kind: &str, bytes: &[u8], net: Arc<Link>, inbox: Receiver<Heard>, early: Option<Early>, fonts: FontContext, view: View, quiet: bool) -> Result<Box<Page>, String> {
        LazyLock::force(&START);
        let url = Url::parse(url).map_err(|e| e.to_string())?;
        let html = decode(bytes, kind);
        let html = if kind.starts_with("text/plain") || kind.contains("json") { format!("<pre>{}", html.replace('&', "&amp;").replace('<', "&lt;")) } else { html };
        // Without scripts, `<noscript>` is part of the page
        SCRIPTS.store(early.is_some(), Relaxed);
        let sheet = if early.is_some() { UserAgentStylesheet::default_sheet() } else { UserAgentStylesheet::parse(&DEFAULT_CSS.replace("noscript { display: none !important; }", "")) };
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
        let mut p = Box::new(Page { doc, js: None, net, canvases: Canvases::default(), players: HashMap::new(), url, view: (0, 0), inbox, stop: None, later: vec![], held: VecDeque::new(), painter: None, filters: false, early, ids: vec![None], names: vec![], dirty: true, seen: 0, quiet, loaded: false, leave: None });
        PAGE.set(&mut *p);
        // A page without scripts never starts JavaScript
        if p.early.is_some() && has_script(&html) {
            p.start_scripts();
        }
        Ok(p)
    }

    /// The page of a worker has nothing to show. It is there for the fonts and colors that a canvas needs.
    pub fn worker(job: &worker::Job, net: Arc<Link>, inbox: Receiver<Heard>, stop: Arc<AtomicBool>, fonts: FontContext, quiet: bool) -> Result<Box<Page>, String> {
        let view = View { width: 0, height: 0, scale: 1.0, dark: false };
        let mut p = Page::build(&job.url, "text/html", b"", net, inbox, None, fonts, view, quiet)?;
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
            match self.step(frame) {
                Some(d) if d.is_zero() => {}
                d => {
                    if !self.loaded && self.ready() { self.fire_load(); continue; }
                    return d.map(|d| d.max(Duration::from_micros(500)));
                }
            }
            if Instant::now() > end { return Some(Duration::ZERO); }
            frame = false;
        }
    }
    fn notice_size(&mut self) {
        let size = self.doc.viewport().window_size;
        if self.view != size {
            if self.view != (0, 0) && let Some(s) = self.js { s.hook("changed", &[s.js.str("resize")]); }
            self.view = size;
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
                let js = s.js; s.hook("reply", &[js.num(id as f64), js.num(status as f64), js.str(&url), js.str(&headers), js.bytes(&body)]); }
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
            (ToPage::View(v), _) => { self.doc.set_viewport(viewport(v)); self.dirty = true; }
            (m, _) => self.held.push_back(m),
        }
    }

    /// Gives back memory that a page which nobody looks at, or that has come to rest, does not need.
    pub fn rest(&mut self, hidden: bool) {
        unsafe extern "C" {
            fn mi_collect(force: bool);
        }
        if hidden {
            self.painter = None;
        }
        if let Some(s) = self.js {
            s.js.tidy();
        }
        unsafe { mi_collect(true) };
    }

    /// Draws the page as it is now into `px`, which has the size of the window.
    pub fn frame(&mut self, px: &mut [u8]) {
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
        let (w, h) = self.doc.viewport().window_size;
        self.paint(px, w, h);
    }
    fn paint(&mut self, px: &mut [u8], w: u32, h: u32) {
        if !matches!(self.painter, Some((_, x, y)) if (x, y) == (w, h)) {
            self.painter = Some((if self.filters { VelloCpuImageRenderer::single(w, h) } else { VelloCpuImageRenderer::new(w, h) }, w, h));
        }
        let (doc, (p, ..)) = (&mut self.doc, self.painter.as_mut().unwrap());
        p.reset();
        p.render(
            |scene| {
                scene.fill(Fill::NonZero, Default::default(), WHITE, Default::default(), &Rect::new(0.0, 0.0, w as f64, h as f64), Default::default());
                blitz_paint::paint_scene(scene, doc, 1.0, w, h, 0, 0);
            },
            px,
        );
        if p.filters_missed() {
            (self.filters, self.painter) = (true, None);
            self.paint(px, w, h);
        }
    }

    pub fn start_scripts(&mut self) -> Script {
        if let Some(s) = self.js {
            return s;
        }
        let s = self.early.take().and_then(|t| t.0.join().ok()).map_or_else(|| prepare(None), |r| r.0);
        let js = s.js;
        self.js = Some(s);
        let root = self.doc.root_node().id;
        self.ids = vec![None, Some(root)];
        let tree = Writer::write(&self.doc, root, Some(&mut self.ids), js);
        let url = js.str(self.url.as_str());
        s.hook("open", &[url, tree]);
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

    /// Runs one step of the page. Returns how long it can sleep, or `None` when it has nothing left to do.
    pub fn step(&mut self, frame: bool) -> Option<Duration> {
        let Some(s) = self.js else { return self.net.busy().then_some(Duration::from_millis(100)) };
        let wait = s.js.to_num(s.hook("tick", &[s.js.num(self.now()), s.js.bool(frame)]));
        if wait == 0.0 {
            return Some(Duration::ZERO);
        }
        let busy = s.js.to_num(s.hook("busy", &[])) > 0.0 || self.net.busy();
        match (wait, busy) {
            // Whatever arrives ends the sleep
            (w, true) if w < 0.0 => Some(Duration::from_millis(100)),
            (w, false) if w < 0.0 => None,
            (w, _) => Some(Duration::from_secs_f64(w / 1000.0)),
        }
    }

    /// Waits for scripts, style sheets, images and short timers. A page that never rests is left after `limit`.
    /// With `draw`, styles and layout are done too, along with the images they ask for.
    pub fn settle(&mut self, limit: Duration, draw: bool) {
        let end = Instant::now() + limit;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.leave.is_some() {
                break;
            }
            self.hear(None);
            match self.step(true) {
                Some(d) if d.is_zero() => continue,
                Some(d) if d <= Duration::from_millis(500) || !self.loaded => {
                    if !self.loaded && self.ready() { self.fire_load(); continue; }
                    self.hear(Some(d.min(left).max(Duration::from_micros(100))));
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
        !self.net.busy() && self.js.is_none_or(|s| s.js.to_num(s.hook("busy", &[])) == 0.0 && s.js.to_bool(s.js.eval("document.readyState !== 'loading'", "vein").unwrap_or(s.js.undefined())))
    }
    fn fire_load(&mut self) {
        self.loaded = true;
        if let Some(s) = self.js {
            s.hook("loaded", &[]);
        }
    }

    /// Runs some code and waits for the promise it returns, if it does.
    pub fn eval(&mut self, code: &str, limit: Duration) -> Result<String, String> {
        let s = self.start_scripts();
        let v = match s.js.eval(code, "eval") {
            Ok(v) => s.hook("waitFor", &[v]),
            Err(e) => return Err(s.js.to_string(s.hook("show", &[e]))),
        };
        let (o, end) = (v as Obj, Instant::now() + limit);
        s.js.protect(v);
        while !s.js.to_bool(s.js.get(o, "done")) {
            if Instant::now() > end { return Err("the promise did not settle in time".into()); }
            self.hear(None);
            let d = self.step(true).unwrap_or(Duration::from_millis(100)).min(Duration::from_millis(100));
            if !d.is_zero() { self.hear(Some(d)); }
        }
        let text = s.js.to_string(s.hook("show", &[s.js.get(o, "value")]));
        if s.js.to_bool(s.js.get(o, "ok")) { Ok(text) } else { Err(text) }
    }
    pub fn html(&mut self) -> String {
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
        let tall = (self.doc.root_element().final_layout().size.height as f64 * scale) as u32;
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
                    let want: Vec<NodeId> = ops[i + 3..i + 3 + n]
                        .iter()
                        .filter_map(|k| ids[*k as usize].filter(|id| m.doc.get_node(*id).is_some()))
                        .collect();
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
    if new.is_empty() {
        for n in old {
            m.remove_node(*n);
        }
        return;
    }
    let after = (z > 0).then(|| have[have.len() - z]);
    // Every live NodeId in Blitz's SlotMap has a unique 32-bit slot index (`as_u64() as u32`).
    let mut old_stack = [0u32; 32];
    let mut new_stack = [0u32; 32];
    let mut stay_stack = [0u8; 32];
    let mut keep_stack = [0u8; 32];
    let (mut old_heap, mut new_heap, mut stay_heap, mut keep_heap);
    let old_ids: &mut [u32] = if old.len() <= 32 {
        &mut old_stack[..old.len()]
    } else {
        old_heap = vec![0u32; old.len()];
        &mut old_heap
    };
    let new_ids: &mut [u32] = if new.len() <= 32 {
        &mut new_stack[..new.len()]
    } else {
        new_heap = vec![0u32; new.len()];
        &mut new_heap
    };
    let stay: &mut [u8] = if new.len() <= 32 {
        &mut stay_stack[..new.len()]
    } else {
        stay_heap = vec![0u8; new.len()];
        &mut stay_heap
    };
    let keep: &mut [u8] = if old.len() <= 32 {
        &mut keep_stack[..old.len()]
    } else {
        keep_heap = vec![0u8; old.len()];
        &mut keep_heap
    };
    for (dst, id) in old_ids.iter_mut().zip(old) {
        *dst = id.as_u64() as u32;
    }
    for (dst, id) in new_ids.iter_mut().zip(new) {
        *dst = id.as_u64() as u32;
    }
    crate::veinkit::dom_reconcile(old_ids, new_ids, stay, keep);
    for (id, &kept) in old.iter().zip(keep.iter()) {
        if kept == 0 {
            m.remove_node(*id);
        }
    }
    // Put the others in, from the back, a run at a time
    let (mut end, mut next) = (new.len(), after);
    while end > 0 {
        if stay[end - 1] != 0 {
            next = Some(new[end - 1]);
            end -= 1;
            continue;
        }
        let from = (0..end).rev().find(|i| stay[*i] != 0).map_or(0, |i| i + 1);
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
        const NATIVE: &[(&str, crate::jsc::Native)] = &[$(($name, {
            unsafe extern "C" fn f(c: Ctx, _: Obj, _: Obj, n: usize, a: *const Val, exc: *mut Val) -> Val {
                let $js = Js(c);
                // Arguments that were left out are undefined
                let mut all = [std::ptr::null(); 12];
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
fn idna_host(host: &str) -> Option<String> {
    if host.is_empty() || host.is_ascii() || host.starts_with('[') {
        return Some(host.to_string());
    }
    crate::veinkit::idna_to_ascii(host).filter(|s| !s.is_empty())
}
fn idna_url(raw: &str, base_special: bool, base_is_file: bool) -> Option<String> {
    if raw.is_ascii() {
        return Some(raw.to_string());
    }
    let s = raw.trim_matches(|c: char| c <= ' ');
    let scheme_end = s.find(':').filter(|&i| {
        i > 0
            && s.as_bytes()[0].is_ascii_alphabetic()
            && s.as_bytes()[..i].iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    });
    let (special, is_file, after_scheme) = match scheme_end {
        Some(i) => {
            let sc = &s[..i];
            let f = sc.eq_ignore_ascii_case("file");
            let sp = f
                || sc.eq_ignore_ascii_case("http")
                || sc.eq_ignore_ascii_case("https")
                || sc.eq_ignore_ascii_case("ws")
                || sc.eq_ignore_ascii_case("wss")
                || sc.eq_ignore_ascii_case("ftp");
            (sp, f, i + 1)
        }
        None => (base_special, base_is_file, 0),
    };
    let rest = &s[after_scheme..];
    let is_slash = |c: u8| c == b'/' || (special && c == b'\\');
    let max_slashes = if special && !is_file { usize::MAX } else { 2 };
    let slashes = rest.bytes().take_while(|&b| is_slash(b)).take(max_slashes).count();
    let has_auth = if scheme_end.is_some() {
        if special { !is_file || slashes == 2 } else { slashes == 2 }
    } else {
        slashes == 2 || (special && !is_file && slashes >= 2)
    };
    if !has_auth || (scheme_end.is_some() && special && slashes == 0 && base_special) {
        return Some(raw.to_string());
    }
    let auth_start = after_scheme + slashes;
    let auth_tail = &s[auth_start..];
    let auth_len = auth_tail
        .find(|c: char| c == '/' || c == '?' || c == '#' || (special && c == '\\'))
        .unwrap_or(auth_tail.len());
    let auth = &auth_tail[..auth_len];
    let hp_off = auth.rfind('@').map_or(0, |i| i + 1);
    let hp = &auth[hp_off..];
    if hp.starts_with('[') {
        return Some(raw.to_string());
    }
    let host_len = hp.find(':').unwrap_or(hp.len());
    let host = &hp[..host_len];
    if host.is_ascii() {
        return Some(raw.to_string());
    }
    let ascii = idna_host(host)?;
    let host_abs_start = auth_start + hp_off;
    let host_abs_end = host_abs_start + host_len;
    let mut out = String::with_capacity(s.len() + ascii.len());
    out.push_str(&s[..host_abs_start]);
    out.push_str(&ascii);
    out.push_str(&s[host_abs_end..]);
    Some(out)
}
fn parse_url(u: &str, b: &str) -> Option<Url> {
    if b.is_empty() {
        Url::parse(&idna_url(u, false, false)?).ok()
    } else {
        let base = Url::parse(&idna_url(b, false, false)?).ok()?;
        let is_file = base.scheme() == "file";
        let sp = is_file || matches!(base.scheme(), "http" | "https" | "ws" | "wss" | "ftp");
        base.join(&idna_url(u, sp, is_file)?).ok()
    }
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
            let (o, r) = (p.doc.viewport_scroll(), p.doc.root_element().final_layout().size);
            let v = p.doc.viewport();
            let max = |all: f32, win: u32| (all as f64 - win as f64 / v.scale() as f64).max(0.0);
            let to = blitz_dom::Point { x: pick(x, o.x).clamp(0.0, max(r.width, v.window_size.0)), y: pick(y, o.y).clamp(0.0, max(r.height, v.window_size.1)) };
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
        parse_url(&u, &b).map_or(js.null(), |u| url_parts(js, &u))
    };
    "urlSet" => |js, a, _e| {
        let Some(mut u) = parse_url(&js.to_string(a[0]), "") else { return js.null() };
        let v = js.to_string(a[2]);
        let tail = |c: char| { let t = v.strip_prefix(c).unwrap_or(&v); (!t.is_empty()).then_some(t) };
        match js.to_string(a[1]).as_str() {
            "href" => match parse_url(&v, "") { Some(n) => u = n, None => return js.null() },
            "protocol" => { let _ = u.set_scheme(v.trim_end_matches(':')); }
            "username" => { let _ = u.set_username(&v); }
            "password" => { let _ = u.set_password((!v.is_empty()).then_some(v.as_str())); }
            "host" => {
                let (h, p) = v.split_once(':').unwrap_or((&v, ""));
                if let Some(ah) = idna_host(h) {
                    let _ = u.set_host(Some(&ah));
                    if let Ok(p) = p.parse() { let _ = u.set_port(Some(p)); }
                }
            }
            "hostname" => if let Some(ah) = idna_host(&v) { let _ = u.set_host(Some(&ah)); },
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
        p.net.send(ToBrowser::Fetch { id: p.net.id(js.to_num(a[0]) as u32), url: js.to_string(a[1]), method: js.to_string(a[2]), headers: js.to_string(a[3]), body: body.is_some(), cors: js.to_bool(a[5]) }, body.unwrap_or(&[]));
        js.undefined()
    };
    // Asks and waits, and gives the same as an answer to `fetch`
    "fetchNow" => |js, a, _e| {
        const WAITS: u32 = (1 << worker::LANE) - 1;
        let p = page();
        let body = (!js.is_nullish(a[3])).then(|| &*unsafe { js.view::<u8>(a[3]) });
        p.net.send(ToBrowser::Fetch { id: p.net.id(WAITS), url: js.to_string(a[0]), method: js.to_string(a[1]), headers: js.to_string(a[2]), body: body.is_some(), cors: js.to_bool(a[4]) }, body.unwrap_or(&[]));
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
            1.0 => page().net.tell(ToBrowser::Go(to, form, How::NewTab)),
            2.0 => page().leave = Some((to, form, How::Replace)),
            _ => page().leave = Some((to, form, How::Step)),
        }
        js.undefined()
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
        let (code, url) = (js.to_string(a[0]), js.to_string(a[1]));
        let new = crate::veinkit::js_script(&code);
        match js.eval(new.as_deref().unwrap_or(&code), &url) {
            Ok(v) => v,
            // JavaScriptCore gives up if the end of a worker is thrown again
            Err(_) if !PAGE.get().is_null() && page().ended() => js.undefined(),
            Err(e) => { unsafe { *exc = e }; js.undefined() }
        }
    };
    "module" => |js, a, exc| match crate::veinkit::js_module(&js.to_string(a[0])) {
        Ok(m) => {
            let url = if js.is_nullish(a[1]) { "vein:module".into() } else { js.to_string(a[1]) };
            match js.eval(&m.body, &url) {
                Ok(_) => js.array(&[js.str(&m.body), js.str(&m.deps.join("\n"))]),
                Err(_) if !PAGE.get().is_null() && page().ended() => js.undefined(),
                Err(e) => { unsafe { *exc = e }; js.undefined() }
            }
        }
        Err(e) => {
            let code = format!("new SyntaxError({e:?})");
            unsafe { *exc = js.eval(&code, "vein").unwrap_or(js.undefined()) };
            js.undefined()
        }
    };
    "digest" => |js, a, _e| {
        let kind = js.to_num(a[0]) as u32;
        let len = match kind {
            1 => 20,
            2 | 6 | 7 => 32,
            3 => 48,
            4 | 5 => 64,
            _ => return js.null(),
        };
        let (val, dst) = js.make_bytes(len);
        match crate::veinkit::hash_into(kind, unsafe { js.view(a[1]) }, dst) {
            Some(_) => val,
            None => js.null(),
        }
    };
    "hmac" => |js, a, _e| {
        let kind = js.to_num(a[0]) as u32;
        let len = match kind {
            1 => 20,
            2 => 32,
            3 => 48,
            4 => 64,
            _ => return js.null(),
        };
        let (val, dst) = js.make_bytes(len);
        match crate::veinkit::hmac_into(kind, unsafe { js.view(a[1]) }, unsafe { js.view(a[2]) }, dst) {
            Some(_) => val,
            None => js.null(),
        }
    };
    "seal" => |js, a, _e| {
        let seal = js.to_bool(a[0]);
        let key: &[u8] = unsafe { js.view(a[1]) };
        let iv: &[u8] = unsafe { js.view(a[2]) };
        let aad: &[u8] = unsafe { js.view(a[3]) };
        let data: &[u8] = unsafe { js.view(a[4]) };
        let Some(out_len) = (if seal { data.len().checked_add(16) } else { data.len().checked_sub(16) }) else {
            return js.null();
        };
        let (arr, out) = js.make_bytes(out_len);
        if crate::veinkit::aes_gcm_into(seal, key, iv, aad, data, out) == Some(out_len) {
            arr
        } else {
            js.null()
        }
    };
    "derive" => |js, a, _e| match crate::veinkit::derive(js.to_num(a[0]) as u32, unsafe { js.view(a[1]) }, unsafe { js.view(a[2]) }, unsafe { js.view(a[3]) }, js.to_num(a[4]) as u32, js.to_num(a[5]) as usize) {
        Some(b) => js.bytes(&b),
        None => js.null(),
    };
    "ed25519Pub" => |js, a, _e| match crate::veinkit::ed25519_public(unsafe { js.view(a[0]) }) {
        Some(b) => js.bytes(&b),
        None => js.null(),
    };
    "ed25519Sign" => |js, a, _e| match crate::veinkit::ed25519_sign(unsafe { js.view(a[0]) }, unsafe { js.view(a[1]) }) {
        Some(b) => js.bytes(&b),
        None => js.null(),
    };
    "ed25519Verify" => |js, a, _e| js.bool(crate::veinkit::ed25519_verify(unsafe { js.view(a[0]) }, unsafe { js.view(a[1]) }, unsafe { js.view(a[2]) }));
    "x25519Pub" => |js, a, _e| match crate::veinkit::x25519_public(unsafe { js.view(a[0]) }) {
        Some(b) => js.bytes(&b),
        None => js.null(),
    };
    "x25519Shared" => |js, a, _e| match crate::veinkit::x25519_shared(unsafe { js.view(a[0]) }, unsafe { js.view(a[1]) }) {
        Some(b) => js.bytes(&b),
        None => js.null(),
    };
    "compress" => |js, a, _e| match crate::veinkit::compress(js.to_num(a[0]) as u32, -1, unsafe { js.view(a[1]) }) {
        Some(b) => js.bytes(&b),
        None => js.null(),
    };
    "decompress" => |js, a, _e| match crate::veinkit::decompress(js.to_num(a[0]) as u32, 0, unsafe { js.view(a[1]) }) {
        Some(b) => js.bytes(&b),
        None => js.null(),
    };
    "btoa" => |js, a, _e| js.with_utf16(a[0], |u16s| {
        thread_local!(static BTOA_IN: Cell<Vec<u8>> = const { Cell::new(Vec::new()) });
        let n = u16s.len();
        let enc_len = crate::veinkit::base64_encoded_len(n, true);
        if n <= 512 {
            let mut stack = [0u8; 512];
            if crate::veinkit::u16_pack_latin1(u16s, &mut stack[..n]).is_none() {
                return js.null();
            }
            return js
                .make_ascii_str_with(enc_len, |dst| {
                    crate::veinkit::base64_encode_into(&stack[..n], false, true, dst)
                })
                .unwrap_or_else(|| js.null());
        }
        let mut buf = BTOA_IN.take();
        if buf.len() < n {
            buf.resize(n, 0);
        }
        let res = if crate::veinkit::u16_pack_latin1(u16s, &mut buf[..n]).is_some() {
            js.make_ascii_str_with(enc_len, |dst| {
                crate::veinkit::base64_encode_into(&buf[..n], false, true, dst)
            })
            .unwrap_or_else(|| js.null())
        } else {
            js.null()
        };
        if buf.capacity() <= (8 << 20) {
            BTOA_IN.set(buf);
        }
        res
    });
    "atob" => |js, a, _e| js.with_utf16(a[0], |u16s| {
        thread_local! {
            static ATOB_SCRATCH: Cell<Vec<u8>> = const { Cell::new(Vec::new()) };
            static ATOB_OUT: Cell<Vec<u8>> = const { Cell::new(Vec::new()) };
        }
        let n_chars = u16s.len();
        let max_len = crate::veinkit::base64_max_decoded_len(n_chars);
        if n_chars <= 512 {
            let mut scratch = [0u8; 512];
            let mut stack = [0u8; 387];
            return match crate::veinkit::base64_decode_u16(u16s, crate::veinkit::BASE64_ATOB, &mut scratch[..n_chars], &mut stack[..max_len]) {
                Some(n) => js.latin1_str(&stack[..n]),
                None => js.null(),
            };
        }
        let mut scratch = ATOB_SCRATCH.take();
        if scratch.len() < n_chars {
            scratch.resize(n_chars, 0);
        }
        let mut out = ATOB_OUT.take();
        if out.len() < max_len {
            out.resize(max_len, 0);
        }
        let res = match crate::veinkit::base64_decode_u16(u16s, crate::veinkit::BASE64_ATOB, &mut scratch[..n_chars], &mut out[..max_len]) {
            Some(n) => js.latin1_str(&out[..n]),
            None => js.null(),
        };
        if scratch.capacity() <= (8 << 20) {
            ATOB_SCRATCH.set(scratch);
        }
        if out.capacity() <= (8 << 20) {
            ATOB_OUT.set(out);
        }
        res
    });
    "utf8" => |js, a, _e| js.utf8_bytes(a[0]);
    "fromUtf8" => |js, a, _e| js.str_from_utf8_bytes(unsafe { js.view::<u8>(a[0]) });
    "encoding" => |js, a, _e| {
        let s = js.to_string(a[0]);
        let t = s.trim_matches(['\t', '\n', '\x0c', '\r', ' ']);
        match encoding_rs::Encoding::for_label_no_replacement(t.as_bytes()) {
            Some(enc) => js.str(&enc.name().to_ascii_lowercase()),
            None => js.null(),
        }
    };
    "decode" => |js, a, _e| {
        let b: &mut [u8] = unsafe { js.view(a[0]) };
        let Some(enc) = encoding_rs::Encoding::for_label_no_replacement(js.to_string(a[1]).as_bytes()) else { return js.null() };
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
        p.players.insert(id, (Player::new(&p.net, id, from), 0));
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
        if w > 0 && h > 0 && let Some(n) = p.native(js.to_num(a[0])).and_then(|n| p.doc.get_node_mut(n)) && n.element_data().and_then(|e| e.raster_image_data()).is_none_or(|i| (i.width, i.height) != (w as u32, h as u32)) {
            n.set_picture(raster(Arc::new(vello_cpu::Pixmap::new(w, h))));
            p.dirty = true;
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
            let data = p.native(*id as f64).and_then(|n| p.doc.get_node(n)).and_then(|n| n.element_data()).and_then(|e| e.image_data());
            let v = match data {
                Some(ImageData::Raster(r)) => [r.width as f64, r.height as f64],
                Some(ImageData::Svg(s)) => { let z = s.tree.size(); [z.width() as f64, z.height() as f64] }
                _ => [none, none],
            };
            out[i * 2..i * 2 + 2].copy_from_slice(&v);
        }
        js.undefined()
    };
    "random" => |js, a, _e| { let _ = getrandom::fill(unsafe { js.view::<u8>(a[0]) }); js.undefined() };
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

#[cfg(test)]
mod tests {
    use crate::veinkit::{js_module, js_script};

    #[test]
    fn rewrites() {
        let m = js_module("import d, {a as b, c} from './x'; import * as n from 'y'; export {b, k as default}; export * from 'z'; let k = {b, q: c}; b(1); { let c = 2; c } c`t`; n.z(import.meta.url); import('w')").unwrap();
        assert_eq!(m.deps, ["./x", "y", "z"]);
        for part in [
            "{b:__d[0][\"a\"], q: __d[0][\"c\"]}",
            "(0,__d[0][\"a\"])(1)",
            "{ let c = 2; c }",
            "(0,__d[0][\"c\"])`t`",
            "__d[1].z(__meta.url)",
            "__import('w')",
            "__e(\"b\",()=>__d[0][\"a\"]);",
            "__e(\"default\",()=>k);",
            "for(const k in __d[2])",
        ] {
            assert!(m.body.contains(part), "{part}\n{}", m.body);
        }
        let m = js_module("export default function(a){return a}\nexport default_;").err();
        assert!(m.is_some());
        let m = js_module("export default function(a){return a}\nexport const {x, y: [z]} = {}, w = await 1").unwrap();
        assert!(
            m.body.starts_with("(async function")
                && m.body.contains("function __default(a){return a}")
                && m.body.contains("__e(\"z\",()=>z)"),
            "{}",
            m.body
        );
        assert!(js_module("export default class {}").unwrap().body.contains("const __default = (class {});"));
        assert_eq!(js_script("x('import');"), None);
        assert_eq!(js_script("import('a')").unwrap(), "__import('a')");
    }
}
