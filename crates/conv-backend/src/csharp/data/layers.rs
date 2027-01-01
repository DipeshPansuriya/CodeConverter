//! What a layered project hands on (row 2996): a property that only returns
//! what its class keeps, as of a unit of work over repositories, and a method
//! that only gives a query of its context, which the caller goes on with.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use super::chains::member_of;
use super::read::{Code, all, children, text};
use crate::csharp::syntax;

/// `public T Property => name;`: the property is what `name` keeps.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Held {
    pub class: String,
    pub property: String,
    pub name: String,
}

/// `public IQueryable<E> Method() => context.Set.AsNoTracking();` with no
/// step that takes a value.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Given {
    pub class: String,
    pub method: String,
    pub element: String,
    /// The name that keeps the context.
    pub holder: String,
    /// `Items`, or `Set<Item>`.
    pub set: String,
    /// (operator, the member its `x => x.Member` names)
    pub steps: Vec<(String, Option<String>)>,
    /// The step that takes the method's `Expression<Func<E, bool>>`; with it
    /// the steps end in the query's own last call.
    #[serde(default)]
    pub asked: Option<usize>,
}

/// (interface, context): the interface can stand for the context, because a
/// call through it reaches the very member a call on the class does. No class
/// in the line has an explicit interface member or hides one with `new`, and
/// the interface and its bases give no member a body of their own.
pub(super) fn faces(code: &Code<'_>) -> Vec<(String, String)> {
    let mut classes: BTreeMap<String, Vec<(Node<'_>, &str)>> = BTreeMap::new();
    let mut interfaces: BTreeMap<String, Vec<(Node<'_>, &str)>> = BTreeMap::new();
    for (file, tree) in &code.files {
        for node in all(tree.root_node()) {
            let list = match node.kind() {
                "class_declaration" => &mut classes,
                "interface_declaration" => &mut interfaces,
                _ => continue,
            };
            if let Some(name) = node.child_by_field_name("name") {
                list.entry(syntax::bare(text(name, &file.text)))
                    .or_default()
                    .push((node, file.text.as_str()));
            }
        }
    }
    let bases = |node: Node<'_>, source: &str| -> Vec<String> {
        children(node)
            .into_iter()
            .filter(|c| c.kind() == "base_list")
            .flat_map(children)
            .map(|c| {
                let written = text(c, source);
                let head = written.split(['<', '(']).next().unwrap_or(written);
                head.rsplit('.').next().unwrap_or(head).trim().to_owned()
            })
            .collect()
    };
    // An interface and its bases, if none of them runs code of its own.
    let empty = |name: &str| {
        let mut waiting = vec![name.to_owned()];
        let mut seen = 0;
        while let Some(next) = waiting.pop() {
            seen += 1;
            if matches!(next.as_str(), "IDisposable" | "IAsyncDisposable") {
                continue;
            }
            match interfaces.get(&next).map(Vec::as_slice) {
                Some([(node, source)])
                    if seen < 16
                        && !all(*node)
                            .iter()
                            .any(|n| matches!(n.kind(), "block" | "arrow_expression_clause")) =>
                {
                    waiting.extend(bases(*node, source));
                }
                _ => return false,
            }
        }
        true
    };
    let mut found = Vec::new();
    for (class, parts) in &classes {
        let mut waiting = parts.clone();
        let mut listed = Vec::new();
        let mut plain = true;
        let mut at = 0;
        while at < waiting.len() && at < 16 {
            let (node, source) = waiting[at];
            at += 1;
            plain &= !all(node).iter().any(|n| {
                n.kind() == "explicit_interface_specifier"
                    || (n.kind() == "modifier" && text(*n, source) == "new")
            });
            for base in bases(node, source) {
                if interfaces.contains_key(&base) {
                    listed.push(base);
                } else if let Some(more) = classes.get(&base) {
                    waiting.extend(more.iter().copied());
                }
            }
        }
        if plain && at == waiting.len() {
            found.extend(
                listed
                    .into_iter()
                    .filter(|i| empty(i))
                    .map(|i| (i, class.clone())),
            );
        }
    }
    found
}

/// The classes of the project, each name with its one declaration. A name
/// declared twice (also `partial`) is left out.
fn classes<'c>(code: &'c Code<'_>) -> Vec<(String, Node<'c>, &'c str)> {
    let mut found: BTreeMap<String, Vec<(Node<'c>, &'c str)>> = BTreeMap::new();
    for (file, tree) in &code.files {
        for node in all(tree.root_node()) {
            if !matches!(node.kind(), "class_declaration" | "record_declaration") {
                continue;
            }
            if let Some(name) = node.child_by_field_name("name") {
                found
                    .entry(syntax::bare(text(name, &file.text)))
                    .or_default()
                    .push((node, file.text.as_str()));
            }
        }
    }
    found
        .into_iter()
        .filter_map(|(name, at)| match at.as_slice() {
            [(node, source)] => Some((name, *node, *source)),
            _ => None,
        })
        .collect()
}

fn has(node: Node<'_>, source: &str, words: &[&str]) -> bool {
    children(node)
        .iter()
        .any(|c| c.kind() == "modifier" && words.contains(&text(*c, source)))
}

/// The one expression of `=> x` or `{ return x; }`.
fn only_value(body: Node<'_>) -> Option<Node<'_>> {
    match body.kind() {
        "arrow_expression_clause" => children(body).first().copied(),
        "block" => match children(body).as_slice() {
            [only] if only.kind() == "return_statement" => children(*only).first().copied(),
            _ => None,
        },
        _ => None,
    }
}

/// Whether something outside a constructor gives the name a new value.
fn changed(class: Node<'_>, source: &str, name: &str) -> bool {
    let named = |n: Node<'_>| {
        let written = text(n, source);
        written.strip_prefix("this.").unwrap_or(written) == name
    };
    all(class).into_iter().any(|n| {
        let target = match n.kind() {
            "assignment_expression" => n.child_by_field_name("left"),
            "argument"
                if n.child(0)
                    .is_some_and(|c| matches!(c.kind(), "ref" | "out")) =>
            {
                children(n).last().copied()
            }
            _ => None,
        };
        if !target.is_some_and(named) {
            return false;
        }
        let mut above = n.parent();
        while let Some(at) = above {
            if at.kind() == "constructor_declaration" {
                return false;
            }
            above = at.parent();
        }
        true
    })
}

pub(super) fn held(code: &Code<'_>) -> Vec<Held> {
    let mut found = Vec::new();
    for (class, node, source) in classes(code) {
        // Through an interface C# calls an explicit member, not the public one.
        if all(node)
            .iter()
            .any(|n| n.kind() == "explicit_interface_specifier")
        {
            continue;
        }
        let Some(body) = node.child_by_field_name("body") else {
            continue;
        };
        for member in children(body) {
            if member.kind() != "property_declaration"
                || !has(member, source, &["public"])
                || has(
                    member,
                    source,
                    &["static", "virtual", "override", "abstract", "new"],
                )
            {
                continue;
            }
            let Some(property) = member.child_by_field_name("name") else {
                continue;
            };
            let Some(value) = member
                .child_by_field_name("value")
                .filter(|v| v.kind() == "arrow_expression_clause")
                .and_then(only_value)
            else {
                continue;
            };
            let written = text(value, source);
            let name = written.strip_prefix("this.").unwrap_or(written);
            if !matches!(value.kind(), "identifier" | "member_access_expression")
                || name.contains('.')
                || changed(node, source, name)
            {
                continue;
            }
            found.push(Held {
                class: class.clone(),
                property: text(property, source).to_owned(),
                name: name.to_owned(),
            });
        }
    }
    found
}

pub(super) fn given(code: &Code<'_>) -> Vec<Given> {
    let mut found = Vec::new();
    // A `virtual` method another class overrides is not the one that runs.
    let overridden: Vec<&str> = classes(code)
        .into_iter()
        .flat_map(|(_, node, source)| {
            all(node)
                .into_iter()
                .filter(move |m| m.kind() == "method_declaration" && has(*m, source, &["override"]))
                .filter_map(move |m| m.child_by_field_name("name").map(|n| text(n, source)))
        })
        .collect();
    for (class, node, source) in classes(code) {
        if all(node)
            .iter()
            .any(|n| n.kind() == "explicit_interface_specifier")
        {
            continue;
        }
        let Some(body) = node.child_by_field_name("body") else {
            continue;
        };
        let methods: Vec<Node<'_>> = children(body)
            .into_iter()
            .filter(|m| m.kind() == "method_declaration")
            .collect();
        let name_of = |m: Node<'_>| {
            m.child_by_field_name("name")
                .map(|n| text(n, source).to_owned())
                .unwrap_or_default()
        };
        // Only a method with a function parameter takes a lambda.
        let takes_lambda = |m: Node<'_>| {
            m.child_by_field_name("parameters")
                .is_some_and(|p| text(p, source).contains("Func<"))
        };
        for method in &methods {
            let name = name_of(*method);
            let same = || methods.iter().filter(|m| name_of(**m) == name);
            // An overload: the call alone would not say which one, unless one
            // method takes a lambda and the call hands one in.
            let found_one = if same().count() == 1 {
                query(*method, source).or_else(|| asked(*method, source))
            } else if same().filter(|m| takes_lambda(**m)).count() == 1 {
                asked(*method, source)
            } else {
                None
            };
            if let Some(mut one) = found_one
                && !(has(*method, source, &["virtual"]) && overridden.contains(&name.as_str()))
                && !changed(node, source, &one.holder)
            {
                one.class.clone_from(&class);
                one.method = name;
                found.push(one);
            }
        }
    }
    found
}

fn query(method: Node<'_>, source: &str) -> Option<Given> {
    if !has(method, source, &["public"])
        || has(
            method,
            source,
            &["static", "virtual", "override", "abstract", "new"],
        )
        || method.child_by_field_name("type_parameters").is_some()
        || !children(method.child_by_field_name("parameters")?).is_empty()
    {
        return None;
    }
    let returns = text(method.child_by_field_name("returns")?, source);
    let element = returns.strip_prefix("IQueryable<")?.strip_suffix('>')?;
    let mut node = only_value(method.child_by_field_name("body")?)?;
    let mut steps = Vec::new();
    loop {
        if node.kind() == "member_access_expression" {
            break;
        }
        (node.kind() == "invocation_expression").then_some(())?;
        let function = node.child_by_field_name("function")?;
        (function.kind() == "member_access_expression").then_some(())?;
        let step = text(function.child_by_field_name("name")?, source);
        let arguments = children(node.child_by_field_name("arguments")?);
        if step.starts_with("Set<") && arguments.is_empty() {
            break;
        }
        let member = match (step, arguments.as_slice()) {
            ("AsNoTracking", []) => None,
            (
                "Include" | "ThenInclude" | "OrderBy" | "OrderByDescending" | "ThenBy"
                | "ThenByDescending",
                [only],
            ) => Some(member_of(*children(*only).first()?, source)?),
            _ => return None,
        };
        steps.push((step.to_owned(), member));
        node = function.child_by_field_name("expression")?;
    }
    steps.reverse();
    let (holder, set) = set_of(node, source)?;
    Some(Given {
        element: element.trim().to_owned(),
        holder,
        set,
        steps,
        ..Given::default()
    })
}

/// (the name that keeps the context, the set) of `holder.Items` or
/// `holder.Set<Item>()`.
fn set_of(node: Node<'_>, source: &str) -> Option<(String, String)> {
    let (at, set) = match node.kind() {
        "invocation_expression" => {
            let function = node.child_by_field_name("function")?;
            (function, function.child_by_field_name("name")?)
        }
        _ => (node, node.child_by_field_name("name")?),
    };
    let written = text(at.child_by_field_name("expression")?, source);
    let holder = written.strip_prefix("this.").unwrap_or(written);
    (!holder.contains(['.', '('])).then_some(())?;
    Some((holder.to_owned(), text(set, source).to_owned()))
}

/// `Method(Expression<Func<E, bool>> test, CancellationToken token)` that is
/// one query of a set with `test` in it: the caller writes the query with its
/// own lambda there.
fn asked(method: Node<'_>, source: &str) -> Option<Given> {
    if !has(method, source, &["public"])
        || has(method, source, &["static", "override", "abstract", "new"])
        || method.child_by_field_name("type_parameters").is_some()
    {
        return None;
    }
    let typed = |p: Node<'_>| {
        let written = text(p.child_by_field_name("type")?, source).replace(' ', "");
        let name = text(p.child_by_field_name("name")?, source).to_owned();
        Some((written, name))
    };
    let parameters = children(method.child_by_field_name("parameters")?);
    let (test, token) = match parameters.as_slice() {
        [test] => (*test, None),
        [test, token] => {
            let (written, name) = typed(*token)?;
            (written.trim_end_matches('?') == "CancellationToken").then_some(())?;
            (*test, Some(name))
        }
        _ => return None,
    };
    // A default value would be a call with no lambda.
    (!text(test, source).contains('=')).then_some(())?;
    let (written, test) = typed(test)?;
    let element = written
        .strip_prefix("Expression<Func<")?
        .strip_suffix(",bool>>")?
        .to_owned();
    let mut node = only_value(method.child_by_field_name("body")?)?;
    if node.kind() == "await_expression" {
        node = children(node).into_iter().next()?;
    }
    let (mut steps, mut at) = (Vec::new(), None);
    loop {
        if node.kind() == "member_access_expression" {
            break;
        }
        (node.kind() == "invocation_expression").then_some(())?;
        let function = node.child_by_field_name("function")?;
        (function.kind() == "member_access_expression").then_some(())?;
        let step = text(function.child_by_field_name("name")?, source);
        if step.starts_with("Set<") {
            break;
        }
        let mut arguments: Vec<&str> = children(node.child_by_field_name("arguments")?)
            .into_iter()
            .map(|a| text(a, source))
            .collect();
        let last = steps.is_empty();
        if last {
            matches!(
                step,
                "ToListAsync"
                    | "AnyAsync"
                    | "CountAsync"
                    | "FirstAsync"
                    | "FirstOrDefaultAsync"
                    | "SingleAsync"
                    | "SingleOrDefaultAsync"
            )
            .then_some(())?;
            if token.is_some() && arguments.last().copied() == token.as_deref() {
                arguments.pop();
            }
        }
        let mut member = None;
        if arguments == [test.as_str()] && (step == "Where" || last && step != "ToListAsync") {
            at.is_none().then_some(())?;
            at = Some(steps.len());
        } else if !(arguments.is_empty() && (last || step == "AsNoTracking")) {
            matches!(
                step,
                "Include"
                    | "ThenInclude"
                    | "OrderBy"
                    | "OrderByDescending"
                    | "ThenBy"
                    | "ThenByDescending"
            )
            .then_some(())?;
            let [only] = children(node.child_by_field_name("arguments")?)[..] else {
                return None;
            };
            member = Some(member_of(*children(only).first()?, source)?);
        }
        steps.push((step.to_owned(), member));
        node = function.child_by_field_name("expression")?;
    }
    let count = steps.len();
    steps.reverse();
    let (holder, set) = set_of(node, source)?;
    Some(Given {
        element,
        holder,
        set,
        steps,
        asked: Some(count - 1 - at?),
        ..Given::default()
    })
}

#[cfg(test)]
mod tests {
    use conv_core::model::SourceFile;

    use super::*;

    fn found(source: &str) -> Vec<String> {
        let file = SourceFile::new("A.cs", source);
        held(&Code::of(&[&file], &[]))
            .into_iter()
            .map(|h| format!("{}.{}={}", h.class, h.property, h.name))
            .collect()
    }

    #[test]
    fn only_a_query_with_no_value_of_its_own_is_given_on() {
        let given_of = |source: &str| {
            let file = SourceFile::new("A.cs", source);
            given(&Code::of(&[&file], &[])).len()
        };
        assert_eq!(
            given_of("class A(C db) { public IQueryable<I> Q() => db.Items.AsNoTracking(); }"),
            1
        );
        for refused in [
            "class A(C db) { public IQueryable<I> Q() => db.Items.Where(x => x.Mine == me); }",
            "class A(C db) { public IQueryable<I> Q(int n) => db.Items; }",
            "class A(C db) { public virtual IQueryable<I> Q() => db.Items; }",
            "class A(C db) { public IQueryable<I> Q() => db.Items; public IQueryable<I> Q(int n) => db.Items; }",
            "class A(C db) { public IQueryable<I> Q() { db = null; return db.Items; } }",
            "class A(C db) { public IQueryable<I> Q() => Other().Items; }",
        ] {
            assert_eq!(given_of(refused), 0, "{refused}");
        }
    }

    #[test]
    fn an_interface_stands_for_a_class_only_when_both_reach_the_same_member() {
        let faces_of = |source: &str| {
            let file = SourceFile::new("A.cs", source);
            faces(&Code::of(&[&file], &[])).len()
        };
        let face = "interface I { DbSet<A> As { get; } DbSet<T> Set<T>(); } ";
        for (classes, found) in [
            (
                "class C : DbContext, I { public DbSet<A> As => Set<A>(); }",
                1,
            ),
            ("class B : DbContext, I { } class C : B { }", 2),
            (
                "class C : DbContext, I { DbSet<A> I.As => As.Where(x => x.Seen); }",
                0,
            ),
            (
                "partial class C : DbContext, I { } partial class C { DbSet<A> I.As => Set<A>(); }",
                0,
            ),
            (
                "class B : DbContext, I { } class C : B { public new DbSet<A> As => Set<A>(); }",
                1,
            ),
        ] {
            assert_eq!(faces_of(&format!("{face}{classes}")), found, "{classes}");
        }
        for body in [
            "interface I { DbSet<A> As => null; } class C : DbContext, I { }",
            "interface J { int N() { return 1; } } interface I : J { } class C : DbContext, I { }",
            "interface I : IElsewhere { } class C : DbContext, I { }",
        ] {
            assert_eq!(faces_of(body), 0, "{body}");
        }
    }

    #[test]
    fn only_a_property_that_returns_what_is_kept_counts() {
        assert_eq!(
            found("class A(B b) { public B One => b; public B Two => this.b; }"),
            ["A.One=b", "A.Two=b"]
        );
        for refused in [
            "class A(B b) { public B One => b; void Swap(B x) { b = x; } }",
            "class A(B b) { public B One => b; void Swap() => Take(ref b); }",
            "class A(B b) { public virtual B One => b; }",
            "class A(B b) : I { public B One => b; B I.One => new B(); }",
            "class A(B b) { public B One => b.Inner; }",
            "class A(B b) { public B One => new B(); }",
            "partial class A(B b) { public B One => b; } partial class A { }",
        ] {
            assert_eq!(found(refused), Vec::<String>::new(), "{refused}");
        }
    }

    #[test]
    fn a_predicate_is_given_on_only_by_one_query_that_holds_it_once() {
        let given_of = |members: &str| {
            let source = format!("class A(C db) {{ {members} }}");
            let file = SourceFile::new("A.cs", &source);
            given(&Code::of(&[&file], &[]))
                .iter()
                .filter(|g| g.asked.is_some())
                .count()
        };
        let p = "Expression<Func<I, bool>> p";
        for one in [
            format!("public Task<bool> Q({p}) => db.Items.AnyAsync(p);"),
            format!(
                "public async Task<List<I>> Q({p}, CancellationToken t = default) => await db.Set<I>().Where(p).ToListAsync(t);"
            ),
            format!(
                "public Task<I> Q(int id) => db.Items.FindAsync(id); public Task<bool> Q({p}) => db.Items.AnyAsync(p);"
            ),
        ] {
            assert_eq!(given_of(&one), 1, "{one}");
        }
        for refused in [
            format!("public Task<bool> Q({p} = null) => db.Items.AnyAsync(p);"),
            format!("public Task<bool> Q({p}) => db.Items.Where(p).AnyAsync(p);"),
            format!("public Task<bool> Q({p}) => db.Items.AnyAsync(p.And(x => x.On));"),
            format!("public Task<bool> Q({p}) => db.Items.IgnoreQueryFilters().AnyAsync(p);"),
            format!("public Task<bool> Q({p}) {{ kept = p; return db.Items.AnyAsync(p); }}"),
            format!(
                "public virtual Task<bool> Q({p}) => db.Items.AnyAsync(p); }} class B : A {{ public override Task<bool> Q({p}) => null;"
            ),
        ] {
            assert_eq!(given_of(&refused), 0, "{refused}");
        }
    }
}
