# Gap coverage (tick off during the build)

Owner: Mahesh. Date: 2026-12-23. Steps are in [PLAN-V2.md](PLAN-V2.md) section 12; picks in [DECISIONS.md](DECISIONS.md).
Status: **Parked** out of scope for now; **Open** not started; **Partly** some of it is in the code; **Verify** a fix was committed, not re-checked by me; **Done** only with evidence.
"Cannot" rows say what the tool does instead. No row may be removed.

## 1. Same database, new code

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| 1a | Password hashing as original | V1 | Identity V2 and V3 readers with values read from the stored hash; the project's own hasher ported; bcrypt, argon2 readers | old users log in; rehash rule kept | golden hashes from original | Open |
| 1b | JWT signing, validation, claims, lifetime, header scheme (`Token`) | V1 | Source values first (skew, `nbf`, claims, prefix); defaults table in DECISIONS 5 | tokens work both ways; expired and forged refused | token matrix old/new | Open |
| 1c | Cookies, sessions, data-protection keys | V1 | Cookie settings; ASP.NET protected cookies cannot be read without its key format: users sign in again, stated in report | behaviour or notice per scheme | cookie fixture | Open |
| 1d | External login, API keys, roles, policies | V1 | Guards per policy; unknown policy keeps route closed | allow and deny cases match | role matrix | Open |
| 2a | Table and column names, keys, composite keys | B2 | Entity model read from context setup and attributes and EF conventions | names equal those EF reports | compare with schema of a database made by original | Open |
| 2b | Shadow properties and foreign keys | B2 | Derived by convention, shown in graph | all columns mapped | schema comparison | Open |
| 2c | Owned types, inheritance mapping | B2 | Flattening and discriminator rules; else stub with table notes | fixture reads and writes | fixture per mapping | Open |
| 2d | Global query filters, soft delete | B2 | Filter applied by generated query base; raw queries flagged | filtered rows never returned | two-row test | Open |
| 2e | Value converters and comparers | B2 | Converter functions on entity fields (UTC case of sample) | round trip equal | converter test | Open |
| 2f | Cascade and delete rules | B2 | Read from model; database cascade left to database, EF-side cascade written out | same rows deleted | delete test on both | Open |
| 2g | Concurrency tokens | B2 | Version check in update, conflict error | stale update rejected | two-writer test | Open |
| 2h | Transactions and isolation | B2 | Transaction layer as the pipeline behaviour did | failure rolls back | fault injection | Open |
| 2i | Lazy and eager loading, tracking, save order | B2 | Explicit loads and writes as SQL; no tracking assumed | no missing relation; same writes | row diff after each route | Open |
| 2j | Raw SQL, stored procedures, views, functions, triggers | B2 | SQL passed unchanged with parameters; procedures called by name | same results | query fixture | Open |
| 2k | No migrations, no schema change | S1, B2 | Schema code is Not needed; no DDL generated; model SQL with DDL refused (D0 approved 2026-12-23) | schema dump identical | dump before and after; grep output for DDL | Partly |
| 2l | Database engines | B2s, B2 | SQL Server (`tiberius`) and PostgreSQL (`sqlx`) first-class, SQLite for the sample; MySQL later; other engines: routes stay on the old app | spike passes on both SQL engines; gates name the engine | tests per engine | Open |
| 2m | Constraint errors mapped to responses (unique index) | B2 | Engine error codes to the same status | 409 as original | duplicate insert | Open |
| 3a | Decimal precision and rounding | V5 | Column precision carried; banker rounding helper | equal values | vectors | Partly |
| 3b | Date and time zones, `DateTimeKind` | V5 | Kind read from converters and settings | same stored and JSON value | vectors in two zones | Partly |
| 3c | GUID storage form | V5 | Binary or text per engine and column | old rows found by id | read original rows | Open |
| 3d | Null versus empty | V5 | Nullable taken from project file and model | same stored value | write then compare rows | Partly |
| 3e | Collation, case sensitivity, ordering, culture | V5 | Comparisons left to database; in-code culture compare flagged | same search and sort results | non-ASCII set | Partly |
| 3f | Integer overflow and checked settings from project file | S1 | Project settings passed to rules | checked math where asked | overflow test | Done (row-2770-s1) |
| 3g | Request and upload size limits | B3 | 30,000,000 and 134,217,728 bytes unless the source sets others | same accept and reject | upload at both edges | Open |

## 2. What real APIs contain

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| 4a | appsettings per environment, env variables, options binding | V2 | Typed settings with the same key names and precedence | same config starts both | override tests | Open |
| 4b | Connection strings | V2 | Format translated at run time from the same variable | connects with original string | per engine test | Open |
| 4c | Secret values never in prompts, output, reports, cache | M2, V2 | Config never sent; literal masking; report scrub | planted secret absent everywhere | scan of all written files and request log | Open |
| 4d | User secrets, vaults | V2 | Env variable names listed in README; vault client is a prepared stub | documented | list check | Open |
| 5a | Middleware order | B3 | Order read from start-up code into layers | same order | order fixture | Open |
| 5b | CORS | B3 | Same policy, never wider | preflight equal | preflight test | Open |
| 5c | Rate limits | R2 | Layer with the same limits; unknown limiter keeps route closed | 429 at same count | load fixture | Open |
| 5d | Error format (problem details, custom, localised) | B3 | Error type from source handler | same body | contract compare | Partly |
| 5e | JSON naming, converters, ignore rules, case rules | B3 | Serde settings from source | same bytes modulo order | contract compare | Partly |
| 5f | Model binding (route, query, header, form, body, custom binders) | B3 | Extractors; custom binder by model or closed | same accept and reject | binding matrix | Partly |
| 5g | File upload and download | R2 | Multipart and file responses | same bytes | upload test | Open |
| 5h | Streaming, server events | R2 | Stream bodies | chunked output matches | stream test | Open |
| 5i | Paging | B4 | Kept as written; checked by replay | same pages | list tests | Open |
| 5j | API versioning | R2 | Versioned route table | each version served | version fixture | Open |
| 5k | Route conventions and prefix (missing `/api` today) | B3 | Conventions applied to route table | route list equals original | route diff | Open |
| 5l | Swagger/OpenAPI | U3 | Spec generated from route graph | served document matches routes | spec diff | Open |
| 6a | Background services | R2 | Tokio tasks with shutdown | starts and stops | job fixture | Open |
| 6b | Scheduled jobs (Hangfire, Quartz) | R2 | Scheduler mapping; persisted Hangfire jobs cannot be read: prepared stub | same schedule | clock test | Open |
| 6c | Queues and message buses | R2 | Client per broker, same message shape; unknown broker stub | old and new read each other | broker fixture | Open |
| 6d | Caching | B2n, R2 | In-memory or Redis, same keys, value layout and lifetimes | same keys and values | cache test | Open |
| 6e | Email | R2 | SMTP client, templates copied; other senders stub | same message | fake SMTP | Open |
| 6f | Outbound HTTP, retries | R2 | Typed client, same timeouts and retries | same requests | fake server | Open |
| 6g | SignalR / WebSockets | R2 | Prepared stub; no maintained Rust SignalR server; plain WebSocket converted | socket test or stub text | socket fixture | Open |
| 6h | gRPC | R2 | Services from the same `.proto` | same wire calls | old client calls new | Open |
| 7a | Multi-project solutions, shared libraries | R1 | One cargo workspace, a crate per project | builds; references kept | CleanArchitecture | Open |
| 7b | Generated code (source generators, designer files) | R1 | Recognise generator and regenerate by rule (mediator, mapper, regex); unknown: convert the generated file if present, else stub | listed per generator | fixtures | Open |
| 7c | Conditional code | R1 | Chosen configuration converted, others listed | no silent branch | `#if` fixture | Partly |
| 7d | Reflection, dynamic, expression trees | R1 | Cannot in general: resolved where the type set is known from the graph, else prepared stub naming the types | each site listed | reflection fixture | Open |
| 7e | Dead code | S2 | Unreached nodes marked; still converted unless excluded | list in analysis | planted unused method | Open |
| 7f | Referenced binary DLLs without source | S2 | Listed as no source; prepared trait stub with used members | stub compiles | DLL reference fixture | Open |
| 8a | Package mapping NuGet, pip, npm, Maven, Go, Composer | B0 | Versioned table: target, licence, support level | every dependency listed | mapping test | Open |
| 8b | "No equivalent" result | B0 | Trait stub with used members and instructions | compiles, listed | unknown package fixture | Open |
| 8c | Licence gate for generated projects (crates and npm) | B0, A2 | Deny list in output | build fails on bad licence | planted licence | Open |

## 3. Proof of same behaviour

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| 9a | Convert the project's own tests (skipped today) | V4 | Test detection, fixtures, assertions to Rust tests | sample's 46 run or listed | run on both | Open |
| 9b | Tests with mocks and in-memory database | V4 | Mock traits; real database copy instead of in-memory | listed per test | mock fixture | Open |
| 10a | Compare routes, status codes, JSON shapes | V3 | oasdiff plus our replayer | difference list | planted difference found | Open |
| 10b | Replay recorded requests, compare database changes | V3 | Recorder, replayer, row diff, id and time normalising | difference list | planted difference found | Open |
| 10c | Functions no test reaches | V3 | Shown as unproven; optional generated characterisation requests | share reported | coverage check | Open |
| 10d | Behaviour of functions no HTTP test reaches (baseline errors) | V3 | Value tests: original and Rust on edge inputs (D3 approved 2026-12-23; needs the end user's yes) | both baseline errors reported | the two baseline probes | Open |
| 10e | Model changes behaviour and it compiles (case folding, null default, rounding, order) | S1b, S5 | Rules for getters and comparisons; drift check | the two baseline errors are right by rule, and flagged when fed as replies | two baseline fixtures | Open |
| 10f | Repair loop fitting the tests it sees | V3, A7 | Held-out tests | held-out result reported separately | planted overfit | Open |

## 4. Running the conversion

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| 11a | Functions longer than model context | B4 | Split at statements; else stub with reason | none sent truncated | 5,000-line function | Open |
| 11b | Shared types converted the same everywhere | B1 | Types written once by rules before bodies; model cannot declare types | one definition each | duplicate check | Partly |
| 11c | Repair loop with compiler errors | B4 | Repair while errors or differences fall (2 flat rounds, 8, or budget), stronger model, then stub | project always compiles | broken reply fake | Partly |
| 11d | Model quality measured per category | M4 | Fixed 30-function set, baseline 20 included: compiles, accounted, same behaviour | table written | rerun gives same set | Open |
| 11e | Helpers or imports a body needs | B4 | Allow-listed crates named in the context; extra helpers checked by the same filter | filter still refuses bad replies | security cases | Open |
| 11f | Project-level (not per function) translation | B4 | Decided: per function, callees first (DECISIONS 3) | decision recorded; M4 measures it | benchmark both | Open |
| 11g | Model not told types, constructors, statics, methods, names, crates, errors | S1b | Full context list; prompt saved; useful refusal messages | every item present in a saved prompt; 20 re-measured | prompt snapshot; baseline rerun | Open |
| 12a | Resume after stop | U2 | State per function | no finished work redone | kill test | Partly |
| 12b | Re-run only what changed | U2 | Hashes plus graph dependants | only affected redone | edit one file | Open |
| 12c | Keep user edits | U2 | Hash log; edited files untouched, differences shown | edit survives | edit test | Partly |
| 12d | Undo per file | U2 | Restore from output git | file restored | undo test | Open |
| 13a | README and run instructions | U3 | Generated from graph and settings | fresh user starts app | follow steps | Open |
| 13b | Dockerfile and compose | U3 | Non-root, pinned, limits, no secrets | image builds and health 200 | container test | Open |
| 13c | Health route, logging | U3 | Route plus structured logs matching levels | health 200 | http test | Open |
| 13d | Folder layout (`src/src/Conduit`) | U3 | Source root mapped to `src/` | no doubled folder | path snapshot | Open |

## 5. Angular to React

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| 14a | Templates: bindings, `*ngIf/For`, new control flow, pipes, directives, content projection, template refs | A3 | Compiler AST from the Node sidecar; rules, model for the rest, node accounting | every node accounted | snapshot and screenshot | Open |
| 14b | RxJS, async pipe, signals | A4 | Keep RxJS with hooks; signals to state | no leaked subscription | mount/unmount test | Open |
| 14c | Components: inputs, outputs, lifecycle, change detection, view queries | A2 | Controller object, init before first render, effects only after view; version-keyed rules | `tsc` passes; hook logs equal with Strict Mode | parent and child hook log in both apps | Open |
| 14d | Services and DI scopes | A4 | Providers and context from graph | same instances shared | scope test | Open |
| 14e | Reactive and template forms, validators | A5 | Angular's form model ported into the runtime | same validity and values | form matrix including disabled fields | Open |
| 14f | Guards, resolvers | A5 | Route loaders and wrappers; never weaker | same redirects | navigation tests | Open |
| 14g | Interceptors and HttpClient | A4 | Request pipeline | same headers and errors | request compare | Open |
| 14h | Lazy routes and modules | A5 | Lazy imports | same chunks by route | build check | Open |
| 14i | NgRx, NGXS, Akita, plain services | A6 | Redux Toolkit or kept store; unknown: stub | same state changes | action replay | Open |
| 14j | Material, CDK, PrimeNG, ng-zorro, other widgets | A6 | Licence-checked mapping; PrimeReact 10.9.9 or named stub for PrimeNG, never 11 | listed per widget; licence gate reads licence files | screenshots | Open |
| 14k | i18n | A6 | Keys and catalogues to i18next | all keys present | per-language test | Open |
| 14l | SCSS, view encapsulation, `::ng-deep`, themes | A6 | Host element kept as custom tag; attribute scoping as Angular; `.scss` kept | computed styles equal on nested `:host` and `::ng-deep` fixture | screenshots | Open |
| 14m | Tests (Jasmine, Karma, Jest) | A7 | Vitest and Testing Library | run or listed | run | Open |
| 14n | Screenshot comparison old and new | A7 | Playwright pairs and diff | report per screen | planted difference | Open |
| 14o | Animations, SSR, service worker, web components, AngularJS | A6 | Mapped where possible; AngularJS 1.x is not supported and is said at detect; others prepared stub | listed | detect fixtures | Open |
| 14p | Workspace with libraries, environments files, assets, build config | A2 | Vite config, env mapping, assets copied | builds per environment | two builds | Open |
| 14q | Automatic XSRF header | A4 | Same cookie to header behaviour | header equal | cookie fixture | Open |
| 14r | Cold HTTP observables, error shape, interceptor order | A4 | RxJS client in runtime | same request count and order | two-subscriber fixture | Open |
| 14s | Route and lazy providers make separate instances | A4 | Injector per level | same sharing | instance identity fixture | Open |
| 14t | Template whitespace removal | A3 | Angular's rule applied | same text nodes | DOM compare | Open |
| 14u | Rules differ by Angular version | A1, A2 | Version from lock file keys each rule; older than 21 said | 21 and 22 outputs differ where Angular differs | same fixture as 21 and 22 | Open |
| 14v | User has no Node | A1 | Reduced graph in Rust and a clear message; no conversion | message names versions | run without Node | Open |
| 14w | `@defer`, signals, custom structural directives, signal forms, zone timing | A3 | Runtime or model with checks; otherwise named stub | each use listed | fixture per construct | Open |
| 15a | One graph of front end and API | A1 | Join HTTP calls to routes by method and path | links shown | RealWorld pair | Open |
| 15b | Mismatch shown before conversion | A1 | Unmatched calls and unused routes listed | planted mismatch listed | fixture | Open |

## 6. Analysis, graph, progress, completeness

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| G1 | Graph with files, types, functions, calls, DI, routes, data, packages, config | S2 | `graph.json` | all node kinds present | sample snapshot | Open |
| G2 | Call accuracy without compiler; unresolved links shown | S2 | Unknown edges; certain or guessed; optional compiler helper | 0 wrong certain links, 90% found, else helper moves into Phase 3 | labelled set | Open |
| G3 | AI analysis marked, never overrides parsed facts | S2, M1 | `origin` field; merge rule | AI cannot change parsed edge | hostile fake reply | Open |
| G4 | Draft diagram readable for hundreds of files, confirm with default | S3 | Levels, tables, shown during the run; optional review | 30 boxes or fewer at top; no pause by default | 500-file generated project | Open |
| G5 | Every statement accounted | S5, S5b | Coverage judged by the tool from the body; drift check; model asked for code only | missing statement named; "cannot tell" not counted | fed bodies | Partly |
| G6 | Progress stages, counts, current, left | S4 | Event stream, `status` | totals equal report | event test | Partly |
| G7 | Remaining time only from measured speed | S4 | Median after 10 | no estimate before | fake clock | Open |
| G8 | Window shows graph and progress | U1 | egui screens | full run in window | QA | Open |

## 7. Providers and privacy

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| P1 | One interface, four choices | M1 | Provider module behind `Llm` | same checks for all | one suite run per provider | Partly |
| P2 | Detect, recommend, test with one call, show destination and usage | M1 | Setup flow | shown before first send | fake provider | Open |
| P3 | Own API key | M2 | HTTPS client | works with one real provider (D4) | recorded run | Open |
| P4 | Subscription through official tool, tools and file access off | M3 | Copilot SDK with the user-installed tool, empty tool list; other subscriptions not offered | canary not read or run; publisher terms read | canary test | Open |
| P5 | No AI says what it cannot do | M1 | Count from graph before start | list shown | CLI snapshot | Open |
| P6 | Consent per project before code leaves | M2 | Stored outside output folder | no call without it; planted file ignored | network log test | Open |
| P7 | Keys in Keychain only | M2 | security-framework | key in no file or log | file scan | Open |
| P8 | Masking of secrets in prompts | M2 | Masker | planted secret absent | request log | Open |
| P9 | Quota and rate limit pause, resume, switch; spend cap | M2 | Run state | resumes without rework | fake 429 and cap | Open |
| P10 | Parallel hosted, single local | M2 | Worker count per provider | local never two calls | timing test | Open |
| P11 | Provider and model per function in report | M1 | Report field | present | report test | Partly |
| P12 | Local guard stays strict | M1 | Unchanged guard | existing tests pass | `llm::` tests | Partly |
| P13 | Other local servers may forward code (cannot detect) | M2 | Said in setup screen | text shown | snapshot | Open |
| P14 | Abandoned call keeps model busy; two processes not coordinated; no lock on one output folder | U2 | Lock file, note | second run refused | two-process test | Open |
| P15 | Hosted routes must not weaken the local guard; hosted needs its own review | M2 | Separate client type, fixed hosts, consent required to construct | local path cannot reach a non-loopback host; Karan passes | guard tests; request log | Open |
| P16 | Subscription users with no allowed route (Claude, Gemini, ChatGPT) | M5 | Task pack export and import | imported reply passes the same checks | hostile reply import | Open |

## 8. Current code: rules and limits (`row-step7a-handoff.md`, `CONVERSION_RULES.md`, `API.md`)

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| C1 | Base class copy (W018) | B1 | Field and method copy | converts | fixture | Open |
| C2 | `&mut` result for shared objects (W020) | B4 | Ownership rule or ids | same mutation visible | mutation test | Open |
| C3 | Generic types | B1 | Rust generics with bounds; else stub | converts | fixture | Open |
| C4 | Hand-written `Serialize` for computed properties | B3 | Serializer writer | JSON includes them | snapshot | Open |
| C5 | `try`/`catch`/`finally`, filters | B4 | Result matching | same status paths | exception fixture | Open |
| C6 | Calls and constructors across files are holes | B1 | Resolved from graph | rule output | fixture | Open |
| C7 | No `Program.cs` means no routes | R3 | Old `Startup` and other entry styles | routes registered | fixture | Open |
| C8 | `Param` default, `.csproj` nullable and overflow not passed | S1 | Project settings in plan | W013 only where true | fixtures | Done (row-2770-s1) |
| C9 | Warnings that cannot be reached: W016 Location, W017 `x!`, W010 casts | B3, B4 | Rules for them | emitted or converted exactly | rule tests | Open |
| C10 | Strict JSON input (W002), error body (W003), URL case (W004) | B3 | Lenient reader, full error body, case handling | same as original | contract tests | Open |
| C11 | Shared object copies (W005), map order (W008), static data (W019), static constructor (W021), `Dispose` (W015) | B4 | Order-keeping maps, lazy init, drop | behaviour equal or flagged | unit vectors | Partly |
| C12 | Text, char, culture, rounding, `DateTime` warnings (W006, W007, W009-W012, W014) | V5 | Exact helpers where possible | warning removed or kept with test | vectors | Partly |
| C13 | Flags enum, events, delegates, `yield`, `lock`, operators, indexers, `unsafe` | R1 | Rules (flags, lock, yield, operators); events by model; `unsafe` cannot: prepared stub | each listed | fixture per construct | Open |
| C14 | `long` and typed values (`TimeSpan`, `byte[]` in JSON, `object`) | B1 | Type table extended | converts | fixtures | Open |
| C15 | Ignored source folders, non-UTF-8 files, size caps | S2 | Listed in analysis with reason | no silent skip | scan fixture | Partly |
| C16 | `translate.rs` statements not fully second-reviewed | S1 | Varun review against rule 3.6 | findings closed | review report | Verify |
| C17 | Linux and Windows untested; Mac only | Z1 | Statement and CI matrix or stated limit | documented | CI | Open |

## 9. Every manual code

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| X001 | Body not converted (model off, rejected, cap) | B4 | Repair loop, provider choice | reason per function | fake replies | Partly |
| X002 | EF Core, SQL, DbContext | B2, B4 | Entity model and queries | sample handlers run | API tests | Open |
| X003 | DI and injected routes | B1 | Wiring from graph | 19 routes dispatch | route test | Open |
| X004 | Middleware and pipeline | B3 | Templates and model | same order and effect | fixture | Open |
| X005 | Configuration | V2 | Typed settings | starts with same config | config test | Open |
| X006 | virtual, override, abstract | B1, B4 | Traits and copy; runtime dispatch via trait objects | converts or listed | fixture | Open |
| X007 | No rule, NuGet package | B0, B4 | Mapping and model | only no-equivalent stays | fixture | Open |
| X008 | Unmapped type, lost signature | S1, B1 | Lookup fix, types, placeholder | no lost signature | probe test | Done (row-2770-s1) |
| X009 | Route Axum cannot express | B3 | Custom matcher | same matching | route matrix | Open |
| X010 | Unknown guard, route closed | V1 | Converted guards; unknown stays closed by design | never more open | deny tests | Partly |
| X011 | Validation attributes | B3 | Validation rules | same 400/422 | validation matrix | Open |
| X012 | JSON settings and converters | B3 | Settings rules, model converters | same JSON | contract | Open |
| X013 | Minimal API mapping | S7, B3m | Groups and route helpers read and converted | routes pass | fixture | Partly |
| X014 | Top-level statements, local functions | R3 | Start-up rules | converts or listed | fixture | Partly |
| X015 | `#else`, `extension` blocks | R1 | Configuration choice, extension as functions | converts or listed | fixture | Partly |

## 10. Open review and security points

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| K1 | row-2706 findings 1-5, 8 (duplicate paths, lost functions, same ids, loop) | S1 | Regression tests with the review's inputs | all pass | review probes | Done (row-2770-s1) |
| K2 | row-2706 6, 7 (exit code, Ctrl-C) | S1 | Tests | pass | review probes | Done (row-2770-s1) |
| K3 | row-2706 9-12 (`#else`, `Bin` folder, missing brace, `*Tests` name) | S1 | Tests | pass | review probes | Done (row-2770-s1) |
| K4 | row-2706 13, 14 (warnings per function, code on stub) | S1 | Tests | pass | review probes | Done (row-2770-s1) |
| K5 | GATE-1: no remote, no CI, no code scanning | Z1 (earlier if a remote exists) | CI files | check runs on push | CI run | Open |
| K6 | step 7a review 1, 2 (critical: route more open) | S1 | Re-run probes | routes closed | review inputs | Done (row-2770-s1) |
| K7 | step 7a review 3-13 (high: wrong but green) | S1 | Re-run probes | no green difference | review inputs | Done (row-2770-s1) |
| K8 | step 7a review 14-22 (formatting, list change, route names, empty query, crash, HEAD) | S1 | Re-run probes; fix what still fails | pass | review inputs | Done (row-2770-s1) |
| K9 | Security F1-F3, F5 | S1 | Security re-check by Karan | confirmed closed | security cases | Done by test (row-2770-s1); Karan 2781 |
| K10 | Security F4: cache entries not signed | M2 | Cache kept in app folder, not in output | planted entry ignored | planted file test | Open |
| K11 | Build check has a clean environment but no sandbox | O2, Z0 | macOS sandbox for check, tests, sidecar, graph helper; required before other users | no read or write outside project, no network | canary test | Open |
| K12 | One flaky `llm::` test | S1 | Fix | 20 runs pass | loop | Done (row-2770-s1) |
| K13 | Security N1: build files in output folder run a program | S1 | Refuse foreign build files at every controlled level | planted `.cargo/config.toml` refused | planted folder | Done (row-2770-s1) |
| K14 | Rules writer (C# text into Rust) not security reviewed | Z0 | Karan review done (rows 2768, 2779); row 2780 gate fixes not re-reviewed | findings closed | review inputs | Verify |
| K15 | Proxy password visible to the build check | Z0 | Fetch with proxy, check offline without it | check environment has no proxy variable | environment probe | Open |

## 11. Other languages

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| L1 | Java Spring Boot | J1-J3 | Parser, framework reader, rules | real project passes spec | API tests | Parked |
| L2 | Node (NestJS, Express) | T1-T3 | same | same | API tests | Parked |
| L3 | Python (FastAPI, Flask, Django) | P0-P10 | FastAPI, then Flask, then Django; detail rows 12 (order D14 approved 2026-12-23) | five counts for a real project | API tests | Open |
| L4 | Go | G1-G3 | same | same | API tests | Parked |
| L5 | PHP Laravel | H1-H3 | same | same | API tests | Parked |
| L6 | Other or mixed backends | S2 | Detect and say not supported; graph of files only | clear message | unknown fixture | Open |

## 12. Path only, running app, proof

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| N1 | Something missing is found mid-run | O1 | Preflight and one "Before we start" screen | no question after the "Before we start" screen | fixtures with missing feed, key, tool | Open |
| N2 | Old app's build and run execute its code | O2 | Locked box, consent, work copy (D3 approved 2026-12-23; end-user consent default No; Karan review still required) | nothing outside is read, written or sent; Karan passes | canary build script | Open |
| N3 | Old app cannot build or start | O3 | Plain reason; run goes on, no forwarding, nothing proven | reported | broken fixture | Open |
| N4 | No running app until all is converted | O4 | Rust front, forwarding, route labels and a Rust-only build (D13 approved 2026-12-23) | all routes answer as before | sample through the front | Open |
| N5 | Front changes who the old app thinks is calling | O4 | Refuse forwarding on address, host, header, certificate or Windows checks; strip client headers; loopback listen | Karan passes | address allow-list fixture | Open |
| N6 | State split between two processes (cache, singletons, jobs, cookies) | O4 | Linked routes switch together; jobs stay old; cookie routes forwarded | no divergence | cache write and read fixture | Open |
| N7 | Forwarded, wrapped or stubbed shown as converted | S4, B5 | Separate counts, five-rung ladder | never in a converted count | report test | Open |
| N8 | Small sample flatters | every gate | 10K+ line project | counts written, or said missing | gate report | Open |
| N9 | Loop cheats (changed test, fake answer, wrapper) | B4, A7 | Tests read only to the model; final check | planted cheats found | hostile reply fixtures | Open |

## 13. Python

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| Y1 | Shared code assumes C# | S2, S4, P0 | Neutral graph and progress; shared checks moved out of `csharp/` | C# output unchanged | snapshot | Open |
| Y2 | Untyped code | P3 | Type recovery with source of each type | none silent | untyped fixture | Open |
| Y3 | Runtime behaviour differs (truthiness, big integers, float, slicing, `None`, naive time, dict order) | P6, P7 | Rules and drift list | planted cases found | value vectors | Open |
| Y4 | Django password hashes and sessions | P7, P10 | Readers; sessions: users sign in again if unreadable | old user logs in | golden hashes | Open |
| Y5 | pandas, ML libraries, Django admin | P0 mapping, P10 | Stay on the old app, listed | never counted converted | fixture | Open |
| Y6 | Install runs package code; private indexes | P2 | Work copy, locked box, one consent | nothing escapes | planted package | Open |

## 14. Angular, added after round 3

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| 16a | No baseline until the end | A1b | Build, run, record the old app first | recording or reason | RealWorld | Open |
| 16b | App not runnable until all converted | A0, A5 | Unconverted screens stay Angular, marked wrapped (only if spike passes) | counted apart | projection, DI, router fixtures | Open |
| 16c | No backend | A1b | Real or converted backend, else mock | mock-based proof labelled | recording replay | Open |

## 15. NoSQL (D2)

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| Q1 | Store not detected | S2, O1 | Packages, keys, connection schemes, driver calls; data nodes carry `store` and `family` | every store listed | fixture with two stores | Open |
| Q2 | MongoDB data read differently | B2n, P5 | Driver rules; GUID, decimal, time, enum, discriminator, missing-or-null checks | old and new read each other's documents | value fixtures | Open |
| Q3 | Redis layout differs | B2n, P5 | Same keys, types and lifetimes; `pickle` values stay on the old app | old and new read each other | cache fixture | Open |
| Q4 | Unsupported engine guessed | S2, O4 | Reported; its routes stay on the old app | never converted | unknown-driver fixture | Open |
| Q5 | Check run touches a real store | O2, O3 | Test store only; configured address blocked | no connection outside the box | canary address | Open |
| Q6 | Document and key changes not compared | V3 | Snapshot and difference of documents and keys | planted change found | planted extra field | Open |

## 16. Found by the Phase 1 gate (row 2817)

| ID | Gap | Step | What is built | Done when | Test | Status |
|---|---|---|---|---|---|---|
| F1 | Defects D1 to D8 | S7 | Fixes | S6 re-run passes its list | per defect | Open |
| F2 | Access check in a MediatR behaviour | B1g, V1 | Guard from the known shape; else blocked | never open or proven without it | authorize fixture | Open |
| F3 | Save interceptors and events on save lost | B2i | Rules; unknown blocks write routes | same columns and effects | row comparison | Open |
| F4 | ASP.NET Identity routes and tokens | B3m | Listed, stay on old app | none missing from lists | Identity fixture | Open |
| F5 | Route helpers and reflection-found groups | S7, B3m | Read through or listed as unread | 10 of 10 on `CleanArchitecture` | helper fixture | Open |
| F6 | AutoMapper | B2m | Rules, model for resolvers | same values | mapping fixture | Open |
| F7 | Value objects, `virtual` members | B1, B2 | Copy, traits, flattening | listed or converted | fixtures | Open |
| F8 | Aspire, OpenAPI transformers, Key Vault | B1, U3 | Template, environment keys; telemetry listed as not carried | listed | fixture | Open |
| F9 | Template `#if` choices close all routes | O1, B1g | Default choice named and judged | stated in report | template fixture | Open |
| F10 | Tuned project used as judge | every gate | Held-out project and rule | gate names it or says missing | gate report | Open |

