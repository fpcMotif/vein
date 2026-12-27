mod broker;
mod canvas;
mod child;
mod crypt;
mod js;
mod link;
mod media;
mod mp4;
mod module;
mod page;
mod sandbox;
mod screen;
mod speaker;
mod window;
mod wire;
mod worker;

use broker::{Broker, Child, Said};
use reqwest::Url;
use wire::{ToBrowser, View};

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

const HELP: &str = "vein: a small, fast browser engine

  vein [URL]               open a browser window
  vein shot URL [FILE]     draw the page to a PNG (page.png)
  vein html URL            print the page after its scripts have run
  vein eval URL CODE       run JavaScript in the page and print the result

  vein run FILE [ARGS]     run a JavaScript program

  --size 1200x800  --scale 1  --full (whole page)  --dark
  --no-js  --quiet (hide console.log)  --time (print timings)
  --wait MS        longest time to let a page finish (10000)
  --profile DIR    keep cookies and saved storage here. A window keeps them
                   in its own place, other commands forget them";

const MI_OPTION_PURGE_DECOMMITS: libc::c_int = 5;
const MI_OPTION_PURGE_DELAY: libc::c_int = 15;
const MI_OPTION_OS_TAG: libc::c_int = 18;
const MI_OPTION_DISALLOW_ARENA_ALLOC: libc::c_int = 26;

unsafe extern "C" {
    fn _exit(code: i32) -> !;
    fn mi_option_set(option: libc::c_int, value: libc::c_long);
    fn mi_collect(force: bool);
}

pub fn collect_memory(force: bool) {
    unsafe {
        mi_collect(force);
    }
    #[cfg(target_os = "macos")]
    if force {
        unsafe {
            unsafe extern "C" {
                fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: usize) -> usize;
            }
            malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    }
}

pub fn release_memory() {
    collect_memory(true);
}

fn main() {
    unsafe {
        mi_option_set(MI_OPTION_PURGE_DELAY, 0);
        mi_option_set(MI_OPTION_PURGE_DECOMMITS, 1);
        mi_option_set(MI_OPTION_DISALLOW_ARENA_ALLOC, 1);
        mi_option_set(MI_OPTION_OS_TAG, 244);
    }
    if let Err(e) = run() {
        eprintln!("vein: {e}");
        std::process::exit(1);
    }
    // Everything is on disk by now, so let the system take the memory back at once
    use std::io::Write;
    let _ = std::io::stdout().flush();
    unsafe { _exit(0) }
}

fn address(s: &str) -> Result<Url, String> {
    if let Ok(u) = Url::parse(s) && (u.has_host() || matches!(u.scheme(), "file" | "data")) {
        return Ok(u);
    }
    if let Ok(p) = std::fs::canonicalize(s) {
        return Url::from_file_path(p).map_err(|_| format!("{s} is not a file"));
    }
    Url::parse(&format!("https://{s}")).map_err(|e| format!("{s}: {e}"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Window,
    Shot,
    Html,
    Eval,
}
/// What the command line asks for. A page's process reads the same line.
pub struct Job {
    pub cmd: Cmd,
    url: Option<String>,
    file: String,
    pub code: String,
    pub view: View,
    pub scripts: bool,
    pub quiet: bool,
    pub full: bool,
    pub time: bool,
    pub wait: u64,
    profile: Option<std::path::PathBuf>,
}

fn job(args: &[String]) -> Result<Option<Job>, String> {
    let (mut w, mut h) = (1200, 800);
    let mut j = Job { cmd: Cmd::Window, url: None, file: "page.png".into(), code: String::new(), view: View { width: 0, height: 0, scale: 1.0, dark: false }, scripts: true, quiet: false, full: false, time: false, wait: 10_000, profile: None };
    let mut words = vec![];
    let mut args = args.iter();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--size" => (w, h) = value()?.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).ok_or("--size looks like 1200x800")?,
            "--scale" => j.view.scale = value()?.parse().map_err(|_| "--scale needs a number")?,
            "--wait" => j.wait = value()?.parse().map_err(|_| "--wait needs a number")?,
            "--profile" => j.profile = Some(value()?.into()),
            "--full" => j.full = true,
            "--dark" => j.view.dark = true,
            "--no-js" => j.scripts = false,
            "--quiet" => j.quiet = true,
            "--time" => j.time = true,
            "-h" | "--help" => return Ok(None),
            _ if a.starts_with("--") => return Err(format!("{a} is not an option. Try --help")),
            _ => words.push(a.clone()),
        }
    }
    let known = |c: &str| match c { "shot" => Some(Cmd::Shot), "html" => Some(Cmd::Html), "eval" => Some(Cmd::Eval), _ => None };
    match &words[..] {
        [] => {}
        [cmd, rest @ ..] if known(cmd).is_some() => {
            j.cmd = known(cmd).unwrap();
            j.url = Some(rest.first().ok_or(format!("{cmd} needs an address"))?.clone());
            match (j.cmd, rest.get(1)) {
                (Cmd::Eval, None) => return Err("eval needs some code".into()),
                (Cmd::Eval, Some(c)) => j.code = c.clone(),
                (_, Some(f)) => j.file = f.clone(),
                _ => {}
            }
        }
        [url] => j.url = Some(url.clone()),
        [cmd, ..] => return Err(format!("{cmd} is not a command. Try --help")),
    }
    // A window counts in the units of the desktop, and a picture in pixels
    let k = if j.cmd == Cmd::Window { 1.0 } else { j.view.scale };
    (j.view.width, j.view.height) = ((w as f32 * k) as u32, (h as f32 * k) as u32);
    Ok(Some(j))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--page") {
        return child::run(job(&args[1..])?.ok_or("no page")?);
    }
    if args.first().is_some_and(|a| a == "run") {
        return js::run_cli(args[1..].to_vec());
    }
    let Some(job) = job(&args)? else { println!("{HELP}"); return Ok(()) };
    let url = job.url.as_deref().map(address).transpose()?;
    if job.cmd == Cmd::Window {
        let broker = Broker::new(job.profile.or_else(broker::home));
        broker.loud.store(true, std::sync::atomic::Ordering::Release);
        window::open(url, job.view, broker);
        return Ok(());
    }
    let broker = Broker::new(job.profile);
    let r = visit(&broker, &args, url.unwrap(), (job.cmd == Cmd::Shot).then_some(&job.file), job.view);
    broker.save();
    r
}

/// Loads a page into a process of its own, and follows it when it goes somewhere else.
fn visit(broker: &std::sync::Arc<Broker>, args: &[String], first: Url, file: Option<&String>, view: View) -> Result<(), String> {
    struct Popup {
        id: u64,
        opener: u64,
        name: String,
        session: broker::Session,
        child: Child,
    }
    let (session, waker) = (broker::Session::default(), Default::default());
    let pargs: Vec<String> = args.iter().filter(|a| matches!(a.as_str(), "--quiet" | "--no-js" | "--dark")).cloned().collect();
    let file = file.map(|f| std::fs::File::create(f).map_err(|e| format!("{f}: {e}"))).transpose()?;
    let (mut to, mut form, mut from) = (first, None, None);
    for _ in 0..10 {
        let (tx, page) = std::sync::mpsc::channel();
        broker.page_then(to, form.take(), from.take(), move |r| { let _ = tx.send(r); });
        let copy = file.as_ref().map(|f| f.try_clone()).transpose().map_err(|e| e.to_string())?;
        let mut c = Child::start(broker, args, copy, session.clone(), std::sync::Arc::clone(&waker), false).map_err(|e| format!("the page's process did not start: {e}"))?;
        c.view(view);
        c.open(page.recv().map_err(|e| e.to_string())??, 1, 0, String::new());
        let mut next = None;
        let mut popups: Vec<Popup> = vec![];
        let mut bridges: std::collections::HashMap<u64, (u64, u64)> = Default::default();
        loop {
            let main_msg = if popups.is_empty() {
                match c.said.recv() {
                    Ok(s) => Some(s),
                    Err(_) => break,
                }
            } else {
                c.said.try_recv().ok()
            };
            let mut events: Vec<(u64, Said)> = vec![];
            if let Some(s) = main_msg {
                events.push((1, s));
            }
            for p in &popups {
                while let Ok(s) = p.child.said.try_recv() {
                    events.push((p.id, s));
                }
            }
            if events.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                continue;
            }
            let mut main_done = false;
            let mut to_close: Vec<u64> = vec![];
            for (sender, s) in events {
                let Said::Page(m) = s else {
                    if sender == 1 {
                        main_done = true;
                    } else {
                        to_close.push(sender);
                    }
                    continue;
                };
                match m {
                    ToBrowser::Go(u, f, wire::How::Popup(pid, name)) => {
                        let from_url = if sender == 1 { Some(c.url()) } else { popups.iter().find(|p| p.id == sender).map(|p| p.child.url()) };
                        if let Ok(pu) = Url::parse(&u) {
                            let (ptx, ppage) = std::sync::mpsc::channel();
                            broker.page_then(pu, f, from_url, move |r| { let _ = ptx.send(r); });
                            if let Ok(Ok(loaded)) = ppage.recv() {
                                if let Some(existing) = popups.iter_mut().find(|p| p.id == pid) {
                                    if let Ok(nc) = Child::start(broker, &pargs, None, existing.session.clone(), std::sync::Arc::clone(&waker), false) {
                                        nc.view(view);
                                        nc.open(loaded, pid, existing.opener, existing.name.clone());
                                        nc.tell(wire::ToPage::Front(false));
                                        existing.child = nc;
                                    }
                                } else {
                                    let ps = broker::Session::default();
                                    if let Ok(nc) = Child::start(broker, &pargs, None, ps.clone(), std::sync::Arc::clone(&waker), false) {
                                        nc.view(view);
                                        nc.open(loaded, pid, sender, name.clone());
                                        nc.tell(wire::ToPage::Front(false));
                                        popups.push(Popup { id: pid, opener: sender, name, session: ps, child: nc });
                                    }
                                }
                            }
                        }
                    }
                    ToBrowser::Go(u, f, how) if how != wire::How::NewTab => {
                        if sender == 1 {
                            next = Some((u, f));
                        } else if let Some(existing) = popups.iter_mut().find(|p| p.id == sender) && let Ok(pu) = Url::parse(&u) {
                            let (ptx, ppage) = std::sync::mpsc::channel();
                            broker.page_then(pu, f, Some(existing.child.url()), move |r| { let _ = ptx.send(r); });
                            if let Ok(Ok(loaded)) = ppage.recv() && let Ok(nc) = Child::start(broker, &pargs, None, existing.session.clone(), std::sync::Arc::clone(&waker), false) {
                                nc.view(view);
                                nc.open(loaded, existing.id, existing.opener, existing.name.clone());
                                nc.tell(wire::ToPage::Front(false));
                                existing.child = nc;
                            }
                        }
                    }
                    ToBrowser::Travel(d) => {
                        if sender == 1 { c.tell(wire::ToPage::Travel(d)); }
                        else if let Some(p) = popups.iter().find(|p| p.id == sender) { p.child.tell(wire::ToPage::Travel(d)); }
                    }
                    ToBrowser::Close if sender != 1 => to_close.push(sender),
                    ToBrowser::WinClose(id) if id != 1 => {
                        if popups.iter().any(|p| p.id == id && (p.id == sender || p.opener == sender)) {
                            to_close.push(id);
                        }
                    }
                    ToBrowser::WinPost { to, target, ports, text, parts } => {
                        let origin = if sender == 1 { c.url().origin().ascii_serialization() } else { popups.iter().find(|p| p.id == sender).map_or_else(|| "null".into(), |p| p.child.url().origin().ascii_serialization()) };
                        for &pid in &ports { bridges.insert(pid, (sender, to)); }
                        let msg = wire::ToPage::WinPost { from: sender, origin, ports, text, parts };
                        if to == 1 {
                            if target == "*" || c.url().origin().ascii_serialization() == target { c.tell(msg); }
                        } else if let Some(dest) = popups.iter().find(|p| p.id == to) && (target == "*" || dest.child.url().origin().ascii_serialization() == target) {
                            dest.child.tell(msg);
                        }
                    }
                    ToBrowser::PortBridge { id, ports, text, parts } => {
                        if let Some(&(a, b)) = bridges.get(&id) {
                            let peer = if sender == a { b } else if sender == b { a } else { 0 };
                            if peer != 0 {
                                for &pid in &ports { bridges.insert(pid, (sender, peer)); }
                                let msg = wire::ToPage::PortBridge { id, ports, text, parts };
                                if peer == 1 { c.tell(msg); }
                                else if let Some(dest) = popups.iter().find(|p| p.id == peer) { dest.child.tell(msg); }
                            }
                        }
                    }
                    _ => {}
                }
            }
            for cid in to_close {
                if let Some(pos) = popups.iter().position(|p| p.id == cid) {
                    popups.remove(pos);
                    bridges.retain(|_, (a, b)| *a != cid && *b != cid);
                    c.tell(wire::ToPage::WinClosed(cid));
                    for p in &popups { p.child.tell(wire::ToPage::WinClosed(cid)); }
                }
            }
            if main_done { break; }
        }
        drop(popups);
        let status = c.wait().map_err(|e| e.to_string())?;
        match next {
            Some((u, f)) => {
                from = Some(c.url());
                (to, form) = (Url::parse(&u).map_err(|e| e.to_string())?, f);
            }
            None if !status.success() => std::process::exit(status.code().unwrap_or(1)),
            None => return Ok(()),
        }
    }
    Err("the page kept going somewhere else".into())
}
