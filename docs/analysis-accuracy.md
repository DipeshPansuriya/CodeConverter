# Call accuracy of the C# graph (step S2)

Measured 2026-12-23 on the pinned sample (`fixtures/cache/aspnetcore-realworld-example-app`), one app, 55 calls. It says how the analyser does on code of this shape, not on C# in general.

## Method
- **Sample:** the `.cs` files below `src/Conduit/`, without `Migrations/`, sorted by the SHA-256 of their relative path; the first 38. Fixed before any analyser output existed.
- **Label:** every pair (caller, callee) where the callee is a function written in the project: method, extension method, written constructor, the implementation behind an interface, the handler behind `Send`. Library calls, primary constructors and property access are not calls here. A pair counts once however often it is called.
- **Found:** a `calls` edge with certainty `exact` or `inferred`. An `unknown` edge counts as not found.
- **Where:** labels in `crates/conv-backend/src/csharp/analyze/sample_calls.txt` (committed in 6ae7df8, before the analyser); numbers from the test `the_calls_of_the_labelled_files_are_measured`, which fails on any wrong edge or under 90% found.

## Result
| Labels | Calls | Edges found | Right | Precision | Recall |
|---|---|---|---|---|---|
| First labels, as written | 47 | 51 | 43 | 84.3% | 91.5% |
| Corrected | 55 | 51 | 51 | 100% | 92.7% |

**The correction:** the 8 edges first counted as wrong are calls to `ConduitContext.SaveChangesAsync`, which the project overrides (`ConduitContext.cs:171`). The hand labels had taken them for the Entity Framework method. They were added after the first run, so for those 8 the labelling was not blind.

## Missed (4)
All in `Program.cs`, all shown as `unknown` with the candidate named:
`AddConduitDatabase`, `AddConduit`, `AddJwt`, `AddSerilogLogging`. They are extension methods on values that only the framework types (`builder.Services`). Matching on the name alone would be a guess.

## Not measured
- Reads, writes, routes, injections: the 19 routes each reach a handler and at least one table (test), but no table list was labelled by hand.
- A second app. Overloads with equal argument counts, several implementations of one interface, `var` chains through libraries and reflection are unknown by design and rare in this sample.
- MongoDB, Redis and PostgreSQL: one hand-made test source only.

## Known limits of the reader
- Route paths are as written on the attributes. A start-up convention can add a prefix (the sample adds `api`); the route node says so in `facts.prefix`.
- No edge for: target-typed `new(...)`, `base(...)` and `this(...)` constructor calls, pipeline behaviors around a handler, property getters with logic, events.
- A table read through a navigation is seen only with `Include` / `ThenInclude`; lazy loading is not.

## After the accuracy fixes (2026-12-23)

- Sample: 55 of 55 labelled calls found, none wrong (was 51; the four `Program.cs` calls are now matched by name and argument shape).
- `CleanArchitecture`, with the labels of `docs/results/phase1.md`: 39 edges, 36 right and 36 of 37 labelled calls found (92% and 97%, was 62% and 41%). The 3 others are calls to `IApplicationDbContext.SaveChangesAsync`. Two labels name the class by its project (`ServiceDefaults`), counted as the class `Extensions`. **Not a blind measure:** the labels were known while the reader was changed. It has to be measured again on another project.
