//! The 2D canvas. canvas.js writes what a script draws into a list of numbers, and this file replays the list with the painter that draws the page.
use blitz_dom::FontContext;
use parley::{FontFamily, FontStyle, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};
use peniko::kurbo::{Affine, Arc as Curve, BezPath, Cap, Join, ParamCurveNearest, PathEl, Point, Rect, Shape, Stroke, StrokeOpts, SvgArc, Vec2, stroke};
use peniko::{BlendMode, Color, ColorStop, Compose, Extend, Fill, Gradient, ImageQuality, ImageSampler, InterpolationAlphaSpace, Mix};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use vello_common::filter_effects::{EdgeMode, Filter, FilterGraph, FilterPrimitive};
use vello_common::paint::{Image, ImageSource, PaintType};
use vello_cpu::{Pixmap, RasterizerSettings, RenderContext, RenderMode, RenderSettings, Resources, TargetInit};

/// The largest side of a canvas, which is also Chrome's
const MOST: u32 = 16_384;

#[derive(Clone)]
struct State {
    at: Affine,
    fill: Brush,
    stroke: Brush,
    alpha: f32,
    blend: BlendMode,
    line: Stroke,
    shadow: Color,
    blur: f32,
    offset: Vec2,
    font: Font,
    smooth: ImageQuality,
    filter: Option<Filter>,
    clips: usize,
}
#[derive(Clone)]
enum Brush {
    Color(Color),
    Gradient(Gradient, Affine),
    Pattern(Arc<Pixmap>, bool, bool, Affine),
}
#[derive(Clone, PartialEq)]
struct Font {
    css: String,
    align: u8,
    base: u8,
    rtl: bool,
    space: f32,
    words: f32,
    /// Which capitals, and 16 more to turn kerning off
    look: u8,
}
impl Default for State {
    fn default() -> Self {
        State {
            at: Affine::IDENTITY,
            fill: Brush::Color(Color::BLACK),
            stroke: Brush::Color(Color::BLACK),
            alpha: 1.0,
            blend: BlendMode::default(),
            line: Stroke { width: 1.0, join: Join::Miter, miter_limit: 10.0, start_cap: Cap::Butt, end_cap: Cap::Butt, ..Default::default() },
            shadow: Color::TRANSPARENT,
            blur: 0.0,
            offset: Vec2::ZERO,
            font: Font { css: "10px sans-serif".into(), align: 0, base: 0, rtl: false, space: 0.0, words: 0.0, look: 0 },
            smooth: ImageQuality::Medium,
            filter: None,
            clips: 0,
        }
    }
}

/// The pixels of a canvas or a decoded image, and what is still to be drawn on them.
pub struct Canvas {
    pub px: Arc<Pixmap>,
    todo: Option<Box<Todo>>,
}
struct Todo {
    ctx: RenderContext,
    s: State,
    saved: Vec<State>,
    /// The current path, in the canvas's pixels
    path: BezPath,
    kept: Vec<BezPath>,
    extra: Vec<Affine>,
    clips: Vec<(BezPath, Fill)>,
    /// Something was drawn since the pixels were last brought up to date
    drawn: bool,
    /// The list starts with a copy of the pixels, because something in it depends on what lies below
    over: bool,
}

#[derive(Default)]
pub struct Canvases {
    all: HashMap<u32, Canvas>,
    text: Text,
    glyphs: Option<Resources>,
    kept: u32,
}
#[derive(Default)]
struct Text {
    layouts: LayoutContext<()>,
    cache: HashMap<(String, String, [u32; 3]), Arc<Layout<()>>>,
    /// How many answers from the network had come when the cache was filled: a font may have been among them
    news: usize,
}

/// Reads the list of numbers.
struct Reader<'a> {
    n: &'a [f64],
    at: usize,
    strings: &'a [&'a str],
}
impl<'a> Reader<'a> {
    fn f(&mut self) -> f64 {
        let v = self.n.get(self.at).copied().unwrap_or(0.0);
        self.at += 1;
        v
    }
    fn many<const N: usize>(&mut self) -> [f64; N] {
        std::array::from_fn(|_| self.f())
    }
    fn point(&mut self) -> Point {
        Point::new(self.f(), self.f())
    }
    fn affine(&mut self) -> Affine {
        Affine::new(self.many())
    }
    fn color(&mut self) -> Color {
        let [r, g, b, a] = self.many();
        Color::from_rgba8(r as u8, g as u8, b as u8, 255).with_alpha(a as f32)
    }
    fn str(&mut self) -> &'a str {
        let i = self.f() as usize;
        self.strings.get(i).copied().unwrap_or("")
    }
}

impl Canvas {
    fn new(w: u32, h: u32) -> Self {
        Canvas { px: Arc::new(Pixmap::new(w.min(MOST) as u16, h.min(MOST) as u16)), todo: None }
    }
    fn todo(&mut self) -> &mut Todo {
        let (w, h) = (self.px.width(), self.px.height());
        let t = self.todo.get_or_insert_with(|| Box::new(Todo { ctx: context(w, h), s: State::default(), saved: vec![], path: BezPath::new(), kept: vec![], extra: vec![], clips: vec![], drawn: false, over: false }));
        if (t.ctx.width(), t.ctx.height()) != (w, h) {
            t.ctx = context(w, h);
            t.clip_again();
        }
        t
    }
    /// Draws what is waiting.
    fn settle(&mut self, glyphs: &mut Resources) {
        let Some(t) = &mut self.todo else { return };
        if !t.drawn {
            return;
        }
        for _ in &t.clips {
            t.ctx.pop_clip();
        }
        t.ctx.flush();
        let target_init = if t.over { TargetInit::Clear(Color::TRANSPARENT) } else { TargetInit::SrcOver };
        let px = Arc::make_mut(&mut self.px);
        px.set_may_have_transparency(true);
        t.ctx.render_with(px, glyphs, RasterizerSettings { render_mode: RenderMode::OptimizeSpeed, target_init, ..Default::default() });
        t.restart();
    }
}

fn context(w: u16, h: u16) -> RenderContext {
    RenderContext::new_with(w, h, RenderSettings { num_threads: 0, ..Default::default() })
}

impl Todo {
    /// Starts an empty list with the same clips.
    fn restart(&mut self) {
        self.ctx.reset();
        self.drawn = false;
        self.over = false;
        self.clip_again();
    }
    fn clip_again(&mut self) {
        self.ctx.set_transform(Affine::IDENTITY);
        for (c, rule) in &self.clips {
            self.ctx.set_fill_rule(*rule);
            self.ctx.push_clip_path(c);
        }
    }
    /// Draws a picture as large as the canvas.
    fn whole(&mut self, px: Arc<Pixmap>) {
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx.set_paint(Image { image: ImageSource::Pixmap(px), sampler: ImageSampler { quality: ImageQuality::Low, ..Default::default() } });
        self.ctx.reset_paint_transform();
        self.ctx.set_fill_rule(Fill::NonZero);
        let all = self.full();
        self.ctx.fill_rect(&all);
    }
    fn full(&self) -> Rect {
        Rect::new(0.0, 0.0, self.ctx.width() as f64, self.ctx.height() as f64)
    }
    fn local(&self) -> Affine {
        self.extra.last().map_or(self.s.at, |e| self.s.at * *e)
    }
    fn paint(&mut self, stroke: bool, alpha: f32) {
        let s = &self.s;
        let (paint, at): (PaintType, Affine) = match if stroke { &s.stroke } else { &s.fill } {
            Brush::Color(c) => (c.multiply_alpha(alpha).into(), Affine::IDENTITY),
            Brush::Gradient(g, m) => (g.clone().multiply_alpha(alpha).into(), *m),
            Brush::Pattern(p, x, y, m) => {
                let extend = |on| if on { Extend::Repeat } else { Extend::Pad };
                (Image { image: ImageSource::Pixmap(p.clone()), sampler: ImageSampler { x_extend: extend(*x), y_extend: extend(*y), quality: s.smooth, alpha } }.into(), *m)
            }
        };
        self.ctx.set_paint(paint);
        self.ctx.set_paint_transform(at);
    }
    fn shadowed(&self) -> bool {
        self.s.shadow.components[3] > 0.0 && (self.s.blur > 0.0 || self.s.offset != Vec2::ZERO)
    }
    /// Draws something, with the shadow, filter and blending of the current state. `f` gets the opacity to draw with.
    fn draw(&mut self, f: &mut dyn FnMut(&mut Todo, f32)) {
        self.drawn = true;
        // What the shadow or the filter moves is clipped where it ends up, not where it came from
        let clips = if self.clips.is_empty() || !(self.shadowed() || self.s.filter.is_some()) { vec![] } else { self.clips.clone() };
        if !clips.is_empty() {
            let blend = std::mem::take(&mut self.s.blend);
            for _ in &clips { self.ctx.pop_clip() }
            self.ctx.set_transform(Affine::IDENTITY);
            for (i, (c, rule)) in clips.iter().enumerate() {
                self.ctx.set_fill_rule(*rule);
                self.ctx.push_layer(Some(c), (i == 0).then_some(blend), None, None, None);
            }
            self.clips.clear();
            self.draw(f);
            for _ in &clips { self.ctx.pop_layer() }
            self.s.blend = blend;
            self.clips = clips;
            return self.clip_again();
        }
        let (blend, alpha) = (self.s.blend, self.s.alpha);
        let layer = blend != BlendMode::default();
        self.ctx.set_transform(Affine::IDENTITY);
        if self.shadowed() {
            let shadow = FilterPrimitive::DropShadowOnly { dx: self.s.offset.x as f32, dy: self.s.offset.y as f32, std_deviation: self.s.blur / 2.0, color: self.s.shadow, edge_mode: EdgeMode::None };
            self.ctx.push_layer(None, Some(blend), None, None, Some(Filter::from_primitive(shadow)));
            f(self, alpha);
            self.ctx.pop_layer();
            self.ctx.set_transform(Affine::IDENTITY);
        }
        let filter = self.s.filter.clone();
        let wrap = layer || filter.is_some();
        if wrap {
            self.ctx.push_layer(None, Some(blend), None, None, filter);
        }
        f(self, alpha);
        if wrap {
            self.ctx.pop_layer();
        }
    }
    fn fill(&mut self, path: &BezPath, rule: Fill) {
        let at = self.s.at;
        // A pattern that does not repeat ends at its edges
        if let Brush::Pattern(p, x, y, m) = &self.s.fill
            && !(*x && *y)
        {
            let far = 1.0e5;
            let (w, h) = (p.width() as f64, p.height() as f64);
            let r = Rect::new(if *x { -far } else { 0.0 }, if *y { -far } else { 0.0 }, if *x { far } else { w }, if *y { far } else { h });
            let edge = at * *m * r.to_path(0.1);
            return self.draw(&mut |t, a| {
                t.ctx.set_transform(Affine::IDENTITY);
                t.ctx.push_clip_path(&edge);
                t.fill_now(path, rule, a);
                t.ctx.pop_clip();
            });
        }
        self.draw(&mut |t, a| t.fill_now(path, rule, a));
    }
    fn fill_now(&mut self, path: &BezPath, rule: Fill, alpha: f32) {
        self.paint(false, alpha);
        let m = self.s.at * *self.ctx.paint_transform();
        self.ctx.set_paint_transform(m);
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx.set_fill_rule(rule);
        self.ctx.fill_path(path);
    }
    /// Strokes a path that is in the canvas's pixels, with a line as the transform makes it.
    fn stroke(&mut self, path: &BezPath) {
        let at = self.s.at;
        if at.determinant().abs() < 1e-12 {
            return;
        }
        let own = at.inverse() * path;
        self.draw(&mut |t, a| {
            t.paint(true, a);
            t.ctx.set_transform(at);
            let line = t.s.line.clone();
            t.ctx.set_stroke(line);
            t.ctx.stroke_path(&own);
        });
    }
    fn image(&mut self, p: Arc<Pixmap>, [sx, sy, sw, sh, dx, dy, dw, dh]: [f64; 8]) {
        if sw == 0.0 || sh == 0.0 {
            return;
        }
        let at = self.s.at;
        let paint = Affine::translate((dx, dy)) * Affine::scale_non_uniform(dw / sw, dh / sh) * Affine::translate((-sx, -sy));
        let r = Rect::from_points((dx, dy), (dx + dw, dy + dh));
        // Whole pixels need no smoothing
        let c = (at * paint).as_coeffs();
        let exact = c[0] == 1.0 && c[1] == 0.0 && c[2] == 0.0 && c[3] == 1.0 && c[4].fract() == 0.0 && c[5].fract() == 0.0;
        let quality = if exact { ImageQuality::Low } else { self.s.smooth };
        self.draw(&mut |t, alpha| {
            t.ctx.set_transform(at);
            t.ctx.set_paint(Image { image: ImageSource::Pixmap(p.clone()), sampler: ImageSampler { x_extend: Extend::Pad, y_extend: Extend::Pad, quality, alpha } });
            t.ctx.set_paint_transform(paint);
            t.ctx.set_fill_rule(Fill::NonZero);
            t.ctx.fill_rect(&r);
        });
    }
    fn restore(&mut self) {
        let Some(s) = self.saved.pop() else { return };
        while self.clips.len() > s.clips {
            self.clips.pop();
            self.ctx.pop_clip();
        }
        self.s = s;
    }
}

fn arc(p: &mut BezPath, m: Affine, center: Point, radii: Vec2, turn: f64, from: f64, to: f64, back: bool) {
    let round = std::f64::consts::TAU;
    let mut sweep = to - from;
    if !back && sweep >= round || back && -sweep >= round {
        sweep = if back { -round } else { round };
    } else {
        sweep = sweep.rem_euclid(round);
        if sweep == 0.0 && to != from {
            sweep = round;
        }
        if back && sweep > 0.0 && sweep < round {
            sweep -= round;
        } else if back {
            sweep = -sweep;
        }
    }
    let a = Curve { center, radii, start_angle: from, sweep_angle: sweep, x_rotation: turn };
    let own = a.to_path(0.05 / m.as_coeffs().iter().take(4).fold(1.0f64, |a, b| a.max(b.abs())));
    for e in own.elements() {
        let e = m * *e;
        p.push(match e {
            PathEl::MoveTo(q) if !p.elements().is_empty() => PathEl::LineTo(q),
            e => e,
        });
    }
}

fn round_rect(x: f64, y: f64, w: f64, h: f64, [a, b, c, d]: [Vec2; 4]) -> BezPath {
    // How far a curve's handles reach to look like a quarter of a circle
    let k = 1.0 - 0.552_284_75;
    let (r, u) = (x + w, y + h);
    let mut p = BezPath::new();
    p.move_to((x + a.x, y));
    p.line_to((r - b.x, y));
    p.curve_to((r - b.x * k, y), (r, y + b.y * k), (r, y + b.y));
    p.line_to((r, u - c.y));
    p.curve_to((r, u - c.y * k), (r - c.x * k, u), (r - c.x, u));
    p.line_to((x + d.x, u));
    p.curve_to((x + d.x * k, u), (x, u - d.y * k), (x, u - d.y));
    p.line_to((x, y + a.y));
    p.curve_to((x, y + a.y * k), (x + a.x * k, y), (x + a.x, y));
    p.close_path();
    p
}

impl Canvases {
    pub fn new_fonts(&mut self) {
        self.text.cache.clear();
    }
    pub fn rest(&mut self) {
        for c in self.all.values_mut() {
            if c.todo.as_ref().is_some_and(|t| t.drawn) {
                c.settle(self.glyphs.get_or_insert_with(Resources::new));
            }
            if let Some(t) = &mut c.todo
                && (t.ctx.width() != 0 || t.ctx.height() != 0)
            {
                t.ctx = context(0, 0);
            }
        }
        self.glyphs = None;
        self.text.cache.clear();
        self.text.cache.shrink_to_fit();
    }
    pub fn news(&mut self, n: usize) {
        if self.text.news != n {
            self.text.news = n;
            self.new_fonts();
        }
    }
    pub fn size(&mut self, id: u32, w: u32, h: u32) {
        self.all.insert(id, Canvas::new(w, h));
    }
    pub fn free(&mut self, id: u32) {
        self.all.remove(&id);
    }
    pub fn put(&mut self, id: u32, px: Pixmap) {
        self.place(id, Arc::new(px));
    }
    pub fn place(&mut self, id: u32, px: Arc<Pixmap>) {
        self.all.insert(id, Canvas { px, todo: None });
    }
    /// Keeps a picture that came with a message, under a number that scripts do not give out themselves.
    pub fn keep(&mut self, px: Arc<Pixmap>) -> u32 {
        self.kept += 1;
        let id = 1 << 31 | self.kept;
        self.place(id, px);
        id
    }
    /// The picture as it is now.
    pub fn picture(&mut self, id: u32) -> Option<Arc<Pixmap>> {
        let c = self.all.get_mut(&id)?;
        c.settle(self.glyphs.get_or_insert_with(Resources::new));
        Some(c.px.clone())
    }
    /// The pixels, to change by hand.
    pub fn pixels(&mut self, id: u32) -> Option<&mut Pixmap> {
        self.picture(id)?;
        let p = Arc::make_mut(&mut self.all.get_mut(&id)?.px);
        p.set_may_have_transparency(true);
        Some(p)
    }

    /// Whether a point is in the current path, or on its line.
    pub fn hit(&mut self, id: u32, x: f64, y: f64, line: bool, even: bool) -> bool {
        let Some(t) = self.all.get_mut(&id).map(|c| c.todo()) else { return false };
        let p = Point::new(x, y);
        if line {
            let at = t.s.at;
            return at.determinant() != 0.0 && stroke(at.inverse() * &t.path, &t.s.line, &StrokeOpts::default(), 0.1).contains(at.inverse() * p);
        }
        // Open parts count as closed, and a point on the edge is inside
        let mut all = BezPath::new();
        for e in t.path.elements() {
            if matches!(e, PathEl::MoveTo(_)) && !matches!(all.elements().last(), None | Some(PathEl::ClosePath | PathEl::MoveTo(_))) {
                all.close_path();
            }
            all.push(*e);
        }
        if !matches!(all.elements().last(), None | Some(PathEl::ClosePath | PathEl::MoveTo(_))) {
            all.close_path();
        }
        if all.segments().any(|s| s.nearest(p, 1e-6).distance_sq < 1e-10) {
            return true;
        }
        let w = all.winding(p);
        if even { w % 2 != 0 } else { w != 0 }
    }

    pub fn run(&mut self, id: u32, list: &[f64], strings: &[&str], fonts: &Mutex<FontContext>) {
        let glyphs = self.glyphs.get_or_insert_with(Resources::new);
        let mut r = Reader { n: list, at: 0, strings };
        while r.at < list.len() {
            let op = r.f() as u8;
            // Other pictures are looked up before this one is borrowed
            let mut other = None;
            if op == 38 || op == 22 && r.n.get(r.at + 1) == Some(&3.0) {
                let i = if op == 38 { r.f() } else { r.n[r.at + 2] } as u32;
                if let Some(o) = self.all.get_mut(&i) {
                    o.settle(glyphs);
                    other = Some(o.px.clone());
                }
            }
            let Some(c) = self.all.get_mut(&id) else { return };
            let (mut clips, mut before) = (vec![], None);
            let draws = matches!(op, 14 | 15 | 17 | 18 | 19 | 37 | 38);
            if draws {
                let t = c.todo();
                // A mode that also changes what lies outside the shape draws on its own, and the clips then choose which part of the result to keep
                if op != 19 && matches!(t.s.blend.compose, Compose::SrcIn | Compose::SrcOut | Compose::DestIn | Compose::DestAtop | Compose::Copy | Compose::Clear) && !t.clips.is_empty() {
                    c.settle(glyphs);
                    let t = c.todo();
                    clips = std::mem::take(&mut t.clips);
                    t.ctx.reset();
                    before = Some(c.px.clone());
                }
                let t = c.todo();
                if (op == 19 || t.s.blend != BlendMode::default()) && !t.over {
                    // This needs to see what is there already
                    c.settle(glyphs);
                    let px = c.px.clone();
                    let t = c.todo();
                    let whole = op == 19 && t.clips.is_empty() && covers(t.s.at, &r.n[r.at..], t.full());
                    if whole {
                        t.ctx.reset();
                        let p = Arc::make_mut(&mut c.px);
                        p.data_as_u8_slice_mut().fill(0);
                        p.set_may_have_transparency(true);
                        r.at += 4;
                        continue;
                    }
                    t.ctx.reset();
                    t.whole(px);
                    t.clip_again();
                    t.over = true;
                }
            }
            let t = c.todo();
            let m = t.local();
            match op {
                0 => {
                    let mut s = t.s.clone();
                    s.clips = t.clips.len();
                    t.saved.push(s);
                }
                1 => t.restore(),
                2 => t.s.at = r.affine(),
                3 => t.path = BezPath::new(),
                4 => t.path.move_to(m * r.point()),
                5 => {
                    let p = m * r.point();
                    if t.path.elements().is_empty() { t.path.move_to(p) } else { t.path.line_to(p) }
                }
                6 => {
                    let (a, b) = (m * r.point(), m * r.point());
                    if t.path.elements().is_empty() { t.path.move_to(a) }
                    t.path.quad_to(a, b);
                }
                7 => {
                    let (a, b, c) = (m * r.point(), m * r.point(), m * r.point());
                    if t.path.elements().is_empty() { t.path.move_to(a) }
                    t.path.curve_to(a, b, c);
                }
                8 => {
                    let [x, y, rx, ry, turn, a, b, back] = r.many();
                    arc(&mut t.path, m, Point::new(x, y), Vec2::new(rx, ry), turn, a, b, back != 0.0);
                }
                9 => {
                    let (a, b, radius) = (r.point(), r.point(), r.f());
                    arc_to(&mut t.path, m, a, b, radius);
                }
                11 => {
                    let [x, y, w, h] = r.many();
                    t.path.move_to(m * Point::new(x, y));
                    for p in [(x + w, y), (x + w, y + h), (x, y + h)] { t.path.line_to(m * Point::from(p)) }
                    t.path.close_path();
                    t.path.move_to(m * Point::new(x, y));
                }
                12 => {
                    let [x, y, w, h, back] = r.many();
                    let radii: [Vec2; 4] = std::array::from_fn(|_| Vec2::new(r.f(), r.f()));
                    let p = round_rect(x, y, w, h, radii);
                    t.path.extend(m * if back != 0.0 { p.reverse_subpaths() } else { p });
                    t.path.move_to(m * Point::new(x, y));
                }
                13 => if !t.path.elements().is_empty() { t.path.close_path() },
                14 => {
                    let rule = if r.f() != 0.0 { Fill::EvenOdd } else { Fill::NonZero };
                    let p = std::mem::take(&mut t.path);
                    t.fill(&p, rule);
                    t.path = p;
                }
                15 => {
                    let p = std::mem::take(&mut t.path);
                    t.stroke(&p);
                    t.path = p;
                }
                16 => {
                    let rule = if r.f() != 0.0 { Fill::EvenOdd } else { Fill::NonZero };
                    t.ctx.set_transform(Affine::IDENTITY);
                    t.ctx.set_fill_rule(rule);
                    t.ctx.push_clip_path(&t.path);
                    t.clips.push((t.path.clone(), rule));
                }
                17 => {
                    let [x, y, w, h] = r.many();
                    let p = t.s.at * Rect::from_points((x, y), (x + w, y + h)).to_path(0.1);
                    t.fill(&p, Fill::NonZero);
                }
                18 => {
                    let [x, y, w, h] = r.many();
                    let mut p = BezPath::new();
                    p.move_to((x, y));
                    p.line_to((x + w, y));
                    if h != 0.0 && w != 0.0 {
                        p.line_to((x + w, y + h));
                        p.line_to((x, y + h));
                        p.close_path();
                    } else {
                        p.line_to((x + w, y + h));
                    }
                    let p = t.s.at * p;
                    // The line goes there and back, so it has no ends
                    let line = t.s.line.clone();
                    if h == 0.0 || w == 0.0 {
                        let c = if line.join == Join::Round { Cap::Round } else { Cap::Butt };
                        (t.s.line.start_cap, t.s.line.end_cap) = (c, c);
                    }
                    t.stroke(&p);
                    t.s.line = line;
                }
                19 => {
                    let [x, y, w, h] = r.many();
                    t.drawn = true;
                    t.ctx.set_transform(t.s.at);
                    let p = Rect::from_points((x, y), (x + w, y + h)).to_path(0.1);
                    t.ctx.push_layer(Some(&p), Some(BlendMode::new(Mix::Normal, Compose::DestOut)), None, None, None);
                    t.ctx.set_paint(Color::BLACK);
                    t.ctx.set_fill_rule(Fill::NonZero);
                    t.ctx.fill_path(&p);
                    t.ctx.pop_layer();
                }
                20 => t.s.fill = Brush::Color(r.color()),
                21 => t.s.stroke = Brush::Color(r.color()),
                22 => {
                    let [line, kind] = r.many();
                    let b = brush(&mut r, kind as u8, other);
                    if line != 0.0 { t.s.stroke = b } else { t.s.fill = b }
                }
                25 => t.s.alpha = r.f() as f32,
                26 => t.s.blend = blend(r.f() as usize),
                27 => t.s.line.width = r.f(),
                28 => {
                    let c = [Cap::Butt, Cap::Round, Cap::Square][(r.f() as usize).min(2)];
                    (t.s.line.start_cap, t.s.line.end_cap) = (c, c);
                }
                29 => t.s.line.join = [Join::Miter, Join::Round, Join::Bevel][(r.f() as usize).min(2)],
                30 => t.s.line.miter_limit = r.f(),
                31 => {
                    let n = r.f() as usize;
                    t.s.line.dash_pattern = (0..n).map(|_| r.f()).collect();
                    t.s.line.dash_offset = r.f();
                }
                32 => {
                    t.s.shadow = r.color();
                    t.s.blur = r.f() as f32;
                    t.s.offset = Vec2::new(r.f(), r.f());
                }
                33 => {
                    let css = r.str().to_string();
                    let [align, base, rtl, space, words, look] = r.many();
                    t.s.font = Font { css, align: align as u8, base: base as u8, rtl: rtl != 0.0, space: space as f32, words: words as f32, look: look as u8 };
                }
                35 => t.s.smooth = [ImageQuality::Low, ImageQuality::Medium, ImageQuality::High][(r.f() as usize).min(2)],
                36 => t.s.filter = filter(r.str()),
                37 => {
                    let (line, s, [x, y, most]) = (r.f() != 0.0, r.str(), r.many());
                    let l = self.text.layout(s, &t.s.font, fonts);
                    let mut at = Affine::translate((x, y));
                    let w = l.full_width() as f64;
                    if most >= 0.0 && w > most {
                        at *= Affine::scale_non_uniform((most / w).max(1e-6), 1.0);
                    }
                    let from = start(&l, &t.s.font);
                    let whole = t.s.at * at * Affine::translate((from.0, from.1));
                    t.draw(&mut |t, a| glyphs_of(t, glyphs, &l, whole, line, a));
                }
                38 => {
                    let v = r.many();
                    if let Some(p) = other { t.image(p, v) }
                }
                40 => { let p = std::mem::take(&mut t.path); t.kept.push(p); }
                41 => t.path = t.kept.pop().unwrap_or_default(),
                42 => if let Ok(p) = BezPath::from_svg(r.str()) { t.path.extend(m * p) },
                43 => { let e = m_extra(&t.extra) * r.affine(); t.extra.push(e); }
                44 => { t.extra.pop(); }
                45 => {
                    while t.clips.pop().is_some() { t.ctx.pop_clip() }
                    t.ctx.reset();
                    (t.s, t.drawn, t.over) = (State::default(), false, false);
                    t.saved.clear();
                    t.path = BezPath::new();
                    let p = Arc::make_mut(&mut c.px);
                    p.data_as_u8_slice_mut().fill(0);
                    p.set_may_have_transparency(true);
                }
                _ => return,
            }
            if !clips.is_empty() {
                let t = c.todo();
                t.clips = vec![];
                let before = before.take();
                c.settle(glyphs);
                let after = c.px.clone();
                let t = c.todo();
                t.clips = clips;
                t.ctx.reset();
                if let Some(p) = before { t.whole(p) }
                t.clip_again();
                for (mode, p) in [(Compose::DestOut, None), (Compose::Plus, Some(after))] {
                    t.ctx.push_layer(None, Some(BlendMode::new(Mix::Normal, mode)), None, None, None);
                    match p {
                        Some(p) => t.whole(p),
                        None => { t.ctx.set_paint(Color::BLACK); let all = t.full(); t.ctx.fill_rect(&all); }
                    }
                    t.ctx.pop_layer();
                }
                (t.drawn, t.over) = (true, true);
                c.settle(glyphs);
            }
        }
    }

    /// The width of a text, how far its ink reaches left, right, up and down, its font's ascent and descent, and how far the alphabetic baseline lies above the point the text is placed at. The first is `NaN` for a font that is not valid.
    pub fn measure(&mut self, text: &str, css: &str, align: u8, base: u8, rtl: bool, space: f32, words: f32, look: u8, fonts: &Mutex<FontContext>) -> [f64; 8] {
        let font = Font { css: css.into(), align, base, rtl, space, words, look };
        let l = self.text.layout(text, &font, fonts);
        let from = start(&l, &font);
        let mut ink: Option<Rect> = None;
        let mut rise = (0.0f32, 0.0f32);
        for line in l.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else { continue };
                let (f, m) = (run.run().font(), run.run().font_metrics());
                rise = (rise.0.max(m.ascent), rise.1.max(m.descent));
                let Ok(face) = skrifa::FontRef::from_index(f.data.as_ref(), f.index) else { continue };
                use skrifa::MetadataProvider;
                let coords: &[skrifa::instance::NormalizedCoord] = &run.run().normalized_coords().iter().map(|c| skrifa::instance::NormalizedCoord::from_bits(bytemuck::cast(*c))).collect::<Vec<_>>();
                let g = face.glyph_metrics(skrifa::instance::Size::new(run.run().font_size()), skrifa::instance::LocationRef::new(coords));
                for q in run.positioned_glyphs() {
                    if let Some(b) = g.bounds(skrifa::GlyphId::new(q.id)) && (b.x_max > b.x_min) {
                        let r = Rect::new((q.x + b.x_min) as f64, (q.y - b.y_max) as f64, (q.x + b.x_max) as f64, (q.y - b.y_min) as f64);
                        ink = Some(ink.map_or(r, |i| i.union(r)));
                    }
                }
            }
        }
        let i = ink.unwrap_or(Rect::ZERO) + Vec2::new(from.0, from.1);
        let up = l.lines().next().map_or(0.0, |l| l.metrics().baseline) as f64 + from.1;
        let i = if ink.is_none() { Rect::ZERO } else { i };
        [l.full_width() as f64, -i.x0, i.x1, -i.y0, i.y1, rise.0 as f64 - up, rise.1 as f64 + up, -up]
    }
}

fn m_extra(e: &[Affine]) -> Affine {
    e.last().copied().unwrap_or_default()
}

/// Whether a rectangle covers the whole canvas.
fn covers(m: Affine, r: &[f64], all: Rect) -> bool {
    let c = m.as_coeffs();
    if c[1] != 0.0 || c[2] != 0.0 || r.len() < 4 {
        return false;
    }
    let b = m.transform_rect_bbox(Rect::from_points((r[0], r[1]), (r[0] + r[2], r[1] + r[3])));
    b.x0 <= 0.0 && b.y0 <= 0.0 && b.x1 >= all.x1 && b.y1 >= all.y1
}

fn arc_to(p: &mut BezPath, m: Affine, a: Point, b: Point, radius: f64) {
    let last = match p.elements().last() {
        Some(PathEl::MoveTo(q) | PathEl::LineTo(q) | PathEl::QuadTo(_, q) | PathEl::CurveTo(_, _, q)) => *q,
        _ => {
            p.move_to(m * a);
            return;
        }
    };
    if m.determinant() == 0.0 {
        return;
    }
    let from = m.inverse() * last;
    let (u, v) = (from - a, b - a);
    let cross = u.cross(v);
    if u.hypot() == 0.0 || v.hypot() == 0.0 || radius == 0.0 || cross.abs() < 1e-9 {
        p.line_to(m * a);
        return;
    }
    let (u, v) = (u.normalize(), v.normalize());
    let d = radius / (u.dot(v).clamp(-1.0, 1.0).acos() / 2.0).tan();
    let (s, e) = (a + u * d, a + v * d);
    p.line_to(m * s);
    let arc = SvgArc { from: s, to: e, radii: Vec2::new(radius, radius), x_rotation: 0.0, large_arc: false, sweep: cross < 0.0 };
    if let Some(arc) = Curve::from_svg_arc(&arc) {
        for el in arc.append_iter(0.05) {
            p.push(m * el);
        }
    }
}

fn brush(r: &mut Reader, kind: u8, other: Option<Arc<Pixmap>>) -> Brush {
    if kind == 3 {
        let [_, x, y] = r.many();
        let m = r.affine();
        return other.map_or(Brush::Color(Color::TRANSPARENT), |p| Brush::Pattern(p, x != 0.0, y != 0.0, m));
    }
    let [a, b, c, d, e, f] = r.many();
    let n = r.f() as usize;
    let stops: Vec<ColorStop> = (0..n).map(|_| { let at = r.f() as f32; ColorStop::from((at, r.color())) }).collect();
    let nothing = match kind { 0 => (a, b) == (c, d), 1 => (a, b, c) == (d, e, f), _ => false };
    if stops.is_empty() || nothing {
        return Brush::Color(Color::TRANSPARENT);
    }
    let mut at = Affine::IDENTITY;
    let mut g = match kind {
        0 => Gradient::new_linear((a, b), (c, d)),
        1 => Gradient::new_two_point_radial((a, b), c as f32, (d, e), f as f32),
        _ => {
            at = Affine::rotate_about(a, Point::new(b, c));
            Gradient::new_sweep((b, c), 0.0, std::f32::consts::TAU)
        }
    }
    .with_stops(stops.as_slice());
    g.interpolation_alpha_space = InterpolationAlphaSpace::Unpremultiplied;
    Brush::Gradient(g, at)
}

fn blend(i: usize) -> BlendMode {
    use Compose as C;
    use Mix as M;
    let compose = [C::SrcOver, C::SrcIn, C::SrcOut, C::SrcAtop, C::DestOver, C::DestIn, C::DestOut, C::DestAtop, C::Plus, C::Copy, C::Xor];
    if i == 26 {
        return BlendMode::new(M::Normal, C::Clear);
    }
    let mix = [M::Multiply, M::Screen, M::Overlay, M::Darken, M::Lighten, M::ColorDodge, M::ColorBurn, M::HardLight, M::SoftLight, M::Difference, M::Exclusion, M::Hue, M::Saturation, M::Color, M::Luminosity];
    match compose.get(i) {
        Some(c) => BlendMode::new(M::Normal, *c),
        None => mix.get(i - compose.len()).map_or(BlendMode::default(), |m| BlendMode::new(*m, C::SrcOver)),
    }
}

/// Reads `filter`, for the functions that take one number and for drop shadows without a colour name of more than one word.
fn filter(css: &str) -> Option<Filter> {
    use anyrender::filters::FilterEffect;
    let mut graph = FilterGraph::new();
    for part in css.split(')').map(str::trim).filter(|p| !p.is_empty() && *p != "none") {
        let (name, arg) = part.split_once('(')?;
        let arg = arg.trim();
        let num = |s: &str| -> Option<f32> {
            let s = s.trim();
            for (unit, k) in [("%", 0.01), ("px", 1.0), ("rad", 1.0), ("deg", std::f32::consts::PI / 180.0), ("turn", std::f32::consts::TAU)] {
                if let Some(n) = s.strip_suffix(unit) { return n.trim().parse::<f32>().ok().map(|n| n * k); }
            }
            s.parse().ok()
        };
        let v = if arg.is_empty() { if matches!(name, "blur" | "hue-rotate") { 0.0 } else { 1.0 } } else { num(arg).unwrap_or(f32::NAN) };
        let color = |e: FilterEffect| match e { FilterEffect::ColorMatrix(m) => Some(FilterPrimitive::ColorMatrix { matrix: m.0 }), _ => None };
        if v.is_nan() {
            return None;
        }
        let p = match name.trim() {
            "blur" => FilterPrimitive::GaussianBlur { std_deviation_x: v, std_deviation_y: v, edge_mode: EdgeMode::None },
            "brightness" => color(FilterEffect::brightness(v))?,
            "contrast" => color(FilterEffect::contrast(v))?,
            "grayscale" => color(FilterEffect::grayscale(v.min(1.0)))?,
            "hue-rotate" => color(FilterEffect::hue_rotate(v))?,
            "invert" => color(FilterEffect::invert(v.min(1.0)))?,
            "opacity" => color(FilterEffect::opacity(v.min(1.0)))?,
            "saturate" => color(FilterEffect::saturate(v))?,
            "sepia" => color(FilterEffect::sepia(v.min(1.0)))?,
            _ => return None,
        };
        graph.add(p, None);
    }
    (!graph.primitives().is_empty()).then(|| Filter { graph: Arc::new(graph) })
}

/// Splits a `font` value into what Parley wants, or `None` if it is not one.
fn parse_font(css: &str) -> Option<(FontStyle, FontWeight, f32, &str)> {
    let (mut style, mut weight, mut rest) = (FontStyle::Normal, FontWeight::NORMAL, css.trim());
    loop {
        let (word, tail) = rest.split_once(char::is_whitespace)?;
        let tail = tail.trim_start();
        match word {
            "normal" | "small-caps" | "condensed" | "expanded" | "semi-condensed" | "semi-expanded" => {}
            "italic" => style = FontStyle::Italic,
            "oblique" => style = FontStyle::Oblique(None),
            "bold" | "bolder" => weight = FontWeight::BOLD,
            "lighter" => weight = FontWeight::LIGHT,
            w if w.parse::<f32>().is_ok() => weight = FontWeight::new(w.parse().ok()?),
            size => {
                let size = size.split('/').next()?;
                let n = size.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(size.len());
                let v: f32 = size[..n].parse().ok()?;
                let px = match &size[n..] { "px" => v, "pt" => v * 4.0 / 3.0, "pc" => v * 16.0, "in" => v * 96.0, "cm" => v * 96.0 / 2.54, "mm" => v * 96.0 / 25.4, "em" | "rem" => v * 16.0, "%" => v * 0.16, "vw" | "vh" => v * 8.0, _ => return None };
                // `12px / 1.5 Arial`
                let family = match tail.strip_prefix('/') { Some(t) => t.trim_start().split_once(char::is_whitespace)?.1.trim(), None => tail };
                return (!family.is_empty()).then_some((style, weight, px, family));
            }
        }
        rest = tail;
    }
}
pub fn valid_font(css: &str) -> bool {
    parse_font(css).is_some()
}

impl Text {
    fn layout(&mut self, text: &str, font: &Font, fonts: &Mutex<FontContext>) -> Arc<Layout<()>> {
        let key = (font.css.clone(), text.to_string(), [font.space.to_bits(), font.words.to_bits(), font.look as u32]);
        if let Some(l) = self.cache.get(&key) {
            return l.clone();
        }
        // White space becomes plain spaces
        let text: String = text.chars().filter(|c| *c != '\0').map(|c| if matches!(c, '\t' | '\n' | '\r' | '\u{b}' | '\u{c}') { ' ' } else { c }).collect();
        let (style, weight, size, family) = parse_font(&font.css).unwrap_or((FontStyle::Normal, FontWeight::NORMAL, 10.0, "sans-serif"));
        let mut fonts = fonts.lock().unwrap();
        let mut b = self.layouts.ranged_builder(&mut fonts, &text, 1.0, false);
        b.push_default(StyleProperty::FontFamily(FontFamily::Source(family.into())));
        b.push_default(StyleProperty::FontSize(size));
        b.push_default(StyleProperty::FontWeight(weight));
        b.push_default(StyleProperty::FontStyle(style));
        b.push_default(StyleProperty::LetterSpacing(font.space));
        b.push_default(StyleProperty::WordSpacing(font.words));
        let caps = ["", "\"smcp\"", "\"smcp\", \"c2sc\"", "\"pcap\"", "\"pcap\", \"c2pc\"", "\"unic\"", "\"titl\""][(font.look as usize & 15).min(6)];
        let features = match (caps, font.look & 16 != 0) { ("", false) => None, ("", true) => Some("\"kern\" 0".to_string()), (c, false) => Some(c.to_string()), (c, true) => Some(format!("{c}, \"kern\" 0")) };
        if let Some(f) = &features {
            b.push_default(StyleProperty::FontFeatures(parley::FontFeatures::Source(f.as_str().into())));
        }
        let mut l = b.build(&text);
        l.break_all_lines(None);
        let l = Arc::new(l);
        if self.cache.len() >= 256 {
            self.cache.clear();
        }
        self.cache.insert(key, l.clone());
        l
    }
}

/// Where the layout's corner goes for a text drawn at (0, 0).
fn start(l: &Layout<()>, font: &Font) -> (f64, f64) {
    let w = l.full_width() as f64;
    // 0 start, 1 end, 2 left, 3 right, 4 center
    let x = match (font.align, font.rtl) { (4, _) => -w / 2.0, (3, _) | (1, false) | (0, true) => -w, _ => 0.0 };
    let (mut up, mut down, mut line) = (0.0f64, 0.0f64, 0.0f64);
    if let Some(first) = l.lines().next() {
        let m = first.metrics();
        line = m.baseline as f64;
        for i in first.items() {
            if let PositionedLayoutItem::GlyphRun(g) = i {
                let m = g.run().font_metrics();
                (up, down) = (up.max(m.ascent as f64), down.max(m.descent as f64));
            }
        }
    }
    // 0 alphabetic, 1 top, 2 hanging, 3 middle, 4 ideographic, 5 bottom
    let y = match font.base { 1 => up, 2 => up * 0.8, 3 => (up - down) / 2.0, 4 | 5 => -down, _ => 0.0 };
    (x, y - line)
}

fn glyphs_of(t: &mut Todo, glyphs: &mut Resources, l: &Layout<()>, at: Affine, line: bool, alpha: f32) {
    let user = t.s.at;
    for item in l.lines().flat_map(|l| l.items().collect::<Vec<_>>()) {
        let PositionedLayoutItem::GlyphRun(run) = item else { continue };
        t.paint(line, alpha);
        let m = at.inverse() * user * *t.ctx.paint_transform();
        t.ctx.set_paint_transform(m);
        t.ctx.set_transform(at);
        let r = run.run();
        let list = run.positioned_glyphs().map(|g| vello_cpu::Glyph { id: g.id, x: g.x, y: g.y });
        let skew = r.synthesis().skew().map(|a| Affine::skew(-(a.to_radians().tan() as f64), 0.0)).unwrap_or_default();
        if line {
            let stroke = t.s.line.clone();
            t.ctx.set_stroke(stroke);
        }
        t.ctx.set_fill_rule(Fill::NonZero);
        let coords: Vec<_> = r.normalized_coords().iter().map(|c| bytemuck::cast(*c)).collect();
        let b = t.ctx.glyph_run(glyphs, r.font()).font_size(r.font_size()).hint(false).normalized_coords(&coords).glyph_transform(skew);
        let _ = if line { b.stroke_glyphs(list) } else { b.fill_glyphs(list) };
    }
}

impl Canvases {
    /// Makes a picture of a part of another one.
    pub fn copy(&mut self, to: u32, from: u32, [x, y, w, h]: [f64; 4], [tw, th]: [u32; 2], smooth: bool, flip: bool) {
        let Some(px) = self.picture(from) else { return };
        let mut c = Canvas::new(tw, th);
        if [x, y] == [0.0, 0.0] && (w as u32, h as u32) == (px.width() as u32, px.height() as u32) && (tw, th) == (w as u32, h as u32) && !flip {
            c.px = px;
        } else {
            let t = c.todo();
            t.s.smooth = if smooth { ImageQuality::Medium } else { ImageQuality::Low };
            if flip {
                t.s.at = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, th as f64]);
            }
            // Only the part that is there
            let (l, u, r, b) = (x.max(0.0), y.max(0.0), (x + w).min(px.width() as f64), (y + h).min(px.height() as f64));
            if l < r && u < b {
                let (kx, ky) = (tw as f64 / w, th as f64 / h);
                t.image(px, [l, u, r - l, b - u, (l - x) * kx, (u - y) * ky, (r - l) * kx, (b - u) * ky]);
            }
            c.settle(self.glyphs.get_or_insert_with(Resources::new));
            c.todo = None;
        }
        self.all.insert(to, c);
    }
}

/// The pixels of a canvas, for the painter of the page.
pub struct Picture(pub Arc<Pixmap>);
impl AsRef<[u8]> for Picture {
    fn as_ref(&self) -> &[u8] {
        self.0.data_as_u8_slice()
    }
}

/// Copies a rectangle out, with plain colours. What lies outside stays as it is.
pub fn read(px: &Pixmap, x: i64, y: i64, w: i64, h: i64, out: &mut [u8]) {
    let (pw, ph) = (px.width() as i64, px.height() as i64);
    let (l, r) = (x.max(0), (x + w).min(pw));
    if l >= r {
        return;
    }
    let data = px.data_as_u8_slice();
    for row in y.max(0)..(y + h).min(ph) {
        let from = &data[((row * pw + l) * 4) as usize..((row * pw + r) * 4) as usize];
        let at = (((row - y) * w + l - x) * 4) as usize;
        let to = &mut out[at..at + from.len()];
        for (t, f) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
            *t = match f[3] {
                255 => *f,
                0 => [0; 4],
                a => { let u = |v: u8| ((v as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8; [u(f[0]), u(f[1]), u(f[2]), a] }
            };
        }
    }
}
/// Copies a rectangle in.
pub fn write(px: &mut Pixmap, data: &[u8], wide: usize, [sx, sy, w, h, x, y]: [i64; 6]) {
    let (pw, ph) = (px.width() as i64, px.height() as i64);
    let (l, r) = (x.max(0), (x + w).min(pw));
    if l >= r {
        return;
    }
    let out = px.data_as_u8_slice_mut();
    for row in y.max(0)..(y + h).min(ph) {
        let from = (((sy + row - y) * wide as i64 + sx + l - x) * 4) as usize;
        let n = ((r - l) * 4) as usize;
        let at = ((row * pw + l) * 4) as usize;
        for (t, f) in out[at..at + n].as_chunks_mut::<4>().0.iter_mut().zip(data[from..from + n].as_chunks::<4>().0) {
            let a = f[3] as u32;
            let m = |v: u8| ((v as u32 * a + 127) / 255) as u8;
            *t = if a == 255 { *f } else { [m(f[0]), m(f[1]), m(f[2]), f[3]] };
        }
    }
}

/// Writes a PNG file, or a JPEG file if `quality` is not negative.
pub fn encode(px: &Pixmap, quality: f64) -> Option<Vec<u8>> {
    let (w, h) = (px.width() as u32, px.height() as u32);
    let mut out = vec![];
    if quality >= 0.0 {
        // Without transparency, on black
        let rgb: Vec<u8> = px.data().iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, (quality as u8).clamp(1, 100)).encode(&rgb, w, h, image::ExtendedColorType::Rgb8).ok()?;
    } else {
        let mut data = vec![0; w as usize * h as usize * 4];
        read(px, 0, 0, w as i64, h as i64, &mut data);
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Fast);
        e.write_header().ok()?.write_image_data(&data).ok()?;
    }
    Some(out)
}

/// Draws an SVG picture in its own size.
pub fn svg(s: &blitz_dom::node::SvgImageData) -> Option<Pixmap> {
    use anyrender::ImageRenderer;
    let z = s.tree.size();
    let (w, h) = (z.width().ceil() as u32, z.height().ceil() as u32);
    if w == 0 || h == 0 || w > MOST || h > MOST {
        return None;
    }
    let mut out = vec![0; w as usize * h as usize * 4];
    let mut r = anyrender_vello_cpu::VelloCpuImageRenderer::single(w, h);
    r.render(|scene| anyrender_svg::render_svg_tree(scene, &s.tree, Affine::IDENTITY), &mut out);
    let mut p = Pixmap::new(w as u16, h as u16);
    p.data_as_u8_slice_mut().copy_from_slice(&out);
    p.set_may_have_transparency(true);
    Some(p)
}

/// Reads a picture file.
pub fn decode(bytes: &[u8]) -> Option<Pixmap> {
    match image::load_from_memory(bytes) {
        Ok(i) => {
            let i = i.into_rgba8();
            let (w, h) = (i.width(), i.height());
            let mut raw = i.into_raw();
            vello_common::pixmap::premultiply_rgba8(&mut raw);
            pixmap(w, h, raw)
        }
        Err(_) => svg(&blitz_dom::node::SvgImageData::from_data(bytes, &Default::default(), &Default::default()).ok()?),
    }
}
pub fn pixmap(w: u32, h: u32, rgba: Vec<u8>) -> Option<Pixmap> {
    let mut p = Pixmap::new(w.try_into().ok()?, h.try_into().ok()?);
    let n = p.data_as_u8_slice().len();
    p.data_as_u8_slice_mut().copy_from_slice(rgba.get(..n)?);
    p.set_may_have_transparency(true);
    Some(p)
}
