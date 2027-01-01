//! What no route answers. The expected answers are those the running sample
//! gave (spikes/p2, row 3035): its own error body, and 405 for HEAD on a GET.

use super::convert_tests::made;

const APP: &str = r#"
from fastapi import FastAPI
from starlette.exceptions import HTTPException
from starlette.responses import JSONResponse

async def wrap(request, exc):
    return JSONResponse({"errors": [exc.detail]}, status_code=exc.status_code)

app = FastAPI()
app.add_exception_handler(HTTPException, wrap)

@app.get("/health")
def health():
    return "ok"
"#;

fn text(changes: &[(&str, &str)]) -> String {
    let mut source = APP.to_owned();
    for (from, to) in changes {
        assert!(source.contains(from), "{from}");
        source = source.replace(from, to);
    }
    made(&[("main.py", &source)]).text
}

#[test]
fn head_on_a_get_route_is_refused_and_refusals_have_the_project_body() {
    let made = text(&[]);
    assert!(made.contains(".head(not_allowed))"), "{made}");
    assert!(made.contains(".method_not_allowed_fallback(not_allowed)"));
    assert!(made.contains(".fallback(not_found)"));
    assert!(made.contains("map_response(without_allow)"));
    assert!(made.contains(r#"{ "errors": ["Method Not Allowed"] }"#));
    assert!(made.contains(r#"{ "errors": ["Not Found"] }"#));
}

#[test]
fn a_handler_of_the_fastapi_class_does_not_answer_an_unknown_address() {
    let made = text(&[("starlette.exceptions import", "fastapi import")]);
    assert!(made.contains(r#"{ "detail": "Not Found" }"#), "{made}");
    assert!(!made.contains(r#"["Not Found"]"#));
}

#[test]
fn a_handler_by_number_leaves_the_body_empty_and_head_still_refused() {
    let made = text(&[(
        "app.add_exception_handler(HTTPException, wrap)",
        "app.add_exception_handler(404, wrap)",
    )]);
    assert!(made.contains(".head(not_allowed))"), "{made}");
    assert!(!made.contains(".fallback(not_found)"));
}
