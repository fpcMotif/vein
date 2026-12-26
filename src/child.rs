//! A page's own process. It has no network, no disk and no window: the browser gives it a page, and it gives back pictures and text.
use crate::link::{Heard, Link};
use crate::page::{Early, Page};
use crate::wire::{Input, Pointer, Shared, ToBrowser, ToPage, View};
use crate::{Cmd, Job};
use blitz_dom::{Document, FontContext};
use blitz_traits::events::*;
use blitz_traits::net::Bytes;
use blitz_traits::time::Timestamp;
use std::time::{Duration, Instant};

pub fn run(job: Job) -> Result<(), String> {
    let start = Instant::now();
    let (socket, shared, file) = crate::broker::inherited();
    crate::sandbox::enter().map_err(|e| format!("the sandbox could not start, so nothing was opened: {e}"))?;
    let (link, inbox) = Link::new(socket);
    crate::page::ALONE.store(job.cmd != Cmd::Window, std::sync::atomic::Ordering::Release);
    let early = job.scripts.then(Early::start);
    // Fonts take a while to list, so that happens while the page comes in
    let fonts = std::thread::spawn(FontContext::default);
    let mut view = View { width: 0, height: 0, scale: 1.0, dark: false };
    let (url, kind, body) = loop {
        match inbox.recv() {
            Ok(Heard::Said(ToPage::View(v), _)) => view = v,
            Ok(Heard::Said(ToPage::Open(url, kind), body)) => break (url, kind, body),
            Ok(_) => {}
            Err(_) => return Ok(()),
        }
    };
    let page = Page::build(&url, &kind, &body, link.clone(), inbox, early, fonts.join().map_err(|_| "no fonts")?, view, job.quiet)?;
    drop::<Bytes>(body);
    match job.cmd {
        Cmd::Window => window(page, &link, &shared),
        _ => once(page, &link, job, file, start),
    }
}

/// `shot`, `html` and `eval`
fn once(mut page: Box<Page>, link: &Link, job: Job, file: Option<std::fs::File>, start: Instant) -> Result<(), String> {
    let say = |what: &str| if job.time { eprintln!("{:8.1} ms  {what}", start.elapsed().as_secs_f64() * 1000.0) };
    let wait = Duration::from_millis(job.wait);
    say("page and fonts loaded, tree built");
    page.settle(wait, job.cmd == Cmd::Shot);
    if let Some((to, form, how)) = page.leave.take() {
        link.tell(ToBrowser::Go(to, form, how));
        return Ok(());
    }
    say("scripts done, ready to draw");
    match job.cmd {
        Cmd::Shot => {
            let (px, w, h) = page.draw(job.full);
            say("drawn");
            let mut e = png::Encoder::new(std::io::BufWriter::new(file.ok_or("no file to draw to")?), w, h);
            e.set_color(png::ColorType::Rgba);
            e.set_compression(png::Compression::Fast);
            let mut w = e.write_header().map_err(|e| e.to_string())?;
            w.write_image_data(&px).and_then(|_| w.finish()).map_err(|e| e.to_string())?;
            say("saved");
        }
        Cmd::Html => println!("{}", page.html()),
        _ => {
            let out = page.eval(&job.code, wait)?;
            page.settle(wait, false);
            println!("{out}");
        }
    }
    Ok(())
}

/// A page in a window: takes input, and draws whenever it changed and the last picture has been shown
fn window(mut page: Box<Page>, link: &Link, shared: &Shared) -> Result<(), String> {
    let (mut free, mut half, mut title, mut front) = (true, 0u8, None, true);
    // A screen shows 60 pictures in a second, so more would be work for nothing
    let (pace, mut due) = (Duration::from_micros(16_667), Instant::now());
    // Loading leaves a lot behind, so the page tidies up once it has had time to finish
    let mut tidy = Some(Instant::now() + Duration::from_secs(5));
    let mut place = None;
    loop {
        if tidy.is_some_and(|t| Instant::now() >= t) {
            (tidy, place) = (None, None);
            page.rest(false);
        }
        while let Some(m) = page.held.pop_front() {
            match m {
                ToPage::Input(i) => {
                    // From here on the person decides where the page is
                    if matches!(i, Input::Wheel { .. } | Input::Key { down: true, .. } | Input::Pointer { what: Pointer::Down, .. }) { place = None; }
                    page.handle_ui_event(event(i, &page));
                }
                ToPage::Run(code) => page.run_line(&code),
                ToPage::Place(y) => place = Some(y),
                ToPage::Shown => free = true,
                ToPage::Front(on) => {
                    if front && !on {
                        link.tell(ToBrowser::Place(place.unwrap_or(page.doc.viewport_scroll().y)));
                        page.rest(true);
                    }
                    front = on;
                }
                _ => {}
            }
        }
        page.poll(None);
        let mut sleep = page.run(false, Duration::from_millis(8));
        if let Some((to, form, how)) = page.leave.take() {
            link.tell(ToBrowser::Go(to, form, how));
        }
        let t = page.title();
        if title.as_ref() != Some(&t) {
            link.tell(ToBrowser::Title(t.clone()));
            title = Some(t);
        }
        let (width, height) = page.doc.viewport().window_size;
        let early = due.saturating_duration_since(Instant::now());
        let stale = front && free && width > 0 && height > 0 && page.stale();
        if stale && !early.is_zero() {
            sleep = Some(sleep.map_or(early, |s| s.min(early)));
        } else if stale {
            // A late picture does not make the next one early
            due = Instant::now().max(due + pace);
            let n = width as usize * height as usize * 4;
            page.frame(shared.half(half, n));
            // Nothing is on the screen until the style sheets are here
            if !page.doc.has_pending_critical_resources() {
                link.tell(ToBrowser::Drawn { half, width, height });
                (free, half) = (false, 1 - half);
            }
            if let Some(y) = place {
                if page.doc.viewport_scroll().y + 1.0 < y { page.scroll_to(y); } else { place = None; }
            }
            sleep = Some(Duration::ZERO);
            if page.doc.has_pending_critical_resources() { sleep = Some(Duration::from_millis(5)); }
        }
        if front && free && early.is_zero() && let Some(d) = page.next_picture() { sleep = Some(sleep.map_or(d, |s| s.min(d))); }
        if let Some(t) = tidy { let t = t.saturating_duration_since(Instant::now()); sleep = Some(sleep.map_or(t, |s| s.min(t))); }
        if page.held.is_empty() && sleep != Some(Duration::ZERO) {
            page.hear(Some(sleep.unwrap_or(Duration::from_secs(3600))));
        }
    }
}

fn event(i: Input, page: &Page) -> UiEvent {
    let at = |x: f32, y: f32| {
        let s = page.doc.viewport_scroll();
        PointerCoords { page_x: x + s.x as f32, page_y: y + s.y as f32, screen_x: x, screen_y: y, client_x: x, client_y: y }
    };
    let data = match i {
        Input::Pointer { what, x, y, button, buttons, mods } => {
            let button = match button { 1 => MouseEventButton::Auxiliary, 2 => MouseEventButton::Secondary, 3 => MouseEventButton::Fourth, 4 => MouseEventButton::Fifth, _ => MouseEventButton::Main };
            let e = BlitzPointerEvent { id: BlitzPointerId::MOUSE, is_primary: true, coords: at(x, y), button, buttons: MouseEventButtons::from_bits_truncate(buttons), mods, details: Default::default(), element: Default::default(), active_pointers: Default::default() };
            match what {
                Pointer::Move => UiEventData::PointerMove(e),
                Pointer::Down => UiEventData::PointerDown(e),
                Pointer::Up => UiEventData::PointerUp(e),
                Pointer::Cancel => UiEventData::PointerCancel(e),
                Pointer::Leave => UiEventData::PointerLeave(e),
            }
        }
        Input::Wheel { x, y, dx, dy, lines, buttons, mods } => UiEventData::Wheel(BlitzWheelEvent {
            delta: if lines { BlitzWheelDelta::Lines(dx, dy) } else { BlitzWheelDelta::Pixels(dx, dy) },
            phase: Default::default(), source: Default::default(), coords: at(x, y), buttons: MouseEventButtons::from_bits_truncate(buttons), mods, element: Default::default(),
        }),
        Input::Key { down, key, code, mods, place, again, composing, text } => {
            let e = BlitzKeyEvent { key, code, modifiers: mods, location: place, is_auto_repeating: again, is_composing: composing, state: if down { KeyState::Pressed } else { KeyState::Released }, text: text.map(Into::into) };
            if down { UiEventData::KeyDown(e) } else { UiEventData::KeyUp(e) }
        }
        Input::Compose(s, c) => UiEventData::Ime(BlitzImeEvent::Preedit(s, c)),
        Input::Commit(s) => UiEventData::Ime(BlitzImeEvent::Commit(s)),
        Input::Paste(s) => UiEventData::Paste(s),
        Input::Command(s) => UiEventData::AppleStandardKeybinding(s.into()),
    };
    UiEvent::new(data, Timestamp::from_duration(crate::page::elapsed()))
}

