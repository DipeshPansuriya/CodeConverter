# CodeConverter: contracts

**Status:** types fixed by PLAN step 2, 2026-12-22. There is no network API: the app serves nothing.

## Command line (POC)
The binary is `codeconverter` (crate `conv-app`). Results go to stdout, progress and errors to stderr.

| Command | Does |
|---|---|
| `scan <src>` | detect and count, writes nothing |
| `analyze <src> --out <dir>` | write the project graph (see Project graph); reads the source only: no model, no network, nothing built or run. 0 written, 1 not |
| `convert <src> --out <dir> [--name <n>] [--no-llm]` | write the graph, convert, check, report. `--name` defaults to the output folder's name. `--no-llm` leaves every hole as a stub |
| `status <dir>` | show where a running, finished or stopped run of that output folder is; writes nothing |
| `preflight <src> [--run-old-app]` | "Before we start": reads files only; with the option it also says what the locked box does and cannot do |
| `report <dir>` | print the last report, made again from `report.json` |
| `--version`, `--help` | |

### The old app (macOS only)

| Option of `convert` | Does |
|---|---|
| `--run-old-app` | prints what the locked box does and cannot do and asks `Build and run your old app on this computer now? [y/N]`. Only `y` or `yes` is a yes; anything else, also a closed input, is no, and the conversion goes on without proof. With a yes: the old app is restored, built, run and stopped in the box before the conversion; after it, if the new project was built, both are compared (below) |
| `--yes-run-old-app` | with `--run-old-app`: do not ask (for scripts). The limits are not printed |
| `--old-app <project file>` | the app to run, if the folder holds more than one web app; path inside the source |
| `--probe <path>` | a path to read once with GET from the running old app, shown without its values; may be repeated. It is not part of the comparison |

`--yes-run-old-app`, `--old-app` and `--probe` need `--run-old-app`. None of them changes the exit code.

**Comparison.** The new project is built with `cargo build --release` outside the box, as its check is; both apps then run in boxes of their own, on a port of their own, each run with a fresh copy of the same database: the one the old app makes at its start, with two made-up users if it can make them. Connection names that only the code reads (`GetConnectionString("X")`, also through a constant, and `Configuration["..ConnectionString"]`) are given the box's own SQLite file as well; a setting that chooses the database provider is set to `sqlite` when the app has that provider. Your own data is not used. The made-up users sign in again on each run, by a `Bearer` or `Token` header or by a cookie, as the app's own answer shows. Requests come from the old app's OpenAPI document, then from the routes of the graph (which hold no request body), at the addresses the report gives their actions. Each route is asked without a login, and where a login exists as a user and as another user. The old app is compared with itself first. Rows that the app can make through its own POST routes, as the first user, and what its lists show are made once, before the start of every run; their names and ids stand in the paths in place of made-up ones. Where a path names a row and the method writes, another user and a changed login are asked before the row's owner.

**Rows.** Each app is started twice with nothing asked. What is compared is what the requests changed against that start: rows added, removed and changed. A column that differs between the two starts is not compared in rows that were there before (it is named under "not looked at"). A password, hash or salt column that a request writes is "changed, value not compared", and the verdict says so.

| Verdict | Means |
|---|---|
| `same` (shown "proven same") | every kind of request planned for the route gave the same status, `Content-Type`, `Location`, `WWW-Authenticate`, JSON and changes to database rows, and at least one reached the route (2xx). The number of requests is shown |
| `different` | what differs is listed in plain words |
| `not_compared` | why is said: the new app answers 501; the old app does not answer the same twice; no request body is known; no valid user could be made; every request was turned down; the run failed or was stopped |

Evened out: ids (GUIDs) and times a run made itself, signed tokens, trace ids, the work folder and port. Never: numbers (so who acted is compared), a value that is set against one that is not, error messages. Limits of one run: 60 routes, 30 minutes, 1 MB an answer.

The result is kept in `<out>/.converter/comparison.json` and printed by `convert` and `report`; each `convert` removes the earlier one. 

**What is proven.** After the comparison `convert` writes `<out>/.converter/proven.json`, puts who answers each address into `report.json` (`front.addresses[].label`) and `REPORT.md`, and prints how to start the front beside the old app. An address is `proven` only if the comparison found no difference and: a request was answered (2xx) with content, or for a write changed rows; behind a login, a request without a login and one with a changed login were turned down; a write (not a sign-in) changed rows; a write on a row behind a login was turned down for a second user; no password hash was stored; a token the new app wrote was taken by the old one. Else it is `not_proven`, `different` or `not_tried`, with the reason. The list holds a stamp of the generated `src` and `Cargo.toml` and one of the source files: if either changed, the front counts nothing as proven, sends every address to the old app and says so at start. The stamps find changes; they are no protection against someone who can write the folders. `CONV_FRONT_SOURCE` names the source folder where it is not where it was compared.

| Label | Means |
|---|---|
| `Rust (proven)` | open by the gate and proven: the only one Rust answers |
| `old app: not proven yet` | open, not proven or not tried |
| `old app: not converted` | closed by the gate |
| `old app: gave a different answer` | open, and the comparison found a difference |

| Field | Type | Content |
|---|---|---|
| `schema` | number | 1 |
| `ran` | bool | false if nothing could be compared |
| `failed` | text or null | why, when `ran` is false |
| `same`, `different`, `not_compared` | number | routes of each verdict |
| `notes` | list of text | sources of the requests, users, database |
| `routes[]` | list | `method`, `path`, `verdict`, `requests` (answers compared), `why`, `differences` (list of text), `in_words` (the same in a few plain words: what was asked, with or without a login, what differs, what was not looked at) |

The texts hold values of the made-up data and of the app's answers: escape them before showing them in a page.

Exit codes of `convert`: 1 failed, blocked or cancelled. 0 only when something was converted and checked green (`not_needed` functions block nothing, but a run with only those is 2), no source file was skipped and no diagnostic is `manual` or `error`. 2 everything else, also when nothing could be checked (no `cargo`). `scan`, `status` and `report` give 0, or 1 when they cannot do their job. Wrong arguments give 1.

Ctrl-C and SIGTERM stop the run: the running check and its child processes are ended, and the report says `cancelled`.

The first check of an output project downloads its pinned public crates (`cargo fetch`, the crates of all platforms); `convert` says so before it starts.

## In-process
`Converter`, `Llm` and `OutputStore` in `conv-core/src/convert.rs` (PLAN.md 3.3). Data types: `conv-core/src/model.rs`; their field names are the JSON names below.

The C# converter's `settings` hold, for the whole project, among others `wiring`: the service registrations as JSON (`registered`, `refused`), read by the rules (CONVERSION_RULES 2.15b). In-process only.

## Files written into `<out>/.converter/`
| File | Type | Content |
|---|---|---|
| `state.json` | `State` | what the last run did |
| `name-map.json` | `NameMap` | every source name and where it went |
| `report.json` | `Report` | result per file and function |
| `cache/` | step 4 decides | LLM replies by sha256 key |
| `written.log` | JSON lines | every text the tool wrote; see below |
| `progress.jsonl` | JSON lines, `Event` | every step of the last run; see Progress |

`cache/`: only small (up to 1 MiB) regular files are read, never through a link, also not a linked `cache` or `.converter`. Known limit: entries are not signed, so someone who can write into the output folder can plant a reply without any model. A planted reply passes the same checks as a model's and its function stays Needs review.

### Check commands
`Converter::checks` returns `CheckCommand`s; the core runs them in order, each with its own timeout and Cancel. Two fields say what the core must do for them (both default to off):

| Field | Meaning |
|---|---|
| `network` | the command downloads and compiles nothing. Only it gets the proxy and certificate variables. If it fails and names no line, the next command still runs; if that one fails too, the result is `not_run` with the download's message |
| `guard` | `BuildGuard`: the build files of this target. The converter lists them; the core looks right before each command. Anything wrong gives `not_run`, with the file named, and the command is not started |

| `BuildGuard` | Rule | Rust target |
|---|---|---|
| `forbidden` | must not exist in `<out>`, also not as a link | `.cargo`, `build.rs`, `rust-toolchain`, `rust-toolchain.toml` |
| `forbidden_above` | must not exist in any parent of `<out>` | `.cargo/config`, `.cargo/config.toml`, `rust-toolchain`, `rust-toolchain.toml` |
| `users_own` | folders that are allowed although above `<out>` | `CARGO_HOME`, `~/.cargo` |
| `exact` | must hold the text this run wrote (not what `written.log` says) | `Cargo.toml` |
| `vetted` | written by the build tool; its text must pass a test (not serialised) | `Cargo.lock`: cargo's own layout, crates.io as the only source |
| `build_output` | build folder outside `<out>`; its name must be the first 16 of the SHA-256 of the out path | `<cargo home>/codeconverter-target/<hash>` |

For the Rust target the commands are `cargo fetch`, then `cargo check --offline`.

- **An output folder from someone else:** planted config, build scripts, toolchain files, manifests and lock sources are refused. Source files (`.rs`), edited or added, are kept and built as before; compiling them runs no program of theirs.
- **An edited `Cargo.toml`** is kept and the project is not built: a manifest can name build scripts and other code, and an edit by the user cannot be told from a planted one. Move it away and run again to have the project checked.
- **A `Cargo.lock`** may be changed by the user (`cargo update`) as long as every dependency stays on crates.io.
- **Parent workspaces** do not apply: the written `Cargo.toml` is its own `[workspace]`.
- **The user's cargo config** (`~/.cargo/config.toml`, or `CARGO_HOME`) is left alone and applies to both commands, with its registry mirror, proxy and wrapper.
- **Build output** is never read from `<out>/target`, by the check, the comparison or Run in the window (`conv_runner::newapp`, row 2894 N10). `cargo run` typed by the user still uses that folder. Each build folder holds a file `origin` naming its output folder, rewritten at every check.
- **Disk space:** at every check, build folders are removed whose output folder is gone or that no check used for 30 days. Only a folder whose `origin` gives its own name is touched.
- **`CONV_BUILD_DIR`:** an absolute folder outside `<out>` that takes the build folders instead (the C# `checks` use it too, so a test that runs the command itself does). `.cargo/config.toml` of this repository points tests (and `cargo run`) at `target/output-builds`.
- A command gets only the environment variables of `CHECK_ENV` (plus `NETWORK_ENV` for a download) in `conv-core/src/verify.rs`. Relative entries, and entries inside `<out>`, are dropped from `PATH` and from the folder variables, so no tool is run from the output folder.
- The commands are not sandboxed.

`REPORT.md` is written at the output root, for the person who asked for the conversion. It starts with one short page ("In short": how many routes answer with real code, the result, the main causes with counts, what to do first), then the open routes ("Open routes: check these against the original"); the long lists follow. The command line says how many routes answer before and after its lists. Text from the source appears in it only inside code spans.

The written server listens on `127.0.0.1:<port>` unless the environment variable `ADDR` of the new project names another address, and prints the address at start. As ASP.NET it finds routes without regard to case and with one `/` at the end, keeps `%2F` in a route value, and, where `AllowedHosts` of `appsettings.json` names hosts, answers 400 to any other (rule book 2.13i, 2.13j). For a web app with routes `REPORT.md` has the section `Check by hand before others can reach it` (`web.config` access rules, https redirect and HSTS, settings from environment or command line, `applicationUrl`).

A run commits, in `<out>/.git`, only the files it wrote: the output files, `REPORT.md`, `name-map.json` and `report.json`. Then it saves `state.json`. `target/` and `Cargo.lock` of the output are not committed.

### Git (`conv-core/src/git.rs`)
The output folder may come from someone else, so git never reads `<out>/.git` as its repository. It runs inside a fresh private one (in the temporary folder) that is given only `<out>/.git/objects`; files are stored byte for byte, and the branch, its log and the index are replaced by the tool. No config, hook or attribute of the output, the user or the system is loaded: nothing of theirs can run a program or change what is stored. The user commits in `<out>` as usual, with their own settings; what they staged stays staged, and our commit goes on top of theirs (no hook or signature on ours).

No history is written, with the reason as a `warning` diagnostic, when `.git` is a file or link, holds `commondir`, `objects/info/alternates` or links at the places written to, a log that is not a file of its own (a FIFO, a hard link), uses another object or ref format (sha256, reftable), has an `index.lock`, or has an index git cannot update on its own (split index). The files are written all the same.

### Hard links and sizes
A file of the output folder with more than one hard link is also a file somewhere else: it is neither read nor appended to (`fsio::not_special`, the one question for every such path), and a run over `.converter/` or `.gitignore` holding one stops before it writes. A C# type with more than 2,000 members is left out, named in the report, and closes all routes.

### `written.log`
Written by `fsio.rs`, appended to, never rewritten. One object per line: `{"path": path, "hash": hash, "done": bool}`. A line with `done: false` goes before the file is replaced and one with `done: true` after it, so a run stopped in between still knows its own file. `hash` is of the text. A file on disk whose hash the log does not know was edited by the user. The log also marks the folder as an earlier run of the tool. A line that does not parse is ignored.

### Value formats
| Type | JSON |
|---|---|
| path | relative string with `/` |
| hash | lower case hex SHA-256 |
| `SymbolId` | `"<path>#<Outer.Inner.Name>~<n>"`, `n` from 1 for same names (overloads). Unique per output function: each accessor has its own id |
| `Code` | `"BE-R001"`: `R` rule, `W` warning, `X` manual; `NG-` for Angular |
| `Status` | `"not_needed"` (schema code, reclassified, not converted; never decides a group over another status), `"converted"`, `"needs_review"`, `"manual"` |
| `Severity` | `"info"`, `"warning"`, `"manual"`, `"error"` |
| `SymbolKind` | `"file"`, `"class"`, `"record"`, `"struct"`, `"interface"`, `"enum"`, `"enum_member"`, `"constructor"`, `"method"`, `"function"`, `"property"`, `"field"`, `"accessor"`, `"endpoint"` |
| optional field | `null` when absent |
| `Param` (in `Symbol.params`) | `{name, type_name, attributes, default}`; `default` is the source text after `=`, `null` without one. JSON with no `default` key still loads |

Backend code numbers: `001` to `099` for `rustgen` (step 6), `100` and up for the C# rules (step 7).

### `report.json` (`Report`)
| Field | Type | Meaning |
|---|---|---|
| `tool_version`, `converter` | string | |
| `failed` | bool | run failed or blocked, or output does not build |
| `files` | `FileResult[]` | |
| `skipped` | `{path, reason}[]` | source not converted, and why; a folder ends in `/` |
| `excluded` | `{path, reason}[]` | optional: left out on purpose (build output, `.git`, packages); does not count for the exit code |
| `check` | `"passed"`, `"failed"`, `"not_run"`, `"cancelled"` or null | optional: result of the check |
| `check_reason` | string or null | optional: why the check did not run |
| `check_rounds` | int or null | optional: how often the checks ran |
| `routes` | `{verb, path, file, line, open, why, reach, around}[]` | optional: every controller route; `open` answers without a login check; `reach` (absent, or a `Reach`) on an open route whose code, from the handler on, can run into something not converted: it does not count as working. Also every mapping read (`open` false): `why` starts "this route could not be read" for one not registered and "found, not converted" for framework routes and user interfaces (`verb` empty) and for a controller route the new app does not have (`verb` set). `around` (may be absent): `{kind, name, state, why}[]`, what stands on the way of a request, in the order it runs; `state` is `Converted`, `NotConverted` or `Unknown`; a route with anything but `Converted` is closed (CONVERSION_RULES 2.13) |
| `read_outside` | path[] | optional: files above the source folder that the original's build reads |
| `kept` | path[] | optional: output files the user edited, left alone |
| `llm_calls`, `llm_cached` | int or null | optional: LLM calls, and how many the cache answered |
| `diagnostics` | `Diagnostic[]` | not tied to a source file |
| `packages` | PackageUse[] | optional: every package a project or shared build file takes. `{name, version, fate, target, licence, effect}`; `fate` is `crate`, `own_code`, `not_needed` or `no_equivalent`; `REPORT.md` shows them under "Packages" |
| `apart` | `{symbol, group, why}[]` | optional: functions that are not API code, each with its proof; `group` is `not_api` or `taken_over` (only counted for a `manual` function). Every other function is API code (CONVERSION_RULES 4.5) |
| `sharing` | object or null | optional: what to read before the app is shared. `secrets` (`{file, line, name}`: a line of `src/` that holds a key, password, token or connection text with its password; never the value), `handled` (same shape, absent when empty: lines that only handle one, such as a setting's name, a claim or a message. A member given as the kind of a setting, `Type = SchemeType.ApiKey`, names no other text), `access` (`{symbol, file, line, why}`: converted functions that answer 401 or 403, read the user, token or role, use a hash, or compare a request value with a fixed value), `unread` (source files not fully checked). Told by the words a function uses: not complete |

In `diagnostics`, `check_reason` and `account`, a hidden value of the source (every text the model is not shown, and every secret) that a compiler, check or model message quotes is replaced before it is stored or printed. `REPORT.md` shows `sharing` as "Before you share this app", and `convert` ends with one line of it.

| `FileResult` field | Type | Meaning |
|---|---|---|
| `path` | path | source file |
| `outputs` | path[] | files made from it |
| `status` | `Status` | worst of its functions and warnings |
| `checked` | bool | the real build ran; green needs `converted` and `true` |
| `functions` | `FunctionResult[]` | |
| `diagnostics` | `Diagnostic[]` | |

| `FunctionResult` field | Type |
|---|---|
| `symbol` | `SymbolId` |
| `source_path`, `output_path` | path |
| `status`, `checked` | `Status`, bool |
| `codes` | `Code[]` |
| `llm_model` | string or null (set when the LLM wrote it) |
| `account` | absent, or `{by: rules\|model, statements, matched, missing, cannot_tell, drift}`: how many source statements are matched in the body, the missing ones named (a long list is cut), and the source lines of those nothing sure can be said about. Accounted does not mean same behaviour. `corrected` (absent or `true`): the drift check flagged the model's first reply and this body is from a retry |
| `reach` | absent, or a `Reach`; only on `converted` and `needs_review`. `status` is of the function's own body and stays; a function with a `reach` does not count as working and is not green |

| `Reach` field | Meaning |
|---|---|
| `stops` | name[][]: the shortest path to each of the first 3 parts not converted that the calls can reach, from the function (or route handler) to that part. A path of one name: a part of the function itself is not converted |
| `more` | how many further ones |
| `unknown` | calls on the way that could not be resolved and may stop |

Read from the written Rust text (`conv-backend/src/rustgen/reach.rs`), after the build. A receiver's type is taken from the text (`self`, a parameter, a field, a `let`, a return type); where it cannot be told and a function of that name could stop, the call is `unknown`. Not followed: calls the text does not show (`Display` in a format string, `==`, `Drop`, `serde` outside a route's request). A path says a call is written, not that every request takes it.

| `Diagnostic` field | Type |
|---|---|
| `code` | `Code` or null |
| `severity` | `Severity` |
| `message` | string |
| `location` | `{path, line, column}` or null; line and column from 1 |
| `symbol` | `SymbolId` or null |

### `name-map.json` (`NameMap`)
`entries`: array of

| Field | Type | Meaning |
|---|---|---|
| `source_path` | path | |
| `symbol` | `SymbolId` or null | null for the file itself (names are the file stem) |
| `source_name`, `output_name` | string | |
| `kind` | `SymbolKind` | |
| `output_path` | path | |
| `output_module` | string[] | modules inside the output file, outermost first |
| `rule` | `Code` | |
| `reason` | string or null | required when the names differ |

### `state.json` (`State`)
| Field | Type |
|---|---|
| `tool_version`, `converter` | string |
| `options` | `{name: string, llm: bool}` |
| `sources` | `{path, hash, status, commit}[]` |
| `outputs` | `{path, hash, commit}[]`; `hash` is of the text the tool wrote, so a different hash on disk is a user edit |

`commit` is a string or null.

## What the pipeline guarantees
| Point | Rule |
|---|---|
| No function vanishes | every constructor, method, function, accessor and endpoint symbol of the index has a `FunctionResult`; a missing one is `manual` with an `error` diagnostic |
| Compiled | a written `.rs` file that no `mod` line leads to from `src/main.rs` or `src/lib.rs` is `manual`, not checked, with an `error` diagnostic |
| Template files | a draft file with the path of a scaffold file replaces it completely (`info` diagnostic). It must have every symbol the scaffold file had, else the run stops. Two files with one path (case ignored) stop the run |
| Converter panic | that source file is one red row; it gets an empty output file if it got none |
| `skipped` and `excluded` | `skipped` holds source files and folders that may hold source; images, `.env`, project files and build output are in `excluded` |
| Project-wide warnings | `W002` and `W003` are listed once in `Report.diagnostics` and colour nothing |
| Output check | `Converter::vet(files)` sees every output file after assembly, before the first write. `Err` stops the run and nothing is written. The default accepts all |
| Project settings | `Converter::settings(project)` returns, per source path, key and value facts of the project the file belongs to; keys are the names of that language's build system. The pipeline puts them into `FileIndex::settings` before `plan`, so `convert` sees them for every file. Each different text under the key `unread` (what could not be read) is one `info` diagnostic. The default is no facts |

**`backend-csharp` keys**: `Nullable` (`enable`, `disable`, `warnings`, `annotations`) and `CheckForOverflowUnderflow` (`true`, `false`), either `unknown` when a build decides it (rule book 2.9).

## Progress
`Request::progress` gives every `Event` (`conv-core/src/progress.rs`) to the caller, and the same lines go to `<out>/.converter/progress.jsonl`. `convert` shows them on stderr: one line written over in a terminal, plain lines otherwise. No time left is shown.

| Field | Type | Meaning |
|---|---|---|
| `schema` | int | 1 |
| `run` | string | the same on every line of one run |
| `at` | int | milliseconds since 1970 |
| `state` | string | `running`, then one last line with `finished`, `cancelled` or `failed` |
| `stage` | string | open list. Written today: `scan`, `parse`, `graph` (`convert_drawing`), `skeleton`, `convert`, `check`, `repair`, `report` |
| `language` | string | empty before the first file is read |
| `unit` | string or absent | `file`, `function`, `route`, `package`: what `done` and `total` count |
| `item` | string or absent | the file or function in hand |
| `done`, `total` | int or absent | of this stage |
| `counts` | name to int | a count nobody measured is absent, never 0 |
| `provider` | string or absent | `local` when a model is asked |
| `tokens` | int or absent | not measured yet |
| `items` | `{id, status}[]` or absent | `id` is a `SymbolId`; `status` is a `Status`, or `waiting` (for the model) or `working`. The last line said about an id wins |

A reader ignores fields, stages, units and statuses it does not know, and lines it cannot parse.

| `counts` name | Meaning |
|---|---|
| `functions` | all functions, `not_needed` included |
| `has_code` | rung 1: needed functions with a Rust body in the output, stubs not counted |
| `builds`, `project_builds` | rung 2: absent unless the check passed or failed; `project_builds` is 1 or 0 |
| `starts`, `route_served`, `proven_same`, `forwarded`, `wrapped` | rungs and lines no step measures yet: absent |
| `stubbed` | needed functions left as a stub |
| `routes` | routes read from the source, registered or not |
| `converted`, `needs_review`, `manual`, `not_needed`, `not_checked` | those of the report |
| `stops`, `untold` | of the converted and needs-review functions: those with `reach.stops`, and those with only `reach.unknown` |

While the run goes on the counts are running figures (`functions`, `has_code`, `not_needed`); the last line holds the final ones.

- The file holds names and numbers: no source text, prompt, secret or setting value. Names are as in the source, so a program that prints them must strip control characters.
- A run holds an operating system lock on its file, freed when the process ends in any way. A file whose last line says `running` and that nobody holds is a run that died.
- The file is new at every run. A link, a folder, a file another run holds or one that is not a progress file is left alone, and the run goes on without one. A failed write stops the file, never the run.
- Events before the output folder is open (`scan`) are written when it opens. A run that is refused before that writes nothing, so the folder keeps the last run's file.

## Project graph

`conv_backend::csharp::analyze(&Project) -> Outcome<Graph>`; the model is `conv_core::graph` and holds no C# words. Same input, same bytes.

`analyze` and `convert` write it (`conv-core/src/graph_view.rs`, in process `graph_view::analyze` and `pipeline::convert_drawing`):

| File | Content |
|---|---|
| `<out>/.converter/graph.json` | the graph below |
| `<out>/analysis/ANALYSIS.md` | size, routes with handler and tables, data stores, outside services, services, packages, setting keys, risks, everything that could not be read, and apart from it the files left out on purpose |
| `<out>/analysis/graph.html` | one offline page: at most 30 module boxes, one module, one function; tables of routes, services, unknowns and files left out on purpose |

- "Left out on purpose" is what the language reader skips by choice (`Detection::skipped`: tests, tool projects, build output). Any other skipped file (link, too large, unreadable) is under "Could not be read".
- `convert` writes them before the first function and does not wait. At its end the page is written again with the status of each function; `analyze` on the folder of an earlier run takes them from `progress.jsonl`. Function node `f:<id>` is progress item `<id>`. Only the status block of the page differs.
- They are not committed to the output's git history. A graph that cannot be made or written is a `warning` diagnostic and stops nothing; a file the user edited is left alone.
- Names come from untrusted source. In the page they are JSON data (`<`, `>`, `&`, U+2028, U+2029 escaped) that the program shows as text; the content security policy is `default-src 'none'` with the hashes of the page's own script and style. In `ANALYSIS.md` they stand only in code spans.
- No setting or secret value is written: setting keys by name only.


- `Graph { schema: 1, nodes, edges, dropped }`, nodes sorted by id, edges by from, to, kind.
- Node: `id`, `kind`, `name`, `language`, `container`, `origin` (`parsed`, `inferred`, `observed`, `ai`); optional `path`, `line`, `type {name, source}`, `route {framework, method, path, guards [{name, known}]}`, `facts`.
- Ids: `file:`, `ns:`, `t:<symbol id>`, `f:<symbol id>`, `route:GET /x`, `p:` (provider), `e:` (entity), `table:`, `pkg:`, `cfg:`, `proj:`, `u:` (unknown).
- Edge: `from`, `to`, `kind`, `certainty` (`exact`, `inferred`, `unknown`), `origin`, `reason`. An `unknown` edge ends at an `unknown` node (`facts.reason`, `facts.candidates`) or is a link that could not be tied down.
- `table` facts: `store` (`sqlserver`, `postgresql`, `sqlite`, `mysql`, `oracle`, `cosmosdb`, `mongodb`, `redis`, `memory`, `inmemory`, `unknown`; several joined by `,`), `family`, and `collection` or `key_pattern`. Read from driver calls only; connection strings are never read.
- A reader ignores kinds and fields it does not know.
- Helpers: `conversion_order()` (callee-first groups, `cycle` set), `route_traces()` (handlers, functions reached, tables read and written, unknown links).
- Names come from untrusted source: control and direction characters are removed and text is cut at 400 characters. **They are not escaped for HTML.**

## LLM reply
The reply content must match `LLM_REPLY_SCHEMA`: `{"code": string}`. `code` is the statements of the function body, without signature or outer braces. The model is asked for nothing else. A `map` field, asked for by an earlier version, is let through and not looked at. Any other field makes the reply unusable.

The tool judges the body itself (`conv-core/src/account.rs`). For each source statement it looks for what can be read on both sides: calls of the project's own methods, literals, returns, throws, writes, loops and branches. The result is **matched** (every sign found), **missing** (a sign that has no other way of being written is nowhere; named with its source line) or **cannot tell** (no sign, a sign that can be written another way, or fewer in the body than the statements that need it). Cannot tell is never counted as accounted. A log call, a cancellation check and `GC.SuppressFinalize`-like calls need no code.

Drift: case folding, null default, rounding, trimming, sorting, removing duplicates, swallowed errors, `as` and **added errors** (`Err(..)`, `ok_or`, `unwrap`, `expect`, a panic) no more often than the source constructs allow; a status the source states is named, and no other. `?` alone is not an added error. Not counted either: `Err(name)` passing an error on, `ok_or` after `checked_*`, and `unwrap` after a test of the same value (`is_some`, `is_empty`, `contains_key`, ...). Indexing and division written by the body are not seen. A missing statement or a drift is sent back once after the build passed; the new body stays only if it has fewer findings and still builds. What stays is listed in the report and the function is Needs review.

A weaker or different check of the same value is a drift as well (`account/checks.rs`; what the source tests is told by the converter). Each is read from the text, and nothing is said where it can be read two ways:

| Flagged | Not said when |
|---|---|
| a test for "null, empty or white space" written as a test for empty or null | the value is trimmed or each character is tested |
| a test for "null or empty" with no test for empty | |
| a test for empty where the source tests only for null | the source also looks at a size, a count or one element |
| `< n` written as `<= n`, `> n` as `>= n` and the like, `n` a whole number | the other side of `n` is in the source too; `n` is a name; the body uses a range |
| "any" written as "all", or the other way | the body negates, or the source also looks for an element |
| `&&` written as `\|\|`, or the other way | the source or body has anything that turns a condition round: `!`, `!=`, a truth value or pattern, `is_some`, an empty test, another comparison |
| "the only one" taken as the first match | the body counts or takes a second |

Not covered: a dropped `!`, `==` against `!=`, a bound against a name, one that refuses a second match where the source takes the first, integer against floating division (Rust does not mix the two; the rest needs types), how two texts are compared. White space is the same set of characters for Rust's `trim` and .NET's `Trim()` and `IsNullOrWhiteSpace` (U+0009 to U+000D, U+0085 and the space, line and paragraph separators) [doc].

## Check results
`CommandOutput` = `{name, exit_code (null if killed), stdout, stderr, timed_out}`. A converter turns it into `Diagnostic`s whose `location.path` is relative to `<out>`.

A function is `checked` only if its part is in a written output file and the check passed. Without such a part it is `manual` with an `error` diagnostic. A compiler warning makes its function `needs_review`, unless the lint only concerns unused code or naming. A function stubbed after a failed check gets `<prefix>-X001`, with the prefix of the converter's own codes. Two output files with one path (case ignored), or one symbol in two parts, stop the run before anything is written.

`bin` and `obj` are build output only beside a `.csproj`, `.fsproj` or `.vbproj`. A skipped folder's reason says how many `.cs` files it holds.

## Outbound calls
A local LLM server on a loopback address only, with no proxy and no redirects. Overrides: `CONV_LLM_URL`, `CONV_LLM_MODEL` (PLAN 3.5).

| Call | When | Sends | Timeout |
|---|---|---|---|
| `GET /v1/models` | no model named; once per server per run | nothing | 10 s |
| `POST /api/show` | before the first chat with a model, once per server per run | `{"model": name}` | 10 s |
| `GET /api/version`, `GET /` | only if `/api/show` did not show a local model | nothing | 10 s |
| `POST /v1/chat/completions` | per function, and per retry | the function's source | 300 s |

### Remote models
- Names `x:cloud` and `x:...-cloud` are refused without a call.
- A server is Ollama if `/api/version` answers 200 with a `version` string, or `/` answers `Ollama is running`.
- Ollama can hold a remote model under any name (`ollama cp`). `/api/show` sets `remote_host` and `remote_model` for one (`ShowResponse` in Ollama's `api/types.go`; the web API page does not list them). Either field set: refused.
- Ollama must answer 200 with a non-empty `details.format` and neither field, or the model is refused.
- **Not guaranteed for any other server:** it has no such question to answer. The app talks to it on loopback, but cannot know whether it forwards the source elsewhere. A proxy in front of Ollama that hides both `/api/version` and `/` counts as another server.
- The answer is kept for the run. A model replaced during a run is not asked about again.

### Dead servers
A server that times out, refuses the connection or is refused (remote or cloud model) is not asked again in that run; the next one is used. An HTTP error status is asked again. With no server left, calls fail at once and functions stay stubs. One function that takes a healthy model over 300 s drops that server too.

### Cancel
`Llm::complete` takes the cancel flag and returns `LlmError::Cancelled` within about a second. The abandoned reply is not cached.

**The model may stay busy:** the client cannot close a request it has sent. It runs on until the reply or its timeout, and the next call in the same process waits for it, so two never run side by side. If the process exits, the connection closes; whether the server then stops generating is up to the server. Calls from two processes are not coordinated.

The C# converter adds the setting `behaviours` (why no request may be sent: a pipeline behaviour that is not a plain validation behaviour, or its registration) to the facts of every source file; while it is set no request is sent to a handler (CONVERSION_RULES 2.15a).

## Row 2890 third part and row 2898

- `RouteAccess.around` has a new step kind `request body` (converted, or not converted with the
  reason).
- `Converter::literals` reads every branch of `#if`; `false` when a branch cannot be parsed or the
  directives do not pair up.
- A skipped source file of a test project the gate did not read has the reason
  `not read for safety: test project <path>`.
- `Counts::sentence` and `REPORT.md` say "converted", "written, please check", "left for you". The
  JSON keys (`converted`, `needs_review`, `manual`) did not change.
- Row 2991: the terminal, `REPORT.md` and the window give the same four plain lines
  (`shares::plain`): addresses that answer; API code converted, written and left; not part of an API,
  taken over and the total of all three; what to do next. `REPORT.md` lists under "What each address
  waits for" every known blocker. The old total (`Counts::sentence`) stays.


Row 2890: a generated app whose C# program allows any origin, header and method passes every
request through `conv_runtime::cors_any` (CONVERSION_RULES 2.13g).

Row 2890: where the registered filter of CONVERSION_RULES 2.13h answers a refused input, a
generated route without `[ApiController]` answers 422 `application/json`
`{"errors":{"name":["message"],"bound":[]}}` before the action; 415 with no body for a content type
that is not read; 501 for a form content type on an action with no body parameter.

## The database module of a generated project (row 2901)

- Files: `src/conv_db.rs`, `mod conv_db;` and the driver crates in `Cargo.toml`; only for a project with a certain database.
- `connection_string(name, fallback)`: `ConnectionStrings__<name>`, then `appsettings.<environment>.json`, then `appsettings.json`, then the fallback.
- `Db::open(address)` takes a .NET connection string. An unknown part is an error with its name, never its value.
- `session()`, `begin(serializable)`, `commit`, `rollback`, `fetch`, `execute`, `param(n, kind)`; errors are `Unique`, `Settings`, `Other`.
- `address(keys, fallback)`: the first of the source's configuration keys that has a value (environment with `__`, then the settings files), else the fallback. `connection_string` is `address` with one `ConnectionStrings:` key.
- `Context<C>::new(keys, fallback)` and `fetch(sql, values)`: the `DbContext` of one request (row 2905). Setting `data_model` carries tables and the address to the rules.

Row 2909: a generated route with a body answers 400 for a value `System.Text.Json` would not
read (the table in CONVERSION_RULES 2.13f), and takes a number written as text where the type is a
number. A query `int` or `long` also takes `0x1F`, `#1F` and `&h1F`.

- Writes (row 2920): `Context<C>` also has `execute(sql, values)`, `begin(serializable)`, `commit()`, `rollback()`, `begin_save() -> bool` (true: began here, so commit here). A context dropped with a transaction open never commits.

## Row 2921: database, login and read-through set-up

On (`KARAN_REVIEWED_ROW_2921`, rule book 2.13, "Row 2921"); login itself has its own switch (below). A written server whose source has JWT login that is **not converted** answers **501 to every request with an `Authorization` header**, stops at start when an `Authentication__` variable is set, and stops at start when the configured database provider is not the one it was built for. `around` of a route may hold `walk of the code` with why the address did not open.

## Row 2914: login

With a login converted, `report.json` `sharing.settings[]` (`{name, what, missing}`, absent otherwise) names each setting the written app reads, never a value; `REPORT.md` lists them under "Before you share this app" with how to run the app, and the command line names them.

On (`KARAN_REVIEWED_LOGIN`, rule book 2.17); routes that write open only for a SQLite or PostgreSQL project (rule book, "Saving"). A written server whose login is converted takes the signing key from the setting the source names, stops at start when it is missing or fails the source's own check, answers 401 and 403 as JwtBearer does (also 401 when the source's `OnTokenValidated` refuses the user, and 500 when its query fails), and has no 501 for `Authorization`. The `why` of such a route is `the token is checked before the action, as `[Authorize]` asks`.
