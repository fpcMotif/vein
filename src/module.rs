//! JavaScriptCore's C API cannot load ES modules, so this turns each one into a function.
//! Imported names become reads from the other module's namespace, so they stay live as the standard asks.
use oxc_allocator::Allocator;
use oxc_ast::AstKind;
use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_semantic::{ScopeFlags, SemanticBuilder};
use oxc_span::{GetSpan, SourceType, Span};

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
    fn apply(mut self, code: &str) -> String {
        self.0.sort_by_key(|e| (e.0, e.1));
        let (mut out, mut at) = (String::with_capacity(code.len() + 1024), 0);
        for (a, b, t) in self.0 {
            if (a as usize) < at {
                continue;
            }
            out.push_str(&code[at..a as usize]);
            out.push_str(&t);
            at = b as usize;
        }
        out.push_str(&code[at..]);
        out
    }
}

/// import(), import.meta, and whether the top level awaits
struct Finder<'e> {
    edits: &'e mut Edits,
    depth: usize,
    awaits: bool,
}
impl<'a> Visit<'a> for Finder<'_> {
    fn visit_import_expression(&mut self, e: &ImportExpression<'a>) {
        self.edits.put(Span::new(e.span.start, e.span.start + 6), "__import");
        walk::walk_import_expression(self, e);
    }
    fn visit_import_meta(&mut self, m: &ImportMeta) {
        self.edits.put(m.span, "__meta");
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

/// A classic script can only contain `import(...)`.
pub fn script(code: &str) -> Option<String> {
    if !code.contains("import") {
        return None;
    }
    let a = Allocator::default();
    let p = Parser::new(&a, code, SourceType::cjs()).parse();
    if p.fatal_error {
        return None;
    }
    let mut edits = Edits::default();
    Finder { edits: &mut edits, depth: 0, awaits: false }.visit_program(&p.program);
    (!edits.0.is_empty()).then(|| edits.apply(code))
}

pub fn module(code: &str) -> Result<Module, String> {
    let a = Allocator::default();
    let p = Parser::new(&a, code, SourceType::mjs()).parse();
    if p.fatal_error || !p.diagnostics.is_empty() {
        return Err(p.diagnostics.first().map_or("could not be parsed".into(), |e| e.to_string()));
    }
    let program = &p.program;
    let sem = SemanticBuilder::new().with_build_nodes(true).build(program).semantic;
    let (nodes, scoping) = (sem.nodes(), sem.scoping());
    let mut edits = Edits::default();
    let mut deps: Vec<String> = vec![];
    let mut head = String::new(); // runs first: what this module exports
    let mut stars = String::new();
    let mut dep = |s: &str| deps.iter().position(|d| d == s).unwrap_or_else(|| { deps.push(s.into()); deps.len() - 1 });
    let export = |head: &mut String, name: &str, value: &str| head.push_str(&format!("__e({},()=>{value});", quote(name)));
    // Names that come from another module, and what to write instead
    let mut foreign: Vec<(String, String)> = vec![];

    for s in &program.body {
        if let Statement::ImportDeclaration(d) = s {
            let n = dep(source(&d.source));
            edits.put(d.span, "");
            for sp in d.specifiers.iter().flatten() {
                let (local, to) = match sp {
                    ImportDeclarationSpecifier::ImportSpecifier(x) => (&x.local, format!("__d[{n}][{}]", quote(&x.imported.name()))),
                    ImportDeclarationSpecifier::ImportDefaultSpecifier(x) => (&x.local, format!("__d[{n}].default")),
                    ImportDeclarationSpecifier::ImportNamespaceSpecifier(x) => (&x.local, format!("__d[{n}]")),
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
    for s in &program.body {
        match s {
            Statement::ExportFromDeclaration(d) => {
                let n = dep(source(&d.source));
                for x in &d.specifiers {
                    export(&mut head, &x.exported.name(), &format!("__d[{n}][{}]", quote(&x.local.name())));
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
                            edits.put(Span::new(f.params.span.start, f.params.span.start), " __default");
                            export(&mut head, "default", "__default");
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
                        edits.put(cut, "const __default = (");
                        edits.put(Span::new(inner.end, d.span.end), ");");
                        export(&mut head, "default", "__default");
                    }
                }
            }
            Statement::ExportAllDeclaration(d) => {
                let n = dep(source(&d.source));
                match &d.exported {
                    Some(name) => export(&mut head, &name.name(), &format!("__d[{n}]")),
                    None => stars.push_str(&format!("for(const k in __d[{n}])if(k!==\"default\"&&!(k in __x))__e(k,()=>__d[{n}][k]);")),
                }
                edits.put(d.span, "");
            }
            _ => {}
        }
    }
    let mut f = Finder { edits: &mut edits, depth: 0, awaits: false };
    f.visit_program(program);
    let is_async = if f.awaits { "async " } else { "" };
    let code = edits.apply(code);
    // Everything before the module's own text stays on the first line, so line numbers in errors are right
    let body = format!("({is_async}function(__d,__x,__import,__meta){{\"use strict\";const __e=(k,g)=>Object.defineProperty(__x,k,{{get:g,enumerable:true,configurable:true}});{head}{stars}{code}\n}})");
    Ok(Module { body, deps })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rewrites() {
        let m = module("import d, {a as b, c} from './x'; import * as n from 'y'; export {b, k as default}; export * from 'z'; let k = {b, q: c}; b(1); { let c = 2; c } c`t`; n.z(import.meta.url); import('w')").unwrap();
        assert_eq!(m.deps, ["./x", "y", "z"]);
        for part in ["{b:__d[0][\"a\"], q: __d[0][\"c\"]}", "(0,__d[0][\"a\"])(1)", "{ let c = 2; c }", "(0,__d[0][\"c\"])`t`", "__d[1].z(__meta.url)", "__import('w')", "__e(\"b\",()=>__d[0][\"a\"]);", "__e(\"default\",()=>k);", "for(const k in __d[2])"] {
            assert!(m.body.contains(part), "{part}\n{}", m.body);
        }
        let m = module("export default function(a){return a}\nexport default_;").err();
        assert!(m.is_some());
        let m = module("export default function(a){return a}\nexport const {x, y: [z]} = {}, w = await 1").unwrap();
        assert!(m.body.starts_with("(async function") && m.body.contains("function __default(a){return a}") && m.body.contains("__e(\"z\",()=>z)"), "{}", m.body);
        assert!(module("export default class {}").unwrap().body.contains("const __default = (class {});"));
        assert_eq!(script("x('import');"), None);
        assert_eq!(script("import('a')").unwrap(), "__import('a')");
    }
}
