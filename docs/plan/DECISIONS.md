# Decisions after research (ADR)

Owner: Mahesh. Date: 2026-12-23. Status: decided for the plan; rows marked "Spike" are not to be depended on until the spike passes.

**Answer first:** the user gives a folder and presses Start; unproven routes are served by the old app; the goal of 100% is measured, not promised (sections 9 to 16, added after round 3). The measured small local model is weak (20 asked, 4 compiled, 2 behaved the same), so more work moves to rules, targets are lower, and "compiles", "accounted" and "proven" are reported separately.

Round 3: [backend](../research/round3-backend.md) (R3B), [Angular](../research/round3-angular.md) (R3A).

Sources: [backend research](../research/gap-research-backend.md) (BE), [Angular research](../research/gap-research-angular.md) (NG), [qwen3:8b baseline](../research/baseline-qwen3-8b.md) (BL), internal security review (SR). Primary pages opened 2026-12-23 are linked where they decide something.

## Corrections to the research and to the old plan

| Claim | What the primary source shows |
|---|---|
| BE Q2b: Claude Code CLI is "allowed with conditions, automation unclear" | The [same legal page](https://code.claude.com/docs/en/legal-and-compliance) also says developers building products should use API keys and may not route requests through plan credentials on behalf of users. For us: not offered until written confirmation |
| BE Q4 lists welds and tiberius as separate SQL Server options | welds uses tiberius for SQL Server ([README](https://github.com/weldsorm/welds), [crate features](https://crates.io/crates/welds-connections)). One driver, two ways to write queries |
| BE 2b names the `copilot-sdk` crate under MIT | True for the SDK. By default it downloads and embeds the Copilot CLI, which is **not open source** ([CLI licence](https://github.com/github/copilot-cli/blob/main/LICENSE.md)). We must not bundle it |
| NG finding 7 (PrimeNG) | Confirmed for PrimeNG 22 and PrimeReact 11. PrimeNG 19.1.4, 20.4.0, 21.1.9, 21.1.10 carry MIT in `LICENSE.md` although npm says "SEE LICENSE". The licence gate must read the file. PrimeReact 10.9.9 is MIT and lists React 19 |
| Old plan: spec test licence unknown | `realworld-apps/realworld` is MIT ([LICENSE](https://github.com/realworld-apps/realworld/blob/main/LICENSE)) and has Hurl files in `specs/api/hurl` |
| BE finding 7: JWT clock skew 300 s | 300 s is only the .NET default. The sample sets `ClockSkew = TimeSpan.Zero` (`ServicesExtensions.cs`). The rule reads the source value first |
| Old plan: about half of model bodies pass | Measured: 3 of 9 sample bodies compiled, 2 of those 3 behaved the same (BL) |

## 1. Data access

- **Context:** no open SQL Server support in SeaORM ([commercial edition](https://github.com/SeaQL/sea-orm)) or sqlx ([removed](https://github.com/launchbadge/sqlx)). The user's engine is not known.
- **Options:** (a) SQL text written at conversion time, run by thin drivers; (b) welds, one ORM for all four engines (BSD-3, small project); (c) SeaORM, leaving SQL Server out (breaks "every gap").
- **Decision:** (a). `sqlx` 0.9.1 for PostgreSQL and SQLite (MySQL later, not in the first release); `tiberius` 0.13.0 (MIT/Apache) for SQL Server; both behind one small `Db` module in the generated project. One SQL dialect per generated project, read from the source (`UseSqlServer`, `UseNpgsql`, ...). Where the source has more than one (the sample has SQLite and SQL Server), the user picks one; default is the source's default.
- **Reason:** plain SQL is readable, needs no ORM behaviour to be proven, and SQL captured from EF on the original app can be used as it is.
- **Generated code:**

```rust
pub async fn article_by_slug(db: &mut Tx<'_>, slug: &str) -> AppResult<Option<Article>> {
    db.fetch_optional(
        "SELECT ArticleId, Slug, Title FROM Articles WHERE Slug = @P1", // dialect of the project
        &[slug.into()],
    )
    .await
}
```

- **SQL comes from:** (1) rules for known LINQ operators; (2) SQL logged by the original app, if the user allows running it (D3); (3) the model, then refused if it holds DDL or builds text from values, and never "proven" without a row test. No `query!` macros: the build needs no database.
- **Consequences:** joins for `Include`, change tracking, global filters and converters are written out by us.
- **Spike B2s (before B2):** 10 real queries from the sample, written both as (a) and with welds, on SQLite and PostgreSQL (image already on this Mac) and SQL Server (D7). SQL Server and PostgreSQL are both first-class (D2). Must cover: transaction with rollback (no transaction API was seen in the tiberius README; `BEGIN TRAN` is assumed), `decimal(18,2)`, `datetime`, `datetime2`, `datetimeoffset`, paging, two-level `Include`, insert returning the id, unique violation code, TLS with `rustls` on macOS. Pass: same returned and written rows as EF. (a) wins a tie. If tiberius fails: `mssql-tds` 0.5.0 (MIT, Microsoft) behind the same module.

## 2. Providers

- **Rule:** offered only where the provider's own terms or documentation clearly allow it. Unclear means not offered until the provider confirms in writing.
- "Day one" below is the first release that has providers (Phase 2).

| You have | Day one | In plain words |
|---|---|---|
| Nothing | Yes | Graph, skeleton, rule-converted code, and a list of what is left |
| A local AI | Yes | Code stays on the Mac. See section 7 for how little a small model does |
| Your own API key | Yes (Anthropic and OpenAI-compatible first) | You pay the provider per use. Gemini free-tier keys: warned before upload, because Google uses that data ([terms](https://aistudio.google.com/docs/terms)) |
| Only a GitHub Copilot subscription | Yes, after spike M3 passes | Through GitHub's [Copilot SDK](https://docs.github.com/en/copilot/how-tos/copilot-sdk/auth/authenticate), which documents apps using a signed-in user's subscription. You install Copilot's own command-line tool |
| Only a ChatGPT subscription | No | OpenAI [documents plan use](https://developers.openai.com/cookbook/articles/sign-in-with-chatgpt) for open-source and locally run personal apps. We add it only after D6, after reading its terms and getting a client id. `codex exec` is not offered |
| Only a Claude subscription | No | Our app may not use it. An API key is billed separately. Or use the task pack |
| Only a Gemini subscription | No | Google [forbids](https://antigravity.google/docs/faq/) third-party use of its sign-in and using its tool as a model back end. An API key is separate. Or use the task pack |

- **Task pack (M5):** the app writes one file of tasks; you run your own assistant yourself, as you normally would; the app reads the replies back through the same filter and checks. The app never starts or signs in to that assistant. It is one manual step, so it is the fallback.
- **Local guard against hosted routes:** two separate code paths. `llm/guard.rs` stays as it is (loopback address only, `:cloud` and forwarded models refused). A new hosted client is a different type that can only be built with (1) a stored consent for this source project and provider, (2) a fixed list of HTTPS hosts (Azure: the user's `*.openai.azure.com` only), (3) a key from the Keychain. The local path can never reach the internet by a setting.
- SR allowed real runs with a **local model only**. Hosted routes need their own Karan review (in M2 done).
- **Spike M3:** the SDK built without the bundled tool, an empty allowed-tool list, a canary file and a canary command in the prompt. Pass: nothing read, run or sent to another host. The terms binding an app publisher were not found (UNVERIFIED): read them before release.

## 3. Translation method

- **Decision:** skeleton first (all types and signatures by rules), callees first (cycle groups, then topological order), one function per call, repair while errors or replay differences fall (section 12), long functions split at statements. Whole-project prompts are rejected: the published success used a hosted frontier model (BE Q1, ReCodeAgent).
- **Context per function** (from BL "what the model needed"): fields of every touched type with Rust names; constructor signatures; static fields; properties that became methods; exact call names including `r#`; crates and traits that exist; the error variants; one real usage of each dependency. The sent prompt is saved. A refusal message says what to change.
- **What published results mean for us:** "compiles" and "same behaviour" are far apart. AlphaTrans: 96.40% of fragments parse, 25.14% are validated equivalent, and 43.43% had no test ([paper](https://arxiv.org/html/2410.24117v5)). RustAssure: 89.8% compile, 69.9% of those equivalent (BE Q1, not re-opened). Ours: 4 of 20 compile, 2 of 4 equivalent. None is for C# to Rust on a web project.
- **Three numbers, always separate:** **compiles** (body is in the output and it builds), **accounted** (the tool finds the signs of every source statement in the body; section 19), **proven** (a behaviour check that passes reaches it). Manual = in scope and not compiling. Only proven is shown green.

### 3.1 The two wrong bodies the baseline found

| Case | Statement accounting | Literal and call cross-check | What the plan now does |
|---|---|---|---|
| `Product.match`: `Tags.ContainsKey` became ignore-case | **Misses it** | **Misses it** (both calls present) | Rules translate `ContainsKey` and `Contains(.., OrdinalIgnoreCase)`; drift check; value test |
| `Edit.ArticleData.TagList` getter: null became `[]` | **Misses it** | **Misses it** | Rule for a getter that returns a field; drift check (`unwrap_or_default`, no `??` in source); value test |

- **Drift check (new, S5):** a reply may use case folding, a null default (`unwrap_or*`), rounding, trimming, sorting or removing duplicates, error swallowing, or `as` casts only as often as the matching construct appears in that source statement. Case-insensitive comparison goes through one helper, so it can be counted. A mismatch is sent back once, then the function is "Needs review" naming the construct. It flags, so a false alarm costs a look, not a lost body.
- **Value tests (new, V3):** pure functions are run in the original .NET and in Rust on generated inputs (null, empty, mixed case, rounding edges). Needs the user's yes to run the old app (D3). Without it these functions stay unproven.
- Both cases become regression tests. That the rules and the check catch them is **UNVERIFIED until S1b and S5 are built**.

### 3.2 Move work from the model to rules

| Group (PLAN-V2 2.1) | Count | To rules | Left for the model |
|---|---|---|---|
| B, I: handlers and data helpers | 20 | known EF query and write operators | unusual queries and business logic |
| J: pure code | 8 | getters, in-memory collection operators, string comparison, decimal rounding | the rest |
| G: auth | 7 | JWT and known hash formats | unknown crypto |
| D, E, F, H, regex, mapper | 38 | already rules | custom predicates |

## 4. Graph helper for C#

- **Options:** tree-sitter plus convention links (constructor injection, `Send(request)` to handler, controller to route); or a compiler-based index (Roslyn, scip-dotnet).
- **Decision:** no compiler-based helper is needed to start. It is an **optional** upgrade when .NET is present. Every link says "certain" or "guessed".
- **Reason:** works with nothing installed. Restoring and building a project runs that project's build code, so the helper needs consent and the sandbox.
- **Spike S2:** hand-label the sample's calls. If any "certain" link is wrong, or under 90% are found, the helper moves into Phase 3 (still optional for the user). scip-dotnet's .NET 8 need is from BE, not re-opened.

## 5. Behaviour proof

- **Tools:** Hurl (Apache-2.0) for the RealWorld spec files; our own Rust replayer and database row comparison for recorded requests; `proptest` 1.12.0 and value tests for pure functions; `oasdiff` for contract shape. Not used: keploy (eBPF; macOS and SQL Server support unverified), diffy (licence not open).
- **Ladder per route:** builds, contract same, replay same, replay same with edge inputs. Compare database changes, not only responses. Anonymous and wrong-role calls must fail the same way. The repair loop never sees some of the acceptance tests (held out).
- **Spike V3:** plant 5 differences (field name, status, order, rounding, extra row). Pass: all 5 reported, and two runs of the original against itself report none.
- **Fixed rules for silent differences** (rules, each with a test; never left to a model):

| Area | Rule |
|---|---|
| JWT | Clock skew from source, else 300 s ([.NET](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/dev/src/Microsoft.IdentityModel.Tokens/TokenValidationParameters.cs)); `jsonwebtoken` default is 60 s. Turn `nbf` checking on (off by default). Copy issuer, audience, algorithms, required expiry, claim renaming (`MapInboundClaims`), header prefix (`Token` in the sample) |
| Body size | Request 30,000,000 bytes, multipart 134,217,728 ([docs](https://learn.microsoft.com/en-us/aspnet/core/mvc/models/file-uploads)); axum's default is 2 MB. Source settings win |
| Password hashes | ASP.NET Identity V2: `0x00`, salt, subkey, HMAC-SHA1, 1,000 rounds. V3: `0x01`, PRF, rounds, salt length (big-endian), salt, subkey; read PRF and rounds from the value ([source](https://github.com/dotnet/aspnetcore/blob/main/src/Identity/Extensions.Core/src/PasswordHasher.cs)). A project's own hasher is ported from its code |
| Text | Comparison kind, culture, `IsNullOrWhiteSpace`, trim exactly as written |
| Numbers and time | Rounding mode (.NET default is to even), decimal scale, integer width and overflow, time zone, `DateTimeKind`, environment inputs |
| Null | Null, missing and empty stay distinct |
| Data | No lazy loading or change tracking is assumed: loads and writes are explicit; global filters, converters, concurrency tokens written out |
| Lifetime and pipeline | Scoped services are built per request; validation and transaction behaviours become explicit layers in the same order; same error body |
| Cannot be carried over | ASP.NET protected cookies and sessions (users sign in again); SignalR (no maintained Rust server: stub). A shared Redis cache is checked for layout before use |

## 6. Angular to React

- **Options:** (a) Node sidecar using Angular's own compiler; (b) the Rust `oxc_angular_compiler` (experimental, seeking maintainers, not on crates.io); (c) both.
- **Decision:** (a) as the only template parser and graph source, with a pinned compiler for Angular 22 and 21 (compiler-cli 22 needs TypeScript 6.0.x). No Rust template parser in the first version.
- **Reason:** it is the reference for selectors, NgModules and scopes, and two parsers must be kept in step. The compiler API is [private](https://github.com/angular/angular/blob/main/contributing-docs/public-api-surface.md) and only command-line use of compiler-cli is covered, so versions are pinned and upgraded by test. If spike A0 fails, try (b) as a pinned git dependency.
- **Security:** we run our pinned compiler, never the one in the user's `node_modules`; the sidecar runs in the sandbox.
- **Without Node on the Mac:** Angular version, file list, a graph of classes, injected services, routes and HTTP calls joined to the API (read in Rust), and a message naming the Node versions needed (`^22.22.3`, `^24.15.0` or 26+ for Angular 22). No template links and no conversion. Without the project's `node_modules`, third-party widgets show as unknown.
- **Rules keyed to the version** read from the lock file: standalone default from 19, zoneless from 21, OnPush, fetch and inherited route params from 22 ([changelog](https://github.com/angular/angular/blob/main/CHANGELOG.md)). Older than 21: detected and said; upgrade a copy with Angular's own migrations first.
- **Lifecycle:** `ngOnInit` is not `useEffect([])`. A controller object is created once and its init runs before first render; effects only for after-view and destroy. Pass: parent and child hook logs equal in both apps with Strict Mode on.
- **Styles:** host element emitted as the same custom tag; per-component attribute scoping as Angular does it; `.scss` kept.
- **Forms:** Angular's form model (MIT) is ported into the small runtime. react-hook-form is dropped: a disabled field loses its value and skips rules there.
- **HTTP:** RxJS kept; client keeps cold requests, error shape, interceptor order and the automatic XSRF header.
- **PrimeNG:** never emit PrimeReact 11. Map to PrimeReact 10.9.9 (MIT) where a widget matches, else a named stub. Tell the user that PrimeNG 22 itself is not open source.

## 7. Model on a 32 GB Mac

- **Measured baseline:** `qwen3:8b`, 20 asked, 4 compiled, 2 same behaviour; repeat run identical ([BL](../research/baseline-qwen3-8b.md)).

| Why 16 ended as stubs | Count |
|---|---|
| Context only (field types, constructors, static fields, missing helpers or crate) | 5 |
| Model ability only (lost loop, Rust type handling) | 4 |
| Both | 5 |
| Refused as invalid Rust (keyword name, which is context; a `format!` typo, which is ability) | 2 |

- If every context-only case passed, at most about 9 of 20 would compile. That is a ceiling, not a forecast, and it says nothing about behaviour. Lost loops, decimal scale, null and case errors are not fixed by context.
- **Only a small local model, honestly:** you get the graph, the skeleton, the rule output, and a few small functions from the model, each to be checked. Today that is about 1 in 10 both compiling and right.
- **Decision (recommended setup):** rules first; local model as helper for small functions; everything it writes stays "Needs review" until proven. Re-measure the same 20 after S1b before judging the model. M4 benchmarks 30 functions (these 20 included): `qwen3:8b` (installed), Splash `Qwen4-35B` (installed; BE says its Q4 file is larger than 32 GB and swap was high), and **`Qwen3.8-27B`** (Apache-2.0, Q4 file 16.6 GB; the one new candidate; download, D10). The winner is chosen by compile and same-behaviour results with no swapping while the build check runs. Model and build check run one after the other. For more converted functions use an API key. Tiers: rules, then local, then a hosted frontier model for the failures only.

## 8. Sandbox and boundary (from SR)

- **Moved earlier (O2), because the tool now builds and runs the old app:** macOS sandbox around that run and the build check. Z0 extends it to the helpers before other users.
- **Scope of the sandbox:** around the build check and tests (no network, reads denied by default, no writes outside the project); dependency download split from the check; review of the rules writer. The sidecar and graph helper use the same sandbox. `sandbox-exec` is marked deprecated by Apple and works on this Mac today.
- **In S1 already:** refuse an output folder holding build files the tool did not write (SR finding N1).

## 9. Path only, and what is promised (row 2784)

- **Context:** the user wants to set a path and get a converted, building, running app. Nobody has shown 100% unattended (R3B 1, 3; R3A page one).
- **Options:** (a) promise 100% converted; (b) promise a running app that behaves as before, with a measured converted share; (c) promise only Rust code with stubs.
- **Decision:** (b). Flow, one-time questions and the five-rung ladder: PLAN-V2 section 3. No question or pause after the "Before we start" screen; the graph is shown, not confirmed.
- **Consequences:** every question the tool might ask must be found by preflight. A thing found late is skipped and reported, never asked.

## 10. Forwarding unproven routes to the old app

- **Options:** (a) forwarding in front, Rust serves proven routes only; (b) Rust serves every converted route, forwards only closed and stubbed ones; (c) no forwarding, 501.
- **Decision:** (a), plus a Rust-only build. (b) rejected: an unproven write route can damage real data while the user thinks the app is fine.
- **Security gate:** unchanged. It decides which Rust routes may open; "closed" now means "the old app answers", which applies its own checks. What could open a route is the front itself (the old app sees loopback instead of the real client), so forwarding is refused when access depends on address, host, forwarded headers, client certificate or Windows login. The gate still needs a security re-check (row 2779 found open routes; row 2780 fixes not re-reviewed), and replay with anonymous calls is a second barrier, not a proof.
- **Untrusted source:** building and running the old app runs its code. Locked box (O2) first, one consent, copies only. **Karan reviews O2 and O4** before use.
- **Consequences:** needs a buildable original; two runtimes; never counted as converted.

## 11. Replay oracle before bulk bodies

- **Decision:** V3 moves from Phase 4 to Phase 2, so B4 repairs against it. Reason: both wrong bodies in our baseline compiled; only a comparison finds that kind.
- **Consequences:** needs O2 and O3 first; more work before the first model bodies.

## 12. Repair loop and model tiers

- **Options:** (a) keep cap 2; (b) repeat while errors fall, budgeted; (c) no limit.
- **Decision:** (b): stop after 2 rounds without a fall, 8 rounds, or the token budget; then one stronger-model try; then stub. 8 and the budget are starting values, tuned at M4. The paper ablation behind "loops help" used another setup (R3B 1), so the gain is unmeasured for us.
- **Security:** the model gets no file access; the tool supplies declarations from the graph. The reply filter is unchanged.

## 13. Ranked changes from round 3

| Change | Verdict | Reason |
|---|---|---|
| B1 forwarding early | **Accept, changed** | Rust serves proven routes only (section 10); right after the skeleton |
| B2 replay oracle before bulk bodies | Accept | section 11 |
| B3 repair loop instead of cap 2 | Accept, changed | with stop rules and budget; "read other files" becomes "ask the tool for declarations" |
| B4 three model tiers | Accept | hosted only with consent and a limit |
| B5 preflight, sandbox before running the original | Accept | O1, O2 |
| B6 four numbers | Accept, changed | five rungs, adding "builds" separately from "has code" and "starts" |
| B7 10K+ project in every gate | Accept | results fall with size (R3B); needs a download (D12) |
| A1 record the original early | Accept | A1b |
| A2 ladder per route | Accept | same ladder; wrapped and stubbed never count |
| A3 wrapped fallback | **Spike only** | by route first, per component second (projection, DI, router limits, R3A 3). Wrapping the whole app in a React shell is rejected: 0% converted and no gain |
| A4 mock backend | Accept, changed | the real or converted backend first, a mock only without one; "proven against the mock" says so |
| A5 structured differences in repair | Accept | screenshots detect, differences repair |
| A6 cheat audit | Accept, for backends too | 30 benchmark runs passed checks without migrating (R3A) |
| A7 tiers, promise nothing for local | Accept | measure 30 components first |
| A: TypeScript 6 against 7 | Resolved | the helper has its own TypeScript 6.0.3; the output uses 7.x; wrapped screens are built by the old app's own toolchain as a separate bundle |

## 14. Python second

- **Decision:** right after C#, FastAPI, Flask, Django; steps P0 to P10. Parser in Rust (`tree-sitter-python`); no Python helper of our own: route schemas are read from the running app's OpenAPI document.
- **Types:** written, framework, database, seen at run time, model guess, else unknown and listed.
- **Consequences:** shared schema must not assume C# (S2, S4). Behaviour is easier to replay, types are harder. No Python-to-Rust rate exists to promise from.

## 15. Node helper for Angular against "the app is Rust"

| Option | Effect |
|---|---|
| **(a) Keep the small JavaScript helper (recommended)** | the app is Rust; one helper, run as a separate process, only for Angular. C# and Python need no Node. The user needs Node for Angular, which building the old and new front end needs anyway |
| (b) Rust `oxc_angular_compiler` | no helper; experimental, seeking maintainers, not on crates.io. Node is still needed to build both front ends |
| (c) Our own Rust template parser | all ours; large work, drifts from each Angular release |
| (d) JavaScript engine inside the app | no Node for parsing; large new dependency, untried with this compiler |

- **Decision:** (a), open for Dipesh (D11). Honest effect: CodeConverter is then not 100% Rust source.

## 16. Parked languages

Java, TypeScript/Node, Go and PHP are parked by the owner's scope (C#, Python; Angular to React stays). No steps, downloads or design work; detection says "not supported". The graph stays language neutral, so adding one later is a new reader, not a rewrite.

## 17. Approved by the owner, 2026-12-23 (each the recommended option)

| ID | Approved | What it does not cover |
|---|---|---|
| D0 | "No database migration" means same database, schema and data; only the code is converted | |
| D3 | The tool may build and run the old app, in the locked box, on a copy of the data | A product decision. Each end user is still asked "May we build and run your old app" (default No); karan-security still reviews the locked box and the forwarder (O2, O4) before use |
| D13 | The old app may stay behind until a route is proven, and a Rust-only build is also given | |
| D14 | Python order: FastAPI, then Flask, then Django | |
| D2 (answered) | Owner's words: "our APIs use SQL Server, PostgreSQL, NoSQL is depended". Read as: both SQL engines are used and first-class; NoSQL in some projects, engine not named | No NoSQL engine chosen by him (D15); no download |

Still open (PLAN-V2 section 14): D4 to D12 and D15. Of the section 13 downloads only the `CleanArchitecture` test project is approved.

## 18. NoSQL

- **Context:** used in some of the owner's projects, engine not named (D2). Table and drivers: PLAN-V2 4.2.
- **Options:** (a) MongoDB and Redis first, others when a project needs them; (b) every engine at once; (c) no NoSQL, always the old app.
- **Decision:** (a). Both have a maintained Rust driver and a test image already on this Mac; (b) is much work for engines nobody has named; (c) leaves routes unconverted for good. The order is judgement, not usage data.
- **Rule:** an unsupported engine is reported and its routes stay on the old app. Never translated to another engine.
- **Graph:** no new node kind. `table` plus facts `store` and `family`.
- **SQL Server on Apple silicon:** Microsoft states emulation is not tested or supported ([quickstart](https://learn.microsoft.com/en-us/sql/linux/quickstart-install-connect-docker), opened 2026-12-23). Azure SQL Edge is retired (search summary, not opened) and is not used.
- **Checked 2026-12-23:** driver versions and licences in the crates.io registry; MongoDB server [SSPL](https://www.mongodb.com/legal/licensing/community-edition); Redis [licences](https://redis.io/legal/licenses/); Valkey BSD-3 (its `COPYING`). Not checked: driver behaviour, server compatibility matrices, data-format fidelity.

## 19. The model is not asked for a statement map (S5b, row 2816)

- **Decided by** Mira (coordinator), 2026-12-23.
- **Context:** S5 asked the model which output lines carry each statement. `qwen3:8b` wrote `lines: [n]` for statement `n` whatever the code said; three of four flags on compiled bodies were false ([run](../research/s5-qwen3-8b.md)). Asking also cost compiling bodies.
- **Options:** (a) reply is code only, the tool judges coverage; (b) keep the map and check it; (c) a second model call to map.
- **Decision:** (a), `0ad36a2`.
- **"Accounted" now:** matched, missing or cannot tell per statement, from calls, literals, returns, throws, writes, loops and branches read as text; accounted only when all are matched.
- **Consequences:** weaker than a true map: order, conditions and values are not checked, and a sign can be in the body for the wrong reason. More "cannot tell". Only replay shows behaviour. The same 20 functions still have to be re-run and written.

## 20. Building and held-out projects

- **Context:** the sample read well (93% of calls found) and the second project badly (41%). Tuning on a gate project makes it a poor judge.
- **Options:** (a) one large project held out, others for building; (b) tune on all, rotate new ones per gate; (c) only the owner's projects.
- **Decision:** (a), PLAN-V2 11.1; choice in D12, not approved. (b) needs a download per gate; (c) waits for D5.
- **Consequences:** defects seen only in the held-out project are reproduced as fixtures before a fix.

## 21. Causes the gate found, and route blockers

- **Decision:** PLAN-V2 6.1 and 3.4. A route with an unhandled access check, save hook or event is blocked from "Rust" and "proven". Reason: an access check inside a pipeline behaviour is invisible on the route (opening it exposes data), and a lost save hook drops audit columns or events with no error.
- **ASP.NET Identity sign-in stays on the old app:** porting its token protection is not planned (limit not verified).
- **Targets:** per project; only the sample keeps numbers, as a hypothesis (PLAN-V2 11).


## 22. Approvals of 2026-12-23: Phase 2, Phase 3 start, the window

- **Approved by Dipesh:** Phase 2; the first Phase 3 steps (B0, B1); the window with look A (Guided, `docs/design/app-window-v2.html`); the four window crates `eframe`, `egui`, `egui_extras` 0.38.1 and `rfd` 0.18.0 with the crates they pull in; the normal NuGet packages for the test apps.
- **Limit:** the NuGet packages are used only after karan-security confirms the locked box.
- **Fonts:** none is bundled. The window reads the computer's own font files, because egui's default fonts carry licences (OFL-1.1, Ubuntu-font-1.0) that `deny.toml` does not allow.
- **Consequence:** text looks a little different on each system; on a computer with none of the known fonts the window says so and stops.

## 23. Data spike B2s: result (row 2900, 2026-12-23)

- **Decision:** (a) stands. SQL text with `sqlx` 0.9.1 (PostgreSQL, SQLite) and `tiberius` 0.13.0 (SQL Server). welds is dropped: same results only with workarounds, and its `save()` writes every column, which overwrote another session's change.
- **Measured:** ten queries, same returned and stored rows as EF for both ways on SQLite and PostgreSQL 16.16 (`spikes/b2s/run.sh`, `spikes/b2s/evidence/`).
- **SQL Server: not run.** The code compiles; SQL text compared by reading. Nothing on SQL Server is proven until D7.
- **Corrects section 1:** `tiberius` has a transaction API; `BEGIN TRAN` is not needed. `bb8-tiberius` returns a connection with an open transaction to the pool, so the `Db` module must discard it.
- **Rules for B2:** one `Session` type for with and without a transaction; `UPDATE` changed columns only; SQLite values in EF's text forms with an `EF_DECIMAL` collation; on SQL Server cast parameters for `datetime` and `varchar` columns; translate .NET connection strings.
- **Detail:** internal report, row 2900 (table, stubs, order of work, counts).

## 24. Order of inserts that differ only in a string key (row 2920, Mira, 2026-12-24)

- **Fact:** EF Core sorts such inserts by the current culture (row 2942). We cannot copy that order exactly.
- **Decision:** they may be written in ordinal order, only when all of this is proven: same table and state; no database-generated value on them; no trigger or save hook that sees the order; all in one transaction. **Reason:** the saved rows are the same; the order in which a later read without ORDER BY returns them may differ on PostgreSQL (mixed case, accents, signs, or a culture that moves letters, e.g. da-DK; row 2986). Kept: neither program asks for an order there and PostgreSQL promises none. Each function that saves this way is named in REPORT.md (BE-W023).
- **Otherwise:** the handler is refused at conversion time, never at run time after something was saved.
- **Deletes (row 2920, Mira):** the same conditions cover deletes of one table that differ only in a string key. Evidence (row 2986, sections 7 and 8): same rows, same later read order and same result when one row is gone. Two facts differ: with two or more rows gone the list of entries of the concurrency exception can differ, so a handler that reads `ex.Entries` is refused; and on PostgreSQL another writer that locks the same rows in a different order (the old .NET app running beside the new one) can deadlock with us: the database then ends one of the two with an error and nothing is half saved.
- **Status:** built for inserts (`save_ordinal`, article create). For deletes the tracker writes them; no translator asks for it yet.
- **Proposal for prabhat-database (`spikes/b2wo`, not edited):** the string-key cases compare table rows and returned value; a difference in statement order is reported as its own count, not as "different". Cases and expected results stay as they are.

## 25. A solution with several programs becomes one app (row 2997, 2026-12-24)

- **Fact:** each program of a solution is its own process with its own middleware, access rules, port and settings; the writer, the report, the runner and the window hold one app per output folder.
- **Decision:** one Rust app, for the program with the most routes that are not pages; the others are named in the report as not converted and their routes stay closed (rule 2.13k). **Reason:** one app for two programs would give the routes of one the middleware, CORS, hosts or login of the other, or make every route wait for both.
- **Not chosen:** one folder per web API program. It is the better answer for two APIs, but changes the output folder, REPORT.md, the runner and the window.
- **Next step:** one output per program (`out/<program>/`), the library code written once per app; the CLI and the window get the program as a choice (`--old-app` already names one).
- **Otherwise:** programs that cannot be told apart, or source that may travel without a `ProjectReference`: judged as one, as before.

## 26. Saving is on for SQLite and PostgreSQL (row 3018, karan-security rows 3005 and 3019, 2026-12-24)

- **Decision:** `KARAN_REVIEWED_SAVING = true`; a write opens only when the database of the project is one of `OPEN_DIALECTS` (SQLite, PostgreSQL). **Reason:** SQLite writes were judged live (b2live, rw2966, b2wo), PostgreSQL ones against EF (rw2966, b2wo); SQL Server saves have never run.
- **Next:** SQL Server joins after `spikes/b2sql/all.sh` passes and the two questions of `row-3004.md` are answered.
- **Condition for use:** an app reachable from outside its computer sits behind a proxy with timeouts and a connection limit (L3).

## 27. Paging without an order (row 3039, Mira, 2026-12-24)

- **Decision:** `Skip`/`Take` without `OrderBy` convert, since EF sends the same unordered statement. **Reason:** the same rows as the old app, chosen by the engine as before. Each function is named in REPORT.md (BE-W024).
