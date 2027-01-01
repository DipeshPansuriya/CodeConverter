//! The login reading on the RealWorld sample (read as text) and on planted
//! changes of it. Each change must keep `GET /api/user` closed.

use std::path::Path;

use super::convert_tests::made;

const AUTH: &str = "app/api/dependencies/authentication.py";
const JWT: &str = "app/services/jwt.py";
const USERS: &str = "app/api/routes/users.py";
const REPO: &str = "app/db/repositories/users.py";

fn sample() -> Vec<(String, String)> {
    fn walk(root: &Path, folder: &Path, all: &mut Vec<(String, String)>) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, all);
            } else if let (Ok(name), Ok(text)) =
                (path.strip_prefix(root), std::fs::read_to_string(&path))
            {
                all.push((name.to_string_lossy().into_owned(), text));
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cache/fastapi-realworld-example-app");
    let mut all = Vec::new();
    walk(&root, &root, &mut all);
    all.sort();
    all
}

/// Whether the address is open, and why, after each `(file, old, new)`.
fn after(changes: &[(&str, &str, &str)]) -> Option<(bool, String)> {
    let mut files = sample();
    if files.is_empty() {
        return None;
    }
    for (file, old, new) in changes {
        let text = &mut files.iter_mut().find(|f| f.0 == *file).expect("file").1;
        assert!(text.contains(old), "{file}: {old}");
        *text = text.replacen(old, new, 1);
    }
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (&p[..], &t[..])).collect();
    let made = made(&files);
    let route = made.routes.into_iter().find(|r| r.0 == "GET /api/user")?;
    Some((route.1, route.2))
}

fn closed(changes: &[(&str, &str, &str)]) {
    if let Some((open, why)) = after(changes) {
        assert!(!open, "open ({why}): {changes:?}");
    }
}

#[test]
fn the_login_of_the_sample_is_read() {
    if let Some((open, why)) = after(&[]) {
        assert!(open, "{why}");
    }
}

#[test]
fn planted_token_checks_stay_closed() {
    const LIST: &str = "secret_key, algorithms=[ALGORITHM])";
    for new in [
        "secret_key)",
        "secret_key, algorithms=[\"none\"])",
        "secret_key, algorithms=[ALGORITHM, \"none\"])",
        "secret_key, algorithms=[])",
        "secret_key, algorithms=[ALGORITHM], options={\"verify_signature\": False})",
        "secret_key, algorithms=[ALGORITHM], verify=False)",
        "secret_key, algorithms=[ALGORITHM], audience=None)",
    ] {
        closed(&[(JWT, LIST, new)]);
    }
    closed(&[(
        JWT,
        "raise ValueError(\"unable to decode JWT token\") from decode_error",
        "pass",
    )]);
    closed(&[(JWT, ").username\n", ").username or \"admin\"\n")]);
}

#[test]
fn planted_dependency_shapes_stay_closed() {
    // `except: pass` around the check, and a result that is ignored.
    closed(&[(
        AUTH,
        "    except ValueError:\n        raise HTTPException(\n            status_code=status.HTTP_403_FORBIDDEN,\n            detail=strings.MALFORMED_PAYLOAD,\n        )\n",
        "    except:\n        pass\n",
    )]);
    closed(&[(
        AUTH,
        "if token_prefix != settings.jwt_token_prefix:",
        "if not token_prefix:",
    )]);
    closed(&[(
        AUTH,
        "return await users_repo.get_user_by_username(username=username)",
        "await users_repo.get_user_by_username(username=username)\n        return None",
    )]);
    // A header name from a request value.
    closed(&[(
        AUTH,
        "api_key: str = Security(RWAPIKeyHeader(name=HEADER_KEY)),",
        "api_key: str = Security(RWAPIKeyHeader(name=request.query_params[\"h\"])),",
    )]);
    // The header class changes more than the refusal.
    closed(&[(
        AUTH,
        "return await super().__call__(request)",
        "return request.query_params.get(\"t\")",
    )]);
    // Optional login where the body needs a user.
    closed(&[(
        USERS,
        "get_current_user_authorizer()",
        "get_current_user_authorizer(required=False)",
    )]);
    closed(&[(
        REPO,
        "if user_row:\n            return UserInDB(**user_row)\n\n        raise EntityDoesNotExist(\n            \"user with username",
        "if not user_row:\n            return UserInDB(**user_row)\n\n        raise EntityDoesNotExist(\n            \"user with username",
    )]);
}

#[test]
fn an_optional_login_is_told_apart() {
    let change = [(
        USERS,
        "get_current_user_authorizer()",
        "get_current_user_authorizer(required=False)",
    )];
    if let Some((open, why)) = after(&change) {
        assert!(!open && why.contains("the login is optional"), "{why}");
    }
    // An optional header step that does another thing is not read.
    let change = [
        change[0],
        (AUTH, "if authorization:\n", "if not authorization:\n"),
    ];
    if let Some((open, why)) = after(&change) {
        assert!(!open && !why.contains("the login is optional"), "{why}");
    }
}

#[test]
fn planted_names_and_overrides_stay_closed() {
    // Two dependencies of one name.
    closed(&[(
        AUTH,
        "async def _get_current_user_optional(",
        "async def _get_current_user(users_repo=None, token=None, settings=None):\n    return None\n\n\nasync def _get_current_user_optional(",
    )]);
    closed(&[(
        "app/main.py",
        "app = get_application()",
        "app = get_application()\napp.dependency_overrides[get_app_settings] = get_app_settings",
    )]);
    closed(&[("app/core/config.py", "@lru_cache\n", "")]);
    closed(&[(
        "app/core/settings/app.py",
        "secret_key: SecretStr",
        "secret_key: str",
    )]);
}

/// The running sample writes the fields in the order of the classes (row 3035).
#[test]
fn the_user_is_answered_with_the_fields_in_the_order_of_the_classes() {
    let files = sample();
    if files.is_empty() {
        return;
    }
    let files: Vec<(&str, &str)> = files.iter().map(|f| (&*f.0, &*f.1)).collect();
    let text = super::convert_tests::made(&files).text;
    let at = |name: &str| {
        let found = text.find(&format!("#[serde(rename = \"{name}\")]"));
        found.unwrap_or_else(|| panic!("no field {name}"))
    };
    let places = ["username", "email", "bio", "image", "token"].map(at);
    assert!(places.is_sorted(), "{places:?}");
}
