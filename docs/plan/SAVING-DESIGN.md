# Saving: a small change tracker in the generated app (row 2941, for row 2920)

Date 2026-12-24. Status: proposed. Counts and effort marked (estimate) are estimates.

## Decision in short

Add a small change tracker to `conv_db`. The converter translates each statement on its own, and the
tracker does at run time what EF Core does. Use it for every write; no second path for "simple" ones.
Reason: EF decides what to write from the objects at run time (which row is already loaded, which
value really changed, what depends on what). The static rules must prove all of that from the shape
of one function, so each new handler shape needs new rules.

## Context

- Today: `csharp/rules/translate/writes.rs` follows every tracked object at conversion time and
  writes the SQL calls into the body. Judges: 0 different. RealWorld write handlers converted: 0 of 9
  (row 2920, fourth part).
- Wanted: point at a folder, everything converts, builds and runs. A different save is never
  acceptable; a refusal is.
- This replaces one line of `PLAN-V2.md`: "No ... change tracking is assumed: loads and writes are
  explicit".

```mermaid
flowchart LR
  subgraph conv[Conversion time]
    M[EF model: keys, relations, delete rules, shadow columns] --> G{everything known?}
    G -- no --> R[handler is a stub, reason reported]
    G -- yes --> S[per entity: struct, column list, SQL text]
    B[handler body, statement by statement] --> C[calls on the context]
  end
  subgraph run[Run time, one per request]
    Q[tracked query] --> I[identity map + original values + fix-up]
    C --> I
    I --> P[SaveChanges: detect changes, cascade, order]
    P --> T[(one transaction: statements, keys read back, rows checked)]
    T -- ok --> A[accept: new originals]
    T -- error --> E[roll back, tracker unchanged, map error]
  end
  S --> I
  N[AsNoTracking query] --> V[plain struct, never tracked, as today]
```

## Options

Write handlers in the three samples that save through EF: RealWorld 12 (9 data, plus user create,
user edit and login rehash), CleanArchitecture 7, eShopOnWeb 11. Total 30. Identity
(`UserManager`, `RoleManager`) endpoints are not counted: no option here covers them.

| Sample | EF features the handlers really use |
|---|---|
| RealWorld | `Include`/`ThenInclude` on tracked reads; several tracked reads; `Add`, `AddAsync`, `AddRange`, `RemoveRange`; navigation set in initializer and `Comments.Add`; generated key read back; shadow key `Article.AuthorId`; composite keys; save inside `if` and in a loop; `FindAsync`; `ChangeTracker.Entries().State`; `SaveChangesAsync` override; client-set-null and cascade by database; converter `SpecifyKind` |
| CleanArchitecture | `FindAsync`; assign then save; `Add`; `Remove`; auditing `SaveChangesInterceptor`; domain events dispatched from the tracker to user handlers; owned type `Colour`; `DateTimeOffset`; property setter with logic; Identity context |
| eShopOnWeb | Ardalis `EfRepository` (package: each call saves) with specifications; `Update` of a whole graph; private backing collections, `RemoveAll` orphans; owned types; `UseHiLo` on `CatalogItem`; a published event |

| Option | Cost (estimate) | RealWorld /12 | Clean /7 | eShop /11 | Main risk |
|---|---|---|---|---|---|
| A. More static rules | 5-10 rules per handler, without end | 7 (not article create or edit) | 0 | 3 | a rule misses one EF behaviour that only shows with data |
| B. Tracker for all writes | 8 slices | 9, and 12 once login's services exist | 7 | 11 | the tracker differs from EF in an untested corner |
| C. Mix: static for simple, tracker for the rest | B plus keeping A | 9 (12) | 7 | 11 | two writers over the same rows cannot share one identity map |

All counts are estimates of reach after all slices, not measurements. None converts today. Clean
needs the interceptor and event slices; eShop needs the repository mapping and HiLo under B and C.

Also looked at:
- **A Rust ORM.** None in the lock file; welds was tried and dropped (`DECISIONS.md`: its `save()`
  writes every column and overwrote another session's change).
- **A .NET sidecar that keeps EF for writes.** Same behaviour with no tracker, but the output is no
  longer a Rust app. Rejected.
- **Tracker only at conversion time (run it symbolically).** That is option A again: loops, `if`
  and helper calls decide at run time.

## Design

### Entities and navigations

- The context owns all tracked rows in one typed list per entity class. A tracked object in the
  handler is `Ref<T>`: a small `Copy` index. A navigation is `Option<Ref<U>>`; a collection is
  `Vec<Ref<U>>`. Cycles such as `article.Author.Followers` are only indexes. No `Rc`, no
  `Arc<Mutex<_>>` per row.
- The tracker sits in the request's `Arc<Context<C>>` behind one `std::sync::Mutex`. Generated code
  locks for one expression and copies the value out into a local. A lock held over `.await` does not
  compile (the guard is not `Send`), which is a useful guard. Two locks in one expression would
  deadlock, so the writer always emits locals first. UNVERIFIED: the trial used `&mut`, not a mutex.
- Services in the same request take the same context, so they share the tracker, as EF's scoped
  context does.
- Each entry holds: current values (the struct), original values, state, shadow column values, and
  for each collection whether it was loaded.

### The reads already converted

- `AsNoTracking` results stay plain structs, exactly as today. EF does not track them either.
- A tracked query in a request that saves returns `Ref<T>`. Identity resolution: a key already
  tracked keeps its object and its values; the database row is ignored ([identity resolution][id]).
  Then fix-up links navigations and foreign keys ([relationship changes][rel]).
- A function that must take both a plain struct and a `Ref<T>` is refused at first. So is putting a
  no-tracking object into a tracked navigation or `Add`: EF would insert it again.
- A tracked object that is returned in the response is copied to the plain struct, following only
  what is serialized or read by a computed member. A serialized cycle is refused.
- Read-only requests keep the present code.

### How statements translate

| C# | Generated |
|---|---|
| tracked query, `Include` | run SQL, `attach` each row (identity map), mark the collection loaded |
| `FindAsync` | look in the tracker first, then query |
| `Add`, `AddAsync`, `AddRange` | `add`: the graph reachable from the object becomes Added, fix-up at once |
| `Remove`, `RemoveRange` | `remove`: apply the delete rule to loaded dependents ([cascade][cas]) |
| `x.Title = v` | a plain assignment on the struct; no state work |
| `article.Comments.Add(c)` | push the index; found at the next detect |
| `SaveChangesAsync` | `save().await`; returns the count of rows written |
| `Entries().First(..).State` | detect changes, then read the state |
| save in `if` or a loop, two saves | nothing special: the call is where the C# has it |

`save`: detect changes (compare current with original, find new objects in navigations,
[change detection][det]); apply cascade and delete-orphan rules; build the whole list of commands;
if anything is unsupported stop before the first write; open a transaction (or a savepoint inside
the user's one, [transactions][tx]); run in dependency order; read generated keys back and give them
to dependents; require one affected row for each update and delete; on any error roll back and
leave the tracker as it was, including temporary keys; on success the current values become the
originals. The existing unique-error override stays.

**Command order.** Recorded from EF Core 10.0.15 (row 2942, `spikes/b2wo`, 116 cases, same on
SQLite and PostgreSQL):

1. Dependency graph, run level by level (all commands with nothing unmet form a level). Not one
   global sort.
2. Inside a level: table name (ordinal), then Deleted, Modified, Added, then key in declared key
   order. New generated keys keep (last) Add order. String keys sort by the current culture.
3. Dependencies: foreign keys, unique values freed before taken, and in a table with deletes and
   inserts the delete Removed last waits for the other deletes and the inserts wait for it.
4. A cycle throws before any statement (unique swap, Remove of a parent in a two-way reference).

Also: on an existing row the foreign key beats the navigation, on a new row the navigation wins;
Remove then Add of the same object is an INSERT that fails.

Built (slice 1): deletes only. Refused until built: string keys that decide an order, two schemas,
made GUID keys, the held-back delete (needs inserts).

Unproven (row 2942): schema names, two entity types in one table, DateTime or decimal keys; which
delete counts as last after a cascade or a detach; order of temporary keys of children found only by
change detection; string order under another ICU or invariant globalization; very large saves; SQL
Server; EF versions other than 10.0.15.

## What stays refused

An unknown must stop the conversion, never change a save.

1. **Model:** any entity the model marks "not certain" refuses every save of its context, because
   one tracker serves them all.
2. **Context and registration by allow list, not word list.** Every member of the context class and
   every call in `AddDbContext` must be one the converter knows. This replaces the `ANYWHERE` word
   list in `csharp/data/writes.rs`, which misses hooks it does not name.
3. **Entity classes:** a property setter or getter with logic, `Equals` override used by a
   collection, a custom value comparer or converter that is not on the known list.
4. **Calls:** an allow list of `DbContext`, `DbSet`, `EntityEntry` and LINQ members.
   `Update`, `Attach`, `Entry().State =`, `ExecuteUpdate/Delete`, raw SQL, `Clear`, concurrency
   tokens, database defaults, query filters on a written graph: each refused until it has a case.
5. **Reach:** a handler is taken only when every function it can reach is translated. A stub met
   after a committed save would leave half of the work done.
6. **Run time:** the tracker checks the full command list before the first write. A state it does not
   support is an error with no write.

## How it is judged

- Carry over: all cases of `spikes/b2w` (both engines) and `spikes/b2wr`. Same rule: different 0.
- Compare the statement text and order with `expected/*.sql`, not only the end rows.
- Missing cases: article edit as written; comment delete (`ThenInclude`); two queries then read a
  navigation (fix-up by query); null a navigation (optional and required); `Entries().State` and
  `HasChanges`; second save after a failed one with generated keys; failed save inside a user
  transaction (savepoint); several rows of one table with generated keys; two unrelated tables in
  both add orders; unique value swapped between two rows; owned value replaced; unchanged converted
  date; interceptor on added, modified and owned-changed rows; `Update` on a graph; orphan by
  `RemoveAll` on a backing field; HiLo.
- SQL Server, row 3004: several generated-key inserts in one save are allowed. EF sends them as a
  `MERGE` that returns each row's position; its keys followed the order of adding as on SQLite and
  PostgreSQL (`spikes/b2wo`), and the tracker's one-by-one inserts got 1, 2, 3 in that order
  (`spikes/b2sql/probe.sh`). Not the same: after a failed save the identity gap may differ.

## Existing code and the unfinished patch

| Item | Fate |
|---|---|
| `csharp/data/*` (model, dialect, save hook) | keep; it becomes the tracker's description of each entity |
| `csharp/data/writes.rs` | keep, turn word list into allow list |
| `templates/conv_db.rs` (`Context`, transactions, errors) | keep; the tracker goes beside it |
| SQL builders, save-hook and transaction code in `rules/translate/writes.rs` | reuse |
| `State`, `Tracked`, `at_top`, `alone`, `order`, `writes_only`, `lost_change` | keep until the tracker passes all current cases, then delete together |
| `rules/translate/changes.rs` | keep for plain objects |
| `row-2920-delete-wip.patch` | do not apply whole. Reuse: `ValueTask<Unit>`/`Unit.Value`, the field service with no context (needs the security look it names), its tests. Drop: the tracked-`Include`, shadow column and `Remove` parts |

## Build order

One slice is one agent session of about 80 turns (estimate). Each ends with both judges at
different 0. Counts are converted RealWorld data write handlers unless said.

| Slice | Content | Done means |
|---|---|---|
| 1 | Tracker core: entries, identity map, `Include`/`ThenInclude`, shadow columns, `remove`, delete rules for loaded rows, delete ordering, one transaction, row check; `Unit`, current-user call | article delete and comment delete convert (2 of 9); `ArticleDelete` and a new `CommentDelete` case same |
| 2 | `add`, generated keys, navigation fix-up, save inside `if`, re-read after save | favorite add/delete, follow add/delete (6 of 9) |
| 3 | `Comments.Add`, `FindAsync`, save in a loop, `AddRange` of a `Select` | comment create, article create (8 of 9) |
| 4 | detect changes, updates, `Entries().State`, `RemoveRange`, helper functions | article edit (9 of 9) |
| 5 | all `b2w` cases through the tracker; remove the old static tracking | same count not below today's (21 SQLite, 20 PostgreSQL), aim for most of 70; old code gone |
| 6 | owned types, `DateTimeOffset`, interceptor as a hook over entries | CleanArchitecture create/update/delete bodies (estimate 4 of 7) |
| 7 | domain events, remaining CleanArchitecture | 7 of 7 |
| 8-9 | Ardalis repository mapping, `Update` graph, backing fields, HiLo | eShop 11 of 11 |

"Converts" means the handler body is generated and builds. Whether its route opens stays with the
security gate and login lane.

Slice 1 is tight. If it does not fit, article delete ships alone and comment delete moves to
slice 2; say so instead of forcing it.

## Trial of the riskiest assumption

Assumption: statement-by-statement code plus a run-time tracker with indexes compiles in Rust and
produces EF's statements. Hand-written Rust, std only plus the `sqlite3` program (the project lock
file has no SQLite crate), in a temporary folder, removed afterwards.

| Case | Result against EF |
|---|---|
| `ArticleCreate` (shadow key, generated key), `ArticleDelete`, `FavoriteHandler` | write statement text equal to `b2wr/expected/sqlite.sql` |
| `CommentAddByNavigation` | equal apart from `CreatedAt`, left out of the trial model |
| `JoinAddRemove` | equal to `b2w/expected/sqlite.sql`, delete before insert |
| cascade of loaded children | same shape as `CascadeLoaded` |
| article edit with helper functions, async | compiles, future is `Send`, rows as intended; **no EF oracle**, its order is unproven |
| article edit with nothing to change | no statement |

Learned: ids into one owner avoid borrow fights, but a value must be copied into a local before the
next mutable call, so the writer must emit temporaries.

Not proven: that the converter can produce this code; the mutex form; sqlx types; PostgreSQL and SQL
Server; failures, rollback and atomicity (the trial ran a save with a generated key as separate
processes); detect changes beyond these cases.

## Consequences

- New runtime code in every generated app that saves, to be kept equal to EF. It is fixed text, so
  it is tested once and reviewed once.
- The converter gets simpler for writes: translate, do not prove the object's whole life.
- One lock and a copy per property access; fine at these sizes, not measured.
- Refusal moves from "this shape is unknown" to "this EF feature is unknown", a much shorter list.
- Stop and rethink if slice 2 cannot keep different 0 with the tracker.

## Sources

[id]: https://learn.microsoft.com/en-us/ef/core/change-tracking/identity-resolution
[rel]: https://learn.microsoft.com/en-us/ef/core/change-tracking/relationship-changes
[det]: https://learn.microsoft.com/en-us/ef/core/change-tracking/change-detection
[cas]: https://learn.microsoft.com/en-us/ef/core/saving/cascade-delete
[tx]: https://learn.microsoft.com/en-us/ef/core/saving/transactions

EF Core documentation: [identity resolution][id], [relationship changes][rel],
[change detection][det], [cascade delete][cas], [transactions][tx]. Shadow keys, owned types, value
comparers, concurrency tokens and query filters are refused or taken from the existing model code;
their pages were not re-read for this note.
