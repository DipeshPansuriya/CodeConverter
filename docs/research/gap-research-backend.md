# Gap research, backend converter (C# first)

Author: Neha. Ledger row "CodeConverter deep research A". All pages opened 2026-12-23. Research only: the designer (Mahesh) decides.
Answer first: published systems reach 65 to 99% "compiles" but far less "behaves the same"; we should plan for graph order + compiling skeleton + per-function context + tests, treat SQL Server and EF Core as the main risk, and not rely on any subscription route that the provider's terms forbid.

Tags: **[M]** measured in a paper (not re-run by us). **[D]** official documentation or source. **[V]** vendor claim. **[O]** my opinion or inference. **UNVERIFIED** = not confirmed. [n] = source list at the end. The earlier market scan is not repeated here.

## Ten findings that should change the design

| # | Finding | What to do | Confidence | Test ourselves |
|---|---|---|---|---|
| 1 | "Compiles" is a weak measure. AlphaTrans: 96.4% of fragments parse, 25.14% functionally equivalent [1]. Anthropic: about 98% of tests passed while about 24% of replayed inputs matched [84]. GitHub: every known regression compiled [85]. | Keep two separate numbers on screen: "builds" and "proven same". Green only with a passing behaviour check. [O] | High | Count, on the sample, how many "built" functions fail a request replay |
| 2 | Translate callees first, on a compiling skeleton, one unit at a time, compile after each. Used by AlphaTrans, Syzygy, EvoC2Rust, His2Trans [1][3][4][5]. None isolates the gain for C#. | Graph order + skeleton with real signatures for all types first. Break cycles explicitly. [O] | High that it is common practice; low on size of gain | A/B on the sample: file order vs callee-first |
| 3 | Context from dependencies matters most. K-Trans: dependency usage examples helped most [6]. ReCodeAgent: 99.4% compile, 86.5% tests pass, 118 projects (avg 1,975 LoC), with Claude 4.5 Sonnet, not a local model [7]. | Prompt each function with the translated signatures and one real usage of each dependency. [O] | Medium | With and without usage examples, same model |
| 4 | Small open models are far weaker on real code with context: Qwen2.5-Coder-32B 34.4% first try, 38.9% after self-repair; DeepSeek-R1 51.5/62.1 (RustRepoTrans, C/Java/Python to Rust) [8]. No measurement exists for our two models or for C#. | Do not promise "manual work is the exception" on local models before we measure. Grow rules for the common shapes. [O] | Medium | 30 real functions per model: compile %, behaviour % |
| 5 | SQL Server has no open-source ORM from SeaQL or sqlx: SeaORM's SQL Server edition is a closed-beta commercial product [9][10]; sqlx removed MSSQL [11]. Open drivers exist: tiberius 0.13.0, microsoft/mssql-rs, mssql-client [12][13][14]; open ORM with MSSQL: welds 0.5.5 [15]. | Do not plan sea-orm for SQL Server. Pick driver + thin SQL layer (or welds) behind our own trait. sea-orm/sqlx stay for PostgreSQL, MySQL, SQLite. | High | Spike: 10 real EF queries on SQL Server with tiberius and welds, incl. transaction, decimal, datetime, paging, Include |
| 6 | No open tool proves a LINQ to Rust translation equal. EF can print its SQL (`ToQueryString`, debugging only) [16]. | Where the user has .NET, capture the SQL EF really sends and feed it to the converter; compare rows old vs new. Without it, mark data functions "not proven". [O] | Medium | Capture SQL from the sample and diff result rows |
| 7 | Defaults differ silently: JWT clock skew 300 s vs jsonwebtoken 60 s [17][18]; request body 30,000,000 bytes (Kestrel) and 128 MB multipart vs axum 2 MB [19][20]; password hash iterations and PRF are stored inside the ASP.NET Identity blob [21]. | Make these fixed rules with explicit values, not LLM work. Port the Identity verifier (no crate found). | High | Log in to an old user with the new API; upload a 5 MB file |
| 8 | Subscriptions: clearly sanctioned inside a third-party app are only Sign in with ChatGPT (open-source and local apps) [30][31] and Copilot SDK [38][39]. Anthropic forbids Claude.ai login in our app [26]; Google forbids using Gemini/Antigravity credentials directly, and using its CLI as a "raw model proxy" [34][35], which is what a per-function converter does. | Providers: (a) API key, (b) Copilot SDK, (c) ChatGPT plan if we are open-source, (d) Claude Code CLI only after Anthropic confirms, never Antigravity. [O] | High on the prohibitions; medium on CLI routes | Ask Anthropic and OpenAI in writing before shipping a CLI route |
| 9 | Hosted cost is small for 130 functions (about $0.2 to $4) and moderate for 5,000 (about $8 to $150), under my assumptions (section 2b.4). | Show an estimate and a spend cap before starting; cache by function; offer batch. | Medium-low (assumptions) | Meter a real run |
| 10 | Graphs: stack-graphs is archived and has no C# [45]; real C# symbol resolution needs Roslyn/.NET (scip-dotnet asks for .NET 8) [46]. | Two levels: tree-sitter + convention edges (DI registration, MediatR request to handler) by default; Roslyn/SCIP when .NET is found. Show edges as "certain" or "guessed"; show clusters and one neighbourhood at a time, not the whole graph (Q6). [O] | High on the facts; accuracy gap UNVERIFIED | Compare tree-sitter edges with scip-dotnet edges on the sample |

Contradicts the present plan (PLAN.md): section 4 "sea-orm for ORM code plus sqlx for raw SQL" does not work for SQL Server; section 3.5 "local LLM, loopback only, remote refused" conflicts with the new hosted-provider requirement; CONVERSION_RULES "X: no LLM call" keeps the main 86% out of reach until EF, DI, config rules exist.

---

## Q1. What works for whole-project translation

| System | Pair, size | Model | Measured result (what it measured) | Left unsolved |
|---|---|---|---|---|
| AlphaTrans [1] | Java to Python, 10 projects, 8,575 methods | DeepSeek-Coder-33B (GPT-4o ablation) | [M] 96.4% syntax OK; 27.03% runtime validated; 25.14% equivalent; 34 h per project | 43% of method fragments had no covering test; developers needed 20.1 h more on 4 projects |
| Oxidizer [2] | Go to Rust, up to 6,600 LoC, 369 functions | LLM + feature-mapping rules | [M] avg 73% of functions validated for input/output equivalence | Features with no direct mapping; repair loops |
| Syzygy [3] | C to safe Rust, Zopfli ~3,000 LoC, 98 functions | o1 | [M] equivalence suite passed after one repair; per-function compile/exec pass avg >75%, long tail <20%; about $2,500 | Logic changed by "simplification", dropped parts in long functions, structs set by hand |
| EvoC2Rust [4] | C to Rust, benchmarks + 6 industrial projects | several | [M] +17.24% syntax, +14.32% semantic accuracy over best LLM baseline (skeleton, then fill, then repair) | C only |
| His2Trans [5] | C to Rust, 10 OpenHarmony modules, 8 C projects | agentic | [M] 100% incremental compile; 94.92% and 100% test pass | C only; test coverage not checked by me |
| ReCodeAgent [7] | 118 projects (C/Go to Rust, Java to Python, Python to JS), avg 1,975 LoC, 43 units | Claude 4.5 Sonnet | [M] 99.4% compile, 86.5% tests pass, avg $15.3 | Hosted frontier model; no C# source; paper reports multi-agent beat single agent (tests -40.4% without it) |
| RustAssure [50] | C to Rust, 5 libraries | LLM | [M] 89.8% compile; 69.9% of those equivalent (symbolic) | Rest not equivalent |
| SafeTrans [51] | C to Rust, 2,653 programs | GPT-4o best | [M] repair raised success 54% to 80% | Small programs |
| VERT [52] | many to Rust, 1,394 small programs | Claude-2 | [M] with oracle + regenerate: property tests 31% to 54%, bounded model check 1% to 42% | Needs a WebAssembly oracle; not for web apps |
| SACTOR [53] | C to Rust | several | [M] CRust-Bench sample 85% unsafe-style, 52% idiomatic success | Idiomatic step loses much |
| CRUST-Bench [54] | 100 C repositories | o1 best | [M] 15 of 100 solved in one shot | Whole-repo one-shot fails |

What the evidence supports:
- **Order:** callee-first after removing cycle back-edges [1]; dependency order with per-step checking [3].
- **Skeleton first:** [4][5]; also Java to C# skeleton work (market scan).
- **Context:** repository context lowers scores sharply compared with isolated functions (RustRepoTrans reports DeepSeek-R1 51.5% with context) [8]; dependency usage examples help most [6]; K-Trans +19.4%/+40.2% relative pass@1 [6].
- **Compiler repair:** +4.5 to +13 points in one benchmark [8]; 92.3% of that benchmark's failures were compile errors (top: method not found, unresolved name, type mismatch), 73.9% of causes were source/target difference misunderstandings [8]. So signatures in context and type-mapping rules attack the biggest class. [O]
- **Test-guided repair:** strongest where tests exist; weak assertions inflate pass rates [7 citing 1].
- **Line or statement mapping source to target:** I found no system that reports a measured gain from it. UNVERIFIED as a technique; useful for review UI only. [O]
- **Not measured anywhere I found:** C# to Rust on a web project; ASP.NET; EF Core; DI containers.

## Q2. Models for a 32 GB Mac

Weights (GGUF Q4_K_M, from Hugging Face file listing) [22]; licence from the model card [23].

| Model | Licence | Q4 size | Note |
|---|---|---|---|
| Qwen4-35B-A3B (ours, in Splash) | Apache-2.0 | 35.2 GB (Unsloth UD-Q4_K_M) | **Larger than 32 GB RAM**; card says 35B with 3B active plus 20B n-gram table [24]. Vendor scores only; none for translation |
| qwen3:8b (ours, Ollama) | Apache-2.0 | 5.2 GB installed | Old (2025-04); no translation score found |
| Qwen3.6-27B | Apache-2.0 | 16.8 GB | Candidate |
| Qwen3.8-27B | Apache-2.0 | 16.6 GB | Candidate, newest 27B I found |
| GLM-4.7-Flash | MIT | 18.3 GB | Candidate |
| gemma-4-31B-it | Apache-2.0 | 18.3 GB | Candidate |
| gpt-oss-20b | Apache-2.0 | 11.6 GB | Candidate, small |
| Qwen3.5-9B / 4B | Apache-2.0 | 5.7 / 2.7 GB | Small fallback |

- Size on disk is not runtime memory: add context cache and the OS. 16 to 19 GB models leave room for `cargo check`; 35 GB does not. [O]
- **None of these has a published C#/Java/Python/TypeScript to Rust result that I found. UNVERIFIED which is best.** Run our own 30-function bench.
- Measured gains from techniques: self-repair +4.5 pts for a 32B coder [8]; repair loop 54% to 80% (C, GPT-4o) [51]; regenerate until verified 31% to 54% [52]; retrieval/usage examples: largest of three knowledge types [6]; compile-and-repair tripled success for light non-thinking local models, thinking models fell 31% (cited in market scan, not re-opened).
- Several attempts help only when something can judge them (compiler, tests). [O]

## Q2b. Hosted providers and subscriptions

This changes the earlier constraint: local is one option. Legal reading below is mine, not legal advice.

### 2b.1 What a third-party desktop app may use

| Provider | API key, billed by use | Subscription via provider's own CLI/SDK the user installed | "Sign in" with the subscription inside our app |
|---|---|---|---|
| Anthropic | Allowed. Commercial Terms [25] | **Allowed with conditions, automation point unclear.** Each user signs in to the unmodified Claude Code binary; we may not restrict its sign-in methods, resell or intermediate; running Claude Code in a product requires agreeing to Commercial Terms [26]. Support says `claude -p` and third-party app usage draw on plan limits for now [27] (article dated 2026-10-30, pause note 2026-06-15). Consumer Terms (2025-10-08) bar automated access "unless ... explicitly permit[ted]" [28] | **Forbidden:** "does not permit third-party developers to offer Claude.ai login ... or to route requests through Free, Pro, or Max plan credentials" [26] |
| OpenAI | Allowed | **Unclear.** `codex exec` is the official non-interactive mode and reuses the saved login [29]. Terms (2026-01-01) bar "automatically or programmatically extract[ing] data or Output" from the services and sharing credentials [32]; no page I opened says a third-party app may drive Codex on a plan | **Allowed for open-source and locally run personal apps**, Plus/Pro, through Sign in with ChatGPT; paid or remote apps need a waitlist [30][31]. Closed-source free local app: unclear |
| Google | Allowed. Note: apps offered to users in EEA, UK, Switzerland must use Paid services; 18+; business use [33] | Gemini CLI consumer plans moved to Antigravity CLI on 2026-06-18 [34]. `agy -p` from another harness is allowed, **but not as "a raw model proxy for an external agent loop or inference backend"** [35][36]. Our use looks like that: treat as **forbidden** [O] | **Forbidden:** using Antigravity or Gemini CLI OAuth credentials in third-party software [34][35]. (FAQ notes participating partner apps for Ultra plans [35]; we are not one) |
| GitHub Copilot | BYOK inside the SDK | **Allowed:** Copilot SDK (MIT, Rust crate `copilot-sdk` 2.0.16) uses the signed-in `copilot` CLI user; needs a subscription; each prompt counts against it [38] | **Allowed:** SDK documents OAuth GitHub App user tokens [38]. Which GitHub terms bind our app as publisher: not checked (UNVERIFIED) |
| Mistral | Allowed for business customers; API excluded from consumer terms (2026-10-12) [41] | **Forbidden without written authorisation** to "integrate or combine Vibe with your own products you offer to third-parties" (Commercial Terms 2026-09-25, my reading of that page) [40]. Does not clearly cover a user running their own copy: unclear | No documented route: do not build |
| OpenRouter | Allowed; OAuth PKCE gives the user's own key to a desktop app, localhost callback supported [42]; no reselling (terms 2026-08-31) [43] | none | same OAuth route (pay per use, not a subscription) |
| Azure OpenAI / Foundry | Allowed with the user's own Azure resource [49] | none | Entra sign-in is possible in Azure generally; not checked (UNVERIFIED) |
| AWS Bedrock | Allowed with the user's own AWS credentials [57] | none | none found |

Unless we have written permission, the app must not: capture or reuse any OAuth token or cookie, read CLI credential files, imitate a provider client, or offer "log in with Claude/Google".

### 2b.2 Command-line routes

| | Claude Code | Codex | Copilot | Antigravity (not recommended) | Mistral Vibe |
|---|---|---|---|---|---|
| Non-interactive | `-p` [44] | `codex exec` [29] | `-p` [39] | `-p` [36] | `--prompt` [37] |
| JSON / schema | `--output-format json`, `--json-schema` [44] | `--json`, `--output-schema` [29] | `json` output seen only for `workflow run`; schema UNVERIFIED | `json`, `--json-schema` [36] | `--output json`, no schema seen [37] |
| Tools and files off | `--tools ""`, deny `mcp__*`, `--strict-mcp-config`, `--safe-mode` [47]. Do not use `--bare`: it ignores the subscription login [44] | **No full off switch documented**; read-only sandbox, `--ignore-user-config`, `--ignore-rules`, `--ephemeral` [29] | SDK can restrict tools [38]; exact option UNVERIFIED; default is all tools | permissions and sandbox only; no full off switch found [36] | `--enabled-tools` allow-list [37] |
| Limit signal | `is_error: true` (subtype still "success"); `api_retry` event with `error: rate_limit` and, optionally, `usage_limit.resets_at` [44] | `turn.failed` / `error` events [29]; limit code UNVERIFIED | "limit error", wording not published [55] | `agy usage --json` [36] | exit 3 = stopped, limit or refusal [37] |
| Installed / signed in, no credential reading | `claude auth status`: JSON, exit 0/1, `authMethod` [47] | `codex login status`, exit 0 when signed in [48] | no status command found (UNVERIFIED) | `agy login --status`, exit 0/1 [36] | none found |

Numeric subscription quotas are not published in the pages opened: a 5,000-function run must pause and resume on limit, not fail. [O] Run CLIs from an empty temporary folder, pass source by stdin, because `claude -p` without safe options runs hooks and MCP servers of the project folder [44].

### 2b.3 API routes

| Provider | Structured output | Cache / batch (per 1M tokens) | Rate limits | Retention and training |
|---|---|---|---|---|
| Anthropic | JSON schema; on models after Claude 5.5 output might not match, validate [58] | Sonnet 5.6 $2 in, $0.10 cache read, $10 out; Haiku 5.5 $0.10/$0.01/$0.50 (≤100k); batch -50% [59] | Start tier Sonnet 5.6: 4,000 req, 2M in, 400k out per minute; cached input not counted; 429 + `retry-after`; spend cap 429 without it [60] | Deleted within 30 days (exceptions) [61]; ZDR by agreement. Consumer plans train unless opted out [28] |
| OpenAI | Strict JSON schema [62] | gpt-6.2-sol $2/$0.10/$10; gpt-6-luna $0.10/$0.01/$0.50; batch -50% [63] | tiered; numbers not checked (UNVERIFIED) | API not used for training unless opted in; abuse logs up to 30 days; ZDR on approval [64] |
| Gemini | JSON schema subset [65] | 3.8 Flash $0.75/$3.75 through 2026, $1.50/$7.50 from 2027; cache $0.15 from 2027; batch -50% [66] | per project, tiers; 429 `RESOURCE_EXHAUSTED` [67] | **Free tier data is used to improve products and may be human-read**; paid is not [33][66] |
| Mistral | documented (not opened) UNVERIFIED | Large 4 $0.70/$0.07/$2.10; batch discount not confirmed [68] | not checked | Commercial: no training except opt-in, feedback, preview models [40] |
| OpenRouter | depends on model (UNVERIFIED) | pass-through | not checked | model providers may train; OpenRouter opts out "where possible" [43] |
| Azure | not checked | not checked | not checked | prompts not shared with OpenAI, not used to train; abuse review possible [49] |
| Bedrock | Anthropic models: yes [58] | not checked | not checked | not shared with model providers; retention modes `none`/`default`/`aws_review`; some models keep 30 days [57] |

For a code converter: block free-tier Gemini keys or warn loudly, and show the retention line of the chosen provider before the first upload. Secret masking (already planned) must run for every hosted provider. [O]

### 2b.4 Quality and cost, hosted vs local

- Measured, same benchmark [8]: Claude 3.5 Sonnet 43.5% first try, 56.5% after self-repair; DeepSeek-R1 51.5/62.1; DeepSeek-V3 50.1/58.7; Qwen2.5-Coder-32B 34.4/38.9. These are old models. Current hosted models on C#/Java/TS to Rust: **no measurement found**.
- [7]: Claude 4.5 Sonnet reached 86.5% test pass on repository translation (other language pairs).

Token estimate. **Assumptions, not measurements:** 2 calls per function (draft + one repair); per call 2,000 cached prompt tokens, 3,500 new input tokens (context + source), 800 output tokens; no reasoning tokens (reasoning can multiply output cost several times); Claude 4.7+ tokenizer counts about 30% more [59] and is not added; cache-write surcharge ignored; prices of 2027 for Gemini.

| Project | Calls | New input / cached / output | Sonnet 5.6 or gpt-6.2-sol | Gemini 3.8 Flash | Mistral Large 4 | Haiku 5.5 or gpt-6-luna |
|---|---|---|---|---|---|---|
| 130 functions | 260 | 0.91M / 0.52M / 0.21M | $3.95 | $3.00 | $1.11 | $0.20 |
| 5,000 functions | 10,000 | 35M / 20M / 8M | $152 | $116 | $43 | $7.70 |

Batch halves these where offered. Local cost is time: at an assumed 30 to 60 s per call, 10,000 calls is 83 to 167 hours (UNVERIFIED; measure).

### 2b.5 User with no AI

- Rules only today: our own result, 86% of functions stubbed on the sample. No published rules-only measurement for C# to Rust. Rules-only tools for other languages give narrow or unsafe output (market scan: c2rust, py2many).
- [O] Rules can honestly deliver: project layout, types/DTOs, enums, routes, simple bodies, and with more rule work the frequent EF/DI/MediatR shapes. Keep "no AI" as a supported mode that outputs a compiling skeleton plus a task list.
- Small model: technically realistic as an **optional download**, not bundled (llama.cpp is MIT (not re-checked)): Qwen3.5-4B 2.7 GB or 9B 5.7 GB, Apache-2.0 [22][23]. Quality expectation is low: an 8B Llama scored about 13% in [8]; no number for Qwen3.5 small. Test before offering.

## Q3. Call and type graphs

- tree-sitter gives syntax, not meaning. In C#, overloads, extension methods, partial classes, inheritance, interface dispatch, DI and MediatR `Send(request)` cannot be resolved by syntax alone. [O] No peer-reviewed tree-sitter-vs-compiler accuracy study found (UNVERIFIED).
- stack-graphs: repository **archived** (last push 2025-09-09); language rules only for Java, JavaScript, Python, TypeScript [45]. Do not build on it.
- SCIP is the common index format (Apache-2.0); Rust crate `scip` 0.10.0 [69].

| Language | Better-than-syntax option | Licence, last push | User must have |
|---|---|---|---|
| C# | scip-dotnet v0.2.14; Roslyn; csharp-language-server | Apache-2.0 / MIT / MIT; all pushed Dec 2026 [46][70] | .NET SDK (scip-dotnet README: .NET 8), restorable project |
| Python | ty (Rust); pyright; scip-python | MIT; pyright and scip-python licence not auto-detected, check [71] | ty: one binary; others Node; installed packages help |
| Java | scip-java v0.14.2; Eclipse JDT LS | Apache-2.0; EPL-2.0 [72] | JDK and a working build |
| TypeScript/Node | scip-typescript | Apache-2.0 [73] | Node, `node_modules` |
| Go | gopls / golang.org/x/tools; scip-go v0.2.10 | BSD-3; Apache-2.0 [74] | Go toolchain |
| PHP | phpactor; scip-php | MIT; MIT (last push 2026-07) [75] | PHP, Composer |

[O] Design: our own tree-sitter graph is the default (no installs); add convention edges (constructor injection from registrations, `IRequest<T>` to handler, controller to route); upgrade with a SCIP index when the toolchain exists; show every edge's certainty.

## Q4. Rust counterparts

Versions, licences, release dates from crates.io [76].

| .NET | Rust | Version, licence, date | Same behaviour? Known gaps |
|---|---|---|---|
| EF Core on PostgreSQL/MySQL/SQLite | sea-orm; sqlx | 2.0.4 MIT/Apache 2026-09-27; 0.9.1 MIT/Apache 2026-11-18 | No equivalence evidence. No change tracking like EF `SaveChanges`, no lazy loading; global filters, value converters, concurrency tokens must be written by hand [O]. `sqlx::query!` needs a live database or offline cache at build [11] |
| EF Core on SQL Server | tiberius + bb8/deadpool; microsoft `mssql-rs`/`mssql-tds`; `mssql-client`; welds (ORM) | 0.13.0 MIT/Apache 2026-09-25; MIT, mssql-tds 0.5.0 2026-11; 0.20.2 MIT/Apache 2026-07; 0.5.5 BSD-3 2026-12-19 | See below |
| DI container | plain `AppState` struct with `Arc<dyn Trait>`; shaku, dill | 0.6.4, 0.18.0 MIT/Apache | [O] Scoped lifetime (per request DbContext/unit of work) has no free equivalent: build per request explicitly |
| MediatR | direct function call; no crate worth using (mediator-rs: 2 downloads in 90 days) | n/a | Pipeline behaviours (validation, transaction, logging) must become explicit wrappers [O] |
| FluentValidation | validator; garde | 0.21.0 MIT; 0.23.0 MIT/Apache | Error body shape and messages differ; async DB rules by hand [O] |
| AutoMapper | `From` impls, or o2o | o2o 0.5.5 MIT/Apache (`automapper` crate is a 0.0.2 stub) | Convention mapping must be generated explicitly |
| Identity password hashes | own code over `pbkdf2` 0.13.0 + `sha1`/`sha2` | MIT/Apache | Source [21]: V2 = 0x00, salt, subkey, HMAC-SHA1, 1,000 iterations; V3 = 0x01, prf, iteration count, salt length (u32 big-endian), salt, subkey. Read prf and count from the blob. No Rust crate found |
| JWT bearer | jsonwebtoken (or openidconnect 4.1.0 for OIDC discovery) | 12.0.0 MIT 2026-11-13 | Leeway 60 s default [18] vs 300 s [17]; .NET remaps inbound claim names (`MapInboundClaims`) [77]; issuer/audience settings must be copied. ASP.NET cookie auth (Data Protection) cannot be assumed readable (UNVERIFIED) |
| Sessions, cookie login | tower-sessions 0.15.0, axum-login 0.19.0 | MIT | Existing sessions will not carry over [O] |
| Hosted services, jobs | `tokio::spawn` + shutdown signal; tokio-cron-scheduler 0.15.1; apalis 1.5.0 | MIT/Apache | [O] Start/stop order and unhandled-exception behaviour differ |
| SignalR | **no maintained server crate found**: signalr_rs 0.2.6 (2022, 25 downloads/90 days), signalrs-client is client only; socketioxide is a different protocol | MIT | Mark manual, or implement the hub protocol ourselves |
| Caching | moka (in memory), redis | 0.12.16; 1.8.5 BSD-3 | `IDistributedCache` stored layout in Redis may differ: check before sharing a live cache (UNVERIFIED) |
| File upload | axum multipart | axum 0.8.9 MIT | Default 2 MB [20] vs 30,000,000 bytes / 128 MB [19] |

**SQL Server detail.**
- SeaORM: README offers SQL Server only as "SeaORM for SQL Server", commercial access on request, "currently based on SeaORM 1.0" [10]; product page says closed beta, no price or licence shown [9]. Fails "open-source only".
- sqlx: MSSQL removed pending rewrite for SQLx Pro [11]. A community fork `sqlx-oldapi` (Apache-2.0 repo, pushed 2026-11-25, 82 stars) keeps MSSQL and ODBC [78].
- tiberius: now `tiberius-rs/tiberius`, 456 stars, 65 open issues, v0.13.0 2026-09; CI on SQL Server 2017 to 2022; no pooling by design; on macOS use `rustls` [12]. Forks and bridges appeared (tiberius-ng, mssql-tiberius-bridge) [76]: watch for fragmentation.
- microsoft/mssql-rs: MIT, 74 stars, active; README calls mssql-tds Microsoft's official, supported implementation; young (0.x), includes pooling [13]. Strongest long-term candidate. [O]
- mssql-client: single maintainer, pre-1.0, lists TVP, output parameters, Entra auth; no MARS [14].
- ODBC route (odbc-api 30.1.0 MIT) needs Microsoft's driver installed on the server [76].

## Q5. Proving the same behaviour

| Method | Open tool | Licence, last push | What it misses |
|---|---|---|---|
| Record and replay | keploy (records HTTP and database calls; uses eBPF) [79]; Hurl (hand-written or generated request files) [80] | Apache-2.0; Apache-2.0, Dec 2026 | Only recorded paths. eBPF capture on macOS and SQL Server support: UNVERIFIED |
| Run old and new side by side | own comparer (diffy is **not open source**: opendiffy/diffy is CC BY-NC-ND; twitter-archive/diffy archived 2020) [81] | n/a | Copy its idea: two old instances reveal random noise (ids, times). Writes need two database copies |
| Contract comparison | oasdiff (OpenAPI diff) [82] | Apache-2.0, Dec 2026 | Shape only, never values or side effects; the two specs must be generated |
| Generated requests | Schemathesis (MIT); EvoMaster (LGPL-3.0); RESTler (MIT) [83] | Dec 2026 (RESTler Jun 2026) | Finds crashes and schema breaks; sends writes and deletes, so test database only |
| Property based | proptest 1.12.0 [76] | MIT/Apache | You must state the property; good for pure functions compared against recorded .NET outputs |
| Convert existing tests | our converter | n/a | Translated tests can be wrong or weakened: AlphaTrans pass rate 9.76% of translated test fragments [1]; Anthropic saw ported tests with weakened assertions [84] |

Evidence that shapes the design:
- Anthropic, Python to Rust (their own API): in late April about 98% of tests passed while about 24% of replayed production inputs matched; about 99.6% by August after grouping differences and fixing by group [84]. Vendor claim about own product. [V]
- GitHub Copilot runtime to Rust: "every known regression compiled". Causes: number types, `||` vs `unwrap_or`, time zone and environment inputs, half-ported pairs, library differences [85]. [V]
- Edge-case inputs matter: one edge input cut wrongly released repairs from 0.410 to 0.065 [86] (small API-migration tasks, not whole apps). [M]

[O] Recommended ladder, shown per endpoint: builds, contract same, replay same, replay same with edge inputs. Compare database changes too, not only responses. Keep authorisation checks as their own test set (anonymous and wrong-role calls must fail the same way).

## Q6. Showing large graphs

- Readability: studies (Ghoniem et al.) found node-link fine for small sparse graphs and path finding, matrices better above about 20 nodes and for dense graphs [87]; a later 258-node study found mixed results by task [88]. I read summaries and an abstract, not the full papers: treat the threshold as UNVERIFIED.
- [O] So never draw all files and functions at once. Levels: folder/module clusters, then files of one cluster, then one function's callers and callees. Give a dependency matrix for the whole-project overview and a plain ordered list for conversion progress (waves of the callee-first order; cycles shown as one group).

| Crate | Version, licence [76] | Use | Gap |
|---|---|---|---|
| petgraph | 0.8.3 MIT/Apache | graph, cycle groups (SCC), topological order | no layout |
| rust-sugiyama | 0.4.0 MIT (repo quiet since 2025-09) | layered layout | positions only |
| layout-rs | 0.1.3 MIT | parses DOT, renders; static SVG | large-graph speed UNVERIFIED |
| egui_graphs | 0.33.0 MIT, active | interactive view inside egui; layered and force layouts [89] | built-in force layout is O(n squared): not for thousands of nodes |
| dagre-rs | 0.1.0, licence "non-standard" on crates.io | layered layout | fails licence gate until checked |
| resvg, svg | 0.51.0 / 0.18.0 MIT/Apache | rasterise or write SVG | |

[O] Layered (Sugiyama) layout for dependency direction; own drawing on the egui painter if egui_graphs is too slow; export the same model as a static SVG/HTML report. Test with a generated graph of 500 files and 5,000 functions.

## Q7. Strongest arguments against our approach

| Argument | Evidence | Answer the design needs |
|---|---|---|
| "Line by line, same names" carries C# habits into Rust: shared mutable objects, inheritance, exceptions, DI lifetimes | Our own rule book needs warnings W005, W020, X006; CRUST-Bench and RustRepoTrans show language differences dominate failures [54][8] | Say what kind of Rust we produce; allow recorded departures from line mapping |
| Compiling is not working | GitHub [85], Anthropic [84], AlphaTrans [1] | Behaviour ladder of Q5 |
| Generation is the easy part; review, test and deploy cost more | Bloomberg: 2,333 pull requests, 729 successful migrations; bottleneck was owner review and testing [90] | Make review cheap: small units, side-by-side view, failures grouped by cause |
| Deterministic work should be maximised, LLM bounded | Bloomberg's architecture [90]; Oxidizer's feature-mapping rules [2] | Keep rules first. This supports the present design |
| Success stories had frontier models, large test suites and expert operators | [84][85] ran agents with strong hosted models and many tests; [7] used Claude 4.5 Sonnet | Do not transfer their numbers to a local model and no tests |
| The source keeps changing during conversion | Anthropic: the Python API kept shipping features (InfoWorld/search summary, not confirmed in the write-up I read: UNVERIFIED) [91] | Re-run on changed files only; never overwrite hand edits (planned) |
| Framework behaviour is invisible in the source (binding, filters, model validation, serializer defaults, transactions) | GitHub's "ambient behaviour" family [85]; defaults in finding 7 | A list of framework defaults as fixed rules, each with a test |
| Passing tests can still hide wrong or deleted code | Python library migration: LLMs passed the original tests in only 36 to 64% of migrations although 89 to 94% of changes matched [92] | Check that every branch and call in the source has a counterpart (we already keep name maps) |

What teams reported helped: ship or switch one part at a time behind the old system (GitHub ported in place, component by component [85]; Anthropic shadowed and shifted traffic gradually [84]). [O] Consider offering a mixed mode: a proxy sends converted routes to Rust and the rest to the old API. This gives value before 100% conversion and provides the comparison harness for free. Google's internal migration (not to Rust): about 80% of landed changes AI-authored, about 50% time saved, by engineers' estimate; humans still chose targets and reviewed [93].

## Sources

Opened 2026-12-23 unless noted.
[1] https://arxiv.org/html/2410.24117v5 (2025-06) ; [2] https://arxiv.org/abs/2412.08035 (2024-12) ; [3] https://arxiv.org/html/2412.14234 (2024-12) ; [4] https://arxiv.org/abs/2508.04295 (v4 2026-01) ; [5] https://arxiv.org/abs/2603.02617 (v4 2026-07) ; [6] https://arxiv.org/abs/2503.18305 (v3 2025-11) ; [7] https://alirezai.cs.illinois.edu/assets/pdf/recodeagent.pdf (ASE 2026) ; [8] https://arxiv.org/html/2411.13990v6
[9] https://www.sea-ql.org/SeaORM-X/ ; [10] https://github.com/SeaQL/sea-orm (README) and https://github.com/SeaQL/sea-query ; [11] https://github.com/launchbadge/sqlx ; [12] https://github.com/prisma/tiberius ; [13] https://github.com/microsoft/mssql-rs ; [14] https://github.com/praxiomlabs/rust-mssql-driver ; [15] https://github.com/weldsorm/welds
[16] https://learn.microsoft.com/en-us/dotnet/api/microsoft.entityframeworkcore.entityframeworkqueryableextensions.toquerystring
[17] https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/dev/src/Microsoft.IdentityModel.Tokens/TokenValidationParameters.cs ; [18] https://github.com/Keats/jsonwebtoken/blob/master/src/validation.rs ; [19] https://learn.microsoft.com/en-us/aspnet/core/mvc/models/file-uploads ; [20] https://docs.rs/axum/0.8.9/axum/extract/struct.DefaultBodyLimit.html ; [21] https://github.com/dotnet/aspnetcore/blob/main/src/Identity/Extensions.Core/src/PasswordHasher.cs
[22] https://huggingface.co/unsloth (GGUF repos, file sizes via API) ; [23] Hugging Face model cards via API: Qwen, openai, google, zai-org ; [24] https://huggingface.co/Qwen/Qwen4-35B-A3B
[25] https://code.claude.com/docs/en/legal-and-compliance (Commercial Terms link there) ; [26] same page ; [27] https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan ; [28] https://www.anthropic.com/legal/consumer-terms
[29] https://learn.chatgpt.com/docs/non-interactive-mode.md ; [30] https://developers.openai.com/cookbook/articles/sign-in-with-chatgpt ; [31] https://developers.openai.com/siwc/token-sharing-open-source and https://help.openai.com/en/articles/20001542-using-your-chatgpt-plan-in-other-apps-and-sites ; [32] https://openai.com/policies/row-terms-of-use/
[33] https://aistudio.google.com/docs/terms (effective 2026-03-23) ; [34] https://github.com/google-gemini/gemini-cli (README and docs/resources/tos-privacy.md) ; [35] https://antigravity.google/docs/faq/ and https://antigravity.google/terms/ (no date shown) ; [36] https://antigravity.google/docs/cli/reference/
[37] https://docs.mistral.ai/vibe/code/cli/work-with-cli ; [38] https://github.com/github/copilot-sdk ; [39] https://docs.github.com/en/copilot/concepts/agents/copilot-cli/about-copilot-cli ; [40] https://legal.mistral.ai/terms/commercial-terms-of-service/ ; [41] https://legal.mistral.ai/terms/row-consumer-terms/ ; [42] https://openrouter.ai/docs/use-cases/oauth-pkce ; [43] https://openrouter.ai/terms ; [44] https://code.claude.com/docs/en/headless
[45] https://github.com/github/stack-graphs ; [46] https://github.com/sourcegraph/scip-dotnet ; [47] https://code.claude.com/docs/en/cli-reference ; [48] https://learn.chatgpt.com/docs/cli/reference.md ; [49] https://learn.microsoft.com/en-us/azure/foundry/responsible-ai/openai/data-privacy (updated 2026-12-15)
[50] https://arxiv.org/abs/2510.07604 ; [51] https://arxiv.org/abs/2505.10708 ; [52] https://arxiv.org/abs/2404.18852 ; [53] https://arxiv.org/abs/2503.12511 ; [54] https://arxiv.org/abs/2504.15254 ; [55] https://docs.github.com/en/copilot/concepts/usage-limits
[57] https://docs.aws.amazon.com/bedrock/latest/userguide/data-retention.html ; [58] https://platform.claude.com/docs/en/build-with-claude/structured-outputs ; [59] https://platform.claude.com/docs/en/about-claude/pricing ; [60] https://platform.claude.com/docs/en/api/rate-limits ; [61] https://privacy.claude.com/en/articles/7996866-how-long-do-you-store-my-organization-s-data ; [62] https://developers.openai.com/api/docs/guides/structured-outputs ; [63] https://developers.openai.com/api/docs/pricing ; [64] https://developers.openai.com/api/docs/guides/your-data ; [65] https://aistudio.google.com/docs/structured-output ; [66] https://aistudio.google.com/docs/pricing ; [67] https://aistudio.google.com/docs/rate-limits ; [68] https://docs.mistral.ai/inference/pricing
[69] https://github.com/scip-code/scip ; [70] https://github.com/dotnet/roslyn , https://github.com/razzmatazz/csharp-language-server ; [71] https://github.com/astral-sh/ty , https://github.com/microsoft/pyright , https://github.com/sourcegraph/scip-python ; [72] https://github.com/scip-code/scip-java , https://github.com/eclipse-jdtls/eclipse.jdt.ls ; [73] https://github.com/sourcegraph/scip-typescript ; [74] https://github.com/golang/tools , https://github.com/scip-code/scip-go ; [75] https://github.com/phpactor/phpactor , https://github.com/davidrjenni/scip-php
[76] https://crates.io (API, per crate) ; [77] https://github.com/dotnet/aspnetcore/blob/main/src/Security/Authentication/JwtBearer/src/JwtBearerOptions.cs ; [78] https://github.com/lovasoa/sqlx
[79] https://github.com/keploy/keploy ; [80] https://github.com/Orange-OpenSource/hurl ; [81] https://github.com/opendiffy/diffy , https://github.com/twitter-archive/diffy ; [82] https://github.com/oasdiff/oasdiff ; [83] https://github.com/schemathesis/schemathesis , https://github.com/WebFuzzing/EvoMaster , https://github.com/microsoft/restler-fuzzer ; [84] https://www.anthropic.com/research/migrating-api-to-rust (2026) ; [85] https://blog.github.com/ai-and-ml/generative-ai/migrating-the-github-copilot-runtime-to-rust-using-copilot/ (2026-09-16) ; [86] https://arxiv.org/abs/2611.08269 ; [87] Ghoniem et al. 2004, https://ieeexplore.ieee.org/document/1382886 (search summary only; page text not readable) ; [88] https://arxiv.org/abs/1709.00293 ; [89] https://github.com/blitzarx1/egui_graphs ; [90] https://arxiv.org/abs/2611.05457 (2026-11) ; [91] https://www.infoworld.com/article/4253460/anthropic-says-it-moved-its-claude-api-from-python-to-rust-with-no-downtime.html (2026-11-25) ; [92] https://arxiv.org/abs/2504.13272 ; [93] https://research.google/blog/accelerating-code-migrations-with-ai/ (2024-07-18)
