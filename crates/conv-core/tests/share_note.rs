//! A warning about what stands in front of the app is put where the report
//! says what to check before sharing, even with no route open.

use conv_core::model::{BEFORE_SHARING, Diagnostic, Report, Severity, Sharing};
use conv_core::report;

#[test]
fn a_caution_stands_under_check_these_before_you_share() {
    let mut report: Report = serde_json::from_value(serde_json::json!({
        "tool_version": "t", "converter": "backend-csharp", "failed": false,
        "files": [], "skipped": [], "diagnostics": []
    }))
    .unwrap();
    report.sharing = Some(Sharing::default());
    let title = "Check these before you share: what stands in front of the app";
    assert!(!report::markdown(&report).contains(title));
    let said = format!("{BEFORE_SHARING}a gateway may check who calls");
    report
        .diagnostics
        .push(Diagnostic::new(Severity::Warning, said));
    let text = report::markdown(&report);
    let at = text.find(title).expect(&text);
    assert!(
        text[at..].contains("- a gateway may check who calls"),
        "{text}"
    );
    assert!(report::sharing_line(&report).is_some());
}
