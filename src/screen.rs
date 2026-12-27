//! Puts the window on the screen. Only the toolbar is drawn here. The picture of the page is copied straight from the memory its process drew it into, so the browser keeps no picture of its own.

use crate::wire::Shared;
use anyrender::{ImageRenderer, PaintScene, RenderContext, WindowHandle, WindowRenderer};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use peniko::{Color, Fill, kurbo::{Affine, Rect}};
#[cfg(not(target_os = "macos"))]
use std::num::NonZero;
use std::sync::{Arc, Mutex};

pub struct BandFrame {
    pub shared: Arc<Shared>,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub total_h: u32,
    pub done: bool,
}

/// The page below the toolbar: where it starts, and its picture.
#[derive(Default)]
pub struct Below {
    pub top: u32,
    pub band: Option<BandFrame>,
    pub on_shown: Option<Box<dyn FnOnce() + Send>>,
    pub clear_page: bool,
}

#[cfg(not(target_os = "macos"))]
type Surface = softbuffer::Surface<Arc<dyn WindowHandle>, Arc<dyn WindowHandle>>;
#[cfg(target_os = "macos")]
type Surface = mac::MacSurface;

pub struct Screen {
    surface: Option<Surface>,
    bar: VelloCpuImageRenderer,
    /// The size of `bar` and its pixels
    drawn: (u32, u32),
    pixels: Vec<u8>,
    size: (u32, u32),
    below: Arc<Mutex<Below>>,
    #[cfg(target_os = "macos")]
    last_bar: u32,
    #[cfg(target_os = "macos")]
    last_surface_size: (u32, u32),
    #[cfg(not(target_os = "macos"))]
    page_pixels: Vec<u8>,
    #[cfg(not(target_os = "macos"))]
    page_size: (u32, u32),
}

impl Screen {
    pub fn new(below: Arc<Mutex<Below>>) -> Screen {
        Screen {
            surface: None,
            bar: VelloCpuImageRenderer::single(0, 0),
            drawn: (0, 0),
            pixels: vec![],
            size: (0, 0),
            below,
            #[cfg(target_os = "macos")]
            last_bar: 0,
            #[cfg(target_os = "macos")]
            last_surface_size: (0, 0),
            #[cfg(not(target_os = "macos"))]
            page_pixels: vec![],
            #[cfg(not(target_os = "macos"))]
            page_size: (0, 0),
        }
    }
}

impl RenderContext for Screen {}
impl WindowRenderer for Screen {
    type ScenePainter<'a> = <VelloCpuImageRenderer as ImageRenderer>::ScenePainter<'a>;

    fn resume<F: FnOnce() + 'static>(&mut self, window: Arc<dyn WindowHandle>, width: u32, height: u32, on_ready: F) {
        #[cfg(target_os = "macos")]
        {
            self.surface = Some(mac::MacSurface::new(window));
            self.last_surface_size = (0, 0);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let context = softbuffer::Context::new(window.clone()).expect("a screen");
            self.surface = Some(softbuffer::Surface::new(&context, window).expect("a window to draw in"));
        }
        self.set_size(width, height);
        on_ready();
    }
    fn complete_resume(&mut self) -> bool {
        true
    }
    fn suspend(&mut self) {
        self.surface = None;
        #[cfg(target_os = "macos")]
        {
            self.last_surface_size = (0, 0);
        }
    }
    fn is_active(&self) -> bool {
        self.surface.is_some()
    }
    fn set_size(&mut self, width: u32, height: u32) {
        let next = (width.max(1), height.max(1));
        #[cfg(target_os = "macos")]
        if next != self.size {
            self.last_surface_size = (0, 0);
        }
        self.size = next;
        if let Some(s) = &mut self.surface {
            let (w, h) = self.size;
            #[cfg(target_os = "macos")]
            s.resize(w, h);
            #[cfg(not(target_os = "macos"))]
            if let Err(e) = s.resize(NonZero::new(w).unwrap(), NonZero::new(h).unwrap()) { eprintln!("vein: the window cannot have this size: {e}"); }
        }
    }
    fn render<F: FnOnce(&mut Self::ScenePainter<'_>)>(&mut self, draw: F) {
        let (w, h) = self.size;
        #[cfg(target_os = "macos")]
        {
            let Some(surf) = &mut self.surface else { return };
            let (bar, band, on_shown, clear_page) = {
                let mut below = self.below.lock().unwrap();
                let bar = if below.top == 0 { h } else { below.top.min(h) };
                let band = below.band.take();
                let on_shown = below.on_shown.take();
                let clear_page = if band.as_ref().is_some_and(|b| b.done) {
                    below.clear_page = false;
                    false
                } else if band.is_none() {
                    std::mem::take(&mut below.clear_page)
                } else {
                    false
                };
                (bar, band, on_shown, clear_page)
            };
            let had_done_band = if let Some(b) = band {
                let uploaded = surf.upload_band(w as usize, h as usize, bar as usize, &b);
                if let Some(f) = on_shown {
                    f();
                }
                if !b.done || !uploaded {
                    return;
                }
                true
            } else {
                if let Some(f) = on_shown {
                    f();
                }
                false
            };
            if self.drawn != (w, bar) {
                let prev_len = self.pixels.len();
                self.drawn = (w, bar);
                self.bar.resize(w, bar);
                let next_len = w as usize * bar as usize * 4;
                self.pixels = vec![0; next_len];
                self.pixels.shrink_to_fit();
                if next_len < prev_len {
                    crate::collect_memory(false);
                }
            }
            self.bar.render(
                |p| {
                    p.fill(Fill::NonZero, Affine::IDENTITY, Color::WHITE, None, &Rect::new(0.0, 0.0, w as f64, bar as f64), Default::default());
                    draw(p);
                },
                &mut self.pixels,
            );
            self.bar.reset();
            let clear_below = !had_done_band
                && (clear_page || (w, h) != self.last_surface_size || bar != self.last_bar);
            if surf.upload_bar(w as usize, h as usize, bar as usize, &self.pixels, clear_below) {
                self.last_surface_size = (w, h);
                self.last_bar = bar;
                surf.commit();
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let (bar, band, on_shown, clear_page) = {
                let mut below = self.below.lock().unwrap();
                let bar = if below.top == 0 { h } else { below.top.min(h) };
                let band = below.band.take();
                let on_shown = below.on_shown.take();
                let clear_page = if band.as_ref().is_some_and(|b| b.done) {
                    below.clear_page = false;
                    false
                } else if band.is_none() {
                    std::mem::take(&mut below.clear_page)
                } else {
                    false
                };
                (bar, band, on_shown, clear_page)
            };
            if let Some(b) = band {
                let need = b.width as usize * b.total_h as usize * 4;
                if self.page_size != (b.width, b.total_h) || self.page_pixels.len() != need {
                    self.page_pixels.clear();
                    self.page_pixels.resize(need, 0xFF);
                    self.page_size = (b.width, b.total_h);
                }
                let (pw, ph, by) = (b.width as usize, b.height as usize, b.y as usize);
                let src = b.shared.half(0, pw * ph * 4);
                let dst_off = by * pw * 4;
                if dst_off + src.len() <= self.page_pixels.len() {
                    self.page_pixels[dst_off..dst_off + src.len()].copy_from_slice(src);
                }
                if let Some(f) = on_shown {
                    f();
                }
                if !b.done {
                    return;
                }
            } else {
                if let Some(f) = on_shown {
                    f();
                }
                if clear_page {
                    self.page_pixels.clear();
                    self.page_size = (0, 0);
                }
            }
            let Some(mut out) = self.surface.as_mut().and_then(|s| s.buffer_mut().ok()) else { return };
            if self.drawn != (w, bar) {
                let prev_len = self.pixels.len();
                self.drawn = (w, bar);
                self.bar.resize(w, bar);
                let next_len = w as usize * bar as usize * 4;
                self.pixels = vec![0; next_len];
                self.pixels.shrink_to_fit();
                if next_len < prev_len {
                    crate::collect_memory(false);
                }
            }
            self.bar.render(
                |p| {
                    p.fill(Fill::NonZero, Affine::IDENTITY, Color::WHITE, None, &Rect::new(0.0, 0.0, w as f64, bar as f64), Default::default());
                    draw(p);
                },
                &mut self.pixels,
            );
            self.bar.reset();
            let (w, bar) = (w as usize, bar as usize);
            let (pw, ph) = (self.page_size.0 as usize, self.page_size.1 as usize);
            let bar_pixels = &self.pixels;
            let page_pixels = &self.page_pixels;
            for (y, row) in out.chunks_mut(w).enumerate() {
                let from: &[u8] = if y < bar {
                    &bar_pixels[y * w * 4..][..w * 4]
                } else if pw > 0 && y - bar < ph {
                    &page_pixels[(y - bar) * pw * 4..][..pw.min(w) * 4]
                } else {
                    &[]
                };
                for (d, s) in row.iter_mut().zip(from.as_chunks::<4>().0) {
                    *d = u32::from_be_bytes([0, s[0], s[1], s[2]]);
                }
                row[from.len() / 4..].fill(0x00FF_FFFF);
            }
            if let Err(e) = out.present() { eprintln!("vein: the window could not be drawn: {e}"); }
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use anyrender::WindowHandle;
    use std::ffi::{CStr, c_char, c_void};
    use std::ptr;
    use std::sync::Arc;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    const K_CF_NUMBER_SINT32_TYPE: isize = 3;
    const K_CV_PIXEL_FORMAT_32BGRA: i32 = 0x4247_5241;

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
        #[cfg(target_arch = "x86_64")]
        fn objc_msgSend_stret();
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFTypeDictionaryKeyCallBacks: u8;
        static kCFTypeDictionaryValueCallBacks: u8;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *const c_void;
        fn CFNumberCreate(
            allocator: *const c_void,
            the_type: isize,
            value_ptr: *const c_void,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static kCGColorSpaceSRGB: *const c_void;
    }

    #[link(name = "QuartzCore", kind = "framework")]
    unsafe extern "C" {
        static kCAGravityTopLeft: *const c_void;
    }

    #[link(name = "IOSurface", kind = "framework")]
    unsafe extern "C" {
        static kIOSurfaceWidth: *const c_void;
        static kIOSurfaceHeight: *const c_void;
        static kIOSurfaceBytesPerElement: *const c_void;
        static kIOSurfaceBytesPerRow: *const c_void;
        static kIOSurfacePixelFormat: *const c_void;
        static kIOSurfaceColorSpace: *const c_void;
        fn IOSurfaceCreate(properties: *const c_void) -> *mut c_void;
        fn IOSurfaceLock(buffer: *mut c_void, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceUnlock(buffer: *mut c_void, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceGetBaseAddress(buffer: *mut c_void) -> *mut c_void;
        fn IOSurfaceGetBytesPerRow(buffer: *mut c_void) -> usize;
        fn IOSurfaceSetValue(buffer: *mut c_void, key: *const c_void, value: *const c_void);
    }

    unsafe fn sel(name: &CStr) -> *mut c_void {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    unsafe fn msg_id(obj: *mut c_void, s: *mut c_void) -> *mut c_void {
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
                std::mem::transmute::<unsafe extern "C" fn(), _>(objc_msgSend);
            f(obj, s)
        }
    }

    unsafe fn msg_void(obj: *mut c_void, s: *mut c_void) {
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void) =
                std::mem::transmute::<unsafe extern "C" fn(), _>(objc_msgSend);
            f(obj, s);
        }
    }

    unsafe fn msg_void_bool(obj: *mut c_void, s: *mut c_void, v: i8) {
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void, i8) =
                std::mem::transmute::<unsafe extern "C" fn(), _>(objc_msgSend);
            f(obj, s, v);
        }
    }

    unsafe fn msg_void_ptr(obj: *mut c_void, s: *mut c_void, p: *const c_void) {
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void) =
                std::mem::transmute::<unsafe extern "C" fn(), _>(objc_msgSend);
            f(obj, s, p);
        }
    }

    unsafe fn msg_void_point(obj: *mut c_void, s: *mut c_void, pt: CGPoint) {
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void, CGPoint) =
                std::mem::transmute::<unsafe extern "C" fn(), _>(objc_msgSend);
            f(obj, s, pt);
        }
    }

    unsafe fn msg_void_rect(obj: *mut c_void, s: *mut c_void, r: CGRect) {
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void, CGRect) =
                std::mem::transmute::<unsafe extern "C" fn(), _>(objc_msgSend);
            f(obj, s, r);
        }
    }

    unsafe fn msg_void_f64(obj: *mut c_void, s: *mut c_void, v: f64) {
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void, f64) =
                std::mem::transmute::<unsafe extern "C" fn(), _>(objc_msgSend);
            f(obj, s, v);
        }
    }

    unsafe fn msg_f64(obj: *mut c_void, s: *mut c_void) -> f64 {
        unsafe {
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> f64 =
                std::mem::transmute::<unsafe extern "C" fn(), _>(objc_msgSend);
            f(obj, s)
        }
    }

    unsafe fn msg_rect(obj: *mut c_void, s: *mut c_void) -> CGRect {
        unsafe {
            #[cfg(target_arch = "x86_64")]
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> CGRect =
                std::mem::transmute::<unsafe extern "C" fn(), _>(objc_msgSend_stret);
            #[cfg(not(target_arch = "x86_64"))]
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> CGRect =
                std::mem::transmute::<unsafe extern "C" fn(), _>(objc_msgSend);
            f(obj, s)
        }
    }

    fn ns_view_from_window(window: &Arc<dyn WindowHandle>) -> *mut c_void {
        let raw = window.as_ref().window_handle().expect("a window handle").as_raw();
        let debug = format!("{raw:?}");
        if let Some((_, rest)) = debug.split_once("ns_view: 0x") {
            let hex: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            if let Ok(addr) = usize::from_str_radix(&hex, 16) && addr != 0 {
                return addr as *mut c_void;
            }
        }
        panic!("expected AppKit window handle, got {debug}");
    }

    unsafe fn cf_i32(v: i32) -> *const c_void {
        unsafe { CFNumberCreate(ptr::null(), K_CF_NUMBER_SINT32_TYPE, (&raw const v) as *const c_void) }
    }

    unsafe fn create_iosurface(w: u32, h: u32) -> *mut c_void {
        unsafe {
            let bpr = (w as usize * 4).next_multiple_of(16) as i32;
            let keys = [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfaceBytesPerRow,
                kIOSurfacePixelFormat,
            ];
            let vals = [
                cf_i32(w as i32),
                cf_i32(h as i32),
                cf_i32(4),
                cf_i32(bpr),
                cf_i32(K_CV_PIXEL_FORMAT_32BGRA),
            ];
            let dict = CFDictionaryCreate(
                ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                keys.len() as isize,
                (&raw const kCFTypeDictionaryKeyCallBacks) as *const c_void,
                (&raw const kCFTypeDictionaryValueCallBacks) as *const c_void,
            );
            let surf = IOSurfaceCreate(dict);
            CFRelease(dict);
            for v in vals {
                CFRelease(v);
            }
            if !surf.is_null() {
                IOSurfaceSetValue(surf, kIOSurfaceColorSpace, kCGColorSpaceSRGB);
            }
            surf
        }
    }

    pub struct MacSurface {
        _window: Arc<dyn WindowHandle>,
        root_layer: *mut c_void,
        layer: *mut c_void,
        iosurface: *mut c_void,
        size: (u32, u32),
    }

    impl MacSurface {
        pub fn new(window: Arc<dyn WindowHandle>) -> Self {
            let ns_view = ns_view_from_window(&window);
            unsafe {
                msg_void_bool(ns_view, sel(c"setWantsLayer:"), 1);
                let root_layer = msg_id(ns_view, sel(c"layer"));
                assert!(!root_layer.is_null(), "failed making the view layer-backed");
                msg_id(root_layer, sel(c"retain"));
                let layer_cls = objc_getClass(c"CALayer".as_ptr());
                let layer = msg_id(msg_id(layer_cls, sel(c"alloc")), sel(c"init"));
                let tx = objc_getClass(c"CATransaction".as_ptr());
                msg_void(tx, sel(c"begin"));
                msg_void_bool(tx, sel(c"setDisableActions:"), 1);
                msg_void_point(layer, sel(c"setAnchorPoint:"), CGPoint { x: 0.0, y: 0.0 });
                msg_void_bool(layer, sel(c"setGeometryFlipped:"), 1);
                msg_void_ptr(layer, sel(c"setContentsGravity:"), kCAGravityTopLeft);
                msg_void_bool(layer, sel(c"setOpaque:"), 1);
                let scale = msg_f64(root_layer, sel(c"contentsScale"));
                if scale > 0.0 {
                    msg_void_f64(layer, sel(c"setContentsScale:"), scale);
                }
                let bounds = msg_rect(root_layer, sel(c"bounds"));
                msg_void_rect(layer, sel(c"setFrame:"), bounds);
                msg_void_ptr(root_layer, sel(c"addSublayer:"), layer as *const c_void);
                msg_void(tx, sel(c"commit"));
                MacSurface {
                    _window: window,
                    root_layer,
                    layer,
                    iosurface: ptr::null_mut(),
                    size: (0, 0),
                }
            }
        }

        pub fn resize(&mut self, w: u32, h: u32) {
            unsafe {
                let tx = objc_getClass(c"CATransaction".as_ptr());
                msg_void(tx, sel(c"begin"));
                msg_void_bool(tx, sel(c"setDisableActions:"), 1);
                let scale = msg_f64(self.root_layer, sel(c"contentsScale"));
                if scale > 0.0 {
                    msg_void_f64(self.layer, sel(c"setContentsScale:"), scale);
                }
                let bounds = msg_rect(self.root_layer, sel(c"bounds"));
                msg_void_rect(self.layer, sel(c"setFrame:"), bounds);
                msg_void(tx, sel(c"commit"));
                if self.size == (w, h) && !self.iosurface.is_null() {
                    return;
                }
                if !self.iosurface.is_null() {
                    CFRelease(self.iosurface as *const c_void);
                    self.iosurface = ptr::null_mut();
                }
                let surf = create_iosurface(w, h);
                if !surf.is_null() {
                    self.iosurface = surf;
                    self.size = (w, h);
                } else {
                    self.size = (0, 0);
                }
            }
        }

        pub fn upload_band(
            &mut self,
            w: usize,
            h: usize,
            bar: usize,
            band: &super::BandFrame,
        ) -> bool {
            if self.iosurface.is_null() || self.size != (w as u32, h as u32) {
                return false;
            }
            let (by, pw, ph, total_h) = (
                band.y as usize,
                band.width as usize,
                band.height as usize,
                band.total_h as usize,
            );
            let px = band.shared.half(0, pw * ph * 4);
            unsafe {
                if IOSurfaceLock(self.iosurface, 0, ptr::null_mut()) != 0 {
                    return false;
                }
                let base = IOSurfaceGetBaseAddress(self.iosurface) as *mut u8;
                let stride = IOSurfaceGetBytesPerRow(self.iosurface);
                let ok = !base.is_null() && stride >= w * 4;
                if ok {
                    let copy_w = pw.min(w);
                    for row in 0..ph {
                        let sy = bar.saturating_add(by).saturating_add(row);
                        if sy >= h {
                            break;
                        }
                        let dst = std::slice::from_raw_parts_mut(base.add(sy * stride), w * 4);
                        let from = &px[row * pw * 4..][..copy_w * 4];
                        for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
                            *d = [s[2], s[1], s[0], 0xFF];
                        }
                        dst[from.len()..].fill(0xFF);
                    }
                    if band.done {
                        for sy in bar.saturating_add(total_h).min(h)..h {
                            let dst = std::slice::from_raw_parts_mut(base.add(sy * stride), w * 4);
                            dst.fill(0xFF);
                        }
                    }
                }
                IOSurfaceUnlock(self.iosurface, 0, ptr::null_mut());
                ok
            }
        }

        pub fn upload_bar(
            &mut self,
            w: usize,
            h: usize,
            bar: usize,
            bar_pixels: &[u8],
            clear_below: bool,
        ) -> bool {
            if self.iosurface.is_null() || self.size != (w as u32, h as u32) {
                return false;
            }
            unsafe {
                if IOSurfaceLock(self.iosurface, 0, ptr::null_mut()) != 0 {
                    return false;
                }
                let base = IOSurfaceGetBaseAddress(self.iosurface) as *mut u8;
                let stride = IOSurfaceGetBytesPerRow(self.iosurface);
                let ok = !base.is_null() && stride >= w * 4;
                if ok {
                    let bar_rows = bar.min(h);
                    for y in 0..bar_rows {
                        let dst = std::slice::from_raw_parts_mut(base.add(y * stride), w * 4);
                        let from = &bar_pixels[y * w * 4..][..w * 4];
                        for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
                            *d = [s[2], s[1], s[0], 0xFF];
                        }
                    }
                    if clear_below {
                        for y in bar_rows..h {
                            let dst = std::slice::from_raw_parts_mut(base.add(y * stride), w * 4);
                            dst.fill(0xFF);
                        }
                    }
                }
                IOSurfaceUnlock(self.iosurface, 0, ptr::null_mut());
                ok
            }
        }

        pub fn commit(&mut self) {
            if self.iosurface.is_null() {
                return;
            }
            unsafe {
                let tx = objc_getClass(c"CATransaction".as_ptr());
                msg_void(tx, sel(c"begin"));
                msg_void_bool(tx, sel(c"setDisableActions:"), 1);
                let scale = msg_f64(self.root_layer, sel(c"contentsScale"));
                if scale > 0.0 {
                    msg_void_f64(self.layer, sel(c"setContentsScale:"), scale);
                }
                let bounds = msg_rect(self.root_layer, sel(c"bounds"));
                msg_void_rect(self.layer, sel(c"setFrame:"), bounds);
                msg_void_ptr(self.layer, sel(c"setContents:"), ptr::null());
                msg_void_ptr(self.layer, sel(c"setContents:"), self.iosurface as *const c_void);
                msg_void(tx, sel(c"commit"));
            }
        }
    }

    impl Drop for MacSurface {
        fn drop(&mut self) {
            unsafe {
                let tx = objc_getClass(c"CATransaction".as_ptr());
                msg_void(tx, sel(c"begin"));
                msg_void_bool(tx, sel(c"setDisableActions:"), 1);
                msg_void_ptr(self.layer, sel(c"setContents:"), ptr::null());
                msg_void(self.layer, sel(c"removeFromSuperlayer"));
                msg_void(tx, sel(c"commit"));
                if !self.iosurface.is_null() {
                    CFRelease(self.iosurface as *const c_void);
                }
                msg_void(self.layer, sel(c"release"));
                msg_void(self.root_layer, sel(c"release"));
            }
        }
    }
}
