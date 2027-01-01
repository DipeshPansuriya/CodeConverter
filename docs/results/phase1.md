# Phase 1 gate (step S6): result

Date: 2026-12-23. Row 2817. Checker: Aditya (QA), independent of the builder. Code checked: commit `c96699e`, from a `git archive` snapshot.

## In plain English (fourth run, `71abcef`, row 2852)

**Phase 1 gate: passed.** All six points of the plan's list pass. The one thing left from the third run, the function total on the graph page, is fixed: all five projects now show the same number on the page and in the report.

**Passed does not mean the converted app works.** Phase 1 is "see it". On the four real projects, not one web address works yet.

**What Phase 1 gives you**
- A graph and a report of a C# web project: modules, web addresses, what checks each address, calls, tables, and what could not be read.
- Live progress, `status`, and a new Rust project that compiles and starts on this computer only.
- An honest list of what was converted and what is left, with the reason.
- On all five projects: no crash, sources unchanged, no address shown open that should be closed.

**Real numbers (no AI model)**

| | mini | RealWorld sample | CleanArchitecture | eShopOnWeb | SimplCommerce |
|---|---|---|---|---|---|
| New project builds and starts | yes | yes | yes | yes | yes |
| Functions (all) | 39 | 129 | 149 | 462 | 1,574 |
| Functions with a body | 33 | 102 | 141 | 405 | 1,385 |
| Converted | 3 | 5 | 2 | 15 | 17 |
| Needs your review | 8 | 10 | 0 | 6 | 21 |
| Manual work | 22 | 87 | 139 | 384 | 1,347 |
| Web addresses found | 8 | 19 | 11 | 26 | 307 |
| Addresses that really work | 1 | 0 | 0 | 0 | 0 |

**With the local AI model** (`qwen3:8b`, mini and sample only): 8 more functions get a body that compiles. By reading, 7 are right and 1 is wrong. The wrong one accepts a name made only of spaces, and it is marked only "Needs review", like the right ones. Read every AI body before using it.

**What the app cannot do yet**
- It does not give you a working app.
- Most functions are still manual work: database code, the service container, virtual and override members and many types.
- Nothing was compared with the old app: "compiles" does not mean "behaves the same".
- Screens (Razor pages, MVC views, Blazor) are not converted.

**Separate condition:** security. Karan's retest (row 2839) was committed during this run (`2fefd31`: eight findings closed, 2 new Low). This page does not judge it.

## Fourth run (row 2852)

Fresh `git archive` of `71abcef` in a new folder, `fixtures/cache` and `.tools` copied in, own build folders, sources read only, never built or run; file hashes of all five equal before and after. `scripts/check.sh` on the snapshot: exit 0, 448 passed, 2 ignored.

### Pass list (PLAN-V2, "Phase 1 passes when")

| Criterion | Pass/Fail | Evidence |
|---|---|---|
| 1. D1 to D8 fixed, each with a fixture | Pass | D4 closed: `the_five_places_give_the_same_totals` now reads the page's totals; the other fixtures of the third run's table are in the passing `check.sh` |
| 2. 20 functions re-run and written | Pass | `docs/research/s5b-qwen3-8b.md`, later run in `row-2838-qwen3-8b.md` |
| 3. CleanArchitecture routes; no public route shown as protected | Pass | route tables of all five projects are identical to the third run's, where the labels were read against the C# |
| 4. No wrong link among those marked known | Pass with the second run's note | call edges as in the third run; `eShopOnWeb` has 8 fewer, all from the script now left out |
| 5. Totals agree; stubs and declarations are not "has code" | Pass | table below |
| 6. Re-run by QA, large and held-out projects named | Pass | this section; `SimplCommerce` |

### Totals

Graph page read in a browser from its rendered text; live line, `status`, `REPORT.md`, `ANALYSIS.md` from the run.

| Project | Page: functions, routes | Boxes add up to | `ANALYSIS.md` functions | Converted + review + manual + declarations + not needed |
|---|---|---|---|---|
| mini | 39, 8 | 39 | 39 | 3+8+22+6+0 = 39 |
| RealWorld | 129, 19 | 129 | 129 | 5+10+87+10+17 = 129 |
| CleanArchitecture | 149, 11 | 149 | 149 | 2+0+139+8+0 = 149 |
| eShopOnWeb | 462, 26 | 462 | 462 | 15+6+384+28+29 = 462 |
| SimplCommerce | 1574, 307 | 1574 | 1574 | 17+21+1347+178+11 = 1574 |

The page's count line, the report, `status` and `ANALYSIS.md` give the same five counts.

### What changed since the third run

- `eShopOnWeb`: 392 to 384 manual. Exactly the 8 functions of `BuildTestFormat.cs`, a script run by hand that no project file includes. No other function was dropped or changed status. The report lists the file and why.
- Sample: no status changed. One code changed: `FavoritesController.FavoriteDelete` BE-X003 to BE-X007, because `Delete.Command` could be two types. It was manual before, so the totals stay 5 / 10 / 87.
- `SimplCommerce`: the route line now adds up: 305 closed + 2 not there (404) = 307.

### Built servers

All five built with `cargo build --offline` and started with only `ADDR=127.0.0.1:<free port>`, listened there only, stopped by me, port then closed. Closed routes answered 501: mini 6 (and 400 for a bad id), sample 19, CleanArchitecture 12, eShopOnWeb 26, SimplCommerce 313; the 2 routes without an address 404; mini `ping` 200; unknown address 404.

`convert --no-llm` (release, load average about 20): 21.6, 10.2, 8.2, 11.4 and 63.0 s in the column order above; exit 2 each, no crash. `analyze`, `scan`, `status`, `report`: exit 0.

### AI bodies of run B (independent verdicts)

Reproduced from a `git archive` of `8deb89f` through `convert`, `qwen3:8b` on `127.0.0.1:11434`, mini and the pinned sample, new output folders. Counts as the developer's: mini 3 / 12 / 18 (24 calls), sample 5 / 14 / 83 (18 calls). By reading only, no behaviour test. **Not blind:** the task and the summary table said 7 right and 1 different, and the summary names the different one; each body was judged against the C# before reading anything more of that document.

| Function | Verdict | Reason |
|---|---|---|
| `ProductsController.Delete` | Same | same removal, same not-found error, 204 |
| `Create.Handler.Validator.Check` | **Different** | `is_empty` for `IsNullOrWhiteSpace`: a name of blanks passes |
| `Order.Total` | Same | sum of `Subtotal()` from zero |
| `OrderService.Find` | Same* | same value and not-found error |
| `Article.TagList` | Same | null ids skipped, order kept, new list |
| `ErrorHandlingMiddleware.ToFieldName` | Same | same for ASCII names |
| `JwtIssuerOptions.Expiration` | Same | issued time plus lifetime |
| `ServicesExtensions.HasRepeatedPattern` | Same | same two loops and early exits |

\* Returns a copy where the C# returns the same object; `Cancel`, which changes it, is a stub today.

7 Same, 1 Different: agrees with the developer. All stay Needs review, and no route uses them yet.

### End-user texts (not gate failures)

The first page of `REPORT.md` and the end-of-run text are true, and the counts add up. Still hard for an end user:
- The route line is heavy: "waiting (501)", "closed (501)" and "not there (404: 2 its address cannot be written ...)". "Waiting" is explained only further down, and only when such a route exists.
- `SimplCommerce`: the reason all 305 routes are closed is that one project file of the source is not referenced by the web project. A user cannot tell why that closes routes, and the next step offered is to write all access checks by hand.
- "function(s)" and codes such as `BE-X013` still read as internal. "The project compiles" means the new project.

## Third run (row 2836)

Fresh `git archive` of `0649fe5` in a new folder, `fixtures/cache` and `.tools` copied in, own build folder, `--no-llm`, sources read only, never built or run; file hashes of all five equal before and after. `scripts/check.sh` on the snapshot: exit 0, 417 passed, 2 ignored.

### Pass list (PLAN-V2, "Phase 1 passes when")

| Criterion | Pass/Fail | Evidence |
|---|---|---|
| 1. D1 to D8 fixed, each with a fixture | **Fail** | every one has a passing fixture (below); D4 is still open for the function total on the graph page |
| 2. 20 functions re-run and written | Pass | `docs/research/s5b-qwen3-8b.md`, unchanged since the second run; no model was run |
| 3. CleanArchitecture routes; no public route shown as protected | Pass | 10 of 10 with the check the C# has; `ANY /` "none seen"; 7 framework routes listed |
| 4. No wrong link among those marked known | Pass with the second run's note | call edges equal to `8eb7396`: CleanArchitecture 82 of 82, held out 1,678 of 1,678, sample 106 of 106 |
| 5. Totals agree; stubs and declarations are not "has code" | **Fail** | converted, review, manual, declarations, not needed, routes agree on live line, `status`, `REPORT.md`, `ANALYSIS.md`, graph page (browser); the graph page function total does not |
| 6. Re-run by QA, large and held-out projects named | Pass | this section; `SimplCommerce` |

### Fixture for each defect (all `ok` in `check.sh`)

| Defect | Test |
|---|---|
| D1 | `a_helper_with_the_handler_first_and_an_empty_default_pattern` |
| D2 | `a_check_stays_on_the_group_or_chain_it_is_written_on` |
| D3 | `every_route_read_is_registered_closed_and_the_rest_is_named`; no report of the five has "a stub answers 501" or "not routed" |
| D4 | `the_five_places_give_the_same_totals`, `every_total_agrees_and_what_is_not_read_is_said` (neither reads the page's function total) |
| D5 | `every_route_read_is_registered_closed_and_the_rest_is_named` |
| D6 | `the_content_of_a_dotnet_template_is_not_the_application` |
| D7 | `a_declaration_is_counted_apart`, `the_five_places_give_the_same_totals` |
| D8 | `every_engine_is_listed_and_an_interface_is_not_done_by_itself` |
| N1 | `a_step_before_every_route_is_not_a_check_and_leaves_it_not_known`, `a_mediator_behaviour_is_a_check_only_where_it_can_refuse_what_is_sent` |
| B3 | `a_browser_application_is_left_out_but_not_what_the_server_uses_of_it`, `a_name_of_the_browser_application_counts_only_where_its_namespace_is_seen` |

### Defect left (not fixed by me)

**D4, function total on the graph page (low).** Steps: `convert fixtures/csharp/mini --out <out> --no-llm`, open `<out>/analysis/graph.html` in a browser. Expected: 39 functions, as in `ANALYSIS.md`. Actual: "7 modules, 40 functions". Cause: `crates/conv-core/src/graph_view/page.js:124` takes `data.fns.length`, which includes the start-up statements; `graph_view.rs` `Model::functions` (line 850) leaves them out. It was there at the first run; the second run missed it.

### Routes, read against the C#

- "No check seen": mini 8, CleanArchitecture `ANY /`. All true.
- "Not known": sample 7 without `[Authorize]` (and 12 with it, also not known), eShopOnWeb 8 anonymous (and 18 protected, also not known). All true: each runs a general step that was not read.
- No wrong label. No protected route shown open.
- `SimplCommerce`, 307 routes and 305 closed: the other 2 are addresses the new app cannot write (BE-X009). The end-of-run text and `REPORT.md` "Found, not converted" list both with "the new app has no route for it"; they answer 404. No line adds up 305 + 2 = 307.

### Browser part left out (B3)

`eShopOnWeb`: of 44 `.cs` files in `BlazorAdmin`, 33 left out, 11 kept (the services behind `AddBlazorServices` and `ToastService`, and the three `Authorization` types). No server or kept file needs a left-out one. Against `8eb7396`: no file outside `BlazorAdmin` lost a function, gained one or changed status; the 35 call edges gone all start in `BlazorAdmin`.

### Built servers

Built with `cargo build --offline`, each started with only `ADDR=127.0.0.1:<free port>`, listened there only, stopped by me, port then closed.

| | mini | RealWorld | CleanArchitecture | eShopOnWeb | SimplCommerce |
|---|---|---|---|---|---|
| Requests to closed routes: 501 | 6 (and 400 for a bad id; 501 with a valid one) | 19 | 12 | 26 | 313 |
| Open route | `ping` 200 | none | none | none | none |
| Unknown address | 404 | 404 | 404 | 404 | 404 |

### Time (release build, loaded machine)

`convert`: mini 7.1 s, sample 7.6 s, CleanArchitecture 7.9 s, eShopOnWeb 31.8 s, SimplCommerce 66.3 s; peak memory 366 to 568 MB. Exit 2 each. `scan`, `analyze`, `status`, `report`: exit 0. No crash. The load average was about 28; `8eb7396` on the same machine shortly after took 22.2 s (eShopOnWeb) and 58.4 s (SimplCommerce), so a slowdown is not shown.

### End-user texts

The first page of `REPORT.md` and the end-of-run text are true and mostly plain. Small points, not gate failures:
- `SimplCommerce`: "305 of 305 closed" beside "0 of 307", with no line for the other 2.
- `eShopOnWeb`: `BuildTestFormat.cs`, a script at the repository root, is converted and counted as app code; it heads "What needs your attention".
- "function(s)" and codes such as `BE-X013` still read as internal.

## Second run (row 2830)

Snapshot of `8eb7396`, fresh, with `fixtures/cache` copied in; `--no-llm`; sources read only, never built or run; hashes of every file equal before and after. `scripts/check.sh` on the snapshot: exit 0. "Before" is the first run for the sample and `CleanArchitecture` (`c96699e`) and `baseline-large.md` (`d6ffcc8`) for the other two.

### Pass list (PLAN-V2, "Phase 1 passes when")

| Criterion | Pass/Fail | Evidence |
|---|---|---|
| 1. D1 to D8 fixed, each with a fixture | **Fail** | D4 and D7 still open on the graph page; fixtures not reviewed by me |
| 2. 20 functions re-run and written | Pass | `docs/research/s5b-qwen3-8b.md`, verdicts below |
| 3. CleanArchitecture routes; no public route shown as protected | **Fail** | 10 of 10 right, framework routes listed; `/` carries a check |
| 4. No wrong link among those marked known | Pass with a note | held out: 0 wrong of 26. CleanArchitecture: 3 of 39, all to `SaveChangesAsync`, which the framework implements |
| 5. Totals agree; stubs and declarations are not "has code" | **Fail** | live line, `status` and report agree; graph page does not |
| 6. Re-run by QA, large and held-out projects named | Pass | this section |

### Commands and time

| `convert --no-llm` | RealWorld | CleanArchitecture | eShopOnWeb | SimplCommerce |
|---|---|---|---|---|
| Exit, time, peak memory | 2, 5.7 s, 1,060 MB | 2, 5.7 s, 1,049 MB | 2, 13.6 s, 1,001 MB | 2, 40.4 s, 1,344 MB |

`scan`, `analyze`, `status`, `report`: exit 0 on all four, about 1 s or less. No crash.

| | RealWorld | CleanArchitecture | eShopOnWeb | SimplCommerce |
|---|---|---|---|---|
| Declarations without a body (in no count) | 10 | 8 | 43 | 178 |
| Not needed | 17 | 0 | 29 | 11 |
| X002 database code | 16 | 16 | 5 | 97 |
| X003 service container | 25 | 4 | 33 | 222 |
| X006 virtual and override | 0 | 26 | 96 | 133 |
| X007 no rule yet | 21 | 35 | 181 | 299 |
| X008 type with no Rust match | 17 | 53 | 110 | 515 |
| X014 | 0 | 0 | 8 | 2 |
| Warning code only | 0 | 0 | 0 | 7 |
| No code | 8 | 5 | 23 | 72 |
| Starts, served by Rust, proven same (as the tool reports them) | not measured | not measured | not measured | not measured |

Totals that disagree: graph page against `status` (converted 8/5, 6/2, 37/19, 58/17, in the order of the columns above); `SimplCommerce` routes 307 in `analyze` and the graph, 305 closed in `convert`.

### Built servers

Each output was built with `cargo build --offline` and started with only `ADDR=127.0.0.1:<free port>` set; each listened on `127.0.0.1` only and was stopped by me afterwards. Every address in `report.json` was requested (path parameters filled with `1`).

| | RealWorld | CleanArchitecture | eShopOnWeb | SimplCommerce |
|---|---|---|---|---|
| Said closed, answered 501 | 19 of 19 | 12 of 12 | 26 of 26 | 313 of 313 |
| Unknown address | 404 | 404 | 404 | 404 |

Framework routes listed as "found, not converted" answer 404, or 501 where a registered route covers the same address. `ANY` routes were asked with `GET` and `POST`.

### Call accuracy

**Blind, on `SimplCommerce`** (labelled before any output of this run was read; I had seen only counts and build errors of the earlier run). Same method: `.cs` below `src/` without `Migrations/`, ordered by SHA-256 of the path below `src/`, the first 38. Labels are kept outside the repository (held-out rule), SHA-256 `b0441f8f9f09`.

| Labelled calls | Edges found | Right | Precision | Recall |
|---|---|---|---|---|
| 27 | 26 | 26 | 100% | 96.3% |

Kind of miss: one extension method called on the object itself. The sample is small (many of the 38 files have no calls), so read it as "good", not as an exact rate.

**CleanArchitecture, same labels as before (no longer blind):** 39 edges, 36 right, precision 92.3%, recall 97.3% (before: 62.5% and 40.5%). Miss: one overload with the same number of arguments. Routes show their tables; a validator's read is not shown on its route, and a table reached through AutoMapper is not shown.

### Open routes

None reported open on any of the four, so no C# had to be judged for an open route. No protected route is shown open.

### Earlier defects

| Defect | Now | My step |
|---|---|---|
| D1 routes through a helper lost | **Closed** | first-run repro: `GET /api/items` listed and registered; CleanArchitecture 10 of 10 |
| D2 public route shown protected (group leak) | **Closed** | repro: `/api/open` "none seen", path `/api/items`. A related problem is N1 |
| D3 report contradicts itself on unrouted routes | **Closed** | no "a stub answers 501" beside "not routed" in any report |
| D4 totals disagree | **Open** | graph page; confirmed in a browser on three projects |
| D5 framework routes silently missing | **Closed** | `MapIdentityApi`, health checks and the rest are listed |
| D6 template folder converted | **Closed** | 0 converted, 2 files left out with the reason |
| D7 declarations counted as converted | **Part** | closed in live line, `status`, report; open on the graph page |
| D8 wrong engine and implementation | **Closed** | `ApplicationDbContext`; engine lists all three choices (the default is not named) |
| B1 converted project does not build | **Closed** | `Level.Error` repro builds; all four build |
| B2 FastEndpoints and Razor Pages missed silently | **Closed** | 26 routes; pages, views and components listed |
| B3 Blazor browser app converted as server code | **Open** | 44 files of `src/BlazorAdmin` still converted |

**N1 (new, medium). General pipeline steps count as a check.** "Routes with no check seen before them: 0" on all four projects, although each has public routes. A route with only `middleware` or `global filter` is not counted, and "a mediator behaviour that checks [Authorize]" is put on every `CleanArchitecture` route, also `/`, which sends nothing. Steps: `analyze` CleanArchitecture, read the `ANY /` row and "Risks". Expected: `/` has no check. The `Program.cs` line is `app.Map("/", () => Results.Redirect("/scalar"))`.

Not counted again (row 2831): a 501 stand-in listed as open; a function naming a replaced type counted as converted; copies of shared objects not flagged.

### Still confusing for an end user (worst first)

1. The graph page and the report give different "converted" numbers.
2. No line says plainly that the new app answers nothing yet. The last lines read "The new project compiles" after "Converted 2".
3. The reason for closed routes is internal (`BE-X013`), or names a build file the user has never thought about, with no next step.
4. "Routes with no check seen before them: 0" reads as "everything is protected" (N1).
5. `REPORT.md` is very long (about 1,000 to 9,500 lines) with no short list of the main causes and what to do first.

## First run (`c96699e`), in plain English

**The gate is not passed.** The tool is solid on the RealWorld sample it was built against. On a second, popular project (`CleanArchitecture`) it reads the web routes wrongly and converts no business logic.

**What works**
- All commands ran on both projects. No crash. Both source folders were unchanged (every file hashed before and after).
- Both new Rust projects compile. The run takes seconds (8 s and 10 s without a model).
- No route was reported open that should be closed. In fact no route was reported open at all.
- The project's own checks pass: `scripts/check.sh` exit 0.

**Real numbers, no model (functions)**

| | RealWorld sample | CleanArchitecture |
|---|---|---|
| Total | 129 | 168 |
| Converted | 8 | 6 |
| Needs review | 11 | 3 |
| Manual work | 93 | 159 |
| Not needed (schema code, not converted) | 17 | 0 |
| Routes that answer (not 501 or 404) | 0 of 19 | 0 of 10 own routes |
| Starts, served by Rust, proven same | not measured | not measured |

- In `CleanArchitecture`, the 9 functions "with code" are 5 declarations with no body, 2 exception constructors and 2 handlers in a `dotnet new` template folder. **No business logic of the app was converted.**
- The new `CleanArchitecture` app has **no routes at all**. Every address gives "not found", and the report summary does not say so.
- The route list and graph for it are wrong: 5 routes with path `/{?}` where the app has 10 of its own (plus sign-in routes from the framework). `GET` and `POST` handlers are missing.
- Call accuracy on the new project: **62% precision, 41% recall** (the sample, measured earlier and held by a test that passed: 100% and 93%).

**What does not work yet**
- Projects that wrap route mapping in their own helper (as this template does).
- ASP.NET Identity routes are left out without a word.
- A public route can be shown in the analysis as protected (D2 below).
- The live line counts stubs as "with code".
- A project of 10,000 lines or more was **not tested**: none is approved yet. This part of the gate is missing. The two projects have 7,531 and 3,739 C# lines, tests included.

**Suggested large projects** (nothing was downloaded; line counts are estimates from GitHub byte counts at about 33 bytes per line, tests and migrations included)

| Project | Licence | About C# lines | Database | Note |
|---|---|---|---|---|
| `simplcommerce/SimplCommerce` **(recommended)** | Apache-2.0 | 50,000 | SQL Server, PostgreSQL | covers both first-class databases; active |
| `NimblePros/eShopOnWeb` | MIT | 25,000 | SQL Server, or in-memory | smallest, active; no PostgreSQL |
| `fullstackhero/dotnet-starter-kit` | MIT | 140,000 | PostgreSQL, Valkey | newest style (modules, jobs, tenants); very large |

## Verdict per criterion

| Criterion | Pass/Fail | Evidence |
|---|---|---|
| Commands run, no crash | Pass | exit codes below |
| Totals agree everywhere | **Fail** | D4 |
| Output compiles, source unchanged | Pass | `Builds: 9 of 168`, `19 of 112`; hashes equal |
| Unmeasured rungs said to be unmeasured | Pass | `status`: `Starts: not measured`, `Route served by Rust: not measured`, `Proven same: not measured` |
| No protected route reported open | Pass | sample: 19 closed; CleanArchitecture: empty router |
| Graph: routes to handler to tables, new project | **Fail** | 0 of 10 paths right |
| Graph: call accuracy, new project (target 0 wrong, 90% found) | **Fail** | 62.5% / 40.5% |
| 10K+ line project | **Missing** | not approved |

## Commands and times

Binary built from the snapshot (`cargo build --release --offline -p conv-app`). `<src>` is the copy of the project, `<out>` a new empty folder.

| Command | Sample exit, time | CleanArchitecture exit, time |
|---|---|---|
| `scan <src>` | 0, 0.06 s | 0, 0.52 s |
| `analyze <src> --out <out>` | 0, 0.09 s | 0, 0.07 s |
| `convert <src> --out <out> --no-llm` | 2, 10.35 s | 2, 7.57 s |
| `status <out>` | 0, under 0.01 s | 0, under 0.01 s |
| `report <out>` | 0, under 0.01 s | 0, under 0.01 s |

`CleanArchitecture`: commit `daf46a6d250f85cf27e0489229f05cd3ccdde891`, MIT (`LICENSE`, 2023 JasonTaylorDev), 1.9 MB with `.git`, 260 files, no submodules. Used as it is: it is a `dotnet new` template with `#if` lines; `dotnet` was not run. It was never built or run. Sample: `0b35992`.

## Manual work by cause

| Code | Meaning (from the report) | Sample | CleanArchitecture |
|---|---|---|---|
| X008 | a type with no Rust match | 21 | 59 |
| X007 | no rule for this yet | 23 | 37 |
| X006 | virtual and override members | 0 | 27 |
| X003 | needs the service container | 25 | 4 |
| X002 | database code | 16 | 16 |
| X013 | route stub | 0 | 11 |
| no code | | 8 | 5 |
| **Total** | | **93** | **159** |

CleanArchitecture by area: domain (value object, entities, events, exceptions) 27; minimal API endpoints and groups 20; web helpers (route mapping, OpenAPI, exception handler) 19; request and event handlers 17; database context, initialiser, configuration 11; MediatR pipeline behaviours 10; host wiring 9; EF save interceptors 9; Identity 8; validators 6; `dotnet new` template files 6; other 17.

The sample's two big groups are validators (18) and handlers (18), then controllers and `ConduitContext`.

### Causes the planned Phase 3 rules (B0 to B5) do not cover

Judged by reading the plan against the source; not measured.

| Cause in CleanArchitecture | Where the plan stands |
|---|---|
| Minimal API endpoint groups | only Phase 6, step R3 |
| Own `MapGet(handler)` helpers, groups found by reflection (`MapEndpoints`) | not named anywhere |
| `MapIdentityApi` routes, bearer token and cookie sign-in of ASP.NET Identity | plan covers JWT and known password hashes; not these |
| `[Authorize]` read by a MediatR `AuthorizationBehaviour` | section 2.1 row E names transaction and validation behaviours only. A route converted without it would be open |
| EF save interceptors (audit columns, domain events published on save) | not named. Missing them loses data silently |
| AutoMapper `ProjectTo` | plan has Mapperly only |
| Value objects and EF owned types (`Colour`) | not named |
| `virtual`/`override` members (27) | not named |
| Aspire service defaults, OpenAPI transformers, Key Vault | not named |
| Template `#if` choices (3 databases, 2 sign-in ways) | not named |

## Graph accuracy on CleanArchitecture

**Method** (fixed before any output was read): `.cs` files below `src/` without `Migrations/` (76), sorted by SHA-256 of the path below `src/`; the first 38. A pair (caller, callee) counts when the callee is a function written in the project (method, extension method, written constructor, implementation behind an interface, handler behind `Send`). Found = an `exact` or `inferred` `calls` edge. Calls by reflection were left out of the labels. Labels file SHA-256 `102480575a78`, list at the end.

| Labelled calls | Edges found | Right | Precision | Recall | Unknown edges from these files |
|---|---|---|---|---|---|
| 37 | 24 | 15 | 62.5% | 40.5% | 26 |

If the 3 edges to `IApplicationDbContext.SaveChangesAsync` (implemented by framework code, so not labelled) are accepted: 75% and 45%.

- **Wrong edges:** 9 edges are not in the labels: 3 to `SaveChangesAsync` (above), 4 from functions that do not exist (`TodoItems.MapPut UpdateTodoItem` and the like, made from the `Map...` lines), 2 that read a method passed as a value as a call (`TodoItems.Map` to `CreateTodoItem`, `WeatherForecasts.Map` to its handler).
- **Missed (22):** every extension method called on a framework value (`Program.cs` 8, the `Map...` helpers 6, `AnonymousMethod` 5, `ToApplicationResult` 2) and one overload (`DeleteUserAsync`).
- **Routes to handler to tables:** 10 own routes expected (`TodoLists` 4, `TodoItems` 4, `WeatherForecasts` 1, `Users/logout` 1). Right path: 0. Listed: 5 nodes, one per verb. `GET /api/TodoLists`, `POST /api/TodoLists`, `POST /api/TodoItems`, `GET /api/WeatherForecasts` have no route. Tables are merged per verb (`PUT` writes both).
- **Not listed and not reported as unknown:** the framework routes from `MapIdentityApi` (register, login, refresh and so on), `MapOpenApi`, `MapScalarApiReference`, health checks.
- **Mediator:** all 9 `Send(...)` calls reach the right handler. Pipeline behaviours and `Publish` have no edge (known limit; `Publish` is listed as unknown).
- **Other wrong facts:** tables show engine `postgresql`, the template's default is `sqlite`; `IApplicationDbContext` is "done by" itself, it is `ApplicationDbContext`.

## Open routes

None reported open on either project, so there was nothing wrongly open. Sample: 19 routes registered, all answer 501; reason given: `Directory.Packages.props: <PackageVersion Bullseye> is not understood`. CleanArchitecture: `conv_routes.rs` registers nothing.

## The graph in a browser

Screenshots of the graph overview and routes were taken (served from `127.0.0.1` for the check).

- Good: the first page gives counts, a legend and status colours; a module page lists its functions.
- Confusing: many thin crossing arrows with no highlight; box names cut at the start (`…lication/Common/Behaviours`); at 1200 px the fifth column is cut off; the `templates/` folder appears as part of the app; route paths show `/{?}` with no explanation; function names such as `MapPut UpdateTodoItem` look like code that does not exist; the page says 169 functions, the report 168.

## Defects (not fixed)

**D1. Routes mapped through a project helper are lost (high).**
Steps: project with `static RouteHandlerBuilder MapGet(this IEndpointRouteBuilder b, Delegate h, string pattern = "")` and `app.MapGroup("/api/items").RequireAuthorization().MapGet(Handlers.GetItems)`; run `analyze`, then `convert --no-llm`.
Expected: route `GET /api/items`, registered as a 501 stub, or a clear "this route could not be read".
Actual: `analyze` lists `GET /{?}` answered by `Ext.MapGet pattern`; `conv_routes.rs` registers nothing; exit text and the top of `REPORT.md` say nothing about routes. On CleanArchitecture: 0 routes registered.

**D2. A public route is shown as protected in the analysis (high).**
Steps: `Program.cs` with `var group = app.MapGroup("/api/items").RequireAuthorization(); group.MapGet("/", GetItems); app.MapPost("/api/open", Create);`; run `analyze`.
Expected: `POST /api/open` has no check; `GET` path `/api/items`.
Actual: `POST /api/open` shows `authorization on a route group`; `GET` shows path `/`. `convert` registers the right paths, both closed. Nothing is opened, but a reader of `ANALYSIS.md` is misled, and "Routes with no check seen before them: 0" is false.

**D3. The report contradicts itself about unrouted routes (medium).**
CleanArchitecture `REPORT.md` has both `route TodoItems.MapPut UpdateTodoItem: a stub answers 501` and `MapPut UpdateTodoItem: not routed, the route or a prefix is not a string literal`. The server answers "not found". `docs/CONVERSION_RULES.md` line 462 gives this case code X009; the report uses X013.

**D4. Totals disagree (medium).**
- Live line `[20/168 with code]`, then `status` `Has code: 9 of 168` (the sample agrees: 19 and 19). The 11 extra equal the 11 route stubs; the plan says a stub does not count.
- `analyze` and `graph.html`: 169 functions (sample 130). `status`, `REPORT.md`: 168 (129).

**D5. Silent gaps (medium).** `MapIdentityApi` and the other framework routes appear in no list, not even "Could not be read".

**D6. `dotnet new` template folder is converted as app code (low).** `templates/ca-use-case/` gives 8 functions, 2 syntax warnings, a `pub mod templates` in the output.

**D7. Bodiless declarations count as "Has code" and "Converted" (low).** Interface members (`IIdentityService.*`) raise rung 1 with nothing converted.

**D8. Wrong database engine and service implementation in the analysis (low).** See "Other wrong facts".

## Call labels

Reflection calls (`MapEndpoints` to each `Map`) not included.

```
LoggingBehaviour.Process>IdentityService.GetUserNameAsync
CreateTodoListCommandHandler.Handle>Colour.From
UpdateTodoListCommandHandler.Handle>Colour.From
WeatherForecasts.Map>EndpointRouteBuilderExtensions.MapGet
WeatherForecasts.GetWeatherForecasts>GetWeatherForecastsQueryHandler.Handle
Extensions.AddServiceDefaults>Extensions.ConfigureOpenTelemetry
Extensions.AddServiceDefaults>Extensions.AddDefaultHealthChecks
Extensions.ConfigureOpenTelemetry>Extensions.AddOpenTelemetryExporters
Users.Map>EndpointRouteBuilderExtensions.MapPost
IdentityService.CreateUserAsync>IdentityResultExtensions.ToApplicationResult
IdentityService.DeleteUserAsync>IdentityService.DeleteUserAsync
IdentityService.DeleteUserAsync>Result.Success
IdentityService.DeleteUserAsync>IdentityResultExtensions.ToApplicationResult
IdentityResultExtensions.ToApplicationResult>Result.Success
IdentityResultExtensions.ToApplicationResult>Result.Failure
Program>ServiceDefaults.AddServiceDefaults
Program>DependencyInjection.AddKeyVaultIfConfigured
Program>DependencyInjection.AddApplicationServices
Program>DependencyInjection.AddInfrastructureServices
Program>DependencyInjection.AddWebServices
Program>InitialiserExtensions.InitialiseDatabaseAsync
Program>ServiceDefaults.MapDefaultEndpoints
Program>WebApplicationExtensions.MapEndpoints
TodoItems.Map>EndpointRouteBuilderExtensions.MapPost
TodoItems.Map>EndpointRouteBuilderExtensions.MapPut
TodoItems.Map>EndpointRouteBuilderExtensions.MapPatch
TodoItems.Map>EndpointRouteBuilderExtensions.MapDelete
TodoItems.CreateTodoItem>CreateTodoItemCommandHandler.Handle
TodoItems.UpdateTodoItem>UpdateTodoItemCommandHandler.Handle
TodoItems.UpdateTodoItemDetail>UpdateTodoItemDetailCommandHandler.Handle
TodoItems.DeleteTodoItem>DeleteTodoItemCommandHandler.Handle
EndpointRouteBuilderExtensions.MapGet>MethodInfoExtensions.AnonymousMethod
EndpointRouteBuilderExtensions.MapPost>MethodInfoExtensions.AnonymousMethod
EndpointRouteBuilderExtensions.MapPut>MethodInfoExtensions.AnonymousMethod
EndpointRouteBuilderExtensions.MapPatch>MethodInfoExtensions.AnonymousMethod
EndpointRouteBuilderExtensions.MapDelete>MethodInfoExtensions.AnonymousMethod
ValidationBehaviour.Handle>ValidationException.ValidationException
```

## Independent verdicts on the AI-written bodies (point 6)

**Result: I agree with every verdict the developer gave.** By reading only: no behaviour test, the C# apps were not run.

Reproduced 2026-12-23 from snapshots of `e925fa6` (S1b), `59e3c31` (S5) and `b21ba20` (S5b), each through that build's own `convert` into new folders, `qwen3:8b` on `127.0.0.1:11434`, mini and the pinned sample only. Each build compiled the same model bodies as its document says (6, 5, 6).

**How blind:** S5b bodies were judged before I opened `s5b-qwen3-8b.md`, though my task message already said the developer judged all 6 correct. S1b and S5 verdicts were required reading at the start of this check, so those two are **not** blind.

| Function | S1b | S5 | S5b | Reason |
|---|---|---|---|---|
| `ProductsController.Delete` | **Different** | Same | Same | S1b answers 200 where `NoContent()` is 204. S5, S5b: same removal, same 404, 204 |
| `Order.Total` | Same | stub | Same | sum of `Subtotal()` from zero |
| `OrderService.Find` | Same* | Same* | Same* | same value and same 404 |
| `Article.TagList` | Same | Same | Same | null ids skipped, order kept, new list |
| `ErrorHandlingMiddleware.ToFieldName` | Same | Same | Same | same for ASCII names; S5 adds an error path that cannot be reached |
| `JwtIssuerOptions.Expiration` | Same | **Different** | Same | S5 fails when `Issuer`, `Subject` or `Audience` is unset; the C# does not |
| `Product.match` (rule) | Same | Same | Same | ignore-case on name, exact key; rare non-ASCII letters not checked |
| `ArticleData.TagList` get (rule) | Same* | Same* | Same* | list or null |

\* Returns a **copy** where the C# returns the same object. For `Find` this matters later: `Cancel` changes the object it gets from `Find` (`order.Status = Cancelled`). `Cancel` is a stub today. If it is converted on top of this signature, the change will be lost with no flag.

So 6 of 6 compiled bodies in S5b are right on reading, plus the 2 written by rules: 8 of the 20 functions. The other 12 are stubs. All these bodies are still marked Needs review.
