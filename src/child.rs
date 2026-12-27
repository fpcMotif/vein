//! A page's own process. It has no network, no disk and no window: the browser gives it a page, and it gives back pictures and text.
use crate::link::{Heard, Link};
use crate::page::{BandWait, Early, Page};
use crate::wire::{BAND_BYTES, BAND_H, Input, Pointer, Shared, ToBrowser, ToPage, View};
use crate::{Cmd, Job};
use blitz_dom::{Document, FontContext};
use blitz_traits::events::*;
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
    let fonts = std::thread::spawn(page_fonts);
    let mut view = View { width: 0, height: 0, scale: 1.0, dark: false };
    let (url, kind, body, id, opener, name) = loop {
        match inbox.recv() {
            Ok(Heard::Said(ToPage::View(v), _)) => view = v,
            Ok(Heard::Said(ToPage::Open { url, kind, id, opener, name }, body)) => break (url, kind, body, id, opener, name),
            Ok(_) => {}
            Err(_) => return Ok(()),
        }
    };
    let fonts = fonts.join().map_err(|_| "no fonts")?;
    crate::release_memory();
    let page = Page::build(&url, &kind, body, id, opener, &name, link.clone(), inbox, early, fonts, view, job.quiet)?;
    match job.cmd {
        Cmd::Window => window(page, &link, shared.as_ref()),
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
fn window(mut page: Box<Page>, link: &Link, shared: Option<&Shared>) -> Result<(), String> {
    let (mut free, mut title, mut front) = (true, None, true);
    let mut band: Option<(u32, u32, u32)> = None;
    // A screen shows 60 pictures in a second, so more would be work for nothing
    let (pace, mut due) = (Duration::from_micros(16_667), Instant::now());
    // Loading leaves a lot behind, so the page tidies up once it has had time to finish
    let mut tidy = Some(Instant::now() + Duration::from_secs(5));
    let mut place = None;
    loop {
        if let Some((y, w, total_h)) = band {
            if !front || shared.is_none() {
                band = None;
                continue;
            }
            if !free {
                match page.wait_band(Duration::from_millis(50)) {
                    BandWait::Shown => {}
                    BandWait::Cancel => {
                        band = None;
                        continue;
                    }
                    BandWait::Timeout => continue,
                    BandWait::Closed => return Ok(()),
                }
            }
            let shared = shared.unwrap();
            let step = (BAND_BYTES / (w as usize * 4)).min(BAND_H as usize).max(1) as u32;
            let rh = step.min(total_h);
            let bh = step.min(total_h - y);
            page.paint_band(shared.half(0, w as usize * rh as usize * 4), w, y, bh);
            let done = y + bh >= total_h;
            link.tell(ToBrowser::Drawn { half: 0, y, width: w, height: bh, total_h, done });
            free = false;
            band = if done { None } else { Some((y + bh, w, total_h)) };
            if done && tidy.is_none() {
                tidy = Some(Instant::now() + Duration::from_secs(3));
            }
            continue;
        }
        if tidy.is_some_and(|t| Instant::now() >= t) {
            (tidy, place) = (None, None);
            page.rest(false);
            crate::release_memory();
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
                ToPage::View(_) => {}
                ToPage::Front(on) => {
                    if front && !on {
                        link.tell(ToBrowser::Place(place.unwrap_or(page.doc.viewport_scroll().y)));
                        page.rest(true);
                        if let Some(shared) = shared {
                            shared.discard_all();
                        }
                        crate::release_memory();
                    }
                    if on {
                        page.dirty = true;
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
        if front && free && let Some(shared) = shared {
            let stale = width > 0 && height > 0 && page.stale();
            if stale && !early.is_zero() {
                sleep = Some(sleep.map_or(early, |s| s.min(early)));
            } else if stale {
                // A late picture does not make the next one early
                due = Instant::now().max(due + pace);
                let (w, total_h) = page.frame_prepare();
                // Nothing is on the screen until the style sheets are here
                if w > 0 && total_h > 0 && !page.doc.has_pending_critical_resources() {
                    let step = (BAND_BYTES / (w as usize * 4)).min(BAND_H as usize).max(1) as u32;
                    let bh = step.min(total_h);
                    page.paint_band(shared.half(0, w as usize * bh as usize * 4), w, 0, bh);
                    let done = bh >= total_h;
                    link.tell(ToBrowser::Drawn { half: 0, y: 0, width: w, height: bh, total_h, done });
                    free = false;
                    band = if done { None } else { Some((bh, w, total_h)) };
                    if done && tidy.is_none() {
                        tidy = Some(Instant::now() + Duration::from_secs(3));
                    }
                }
                if let Some(y) = place {
                    if page.doc.viewport_scroll().y + 1.0 < y { page.scroll_to(y); } else { place = None; }
                }
                sleep = Some(Duration::ZERO);
                if page.doc.has_pending_critical_resources() { sleep = Some(Duration::from_millis(5)); }
            }
        }
        if front && free && band.is_none() && shared.is_some() && early.is_zero() && let Some(d) = page.next_picture() { sleep = Some(sleep.map_or(d, |s| s.min(d))); }
        if let Some(t) = tidy { let t = t.saturating_duration_since(Instant::now()); sleep = Some(sleep.map_or(t, |s| s.min(t))); }
        if band.is_none() && page.held.is_empty() && sleep != Some(Duration::ZERO) {
            page.hear(Some(sleep.unwrap_or(Duration::from_secs(3600))));
        }
    }
}

#[cfg(target_os = "macos")]
fn page_fonts() -> FontContext {
    use parley::fontique::{Collection, CollectionOptions, GenericFamily, Script, SourceCache};
    const PATHS: &[&str] = &[
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/SFNSItalic.ttf",
        "/System/Library/Fonts/SFNSMono.ttf",
        "/System/Library/Fonts/SFNSMonoItalic.ttf",
        "/System/Library/Fonts/SFNSRounded.ttf",
        "/System/Library/Fonts/NewYork.ttf",
        "/System/Library/Fonts/NewYorkItalic.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
        "/System/Library/Fonts/HelveticaNeue.ttc",
        "/System/Library/Fonts/Times.ttc",
        "/System/Library/Fonts/Courier.ttc",
        "/System/Library/Fonts/Menlo.ttc",
        "/System/Library/Fonts/Monaco.ttf",
        "/System/Library/Fonts/Palatino.ttc",
        "/System/Library/Fonts/Optima.ttc",
        "/System/Library/Fonts/Avenir.ttc",
        "/System/Library/Fonts/Avenir Next.ttc",
        "/System/Library/Fonts/LucidaGrande.ttc",
        "/System/Library/Fonts/Geneva.ttf",
        "/System/Library/Fonts/MarkerFelt.ttc",
        "/System/Library/Fonts/Apple Symbols.ttf",
        "/System/Library/Fonts/Apple Color Emoji.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        "/System/Library/Fonts/GeezaPro.ttc",
        "/System/Library/Fonts/LastResort.otf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/System/Library/Fonts/Supplemental/Arial Italic.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold Italic.ttf",
        "/System/Library/Fonts/Supplemental/Arial Black.ttf",
        "/System/Library/Fonts/Supplemental/Arial Rounded Bold.ttf",
        "/System/Library/Fonts/Supplemental/Georgia.ttf",
        "/System/Library/Fonts/Supplemental/Georgia Bold.ttf",
        "/System/Library/Fonts/Supplemental/Georgia Italic.ttf",
        "/System/Library/Fonts/Supplemental/Georgia Bold Italic.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman Bold.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman Italic.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman Bold Italic.ttf",
        "/System/Library/Fonts/Supplemental/Courier New.ttf",
        "/System/Library/Fonts/Supplemental/Courier New Bold.ttf",
        "/System/Library/Fonts/Supplemental/Courier New Italic.ttf",
        "/System/Library/Fonts/Supplemental/Courier New Bold Italic.ttf",
        "/System/Library/Fonts/Supplemental/Verdana.ttf",
        "/System/Library/Fonts/Supplemental/Verdana Bold.ttf",
        "/System/Library/Fonts/Supplemental/Verdana Italic.ttf",
        "/System/Library/Fonts/Supplemental/Verdana Bold Italic.ttf",
        "/System/Library/Fonts/Supplemental/Trebuchet MS.ttf",
        "/System/Library/Fonts/Supplemental/Trebuchet MS Bold.ttf",
        "/System/Library/Fonts/Supplemental/Trebuchet MS Italic.ttf",
        "/System/Library/Fonts/Supplemental/Trebuchet MS Bold Italic.ttf",
        "/System/Library/Fonts/Supplemental/Tahoma.ttf",
        "/System/Library/Fonts/Supplemental/Tahoma Bold.ttf",
        "/System/Library/Fonts/Supplemental/Comic Sans MS.ttf",
        "/System/Library/Fonts/Supplemental/Comic Sans MS Bold.ttf",
        "/System/Library/Fonts/Supplemental/Impact.ttf",
        "/System/Library/Fonts/Supplemental/Papyrus.ttc",
    ];
    let paths: Vec<&str> = PATHS.iter().copied().filter(|p| std::path::Path::new(p).exists()).collect();
    if paths.is_empty() {
        return FontContext::default();
    }
    let mut collection = Collection::new(CollectionOptions { shared: false, system_fonts: false });
    collection.load_fonts_from_paths(paths);
    if collection.family_ids().next().is_none() {
        return FontContext::default();
    }
    let generics: &[(GenericFamily, &[&str])] = &[
        (GenericFamily::SystemUi, &["System Font", ".SF NS", "Helvetica Neue", "Helvetica", "Arial"]),
        (GenericFamily::UiSansSerif, &["System Font", ".SF NS", "Helvetica Neue", "Helvetica", "Arial"]),
        (GenericFamily::SansSerif, &["Helvetica", "Arial", "System Font", ".SF NS"]),
        (GenericFamily::Serif, &["Times", "Times New Roman", ".New York", "New York", "Georgia"]),
        (GenericFamily::UiSerif, &["Times", "Times New Roman", ".New York", "New York", "Georgia"]),
        (GenericFamily::Monospace, &[".SF NS Mono", "Menlo", "Courier New", "Courier"]),
        (GenericFamily::UiMonospace, &[".SF NS Mono", "Menlo", "Courier New", "Courier"]),
        (GenericFamily::UiRounded, &[".SF NS Rounded", "System Font", ".SF NS", "Arial Rounded MT Bold", "Helvetica"]),
        (GenericFamily::Cursive, &["Marker Felt", "Comic Sans MS", "Helvetica"]),
        (GenericFamily::Fantasy, &["Impact", "Papyrus", "Helvetica"]),
        (GenericFamily::Emoji, &["Apple Color Emoji"]),
    ];
    for &(generic, names) in generics {
        let ids: Vec<_> = names.iter().filter_map(|n| collection.family_id(n)).collect();
        if !ids.is_empty() {
            collection.append_generic_families(generic, ids.into_iter());
        }
    }
    let fallbacks: Vec<_> = [
        "PingFang SC",
        "Hiragino Sans GB",
        "Apple SD Gothic Neo",
        "Geeza Pro",
        "Apple Symbols",
        "Apple Color Emoji",
        ".LastResort",
        "LastResort",
    ]
    .into_iter()
    .filter_map(|n| collection.family_id(n))
    .collect();
    if !fallbacks.is_empty() {
        for script in [
            Script::from_bytes(*b"Hani"),
            Script::from_bytes(*b"Hira"),
            Script::from_bytes(*b"Kana"),
            Script::from_bytes(*b"Latn"),
            Script::from_bytes(*b"Cyrl"),
            Script::from_bytes(*b"Grek"),
            Script::COMMON,
        ] {
            collection.append_fallbacks(script, fallbacks.iter().copied());
        }
        for locale in ["zh-TW", "zh-HK", "ja", "ko"] {
            collection.append_fallbacks((Script::from_bytes(*b"Hani"), locale), fallbacks.iter().copied());
        }
        let hang: Vec<_> = ["Apple SD Gothic Neo"]
            .into_iter()
            .filter_map(|n| collection.family_id(n))
            .chain(fallbacks.iter().copied())
            .collect();
        collection.append_fallbacks(Script::from_bytes(*b"Hang"), hang.into_iter());
        let arab: Vec<_> = ["Geeza Pro"]
            .into_iter()
            .filter_map(|n| collection.family_id(n))
            .chain(fallbacks.iter().copied())
            .collect();
        collection.append_fallbacks(Script::from_bytes(*b"Arab"), arab.into_iter());
    }
    FontContext { collection, source_cache: SourceCache::default() }
}
#[cfg(not(target_os = "macos"))]
fn page_fonts() -> FontContext {
    FontContext::default()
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

