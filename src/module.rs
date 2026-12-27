//! JavaScriptCore's C API cannot load ES modules, so this turns each one into a function.
//! Imported names become reads from the other module's namespace, so they stay live as the standard asks.
use oxc_allocator::Allocator;
use oxc_ast::AstKind;
use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_semantic::{ScopeFlags, SemanticBuilder};
use oxc_span::{GetSpan, SourceType, Span};
use std::fmt::Write as _;

pub struct Module {
    pub body: String,
    pub deps: Vec<String>,
}

#[derive(Default)]
struct Edits(Vec<(u32, u32, String)>);
impl Edits {
    fn put(&mut self, s: Span, t: impl Into<String>) {
        self.0.push((s.start, s.end, t.into()));
    }
    fn apply_into(mut self, code: &str, out: &mut String) {
        self.0.sort_by_key(|e| (e.0, e.1));
        let mut at = 0;
        for (a, b, t) in self.0 {
            if (a as usize) < at {
                continue;
            }
            out.push_str(&code[at..a as usize]);
            out.push_str(&t);
            at = b as usize;
        }
        out.push_str(&code[at..]);
    }
    fn apply(self, code: &str) -> String {
        let mut out = String::with_capacity(code.len() + 1024);
        self.apply_into(code, &mut out);
        out
    }
}

/// import(), import.meta, and whether the top level awaits
struct Finder<'e> {
    edits: &'e mut Edits,
    imp: &'e str,
    meta: &'e str,
    depth: usize,
    awaits: bool,
}
impl<'a> Visit<'a> for Finder<'_> {
    fn visit_import_expression(&mut self, e: &ImportExpression<'a>) {
        self.edits.put(Span::new(e.span.start, e.span.start + 6), self.imp);
        walk::walk_import_expression(self, e);
    }
    fn visit_import_meta(&mut self, m: &ImportMeta) {
        if !self.meta.is_empty() {
            self.edits.put(m.span, self.meta);
        }
    }
    fn visit_function(&mut self, f: &Function<'a>, flags: ScopeFlags) {
        self.depth += 1;
        walk::walk_function(self, f, flags);
        self.depth -= 1;
    }
    fn visit_arrow_function_expression(&mut self, f: &ArrowFunctionExpression<'a>) {
        self.depth += 1;
        walk::walk_arrow_function_expression(self, f);
        self.depth -= 1;
    }
    fn visit_await_expression(&mut self, e: &AwaitExpression<'a>) {
        self.awaits |= self.depth == 0;
        walk::walk_await_expression(self, e);
    }
    fn visit_for_of_statement(&mut self, e: &ForOfStatement<'a>) {
        self.awaits |= self.depth == 0 && e.r#await;
        walk::walk_for_of_statement(self, e);
    }
}

fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => { o.push('\\'); o.push(c); }
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\u{2028}' => o.push_str("\\u2028"),
            '\u{2029}' => o.push_str("\\u2029"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn source<'a>(s: &'a StringLiteral<'_>) -> &'a str {
    s.value.as_str().unwrap_or("")
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn has_dynamic_import(code: &str) -> bool {
    let b = code.as_bytes();
    let mut from = 0;
    while let Some(rel) = code[from..].find("import") {
        let pos = from + rel;
        from = pos + 6;
        if pos > 0 && is_ident_byte(b[pos - 1]) {
            continue;
        }
        let mut i = pos + 6;
        if i < b.len() && is_ident_byte(b[i]) {
            continue;
        }
        while i < b.len() {
            match b[i] {
                b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c => i += 1,
                b'/' if i + 1 < b.len() && b[i + 1] == b'/' => {
                    i += 2;
                    while i < b.len() && b[i] != b'\n' && b[i] != b'\r' {
                        if b[i] == 0xe2 && i + 2 < b.len() && b[i + 1] == 0x80 && (b[i + 2] == 0xa8 || b[i + 2] == 0xa9) {
                            i += 3;
                            break;
                        }
                        i += 1;
                    }
                }
                b'/' if i + 1 < b.len() && b[i + 1] == b'*' => {
                    i += 2;
                    while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                        i += 1;
                    }
                    if i + 1 < b.len() {
                        i += 2;
                    } else {
                        i = b.len();
                    }
                }
                b'(' => return true,
                x if x >= 0x80 => return true,
                _ => break,
            }
        }
    }
    false
}

/// A classic script can only contain `import(...)`.
pub fn script(code: &str) -> Option<String> {
    if !has_dynamic_import(code) {
        return None;
    }
    let a = Allocator::default();
    let p = Parser::new(&a, code, SourceType::default()).parse();
    let mut edits = Edits::default();
    if !p.fatal_error {
        Finder { edits: &mut edits, imp: "__import", meta: "", depth: 0, awaits: false }.visit_program(&p.program);
    }
    drop(p);
    drop(a);
    if code.len() > 32_768 {
        crate::collect_memory(true);
    }
    (!edits.0.is_empty()).then(|| edits.apply(code))
}

pub fn module(code: &str) -> Result<Module, String> {
    let a = Allocator::default();
    let p = Parser::new(&a, code, SourceType::mjs()).parse();
    if p.fatal_error || !p.diagnostics.is_empty() {
        let err = p.diagnostics.first().map_or("could not be parsed".into(), |e| e.to_string());
        drop(p);
        drop(a);
        if code.len() > 32_768 {
            crate::collect_memory(true);
        }
        return Err(err);
    }
    let program = &p.program;
    let needs_semantic = program.body.iter().any(|s| {
        matches!(s, Statement::ImportDeclaration(d) if d.specifiers.as_ref().is_some_and(|sp| !sp.is_empty()))
    });
    let sem = needs_semantic.then(|| SemanticBuilder::new().with_build_nodes(true).build(program).semantic);
    let mut edits = Edits::default();
    let mut deps: Vec<String> = vec![];
    let mut head = String::new(); // runs first: what this module exports
    let mut stars = String::new();
    let mut idx = 0usize;
    let pfx = loop {
        let cand = format!("__v{idx}_");
        if !code.contains(&cand) {
            break cand;
        }
        idx += 1;
    };
    let (id_d, id_x, id_i, id_m, id_e, id_f) = (
        format!("{pfx}d"),
        format!("{pfx}x"),
        format!("{pfx}i"),
        format!("{pfx}m"),
        format!("{pfx}e"),
        format!("{pfx}f"),
    );
    let mut dep = |s: &str| deps.iter().position(|d| d == s).unwrap_or_else(|| { deps.push(s.into()); deps.len() - 1 });
    let export = |head: &mut String, name: &str, value: &str| head.push_str(&format!("{id_e}({},()=>{value});", quote(name)));
    // Names that come from another module, and what to write instead
    let mut foreign: Vec<(String, String)> = vec![];

    for s in &program.body {
        if let Statement::ImportDeclaration(d) = s {
            let n = dep(source(&d.source));
            edits.put(d.span, "");
            if let Some(sem) = &sem {
                let (nodes, scoping) = (sem.nodes(), sem.scoping());
                for sp in d.specifiers.iter().flatten() {
                    let (local, to) = match sp {
                        ImportDeclarationSpecifier::ImportSpecifier(x) => (&x.local, format!("{id_d}[{n}][{}]", quote(&x.imported.name()))),
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(x) => (&x.local, format!("{id_d}[{n}].default")),
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(x) => (&x.local, format!("{id_d}[{n}]")),
                    };
                    foreign.push((local.name.to_string(), to.clone()));
                    for r in scoping.get_resolved_references(local.symbol_id()) {
                        let id = r.node_id();
                        let span = nodes.kind(id).span();
                        match nodes.parent_kind(id) {
                            AstKind::ObjectProperty(p) if p.shorthand => edits.put(p.span, format!("{}:{to}", local.name)),
                            AstKind::CallExpression(c) if c.callee.span() == span => edits.put(span, format!("(0,{to})")),
                            AstKind::TaggedTemplateExpression(c) if c.tag.span() == span => edits.put(span, format!("(0,{to})")),
                            AstKind::ExportSpecifier(_) => {}
                            _ => edits.put(span, to.clone()),
                        }
                    }
                }
            }
        }
    }
    drop(sem);
    for s in &program.body {
        match s {
            Statement::ExportFromDeclaration(d) => {
                let n = dep(source(&d.source));
                for x in &d.specifiers {
                    export(&mut head, &x.exported.name(), &format!("{id_d}[{n}][{}]", quote(&x.local.name())));
                }
                edits.put(d.span, "");
            }
            Statement::ExportDeclaration(d) => {
                let inner = &d.declaration;
                edits.put(Span::new(d.span.start, inner.span().start), "");
                let mut names = vec![];
                match inner {
                    Declaration::VariableDeclaration(v) => v.declarations.iter().for_each(|x| x.id.get_binding_identifiers().iter().for_each(|b| names.push(b.name.to_string()))),
                    Declaration::FunctionDeclaration(f) => names.extend(f.id.as_ref().map(|i| i.name.to_string())),
                    Declaration::ClassDeclaration(c) => names.extend(c.id.as_ref().map(|i| i.name.to_string())),
                    _ => {}
                }
                names.iter().for_each(|n| export(&mut head, n, n));
            }
            Statement::ExportNamedDeclaration(d) => {
                for x in &d.specifiers {
                    let local = x.local.name().to_string();
                    let v = foreign.iter().find(|f| f.0 == local).map_or(local.clone(), |f| f.1.clone());
                    export(&mut head, &x.exported.name(), &v);
                }
                edits.put(d.span, "");
            }
            Statement::ExportDefaultDeclaration(d) => {
                let inner = d.declaration.span();
                let cut = Span::new(d.span.start, inner.start);
                let name = match &d.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(f) => match &f.id {
                        Some(i) => Some(i.name.to_string()),
                        None => {
                            // An unnamed function is hoisted too, so it needs a name of its own
                            edits.put(cut, "");
                            edits.put(Span::new(f.params.span.start, f.params.span.start), format!(" {id_f}"));
                            export(&mut head, "default", &id_f);
                            continue;
                        }
                    },
                    ExportDefaultDeclarationKind::ClassDeclaration(c) => c.id.as_ref().map(|i| i.name.to_string()),
                    _ => None,
                };
                match name {
                    Some(n) => {
                        edits.put(cut, "");
                        export(&mut head, "default", &n);
                    }
                    None => {
                        edits.put(cut, format!("const {id_f} = ("));
                        edits.put(Span::new(inner.end, d.span.end), ");");
                        export(&mut head, "default", &id_f);
                    }
                }
            }
            Statement::ExportAllDeclaration(d) => {
                let n = dep(source(&d.source));
                match &d.exported {
                    Some(name) => export(&mut head, &name.name(), &format!("{id_d}[{n}]")),
                    None => stars.push_str(&format!("for(const k in {id_d}[{n}])if(k!==\"default\"&&!(k in {id_x})){id_e}(k,()=>{id_d}[{n}][k]);")),
                }
                edits.put(d.span, "");
            }
            _ => {}
        }
    }
    let mut f = Finder { edits: &mut edits, imp: &id_i, meta: &id_m, depth: 0, awaits: false };
    f.visit_program(program);
    let is_async = if f.awaits { "async " } else { "" };
    drop(p);
    drop(a);
    if code.len() > 32_768 {
        crate::collect_memory(true);
    }
    let extra: usize = edits.0.iter().map(|(a, b, t)| t.len().saturating_sub((*b - *a) as usize)).sum();
    let mut body = String::with_capacity(code.len() + head.len() + stars.len() + extra + 160);
    // Everything before the module's own text stays on the first line, so line numbers in errors are right
    let _ = write!(
        body,
        "({is_async}function({id_d},{id_x},{id_i},{id_m}){{\"use strict\";const {id_e}=(k,g)=>Object.defineProperty({id_x},k,{{get:g,enumerable:true,configurable:true}});{head}{stars}"
    );
    edits.apply_into(code, &mut body);
    body.push_str("\n})");
    Ok(Module { body, deps })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rewrites() {
        let m = module("import d, {a as b, c} from './x'; import * as n from 'y'; export {b, k as default}; export * from 'z'; let k = {b, q: c}; b(1); { let c = 2; c } c`t`; n.z(import.meta.url); import('w')").unwrap();
        assert_eq!(m.deps, ["./x", "y", "z"]);
        for part in ["{b:__v0_d[0][\"a\"], q: __v0_d[0][\"c\"]}", "(0,__v0_d[0][\"a\"])(1)", "{ let c = 2; c }", "(0,__v0_d[0][\"c\"])`t`", "__v0_d[1].z(__v0_m.url)", "__v0_i('w')", "__v0_e(\"b\",()=>__v0_d[0][\"a\"]);", "__v0_e(\"default\",()=>k);", "for(const k in __v0_d[2])"] {
            assert!(m.body.contains(part), "{part}\n{}", m.body);
        }
        let m = module("export default function(a){return a}\nexport default_;").err();
        assert!(m.is_some());
        let m = module("export default function(a){return a}\nexport const {x, y: [z]} = {}, w = await 1").unwrap();
        assert!(m.body.starts_with("(async function") && m.body.contains("function __v0_f(a){return a}") && m.body.contains("__v0_e(\"z\",()=>z)"), "{}", m.body);
        let ga = module("export default async function(a){return a}").unwrap();
        assert!(ga.body.contains("async function __v0_f(a){return a}"), "{}", ga.body);
        let gg = module("export default function*(a){yield a}").unwrap();
        assert!(gg.body.contains("function* __v0_f(a){yield a}"), "{}", gg.body);
        assert!(module("export default class {}").unwrap().body.contains("const __v0_f = (class {});"));
        let col = module("function __e() {} const __v0_e = 1; export default function() { return [__e, __v0_e]; }").unwrap();
        assert!(col.body.starts_with("(function(__v1_d,__v1_x,__v1_i,__v1_m)") && col.body.contains("function __v1_f()"), "{}", col.body);
        let a = Allocator::default();
        let parsed = Parser::new(&a, &col.body, SourceType::default()).parse();
        assert!(!parsed.fatal_error && parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let sem = SemanticBuilder::new().with_check_syntax_error(true).build(&parsed.program);
        assert!(sem.diagnostics.is_empty(), "{:?}", sem.diagnostics);
        assert_eq!(script("x('import');"), None);
        assert_eq!(script("import('a')").unwrap(), "__import('a')");
    }
}
