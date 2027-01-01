# Next slices: from RealWorld to other C# projects

Owner: Mahesh. Date: 2026-12-24. Row 2990. Plan only, no product code.

## 1. Answer first

- The other two samples fail on **shape**, not on many small statements: no minimal API or FastEndpoints handler is ever translated (rule 2.15, X013), and everything around a route must also be converted before it opens.
- Do general rules first: honest counting, one pipeline per host, inheritance from an abstract base, handlers for minimal APIs and FastEndpoints.
- No new crate is needed. Three things need the owner's yes (section 9).

## 2. Context

Measured by me on a clean `git archive` of commit 65c224c with `convert --no-llm` (the output was not built: the tool refused the temporary folder's cargo config; the counts equal the known ones). HEAD moved during the work. Routes come from the rule books and the report; no app was run.

| Sample | Converted / please check / left | Routes answering |
|---|---|---|
| CleanArchitecture | 2 / 3 / 136 | 0 of 11 |
| eShopOnWeb | 15 / 6 / 384 | 0 of 26 |

Fixed constraints: same database, no schema change (D0); ASP.NET Identity sign-in stays on the old app (DECISIONS 21); a route opens only when every step on its way is converted; nothing is tuned to one sample.

## 3. Reasons the tool gives (first reason per function only)

| Code | Meaning | CleanArchitecture | eShopOnWeb |
|---|---|---|---|
| X008 | a type has no Rust match | 52 | 108 |
| X007 | no rule for this yet | 35 | 161 |
| X006 | virtual, override, base class | 26 | 78 |
| X002 | database code | 14 | 5 |
| X003 | service container | 4 | 15 |
| X013 (routes) | handler not converted | 11 of 11 routes | 26 of 26 routes |

Most common first types behind X008: CleanArchitecture `IApplicationDbContext` 8, `Colour` 8, route builders 10, host builders 7, `ILogger` 5, `TRequest` 5. eShopOnWeb `IServiceCollection` 14, `UserManager`/`ApplicationUser` 12, `EntityTypeBuilder` 7, `ViewContext` 7.

X006 in eShopOnWeb: 74 of 78 are classes under three abstract bases (`BaseResponse`/`BaseMessage` 36, `BaseEntity` 29, `BaseRequest` 11). `BaseEntity.Id` is `virtual` and I found no override of it.

### What sits on the way of the routes

| Step on the way | CleanArchitecture | eShopOnWeb |
|---|---|---|
| Handler not converted | 11 | 26 |
| Middleware not converted or not known | 11 (HSTS, CORS, file server, exception handler) | 26 (exception middleware, user context, CORS, swagger, FastEndpoints) |
| Steps of the **other** host counted too | none | 26 (Blazor files, cookies, static files of `Web` block `PublicApi`) |
| Pipeline behaviours | 11 (4 behaviours) | 0 |
| Events, save hooks | 11 (1 handler, 2 hooks) | 26 (1 handler, 1 database option) |
| Needs sign-in | 10 (ASP.NET Identity bearer token) | 18 (JWT; issuing it needs Identity) |

### Followed by hand to the end

| Item | What has to work, in order |
|---|---|
| CA `POST /api/TodoItems` | host steps; endpoint groups found by reflection and a project `MapPost(delegate)` helper; Identity bearer sign-in; minimal API handler; `ISender.Send`; 4 behaviours (logging, unhandled exception, authorization by reflection, performance); handler takes an interface over the context; entity setter that raises an event; audit hook and event dispatch hook on save; `TypedResults.Created` |
| CA `GET /api/TodoLists` | the same way in, then AutoMapper `ProjectTo` with a nested list, `Enum.GetValues`, static value objects (`Colour`), collection expressions |
| CA `AuditableEntityInterceptor.SavingChanges` | change tracker entries, current user, clock, owned entities (SAVING-DESIGN slice 6) |
| eS `GET /api/catalog-items` | host steps; FastEndpoints `ExecuteAsync`; request binding; validator with a named constant; `IRepository<T>` registered as open generic over an Ardalis base; 2 specification classes; `ToDto` mapping; response with abstract base; settings bound to a singleton; SQL Server |
| eS `POST /api/catalog-items` | the above plus JWT and role; signing key from a static constant; `AddError`/`ThrowIfAnyErrors`; exception to 409; add then update; `Send.CreatedAtAsync` |
| eS `POST /api/authenticate` | `SignInManager.PasswordSignInAsync` (Identity tables, lockout); token built with `JwtSecurityTokenHandler` |

So no single cause opens a route alone. The first routes open only after slices 2, 4, 5 and 6 together.

## 4. Causes as C# features

"How common" is my judgement of real C# backends, not measured. Sessions are about 80 turns. Function numbers are how many functions are stopped there today; fewer become converted, because some hit a second reason.

| Feature | How common | Functions touched (CA / eS) | Routes that need it (CA / eS) | Sessions | Risk |
|---|---|---|---|---|---|
| Minimal API and endpoint groups | high (new projects) | ~19 / ~3 | 11 / 0 | 2 | medium: binding and result types |
| FastEndpoints | low to medium | 0 / ~32 | 0 / 23 | 1-2 (after minimal API) | medium |
| Abstract base class, inheritance, DTO base | very high | 27 / 74 | 0 / 23 | 1 | low if "never used as the base type" is proven |
| Own middleware, exception handlers, CORS | very high | ~6 / ~5 | 11 / 26 | 1-2 | medium: error shapes |
| One pipeline per host (multi-project solutions) | high | 0 | 0 / 26 | 0.5 | medium: a wrong split drops an access check |
| MediatR behaviours beyond validation | high | 10 / 0 | 11 / 0 | 1 | high for the authorization one |
| Interface over `DbContext`, repository over it, generic repository | very high | 8+ / 12 | 8 / 7 | 2 | medium |
| Ardalis specification | low to medium | 0 / 10 (+ callers) | 0 / 7 | 1 | medium: must give the same SQL meaning |
| Saving with hooks, domain events, entity logic | medium to high | ~20 / ~25 | 7 / 3 | 3 (SAVING-DESIGN 6-9) | high: silent wrong data |
| Value objects, static instances, enums, records | high | ~17 / ~6 | 2 / 0 | 1 | medium: equality and JSON |
| AutoMapper | high | ~5 / 0 | 2 / 0 | 1 | medium: conventions |
| LINQ in memory, Guard clauses, Result types | very high | part of X007 | most | 1-2 | medium |
| Caching (`IMemoryCache`), decorators | medium | 0 / ~3 | 0 | 0.5 | low |
| ASP.NET Identity (users, roles, sign-in) | high | 9 / 70 | 10 / 16 | 4 or more | very high (security) |
| Services registered by scanning | medium | part of wiring | some | 0.5 | low; MediatR and validator scans already work |

## 5. Code that is not backend API code

It should be counted apart, so "left for you" means real remaining work.

| Group | CA | eS | Rule to put a function there |
|---|---|---|---|
| Browser UI (Blazor client and its services) | 0 | ~46 | project uses the Blazor WebAssembly SDK, or only such projects reference it |
| Server pages (Razor, MVC views, their page models and view models) | 0 | up to ~135 | reachable only from pages; anything an API route also reaches stays in API |
| Aspire host and service defaults | 5 | 5 | Aspire packages; the new app has its own start-up and health |
| Start-up and container set-up | ~13 | ~19 | only when the new app really does that step; else it stays "left" |
| Seed data and database creation | 5 | 5 | creates or fills tables; never done (D0) |
| EF configuration classes | some | some | already read by the model: "read, not needed as code" |
| Test projects and test helpers | skipped already | skipped already | unchanged |

Proposed report, first lines:

```
API code:      converted 2 | please check 3 | left for you 100
Not API code:  41 (pages 0, browser UI 0, host 5, set-up 26, seed 5, model config 5) - listed below
Routes:        0 of 11 answer (API 11; pages 0)
```

Rules for honesty: the total never drops; each group is listed by name; a doubt goes into "API code"; a page is never called converted; the report says the new app has no user interface and the old one is still needed for it. The CA numbers above are an example of the layout, not measured splits.

## 6. Build order

"Passes" means the function no longer stops at that cause. Every slice ends with its tests and, where behaviour is involved, a judge against .NET with different 0. Gains are estimates.

| # | Slice | Measurable result | Main files | New crate |
|---|---|---|---|---|
| 1 | Honest counting and per-route blocker list (every reason, not only the first) | three groups in the report; API-only totals for all samples; no count of converted functions changes | `conv-core/src/report.rs`, `conv-app/src/main.rs`, `conv-window/src/{view,logic}.rs` | no |
| 2 | Base classes: abstract base never used as a type, unused `virtual`, base constructors, classes that are neither data nor controller | CA 26 and eS 74 pass X006; about +30 to +50 functions converted, mostly eS | `rules/wiring.rs`, `rules.rs` (2.7), `rules/body.rs` | no |
| 3 | One start-up per host: routes and steps belong to the `Program.cs` that runs them; libraries shared | eS `PublicApi` routes lose the `Web` steps (26 routes, one fewer blocker group) | `csharp/{mapped,index}.rs`, `rules/{path,startup}.rs` | no |
| 4 | Handlers for minimal APIs (method groups, route groups, project `Map*` helpers, `TypedResults`), then FastEndpoints on the same core (`Configure`, `ExecuteAsync`, request binding) | CA 9 and eS 23 handler bodies are translated or stubbed with their real reason, not X013 | new `rules/handlers.rs`, `rules/routes.rs`, `csharp/mapped.rs` | no |
| 5 | On the way: exception middleware and handlers, HSTS, CORS, logging, timing and catch-and-rethrow behaviours | middleware and pass-through behaviours cleared on both; authorization behaviour stays closed unless fully read | `rules/{behaviours,exceptions,errors,startup}.rs` | no |
| 6 | Data access shapes: interface over the context, generic repository, Ardalis specification (`Where`, `Include`, `OrderBy`, `Skip`, `Take`) | eS catalog reads translated: **first routes open**, 3 to 4 of 26 (brands, types, item, items) | `data/{service,chains,query,read}.rs`, `rules/context.rs` | no |
| 7 | Values: enums, static value objects, records, AutoMapper and hand mapping methods, in-memory LINQ, Guard, Result | CA `GET /api/TodoLists` body converts; +20 to +30 functions over both | `rules/types.rs`, `rules/translate/{mapper,queries,calls}.rs` | no |
| 8 | Saving for these shapes: hooks, domain events, entity methods, `Update`, repository writes (SAVING-DESIGN slices 6 to 8) | CA write bodies 7 of 7; eS catalog writes 3 of 3 (+3 routes) | `data/{writes,save_hook}.rs`, `translate/{tracker,writes,session}.rs` | no |
| 9 | Sign-in for Identity projects (needs decision 1) | CA 9 protected routes can open; eS `authenticate` (+1) | `rules/auth*.rs` | no |
| 10 | SQL Server proof and a run against a real database of each sample | every open route answers like the original, or is closed again | `spikes/`, `data/dialect.rs` | no (needs decision 3) |

User and role management with `UserManager`/`RoleManager` (15 eS routes) is **not** in these ten.

### What can run at the same time

| Wave | Slices | Why safe |
|---|---|---|
| A | 1, 2, 3 | report files; `wiring.rs`; `mapped.rs`/`startup.rs` |
| B | 4, 6, 7 | handlers/routes; `data/` read side; types and mapper. 6 and 7 both touch `translate/queries.rs`: one owner, or 6 first |
| C | 5, 8 | 5 shares `startup.rs` with 3, so after it; 8 after 6 |
| D | 9, then 10 | after the decisions |

Row 2920 and row 2983 work was still changing `data/` and `rules/translate`: start slices 6 to 8 only when those are committed.

## 7. Options considered

| Option | For | Against |
|---|---|---|
| A. Finish CleanArchitecture first, then eShopOnWeb | visible single success | its routes wait for the Identity decision; risks tuning to one template |
| B. **General shapes first (chosen)** | slices 2 to 6 also help ordinary controller projects | no new open route until slice 6 |
| C. Let the local model write the unconverted bodies | more bodies quickly | without the shapes the types do not exist; unproven code cannot open a route |

**Decision:** B. **Consequences:** open-route numbers stay flat for about four slices while the function and blocker numbers move; slice 1 makes that visible.

```
convert -> slice 1 (count truthfully)
        -> 2 base classes  -+
        -> 3 per host      -+-> 4 handlers -> 5 steps on the way -> 6 data shapes -> first routes
        -> 7 values ---------------------------------------------> 8 saving -> 9 sign-in -> 10 live proof
```

## 8. Honest estimate after slices 1 to 8 (9 and 10 as said)

Not measured; about 10 to 14 sessions in all. New causes will appear behind today's first reasons.

| Sample | API functions converted or "please check" | Routes answering | Stays by hand |
|---|---|---|---|
| CleanArchitecture | 45 to 70 of about 100 (today 5) | 0 without decision 1; 5 to 9 of 11 with it and slice 9 | framework register/login/refresh, authorization by reflection if not fully read, OpenAPI transformers, Identity service |
| eShopOnWeb | 70 to 120 of about 190 to 210 (today 21) | 3 to 7 of 26; 4 to 8 with slice 9 | user and role management (about 70 functions, 15 routes), GitHub and cookie login, all pages and Blazor |

"The app runs" also needs an existing database made by the old app: the tool creates no tables. The owner's goal "folder in, everything converted, app runs" is **not** reached by these slices for either sample.

## 9. Needs the owner's yes

| # | Question | Options (first is recommended) |
|---|---|---|
| 1 | CleanArchitecture's protected routes use ASP.NET Identity bearer tokens, which Rust cannot read | (a) **Recommended:** decide after slice 6; then the new app issues its own tokens and users sign in once again (about 4 sessions; security review needed; changes DECISIONS 21). (b) Keep those routes closed: no cost, CA stays at 0. (c) Port ASP.NET token protection: large, high risk |
| 2 | Judges for slices 6 and 4 need NuGet packages that are not in the local cache (`Ardalis.Specification` with its EF package, `FastEndpoints`) | (a) **Recommended:** allow the two downloads at the sample's pinned versions, used in the locked box: small, removable. (b) No download: those slices are tested by fixtures only and cannot claim "same as .NET" |
| 3 | No SQL Server has ever been run; eShopOnWeb and the owner's APIs use it | (a) **Recommended:** allow a SQL Server container image for test (Docker is present; large image, x86 emulation on Apple silicon; removable; not yet tried). (b) A test server the owner gives. (c) Stay SQLite/PostgreSQL only and mark SQL Server "not proven" |

## 10. What an own project needs that no sample shows

For a held-out measurement (SQL Server or PostgreSQL, controllers with services and repositories). RealWorld is also controllers, but with MediatR; none of the three has these together:

- Controllers calling service classes calling repository classes, with their interfaces; generic repository and unit of work written by the project.
- Stored procedures, functions, views; raw SQL (`FromSqlRaw`, `ExecuteSqlRaw`), Dapper, plain ADO.NET.
- Database-first models: scaffolded context, many tables, composite keys, schemas, computed columns, triggers, row version.
- SQL Server specifics at run time: `TransactionScope`, explicit transactions, isolation, retry, collation, `datetime` rounding, `decimal` precision. PostgreSQL: `jsonb`, arrays, enum types, sequences.
- Outside calls with `HttpClient` and retry; queues (RabbitMQ, Kafka, Service Bus); background and scheduled jobs (`BackgroundService`, Hangfire, Quartz).
- Files upload and download, Excel/CSV/PDF output, mail, Redis cache.
- Settings with `IOptions`, many environments; Serilog; API versioning; rate limits; SignalR.
- Login by the project's own user table, API keys, Windows or Azure AD.
- NoSQL in some projects (engine not named yet).

The held-out run should report: share of API functions converted, routes open, build result, and the count per cause. Nobody opens the held-out source (DECISIONS 20).
