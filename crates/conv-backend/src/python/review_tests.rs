//! The planted projects of the security review of 4afe4c1 (P1 to P7). Each
//! keeps its address closed; the app they are made from opens it.

use super::convert_tests::made;

const BASE: &str = r#"from fastapi import APIRouter, Depends, FastAPI, HTTPException

app = FastAPI()
router = APIRouter()


def require():
    raise HTTPException(status_code=403, detail="no")


@router.get("/s")
def secret() -> str:
    return "protected"


app.include_router(router)
"#;

/// Whether `GET address` is open after `old` became `new`.
fn open_after(changes: &[(&str, &str)], more: &[(&str, &str)], address: &str) -> bool {
    let mut main = BASE.to_owned();
    for (old, new) in changes {
        assert!(main.contains(old), "{old}");
        main = main.replace(old, new);
    }
    let mut files = vec![("app/main.py", main.as_str())];
    files.extend_from_slice(more);
    let made = made(&files);
    made.routes.iter().any(|r| r.0 == address && r.1)
}

fn closed(cases: &[(&str, &str)]) {
    for (old, new) in cases {
        assert!(!open_after(&[(old, new)], &[], "GET /s"), "open: {new}");
    }
}

const APP: &str = "app = FastAPI()";
const ROUTER: &str = "router = APIRouter()";
const ROUTE: &str = "@router.get(\"/s\")";
const INCLUDE: &str = "app.include_router(router)";

#[test]
fn the_app_without_a_check_is_open() {
    assert!(open_after(&[], &[], "GET /s"));
    let cors = "from fastapi.middleware.cors import CORSMiddleware\napp = FastAPI()\napp.add_middleware(CORSMiddleware, allow_origins=[\"*\"])";
    assert!(open_after(&[(APP, cors)], &[], "GET /s"), "CORS passes");
}

#[test]
fn p1_every_listed_dependency_counts() {
    closed(&[
        (
            APP,
            "login = Depends(None)\napp = FastAPI(dependencies=[login])",
        ),
        (
            ROUTER,
            "login = Depends(None)\nrouter = APIRouter(dependencies=[login])",
        ),
        (
            ROUTE,
            "login = Depends(None)\n@router.get(\"/s\", dependencies=[login])",
        ),
        (
            INCLUDE,
            "login = Depends(None)\napp.include_router(router, dependencies=[login])",
        ),
        (
            APP,
            "deps = []\ndeps.append(Depends(None))\napp = FastAPI(dependencies=deps)",
        ),
        (
            APP,
            "deps = []\ndeps += [Depends(None)]\napp = FastAPI(dependencies=deps)",
        ),
        (
            APP,
            "common = [Depends(None)]\napp = FastAPI(dependencies=[*common])",
        ),
        (
            APP,
            "def need():\n    return Depends(None)\napp = FastAPI(dependencies=[need()])",
        ),
    ]);
}

#[test]
fn p2_a_splat_that_may_hold_dependencies_closes() {
    closed(&[
        (
            ROUTE,
            "guarded = {\"dependencies\": [Depends(None)]}\n@router.get(\"/s\", **guarded)",
        ),
        (
            INCLUDE,
            "guarded = {}\napp.include_router(router, **guarded)",
        ),
        (
            APP,
            "class S:\n    @property\n    def kwargs(self):\n        return {\"dependencies\": [Depends(None)]}\n\nsettings = S()\napp = FastAPI(**settings.kwargs)",
        ),
        (
            ROUTER,
            "class S:\n    @property\n    def kwargs(self):\n        return {\"prefix\": \"/x\"}\n\nsettings = S()\nrouter = APIRouter(**settings.kwargs)",
        ),
    ]);
}

#[test]
fn p3_two_routes_of_one_address_close() {
    let shadow = (
        ROUTE,
        "@router.get(\"/{x}\", dependencies=[Depends(require)])\ndef one(x: str) -> str:\n    return x\n\n\n@router.get(\"/s\")",
    );
    closed(&[shadow]);
    let twice = (
        INCLUDE,
        "other = APIRouter()\n\n\n@other.get(\"/s\", dependencies=[Depends(require)])\ndef hidden() -> str:\n    return \"x\"\n\n\napp.include_router(other)\napp.include_router(router)",
    );
    closed(&[twice]);
}

#[test]
fn p4_dependencies_set_in_other_ways_close() {
    closed(&[
        (
            INCLUDE,
            "setattr(app.router, \"dependencies\", [Depends(require)])\napp.include_router(router)",
        ),
        (
            INCLUDE,
            "setattr(app, \"title\", 1)\napp.include_router(router)",
        ),
        (
            ROUTER,
            "class Guarded(APIRouter):\n    def __init__(self):\n        super().__init__(dependencies=[Depends(None)])\n\nrouter = Guarded()",
        ),
        (APP, "class Guarded(FastAPI):\n    pass\n\napp = Guarded()"),
        (
            INCLUDE,
            "extra = app\nextra.router.on_startup = []\napp.include_router(router)",
        ),
    ]);
}

#[test]
fn p5_a_middleware_that_is_not_the_cors_one_closes() {
    closed(&[
        (
            APP,
            "class CORSMiddleware:\n    pass\n\napp = FastAPI()\napp.add_middleware(CORSMiddleware)",
        ),
        (
            APP,
            "app = FastAPI()\nmw = app.middleware\nmw(\"http\")(print)",
        ),
        (APP, "app = FastAPI()\napp.user_middleware.append(1)"),
        (APP, "app = FastAPI()\nadd = app.add_middleware\nadd(print)"),
        (APP, "app = FastAPI(middleware=[])"),
        (
            APP,
            "from app.test_wall import wall\napp = FastAPI()\nwall(app)",
        ),
        (
            APP,
            "def wrap(a):\n    a.add_middleware(print)\n\napp = FastAPI(lifespan=wrap)",
        ),
        (
            INCLUDE,
            "@router.get(\"/other\")\ndef other(request: int) -> str:\n    request.app.user_middleware.append(1)\n    return \"x\"\n\n\napp.include_router(router)",
        ),
        (
            APP,
            "def wall(a):\n    a.add_middleware(print)\n\napp = FastAPI()\nwall(app)",
        ),
    ]);
}

#[test]
fn p6_a_decorator_of_the_project_is_no_route() {
    closed(&[(
        ROUTE,
        "class Auth:\n    def get(self, role):\n        return lambda f: f\n\nauth = Auth()\n@router.get(\"/s\")\n@auth.get(\"admin\")",
    )]);
}

#[test]
fn p7_a_default_that_may_be_a_secret_is_not_written() {
    let settings = "from pydantic import BaseSettings\n\nclass S(BaseSettings):\n    smtp_pass: str = \"zz-secret-one\"\n    auth_header: str = \"zz-secret-two\"\n    private_value: str = \"zz-secret-three\"\n";
    let made = made(&[("app/main.py", BASE), ("app/settings.py", settings)]);
    assert!(!made.text.contains("zz-secret"), "{}", made.text);
}

#[test]
fn names_reached_at_run_time_close() {
    closed(&[
        (
            INCLUDE,
            "globals()[\"app\"].add_middleware(print)\napp.include_router(router)",
        ),
        (
            INCLUDE,
            "from fastapi.routing import APIRouter as R\nR.add_api_route = print\napp.include_router(router)",
        ),
        (
            INCLUDE,
            "import importlib\nimportlib.import_module(\"app.wall\")\napp.include_router(router)",
        ),
        (APP, "app = FastAPI()\napp = print(app)"),
    ]);
}

#[test]
fn p3_a_route_of_an_unknown_method_closes_the_address() {
    closed(&[(
        INCLUDE,
        "def f() -> str:\n    return \"x\"\n\n\napp.add_api_route(\"/s\", f, methods=METHODS)\napp.include_router(router)",
    )]);
}

#[test]
fn a_settings_module_named_test_is_no_test_file() {
    let other = ("app/settings/test.py", "NAME = \"x\"\n");
    let import = "from app.settings.test import NAME\napp = FastAPI()";
    assert!(open_after(&[(APP, import)], &[other], "GET /s"));
    let wall = ("app/test_wall.py", "def wall(a):\n    pass\n");
    let import = "from app.test_wall import wall\napp = FastAPI()";
    assert!(!open_after(&[(APP, import)], &[wall], "GET /s"));
}

/// `GET /s` after `wall` is added to the project and `main` gains `line`.
fn open_beside(line: &str, more: &[(&str, &str)]) -> bool {
    open_after(
        &[(INCLUDE, &format!("app.include_router(router)\n{line}"))],
        more,
        "GET /s",
    )
}

#[test]
fn k1_an_app_that_is_not_followed_closes() {
    let uses = [
        "from app.main import *\napp.user_middleware.append(1)\n",
        "try:\n    from app.main import app\nexcept ImportError:\n    app = None\nprint(app)\n",
        "from myrepo.app.main import app\nadd = app.add_middleware\n",
        "from main import app\nprint(app)\n",
    ];
    for text in uses {
        assert!(!open_beside("", &[("app/wall.py", text)]), "open: {text}");
    }
    let two = [
        ("one/main.py", "x = 1\n"),
        (
            "app/wall.py",
            "from main import app\napp.middleware_stack = None\n",
        ),
    ];
    assert!(!open_beside("", &two));
    assert!(!open_beside(
        "",
        &[("app/wall.py", "from app import main\nprint(main)\n")]
    ));
    let plain = [("app/wall.py", "from app.main import app\n\nTITLE = \"x\"\n")];
    assert!(open_beside("", &plain));
}

#[test]
fn k2_two_apps_close() {
    let second = "internal = FastAPI()\ninternal.include_router(router, prefix=\"/admin\")";
    assert!(!open_beside(second, &[]));
    let factory =
        "def make():\n    made = FastAPI()\n    return made\n\n\none = make()\ntwo = make()";
    assert!(!open_beside(factory, &[]));
}

#[test]
fn k3_a_name_set_from_another_module_closes() {
    let wall = "from app import main\nmain.app = print()\n";
    assert!(!open_beside("", &[("app/wall.py", wall)]));
    let wall = "from app import main\nmain.router = print()\n";
    assert!(!open_beside("", &[("app/wall.py", wall)]));
}

#[test]
fn k4_only_known_imports_stand() {
    for line in [
        "import pkgutil\nprint(pkgutil.resolve_name(\"app.main:app\"))",
        "from pydoc import locate",
        "import operator",
        "from logging import config",
        "import logging.config",
        "import sys\nprint(sys.modules)",
        "import sys as s\nprint(s.modules)",
        "from sys import modules",
        "secret.__defaults__ = (1,)",
    ] {
        assert!(!open_beside(line, &[]), "open: {line}");
    }
    let usual = "import logging\nimport sys\nfrom typing import List\nprint(sys.stderr)";
    assert!(open_beside(usual, &[]));
}
