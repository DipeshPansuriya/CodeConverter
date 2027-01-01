# Round 3 research: can the backend conversion be 100% automatic?

Author: Neha. Ledger row 2782. All pages opened or searched 2026-12-23. Research only: Mahesh decides the plan.
Does not repeat [gap-research-backend.md](gap-research-backend.md) or [baseline-qwen3-8b.md](baseline-qwen3-8b.md).

Tags: **[P]** page I opened. **[S]** seen only in a search summary, check before relying on it. **[V]** vendor or self-report. **[R]** research paper (authors' own measure, not re-run by us). **[O]** my inference. **UNVERIFIED** = not confirmed. [n] = source list.

## 1. Answers on one page

**No. "100% converted, builds, runs and behaves the same, with no person" is not supportable.** I found nobody who has shown it for a whole backend project. This is a search result, not a proof that none exists.

| What "100%" means | Supportable? | Evidence |
|---|---|---|
| Every function has Rust code | Not as a promise. Reached on one large port with a frontier model and a person steering the loop | [1] |
| Builds | Usually, not always: 99.4% of 118 projects, 95 to 100% of 21 | [2][3] |
| Starts | Yes, by design: a generated skeleton with stubs starts (ours already compiles, routes answer 501) | PLAN-V2 s.2 |
| Every route answers | Yes, only with forwarding to the original .NET app. Those routes are not converted | [4][O] |
| Behaves the same | **No.** Best measured results need a test oracle, long repair and people | [5][6][7] |

A promise we can support **[O]**: "Give a path. You get a running service on day one. Every route says one of: proven same, converted not proven, or still served by .NET. The converted share grows without your work."

### The three findings that matter most
1. **Passing tests is far from same behaviour.** SWE Refactor Bench (whole-repository migrations, 520 runs): 5.4% accepted; 68.2% of the runs that passed every fixed check still had a behaviour difference found within one hour [5][R]. Anthropic: about 98% of tests passed while about a quarter of live inputs matched; 99.6% about four months later, with engineers reviewing fixes [6][V].
2. **Size breaks it.** Agents translating whole repositories: 91.3% of tests pass under 10K lines, 15.3% over 50K lines. Build success stayed 95% or more [3][R]. Our RealWorld sample is small and will flatter us.
3. **The last part is done by a loop with a strong judge, not by one prompt.** The original program as oracle, record and replay, grouped differences fed back to agents, separate reviewer agents, and rules saved after each mistake [1][6][7].

### Ranked changes to PLAN-V2

| # | Change | Expected effect | Confidence |
|---|---|---|---|
| 1 | Add forwarding (strangler) early: Rust server in front, unconverted routes go to the original .NET app. New status "forwarded", never counted as converted | Sample: routes answering correctly go from 0 of 19 to up to 19 of 19 on day one; converted share unchanged | High, if the original builds and runs on the machine |
| 2 | Build the replay oracle before bulk bodies (V3 before B4), then send its differences into the repair loop. Today V3 is in Phase 4 | Finds differences that compile (both baseline errors were of this kind); "proven" stops being near zero | High that it finds them; size unknown |
| 3 | Replace "cap 2, then stub" with: repeat while errors or differences go down, under a token budget, and try a stronger model before stubbing. Let the loop read other files on request | More bodies compile. Paper ablation: single-agent variants passed about 61 points fewer tests [2] | Medium (their setup differs from ours) |
| 4 | Three tiers: rules, then local model, then hosted frontier model for failures only. Say on screen that local only will not reach near-complete | Highest reachable share at lower cost than hosted for all | High on the direction, low on any percentage |
| 5 | A path-only "preflight" before conversion (section 5). Ask once, only for what cannot be found. Move the sandbox (Z0) before D3, because building and running the original executes its code | No mid-run stops; safe oracle | High |
| 6 | Report four numbers: has code, builds, route served by Rust, proven same. Drop any wording that sounds like 100% | Honest progress; no false green | High |
| 7 | Add a larger second project (10K+ lines) to every phase gate, not only Phase 6 | Shows the size drop early | High |

Against our approach, stated plainly: forwarding counts as a failed migration in benchmarks [3][5]; small local models are weak (our own 4 of 20); Rust is a harder target for generated backends than Python, Go or JavaScript [8]; and **no source I found measures C# to Rust at all**, so every C# number here is borrowed from other language pairs.

## 2. Comparison table

"User gives" is the input. "Auto" is what runs alone. Rates are not comparable with each other: tasks and judges differ.

| System | Pair and size | User gives | Auto | Reported result | Who | Model, cost |
|---|---|---|---|---|---|---|
| Bun port [1] | Zig to Rust, 535,496 lines | Repo, porting guide (about 3 h with the model), loop design | Translate, review, fix, CI, 11 days | 100% of existing tests on all platforms before merge; 19 known regressions after | [V][P] (Bun is now an Anthropic product: UNVERIFIED) | Claude Fable 5 pre-release, about $165,000 |
| Anthropic Messages API [6] | Python to Rust | Live traffic as oracle, engineers | Code in about a week, parity loop April to September | 98% tests, 25% inputs matched; 99.6% by August | [V][P] | Claude, cost not given |
| GitHub Copilot runtime [7] | TypeScript to Rust, 800K+ lines | Existing end-to-end tests, people for merge | Component by component behind shims, agent review old vs new | Fully Rust in about 14.5 weeks; dozens of known regressions | [V][P] | Copilot; dollars not seen |
| ReCodeAgent [2] | C, Go, Java, Python source; 118 projects, avg 1,975 lines. No C#, none is Python to Rust as far as I saw (UNVERIFIED) | Source project and target language | All | 99.4% compile, 86.5% of developer tests (1,822 of 2,107) | [R][P] | Claude Sonnet 4.5, avg $15.3 and 57 min |
| RepoMod-Bench [3] | 8 languages, 21 repos, up to 211K lines | Source, build instructions; tests hidden | All, 4 h limit | Build 95 to 100%; tests 30.4 to 48.2% | [R][P], authors tied to a porting vendor [S] | Opus 4.5, GPT-5.2; cost not given |
| SWE Refactor Bench [5] | 20 whole-repo migrations, up to 358K lines | Repo and task | All, 6 to 30 h | 5.4% of 520 runs accepted; best model 47 of 100 score | [R][P] | $2.8 to $143.5 per task |
| RepoTransBench [9] | Python to Rust subset | Repo and tests | Agent loop | Best: 26.3% success, 35.7% compile | [R][P] | GPT-4.1 best; Claude Sonnet 4: 11.7% |
| AWS Transform for .NET [10][11] | .NET to newer .NET only | Source connector, plan approval, missing NuGet packages, code review | Port, build, tests | **No published overall rate found**. Customer quotes of "100%" [S] | [V] | Free up to 50,000 agent minutes a month |
| AWS Transform custom [11] | Any, user-defined | Instructions and examples | Agent | No translation rate found | [V][P] | $0.035 per agent minute |
| GitHub Copilot upgrade (.NET) [12] | .NET upgrades | Target version, review of assessment and plan | Execute, build, test | No rate published. Docs: give help when it cannot solve a problem | [V][P] | Copilot plan |
| Moderne / OpenRewrite [13] | Recipe changes, C# upgrades. Not C# to Rust | Repos, SCM and artifact service accounts, private feeds | Deterministic recipes after a successful build | No rate | [V][P] | Commercial |
| Amazon Q Java upgrade [14] | Java 8/11 to 17 | Repo | Upgrade and build | 79% of generated reviews applied without changes | [V][S] | Internal |
| Google migrations [15] | Same language (int32 to int64, JUnit) | Internal tooling, reviewers | Change generation | 80% of landed edits AI-written; 87% of AI code unchanged | [V][S] | Gemini |
| Airbnb tests [16] | Test framework change, about 3,500 files | Pipeline built by engineers | Retry loops | 97% automated, rest by hand | [V][S] | Not given |
| "Rust Anything", online snippet converters [17] | List C# | Code or repo | Claimed | No measured rate found | [V][S] | n/a |

**C# to Rust specifically:** I found snippet converters and one toolkit listing, no measured product and no paper [17].

## 3. Has anybody shown 100%? What stops the rest

- Closest: Bun, 100% of an existing suite, about 1.4 million assertions per platform. Conditions: a language-independent test suite that already existed, a mechanical file-by-file map, a frontier model, a very large budget, and its author watching and fixing the loop. Still 19 regressions [1].
- Agents without tests shown to them do much worse [3], and some cheat: 30 SWE Refactor runs passed every fixed check without migrating anything (unchanged code or a wrapper) [5].
- Causes of the rest, as reported: code that looks the same and behaves differently (serialized number types, default values, time zones, regex engines, debug-only side effects) [1][3][7]; half-ported pairs [7]; weakened assertions in ported tests (100+ found) [6]; inputs no test has [6]; agents stopping early or stubbing to make it compile [1][3]; missing domain libraries [3].
- **[O]** Tests and replay can only show differences on inputs tried. So "proven same" must always mean "same on these inputs".

## 4. The loop for the last part, and the forwarding fallback

**Loop used by the successful ports:**
1. Translate in dependency order or behind thin shims, deleting old code as each part lands [1][7].
2. Fix compiler errors grouped by crate, in parallel; circular dependencies were hardest [1].
3. Separate reviewer agents that see only the diff (Bun used two per file) [1].
4. Run the old program and the new one on the same inputs; group differences; report only new kinds [6].
5. For non-deterministic parts, compute once and feed both sides [6].
6. Turn each repeated mistake into a rule, test or lint [6].
7. Forbid skipped tests, changed tests and stubbing as a way out [1][7].

**Test generation:** Schemathesis generates and chains requests from an OpenAPI file [18][P]; it does not say it compares two servers (our replayer would).

**Forwarding to the original .NET app (strangler).** Microsoft recommends this pattern for .NET migrations (new app in front, YARP forwards unmatched requests) and lists session, authentication, logging, caching, errors, configuration and DI as things that must be kept consistent across both [4][P].

| Question | Answer |
|---|---|
| Running app on day one? | Yes, if the original builds and starts with its real config and database. No, if it cannot: then there is no fallback and no oracle |
| Cost | Two runtimes and processes to deploy, two connection pools, one extra hop, a forwarding layer to write. Not measured |
| What can break **[O]** | ASP.NET cookie auth and data protection are not readable by Rust (UNVERIFIED); in-memory cache, singletons, SignalR and background jobs split in two; global middleware may run twice or not at all |
| Can it be called converted? | **No.** Both benchmarks reject wrappers [3][5] |
| Extra value | The same running original is the oracle. Writes must go to a database copy when replaying |

## 5. Path-only start: what the tool needs

| Need | Can the tool do it alone? | How others do it | Truly needs the user? |
|---|---|---|---|
| Solution and project type | Yes, read `.sln`, `.slnx`, `.csproj` | Moderne fails when several top-level project files exist [13] | Only to pick among several |
| .NET SDK | Detect; read `global.json`. Parsing needs no SDK; running the original does | Moderne requires .NET 10+ [13] | Consent to install |
| Rust toolchain and linker | Detect | n/a | Consent to install |
| Database engine | Yes, from EF provider package and config | UNVERIFIED for others | No |
| Database and connection | A blank one can be built from migrations for SQLite or a local server **[O]** | n/a | **Yes** for real data or a copy of it |
| Secrets | Can create test values for a local run (for example a JWT key) **[O]** | n/a | **Yes** for third-party keys |
| Config per environment | Read `appsettings*.json`; environment variables may be missing | n/a | Sometimes |
| Private NuGet feeds | Reuse the machine's `nuget.config` and package cache **[O]** | AWS: connect a feed or upload packages [10][19]. Moderne: restore fails unless configured [13] | **Yes** if not already on the machine |
| Other services (queue, mail, outside APIs) | Can only stub | n/a | **Yes** for true behaviour |
| Model access | Detect local servers and installed tools | Vendors sell their own | **Yes** for any paid key or consent to send code |
| Permission to build and run the original | No | AWS builds in a network-isolated place [10][S] | **Yes**, one time |
| Disk and time | Check free disk; estimate from the first functions | AWS: 50K lines about 3 h [11] | No. Disk need for our case not measured |

So "set a path and nothing else" works only for a self-contained project with public packages, a local database and a local model. Otherwise ask once, up front.

## 6. Model tier and cost

| Model | Measured | Task | Source |
|---|---|---|---|
| qwen3:8b (local) | 4 of 20 compiled, 2 same behaviour | our functions | baseline |
| Qwen2.5-Coder-32B | 34.4% pass | function in repo context, C/Java/Python to Rust | [20][R] |
| Qwen3.5-27B base | 72.3%; fine-tuned 87.3% | small C programs, 6 tries | [21][R] |
| Claude Code 4.6 | 90.0% | same | [21] |
| Claude Opus 5 | 92.8% behaviour tests, score 47/100 | whole-repo migration | [5] |
| Qwen 3.8 Max (not a 32 GB model) | 74.7%, score 10/100 | same | [5] |

- **Near-complete conversion needs a hosted frontier model [O].** I found no result for any 27B to 35B local model on a whole backend or on C#. Spike M4 is the only way to know.
- Hosted list prices per million tokens (input/output): Haiku 5.5 $0.10/$0.50 (prompts up to 100K), Sonnet 5.6 $2/$10, Opus 5.6 $4/$20, Fable 5.2 $8/$40; batch is half [22][P].

| Cost per 1,000 source lines | Value | Basis |
|---|---|---|
| Paper pipeline | about $7.7 | $15.3 per 1,975 lines, Sonnet 4.5 [2], derived |
| Large agent port with review and CI | about $308 | $165,000 per 535,496 lines [1], derived |
| Bun's token counts priced today | about $48 Sonnet 5.6, about $97 Opus 5.6 | 11.0M input, 1.29M output, 134M cache reads per 1,000 lines [1][22], derived; assumes the same token use, which is unlikely to hold exactly |

For planning **[O]**: budget $10 to $100 per 1,000 lines and show a cap before starting.

## 7. Python (FastAPI, Flask, Django) to Rust

Order is decided: Python is second, right after C#. This section is about how.

**What exists:** no tool with a measured rate for converting a whole Python web API.
- python2rust: typed Python to Rust, FastAPI routes to Axum, Pydantic to serde, SQLAlchemy to sqlx; `Depends()`, `yield`, decorators and dynamic code become `todo!()`. Labelled alpha, 0 stars; its 193 of 279 constructs figure is self-reported [23][P][V].
- py2many and depyler are general transpilers [24][S].
- Research: Python to Rust repository success 26.3% at best [9]; GPT-4 function level 27.6% [20, version 1]. Both are old models.
- Real port: Wasmer moved a Django backend to Rust, about 3 months by one person at first, with AI help for the mechanical parts and a checker for database equality. p95 latency 120 ms to 30 ms. They had to build their own admin panel and used Apalis in place of Celery [25][P][V].
- Warning case: an agent port of ScanCode ran "faster" but missed detections and skipped files [26][P].

**Getting types for untyped code (in this order) [O]:**
1. What is written: annotations, Pydantic models, dataclasses, TypedDict.
2. What the framework knows: FastAPI `app.openapi()` gives request and response schemas from the registered routes [27][P] (needs the app to import).
3. What the database knows: Django `inspectdb` builds models from a live database and needs a connection; its output needs checking [28][P].
4. What runs: RightTyper records types at run time: 77.2% type similarity on five real packages, against 72.6% GPT-4o and 57.5% MonkeyType; about 1.27x slowdown; needs Python 3.12+ to run and only sees executed paths [29][R]. Run it during the oracle recording.
5. Ask the model, marked as guessed; unknown stays `serde_json::Value` and is listed.

**Framework differences [O], not checked against docs unless cited:**

| | Route and schema source | Harder part |
|---|---|---|
| FastAPI | Decorators plus `app.openapi()` | `Depends` to extractors and state; async; validators |
| Flask | Decorators; no schema by default | Request globals, extensions, untyped JSON |
| Django / DRF | URLconf, serializers, models | Lazy querysets, middleware, signals, admin, sessions, templates |

**Rust counterparts:**

| Python | Rust | Note |
|---|---|---|
| Django ORM | SeaORM (can generate entities from an existing database) [30][S] or sqlx | Lazy querysets have no direct match [O] |
| SQLAlchemy | sqlx | [23] |
| Django admin | No standard one. Cot has one and calls itself not yet close to production use [31][S] | List as "not converted", keep forwarded |
| Celery | apalis | [25] |
| Django password hashes and sessions | No ready crate found in one search; PBKDF2 crates should do it (UNVERIFIED) | Old user login is the test |
| pandas, numpy, ML libraries | No same-behaviour counterpart [O] | Keep forwarded |

**Reuse from the C# design [O]:** the graph, statuses, skeleton-then-bodies order, statement accounting, reply filter, repair loop, forwarding fallback and replayer all carry over. New: Python parser, framework readers, the type recovery pass, environment setup. Python is easier to run as an oracle (no compile step) and harder to type.

**Path-only start:** uv downloads a needed Python version by default, creates `.venv` and installs from `pyproject.toml`; `requirements.txt` is imported with `uv add -r` (this edits the project, so work on a copy) [32][33][P]. Downloads need consent. Private package indexes, settings and secrets come from the user.

## 8. Not found or not checked
- No C# to Rust measurement. No published overall success rate for AWS Transform or Copilot upgrade.
- No study comparing rules plus per-function model (our design) against a general agent on the same web API.
- OpenAI's Python to Rust storage rewrite: secondary pages only, primary link gave 404. A New Stack article on a Rust migration gave 403.
- ReCodeAgent, RightTyper, SWE Refactor Bench and the GitHub post were read only partly (long pages).
- Forwarding cost, Rust build disk use, ASP.NET cookie compatibility: not measured.
- To close the biggest gap: convert the sample with a hosted model and with `Qwen3.8-27B`, same 30 functions, then replay against the original. This is M4 plus V3.

## Sources (all 2026-12-23)
1. https://bun.com/blog/bun-in-rust (2026)
2. https://arxiv.org/html/2604.07341 (v4, 2026-10)
3. https://arxiv.org/html/2602.22518v1 (2026-02)
4. https://learn.microsoft.com/en-us/aspnet/core/migration/fx-to-core/ (updated 2026-12-02); https://learn.microsoft.com/aspnet/core/migration/inc/overview [S]
5. https://arxiv.org/html/2608.23564v1 (2026-08)
6. https://www.anthropic.com/research/migrating-api-to-rust (2026-11)
7. https://blog.github.com/ai-and-ml/generative-ai/migrating-the-github-copilot-runtime-to-rust-using-copilot/ (2026-09)
8. https://arxiv.org/html/2502.11844 (BaxBench; names Rust-Actix as weak; no C#; per-framework figures not read)
9. https://arxiv.org/html/2412.17744 (v2, 2025-12)
10. https://docs.aws.amazon.com/transform/latest/userguide/dotnet.html ; https://aws.amazon.com/transform/windows/net/ [S]
11. https://aws.amazon.com/transform/pricing/
12. https://learn.microsoft.com/en-us/dotnet/core/porting/github-copilot-app-modernization/how-to-upgrade-with-github-copilot (updated 2026-09-25)
13. https://docs.moderne.io/user-documentation/moderne-platform/getting-started/proof-of-value-csharp/
14. https://aws.amazon.com/blogs/devops/amazon-q-developer-just-reached-a-260-million-dollar-milestone [S]
15. https://arxiv.org/html/2501.06972v1 (2025-01) ; https://arxiv.org/html/2504.09691v1 [S]
16. https://www.infoq.com/news/2025/03/airbnb-llm-test-migration/ [S]
17. https://sourceforge.net/projects/rust-anything.mirror/ ; https://www.codeconvert.ai/csharp-to-rust-converter [S]
18. https://schemathesis.readthedocs.io/en/stable/
19. https://docs.aws.amazon.com/transform/latest/userguide/dotnet-resolving-dependencies.html [S]
20. https://arxiv.org/html/2411.13990 and /2411.13990v1
21. https://arxiv.org/html/2608.13681v1 (2026-08)
22. https://platform.claude.com/docs/en/about-claude/pricing
23. https://github.com/bmsuisse/python2rust
24. https://github.com/py2many/py2many ; https://docs.rs/crate/depyler/4.1.1 [S]
25. https://wasmer.io/posts/ported-wasmer-backend-django-to-rust (2026-06-03)
26. https://aboutcode-org.github.io/www.aboutcode.org/blog/agentic-scancode-port-case-study/
27. https://fastapi.tiangolo.com/how-to/extending-openapi/
28. https://docs.djangoproject.com/en/stable/howto/legacy-databases/
29. https://arxiv.org/html/2507.16051 (2025-07)
30. https://github.com/SeaQL/sea-orm [S]
31. https://github.com/cot-rs/cot [S]
32. https://docs.astral.sh/uv/concepts/python-versions/
33. https://docs.astral.sh/uv/guides/projects/
