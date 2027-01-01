# CodeConverter (working name)

A tool, written in Rust, that converts a project to a new stack while keeping file and function names, and reports
what it could not convert or prove. It is for developers planning a rewrite who want a starting point they can
review, not a finished migration.

**Status: prototype.** Expect incomplete output. "Compiles" does not mean "behaves the same".

| From | To | State |
|------|----|-------|
| C# ASP.NET | Rust Axum | main path |
| Python FastAPI | Rust Axum | experimental, rules only (no model) |
| Angular | React TypeScript | experimental, rules only (no model) |
| Python Flask or Django | | detected, not converted |

## What works today
- Command line: `scan`, `analyze` (project graph), `preflight`, `convert`, `front`, `status`, `report`.
- A native window (`codeconverter-window`): no browser and no local web server.
- A report of every item: converted, please check, or left for you.
- Optional help from a local model for C# functions that no rule converts.
- macOS only: with your yes, build and run the old app in a locked box and compare its answers with the new one
  (experimental; read [docs/API.md](docs/API.md) for what it does and cannot do).

## Limits
- Read `REPORT.md` in the output folder before anything else.
- **Check the open routes.** The report starts with the routes that answer without a login check: compare each with
  the original. The new server listens on `127.0.0.1` only; `ADDR=0.0.0.0:5000` opens it to the network.
- Login: a JWT login that is read in full is converted. The new app reads the signing key from the setting your code
  names and stops at start when it is missing or weak. Register, login and editing a user are not converted yet, so
  the new app gives out no token when the sign-in route is one of them.
- Routes that write are converted for SQLite and PostgreSQL projects only. Who may use them is carried over,
  not proven.

## Requirements
- Rust stable, 1.98 or newer, with rustfmt and clippy.
- git. On macOS, the Apple Command Line Tools.
- For Angular projects: a recent Node.js, and the template helper installed once (below).
- Optional: a local model server on `127.0.0.1` (Splash on port 8000 or Ollama on port 11434).

## Install and run

```sh
git clone https://github.com/DipeshPansuriya/CodeConverter.git
cd CodeConverter

cargo run -p conv-app -- scan <project folder>                        # look and count, writes nothing
cargo run -p conv-app -- convert <project folder> --out <new folder>  # convert, build, report
cargo run -p conv-app -- report <new folder>                          # print the last report
cargo run -p conv-window                                              # the window
```

The output folder must be outside the project: new, empty, or from an earlier run. The source folder is not changed.
The first build of an output project downloads public crates from crates.io.

For Angular, first:

```sh
(cd crates/conv-angular/helper && npm ci --ignore-scripts)
```

## Example

```sh
cargo run -p conv-app -- convert fixtures/csharp/mini --out ../mini-rust --no-llm
```

This converts the small sample in the repository without a model, so functions no rule covers stay as stubs.
Exit codes: 0 all green, 1 failed or blocked, 2 done with items to review.

`cargo run -p conv-app -- --help` lists the commands; [docs/API.md](docs/API.md) describes every option.

## Configuration
No `.env`, database or secrets are needed to convert.

| Variable | Meaning |
|----------|---------|
| `CONV_LLM_URL` | model server to use (this computer only) |
| `CONV_LLM_MODEL` | model name to ask for |

## Tests

```sh
cargo test --workspace --locked
scripts/check.sh    # format check, clippy, tests, licence check
```

`check.sh` needs `cargo-deny` in `./.tools`:

```sh
cargo install cargo-deny --version 0.22.3 --locked --root ./.tools
```

The tests build real output projects, so the first run downloads their crates and takes time.

## Project layout

| Path | Content |
|------|---------|
| `crates/conv-app` | command line |
| `crates/conv-window` | native window |
| `crates/conv-core` | pipeline, report, model client |
| `crates/conv-backend` | C# and Python to Rust |
| `crates/conv-angular` | Angular to React |
| `crates/conv-runner` | the locked box that runs the old app |
| `fixtures/` | small sample projects and expected results |
| `docs/` | plan, architecture, rules |

## Documentation
[Architecture](docs/ARCHITECTURE.md) · [Commands and contracts](docs/API.md) ·
[Conversion rules](docs/CONVERSION_RULES.md) · [Plan](docs/plan/PLAN.md) ·
[Contributing](CONTRIBUTING.md) · [Security policy](SECURITY.md)

## License
MIT. See [LICENSE](LICENSE).
