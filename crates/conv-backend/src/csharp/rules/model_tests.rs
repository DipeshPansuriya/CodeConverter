//! What the model is told (PLAN-V2 section 5), and the two bodies the first
//! model run got wrong (docs/research/baseline-qwen3-8b.md), now by rule.

use std::sync::atomic::AtomicBool;

use conv_core::convert::Llm as _;
use conv_core::llm::LocalLlm;
use conv_core::model::Hole;

use super::tests::{Converted, convert, one, part_of};

/// The written function `Type.name`.
fn text_of(done: &Converted, name: &str) -> String {
    part_of(done, "A.cs", name)
}

#[test]
fn contains_key_and_the_comparison_kind_are_rules() {
    let done = convert(&one(r#"
public class Product
{
    public string Name { get; set; } = "";
    public Dictionary<string, string> Tags { get; set; } = new();

    public bool match(string term)
    {
        return Name.Contains(term, StringComparison.OrdinalIgnoreCase)
            || Tags.ContainsKey(term);
    }
    public bool Exact(string term) => Name.StartsWith(term, StringComparison.Ordinal);
}
"#));
    let out = text_of(&done, "Product.match");
    assert!(
        out.contains(
            "crate::conv_runtime::ordinal_upper(&self.Name).contains(&crate::conv_runtime::ordinal_upper(&term.clone()))"
        ),
        "{out}"
    );
    // The key is compared as written, case and all.
    assert!(
        out.contains("self.Tags.contains_key(&term.clone())"),
        "{out}"
    );
    let exact = text_of(&done, "Product.Exact");
    assert!(
        exact.contains("self.Name.starts_with(&term.clone())"),
        "{exact}"
    );
}

#[test]
fn a_comparer_or_a_culture_has_no_rule() {
    let done = convert(&one(r#"
public class Bag
{
    private readonly Dictionary<string, int> _loose = new(StringComparer.OrdinalIgnoreCase);
    private readonly Dictionary<string, int> _given = new();
    public string Name { get; set; } = "";

    public Bag(Dictionary<string, int> other) { _given = other; }

    public bool Loose(string key) => _loose.ContainsKey(key);
    public bool Given(string key) => _given.ContainsKey(key);
    public bool Of(Dictionary<string, int> map, string key) => map.ContainsKey(key);
    public bool Culture(string s) => Name.Contains(s, StringComparison.CurrentCultureIgnoreCase);
    public bool Starts(string s) => Name.StartsWith(s);
}
"#));
    for name in ["Loose", "Given", "Of", "Culture", "Starts"] {
        assert!(
            text_of(&done, &format!("Bag.{name}")).contains("unimplemented!"),
            "{name}"
        );
    }
}

#[test]
fn a_field_getter_keeps_null() {
    let done = convert(&one(r#"
public class ArticleData
{
    private string[]? _tagList;
    public bool Set { get; private set; }
    public string[]? TagList
    {
        get => _tagList;
        set { _tagList = value; Set = true; }
    }
}
"#));
    let out = text_of(&done, "ArticleData.TagList.get");
    assert!(out.contains("return Ok(self._tagList.clone());"), "{out}");
    assert!(!out.contains("unwrap_or_default"), "{out}");
}

const SHOP: &str = r#"
public enum Status { Draft, Placed }
public class NotFoundException : Exception
{
    public NotFoundException(string entity) : base($"{entity} was not found") { }
}
public class Line { public int Quantity { get; set; } }
public class Order
{
    public Status Status { get; set; }
    public List<Line> Lines { get; set; } = new();
    public int Total => Lines.Count;
    public Order() { Status = Status.Placed; }
    public bool match(string term) => term.Length > 0;
}
public class Shop
{
    private static readonly List<Order> Orders = new();
    public void Keep(Order o) => Orders.Add(o);
    public int Count(string term)
    {
        // comment-that-must-not-leave
        var apiKey = "sk-live-9f8e7d6c5b4a3210ZZ";
        var n = Orders.Where(o => o.match(term) && o.Status == Status.Placed).Sum(o => o.Total + o.Lines.Count);
        if (n == 0) throw new NotFoundException(apiKey);
        return n;
    }
}
"#;

/// The prompt the model would get for one hole, as it is saved with the run.
/// Nothing listens on the port, so nothing is sent.
fn saved_prompt(hole: &Hole) -> String {
    let out = tempfile::tempdir().unwrap();
    let cache = out.path().join(".converter/cache");
    let llm = LocalLlm::new(Some("http://127.0.0.1:1"), Some("local"), &cache).unwrap();
    assert!(llm.complete(hole, &[], &AtomicBool::new(false)).is_err());
    let folder = out.path().join(".converter/prompts");
    let files: Vec<_> = std::fs::read_dir(folder).unwrap().collect();
    assert_eq!(files.len(), 1);
    std::fs::read_to_string(files[0].as_ref().unwrap().path()).unwrap()
}

#[test]
fn every_listed_item_is_in_the_saved_prompt() {
    let done = convert(&one(SHOP));
    let hole = done
        .drafts
        .iter()
        .flat_map(|(_, d)| &d.holes)
        .find(|h| h.symbol.0.contains("Shop.Count"))
        .expect("Shop.Count is a hole");
    let prompt = saved_prompt(hole);
    for wanted in [
        // Its source.
        "public int Count(string term)",
        // Fields of touched types, one reached through another.
        "type: `Order` = `crate::A::Order` with fields Status: crate::A::Status, Lines: Vec<crate::A::Line>",
        "type: `Line` = `crate::A::Line` with fields Quantity: i32",
        "type: enum `Status`: crate::A::Status::Draft, crate::A::Status::Placed",
        // Constructors.
        "constructor: `Order` is built with a struct literal of all fields: `crate::A::Order { Status, Lines }`",
        "constructor: `crate::A::NotFoundException::new(entity: String) -> AppError`",
        // Static fields.
        "static: `Orders`: std::sync::LazyLock<std::sync::Mutex<Vec<crate::A::Order>>>",
        // Properties that are methods.
        "property: `Order.Total` is a method, not a field: `value.Total()?`",
        // Exact call names.
        "call: fn Order::r#match(term: String) -> AppResult<bool>",
        // What exists.
        "available: crates: std, axum",
        "available: errors: `AppError` is a struct with no variants",
        "available: traits:",
        // One usage of each dependency.
        "usage: `value.r#match(term)?` on a `Order`",
        "usage: `return Err(crate::A::NotFoundException::new(..));`",
        "usage: `let mut guard = Orders.lock()",
    ] {
        assert!(prompt.contains(wanted), "{wanted} not in {prompt}");
    }
    for unwanted in ["sk-live-9f8e7d6c5b4a3210ZZ", "comment-that-must-not-leave"] {
        assert!(!prompt.contains(unwanted), "{unwanted} in {prompt}");
    }
    assert!(prompt.contains("__SECRET_1__"), "{prompt}");
    // Only the real `use` lines may be imports: the reply filter trusts them.
    assert!(
        hole.context
            .iter()
            .filter(|c| c.starts_with("use "))
            .all(|c| c.starts_with("use crate::") && !c.contains('\n'))
    );
}

/// Row 2846: the model is told the Rust form of the checks the source uses,
/// and the rule writes them itself where it can.
#[test]
fn a_blank_test_is_said_to_the_model_and_written_by_rule() {
    let done = convert(&one(r#"
public class Product
{
    public string Name { get; set; } = "";
    public string? Note { get; set; }

    public bool Blank() => string.IsNullOrWhiteSpace(Name);
    public bool NoNote() => !string.IsNullOrEmpty(Note);
    public bool Odd(Dictionary<string, int> map) => string.IsNullOrWhiteSpace(Name) && map.ContainsKey(Name);
    public bool Plain(Dictionary<string, int> map) => map.ContainsKey(Name);
}
"#));
    let out = text_of(&done, "Product.Blank");
    assert!(out.contains("self.Name.trim().is_empty()"), "{out}");
    let out = text_of(&done, "Product.NoNote");
    assert!(out.contains("map_or(true, |s| s.is_empty())"), "{out}");
    let told = |name: &str| {
        let hole = done
            .drafts
            .iter()
            .flat_map(|(_, d)| &d.holes)
            .find(|h| h.symbol.0.contains(name))
            .unwrap_or_else(|| panic!("no hole {name}"));
        hole.context.join("\n")
    };
    assert!(
        told("Odd").contains("s.trim().is_empty()"),
        "{}",
        told("Odd")
    );
    assert!(!told("Plain").contains("trim()"), "{}", told("Plain"));
}
