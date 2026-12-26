//! The boxes of inline elements: where each one lies on each line, with its padding and border (added by Vein).
use crate::Node;
use crate::text::parley::TextLayout;
use blitz_traits::node_id::NodeId;
use parley::PositionedLayoutItem;
use style::computed_values::direction::T as Direction;
use style::values::computed::{BorderSideWidth, BorderStyle, CSSPixelLength};
use stylo_taffy::CopyStyleGetters;
use taffy::Rect;

/// Marks in the id of an inline box that is only the start or end edge of the element with that id.
/// The top bits of a node id count how often its slot was used again, and never get this far.
pub(crate) const START: u64 = 1 << 63;
pub(crate) const END: u64 = 1 << 62;

/// The element an inline box is an edge of, and whether it is the start edge.
pub fn edge(id: u64) -> Option<(NodeId, bool)> {
    (id & (START | END) != 0).then(|| (NodeId::from_u64(id & !(START | END)), id & START != 0))
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Edge {
    pub margin: f32,
    pub border: f32,
    pub padding: f32,
}

/// The width of a border, which a style of `none` takes away.
fn line_width(width: &BorderSideWidth, style: BorderStyle) -> f32 {
    if style.none_or_hidden() { 0.0 } else { width.0.to_f32_px() }
}

pub(crate) fn edge_sizes(node: &Node, start: bool, width: f32) -> Edge {
    let Some(s) = node.primary_styles() else { return Edge::default() };
    let left = start == (s.clone_direction() == Direction::Ltr);
    let (m, p, b) = (s.get_margin(), s.get_padding(), s.get_border());
    let (m, p, b) = if left { (&m.margin_left, &p.padding_left, line_width(&b.border_left_width, b.border_left_style)) } else { (&m.margin_right, &p.padding_right, line_width(&b.border_right_width, b.border_right_style)) };
    let base = CSSPixelLength::new(width);
    let margin = match m {
        style::values::generics::length::GenericMargin::LengthPercentage(l) => l.resolve(base).px(),
        _ => 0.0,
    };
    Edge { margin, border: b, padding: p.0.resolve(base).px() }
}

/// Whether the start and the end of an inline element take up room.
pub(crate) fn has_edges(node: &Node) -> (bool, bool) {
    // A percentage counts whatever it is a percentage of
    let some = |e: Edge| e.margin != 0.0 || e.border != 0.0 || e.padding != 0.0;
    (some(edge_sizes(node, true, 100.0)), some(edge_sizes(node, false, 100.0)))
}

/// The part of an inline element that is on one line.
#[derive(Clone, Debug)]
pub struct InlineFragment {
    pub node: NodeId,
    pub line: usize,
    /// Its border box from the content box of the inline root, in the layout's own (scaled) pixels
    pub rect: Rect<f32>,
    /// In CSS pixels. Left and right are only there on the fragments that have those edges.
    pub border: Rect<f32>,
    pub padding: Rect<f32>,
    pub first: bool,
    pub last: bool,
}

/// The fragments of the inline elements in `root`, parents before their children. `wanted` leaves out others.
pub fn inline_fragments(root: &Node, text: &TextLayout, wanted: impl Fn(&Node) -> bool) -> Vec<InlineFragment> {
    let scale = text.layout.scale();
    let width = root.final_layout().content_box_width();
    let mut out: Vec<InlineFragment> = Vec::new();
    // For the last text node seen: its wanted ancestors, outermost first
    let mut path: Vec<NodeId> = Vec::new();
    let mut path_of = None;
    for (n, line) in text.layout.lines().enumerate() {
        let from = out.len();
        // Baseline, ascent and descent of each fragment, once a run of its own is seen
        let mut own: Vec<Option<(f32, f32, f32)>> = Vec::new();
        for item in line.items() {
            let (id, x0, x1, run, side) = match &item {
                PositionedLayoutItem::GlyphRun(r) => {
                    let m = r.run().font_metrics();
                    (r.style().brush.id, r.offset(), r.offset() + r.advance(), Some((r.baseline(), m.ascent, m.descent)), None)
                }
                PositionedLayoutItem::InlineBox(b) => match edge(b.id) {
                    Some((id, start)) => (id, b.x, b.x + b.width, None, Some(start)),
                    None => {
                        let id = NodeId::from_u64(b.id);
                        (root.with(id).parent.unwrap_or(root.id), b.x, b.x + b.width, None, None)
                    }
                },
            };
            if path_of != Some(id) {
                path_of = Some(id);
                path.clear();
                let mut at = id;
                while at != root.id {
                    let node = root.with(at);
                    if node.is_element() && node.is_non_atomic_inline() && wanted(node) {
                        path.push(at);
                    }
                    match node.parent {
                        Some(p) => at = p,
                        None => break,
                    }
                }
                path.reverse();
            }
            for &p in &path {
                let (mut x0, mut x1) = (x0, x1);
                if p == id && let Some(start) = side {
                    let node = root.with(p);
                    let m = edge_sizes(node, start, width).margin * scale;
                    let ltr = node.primary_styles().is_none_or(|s| s.clone_direction() == Direction::Ltr);
                    if start == ltr { x0 += m } else { x1 -= m }
                }
                let i = match out[from..].iter().position(|f| f.node == p) {
                    Some(i) => {
                        let r = &mut out[from + i].rect;
                        r.left = r.left.min(x0);
                        r.right = r.right.max(x1);
                        i
                    }
                    None => {
                        let rect = Rect { left: x0, right: x1, top: 0.0, bottom: 0.0 };
                        let first = !out.iter().any(|f| f.node == p);
                        out.push(InlineFragment { node: p, line: n, rect, border: Rect::ZERO, padding: Rect::ZERO, first, last: true });
                        own.push(None);
                        out.len() - 1 - from
                    }
                };
                if p == id && run.is_some() {
                    own[i] = own[i].or(run);
                }
            }
        }
        for i in from..out.len() {
            let node = out[i].node;
            if !out[i].first {
                for f in out[..from].iter_mut().filter(|f| f.node == node) {
                    f.last = false;
                }
            }
            let Some(s) = root.with(node).primary_styles() else { continue };
            let size = s.get_font().font_size.used_size().px() * scale;
            let (baseline, up, down) = own[i - from].unwrap_or((line.metrics().baseline, size * 0.95, size * 0.25));
            let base = CSSPixelLength::new(width);
            let (p, b) = (s.get_padding(), s.get_border());
            let f = &mut out[i];
            f.padding.top = p.padding_top.0.resolve(base).px();
            f.padding.bottom = p.padding_bottom.0.resolve(base).px();
            f.border.top = line_width(&b.border_top_width, b.border_top_style);
            f.border.bottom = line_width(&b.border_bottom_width, b.border_bottom_style);
            f.rect.top = baseline - up - (f.padding.top + f.border.top) * scale;
            f.rect.bottom = baseline + down + (f.padding.bottom + f.border.bottom) * scale;
        }
    }
    for f in &mut out {
        let node = root.with(f.node);
        let ltr = node.primary_styles().is_none_or(|s| s.clone_direction() == Direction::Ltr);
        let (start, end) = (edge_sizes(node, true, width), edge_sizes(node, false, width));
        let (left, right) = if ltr { (f.first.then_some(start), f.last.then_some(end)) } else { (f.last.then_some(end), f.first.then_some(start)) };
        let (left, right) = (left.unwrap_or_default(), right.unwrap_or_default());
        (f.border.left, f.border.right) = (left.border, right.border);
        (f.padding.left, f.padding.right) = (left.padding, right.padding);
    }
    out
}
