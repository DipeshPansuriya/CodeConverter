//! Who calls, followed through the written text (row 2983): where a function
//! gets it (`.claim(..)`, or a function that returns it) and whether what it
//! got goes anywhere: into a comparison, into a call (a query value, a request
//! sent on), or into a place that is written. A value that is only bound,
//! wrapped, printed or asked whether it is there has gone nowhere.
//!
//! This shows that the value is used, not that it is compared with the same
//! thing as in the source: that rests on the translator converting a function
//! whole or leaving a stub.

use std::collections::{BTreeMap, BTreeSet};

use syn::parse::Parser as _;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};

use super::Bindings;

/// What one function does with who calls.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Use {
    /// Some value it got went somewhere.
    pub(super) used: bool,
    /// Some value it got went nowhere.
    pub(super) dropped: bool,
    /// It hands the value to its own caller.
    pub(super) returned: bool,
}

/// Methods that give back what they were given, or a part or form of it: the
/// value has not gone anywhere yet.
const PASSING: &[&str] = &[
    "all",
    "and_then",
    "any",
    "as_deref",
    "as_mut",
    "as_ref",
    "as_str",
    "bytes",
    "clone",
    "cloned",
    "collect",
    "copied",
    "expect",
    "filter",
    "into",
    "into_iter",
    "is_empty",
    "is_none",
    "is_some",
    "is_some_and",
    "iter",
    "map",
    "map_err",
    "ok",
    "ok_or",
    "ok_or_else",
    "parse",
    "strip_prefix",
    "strip_suffix",
    "then",
    "to_owned",
    "to_string",
    "trim",
    "trim_end_matches",
    "unwrap",
    "unwrap_or",
    "unwrap_or_default",
    "unwrap_or_else",
];

/// Methods that compare what they are called on.
const COMPARING: &[&str] = &["cmp", "eq", "ne"];

/// The reads of who calls that a value may carry.
type Read = BTreeSet<usize>;

/// `sources`: the names of the functions this body calls that return who calls.
pub(super) fn of(block: &syn::Block, sources: &BTreeSet<&str>) -> Use {
    let mut flow = Flow {
        sources,
        locals: BTreeMap::new(),
        reads: 0,
        used: Read::new(),
        returned: Read::new(),
    };
    let last = flow.block(block);
    flow.returned.extend(last);
    Use {
        used: !flow.used.is_empty(),
        dropped: (0..flow.reads).any(|r| !flow.used.contains(&r) && !flow.returned.contains(&r)),
        returned: !flow.returned.is_empty(),
    }
}

struct Flow<'a> {
    sources: &'a BTreeSet<&'a str>,
    locals: BTreeMap<String, Read>,
    reads: usize,
    used: Read,
    returned: Read,
}

impl Flow<'_> {
    fn read(&mut self) -> usize {
        self.reads += 1;
        self.reads - 1
    }

    fn bind(&mut self, pattern: &syn::Pat, value: &Read) {
        let mut names = Bindings(Vec::new());
        names.visit_pat(pattern);
        for name in names.0 {
            self.locals.insert(name, value.clone());
        }
    }

    fn block(&mut self, block: &syn::Block) -> Read {
        let mut last = Read::new();
        for statement in &block.stmts {
            last = Read::new();
            match statement {
                syn::Stmt::Local(local) => {
                    let mut value = Read::new();
                    if let Some(init) = &local.init {
                        value = self.expr(&init.expr);
                        if let Some((_, other)) = &init.diverge {
                            self.expr(other);
                        }
                    }
                    self.bind(&local.pat, &value);
                }
                syn::Stmt::Expr(expr, semicolon) => {
                    let value = self.expr(expr);
                    if semicolon.is_none() {
                        last = value;
                    }
                }
                syn::Stmt::Macro(m) => {
                    self.inside(&m.mac);
                }
                syn::Stmt::Item(_) => {}
            }
        }
        last
    }

    /// Only `vec![..]` keeps what it is given; a text that is formatted or
    /// logged goes nowhere.
    fn inside(&mut self, mac: &syn::Macro) -> Read {
        let mut value = Read::new();
        if mac.path.is_ident("vec") {
            let list = Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
            for item in list.parse2(mac.tokens.clone()).iter().flatten() {
                value.extend(self.expr(item));
            }
        }
        value
    }

    /// The arguments of a call; a closure is given what the call is made on.
    fn arguments<'e>(
        &mut self,
        arguments: impl IntoIterator<Item = &'e syn::Expr>,
        on: &Read,
    ) -> Read {
        let mut value = Read::new();
        for argument in arguments {
            if let syn::Expr::Closure(closure) = argument {
                for input in &closure.inputs {
                    self.bind(input, on);
                }
                value.extend(self.expr(&closure.body));
            } else {
                value.extend(self.expr(argument));
            }
        }
        value
    }

    fn expr(&mut self, expr: &syn::Expr) -> Read {
        match expr {
            syn::Expr::Path(p) => p
                .path
                .get_ident()
                .and_then(|name| self.locals.get(&name.to_string()))
                .cloned()
                .unwrap_or_default(),
            syn::Expr::MethodCall(e) => {
                let mut on = self.expr(&e.receiver);
                let given = self.arguments(&e.args, &on);
                let name = e.method.to_string();
                if name == "claim" || self.sources.contains(name.as_str()) {
                    self.used.extend(given);
                    on.insert(self.read());
                } else if PASSING.contains(&name.as_str()) {
                    on.extend(given);
                } else {
                    if COMPARING.contains(&name.as_str()) {
                        self.used.extend(on.iter().copied());
                    }
                    self.used.extend(given);
                }
                on
            }
            syn::Expr::Call(e) => {
                let called = match &*e.func {
                    syn::Expr::Path(p) => Some(&p.path),
                    other => {
                        self.expr(other);
                        None
                    }
                };
                let mut given = self.arguments(&e.args, &Read::new());
                let Some(path) = called else { return given };
                let mut names = path.segments.iter().rev().map(|s| s.ident.to_string());
                let name = names.next().unwrap_or_default();
                if self.sources.contains(name.as_str()) {
                    self.used.extend(given);
                    return Read::from([self.read()]);
                }
                // `Some(x)`, `Val::Int(x)`, `Into::into(x)`: still the value.
                let wrapped = matches!(name.as_str(), "Some" | "Ok" | "Err" | "into" | "from")
                    || names.next().is_some_and(|of| of == "Val");
                if wrapped {
                    return given;
                }
                self.used.append(&mut given);
                Read::new()
            }
            syn::Expr::Binary(e) => {
                let mut both = self.expr(&e.left);
                both.extend(self.expr(&e.right));
                use syn::BinOp::{Eq, Ge, Gt, Le, Lt, Ne};
                if matches!(e.op, Eq(_) | Ne(_) | Lt(_) | Le(_) | Gt(_) | Ge(_)) {
                    self.used.append(&mut both);
                }
                both
            }
            syn::Expr::Assign(e) => {
                let value = self.expr(&e.right);
                match &*e.left {
                    syn::Expr::Path(p) if p.path.get_ident().is_some() => {
                        let name = p.path.get_ident().map(ToString::to_string);
                        self.locals.insert(name.unwrap_or_default(), value);
                    }
                    place => {
                        self.expr(place);
                        self.used.extend(value);
                    }
                }
                Read::new()
            }
            syn::Expr::Let(e) => {
                let value = self.expr(&e.expr);
                self.bind(&e.pat, &value);
                Read::new()
            }
            syn::Expr::If(e) => {
                self.expr(&e.cond);
                let mut value = self.block(&e.then_branch);
                if let Some((_, other)) = &e.else_branch {
                    value.extend(self.expr(other));
                }
                value
            }
            syn::Expr::Match(e) => {
                let on = self.expr(&e.expr);
                let mut value = Read::new();
                for arm in &e.arms {
                    // `Some(1) =>` compares.
                    let mut literal = Literal(false);
                    literal.visit_pat(&arm.pat);
                    if literal.0 {
                        self.used.extend(on.iter().copied());
                    }
                    self.bind(&arm.pat, &on);
                    if let syn::Pat::Guard(guarded) = &arm.pat {
                        self.expr(&guarded.guard);
                    }
                    value.extend(self.expr(&arm.body));
                }
                value
            }
            syn::Expr::ForLoop(e) => {
                let over = self.expr(&e.expr);
                self.bind(&e.pat, &over);
                self.block(&e.body);
                Read::new()
            }
            syn::Expr::While(e) => {
                self.expr(&e.cond);
                self.block(&e.body);
                Read::new()
            }
            syn::Expr::Loop(e) => self.block(&e.body),
            syn::Expr::Block(e) => self.block(&e.block),
            syn::Expr::Unsafe(e) => self.block(&e.block),
            syn::Expr::Async(e) => self.block(&e.block),
            syn::Expr::Return(e) => {
                if let Some(value) = &e.expr {
                    let value = self.expr(value);
                    self.returned.extend(value);
                }
                Read::new()
            }
            syn::Expr::Macro(e) => self.inside(&e.mac),
            // `&x`, `x?`, `x.await`, `x.field`, a struct, a tuple: what its
            // parts carry.
            other => {
                let mut parts = Parts {
                    flow: self,
                    value: Read::new(),
                };
                visit::visit_expr(&mut parts, other);
                parts.value
            }
        }
    }
}

struct Parts<'f, 'a> {
    flow: &'f mut Flow<'a>,
    value: Read,
}

impl<'ast> Visit<'ast> for Parts<'_, '_> {
    fn visit_expr(&mut self, expr: &'ast syn::Expr) {
        let carried = self.flow.expr(expr);
        self.value.extend(carried);
    }
}

struct Literal(bool);

impl<'ast> Visit<'ast> for Literal {
    fn visit_expr_lit(&mut self, _: &'ast syn::ExprLit) {
        self.0 = true;
    }
}
