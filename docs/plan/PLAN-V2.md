# CodeConverter plan V2: give a folder, press Start

Date: 2026-12-23. Status: the single live plan. Phase 1 approved and started; later phases wait for the gate before them.
Where V2 and [PLAN.md](PLAN.md) differ, V2 wins. Gap tick-off: [GAPS.md](GAPS.md). Picks, reasons and spikes: [DECISIONS.md](DECISIONS.md). Flow: [flow-v2.html](flow-v2.html); sample graph draft: [graph-sample.html](graph-sample.html).
Research: [backend](../research/round3-backend.md), [Angular](../research/round3-angular.md). A pick marked "spike" is not depended on until its spike passes.

**Scope:** backends in **C#** (first) and **Python** (second) to Rust, plus **Angular to React**. The app itself is Rust. Java, Node, Go and PHP are **parked**.

## 1. Answer first

- **Promise:** give a folder and press Start; if your old app builds and runs on this computer, you get a running app where Rust answers every route it has proven the same and your old app answers the rest, each route labelled. 100% converted is the goal we measure, **not** a promise.
- Nobody has shown "100% converted and behaving the same, unattended" for a whole project (search result, not proof that none exists). Tests pass far more often than behaviour matches: on SWE Refactor Bench 28 of 520 migration runs were accepted, and 60 of 88 that passed all fixed checks were then broken.
- The 86% manual measured today is mostly our own design: the converter stubs anything that needs a thing it does not generate, and never asks a model.
- Measured small local model: 20 functions asked, 4 compiled, 2 behaved the same ([baseline](../research/baseline-qwen3-8b.md)).

**Decided (D0, 2026-12-23):** "we do not migrate database" means database, schema and data stay. The code that reads and writes it **is** converted. The new app never runs migrations and never changes the schema.

## 2. Measured today

Converter at `224d54b` and `0f484aa`, sample `aspnetcore-realworld-example-app` at `0b35992`, no model: 129 functions, **111 manual** (86%), output compiles, all 19 routes answer 501.

**Phase 1 gate, 2026-12-23 (`c96699e`, no model): not passed** ([report](../results/phase1.md)). Sample: 93 manual of 129 (17 more are not needed). `CleanArchitecture`: 159 manual of 168, no business logic converted, 0 of 10 own routes read right, calls 62% precision and 41% recall (sample: 100% and 93%). No 10K+ project tested.

### 2.1 The 111 by root cause (each function counted once)

| # | Root cause | Count | Becomes converted by | Stays manual |
|---|---|---|---|---|
| A | Schema code: EF migrations (14), database initialiser (1), design-time factories (2) | 17 | **Not converted by decision**: new status "Not needed", listed, not counted as manual | nothing |
| B | Request handlers: database queries and injected services (17 use the context, 1 only a service) | 18 | Model writes the body; rules generate entities, state and signatures first | queries the data layer cannot express, shown per statement |
| C | Controller actions: one-line dispatch, closed because wiring and guards are unknown | 19 | **Rules**: dispatch resolved from the graph (`IRequestHandler<Q,R>`) | guards the rules do not know (route stays closed) |
| D | FluentValidation validator constructors | 16 | **Rules** for the common chain; model for custom predicates | custom validators calling unconverted code |
| E | Pipeline behaviours (2), error middleware (2), validation filter (2), route conventions (2) | 8 | **Rules/templates**: transaction layer, error mapping, validation layer, prefix applied to routes | unknown middleware (all routes stay closed) |
| F | The `DbContext` itself: model setup, transactions, save | 5 | **Rules**: entity and relation model read from `OnModelCreating`; transaction and save templates | custom save logic goes to the model |
| G | Auth and identity: token, password hashing, current user, issuer options | 7 | Rules for JWT and known hash formats, model for the rest; golden vectors | unknown crypto: prepared stub with instructions |
| H | Host wiring and configuration (`ServicesExtensions`) | 4 | **Rules**: DI graph, settings struct, JWT setup, logging | unknown registrations (reported) |
| I | Data helpers (`ReadProfile`, `GetAllData`) | 2 | Model, as B | as B |
| J | Pure code that only lacked a model | 8 | Model (rules where simple) | rejected replies |
| K | No rule for the construct: generated regex (3), Mapperly mapper (2), exception constructor (1), list mutation (1) | 7 | **Rules** (regex, mapper), model (other two) | none expected |
| | **Total** | **111** | | |

**What the list shows**

- **A name lookup bug.** `rules/types.rs` `find`/`only` ignore namespaces, so `Create.Command` in three features is "not sure" and the whole signature is lost. Probe: one `Get.Query` converts, two in two namespaces give `BE-X008`. 59 stubs with parameters were written as `fn X() -> AppResult<()>` (measured; several causes, this one is the main one for handlers). A stub without its signature cannot be called or given to a model.
- **Stubbed only because a callee is a stub: 0.** The converter never does that. But the 19 actions are blocked only by wiring, and `GenerateSlug` needs 3 stubbed regex helpers, so it would fail at run time even when converted. New flag: **depends on a stub**, counted separately.
- Codes show only the first blocker; a handler also needs DI, data and validation. That is why the work is ordered as skeleton first, bodies second.
- The route prefix from `ApiRoutePrefixConvention` (`/api`) is missing in the generated router.

## 3. The path-only flow and the promise

### 3.1 What you do
1. **Choose the folder.** The output folder is proposed beside it (`<name>-rs`).
2. **Press Start.** The tool first only reads files (preflight); no project code runs.
3. **Answer one screen, "Before we start".** It shows only the lines that apply to your project, each with a default and what you lose by skipping it.
4. **Watch.** Stage, current item, the five counts of 3.3 and the graph. No question and no pause from here to the end.
5. **Press Run.** You get the running app, a Rust-only build and the report.

**The tool finds or makes by itself:** language, framework and versions; which projects and entry point; routes, database engine and tables; settings files and the names of the keys they need; packages and private package stores; the project's tests; installed tools and local AI; free disk; test passwords and keys for the check run; an empty test database (or a file copy of SQLite); ports, test users and check requests; build and run of the old app; the new project, its settings file, start script and Dockerfile.

**It may ask, once, before the run:**

| Plain question | Default | If skipped |
|---|---|---|
| This folder holds more than one app. Which one? | all are listed; one is preselected | (must pick) |
| May we build and run your **old** app in a locked box on this computer? | No until you say yes | no running app from day one, nothing "proven" |
| Where is a **test copy** of your database or databases? (never the live one) | an empty test database or store per engine, where the tool can start one | proof only on made-up data; for SQL Server with no test server, nothing on it is proven |
| Test keys for the outside services your app calls (mail, payment, queue) | none | those parts are not checked and stay on the old app |
| Which AI: this computer only, or your own key with a spending limit? Your code is sent to that provider | this computer only | fewer functions converted |
| May we download these missing tools and packages? (one list with sizes) | No | the steps that need them are skipped and named |
| Your private package store is not set up on this computer. Set it up now | none | old app cannot be built |

Where the code supports two databases, the source's own default is used and said. **Nothing is asked after that screen.** A failure mid-run is recorded, that part stays on the old app, and the run goes on. A rate limit pauses and resumes by itself. At the spending limit hosted calls stop and the run finishes with what it has.

### 3.2 Steps inside the run
preflight, build and run the old app, scan, parse, graph, analyse (AI), skeleton (rules), bodies (rules then model, graph order), check and repair, **replay against the old app**, report. The graph is shown while the run goes on; "review before converting" is an option, off by default.

The change from V1: V2 first **creates what bodies need** (types, entity model, state, services, errors, auth, settings, package mapping), so almost every body has a target. A function is manual only if (1) no equivalent exists, (2) the model failed after repair, (3) a check shows different behaviour, or (4) converting it would open a route.

### 3.3 The ladder (how results are shown)

| Rung | Counted as | True when |
|---|---|---|
| 1 Has code | functions | a Rust body exists, by rule or model; a stub does not count |
| 2 Builds | functions, plus project yes/no | that body is in the output and compiles |
| 3 Starts | yes/no | the Rust app starts and answers its health check |
| 4 Route served by Rust | routes | Rust itself answers: not forwarded, not 501 |
| 5 Proven same | routes | old and new gave the same response and database changes for every request tried, anonymous and wrong-role calls included; the number of requests is shown |

- Shown as "x of y" per rung. **Never one percentage.** Each route has one label: **Rust, proven**; **Rust, not proven** (Rust-only build); **Old app**; **Closed (501)**.
- **Forwarded, wrapped, stubbed and "Not needed" are counted on their own lines and never as converted.**
- Builds and starts are enforced by design (a body that fails becomes a stub); the tool never reports success otherwise. "Proven" always means "on the inputs tried".
- **Not promised:** behaviour on untried inputs; parts with no Rust counterpart (protected ASP.NET cookies, SignalR, pandas and machine-learning libraries, Django admin); a project whose old app does not build or run; calls to outside services without test keys.
- **Closest route to 100%:** rules first, then local model, then a hosted frontier model for failures; differences from replay fed back into repair; repeated mistakes turned into rules; the old app serving the rest so each rerun can move more routes to Rust.

### 3.4 Running app: the Rust front and the old app
The output is run two ways: **running app** (Rust in front, old app behind it for what is not proven) and **Rust only** (no .NET or Python needed; closed routes answer 501). Rules for the front:

- Only if the old app builds and runs. Without it there is no forwarding and no proof.
- **The closed-route gate does not change.** It still decides which Rust routes may open. In the running app Rust answers a route only if the gate opens it **and** it is proven; anything else, including every "closed" or unmatched request, goes to the old app, which applies its own login checks. So forwarding opens nothing the old app does not open.
- Forwarding is refused for the whole app, with the reason, if the source decides access by client address, host name, forwarded headers, client certificate or Windows login: behind a front these values change.
- Fixed loopback target; listens on `127.0.0.1` by default; client-sent forwarding headers are removed.
- Routes that share in-memory state switch together; background jobs stay in the old app; cookie-login routes stay forwarded.
- **Route blockers.** A route is not opened in Rust and never labelled proven while something on its path is unhandled: a pipeline behaviour or filter (access checks above all), a save interceptor, `SaveChanges` override or published event behind a write, a custom attribute on the request type, or an entry style not read. The report names the blocker; the route stays on the old app. Replay alone does not lift it.
- **A security review must cover** the front and the locked box before first use (O2, O4), and re-check the later gate fixes, which no security review has seen.
- **What any user may do** (comment, favorite, follow): where the old app lets a second user write too, proven only if a request without or with a changed login is refused and changes nothing, rows match request by request, and every user column the second user's request writes names the second user. It shows new = old, not that the rule is wise.
- **Guarded addresses** are also asked with an expired token, a wrong issuer, a wrong audience and another key; the old app must refuse each, the new app must do the same. A token that cannot be remade with the test key: not proven. A write that names a row in path, query or body needs the second-user check.
- Every GET is compared with and without relations (follow, favorite) made first.
- The front serves loopback only: no proxy, tunnel or container port in front yet. Every request looks local to the old app, so local-only parts (Hangfire, IP rules) refuse forwarding. Outside use stays closed until a new review.
- `CONV_FRONT_OLD` entries match by address shape; one that matches nothing stops the start. The proven list counts only for the program built from the compared `src`, `Cargo.toml` and `Cargo.lock`, with the report of its own project.
- Identity and method-override headers are removed at the front; a source that reads them refuses forwarding, as removing them would change what it does.
- Running the old app runs its code (restore and build scripts too). Only in the locked box, on copies, with consent. If the box cannot start, the old app is not run.

## 4. Analysis and graph

**One graph model for C#, Python and Angular** (`conv-core/src/graph.rs`), written to `<out>/.converter/graph.json`.

| Nodes | Edges |
|---|---|
| file, module, type, function, statement count | contains, imports |
| route, HTTP call (front end) | handles, calls route |
| provider (service, or a dependency function), implementation, lifetime if any | injected into, implemented by |
| entity, table, query site, transaction | reads, writes |
| package, config key, job, outbound host | uses |
| unknown (unresolved name) | dashed, with reason |

- Every node and edge has `origin`: `parsed`, `inferred` (rule by convention), `observed` (seen while running) or `ai`. **AI never adds, removes or changes a parsed fact.** AI may add a purpose text, a grouping, and a suggestion for an unknown link; all shown as AI and dashed until confirmed.
- **Fit for Python, built into S2 (no C# words in the shared file):** every node has a `language` and a free `container` (namespace, module or folder); a route has a framework name, method, path, handler and guards marked known or unknown; a type is optional and says where it came from (declared, framework, database, observed, guessed, unknown); edges say certain or guessed; `graph.json` has a `schema` number and unknown kinds are ignored by readers.
- **Call resolution without a C# compiler.** Exact: declarations, inheritance, attributes, constructor parameter types, DI registrations by type arguments. Good: calls through injected fields (type, interface, implementation), static and own-class calls, MediatR-style `Send(new X.Query)` by the handler interface. Weak: overloads with the same parameter count, extension methods with one name, `var` chains through library calls, reflection, factories. Weak cases become unknown edges, never guesses.
- **Accuracy is not claimed, it is measured** (step S2): hand-label the sample's in-project calls, report found, missed and wrong. Target: 0 wrong, 90% or more found. No compiler-based helper is needed to start; it is optional (DECISIONS 4).

- **Documents and key-value data use the same shared model:** a `table` node also stands for a collection or key pattern, with the facts `store` (engine) and `family` (sql, document, key_value). A key or collection name built at run time is `unknown`. No schema change to `graph.json`.

### 4.1 The draft diagram the user sees
- Place: `<out>/analysis/graph.html` (one offline file) and `ANALYSIS.md`; later the same data in the window.
- Levels: (1) modules with function counts, status colour, dependencies, at most about 30 boxes (deeper folders are grouped); (2) one module: types and routes; (3) one function: callers, callees, tables, statements. Routes and services also as searchable tables, because a picture of 500 nodes cannot be read.
- No confirm step: the run does not wait. With "review before converting" on: exclude a module, mark "not needed", pick the implementation where two exist.

### 4.2 Data stores (D2)
**SQL Server and PostgreSQL are both first-class:** spike, data layer, proof and gates run on both, for C# and then Python. SQLite stays because the sample uses it. **MySQL is behind:** not in the first release. NoSQL is used in some projects; no engine is named, so the order below is my judgement (D15).

Preflight and graph detect every store from packages, configuration keys, connection-string schemes and driver calls; one app may use several.

| Engine | When | Rust driver (crates.io, 2026-12-23) | Test store on this Mac |
|---|---|---|---|
| SQL Server | first | `tiberius` 0.13.0 MIT/Apache-2.0 | D7 |
| PostgreSQL | first | `sqlx` 0.9.1 MIT OR Apache-2.0 | `postgres:16.16` image present |
| MongoDB | first NoSQL | `mongodb` 3.11.0 Apache-2.0 (official) | `mongo:7` image present; server is SSPL, test use |
| Redis, Valkey | first NoSQL | `redis` 1.8.5 BSD-3 | `redis:7.4.12` image present (RSALv2 or SSPL); Valkey is BSD-3 |
| DynamoDB, Cosmos DB | when a project needs it | `aws-sdk-dynamodb` 1.144.0 Apache-2.0; `azure_data_cosmos` 1.1.2 MIT | local emulators not chosen |
| OpenSearch, Cassandra or Scylla, Neo4j, Couchbase | when needed | `opensearch` 2.4.0, `scylla` 1.10.0, `neo4rs` 0.8.1, `couchbase` 1.1.2 | not chosen |
| Elasticsearch | waits | client is alpha only (`9.1.0-alpha.1`) | not chosen |

- **Driver calls:** rules map C# `MongoDB.Driver` filters, updates and simple aggregations, and Python `pymongo`, Beanie, Motor and MongoEngine calls, to `mongodb` with BSON documents; `StackExchange.Redis`, the .NET distributed cache and `redis-py` to `redis` commands. LINQ over MongoDB or a pipeline with no rule goes to the model and is "proven" only by the replay.
- **Data already stored must read the same** (checks to write, UNVERIFIED until the spike): GUID byte form (old C# form or standard), decimals as text or `Decimal128`, UTC times, enums as numbers, type discriminator field, missing against null, extra fields; Redis value and hash layout. Python `pickle` values cannot be read from Rust: those routes stay on the old app.
- **Unsupported engine:** named at preflight and in the report; every route that touches it stays on the old app (501 in the Rust-only build). Never mapped to another engine, never guessed.
- **Safe copy:** the check run never uses the app's configured address; the locked box blocks it. MongoDB: an empty test server (single-node replica set if the app uses transactions), filled by the run, or a dump the user takes from a non-live copy. Redis: always empty. Cloud-only engines: a local emulator or nothing, never the cloud account. Only field names and types go into prompts, never values.

## 5. Conversion driven by the graph

1. Order: strongly connected groups, then topological order. Types and entities, settings, services, handlers, routes. In a cycle all signatures are written first by rules, so bodies can be converted one at a time. Rules take the common work first (field getters, known query and collection operators, string comparison, decimal rounding, token setup); the model gets what is left (DECISIONS 3.2).
2. Context per function: its source; fields of every touched type with Rust names; constructor signatures; static fields; properties that became methods; exact call names; crates, traits and error variants that exist; one usage of each dependency. Not whole neighbour files, not whole-project prompts (DECISIONS 3).
3. Repair loop (B4): compiler errors and replay differences go back with the function and go on **while their number falls**: stop after 2 rounds without a fall, 8 rounds, or the function's token budget. Then one try with a stronger model if one was allowed, then stub. The model may ask for more declarations; the tool supplies them from the graph, masked (no file access). It may never change a test, stub or wrap to get through. Long functions: split at statement boundaries into numbered blocks; if still over the model's context, stub with the reason.
4. **Every statement accounted for, judged by the tool (S5b).** The model is asked for code only: `qwen3:8b` invented the statement map it was asked for. For each source statement the tool looks in the body, read as text, for its signs: calls of project functions, literals, returns, throws, writes, loops, branches. Result: **matched**, **missing** or **cannot tell**. A function is **accounted** only if every statement is matched; "cannot tell" never counts. Log calls and cancellation checks need no code and count as matched. For a rule-written body, matched means the rule wrote output for the statement. **Accounted does not mean same behaviour**; section 9 does that. The **drift check** flags behaviour the source does not have: case folding, null defaults, rounding, trimming, sorting, removed duplicates, swallowed or added errors, casts, other status codes (DECISIONS 3.1, 19).
5. Statuses: Converted, Needs review, Manual, **Not needed**; flags: not checked, depends on a stub, proven by test.
6. The reply filter and "a route is never more open than the original" stay as they are. A route opens only when its guard is converted and its test passes.

## 6. BE-X codes: what changes
Rules replace stubs for data layer (X002), wiring (X003), known middleware (X004), settings (X005), type lookup (X008) and validation (X011); package mapping and the model cover X007 and custom converters (X012). **X010 (unknown guard) still closes the route**; in the running app a closed route is served by the old app. Every other code keeps a named reason. Per-code detail: GAPS section 9.

### 6.1 Causes found by the Phase 1 gate
From `CleanArchitecture`; none is measured as solved. "Old app" means the route stays forwarded (501 in the Rust-only build).

| Cause | Step | Rule, or old app |
|---|---|---|
| Minimal API endpoint groups | read: S7; convert: **B3m** (moved from R3) | route, verb, prefix, group checks by rule |
| Own `MapGet(handler)` helpers, groups found by reflection | S7, B3m | a helper that only forwards to one `Map...` call is read through; a scan for implementations of one group type is listed from the graph; any other shape: old app, listed as unread |
| `MapIdentityApi`, ASP.NET Identity bearer and cookie sign-in | B3m lists them | **old app**, the sign-in routes and every route they protect: Rust cannot read those tokens (not verified; not planned) |
| `[Authorize]` read by a MediatR behaviour | **B1g** | the known shape becomes a guard on each route, proven by V1; any other behaviour that can refuse: old app. Until then the route is blocked |
| EF save interceptors, events published on save | **B2i** | audit columns and event dispatch by rule, same transaction and order; any other interceptor: old app for every route that writes through it |
| AutoMapper `Map`, `ProjectTo` | **B2m** | convention and simple member maps by rule, custom resolvers by model; unreadable profile: old app |
| Value objects, owned types | B2 | equality and column flattening by rule; other shapes: stub, old app |
| `virtual`, `override` | B1 | field and method copy, traits; runtime type not knowable: old app |
| Aspire defaults, OpenAPI transformers, Key Vault | B1, U3 | health route and logging by template; telemetry is **not carried over** and is listed; API document made from the route graph; vault reading is not converted: the same keys are read from the environment |
| Template `#if` choices | S7 (template folder), O1, B1g | the project's default choice is converted and named, other branches listed; a branch that cannot be decided keeps routes closed |

## 7. Progress
- Stages: preflight, old-app build and run, scan, parse, graph, analyse, skeleton, convert, check, repair, replay, forward, report.
- One typed event stream (`progress.rs`) replaces the text callback. **Shared fields (S4):** `schema`, run id, stage (an open list, so a new stage breaks no reader), language, unit (file, function, route, package), done and total, the ladder counts as a named map (rungs not yet measured are absent, not zero) with forwarded, wrapped and stubbed beside them, provider, tokens. Saved to `<out>/.converter/progress.jsonl`.
- Command line first: a live line and `codeconverter status <out>`. The window shows the same events.
- Remaining time only after 10 model-written functions in this run, from their median, labelled "estimate from this run".

## 8. Model providers
One interface (the existing `Llm` trait); the reply filter and all checks are the same for every choice. Detail: DECISIONS 2.

| Tier | Used for | Honest result |
|---|---|---|
| 1 Rules | everything with a known pattern | same every time, no AI |
| 2 Local model | what rules cannot write | code stays on the Mac; weak (4 of 20 compiled). Local only does not get near complete, and the screen says so |
| 3 Hosted frontier model (your key, or Copilot) | only what tier 2 failed, or everything if there is no local model | highest reachable share; costs money or quota |
| Fallbacks | task pack (you run your own assistant), or no AI | one manual step, or rules only |

- Chosen once on the "Before we start" screen: where code goes, how many functions, estimated tokens, the provider's data retention line, the spending limit. Planning figure $10 to $100 per 1,000 source lines (inference from two published ports, not measured by us).
- Consent is stored per source project outside the output folder. No consent, no network call. Hosted routes are a separate code path from the local one and need a security review before real use.
- Config files are never sent; secret-looking literals are masked and restored by rules. Keys in the macOS Keychain only.
- Is a local model enough on this Mac (32 GB class)? Measured `qwen3:8b`: no. S1b re-measures the same 20; M4 runs 30 functions on `qwen3:8b`, Splash `Qwen4-35B` and `Qwen3.8-27B` (D10).

## 9. Proof of same behaviour
1. The replayer is built **before** bulk model bodies (Phase 2), so its differences feed the repair loop.
2. Requests come from, without asking you: public spec files (RealWorld, Hurl), the old app's OpenAPI document, requests made from the route graph and types, and the project's own tests. Test users are made through the app's own register route or tokens signed with the check-run key.
3. Compare status, headers that matter, JSON shape and values, and database rows, documents and keys changed, each side on its own copy. When times and ids are evened out, set or empty and the acting user are still compared (audit columns).
4. Value tests: pure functions run in the old language and in Rust on edge inputs; password hashes, tokens, decimals, dates.
5. Some acceptance tests are held out from the repair loop, and one last check looks for cheating (stub with a fake answer, changed test, leftover wrapper). Fixed rules for silent differences: DECISIONS 5.

## 10. Languages

| Order | Source | Status |
|---|---|---|
| 1 | C# ASP.NET | building (Phases 1 to 6) |
| 2 | Python: FastAPI, then Flask, then Django | Phase 7, right after C#; P1 may run beside Phase 6 |
| Own track | Angular to React | after Phase 1 |
| Parked | Java, TypeScript/Node, Go, PHP | not planned, not designed against; the tool detects them and says "not supported" |

**Reused by Python:** graph, progress, statuses and ladder, statement accounting, reply filter, repair loop, providers, locked box, front, replayer, Rust writer, window. **New:** parser, framework readers, type recovery, Python environment setup, PyPI mapping.

## 11. Targets (per project; none is a promise)

| Project | Role | Today, manual (does not compile) | Phase 3 | Phase 4 |
|---|---|---|---|---|
| RealWorld sample (112 in scope) | building | 93 (83%), no model; 90 (80%) with `qwen3:8b` | 45% or less, **to be tested** | 30% or less, **to be tested** |
| `CleanArchitecture` (168) | building | 159 (95%), no model; 0 routes | **no target until measured** | no target |
| Large building project, held-out project (D12) | 10K+ | not measured, not downloaded | no target | no target |
| Python, Angular | | not measured | no target before their baselines (P6, A0) | |

- The sample numbers come from counting causes in one project the tool is built against. Phase 1 moved it from 94 to 93. They say nothing about another project.
- **Gates report counts; they do not pass on a percentage.** A gate fails on: a route opened or labelled proven that should not be, a blocker ignored, totals that disagree, a silent gap, or a check claimed that did not run.
- Routes: with the old app running, forwarding should answer them all (design, not measured). Served by Rust starts at 0. On a project that signs in with ASP.NET Identity, expect its protected routes to stay on the old app. No number for "proven" before V3 measures it.

### 11.1 Building projects and held-out project
| Kind | Projects | Rule |
|---|---|---|
| Building | sample, `CleanArchitecture`, our fixtures, one large public project | free to read and tune on. A result here shows progress, not quality |
| Held out | one large public project never used to write a rule; later the owner's own projects (D5) | builders do not open its source or per-function output. QA runs the built tool on it at phase gates and reports only counts per code, the ladder, crashes and wrong-open routes. A fix is made only from a fixture written for the general case. Once its details are used to tune, it becomes a building project and another is held out |

Same rule for Python and Angular. Until D12 is approved, every gate says "no 10K+ project, no held-out project". `CleanArchitecture` was held out in name only at the first gate; it is a building project from S7 on.

## 12. Build steps

Each step ends with `scripts/check.sh` exit 0, committed on `main`. Steps in one lane set touch different files. Shared types (`graph.rs`, `progress.rs`, status changes in `model.rs`) are written by one step, alone. Phases run in number order, except where a step says it may run beside another.

### Phase 1: see it (no downloads). the user sees: the graph of a project, live progress, the first drop
| Step | Build | Files | Done when | With |
|---|---|---|---|---|
| S1 | Truthful base: namespace and `using` aware lookup; "Not needed" status for schema code; signature always written; output folder with foreign build files refused; every review finding in GAPS rows K* re-run as a test | `model.rs`, `rules/{types,items}.rs`, `report.rs`, `fsio.rs` | two same-named classes convert; sample shows 17 not needed and no `fn X()` for a source function with parameters; K tests pass | first |
| S1b | Model context as in section 5; prompt saved; refusal messages say what to change; rules for field getters, `ContainsKey`, string comparison kind; re-run the same 20 functions with `qwen3:8b` | `rules/{body,types}.rs`, `llm/` | each listed context item is in a saved prompt; the two wrong bodies are now right without the model; new counts in `docs/research/` next to the baseline | after S1 |
| S2 | Graph model and C# analysis (DI, handlers, routes, entities, packages, config keys, unknowns) | `conv-core/src/graph.rs`, `conv-backend/src/csharp/analyze.rs` | sample graph has all 19 routes to handler to tables; hand-labelled call accuracy written to `docs/analysis-accuracy.md`; section 4 shared fields present and a hand-made Python-shaped graph (function dependency, guessed type) round-trips | S4 |
| S3 | Graph output `graph.html`, `ANALYSIS.md`, command `analyze` | `conv-core/src/graph_view.rs`, `conv-app` | opens offline; a generated 500-file project shows 30 boxes or fewer at the top | after S2 |
| S4 | Progress events with the section 7 shared fields, live line, `status`, graph colouring | `conv-core/src/{progress,pipeline}.rs`, `conv-app` | a test reads `progress.jsonl`: every stage that ran once, totals equal the report; a line with an unknown stage and extra field is read without error | S2 |
| S5, S5b | Statement numbers, coverage and drift check judged by the tool; model asked for code only (`account.rs` holds no C# names; the construct table stays in `csharp/`) | `csharp/`, `conv-core/src/account.rs`, reply schema | a body that leaves out a statement with a firm sign names it; the two baseline wrong bodies are flagged; the same 20 functions re-run and written | done in code; re-run to report |
| S6 | Phase gate: sample plus `CleanArchitecture` | `docs/results/phase1.md` | first run: not passed; run again after S7 | last |
| S7 | Fix gate defects D1 to D8, route reading for minimal APIs, groups and helpers included | per defect | each defect has a fixture that failed before and passes | before the S6 re-run |

**Phase 1 passes when:**
1. S7: D1 to D8 fixed, each with a fixture.
2. S5b: the 20 functions re-run, matched, missing, cannot tell and drift written.
3. `CleanArchitecture`: its 10 own routes listed with right verb, path, handler and check (or "unread"); framework routes listed, none silently missing; no public route shown as protected.
4. Calls: no wrong link among those marked known, on both projects; share found written. Under 90% found, the optional C# compiler helper moves into Phase 3 (DECISIONS 4).
5. Totals agree across live line, `status`, report and graph; stubs and bodiless declarations are not "has code".
6. S6 re-run by QA; the missing 10K+ and held-out projects are named. Converting business logic is **not** a Phase 1 condition.

### Phase 2: ready to run, and your model (two lane sets). the user sees: the old app started by the tool, a provider test, cost before start
| Step | Build | Done when |
|---|---|---|
| O1 | Preflight (read only) and the "Before we start" list, command line first; default build choices of a template project named | the sample lists exactly its needs; a fixture with a private package store and an outside service asks those two; no project code runs |
| O2 | Locked box (macOS sandbox): restore may reach package stores only; build and run reach loopback only; home secrets unreadable; environment cleared. Also used for our own build check | planted build script and canary file: nothing read, written or sent; **security review confirms** |
| O3 | Build and run the old app on a work copy with test keys and test database | sample starts and answers; a broken one gives a plain reason and the run goes on without proof |
| V3 | Behaviour proof runner: request sources of section 9, replayer, row comparison, value tests | 5 planted differences all found; old app against itself shows none |
| M1 | Provider interface, local and no-AI, detection | local run unchanged; no-AI lists what stays manual before starting |
| M2 | Own key: separate hosted client, HTTPS, Keychain, consent, masking, caps, pause and resume, parallel | no call without consent; planted secret never in a request log; a fake 429 pauses and resumes; the security review of the hosted route passed |
| M3 | Spike, then the Copilot SDK route with the user's own tool (not bundled) | canary file not read, canary command not run; publisher terms read and recorded |
| M4 | Quality benchmark of 30 functions (the baseline 20 included) | table per provider in `docs/results/providers.md`: compiles, accounted, same behaviour, rounds used |
| M5 | Task pack: export tasks, import replies | an imported reply passes the same filter and checks as a model reply |

### Phase 3: routes answer. the user sees: a running app from day one, then routes moving to Rust
| Step | Build | Done when |
|---|---|---|
| B0 | Package mapping table with licence and "no equivalent" | every package of the sample is mapped or listed |
| B1 | Skeleton: state, DI wiring, dispatch, settings, errors | sample compiles with real signatures, no placeholder constructors |
| B1g | Guards, side effects and blockers: pipeline behaviours, filters, attributes on request types, save hooks, events, `#if` choice; per route list; gate extended. **security review confirms** | a route behind an `[Authorize]` behaviour stays closed and forwarded; each planted blocker is named and keeps the route from "Rust" and "proven" |
| O4 | Rust front and forwarding (3.4), route labels, per-route switch | all 19 routes give the old app's answers through the front; a login route refuses as before; planted address-based check refuses forwarding; **security review confirms** |
| B2s | Data spike (DECISIONS 1), before B2 | 10 queries give the same rows and writes as EF on SQL Server, PostgreSQL and SQLite |
| B2 | Data layer: entities, relations, SQL per dialect, converters, transactions | every entity reads and writes an existing database on SQL Server and PostgreSQL (fixtures) and the sample on SQLite; schema dump identical before and after |
| B2i | Save interceptors and events on save | audit columns and event effects equal the old app's in the row comparison; an unknown interceptor blocks its write routes |
| B2m | AutoMapper `Map` and `ProjectTo` | a fixture gives the same columns and values; an unreadable profile is listed |
| B2n | NoSQL data layer: MongoDB, then Redis; 10-operation spike first, after B2 | a C# fixture per engine: data written by the old app is read the same and back; unsupported-engine fixture stays on the old app |
| B3 | Validators, JSON, middleware order, CORS, route prefix, filters | 19 routes registered under `/api`; guards closed until B5 and V1 |
| B3m | Minimal API endpoint groups and route helpers to Rust routes; Identity routes listed | a fixture with groups and a helper registers the same routes and checks; Identity routes are listed as old app |
| B4 | Model bodies in graph order with the section 5 repair loop, tiers and long-function split | every body of the sample was tried; reason and rounds for each failure in the report |
| B5 | Phase gate (sample, `CleanArchitecture`, large building project, held-out project) | counts per project against section 11; no blocker ignored; data checks on SQL Server (D7) and PostgreSQL, a check not run is named |

### Phase 4: same behaviour. the user sees: API tests green, an old user logs in on Rust
| Step | Build | Done when |
|---|---|---|
| V1 | Auth, identity, password and token compatibility | a user and token made by the old app work on the new one, and the reverse |
| V2 | Configuration and secrets per environment | same keys work; no value appears in output, prompts, reports |
| V4 | Convert the project's tests | the sample's 46 tests run as Rust tests or are listed with a reason |
| V5 | Type fidelity suite | decimal, date, GUID, null, case vectors equal |
| V6 | Phase gate (same projects) | five counts per project; 19 sample routes proven or listed with cause |

### Phase 5: the window (can start after S4). the user sees: choose folder, Start, watch, Run
| Step | Build | Done when |
|---|---|---|
| U1 | Window: folder, "Before we start", progress, graph, report, Run | one run from folder pick to running app without the command line, no question after the "Before we start" screen |
| U2 | Resume, re-run changed only, keep edits, undo per file | kill and resume; change one source file, only dependants redone |
| U3 | Useful output: README, start script, Dockerfile, health route, logging, folder layout without `src/src` | a fresh user starts the output from its README |

### Phase 6: real C# projects. the user sees: his own project measured
| Step | Build | Done when |
|---|---|---|
| R1 | Multi-project solutions, shared libraries, generated and conditional code, reflection, dead code | `CleanArchitecture` graphs and converts as one workspace |
| R2 | Jobs, queues, cache, mail, outbound HTTP, real-time, gRPC, files, streaming, paging, versioning, rate limits | a fixture per feature converts and its test passes, or a prepared stub with instructions |
| R3 | Top-level statements and other entry styles | fixture routes pass |
| R4 | Gate on the maintainer's project (D5) | five counts reported |

### Phase 7: Python, right after C#. Same quality, shared parts reused
| Step | Build | Files | Done when |
|---|---|---|---|
| P0 | Move language-neutral parts (reply filter, checks) out of `csharp/` | `conv-backend/src/` | C# tests pass; sample output byte-identical |
| P1 | See it: detect, index, graph for FastAPI (routes, `Depends`, models, tables, settings, packages, unknowns) | `conv-backend/src/python/{detect,index,analyze}.rs` | all routes to handler to tables; hand-labelled accuracy (0 wrong certain links, 90% found); `analyze` and `status` work unchanged |
| P2 | Preflight and run the old app: Python version, environment in a work copy, locked box, OpenAPI from the running app | `python/preflight.rs` | sample starts; old against itself shows no difference; a planted install script cannot leave the box |
| P3 | Type recovery in order: written, framework (OpenAPI), database, seen at run time, model guess; else "unknown", listed | `python/types.rs` | every parameter and field has a type and where it came from |
| P4 | Skeleton by rules (serde types, extractors and state from `Depends`, settings, errors), then forwarding | `python/rules/` | compiles; all routes answered through the front |
| P5 | Data: SQLAlchemy to the same SQL-text layer for SQL Server and PostgreSQL; `pymongo`, Beanie, Motor, `redis-py` to the B2n drivers; query spike first | `python/rules/data.rs` | 10 queries same rows and writes on each SQL engine; schema dump identical; a fixture per NoSQL engine |
| P6 | Bodies: PyPI mapping, 20-function baseline first, then repair loop, accounting and a Python drift list (truthiness, big integers, float and decimal, slicing, dict order, `None` or missing, naive time) | `python/{rules,prompt}.rs` | every body tried; baseline written next to the C# one |
| P7 | Behaviour: password hashes, JWT, settings and `.env`, value tests, pytest to Rust tests | `python/rules/` | old user logs in; tests run or listed |
| P8 | Gate: FastAPI sample, a 10K+ Python project, his project | `docs/results/python.md` | five counts; what stays on the old app named |
| P9 | Flask: request globals, extensions, untyped JSON | `python/flask.rs` | same checks as P1 to P8 on a Flask sample |
| P10 | Django and DRF: URL config, serializers, models, middleware, signals, sessions, Celery to `apalis`; admin stays on the old app | `python/django.rs` | same checks on a Django project; admin listed as not converted |

### Track A: Angular to React (after Phase 1, parallel; own crate `conv-angular`; DECISIONS 6, 15)
| Step | Build | Done when | the maintainer sees |
|---|---|---|---|
| A0 | Spikes: compiler helper on RealWorld Angular; hook order; styles; keeping unconverted screens in Angular (by route first, then per component) | templates read; hook logs and styles equal; wrap result written | go or change |
| A1 | Detect version, graph, join HTTP calls to API routes; reduced graph without Node | RealWorld graph; mismatched call listed | one graph of front and back |
| A1b | Preflight: install (scripts listed for one approval), build, run and **record** the old app in the locked box; backend = the real or converted one, else a mock made from recordings and types | recording of every route, or a plain reason | baseline, or why not |
| A2 | React skeleton, controller classes, host tags, scoping, inputs and outputs, lifecycle | `tsc` and `vite build` pass; hook logs equal | it builds |
| A3 | Templates: bindings, control flow, `@defer`, pipes, directives, projection | every template node accounted | screens render |
| A4 | Services, injector levels, RxJS, HttpClient, interceptors | requests equal the original's | data loads |
| A5 | Router, guards, resolvers, lazy routes, ported form model; unconverted screens stay Angular, marked "wrapped" (only if A0 passed) | navigation and form tests pass; guards never weaker | app usable |
| A6 | State libraries, UI widgets, i18n, SCSS, animations | `angular-ngrx-material-starter` builds; unmapped widgets listed; licence gate passes | looks right |
| A7 | Replay on React; repair from structured differences (DOM, computed style, requests), screenshots as detector; cheat check; convert tests | planted differences found; listed per screen | proof |
| A8 | Gate on two public projects, a 10K+ one and his | per screen: converted, wrapped, stubbed, builds, renders, looks same, behaves same (tested) | numbers |

Local models are promised nothing for Angular until 30 real components are measured.

### Release
| Step | Build | Done when |
|---|---|---|
| Z0 | **Before any other user:** locked box extended to the Angular helper and graph helper; rules-writer and gate review closed | security review confirms |
| Z1 | `.app`, `doctor`, CI (GitHub and Jenkins), security review, licence report, supported-system statement | fresh Mac installs and converts the sample |

## 13. Downloads
Only the Phase 1 test project is approved. **Everything else below needs approval before its step.** O2 uses the sandbox already in macOS. Parked-language items removed.

| Step | Items (version, licence) | Purpose |
|---|---|---|
| S1-S6 | none. Test project `jasontaylordev/CleanArchitecture` `daf46a6` (MIT): **approved** | second measure |
| M2 | `security-framework` 3.7.0 (MIT OR Apache-2.0); TLS for `ureq` 3.6.0 (`rustls` 0.23.49, Apache-2.0 OR ISC OR MIT, plus indirect crates) | Keychain, HTTPS |
| M3 | `copilot-sdk` 2.0.16 (MIT) built with default features off so the CLI is not bundled; Copilot CLI itself is closed source, installed by the user | Copilot route |
| M4 | `Qwen3.8-27B` Q4 weights, 16.6 GB (Apache-2.0); Ollama tag name UNVERIFIED | benchmark (D10) |
| B2s, B2 | `sqlx` 0.9.1 (MIT OR Apache-2.0), `tiberius` 0.13.0 (MIT/Apache-2.0), `bb8-tiberius` 0.17.0 (MIT), `rust_decimal` 1.43.0 (MIT); spike only: `welds` 0.5.5 (BSD-3); fallback: `mssql-tds` 0.5.0 (MIT) | data layer |
| B2n, P5 generated | `mongodb` 3.11.0 (Apache-2.0), `redis` 1.8.5 (BSD-3) | NoSQL data layer |
| B2s, B2n | test servers: `postgres:16.16`, `mongo:7`, `redis:7.4.12` images are already on this Mac; SQL Server per D7 (proprietary; free Developer edition for non-production) | engine tests |
| B1-B4 generated project | `tower-http` 0.7.1 MIT, `regex` 1.13.2 MIT OR Apache-2.0, `reqwest` 0.13.5 MIT OR Apache-2.0, `dotenvy` 0.15.7 MIT, `chrono-tz` 0.10.4 MIT OR Apache-2.0 | only when the source needs it |
| V1 generated | `jsonwebtoken` 12.0.0 MIT, `pbkdf2` 0.13.0, `hmac` 0.13.0, `sha1` 0.11.0, `sha2` 0.11.3, `base64` 0.23.1, `argon2` 0.6.0 (all MIT OR Apache-2.0), `bcrypt` 0.19.3 MIT, `subtle` 2.6.1 BSD-3 | existing logins; only the ones the source needs |
| V3, V5 | `realworld-apps/realworld` `4248dbe` spec files (MIT), Hurl (Apache-2.0), `proptest` 1.12.0 (MIT OR Apache-2.0), `oasdiff` (Apache-2.0) | behaviour proof |
| U1 | `eframe`, `egui`, `egui_extras` 0.38.1 (MIT OR Apache-2.0), `rfd` 0.18.0 MIT | window |
| R2 generated | `lettre` 0.11.26 MIT, `lapin` 4.13.0 MIT, `moka` 0.12.16 ((MIT OR Apache-2.0) AND Apache-2.0), `tokio-cron-scheduler` 0.15.1 MIT/Apache-2.0, `tonic`/`tonic-build` 0.14.11 MIT, `prost` 0.14.6 Apache-2.0, `socketioxide` 0.19.2 MIT | per feature |
| A0-A1 | `@angular/compiler` and `compiler-cli` 22.3.4 and 21.2.14 (MIT), `typescript` 6.0.3 (Apache-2.0); `oxc_parser` 0.163.0 (MIT) for the graph without Node | sidecar and graph |
| A2-A7 generated (npm) | `react`, `react-dom` 19.3.1, `react-router` 8.5.5, `vite` 8.4.5, `@vitejs/plugin-react` 6.4.0, `vitest` 5.1.2, `@testing-library/react` 16.3.3, `@mui/material` 9.6.0, `@reduxjs/toolkit` 2.16.0, `react-redux` 9.3.2, `zustand` 5.1.1, `i18next` 27.2.16, `react-i18next` 18.0.4, `oxlint` 1.99.0 (all MIT), `typescript` 7.1.2, `rxjs` 7.8.2, `@playwright/test` 1.66.1 (Apache-2.0), `sass` 2.3.0 MIT, `pixelmatch` 8.0.0 ISC, `pngjs` 7.0.0 MIT, `primereact` 10.9.9 (MIT; never 11). Widget libraries added only when the source needs them | React output |
| Angular samples | `realworld-apps/angular-realworld-example-app` `a7a19c5` (MIT), `tomastrajan/angular-ngrx-material-starter` `3d95daa` (MIT), `trungvose/jira-clone-angular` `20b50e9` (MIT) | measure |
| O4 generated | `hyper` / `hyper-util` (MIT; version checked when asked), or `reqwest` as above | Rust front |
| P1-P10 | `tree-sitter-python` 0.25.0 MIT; `fastapi-realworld-example-app` `029eb77`, `flask-realworld-example-app` `4b95fb2` (MIT, archived); `uv` and a Python runtime (versions and licences not checked); optional run-time type recorder RightTyper (licence not checked); generated `apalis` (not checked); a Django sample (not picked) | Python |
| S6 and every gate | C# large projects: proposed in D12, **not approved**; a Python and an Angular one not picked | size effect |
| Z1 | `cargo-packager` 0.11.8 Apache-2.0 OR MIT | `.app` |
Already on this Mac: Node 26, .NET SDK 10.0.404. Indirect crates and npm packages are not listed one by one; the licence gate covers crates, and an npm licence gate is part of A2.

## 14. Decisions for the maintainer (open ones only)
D0, D2, D3, D13 and D14 were answered on 2026-12-23 (DECISIONS 17).

| # | Decision | Options (first recommended) | Impact |
|---|---|---|---|
| D4 | Which AI do you already pay for, for hosted tests and the last part? | **(a) Local first, then one API key of yours** (b) Copilot, if you have it (c) local only | (a) highest share; costs money within your limit. (b) limited quota. (c) free, far from complete |
| D5 | One real C# and one real Python project of yours as the measure | **(a) Name them; read only, stay on this Mac** (b) public samples only | (a) numbers that matter. (b) risk of tuning to samples |
| D12 | Which public C# projects may be downloaded to judge the tool? (licences and line counts from GitHub, estimates) | **(a) Two: `SimplCommerce` (Apache-2.0, about 50,000 lines, SQL Server and PostgreSQL) held out, never tuned on; `eShopOnWeb` (MIT, about 25,000) to build on** (b) `SimplCommerce` held out only (c) (a) plus `dotnet-starter-kit` (MIT, about 140,000, PostgreSQL) later (d) none now | (a) an honest judge and a large place to build; disk only, reversible. (b) large problems are first seen at gates. (c) shows very large size; more work. (d) every number comes from tuned projects |
| D11 | Angular template reading needs a small JavaScript helper in an otherwise Rust app (DECISIONS 15) | **(a) Keep the helper, Angular only** (b) Try the experimental Rust parser first | (a) reliable; you need Node for Angular, which your project already needs. (b) all Rust; unproven, maintainers wanted, weeks at risk |
| D10 | Download `Qwen3.8-27B` (16.6 GB) for M4 | **(a) Yes** (b) Only installed models | (a) shows if a larger local model is enough; disk, reversible. (b) free, question stays open |
| D7 | Where do SQL Server checks run? (both SQL engines must be proven) | **(a) A SQL Server test database on an x86 machine you control, not the live one, with made-up or scrubbed data** (b) Microsoft's container on this Mac under x86 emulation (c) An x86 server or CI runner that starts the container for the checks | (a) supported, your real version, no download here; the locked box allows that one host. (b) all local; Microsoft says emulation is not tested or supported, so results are marked "emulated"; image download needs approval; may break with a Docker update. (c) supported platform, slower, download there, host not checked. No answer: nothing on SQL Server is marked proven. Never live data |
| D15 | Which NoSQL engines do your projects use? | **(a) MongoDB, then Redis** (default if unanswered) (b) Name others | (a) covers the two planned first; test images already here. (b) reorders section 4.2; adds one driver and one test store per engine. Blocks nothing in Phase 1 or 2 |
| D6 | Will CodeConverter be open source? | **(a) Decide at release; private now** (b) Open now | (a) reversible; ChatGPT plan route waits. (b) publishing is hard to undo |
| D8 | Ask Anthropic (and Google) in writing whether the app may use a user's subscription | **(a) the coordinator drafts, you approve the send** (b) Do not ask | (a) may open a route; sends a message outward. (b) API key or task pack only |
| D9 | Copilot route depends on GitHub's closed tool on the user's Mac | **(a) Optional, never bundled** (b) Leave it out | (a) Copilot-only users work; our code stays open-source parts. (b) they get local, key or task pack |

## 15. Not verified
Every target and budget number; the forwarding and locked-box design (nothing built or reviewed); that the later gate fixes hold (no security re-check); ASP.NET cookie and Django session compatibility; call accuracy; that the drift check catches the two baseline errors; every spike; no source measures C# to Rust; AWS Transform details were read once; Copilot publisher terms; indirect licences; Python tool versions.
NoSQL data-format fidelity, emulator choices for cloud-only engines, the SQL Server image size, and whether `tiberius` passes B2s are all unchecked.
