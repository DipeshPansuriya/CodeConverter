//! A name in a method body means what C# means by it, or the function is a
//! stub with both named.

use super::route_convert_tests::outcome_of;

/// The Rust of `A.cs` and everything the report says about it.
fn convert(files: &[(&str, &str)]) -> (String, String) {
    let (outcome, _) = outcome_of(files, "A.cs");
    let text = outcome
        .value
        .files
        .iter()
        .map(|f| f.render().text)
        .collect::<Vec<_>>()
        .join("\n");
    let said = outcome
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(outcome.value.holes.is_empty(), "a guess is left to make");
    (text, said)
}

fn stubbed(files: &[(&str, &str)], both: [&str; 2]) {
    let (text, said) = convert(files);
    assert!(!text.contains("::Allowed(key"), "{text}");
    assert!(said.contains(both[0]) && said.contains(both[1]), "{said}");
}

const ACTION: &str = r#"public string Get(string key) { var ok = Policy.Allowed(key); if (!ok) return "denied"; return "secret"; }"#;
const GUARDS: &str = "namespace Shop.Guards { public static class Policy { public static bool Allowed(string k) { return false; } } }";
const LOCAL: &str =
    "public static class Policy { public static bool Allowed(string k) { return true; } }";

fn controller(body: &str) -> String {
    format!("[ApiController] [Route(\"a\")] public class AController : ControllerBase {{ {body} }}")
}

#[test]
fn the_one_type_of_a_name_is_called() {
    let a = format!("namespace Shop {{ {LOCAL} {} }}", controller(ACTION));
    let (text, _) = convert(&[("A.cs", &a)]);
    assert!(text.contains("::Allowed(key"), "{text}");
}

#[test]
fn two_types_a_name_can_mean_leave_a_stub_that_names_both() {
    let both = ["Shop.Policy", "Shop.Guards.Policy"];
    let action = controller(ACTION);
    // A `using` inside the namespace block, written in full and relative.
    for using in ["Shop.Guards", "Guards"] {
        let a = format!(
            "namespace Shop {{ {LOCAL} }}\nnamespace Shop.Api {{ using {using}; {action} }}"
        );
        stubbed(&[("A.cs", &a), ("G.cs", GUARDS)], both);
    }
    // The same `using` for the whole file.
    let a = format!("using Shop.Guards;\nnamespace Shop {{ {LOCAL} {action} }}");
    stubbed(&[("A.cs", &a), ("G.cs", GUARDS)], both);
    // An inner and an outer namespace.
    let a = format!("namespace Shop {{ {LOCAL} }}\nnamespace Shop.Api {{ {LOCAL} {action} }}");
    stubbed(&[("A.cs", &a)], ["Shop.Policy", "Shop.Api.Policy"]);
}

#[test]
fn a_member_of_the_class_or_a_base_comes_before_a_type() {
    let rules = "public class Rules { public bool Allowed(string k) { return false; } }";
    for member in [
        "private static Rules Policy => new Rules();",
        "private Rules Policy { get; } = new Rules();",
        "private Rules Policy = new Rules();",
    ] {
        let a = format!(
            "namespace Shop {{ {LOCAL} {rules} {} }}",
            controller(&format!("{member} {ACTION}"))
        );
        stubbed(&[("A.cs", &a)], ["`Policy`", "member"]);
    }
    // A member of the framework's base of the same name as a type.
    let a = format!(
        "namespace Shop {{ public static class User {{ public static bool Allowed(string k) {{ return true; }} }} {} }}",
        controller(&ACTION.replace("Policy.", "User."))
    );
    stubbed(&[("A.cs", &a)], ["`User`", "member"]);
}

#[test]
fn a_nested_or_inherited_type_is_not_passed_over() {
    let nested =
        "public static class Policy { public static bool Allowed(string k) { return false; } }";
    // Inherited: C# takes `Base.Policy` over `Shop.Policy`.
    let a = format!(
        "namespace Shop {{ {LOCAL} public class Base : ControllerBase {{ {nested} }}\n[ApiController] [Route(\"a\")] public class AController : Base {{ {ACTION} }} }}"
    );
    let (text, said) = convert(&[("A.cs", &a)]);
    assert!(!text.contains("Policy::Allowed(key"), "{said}\n{text}");
}

#[test]
fn a_local_that_shadows_a_method_is_not_the_method() {
    let a = format!(
        "namespace Shop {{ {} }}",
        controller(
            r#"private static bool Check(string k) { return true; }
public string Get(string key) { Func<string, bool> Check = k => false; var ok = Check(key); if (!ok) return "denied"; return "secret"; }"#
        )
    );
    let (outcome, _) = outcome_of(&[("A.cs", &a)], "A.cs");
    let text: String = outcome
        .value
        .files
        .iter()
        .map(|f| f.render().text)
        .collect();
    assert!(!text.contains("Self::Check(key"), "{text}");
}

#[test]
fn a_member_of_a_member_is_not_taken_for_a_type_of_its_name() {
    let a = format!(
        "namespace Shop {{ public class Items {{ }} public class Box {{ public string Items {{ get; set; }} = \"\"; }} {} }}",
        controller(
            "private Box _box = new Box(); public int Get() { var n = _box.Items.Length; return n; }"
        )
    );
    let (outcome, _) = outcome_of(&[("A.cs", &a)], "A.cs");
    let said = format!("{:?}", outcome.diagnostics);
    assert!(!said.contains("which one C# means"), "{said}");
}
