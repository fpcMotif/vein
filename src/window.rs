//! The browser window: a small page of Vein's own for the tabs and the toolbar, with the picture of the current page below it.
use crate::broker::{Broker, Child, Loaded, Said, Session};
use crate::wire::{HALF, How, Input, Pointer, ToBrowser, ToPage, View};
use crate::screen::{BandFrame, Below, Screen};
use blitz_dom::{BaseDocument, DocGuard, DocGuardMut, Document, DocumentConfig, EventDriver, EventHandler, FontContext, LocalName, NodeId, QualName, local_name, ns};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_shell::{BlitzApplication, BlitzShellProxy, WindowConfig, create_default_event_loop};
use blitz_traits::events::{BlitzImeEvent, BlitzPointerEvent, BlitzWheelDelta, DomEvent, DomEventData, EventState, UiEvent, UiEventData};
use blitz_traits::shell::ColorScheme;
use blitz_traits::time::Timestamp;
use keyboard_types::{Code, Key, Modifiers, NamedKey};
use reqwest::Url;
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::task::{Context, Waker};
use std::time::{Duration, Instant};
use winit_core::window::WindowAttributes;

const BAR: &str = include_str!("bar.html");
/// The process that waits for the next page ends when nobody did anything for this long
const IDLE: Duration = Duration::from_secs(20);
/// A tab nobody looked at for this long goes to sleep
const NAP: Duration = Duration::from_secs(300);
/// How many lines the console of a tab keeps
const LINES: usize = 500;
const KINDS: [&str; 4] = ["log", "warning", "error", "answer"];
type Wake = Arc<Mutex<Option<Waker>>>;

struct Entry {
    url: Url,
    /// The page that made this step. Steps of the page that is still open need no loading
    page: u64,
}
struct Tab {
    child: Option<Child>,
    page: u64,
    /// The next page while it loads. The old one stays until the new one is here
    coming: Option<(Child, Receiver<Result<Loaded, String>>)>,
    past: Vec<Entry>,
    at: usize,
    title: String,
    session: Session,
    has_picture: bool,
    /// When it was last in front
    seen: Instant,
    /// Somebody typed here or sent a form, so loading it again could lose something
    used: bool,
    /// Its process has ended to save memory. The page is loaded again when the tab is opened
    asleep: bool,
    /// How far down it was scrolled
    place: f64,
    /// The last lines of its console, and how many there were
    log: VecDeque<(u8, String)>,
    lines: usize,
    id: u64,
    opener: Option<u64>,
    name: String,
    pending: Vec<(String, ToPage)>,
}

struct Browser {
    bar: BaseDocument,
    view: NodeId,
    address: NodeId,
    below: Arc<Mutex<Below>>,
    tabs: Vec<Tab>,
    current: usize,
    next: u64,
    next_win: u64,
    bridges: HashMap<u64, (u64, u64)>,
    broker: Arc<Broker>,
    waker: Wake,
    size: View,
    /// Keys go to the page, or else to the toolbar
    inside: bool,
    /// The pointer went down in the page, so the page follows it anywhere
    held: bool,
    hover: bool,
    args: Vec<String>,
    reclaim: Instant,
    /// The console: whether it is open, and whether it has new lines to show
    tools: bool,
    news: bool,
    code: NodeId,
}

enum Act {
    Open(String),
    Back,
    Forward,
    Reload,
    New,
    Pick(usize),
    Close(usize),
    Tools,
    Copy,
    Clear,
    Run(String),
}
struct Bar<'a> {
    acts: &'a mut Vec<Act>,
    address: NodeId,
    code: NodeId,
}
impl EventHandler for Bar<'_> {
    fn handle_event(&mut self, chain: &[NodeId], e: &mut DomEvent, doc: &mut dyn Document, state: &mut EventState) {
        match &e.data {
            DomEventData::Click(_) => {
                let d = doc.inner();
                let act = chain.iter().find_map(|n| d.get_node(*n)?.element_data()?.attr(LocalName::from("data-act")).map(str::to_string));
                let Some(act) = act else { return };
                let (what, i) = act.split_once(' ').unwrap_or((&act, "0"));
                let i = i.parse().unwrap_or(0);
                self.acts.push(match what { "back" => Act::Back, "on" => Act::Forward, "again" => Act::Reload, "new" => Act::New, "pick" => Act::Pick(i), "close" => Act::Close(i), "tools" => Act::Tools, "copy" => Act::Copy, "clear" => Act::Clear, _ => return });
            }
            DomEventData::KeyDown(k) if (e.target == self.address || e.target == self.code) && k.key == Key::Named(NamedKey::Enter) => {
                let d = doc.inner();
                if let Some(t) = d.get_node(e.target).and_then(|n| n.element_data()).and_then(|e| e.text_input_data()) {
                    let s = t.editor.raw_text().to_string();
                    self.acts.push(if e.target == self.address { Act::Open(s) } else { Act::Run(s) });
                }
                state.prevent_default();
            }
            _ => {}
        }
    }
}

/// An address, or else words to search for
fn address(s: &str) -> Option<Url> {
    let s = s.trim();
    let near = s.starts_with("localhost") || s.starts_with("127.") || s.starts_with("[::1]");
    match Url::parse(s) {
        _ if near => Url::parse(&format!("http://{s}")).ok(),
        Ok(u) if u.has_host() || matches!(u.scheme(), "file" | "data" | "about") => Some(u),
        _ if s.starts_with('/') && std::path::Path::new(s).exists() => Url::from_file_path(s).ok(),
        _ if s.contains('.') && !s.contains(' ') => Url::parse(&format!("https://{s}")).ok(),
        _ if s.is_empty() => None,
        _ => Url::parse_with_params("https://duckduckgo.com/html/", [("q", s)]).ok(),
    }
}
fn safe(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

impl Browser {
    fn tab(&mut self) -> &mut Tab {
        &mut self.tabs[self.current]
    }
    fn start(&self, session: Session) -> Option<Child> {
        Child::start(&self.broker, &self.args, None, session, self.waker.clone(), true).map_err(|e| eprintln!("vein: a page's process did not start: {e}")).ok()
    }
    /// Loads a page into a tab, in the background.
    fn go(&mut self, i: usize, to: Url, form: Option<String>, from: Option<Url>) {
        let session = self.tabs[i].session.clone();
        let Some(child) = self.start(session) else { return };
        let sent = form.is_some();
        let (tx, page) = channel();
        let waker = self.waker.clone();
        self.broker.page_then(to, form, from, move |r| {
            let _ = tx.send(r);
            if let Some(w) = &*waker.lock().unwrap() { w.wake_by_ref(); }
        });
        let t = &mut self.tabs[i];
        (t.coming, t.used) = (Some((child, page)), sent);
        // Only a tab that wakes up goes back to where it was
        if !std::mem::take(&mut t.asleep) { t.place = 0.0; }
        self.show();
    }
    fn visit(&mut self, i: usize, to: Url, form: Option<String>, from: Option<Url>) {
        let t = &mut self.tabs[i];
        t.past.truncate(t.at + 1);
        t.past.push(Entry { url: to.clone(), page: 0 });
        t.at = t.past.len() - 1;
        self.go(i, to, form, from);
    }
    fn alloc_win(&mut self) -> u64 {
        let id = self.next_win;
        self.next_win += 1;
        id
    }
    fn open_tab(&mut self, to: Option<Url>, from: Option<Url>) {
        let id = self.alloc_win();
        self.open_tab_with(to, None, from, id, None, String::new());
    }
    fn open_tab_with(&mut self, to: Option<Url>, form: Option<String>, from: Option<Url>, id: u64, opener: Option<u64>, name: String) {
        self.tabs.push(Tab { child: None, page: 0, coming: None, past: vec![], at: 0, title: String::new(), session: Default::default(), has_picture: false, seen: Instant::now(), used: false, asleep: false, place: 0.0, log: VecDeque::new(), lines: 0, id, opener, name, pending: vec![] });
        self.pick(self.tabs.len() - 1);
        match to {
            Some(u) => self.visit(self.current, u, form, from),
            None => self.write_address(),
        }
    }
    fn write_address(&mut self) {
        self.inside = false;
        self.bar.set_focus_to(self.address);
        self.bar.with_text_input(self.address, |mut d| d.select_all());
        self.bar.shell_provider.request_redraw();
    }
    fn pick(&mut self, i: usize) {
        let switching = self.current != i;
        if switching && let Some(t) = self.tabs.get_mut(self.current) {
            t.seen = Instant::now();
            t.has_picture = false;
            if let Some(c) = &t.child {
                c.tell(ToPage::Front(false));
                if let Some(shared) = &c.shared { shared.discard_all(); }
            }
        }
        self.current = i;
        if switching || !self.tabs[i].has_picture {
            self.clear_below(true);
        }
        let t = &self.tabs[i];
        if t.asleep && let Some(u) = t.past.get(t.at).map(|e| e.url.clone()) { self.go(i, u, None, None); }
        let size = self.size;
        if let Some(c) = &self.tab().child {
            c.view(size);
            c.tell(ToPage::Front(true));
        }
        self.inside = self.tab().child.is_some() || self.tab().coming.is_some();
        if self.inside { self.bar.clear_focus(); }
        self.news = true;
        self.show_log();
        self.show();
    }
    fn close(&mut self, i: usize) {
        if i >= self.tabs.len() { return }
        let was_current = i == self.current;
        let closed = self.tabs.remove(i);
        let closed_id = closed.id;
        drop(closed);
        self.bridges.retain(|_, (a, b)| *a != closed_id && *b != closed_id);
        for t in &self.tabs {
            if let Some(c) = &t.child { c.tell(ToPage::WinClosed(closed_id)); }
        }
        if self.tabs.is_empty() {
            self.broker.save();
            return self.bar.shell_provider.request_window_close();
        }
        let to = if i < self.current { self.current - 1 } else { self.current.min(self.tabs.len() - 1) };
        self.current = to;
        if was_current {
            self.clear_below(true);
        }
        self.pick(to);
        crate::release_memory();
    }
    /// Goes back or forward. Steps a page made by itself are its own business.
    fn travel(&mut self, i: usize, d: i32) {
        let t = &mut self.tabs[i];
        let Some(to) = t.at.checked_add_signed(d as isize).filter(|n| *n < t.past.len() && *n != t.at) else { return };
        let inside = t.past[to].page == t.page && t.child.is_some() && t.page != 0 && t.coming.is_none();
        t.at = to;
        let url = t.past[to].url.clone();
        if inside {
            t.child.as_ref().unwrap().tell(ToPage::Travel(d));
            self.show();
        } else {
            self.go(i, url, None, None);
        }
    }
    fn act(&mut self, a: Act) {
        let i = self.current;
        match a {
            Act::Open(s) => {
                if let Some(u) = address(&s) {
                    self.bar.clear_focus();
                    self.inside = true;
                    self.visit(i, u, None, None);
                }
            }
            Act::Back => self.travel(i, -1),
            Act::Forward => self.travel(i, 1),
            Act::Reload => {
                let t = self.tab();
                if let Some(u) = t.past.get(t.at).map(|e| e.url.clone()) { self.go(i, u, None, None); }
            }
            Act::New => self.open_tab(None, None),
            Act::Pick(n) => if n < self.tabs.len() { self.pick(n) },
            Act::Close(n) => self.close(n),
            Act::Tools => {
                (self.tools, self.news) = (!self.tools, true);
                let n = self.bar.query_selector("#tools").ok().flatten().expect("the toolbar has it");
                self.bar.mutate().set_attribute(n, QualName::new(None, ns!(), local_name!("class")), if self.tools { "" } else { "shut" });
                self.inside = !self.tools && self.tab().child.is_some();
                if self.tools { self.bar.set_focus_to(self.code); } else { self.bar.clear_focus(); }
                self.show_log();
            }
            Act::Copy => {
                let t = self.tab();
                let mut s = format!("Vein {} on {}, {}\n", env!("CARGO_PKG_VERSION"), std::env::consts::OS, t.past.get(t.at).map_or("", |e| e.url.as_str()));
                for (l, x) in &t.log { s += &format!("[{}] {x}\n", KINDS[*l as usize]); }
                let _ = self.bar.shell_provider.set_clipboard_text(s);
            }
            Act::Clear => {
                let t = self.tab();
                t.log.clear();
                t.lines = 0;
                self.news = true;
                self.show_log();
            }
            Act::Run(s) => {
                if s.trim().is_empty() { return }
                self.bar.with_text_input(self.code, |mut d| { d.select_all(); d.delete_selection(); });
                self.log(i, 0, format!("> {s}"));
                if let Some(c) = &self.tab().child { c.tell(ToPage::Run(s)); }
                self.show_log();
            }
        }
    }
    fn log(&mut self, i: usize, level: u8, text: String) {
        let t = &mut self.tabs[i];
        if t.log.len() == LINES { t.log.pop_front(); }
        t.log.push_back((level.min(3), text));
        t.lines += 1;
        self.news |= i == self.current;
    }
    /// Shows new lines in the console, the newest first.
    fn show_log(&mut self) {
        if !self.tools || !std::mem::take(&mut self.news) { return }
        let t = &self.tabs[self.current];
        let html: String = t.log.iter().rev().take(100).map(|(l, s)| format!(r#"<div class="l{l}">{}</div>"#, safe(s))).collect();
        let bad = t.log.iter().filter(|x| x.0 == 2).count();
        let head = format!("Console: {} lines, {bad} errors, the newest first", t.lines);
        for (id, html) in [("#log", html), ("#count", head)] {
            let n = self.bar.query_selector(id).ok().flatten().expect("the toolbar has it");
            self.bar.mutate().set_inner_html(n, &html);
        }
        self.bar.shell_provider.request_redraw();
    }

    /// Brings the toolbar in line with the current tab.
    fn show(&mut self) {
        let t = &self.tabs[self.current];
        let (url, back, on) = (t.past.get(t.at).map_or(String::new(), |e| e.url.to_string()), t.at > 0, t.at + 1 < t.past.len());
        let name = |t: &Tab| match (&t.title, t.past.get(t.at)) {
            (s, _) if !s.is_empty() => s.clone(),
            (_, Some(e)) => e.url.host_str().unwrap_or(e.url.path()).to_string(),
            _ => "New tab".into(),
        };
        let title = name(t);
        self.bar.shell_provider.set_window_title(if t.past.is_empty() { "Vein".into() } else { title });
        let typing = self.bar.get_focussed_node_id() == Some(self.address);
        if !typing || !url.is_empty() && !self.inside && t.coming.is_some() {
            self.bar.with_text_input(self.address, |mut d| {
                d.select_all();
                if url.is_empty() { d.delete_selection() } else { d.insert_or_replace_selection(&url) }
            });
        }
        let mut html = String::new();
        for (i, t) in self.tabs.iter().enumerate() {
            let (class, wait) = (if i == self.current { "tab on" } else { "tab" }, if t.coming.is_some() { "<i></i>" } else { "" });
            html += &format!(r#"<div class="{class}" data-act="pick {i}">{wait}<span>{}</span><b data-act="close {i}" aria-label="Close">×</b></div>"#, safe(&name(t)));
        }
        html += r#"<b class="new" data-act="new" aria-label="New tab">+</b>"#;
        let find = |id: &str| self.bar.query_selector(id).ok().flatten().expect("the toolbar has it");
        let (strip, b, o) = (find("#tabs"), find("#back"), find("#on"));
        let mut m = self.bar.mutate();
        m.set_inner_html(strip, &html);
        for (n, live) in [(b, back), (o, on)] {
            m.set_attribute(n, QualName::new(None, ns!(), local_name!("class")), if live { "" } else { "off" });
        }
        drop(m);
        self.bar.shell_provider.request_redraw();
    }
    fn clear_below(&mut self, clear_page: bool) {
        let replaced = {
            let mut below = self.below.lock().unwrap();
            below.band = None;
            if clear_page {
                below.clear_page = true;
            }
            below.on_shown.take()
        };
        if let Some(f) = replaced {
            f();
        }
        self.bar.shell_provider.request_redraw();
    }

    /// Hears what the pages have to say. Returns whether something changed.
    fn listen(&mut self) -> bool {
        let mut any = false;
        for i in (0..self.tabs.len()).rev() {
            if let Some((_, page)) = &self.tabs[i].coming && let Ok(r) = page.try_recv() {
                self.arrive(i, r);
                any = true;
            }
            let said: Vec<Said> = self.tabs[i].child.iter().flat_map(|c| c.said.try_iter()).collect();
            for s in said {
                any = true;
                self.said(i, s);
            }
        }
        self.show_log();
        any
    }
    fn arrive(&mut self, i: usize, r: Result<Loaded, String>) {
        let Some((child, _)) = self.tabs[i].coming.take() else { return };
        self.next += 1;
        let (page, size) = (self.next, self.size);
        let t = &mut self.tabs[i];
        let loaded = r.unwrap_or_else(|e| {
            let text = format!("<title>Not loaded</title><meta name=color-scheme content='light dark'><body style='font:16px system-ui;margin:80px auto;max-width:560px;color:#888'><h2>This page could not be loaded</h2><p>{}</p>", safe(&e));
            (0, t.past.get(t.at).map_or("about:blank".into(), |u| u.url.to_string()), Default::default(), text.into())
        });
        if let (Ok(url), Some(e)) = (Url::parse(&loaded.1), t.past.get_mut(t.at)) {
            *e = Entry { url, page };
        }
        child.view(size);
        child.open(loaded, t.id, t.opener.unwrap_or(0), t.name.clone());
        let at_origin = child.url().origin().ascii_serialization();
        for (want, msg) in std::mem::take(&mut t.pending) {
            if want == "*" || want == at_origin { child.tell(msg); }
        }
        if t.place > 0.0 { child.tell(ToPage::Place(t.place)); }
        (t.child, t.page, t.title, t.has_picture) = (Some(child), page, String::new(), false);
        t.log.clear();
        t.lines = 0;
        self.news = true;
        if i == self.current {
            self.clear_below(false);
            if self.bar.get_focussed_node_id() != Some(self.address) { self.inside = true; }
        } else if let Some(c) = &self.tabs[i].child {
            c.tell(ToPage::Front(false));
        }
        self.show();
    }
    /// Gives back the memory of what nobody uses.
    fn save_memory(&mut self) {
        let openers: Vec<u64> = self.tabs.iter().filter_map(|t| t.opener).collect();
        let mut freed = false;
        for (i, t) in self.tabs.iter_mut().enumerate() {
            if i == self.current || t.used || t.coming.is_some() || t.opener.is_some() || openers.contains(&t.id) || t.seen.elapsed() < NAP { continue }
            if t.child.as_ref().is_some_and(|c| !c.busy(&self.broker)) {
                (t.child, t.has_picture, t.asleep) = (None, false, true);
                freed = true;
            }
        }
        if freed || self.reclaim.elapsed() >= Duration::from_secs(5) {
            self.reclaim = Instant::now();
            self.bar.prune_caches();
            crate::release_memory();
        }
    }
    fn said(&mut self, i: usize, s: Said) {
        let front = i == self.current;
        let (t, shell) = (&mut self.tabs[i], self.bar.shell_provider.clone());
        let m = match s {
            Said::Page(m) => m,
            Said::Gone => {
                let url = t.past.get(t.at).map_or("about:blank".into(), |e| e.url.to_string());
                // Only the page is gone, the browser goes on
                (t.child, t.has_picture, t.title) = (None, false, "This page stopped".into());
                eprintln!("vein: the process of {url} ended");
                self.log(i, 2, "The page's process ended".into());
                if front { self.clear_below(true); }
                return self.show();
            }
        };
        match m {
            ToBrowser::Drawn { half: _, y, width, height, total_h, done } => {
                if !front {
                    if let Some(c) = &t.child {
                        c.tell(ToPage::Shown);
                    }
                    return;
                }
                if done {
                    t.has_picture = true;
                }
                let Some(c) = &t.child else { return };
                let Some(shared) = c.shared.clone() else { return };
                let next_shown = Some(c.shown_notifier());
                let replaced = {
                    let mut below = self.below.lock().unwrap();
                    below.band = Some(BandFrame { shared, y, width, height, total_h, done });
                    std::mem::replace(&mut below.on_shown, next_shown)
                };
                if let Some(f) = replaced {
                    f();
                }
                self.bar.shell_provider.request_redraw();
            }
            ToBrowser::Log(l, s) => self.log(i, l, s),
            ToBrowser::Place(y) => t.place = y,
            ToBrowser::Title(s) => {
                t.title = s.chars().take(200).collect();
                self.show();
            }
            ToBrowser::Go(to, form, how) => {
                let from = t.child.as_ref().map(|c| c.url());
                let Ok(to) = Url::parse(&to) else { return };
                match to.scheme() {
                    "http" | "https" | "file" | "data" | "about" if how == How::NewTab => if self.tabs.len() < 100 { self.open_tab(Some(to), from) },
                    "http" | "https" | "file" | "data" | "about" if matches!(how, How::Popup(..)) => {
                        let How::Popup(pid, name) = how else { unreachable!() };
                        let opener = self.tabs[i].id;
                        if let Some(idx) = self.tabs.iter().position(|x| x.id == pid) {
                            self.pick(idx);
                            self.visit(idx, to, form, from);
                        } else if self.tabs.len() < 100 {
                            self.open_tab_with(Some(to), form, from, pid, Some(opener), name);
                        }
                    }
                    "http" | "https" | "file" | "data" | "about" => {
                        // A page that sends you on is not a place to go back to
                        if how == How::Replace && t.at > 0 { t.past.truncate(t.at); t.at -= 1; } else if how == How::Replace { t.past.clear(); }
                        self.visit(i, to, form, from);
                    }
                    _ => {}
                }
            }
            ToBrowser::Moved(to, step) => {
                let Ok(url) = Url::parse(&to) else { return };
                let e = Entry { url, page: t.page };
                if step {
                    t.past.truncate(t.at + 1);
                    t.past.push(e);
                    t.at = t.past.len() - 1;
                } else if let Some(p) = t.past.get_mut(t.at) {
                    *p = e;
                }
                self.show();
            }
            ToBrowser::Travel(d) => self.travel(i, d),
            ToBrowser::Close => self.close(i),
            ToBrowser::WinClose(id) => {
                let sender = self.tabs[i].id;
                if let Some(idx) = self.tabs.iter().position(|x| x.id == id && (x.id == sender || x.opener == Some(sender))) {
                    self.close(idx);
                }
            }
            ToBrowser::WinPost { to, target, ports, text, parts } => {
                let sender = self.tabs[i].id;
                let origin = self.tabs[i].child.as_ref().map_or_else(|| "null".into(), |c| c.url().origin().ascii_serialization());
                for &pid in &ports { self.bridges.insert(pid, (sender, to)); }
                if let Some(dest) = self.tabs.iter_mut().find(|x| x.id == to) {
                    let msg = ToPage::WinPost { from: sender, origin, ports, text, parts };
                    if let Some(c) = &dest.child {
                        if target == "*" || c.url().origin().ascii_serialization() == target { c.tell(msg); }
                    } else if dest.coming.is_some() {
                        dest.pending.push((target, msg));
                    }
                }
            }
            ToBrowser::PortBridge { id, ports, text, parts } => {
                let sender = self.tabs[i].id;
                let Some(&(a, b)) = self.bridges.get(&id) else { return };
                let peer = if sender == a { b } else if sender == b { a } else { return };
                for &pid in &ports { self.bridges.insert(pid, (sender, peer)); }
                if let Some(dest) = self.tabs.iter_mut().find(|x| x.id == peer) {
                    let msg = ToPage::PortBridge { id, ports, text, parts };
                    if let Some(c) = &dest.child { c.tell(msg); } else if dest.coming.is_some() { dest.pending.push(("*".into(), msg)); }
                }
            }
            // Only the page you look at may touch the pointer, the keyboard and the clipboard
            _ if !front => {}
            ToBrowser::Cursor(c) => if self.hover { shell.set_cursor(c.and_then(|c| c.parse().ok())) },
            ToBrowser::Ime(on) => if self.inside { shell.set_ime_enabled(on) },
            ToBrowser::ImeAt(x, y, w, h) => if self.inside {
                let top = self.top();
                shell.set_ime_cursor_area(x, y + top, w, h);
            },
            ToBrowser::Copy(s) => if self.inside { let _ = shell.set_clipboard_text(s); },
            _ => {}
        }
    }
    /// Where the page begins
    fn top(&self) -> f32 {
        self.bar.get_client_bounding_rect(self.view).map_or(0.0, |r| r.y as f32)
    }
    fn send(&mut self, i: Input) {
        if matches!(&i, Input::Key { down: true, text: Some(_), mods, .. } if !mods.contains(MAIN)) || matches!(i, Input::Commit(_) | Input::Paste(_)) { self.tab().used = true; }
        if let Some(c) = &self.tabs[self.current].child { c.tell(ToPage::Input(i)); }
    }
    /// Passes an event on to the page if it is meant for it.
    fn to_page(&mut self, e: &UiEventData) -> bool {
        use UiEventData as U;
        let top = self.top();
        let at = |p: &BlitzPointerEvent, what| Input::Pointer { what, x: p.coords.client_x, y: p.coords.client_y - top, button: p.button as u8, buttons: p.buttons.bits(), mods: p.mods };
        match e {
            U::PointerDown(p) if p.coords.client_y >= top => {
                (self.inside, self.held) = (true, true);
                self.bar.clear_focus();
                self.send(at(p, Pointer::Down));
            }
            U::PointerDown(_) => { self.inside = false; return false; }
            U::PointerMove(p) if self.held || p.coords.client_y >= top => {
                self.hover = true;
                self.send(at(p, Pointer::Move));
            }
            U::PointerMove(p) => {
                if std::mem::take(&mut self.hover) { self.send(at(p, Pointer::Leave)); }
                return false;
            }
            U::PointerUp(p) if std::mem::take(&mut self.held) => self.send(at(p, Pointer::Up)),
            U::PointerCancel(p) if std::mem::take(&mut self.held) => self.send(at(p, Pointer::Cancel)),
            U::PointerLeave(p) if std::mem::take(&mut self.hover) => { self.send(at(p, Pointer::Leave)); return false; }
            U::Wheel(w) if w.coords.client_y >= top => {
                let (lines, dx, dy) = match w.delta { BlitzWheelDelta::Lines(x, y) => (true, x, y), BlitzWheelDelta::Pixels(x, y) => (false, x, y) };
                self.send(Input::Wheel { x: w.coords.client_x, y: w.coords.client_y - top, dx, dy, lines, buttons: w.buttons.bits(), mods: w.mods });
            }
            _ if !self.inside => return false,
            U::KeyDown(k) | U::KeyUp(k) => {
                let down = matches!(e, U::KeyDown(_));
                if down && k.modifiers.contains(MAIN) && matches!(&k.key, Key::Character(c) if c.eq_ignore_ascii_case("v")) {
                    let _ = self.bar.shell_provider.request_clipboard_text();
                }
                self.send(Input::Key { down, key: k.key.clone(), code: k.code, mods: k.modifiers, place: k.location, again: k.is_auto_repeating, composing: k.is_composing, text: k.text.as_ref().map(|t| t.to_string()) });
            }
            U::Ime(BlitzImeEvent::Preedit(s, c)) => self.send(Input::Compose(s.clone(), *c)),
            U::Ime(BlitzImeEvent::Commit(s)) => self.send(Input::Commit(s.clone())),
            U::Paste(s) => self.send(Input::Paste(s.clone())),
            U::AppleStandardKeybinding(s) => self.send(Input::Command(s.to_string())),
            _ => return false,
        }
        true
    }
    /// Keys that work everywhere
    fn shortcut(&mut self, e: &UiEventData) -> bool {
        let UiEventData::KeyDown(k) = e else { return false };
        let n = self.tabs.len();
        if k.modifiers.contains(Modifiers::CONTROL) && k.key == Key::Named(NamedKey::Tab) {
            let d = if k.modifiers.contains(Modifiers::SHIFT) { n - 1 } else { 1 };
            self.pick((self.current + d) % n);
            return true;
        }
        // Option changes the letter on a Mac, so this looks at the key itself
        let deep = if cfg!(target_os = "macos") { Modifiers::META | Modifiers::ALT } else { Modifiers::CONTROL | Modifiers::SHIFT };
        if k.key == Key::Named(NamedKey::F12) || k.modifiers.contains(deep) && matches!(k.code, Code::KeyI | Code::KeyJ) {
            self.act(Act::Tools);
            return true;
        }
        let Key::Character(c) = &k.key else { return false };
        if !k.modifiers.contains(MAIN) { return false }
        let a = match c.as_str() {
            "l" => { self.write_address(); return true; }
            "t" => Act::New,
            "w" => Act::Close(self.current),
            "r" => Act::Reload,
            "[" => Act::Back,
            "]" => Act::Forward,
            "9" => Act::Pick(n - 1),
            d => match d.parse::<usize>() { Ok(d @ 1..=8) => Act::Pick(d - 1), _ => return false },
        };
        self.act(a);
        true
    }
}
const MAIN: Modifiers = if cfg!(target_os = "macos") { Modifiers::META } else { Modifiers::CONTROL };

impl Document for Browser {
    fn inner(&self) -> DocGuard<'_> {
        DocGuard::Ref(&self.bar)
    }
    fn inner_mut(&mut self) -> DocGuardMut<'_> {
        DocGuardMut::Ref(&mut self.bar)
    }
    fn handle_ui_event(&mut self, e: UiEvent) {
        if self.tabs.is_empty() { return }
        if self.shortcut(&e.data) || self.to_page(&e.data) {
            return;
        }
        let (mut acts, address, code) = (vec![], self.address, self.code);
        EventDriver::new(self, Bar { acts: &mut acts, address, code }).handle_ui_event(e);
        for a in acts {
            self.act(a);
        }
    }
    fn poll(&mut self, cx: Option<Context<'_>>) -> bool {
        if let Some(cx) = &cx {
            let mut w = self.waker.lock().unwrap();
            if !w.as_ref().is_some_and(|w| w.will_wake(cx.waker())) {
                *w = Some(cx.waker().clone());
            }
        }
        self.save_memory();
        let changed = self.listen();
        if self.bar.has_pending_events() {
            let (mut acts, address, code) = (vec![], self.address, self.code);
            EventDriver::new(self, Bar { acts: &mut acts, address, code }).flush_pending_events();
            for a in acts {
                self.act(a);
            }
            return true;
        }
        changed
    }
    fn resolve_and_settle(&mut self, now: Timestamp, _: Option<&Waker>) {
        self.listen();
        self.bar.resolve_frame(now);
        let place = self.bar.get_node(self.view).expect("the page's place");
        let (v, size, top) = (self.bar.viewport(), place.final_layout().size, place.absolute_position(0.0, 0.0).y);
        let k = v.scale();
        self.below.lock().unwrap().top = (top * k).round() as u32;
        let (w, h) = ((size.width * k).round() as u32, (size.height * k).round() as u32);
        // Shared memory has room for this much
        let h = if w as usize * h as usize * 4 > HALF { (HALF / 4 / w as usize) as u32 } else { h };
        let new = View { width: w, height: h, scale: k, dark: v.color_scheme == ColorScheme::Dark };
        if new != self.size {
            self.size = new;
            if let Some(c) = &self.tab().child { c.view(new); }
        }
        // This picture is about to be painted, so the page can draw into the other half
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.broker.save();
    }
}

#[cfg(target_os = "macos")]
fn bar_fonts() -> FontContext {
    use parley::fontique::{Collection, CollectionOptions, GenericFamily, SourceCache};
    let mut collection = Collection::new(CollectionOptions { shared: false, system_fonts: false });
    let ui_path = [
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
    ]
    .into_iter()
    .find(|p| std::path::Path::new(p).exists());
    let mono_path = [
        "/System/Library/Fonts/SFNSMono.ttf",
        "/System/Library/Fonts/Menlo.ttc",
    ]
    .into_iter()
    .find(|p| std::path::Path::new(p).exists());
    collection.load_fonts_from_paths(ui_path.into_iter().chain(mono_path));
    let ui: Vec<_> = ["System Font", ".SF NS", "Helvetica"].into_iter().filter_map(|n| collection.family_id(n)).collect();
    let mono: Vec<_> = [".SF NS Mono", "Menlo"].into_iter().filter_map(|n| collection.family_id(n)).collect();
    if ui.is_empty() && mono.is_empty() {
        return FontContext::default();
    }
    for g in [GenericFamily::SystemUi, GenericFamily::SansSerif, GenericFamily::UiSansSerif] {
        collection.append_generic_families(g, ui.iter().copied());
    }
    for g in [GenericFamily::UiMonospace, GenericFamily::Monospace] {
        collection.append_generic_families(g, mono.iter().copied());
    }
    FontContext { collection, source_cache: SourceCache::default() }
}
#[cfg(not(target_os = "macos"))]
fn bar_fonts() -> FontContext {
    FontContext::default()
}

pub fn open(first: Option<Url>, size: View, broker: Arc<Broker>) {
    let events = create_default_event_loop();
    let (proxy, queue) = BlitzShellProxy::new(events.create_proxy());
    let mut app = BlitzApplication::new(proxy, queue);
    let mut bar: BaseDocument = HtmlDocument::from_html(BAR, DocumentConfig { font_ctx: Some(bar_fonts()), html_parser_provider: Some(Arc::new(HtmlProvider)), ..Default::default() }).into();
    bar.prune_caches();
    crate::release_memory();
    let find = |id: &str| bar.query_selector(id).ok().flatten().expect("the toolbar has it");
    let (view, address, code) = (find("#view"), find("#address"), find("#code"));
    let args = std::env::args().skip(1).filter(|a| matches!(a.as_str(), "--quiet" | "--no-js" | "--dark")).collect();
    let below = Arc::new(Mutex::new(Below::default()));
    let mut b = Browser { bar, view, address, below: below.clone(), tabs: vec![], current: 0, next: 0, next_win: 1, bridges: Default::default(), broker, waker: Default::default(), size, inside: false, held: false, hover: false, args, reclaim: Instant::now(), tools: false, news: false, code };
    let waker = b.waker.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(IDLE / 3 + Duration::from_millis(100));
        if let Some(w) = &*waker.lock().unwrap() { w.wake_by_ref(); }
    });
    b.open_tab(first, None);
    let look = WindowAttributes::default().with_title("Vein").with_surface_size(dpi::LogicalSize::new(size.width, size.height));
    app.add_window(WindowConfig::with_attributes(Box::new(b), Screen::new(below), look));
    events.run_app(Box::new(app)).expect("the window");
}
