//! Conversion of small planted projects: what may open, and what never may.

use conv_core::convert::Converter;
use conv_core::model::{Options, Project, SourceFile, Status};

use super::PythonApp;

pub(super) struct Made {
    pub routes: Vec<(String, bool, String)>,
    pub text: String,
    converted: Vec<String>,
}

pub(super) fn made(files: &[(&str, &str)]) -> Made {
    let project = Project {
        root: "/planted".into(),
        files: files.iter().map(|(p, t)| SourceFile::new(*p, *t)).collect(),
        skipped: Vec::new(),
    };
    let app = PythonApp::default();
    app.settings(&project);
    let indexes: Vec<_> = project.files.iter().map(|f| app.index(f).value).collect();
    let options = Options {
        name: "planted".into(),
        llm: false,
    };
    let plan = app.plan(&indexes, &options).value;
    let mut out = app.scaffold(&plan).value;
    let (mut routes, mut converted) = (Vec::new(), Vec::new());
    for (file, index) in project.files.iter().zip(&indexes) {
        let draft = app.convert(file, index, &plan).value;
        out.extend(draft.files);
        routes.extend(
            draft
                .routes
                .into_iter()
                .map(|r| (format!("{} {}", r.verb, r.path), r.open, r.why)),
        );
        converted.extend(
            draft
                .functions
                .iter()
                .filter(|f| f.status == Status::Converted)
                .map(|f| f.symbol.0.clone()),
        );
    }
    let text = out.iter().map(|f| f.render().text).collect();
    Made {
        routes,
        text,
        converted,
    }
}

fn route<'a>(made: &'a Made, address: &str) -> &'a (String, bool, String) {
    let found = made.routes.iter().find(|r| r.0 == address);
    found.unwrap_or_else(|| panic!("no route {address} in {:?}", made.routes))
}

const PLAIN: &str = r#"
from typing import Optional
from fastapi import FastAPI, Query, HTTPException
from pydantic import BaseModel, Field

LIMIT = 20
app = FastAPI()

class Item(BaseModel):
    name: str
    count: int = Field(1, ge=1)
    note: Optional[str] = None

class Out(BaseModel):
    label: str
    size: int

def double(n: int) -> int:
    return n * 2

@app.get("/health")
def health():
    return {"ok": True}

@app.get("/items/{item_id}", response_model=Out)
def read(item_id: int, q: str = Query("x", min_length=1), limit: int = LIMIT) -> Out:
    if item_id > limit:
        raise HTTPException(status_code=404, detail="no such item")
    return Out(label=q + "!", size=double(item_id))

@app.post("/items", status_code=201)
def add(item: Item):
    return item.name
"#;

#[test]
fn simple_bodies_are_converted_and_their_inputs_typed() {
    let made = made(&[("app/main.py", PLAIN)]);
    for address in ["GET /health", "GET /items/{item_id}", "POST /items"] {
        assert!(route(&made, address).1, "{:?}", route(&made, address));
    }
    assert_eq!(made.converted.len(), 4, "{:?}", made.converted);
    assert!(made.text.contains("number_limit(errors, *n >= 1"));
    assert!(made.text.contains("checked_mul"));
    assert!(made.text.contains("pub struct Item"));
}

#[test]
fn a_login_hidden_in_a_router_keeps_its_routes_closed() {
    let auth = "from fastapi import APIRouter, Depends\nfrom .deps import current_user\n\
                router = APIRouter(dependencies=[Depends(current_user)])\n\
                @router.get('/secret')\ndef secret():\n    return 'x'\n";
    let main = "from fastapi import FastAPI\nfrom .auth import router\napp = FastAPI()\n\
                app.include_router(router)\n";
    let deps = "def current_user():\n    return 1\n";
    let made = made(&[
        ("app/auth.py", auth),
        ("app/deps.py", deps),
        ("app/main.py", main),
    ]);
    let guarded = route(&made, "GET /secret");
    assert!(!guarded.1, "{guarded:?}");
    assert!(guarded.2.contains("dependency"), "{guarded:?}");
}

#[test]
fn an_overridden_dependency_and_a_middleware_close_every_route() {
    for extra in [
        "app.dependency_overrides[object] = object\n",
        "@app.middleware('http')\nasync def check(request, call_next):\n    return None\n",
        "from x import AuthMiddleware\napp.add_middleware(AuthMiddleware)\n",
    ] {
        let source = format!(
            "from fastapi import FastAPI\napp = FastAPI()\n{extra}\
             @app.get('/a')\ndef a():\n    return 'a'\n"
        );
        let made = made(&[("main.py", &source)]);
        assert!(!route(&made, "GET /a").1, "{extra}: {:?}", made.routes);
    }
}

#[test]
fn a_validator_and_a_default_that_is_a_call_are_refused() {
    let source = r#"
import datetime
from fastapi import FastAPI
from pydantic import BaseModel, validator

app = FastAPI()

class Checked(BaseModel):
    name: str

    @validator("name")
    def tell(cls, value):
        print(value)
        return value

class Stamped(BaseModel):
    at: str = str(datetime.datetime.now())

@app.post("/checked")
def checked(body: Checked):
    return "ok"

@app.post("/stamped")
def stamped(body: Stamped):
    return "ok"
"#;
    let made = made(&[("main.py", source)]);
    let checked = route(&made, "POST /checked");
    assert!(!checked.1 && checked.2.contains("validator"), "{checked:?}");
    let stamped = route(&made, "POST /stamped");
    assert!(!stamped.1 && stamped.2.contains("default"), "{stamped:?}");
}

#[test]
fn what_python_does_differently_is_not_converted() {
    let source = r#"
def truthy(name: str) -> str:
    if name:
        return name
    return "none"

def divide(a: int, b: int) -> int:
    return a // b

def cut(name: str) -> str:
    return name[:3]

def part(a: int) -> float:
    return a / 2

def silent(a: int) -> int:
    if a > 0:
        return a
"#;
    let app = "from fastapi import FastAPI\napp = FastAPI()\n";
    let made = made(&[("main.py", app), ("util.py", source)]);
    assert!(made.converted.is_empty(), "{:?}", made.converted);
}

#[test]
fn a_secret_default_is_never_written() {
    let source = "from fastapi import FastAPI\nfrom pydantic import BaseSettings\n\
                  app = FastAPI()\nclass S(BaseSettings):\n    secret_key: str = 'hunter2'\n\
                  \x20   title: str = 'demo'\n";
    let made = made(&[("main.py", source)]);
    assert!(!made.text.contains("hunter2"));
    assert!(made.text.contains("TITLE") && made.text.contains("demo"));
}

const DATABASE: &str = r#"
import asyncpg
from fastapi import Depends, FastAPI, HTTPException, Request
from app.parts import Items, get_repository
from app.settings import AppSettings, ItemsOut, NameOut
from app import parts

app = FastAPI()

async def connect_to_db(app: FastAPI, settings: AppSettings) -> None:
    app.state.pool = await asyncpg.create_pool(
        str(settings.database_url),
        min_size=1,
        max_size=10,
    )

@app.get("/items", response_model=ItemsOut)
async def items(repo: Items = Depends(get_repository(Items))) -> ItemsOut:
    found = await repo.all_names()
    return ItemsOut(names=found)

@app.get("/items/{name}", response_model=NameOut)
async def one(name: str, repo: Items = Depends(get_repository(Items))) -> NameOut:
    return await repo.find(name=name)
"#;

const PARTS: &str = r#"
from typing import List, Optional
from asyncpg.connection import Connection
from asyncpg.pool import Pool
from fastapi import Depends, HTTPException, Request
from app.queries import queries
from app.settings import NameOut

def _get_db_pool(request: Request) -> Pool:
    return request.app.state.pool

async def _get_connection_from_pool(pool: Pool = Depends(_get_db_pool)):
    async with pool.acquire() as conn:
        yield conn

def get_repository(repo_type):
    def _get_repo(conn: Connection = Depends(_get_connection_from_pool)):
        return repo_type(conn)

    return _get_repo

class Base:
    def __init__(self, conn: Connection) -> None:
        self._conn = conn

    @property
    def connection(self) -> Connection:
        return self._conn

class Items(Base):
    async def all_names(self) -> List[str]:
        rows = await queries.get_all_names(self.connection)
        return [row[0] for row in rows]

    async def find(self, *, name: str) -> NameOut:
        row = await queries.get_item(self.connection, name=name)
        if not row:
            raise HTTPException(status_code=404, detail="no such item")
        total = await self.connection.fetchval("SELECT count(*) FROM items WHERE name <> $1", name)
        return NameOut(name=row["name"], note=row["note"], others=total)

    async def add(self, *, name: str) -> str:
        await queries.add_item(self.connection, name=name)
        return name
"#;

const SETTINGS: &str = r#"
from typing import List, Optional
from pydantic import BaseModel, BaseSettings, PostgresDsn

class AppSettings(BaseSettings):
    database_url: PostgresDsn

class ItemsOut(BaseModel):
    names: List[str]

class NameOut(BaseModel):
    name: str
    note: Optional[str] = None
    others: int
"#;

const QUERIES: &str = r#"
import pathlib
import aiosql

queries = aiosql.from_path(pathlib.Path(__file__).parent / "sql", "asyncpg")
"#;

const SQL: &str = "-- name: get-all-names\nSELECT name\nFROM items\nORDER BY id;\n\n\
-- name: get-item^\nSELECT name, note FROM items WHERE name = :name LIMIT 1;\n\n\
-- name: add-item!\nINSERT INTO items (name) VALUES (:name);\n";

fn database_app(changed: &[(&str, &str, &str)], more: &[(&str, &str)]) -> Made {
    let mut files = vec![
        ("app/main.py", DATABASE.to_owned()),
        ("app/parts.py", PARTS.to_owned()),
        ("app/settings.py", SETTINGS.to_owned()),
        ("app/queries.py", QUERIES.to_owned()),
        ("app/sql/items.sql", SQL.to_owned()),
    ];
    for (file, old, new) in changed {
        let found = files.iter_mut().find(|f| f.0 == *file).expect("the file");
        assert!(found.1.contains(old), "{old}");
        found.1 = found.1.replace(old, new);
    }
    files.extend(more.iter().map(|(p, t)| (*p, (*t).to_owned())));
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
    made(&files)
}

fn open(made: &Made, address: &str) -> bool {
    let found = route(made, address);
    found.1 && found.2 == "no dependency and no login: converted"
}

#[test]
fn a_repository_on_a_pool_connection_is_read_from_the_database() {
    let made = database_app(&[], &[]);
    let why: Vec<&str> = made
        .text
        .lines()
        .filter(|l| l.contains("closed(\"") || l.starts_with("// it ") || l.starts_with("// the "))
        .collect();
    assert!(open(&made, "GET /items"), "{why:#?}");
    assert!(open(&made, "GET /items/{name}"), "{why:#?}");
    for part in [
        "session.fetch(\"SELECT name\\nFROM items\\nORDER BY id\", &[])",
        "WHERE name = $1 LIMIT 1",
        "py_db::session(\"DATABASE_URL\")",
        "mod conv_db;",
        "sqlx = ",
    ] {
        assert!(made.text.contains(part), "{part} {}", made.text);
    }
    assert!(
        !made.text.contains("INSERT INTO items"),
        "a write was written"
    );
}

#[test]
fn a_chain_that_is_not_read_in_full_stays_closed() {
    let main = "app/main.py";
    let parts = "app/parts.py";
    let cases: [(&str, &str, &str); 7] = [
        // A login inside the chain.
        (
            parts,
            "def _get_repo(conn: Connection = Depends(_get_connection_from_pool)):",
            "def _get_repo(conn: Connection = Depends(_get_connection_from_pool), user=Depends(login)):",
        ),
        // The connection helper also runs a statement.
        (
            parts,
            "        yield conn",
            "        await conn.execute(\"SET ROLE reader\")\n        yield conn",
        ),
        (
            parts,
            "        yield conn",
            "        check(conn)\n        yield conn",
        ),
        (
            parts,
            "        return repo_type(conn)",
            "        check()\n        return repo_type(conn)",
        ),
        (
            parts,
            "        self._conn = conn",
            "        self._conn = conn\n        audit(conn)",
        ),
        (
            main,
            "        max_size=10,",
            "        max_size=10,\n        init=prepare,",
        ),
        (
            main,
            "app = FastAPI()\n",
            "app = FastAPI()\napp.state.pool = other\n",
        ),
    ];
    for (file, old, new) in cases {
        let made = database_app(&[(file, old, new)], &[]);
        assert!(!open(&made, "GET /items"), "{new}: {:?}", made.routes);
    }
}

#[test]
fn a_query_that_is_not_certain_stays_closed() {
    let sql = "app/sql/items.sql";
    let parts = "app/parts.py";
    let cases: [(&str, &str, &str); 6] = [
        (sql, "-- name: get-all-names", "-- name: get-all-names~"),
        (sql, "-- name: add-item!", "-- name: get-all-names"),
        (sql, "-- name: get-all-names", "-- name: get-all-names!"),
        (sql, "ORDER BY id", "ORDER BY id FOR UPDATE"),
        // SQL built from a user's text.
        (
            parts,
            "rows = await queries.get_all_names(self.connection)",
            "rows = await self.connection.fetch(\"SELECT name FROM \" + self.table)",
        ),
        (
            parts,
            "return [row[0] for row in rows]",
            "return [row[0] for row in rows if row]",
        ),
    ];
    for (file, old, new) in cases {
        let made = database_app(&[(file, old, new)], &[]);
        assert!(!open(&made, "GET /items"), "{new}: {:?}", made.routes);
    }
    let added = database_app(
        &[(
            parts,
            "count(*) FROM items WHERE name <> $1\", name)",
            "count(*) FROM items WHERE name <> '\" + name + \"'\")",
        )],
        &[],
    );
    assert!(!open(&added, "GET /items/{name}"), "{:?}", added.routes);
}

#[test]
fn a_path_from_a_setting_opens_only_under_its_default() {
    let app = "from fastapi import APIRouter, FastAPI\nfrom pydantic import BaseSettings\n\
               class S(BaseSettings):\n    api_prefix: str = \"/api\"\n\
               settings = S()\nrouter = APIRouter()\n\
               @router.get(\"/hi\")\ndef hi():\n    return \"hi\"\n\
               app = FastAPI()\napp.include_router(router, prefix=settings.api_prefix)\n";
    let there = made(&[("main.py", app)]);
    assert!(open(&there, "GET /api/hi"), "{:?}", there.routes);
    assert!(
        there
            .text
            .contains("eq_ignore_ascii_case(\"API_PREFIX\") && v != \"/api\"")
    );
    let sometimes = app.replace("app.include_router", "if settings:\n    app.include_router");
    let closed = made(&[("main.py", &sometimes)]);
    assert!(!open(&closed, "GET /api/hi"), "{:?}", closed.routes);
}

#[test]
fn a_package_named_dependencies_is_no_change_of_dependencies() {
    let app = "from fastapi import FastAPI\nfrom app.dependencies.db import get\n\
               app = FastAPI()\n@app.get(\"/hi\")\ndef hi():\n    return \"hi\"\n";
    let get = ("app/dependencies/db.py", "def get():\n    return 1\n");
    let there = made(&[("app/main.py", app), get]);
    assert!(open(&there, "GET /hi"), "{:?}", there.routes);
    let changed = format!("{app}app.router.dependencies.append(get)\n");
    let closed = made(&[("app/main.py", &changed), get]);
    assert!(!open(&closed, "GET /hi"), "{:?}", closed.routes);
}

#[test]
fn keywords_from_a_property_are_read_or_the_routes_close() {
    let app = "from fastapi import FastAPI\nfrom pydantic import BaseSettings\n\
               class S(BaseSettings):\n    @property\n    def kw(self):\n        return {\"title\": \"t\"}\n\
               settings = S()\napp = FastAPI(**settings.kw)\n\
               @app.get(\"/hi\")\ndef hi():\n    return \"hi\"\n";
    let there = made(&[("main.py", app)]);
    assert!(open(&there, "GET /hi"), "{:?}", there.routes);
    let unknown = app.replace(
        "\"title\": \"t\"",
        "\"dependencies\": [], \"route_class\": 1",
    );
    let closed = made(&[("main.py", &unknown)]);
    assert!(!open(&closed, "GET /hi"), "{:?}", closed.routes);
}
