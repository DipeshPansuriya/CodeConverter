//! Row 2890: FluentValidation rules.

use conv_core::model::{SourceFile, Status};

use super::tests::convert;

const TYPES: &str = r#"#nullable enable
using FluentValidation;
namespace Shop;
public static class Texts { public const string Blank = "can't be blank"; public const string Open = "{PropertyName} bad"; }
public class Item { public string? Title { get; set; } }
public record Command(string Name, string? Mail, int PersonId, Item? Item);
"#;

/// The text of the validator and the status of its constructor.
fn run(body: &str, extra: &str) -> (String, Status) {
    let app = format!(
        "{TYPES}{extra}\npublic class CommandValidator : AbstractValidator<Command>\n{{\n    public CommandValidator()\n    {{\n        {body}\n    }}\n}}\n"
    );
    let c = convert(&[SourceFile::new("A.cs", app.as_str())]);
    let text = c
        .files
        .values()
        .map(|f| f.render().text)
        .collect::<Vec<_>>()
        .join("\n");
    let status = c
        .drafts
        .iter()
        .flat_map(|(_, d)| &d.functions)
        .find(|f| f.symbol.0.contains("CommandValidator.CommandValidator"))
        .map(|f| f.status)
        .unwrap();
    (text, status)
}

fn written(body: &str) -> String {
    let (text, status) = run(body, "");
    assert_ne!(status, Status::Manual, "{body}\n{text}");
    assert!(text.contains("pub fn conv_validate("), "{text}");
    text
}

fn refused(body: &str, extra: &str) {
    let (text, status) = run(body, extra);
    assert_eq!(status, Status::Manual, "{body}\n{text}");
    assert!(!text.contains("conv_validate"), "{body}\n{text}");
}

#[test]
fn common_rules_are_written_with_the_texts_of_the_library() {
    let text = written(
        "RuleFor(x => x.Name).NotNull().NotEmpty();\n RuleFor(x => x.PersonId).GreaterThan(0);",
    );
    assert!(text.contains(r#""'Name' must not be empty.""#), "{text}");
    assert!(
        text.contains(r#""'Person Id' must be greater than '0'.""#),
        "{text}"
    );
    assert!(text.contains(r#"format!("{prefix}PersonId")"#), "{text}");
    let text = written("RuleFor(x => x.Mail).EmailAddress().MaximumLength(5);");
    assert!(
        text.contains("'Mail' is not a valid email address."),
        "{text}"
    );
    assert!(text.contains("encode_utf16"), "{text}");
}

#[test]
fn custom_messages_nested_validators_and_cascade_stop_are_written() {
    let text = written(
        "RuleFor(x => x.Name).Cascade(CascadeMode.Stop).NotEmpty().WithMessage(Texts.Blank).MinimumLength(2).WithMessage(\"short\");",
    );
    assert!(
        text.contains(r#""can't be blank""#) && text.contains(r#""short""#),
        "{text}"
    );
    let child = "public class ItemValidator : AbstractValidator<Item> { public ItemValidator() { RuleFor(x => x.Title).NotEmpty().WithMessage(Texts.Blank); } }\n";
    let (text, status) = run(
        "RuleFor(x => x.Item).NotNull().SetValidator(new ItemValidator());",
        child,
    );
    assert_ne!(status, Status::Manual, "{text}");
    assert!(
        text.contains("ItemValidator::new()?.conv_validate(")
            && text.contains(r#""{prefix}Item.""#),
        "{text}"
    );
}

#[test]
fn what_is_not_certain_stays_a_stub() {
    refused("RuleFor(x => x.Name).Must(n => n.Length > 1);", "");
    refused(
        "RuleFor(x => x.Name).NotEmpty().When(x => x.PersonId > 0);",
        "",
    );
    refused(
        "When(x => x.Name.Length > 0, () => { RuleFor(x => x.Name).NotEmpty(); });",
        "",
    );
    refused(
        "When(x => x.Item != null, () => { RuleFor(x => x.Name).NotEmpty(); }).Otherwise(() => { });",
        "",
    );
    refused("RuleFor(x => x.Item!.Title).NotEmpty();", "");
    refused("RuleFor(x => x.Name).Matches(\"^\\\\d+$\");", "");
    refused(
        "RuleFor(x => x.Name).NotEmpty().WithMessage(Texts.Open);",
        "",
    );
    refused(
        "RuleFor(x => x.Name).Strong();",
        "public static class More { public static void Strong<T>(this IRuleBuilder<T, string> b) { } }\n",
    );
    refused(
        "RuleFor(x => x.Name).NotEmpty();",
        "public static class More { public static void NotEmpty<T>(this IRuleBuilder<T, string> b) { } }\n",
    );
    refused(
        "RuleFor(x => x.Name).NotEmpty();",
        "public static class Start { public static void Run() { ValidatorOptions.Global.LanguageManager.Enabled = false; } }\n",
    );
    refused("RuleFor(x => x.Item).SetValidator(new Elsewhere());", "");
    let child = "public class ItemValidator : AbstractValidator<Item> { public ItemValidator() { RuleFor(x => x.Title).Must(t => true); } }\n";
    refused(
        "RuleFor(x => x.Item).SetValidator(new ItemValidator());",
        child,
    );
}

#[test]
fn a_condition_block_and_a_suffix_guard_their_rules_only() {
    let text =
        written("When(x => x.Item != null, () => { RuleFor(x => x.Item.Title).NotEmpty(); });");
    assert!(text.contains("value.Item.is_some()"), "{text}");
    assert!(
        text.contains(r#""'Item Title' must not be empty.""#),
        "{text}"
    );
    let text = written(
        "RuleFor(x => x.Name).NotEmpty().When(x => x.Item is null, ApplyConditionTo.CurrentValidator).MaximumLength(3);",
    );
    assert!(text.contains("if value.Item.is_none()"), "{text}");
}

#[test]
fn conditions_read_flags_nulls_and_text() {
    let text = written(
        "RuleFor(x => x.Name).NotEmpty().Unless(x => string.IsNullOrEmpty(x.Mail) || !(x.Item is not null));",
    );
    assert!(text.contains("!(") && text.contains("is_empty()"), "{text}");
}

#[test]
fn cascade_at_class_and_rule_level_is_written() {
    let text = written(
        "ClassLevelCascadeMode = CascadeMode.Stop;\n RuleLevelCascadeMode = CascadeMode.Stop;\n RuleFor(x => x.Name).NotEmpty();\n RuleFor(x => x.Mail).NotEmpty();",
    );
    assert!(
        text.contains("return Ok(());") && text.contains("== before"),
        "{text}"
    );
}

#[test]
fn names_elements_and_patterns_are_written() {
    let text = written(
        "RuleFor(x => x.Name).NotEmpty().WithName(\"Full name\").Matches(\"^[a-z0-9_]{2,}$\");",
    );
    assert!(
        text.contains("'Full name' must not be empty.")
            && text.contains("'Full name' is not in the correct format."),
        "{text}"
    );
    let extra = "public record Tagged(string[]? Tags);\npublic class TaggedValidator : AbstractValidator<Tagged> { public TaggedValidator() { RuleForEach(x => x.Tags).NotEmpty().MaximumLength(3); } }\n";
    let (text, _) = run("RuleFor(x => x.Name).NotEmpty();", extra);
    assert!(text.contains(r#"Tags[{at}]"#), "{text}");
}

const PATCH: &str = "public class Patch\n{\n    private string? _title;\n    private string[]? _tags;\n    public string? Title { get => _title; set { _title = value?.Trim(); TitleSet = true; } }\n    public string[]? Tags { get { return _tags; } set { _tags = value; TagsSet = true; } }\n    public string? Body { get; set; }\n    [System.Text.Json.Serialization.JsonIgnore]\n    public bool TitleSet { get; private set; }\n    [System.Text.Json.Serialization.JsonIgnore]\n    public bool TagsSet { get; private set; }\n}\npublic record Change(Patch Patch);\npublic class ChangeValidator : AbstractValidator<Change> { public ChangeValidator() { RuleFor(x => x.Patch.Title).NotEmpty().When(x => x.Patch is { TitleSet: true }); RuleFor(x => x.Patch.Tags).NotNull().When(x => x.Patch is { TagsSet: true }); } }\n";

#[test]
fn a_setter_that_stores_and_flags_is_read_and_validated() {
    let (text, _) = run("RuleFor(x => x.Name).NotEmpty();", PATCH);
    assert!(
        text.contains("for ChangeValidator") || text.contains("impl ChangeValidator"),
        "{text}"
    );
    assert!(text.contains("_title.as_ref().is_none_or"), "{text}");
    assert!(
        text.contains("impl<'de> serde::Deserialize<'de> for Patch"),
        "{text}"
    );
    assert!(text.contains(r#"conv_read.remove("tags")"#), "{text}");
    assert!(
        text.contains("_title = conv_value.map(|v| v.trim().to_string());"),
        "{text}"
    );
    assert!(!text.contains(r#"remove("titleSet")"#), "{text}");
}

#[test]
fn a_setter_that_does_more_is_not_read() {
    for more in [
        PATCH.replace("TitleSet = true;", "TitleSet = true; Count();"),
        PATCH.replace("value?.Trim()", "value?.ToLower()"),
        PATCH.replace("private string? _title;", "private string? _title = \"a\";"),
        PATCH.replace("[System.Text.Json.Serialization.JsonIgnore]\n    public bool TitleSet { get; private set; }", "public bool TitleSet { get; set; }"),
    ] {
        let (text, _) = run("RuleFor(x => x.Name).NotEmpty();", &more);
        assert!(!text.contains("Deserialize<'de> for Patch"), "{text}");
    }
}

/// FluentValidation 12.2.0 (spikes/b2v): under `Stop` the first element that
/// fails ends the whole rule.
#[test]
fn a_stopping_element_rule_counts_from_before_the_elements() {
    let extra = "public record Tagged(string[]? Tags);\npublic class TaggedValidator : AbstractValidator<Tagged> { public TaggedValidator() { RuleForEach(x => x.Tags).Cascade(CascadeMode.Stop).NotEmpty(); } }\n";
    let (text, _) = run("RuleFor(x => x.Name).NotEmpty();", extra);
    let before = text.find("let before = failures.len();").unwrap();
    assert!(before < text.find("for (at, item) in").unwrap(), "{text}");
}

/// Row 2989, L1: a property pattern is false for no object, whatever is
/// negated around it.
#[test]
fn a_false_flag_pattern_is_false_for_no_object() {
    let extra = "public class Extra { public bool Flag { get; set; } }\npublic record Patched(string Name, Extra? Extra);\n\
public class PatchedValidator : AbstractValidator<Patched> { public PatchedValidator() {\n\
RuleFor(x => x.Name).NotEmpty().Unless(x => x.Extra is { Flag: false });\n\
RuleFor(x => x.Name).NotEmpty().When(x => !(x.Extra is { Flag: false }));\n\
RuleFor(x => x.Name).NotEmpty().When(x => x.Extra is not { Flag: false });\n\
RuleFor(x => x.Name).NotEmpty().When(x => x.Extra is not { Flag: true });\n\
} }\n";
    let (text, _) = run("RuleFor(x => x.Name).NotEmpty();", extra);
    let flag = |test: &str| format!("!(value.Extra.as_ref().is_some_and(|o| {test}))");
    assert_eq!(text.matches(&flag("!o.Flag")).count(), 3, "{text}");
    assert_eq!(text.matches(&flag("o.Flag")).count(), 1, "{text}");
}
