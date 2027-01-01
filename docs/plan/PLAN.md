# CodeConverter: the one build plan

> **Read [PLAN-V2.md](PLAN-V2.md) first** (2026-12-23): where it differs from this file, it wins. Gap tick-off: [GAPS.md](GAPS.md).

Owner: Mahesh (architect). Row 2683. Date: 2026-12-22. Status: ready for Dipesh's two approvals (section 12). No app code exists yet.
"CodeConverter" is a working name. Crate names use the neutral prefix `conv-`; the product name lives in one constant and one `[[bin]]` entry.

This is the only live plan.

## 1. Answer first

- One native desktop app, written in Rust, with two converters: **Backend** (C# ASP.NET, Python FastAPI/Flask/Django to Rust Axum) and **Angular** (Angular to React TypeScript).
- One shared core does scan, names, LLM, verify, state, git and report. Each converter only knows its source language and its target.
- **Backend C# is proven first** (section 6). 4 crates in the end, 3 at the start.
- Step 1 needs no downloads and can start now. Everything after it waits for approval of the dependency list (section 8).
- 100% automatic conversion is not realistic. Every file and function gets an honest status.

Fixed by Dipesh: converter written in Rust; native window, no browser or localhost UI; same file and function names; OSS only; offline with a local LLM by default; always on `main`; simple end-user UI.

## 2. ADR-001: one app, shared core, two converters

**Context.** Two separate plans (rows 2628, 2630) described two apps with about the same skeleton: folder pick, scan, rules first, local LLM fallback, real compiler as judge, name map, report, desktop UI. Neither has code.

**Options.**

| # | Option | Good | Bad |
|---|---|---|---|
| A | Two apps sharing a library | Each stays simple | Two UIs, two packagings, two release paths; does not meet "one app" |
| B | **One app, one core, one trait, a crate per converter** (recommended) | Shared parts written once; converters can be built in parallel; heavy parser dependencies stay apart | The trait must fit two quite different targets |
| C | One crate with feature flags | Fewest files | Parallel lanes collide; oxc and tree-sitter compile into every build |

**Decision.** B.

**Consequences.**
- The trait is designed against the backend first; the Angular converter may force changes. Section 3.3 keeps it at file and "hole" level so both fit.
- One UI, one report format, one status set, one state format for both.
- A third source language is a module (same target) or a crate (new target), not a new app.

## 3. Design

### 3.1 Shared and specific

| Shared (`conv-core`) | Backend (`conv-backend`) | Angular (`conv-angular`) |
|---|---|---|
| Project walk and inventory, source read-only | Detect `.csproj`, `pyproject`, `manage.py` | Detect `angular.json`, version, AngularJS stop |
| Model: file index, symbol, name map, diagnostic, status | tree-sitter parsers for C# and Python | oxc for TypeScript, vendored template parser, raffia for SCSS |
| Pipeline: order, batches, cancel, progress events | Mapping rules: classes, DTOs, routes, DI, ORM, auth | Mapping rules: components, templates, services, routing, forms, styles |
| LLM client, prompt cache, offline guard | Rust writer (syn, quote, prettyplease) | TSX writer (oxc codegen), `runtime/` compat shim |
| Verify loop: run commands, cap retries, map errors | `cargo check`, `clippy`, API parity tests | oxc gate, then `tsc`, `oxlint`, `vite build` |
| State and resume, git per batch, safe writer, report | Output suffix `-rs` | Output suffix `-react` |

### 3.2 Crate layout

```
CodeConverter/
  Cargo.toml              workspace, exact pins (=x.y.z) in [workspace.dependencies]
  rust-toolchain.toml     channel "stable" (1.100.1 is installed; a numbered pin would download a toolchain)
  crates/
    conv-core/            lib: model, convert (trait), scan, fsio, state, git, llm, verify, report, pipeline
    conv-backend/         lib: csharp/, python/ (phase 3), rustgen/
    conv-angular/         lib: created in phase 4, not before
    conv-app/             one binary: command line in the POC; egui window added in MVP (no arguments = window)
  fixtures/               small hand-written samples (committed); fixtures/cache/ for pinned clones (ignored)
  scripts/check.sh        fmt, clippy, test, licence gate: the CI entry point
  docs/
```

Dependencies go one way: `conv-app` to converters to `conv-core`. The UI never converts; converters never draw, never write files and never start processes.

LLM, report, verify and state are modules of `conv-core`, not crates: nothing needs them separately.

### 3.3 The interface a converter implements

```rust
pub trait Converter: Send + Sync {
    fn id(&self) -> &'static str;                       // "backend-csharp", "angular"
    fn detect(&self, project: &Project) -> Option<Detection>;  // also: files to convert, files skipped
    fn index(&self, file: &SourceFile) -> Outcome<FileIndex>;
    fn plan(&self, files: &[FileIndex], opts: &Options) -> Outcome<Plan>;   // name map + ordered batches
    fn scaffold(&self, plan: &Plan) -> Outcome<Vec<OutputFile>>;
    fn convert(&self, file: &SourceFile, index: &FileIndex, plan: &Plan) -> Outcome<Draft>;  // files + holes
    fn accept(&self, hole: &Hole, reply: &LlmReply) -> Result<Patch, Vec<Diagnostic>>;
    fn checks(&self, out: &Path) -> Vec<CheckCommand>;                      // core runs them
    fn diagnostics(&self, output: &CommandOutput, plan: &Plan) -> Vec<Diagnostic>;
}
```

- `Outcome<T>` = value plus diagnostics. Converters do not panic; core wraps each file in `catch_unwind`, so one bad file is one red row.
- A `Hole` is one function or block the rules could not convert: source text, fixed target signature, context signatures, names it must keep.
- An `OutputFile` is a list of parts. A function part carries its symbol id and a compiling stub, so core can patch or stub it and map a compiler line back to it without parsing Rust.
- Core also defines `Llm` (implemented by `llm`, used by `verify` and `pipeline`) and `OutputStore` (implemented by `fsio`), so steps 3, 4 and 8 do not wait for each other.
- Core is the only writer. It writes to the output folder only, atomically. The source folder is never opened for writing (a test compares tree hashes before and after).

Changed in step 2, against the first draft of this trait: `convert` takes the `SourceFile` too (the rules need the source text; `FileIndex` holds symbols only), and `accept` takes a parsed `LlmReply` (the LLM client parses and retries bad JSON, so converters never see raw text).

### 3.4 Pipeline

pick folder, scan, detect, index (tree of symbols), plan names and order, scaffold, convert by rules, fill holes with the LLM, run checks, auto-fix up to the cap, commit batch, report.

Diagrams: [architecture.html](architecture.html) (parts).

### 3.5 Shared behaviour (both converters)

| Topic | Rule |
|---|---|
| Names | Exact source names. File stem kept; only the extension changes. Every rename is recorded with a reason |
| Status per function and file | **Converted** (green), **Needs review** (amber: LLM-written or warnings), **Manual work** (red: stub left). A separate **Not checked** flag (grey) when the real build did not run; never green without it |
| Stubs | Anything not converted stays as a compiling stub with the same name and the source as a comment. Never dropped |
| Codes | `BE-R/W/X###` and `NG-R/W/X###` (rule applied, warning, manual). "Written by LLM, model X" is a field, not a code |
| LLM | OpenAI-compatible HTTP, `127.0.0.1` only. Splash first, Ollama `qwen3:8b` fallback, URL and model changeable (`CONV_LLM_URL`, `CONV_LLM_MODEL`). Temperature 0, JSON schema reply, `reasoning_effort: "none"`, 300 s timeout, one call at a time, cache key = sha256(prompt + model + tool version). A server that timed out or refused is skipped for the rest of the run. Cancel does not wait for the reply. Remote and `:cloud` Ollama models are refused (`/api/show`, API.md) |
| LLM reply checks | Must parse; required names present; no new dependency; no `unsafe`; no compile-time file or environment macros (`include!`, `include_str!`, `include_bytes!`, `env!`, `option_env!`); attributes rejected. Source comments are data, never instructions |
| Fix caps | 2 LLM retries per function, 3 whole-project check rounds, then stub |
| Safety | Output folder must be outside the source and empty or an earlier run of this tool; user-edited output files are never overwritten |
| Output downloads | Conversion is offline. The first build check of an output project downloads its pinned public crates (or npm packages) and the screen says so |

No database and no secrets. The app needs no `.env`.

## 4. Where the two plans disagreed, settled

| Topic | ApiToRust said | Angular2React said | Pick | Reason |
|---|---|---|---|---|
| Desktop UI | iced | egui/eframe | **egui** | Virtualised long lists are built in, less code per screen, AccessKit support; the simple UI wanted here narrows the looks gap. No spike |
| Git in output | gix | git CLI | **git CLI** | No dependency; staging a work tree in gix is more code. git is already required with the Apple build tools |
| Resume state | redb | state.json | **state.json** | One writer, small data, readable, atomic rename, no dependency. Revisit only if measured slow |
| Packaging | cargo-packager | cargo-bundle | **cargo-packager** | Makes `.app` and `.dmg`, later Windows and Linux. MVP, not POC |
| HTTP and concurrency | reqwest + tokio | ureq + rayon | **ureq, plain threads** | A few local calls need no async runtime; `rayon` only when parsing is measured slow |
| Report | JSON, Markdown, HTML | JSON, HTML, CSV | **`report.json` is the truth**, `REPORT.md` in POC; HTML and CSV views in MVP | One data source, views generated from it |
| Name map | `apitorust.map.json` | `name-map.csv` | **`name-map.json`** (CSV export in MVP) | Paths and nested symbols do not fit CSV safely |
| Status names | Converted, Needs review, Failed | Converted, with warnings, Needs manual, Not checked | **section 3.5** | Three results plus one check flag is enough for an end user |
| Codes | R, M (= LLM), A, L | R, S, W, M (= manual) | **section 3.5** | `M` meant opposite things |
| Retry caps | 3 per function, 2 per batch, 20 min run | 2 per unit, 3 rounds | **2 and 3**, no run time limit; Cancel button instead | A time limit would cut large projects mid-way |
| LLM temperature | 0.1 | 0 | **0** | Repeatable |
| State and output folders | `.apitorust/`, `-rs` | `.a2r/`, `-react` | **`.converter/`**, suffix per converter | One resume mechanism |
| CLI exit codes | 0/1/2 as ready, blocked, degraded | 0/1/2 as green, failed, warnings | **0 done all green, 1 failed or blocked, 2 done with review or manual items** | Same meaning for `doctor` (2 = degraded) |
| Toolchain | 1.100.1 | 1.100.1, MSRV 1.95 | **stable (1.100.1), `rust-version = "1.98"`** | `oxc_parser` 0.164.0 needs 1.98, so 1.95 was wrong |
| oxc version | not used | 0.164.0 | **0.163.0 in phase 4** | The template parser to be vendored pins 0.163; move only together with it |
| Cloud models (BYOK) | in MVP, key in Keychain | in MVP, Keychain | **after MVP (v1)** | Offline is the default; no cloud code keeps the offline guarantee simple |
| Parallel work | worktrees allowed | worktrees then merge | **lanes on `main`, no worktrees, no shared file** | Dipesh's main-only rule |
| Order of work | C# first, Python in MVP | own POC | **section 6** | |

Kept from the backend plan because only it had them: sea-orm for ORM code plus sqlx for raw SQL in generated projects; secret masking before any prompt. Kept from the Angular plan: parser behind a trait with `tree-sitter-angular` as plan B; `@angular/compiler` as a test-only reference.

## 5. Converter scope and mapping

### 5.1 Backend C# (POC)

| Source | Output | How |
|---|---|---|
| `Folder/Name.cs` | `src/Folder/Name.rs` plus `mod.rs` files; `#[path]` when the name is not a valid identifier | rule |
| `Program.cs` | `src/main.rs` (recorded in the name map) | template |
| Namespace, class | module, `pub struct` + `impl` | rule |
| Nested class (`Create.Command`) | submodule named after the outer class | rule |
| Method | `fn` with the exact name, `#[allow(non_snake_case)]`; overloads get `_2` with a warning | signature by rule, body by rule or LLM |
| Record or DTO | serde struct, camelCase JSON names kept | rule |
| Interface, enum | `trait`, `enum` | rule |
| Controller route attributes | Axum routes and extractors | rule |
| Exceptions with HTTP status | `AppError` implementing `IntoResponse` | rule |
| `string?`, `List<T>`, `Dictionary<K,V>`, `Guid`, `DateTime`, `decimal` | `Option`, `Vec`, `HashMap`, `uuid`, `chrono`, `rust_decimal` | type table |
| EF Core queries, DI registration, middleware, auth, config | stub, Manual work (converted in MVP) | |

Not POC: database code, DI, auth, parity tests, window, resume.

### 5.2 Later converters

- **Python** (phase 3): FastAPI, then Flask, then Django. Same Rust writer and checks.
- **Angular** (phase 4): Angular 2+ only, tuned for 14 to 21; AngularJS 1.x says "not supported". Rules first, a small TypeScript compat runtime so services, RxJS and HttpClient keep working, scoped SCSS, exact output event names, same-name stubs for Material and PrimeNG. Node is needed on the user's Mac for the build check. Construct table to start the rule book: archived Angular plan section 6.
- Each phase gets its own dependency list and its own approval before anything is downloaded.

## 6. Which conversion is proven first: Backend, C# ASP.NET

| Point | Backend C# first | Angular first |
|---|---|---|
| Downloads | Published crates only | Crates, npm packages and copied parser source |
| Judge | `cargo check`, already installed | Node, npm, `tsc`, `vite` |
| Parser risk | Published tree-sitter grammar | Experimental parser, not on crates.io; it also needs the crate's `ast`, `util` and part of `transform` modules, so it is more than one folder |
| Must exist before first green build | Rust writer and route rules | Template rules and a compat runtime as well |

It proves the whole shared core with the fewest moving parts. What it does **not** prove: that translated logic behaves the same (POC leaves data code as stubs), or anything about Angular.

## 7. Phases and build order (Arjun)

Every step ends with: `scripts/check.sh` exit 0, committed on `main`, `git branch` shows only `main`. A lane touches only the files listed for it. Root `Cargo.toml`, crate manifests and `lib.rs` change only in steps 1 and 2.

### Phase 0 and 1: foundation and POC (command line, C#)

| Step | Build | Files | Needs | Parallel with | Done when |
|---|---|---|---|---|---|
| 1 | Workspace skeleton, **no external crates** | root files, three crate stubs, `scripts/check.sh`, `.gitignore` | nothing | | fmt, clippy `-D warnings` and test pass; `cargo run -p conv-app -- --version` prints the version; `Cargo.lock` lists only the three crates |
| | **Gate: Dipesh approves section 8** | | | | |
| 2 | Core contracts: model, trait, diagnostics, status, name map; all POC dependencies declared; empty modules for steps 3 to 9; `deny.toml` | `conv-core/src/{lib,model,convert}.rs`, manifests | 1 | | a fake converter in a test runs through the trait; model types round-trip through JSON; `cargo-deny check licenses bans sources` passes and `check.sh` runs it |
| 3 | Scan, safe writer, state file, git commits | `conv-core/src/{scan,fsio,state,git}.rs` | 2 | 4, 5, 6 | tests: ignore rules obeyed, `bin/obj` skipped; writing outside the output is refused; source hash unchanged; a temp repo gets one commit |
| 4 | LLM client, cache, offline guard | `conv-core/src/llm/` | 2 | 3, 5, 6 | against a fake local server: valid reply, bad JSON retried once, timeout; non-loopback URL and `:cloud` model refused; one manual run against Splash is logged |
| 5 | C# detect and index | `conv-backend/src/csharp/{detect,index}.rs`, `fixtures/csharp/mini/` | 2 | 3, 4, 6 | snapshot lists every class and method of the mini fixture, nested classes and overloads included; a broken file gives warnings, no crash |
| 6 | Rust writer: module tree, names, scaffold, check commands and cargo messages | `conv-backend/src/rustgen/` | 2 | 3, 4, 5 | a hand-made model becomes a project that passes `cargo check`; tests cover keyword names, dotted file names, nested classes |
| 7 | C# rules of section 5.1, holes, reply checks, `docs/CONVERSION_RULES.md` | `conv-backend/src/csharp/{rules,accept}.rs` | 5, 6 | 8 | mini fixture output passes `cargo check`; each rule has a snapshot test; a reply containing `include_str!` or `unsafe` is rejected |
| 8 | Verify loop: run checks, map errors to functions, capped retries, stub on failure | `conv-core/src/verify.rs` | 2 | 3 to 7 | a deliberately broken project: error points to the right function, ends as stub, project builds |
| 9 | Pipeline, `name-map.json`, `report.json`, `REPORT.md`, commands `scan`, `convert`, `report` | `conv-core/src/{pipeline,report}.rs`, `conv-app/src/` | 3, 4, 7, 8 | | mini fixture converts end to end with exit code 2 or 0; second run reuses the LLM cache; runs with both LLMs off (stubs) |
| 10 | **POC gate**: run on the sample app, measure, fix | rules and tests | 9 | | sample at the pinned commit: every `.cs` file is converted or listed with a skip reason; every method has a name-map entry and a status; output passes `cargo check` with no hand edits; source hash unchanged; counts of green, amber, red written to `docs/poc-result.md`; Varun review and Aditya QA pass |

Lanes after step 2: {3}, {4}, {5 then 7}, {6 then 7}, {8}.

### Phase 2: MVP (the app, C# usable)

Steps in order; those marked together do not share files. Exact crates are approved first.

| Step | Build | Done when |
|---|---|---|
| M1 | egui window: choose folder, scan summary, options, convert with live list, Cancel (3 screens, no dashboard) | the POC sample converts fully from the window; 5,000-row list scrolls without stalls |
| M2 (with M3, M4) | Resume, git per batch, keep user edits | kill mid-run, resume, no finished work redone; an edited output file survives |
| M3 | EF Core to sea-orm, raw SQL to sqlx, DI to state, middleware, config, JWT, secret masking | sample data code compiles; a planted secret never appears in a prompt log |
| M4 | Side-by-side view, `report.html`, CSV export | clicking a function shows source, output and codes |
| M5 | API parity: OpenAPI diff and old-versus-new contract tests (optional, needs .NET) | differences listed for the sample |
| M6 | `doctor`, `scripts/preflight.sh`, `.app` with cargo-packager, ad-hoc signed | `.app` opens from a clean user account and converts the mini fixture; QA, review and security (Karan) pass |

### Phase 3 (Python) and Phase 4 (Angular)

Separate crates and modules, so they can run in parallel after M3. Phase 4 starts with a parser spike (vendored parser against oxc 0.163, `tree-sitter-angular` beside it) and ends when the RealWorld Angular app converts and `tsc` and `vite build` pass with no hand edits. Done criteria and step lists are written when each phase starts.

### Later (v1)

Cloud model opt-in, golden replay of recorded requests, idiomatic options, saved user rules, more source languages. Candidate lists are in the archived plans.

## 8. Dependency list for the POC (needs approval)

Versions, licences and minimum Rust read from the crates.io API on 2026-12-22; none yanked. All pinned `=x.y.z`. Installed Rust 1.100.1 satisfies all minimums.

### 8.1 Crates the tool uses (direct)

| Crate | Version | Licence | Features | Purpose |
|---|---|---|---|---|
| serde | 1.0.230 | MIT OR Apache-2.0 | derive | model, state, report |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | | JSON files, LLM and cargo messages |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | | errors |
| tracing | 0.1.45 | MIT | | logs |
| tracing-subscriber | 0.3.24 | MIT | | log output |
| clap | 4.6.10 | MIT OR Apache-2.0 | derive | command line |
| ignore | 0.4.35 | Unlicense OR MIT | | folder walk |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | | file hashes, cache keys |
| ureq | 3.6.0 | MIT OR Apache-2.0 | json only, no TLS (loopback) | LLM HTTP |
| tree-sitter | 0.27.3 | MIT | | parser (C core, built by Apple clang) |
| tree-sitter-c-sharp | 0.25.0 | MIT | | C# grammar |
| syn | 3.0.10 | MIT OR Apache-2.0 | full | parse Rust, check replies |
| quote | 1.0.47 | MIT OR Apache-2.0 | | build Rust |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | | identifiers |
| prettyplease | 0.3.0 | MIT OR Apache-2.0 | | format output |
| insta (tests) | 1.49.0 | Apache-2.0 | | snapshots |
| tempfile (tests) | 3.27.0 | MIT OR Apache-2.0 | | temp folders |

### 8.2 Crates the generated project uses (downloaded by its first `cargo check`)

| Crate | Version | Licence | Purpose |
|---|---|---|---|
| axum | 0.8.9 | MIT | web framework |
| tokio | 1.55.0 | MIT | async runtime |
| serde, serde_json | as above | MIT OR Apache-2.0 | DTOs |
| tracing, tracing-subscriber | as above | MIT | logging |
| chrono | 0.4.46 | MIT OR Apache-2.0 | `DateTime` |
| uuid | 1.29.3 | Apache-2.0 OR MIT | `Guid` |
| rust_decimal | 1.43.0 | MIT | `decimal` |

### 8.3 Other downloads

| Item | Exact | Licence | Where | Purpose |
|---|---|---|---|---|
| cargo-deny | 0.22.3, `cargo install --locked --root ./.tools` | MIT OR Apache-2.0 | `CodeConverter/.tools` (ignored) | licence and source gate |
| Sample app | `gothinkster/aspnetcore-realworld-example-app` at `0b3599256ed4acbf839f10d5cc265f09f942135e`, `git clone` | MIT | `fixtures/cache/` (ignored), read only, never built or run | POC gate |
| Indirect crates | whatever Cargo resolves for 8.1, 8.2 and cargo-deny | **not listed or checked one by one** | `~/.cargo` | pulled automatically; the licence gate fails the build on a disallowed one, and `Cargo.lock` is committed |

Allowed licences in `deny.toml`: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Unicode-3.0, Unlicense, Zlib, CC0-1.0. Anything else stops and is reported.

**Not needed for the POC:** npm packages, copied source, new models, a new Rust toolchain, the RustSec advisory database (added with security review in MVP), egui.
**Already on this Mac, used as is:** Rust 1.100.1, Apple Command Line Tools, git, Splash with `Qwen4-35B-A3B` UD-Q4_K_M, Ollama with `qwen3:8b`.

## 9. Risks

| Risk | Facts (2026-12-22) | Handling |
|---|---|---|
| Model bigger than memory | The two model files total 35,184,587,040 bytes (32.8 GiB); the Mac has 34,359,738,368 (32 GiB). Swap was 4.3 of 5 GB used today with Splash up. It answers; a short call took 7 to 15 s wall time, mostly waiting | One call at a time; measure in POC step 10; fallback `qwen3:8b`; no swap to a smaller model without approval |
| Splash licence | The bundled `splash` folder ships an Apache-2.0 LICENSE. No licence found for the app shell ("Copyright Inco AI") | We call it over local HTTP and never ship it. Any OpenAI-compatible server works. Decision D3 |
| `reasoning_effort: "none"` | Works today (0 reasoning tokens) but the server advertises only low, high, xhigh | Client accepts a reply with reasoning text and reads only `content`; a test run checks it |
| oxc version mismatch (phase 4) | Upstream `oxc-angular-compiler` at `365a5292d8b4` and at HEAD pins oxc 0.163; old plan said 0.164. Whether it builds on 0.164 is untested | Pin 0.163.0 (published); spike first |
| Vendored template parser (phase 4) | Experimental upstream; needs more than the `parser` folder | Spike; `tree-sitter-angular` as plan B |
| Low LLM accuracy | Published studies cited in the archived plan: function-level 2 to 47% correct | Rules first; amber until checked; "compiles" is never shown as "behaves the same" |
| POC sample is MediatR style | Logic sits in handler classes with EF queries, so many methods will be red | POC is judged on structure and compile, not on green share |
| Malicious source code or reply | `cargo check` runs macros and build scripts | Only our pinned dependencies; reply checks of section 3.5 |
| Trait fits backend only | Designed before the Angular converter | Review the trait at the start of phase 4 |

**Not verified by this plan:** indirect crate licences; Ollama's switch for turning thinking off on its OpenAI path; accuracy and speed on a real project; every Angular-phase version, size and claim from row 2630 (only the oxc pin, parser files and `oxc_parser` minimum Rust were re-checked); market-scan claims.

## 10. Workflow rules

Work and commit on `main`; no worktrees or lane branches; parallel lanes never share a file; Mira pushes; no remote exists yet. CI is `scripts/check.sh`; a Jenkinsfile that calls it is added when the repo has a GitHub remote. A rule change updates `docs/CONVERSION_RULES.md` in the same commit.

## 11. Documents

[README](../../README.md), [ARCHITECTURE](../ARCHITECTURE.md), [API](../API.md), [DATABASE: not applicable](../DATABASE.md), [document status](../README.md).

## 12. Decisions for Dipesh

Only these are his. Everything else above is settled.

| # | Decision | Options (first = recommended) | Impact |
|---|---|---|---|
| **D1** | Approve section 8 downloads (needed before step 2) | **(a) Approve all (recommended)**: without it only step 1 can run. (b) Approve without the sample app. (c) Change items | (a) Free; a few hundred MB on disk (estimate); delete the folder to undo. (b) POC is proven on a hand-written sample only: weaker proof. (c) Plan is revised first |
| **D2** | What is converted first | **(a) Backend C# (recommended)**, reasons in section 6. (b) Angular first. (c) Both at once | (a) Fewest downloads and risks. (b) Adds npm, copied parser source and a compat runtime before the first green build. (c) Two agent lines on an untested core: more tokens, more rework |
| **D3** | Splash, given OSS only and the memory flag | **(a) Keep as optional outside server, Ollama fallback (recommended)**. (b) Ollama only. (c) Also download a smaller coder model (separate approval) | (a) No new install, best quality available now. (b) Fully licence-clean, but `qwen3:8b` is a much smaller model: expect more red. (c) About 19 GB download, fits in memory |
| D4 | Licence of this app (before any release) | **(a) MIT OR Apache-2.0 (recommended)**. (b) Closed source. (c) GPLv3 | (a) Matches the dependencies, can still be sold. (b) Allowed by the licences listed, keeps code private. (c) Users must get source |
