//! CSS counters and quotes in the `content` of pseudo-elements (added by Vein).
//!
//! A document only pays for this once a pseudo-element asks for a counter or a quote.
use crate::BaseDocument;
use crate::layout::damage::ALL_DAMAGE;
use blitz_traits::node_id::NodeId;
use std::collections::HashMap;
use style::counter_style::{CounterStyle, Symbol};
use style::properties::ComputedValues;
use stylo_taffy::CopyStyleGetters;
use style::values::generics::counters::{Content, ContentItem};

#[derive(Default)]
struct Counters {
    /// The values of each name, innermost last, with the parent of the element that made each one
    values: HashMap<String, Vec<(NodeId, i32)>>,
    quotes: usize,
    out: HashMap<(NodeId, usize), String>,
}

impl BaseDocument {
    /// Works out the text of every pseudo-element that has a counter or a quote, and marks those that changed.
    pub(crate) fn resolve_counters(&mut self) {
        let mut c = Counters::default();
        self.count(self.root_node().id, &mut c);
        for key in c.out.iter().filter(|(k, v)| self.counter_text.get(k) != Some(v)).map(|(k, _)| *k) {
            self.nodes[key.0].insert_damage(ALL_DAMAGE);
        }
        self.counter_text = c.out;
    }

    fn count(&self, parent: NodeId, c: &mut Counters) {
        for id in self.nodes[parent].children.iter().copied() {
            let node = &self.nodes[id];
            if !node.is_element() {
                continue;
            }
            let Some(style) = node.primary_styles() else { continue };
            if style.clone_display().is_none() {
                continue;
            }
            let tag = node.element_data().map(|e| e.name.local.to_string());
            if matches!(tag.as_deref(), Some("ol" | "ul" | "menu")) {
                c.reset("list-item", parent, 0);
            }
            c.apply(&style, parent);
            if tag.as_deref() == Some("li") {
                c.add("list-item", parent, 1);
            }
            drop(style);
            let pseudo = |i: usize| node.try_stylo_element_data().and_then(|s| s.get()).and_then(|d| d.styles.pseudos.as_array()[i].clone());
            // These are the other way round in Stylo's list
            if let Some(s) = pseudo(1) {
                c.pseudo(&s, id, 1);
            }
            self.count(id, c);
            if let Some(s) = pseudo(0) {
                c.pseudo(&s, id, 0);
            }
            // What the children made ends with them
            for l in c.values.values_mut() {
                while l.last().is_some_and(|(p, _)| *p == id) {
                    l.pop();
                }
            }
        }
    }
}

impl Counters {
    fn reset(&mut self, name: &str, parent: NodeId, value: i32) {
        let l = self.values.entry(name.into()).or_default();
        match l.last_mut() {
            Some((p, v)) if *p == parent => *v = value,
            _ => l.push((parent, value)),
        }
    }
    fn change(&mut self, name: &str, parent: NodeId, f: impl FnOnce(i32) -> i32) {
        let l = self.values.entry(name.into()).or_default();
        if l.is_empty() {
            l.push((parent, 0));
        }
        let v = &mut l.last_mut().unwrap().1;
        *v = f(*v);
    }
    fn add(&mut self, name: &str, parent: NodeId, n: i32) {
        self.change(name, parent, |v| v.saturating_add(n));
    }
    fn apply(&mut self, style: &ComputedValues, parent: NodeId) {
        let s = style.get_counters();
        for p in s.counter_reset.iter() {
            self.reset(&p.name.0, parent, if p.is_reversed { 0 } else { p.value });
        }
        for p in s.counter_increment.iter() {
            self.add(&p.name.0, parent, p.value);
        }
        for p in s.counter_set.iter() {
            self.change(&p.name.0, parent, |_| p.value);
        }
    }
    fn pseudo(&mut self, style: &ComputedValues, owner: NodeId, which: usize) {
        self.apply(style, owner);
        let Content::Items(items) = &style.get_counters().content else { return };
        let items = &items.items[0..items.alt_start];
        if !items.iter().any(is_dynamic) {
            return;
        }
        let mut text = String::new();
        for i in items {
            match i {
                ContentItem::String(s) => text.push_str(s),
                ContentItem::Counter(name, style) => text.push_str(&show(self.values.get(&*name.0).and_then(|l| l.last()).map_or(0, |v| v.1), style)),
                ContentItem::Counters(name, between, style) => {
                    let all: Vec<String> = self.values.get(&*name.0).map(|l| l.iter().map(|v| show(v.1, style)).collect()).unwrap_or_default();
                    text.push_str(&if all.is_empty() { show(0, style) } else { all.join(between) });
                }
                ContentItem::OpenQuote => {
                    text.push(if self.quotes == 0 { '“' } else { '‘' });
                    self.quotes += 1;
                }
                ContentItem::CloseQuote => {
                    self.quotes = self.quotes.saturating_sub(1);
                    text.push(if self.quotes == 0 { '”' } else { '’' });
                }
                ContentItem::NoOpenQuote => self.quotes += 1,
                ContentItem::NoCloseQuote => self.quotes = self.quotes.saturating_sub(1),
                _ => {}
            }
        }
        self.out.insert((owner, which), text);
    }
}

pub(crate) fn is_dynamic<I>(i: &ContentItem<I>) -> bool {
    !matches!(i, ContentItem::String(_) | ContentItem::Image(_))
}

fn letters(n: i32, first: u32, count: i32) -> Option<String> {
    let (mut n, mut s) = (n, vec![]);
    if n < 1 {
        return None;
    }
    while n > 0 {
        n -= 1;
        s.push(char::from_u32(first + (n % count) as u32)?);
        n /= count;
    }
    Some(s.iter().rev().collect())
}
fn roman(mut n: i32) -> Option<String> {
    if !(1..4000).contains(&n) {
        return None;
    }
    let mut s = String::new();
    for (v, t) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
        while n >= v {
            s.push_str(t);
            n -= v;
        }
    }
    Some(s)
}
fn show(n: i32, style: &CounterStyle) -> String {
    match style {
        CounterStyle::None => String::new(),
        CounterStyle::String(s) => s.as_ref().to_string(),
        CounterStyle::Symbols { symbols, .. } => match symbols.0.get((n - 1).rem_euclid(symbols.0.len().max(1) as i32) as usize) {
            Some(Symbol::String(s)) => s.to_string(),
            Some(Symbol::Ident(i)) => i.0.to_string(),
            None => n.to_string(),
        },
        CounterStyle::Name(name) => match &*name.0 {
            "disc" => Some("•".into()),
            "circle" => Some("◦".into()),
            "square" => Some("▪".into()),
            "disclosure-open" => Some("▾".into()),
            "disclosure-closed" => Some("▸".into()),
            "decimal-leading-zero" => Some(format!("{}{:02}", if n < 0 { "-" } else { "" }, n.abs())),
            "lower-alpha" | "lower-latin" => letters(n, 'a' as u32, 26),
            "upper-alpha" | "upper-latin" => letters(n, 'A' as u32, 26),
            "lower-roman" => roman(n),
            "upper-roman" => roman(n).map(|s| s.to_uppercase()),
            _ => None,
        }
        .unwrap_or_else(|| n.to_string()),
    }
}
