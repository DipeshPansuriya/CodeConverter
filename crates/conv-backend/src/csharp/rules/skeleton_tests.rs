//! Row 2879: skeleton rules (exception constructors).

use super::tests::{Converted, convert, one};

fn text_of(converted: &Converted) -> String {
    converted
        .files
        .values()
        .map(|f| f.render().text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn stubbed(converted: &Converted, name: &str) -> bool {
    text_of(converted).contains(&format!(": {name} not converted"))
}

const API: &str = r#"
public class ApiException : Exception
{
    public int StatusCode { get; }
    public ApiException(int statusCode, string message) : base(message)
    {
        StatusCode = statusCode;
    }
    public ApiException(HttpStatusCode statusCode, string message) : this((int)statusCode, message)
    {
    }
}
public class Thrower
{
    public void Number() { throw new ApiException(400, "a"); }
    public void Named() { throw new ApiException(HttpStatusCode.Conflict, "b"); }
}
"#;

#[test]
fn a_status_passed_in_makes_a_real_constructor() {
    let c = convert(&one(API));
    let text = text_of(&c);
    assert!(!stubbed(&c, "ApiException.ApiException"), "{text}");
    assert!(
        text.contains("pub fn new(statusCode: i32, message: String) -> AppError"),
        "{text}"
    );
    assert!(text.contains("u16::try_from(statusCode)"), "{text}");
    assert!(
        text.contains("statusCode: axum::http::StatusCode, message: String"),
        "{text}"
    );
    assert!(text.contains("i32::from(statusCode.as_u16())"), "{text}");
    // The overload is picked by the status argument.
    assert!(text.contains("ApiException::new(400, "), "{text}");
    assert!(
        text.contains("ApiException::new_2(axum::http::StatusCode::CONFLICT, "),
        "{text}"
    );
}

#[test]
fn an_exception_that_keeps_more_than_status_and_message_stays_a_stub() {
    let c = convert(&one(r#"
public class Carries : Exception
{
    public int StatusCode { get; }
    public string Field { get; }
    public Carries(int statusCode, string field) : base("x")
    {
        StatusCode = statusCode;
        Field = field;
    }
}
public class Computed : Exception
{
    public int StatusCode { get; }
    public Computed(int statusCode) : base("x") { StatusCode = statusCode + 1; }
}
public class Other : Exception
{
    public int Retries { get; }
    public Other(int count) : base("x") { Retries = count; }
}
"#));
    for name in ["Carries.Carries", "Computed.Computed", "Other.Other"] {
        assert!(stubbed(&c, name), "{name}\n{}", text_of(&c));
    }
}
