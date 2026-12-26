//! Puts the window on the screen. Only the toolbar is drawn here. The picture of the page is copied straight from the memory its process drew it into, so the browser keeps no picture of its own.

use crate::wire::Shared;
use anyrender::{ImageRenderer, PaintScene, RenderContext, WindowHandle, WindowRenderer};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use peniko::{Color, Fill, kurbo::{Affine, Rect}};
use rayon::prelude::*;
use std::num::NonZero;
use std::sync::{Arc, Mutex};

/// The page below the toolbar: where it starts, and its picture.
#[derive(Default)]
pub struct Below {
    pub top: u32,
    pub picture: Option<(Arc<Shared>, u8, u32, u32)>,
}

type Surface = softbuffer::Surface<Arc<dyn WindowHandle>, Arc<dyn WindowHandle>>;

pub struct Screen {
    surface: Option<Surface>,
    bar: VelloCpuImageRenderer,
    /// The size of `bar` and its pixels
    drawn: (u32, u32),
    pixels: Vec<u8>,
    size: (u32, u32),
    below: Arc<Mutex<Below>>,
}

impl Screen {
    pub fn new(below: Arc<Mutex<Below>>) -> Screen {
        Screen { surface: None, bar: VelloCpuImageRenderer::new(0, 0), drawn: (0, 0), pixels: vec![], size: (0, 0), below }
    }
}

impl RenderContext for Screen {}
impl WindowRenderer for Screen {
    type ScenePainter<'a> = <VelloCpuImageRenderer as ImageRenderer>::ScenePainter<'a>;

    fn resume<F: FnOnce() + 'static>(&mut self, window: Arc<dyn WindowHandle>, width: u32, height: u32, on_ready: F) {
        let context = softbuffer::Context::new(window.clone()).expect("a screen");
        self.surface = Some(softbuffer::Surface::new(&context, window).expect("a window to draw in"));
        self.set_size(width, height);
        on_ready();
    }
    fn complete_resume(&mut self) -> bool {
        true
    }
    fn suspend(&mut self) {
        self.surface = None;
    }
    fn is_active(&self) -> bool {
        self.surface.is_some()
    }
    fn set_size(&mut self, width: u32, height: u32) {
        self.size = (width.max(1), height.max(1));
        if let Some(s) = &mut self.surface {
            let (w, h) = self.size;
            if let Err(e) = s.resize(NonZero::new(w).unwrap(), NonZero::new(h).unwrap()) { eprintln!("vein: the window cannot have this size: {e}"); }
        }
    }
    fn render<F: FnOnce(&mut Self::ScenePainter<'_>)>(&mut self, draw: F) {
        let (w, h) = self.size;
        let Some(mut out) = self.surface.as_mut().and_then(|s| s.buffer_mut().ok()) else { return };
        let below = self.below.lock().unwrap();
        let bar = if below.top == 0 { h } else { below.top.min(h) };
        if self.drawn != (w, bar) {
            self.drawn = (w, bar);
            self.bar.resize(w, bar);
            self.pixels = vec![0; w as usize * bar as usize * 4];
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
        let picture = below.picture.as_ref().map(|(m, half, pw, ph)| {
            let (pw, ph) = (*pw as usize, *ph as usize);
            (&*m.half(*half, pw * ph * 4), pw, ph)
        });
        let bar_pixels = &self.pixels;
        out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let from: &[u8] = if y < bar {
                &bar_pixels[y * w * 4..][..w * 4]
            } else {
                match picture {
                    Some((px, pw, ph)) if y - bar < ph => &px[(y - bar) * pw * 4..][..pw.min(w) * 4],
                    _ => &[],
                }
            };
            for (d, s) in row.iter_mut().zip(from.as_chunks::<4>().0) {
                *d = u32::from_be_bytes([0, s[0], s[1], s[2]]);
            }
            row[from.len() / 4..].fill(0x00FF_FFFF);
        });
        drop(below);
        if let Err(e) = out.present() { eprintln!("vein: the window could not be drawn: {e}"); }
    }
}
