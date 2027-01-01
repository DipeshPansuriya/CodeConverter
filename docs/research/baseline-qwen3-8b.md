# Baseline: first real-model run (qwen3:8b)

Date: 2026-12-23. Row 2769. Tester: aditya-qa. Code: commit `2c88b84`. Server: local Ollama `127.0.0.1:11434`, model `qwen3:8b`, context 32768, temperature 0.

## Results

- The model was asked for **20 functions** (mini 11, sample 9). **4 ended in the output** (compiled). **2 of those 4 behave like the C#, 2 behave differently.**
- Compiled at once: 2. Compiled after a retry: 2. Ended as a stub: 16 (14 compile errors, 2 refused by the reply filter).
- Model calls: 54 (31 + 23). About 3 s per call. Mini 119 s, sample 82 s in total.
- A second run from a new output folder gave the same replies and byte-identical `src/` for both projects.
- Most failures had a context gap: the model was not told the other types' fields, the constructor signatures, static fields, or getter methods.
- **"Compiles" hid nothing but also proved nothing:** the 2 wrong bodies compiled and are marked only "Needs review".

## Counts

Report entries (converted / needs review / manual work):

| Project | Model off | Model on (both runs) | Asked | Compiled at once | After retry | Stub |
|---|---|---|---|---|---|---|
| mini | 3 / 13 / 23 (39) | 3 / 14 / 22 | 11 | 1 | 0 | 10 |
| sample | 7 / 11 / 111 (129) | 7 / 14 / 108 | 9 | 1 | 2 | 6 |

Replies and the filter (measured from the Ollama log and the report):

| Project | Calls | Replies that passed the filter | Refused | Functions with at least one reply that passed | Check rounds |
|---|---|---|---|---|---|
| mini | 31 | 25 | 6 (3 `Create`, 3 `Search`) | 9 of 11 | 4 |
| sample | 23 | 23 | 0 | 9 of 9 | 3 |

"Passed" includes replies that were asked again because they repeated failed code.

### Against the answer key (`fixtures/expected`)

| Check | Result |
|---|---|
| Sample: app functions (94 methods + 17 constructors = 111) | 111 of 111 names found per file, 0 missing, 0 extra. The report has 18 more entries, all property get/set |
| Mini: 39 functions in the key | 38 found. The local function `Discounted` has no entry of its own (it is inside `TotalsByCustomer`). The report has 1 property entry (`Order.Total.get`) |
| Source files before and after (SHA-256, mini 16 files, sample 147 files) | unchanged; sample `git status` clean |

The "111 manual" of the model-off sample run and the 111 app functions are two different numbers that happen to match.

## Correctness of the bodies in the output

"Test" is a Rust test added to a copy of the output. The C# expected value is from reading the C#; the C# app was not run.

| Function | Verdict | How known |
|---|---|---|
| `Product.match` | **Different.** C# `Tags.ContainsKey(term)` is case-sensitive; Rust compares keys ignoring case | Test: 3 pass, 1 fail (`"organic"` matches `"Organic"`) |
| `Article.TagList` (get) | Same: skips null ids, keeps order | Test: pass |
| `Edit.ArticleData.TagList` (get) | **Different.** C# returns null when the list was never set; Rust returns an empty list. The C# validator depends on that null | Test: 1 pass, 1 fail (`Some([])`, want `None`) |
| `ErrorHandlingMiddleware.ToFieldName` | Same for ASCII names (non-ASCII lower-casing not tested) | Test: 6 inputs pass |

### Good example

```csharp
var name = propertyName.Split('.')[^1];
return name.Length == 0 ? name : char.ToLowerInvariant(name[0]) + name[1..];
```
```rust
let name = propertyName.split('.').last().unwrap_or(&propertyName);
if name.len() == 0 { return Ok(name.to_string()); }
let mut chars = name.chars();
let first = chars.next().unwrap().to_lowercase();
let rest = chars.collect::<String>();
Ok(format!("{}{}", first, rest))
```

### Wrong example that compiled

```csharp
get => _tagList;                       // null stays null
```
```rust
let tagList = self._tagList.as_ref().cloned().unwrap_or_default();   // null becomes []
let tagList = tagList.into_iter().map(|s| s.to_string()).collect();
Ok(Some(tagList))
```

## Bodies that passed the filter but did not compile (judgement only, not tested)

These are stubs in the output. They show what the model gets wrong even when names are fixed.

| Function | Logic | Why it failed | Context or ability |
|---|---|---|---|
| `HasRepeatedPattern` | **Wrong**: the outer `for period` loop is gone | `period` not found (3 rounds) | Ability: the whole method was in the source |
| `TotalsByCustomer` | **Wrong**: `Decimal::new(1000, 2)` is 10.00, not 1000; discount result is thrown away | `group_by`, `RoundingMode` do not exist | Ability (Rust and `rust_decimal`) |
| `Validator.Check` | **Wrong**: `is_empty` instead of `IsNullOrWhiteSpace` | field `customer_name` (real: `CustomerName`) | Names: context. Whitespace: ability |
| `JwtIssuerOptions.Expiration` | **Wrong**: parses `Issuer` as a date | `AppError::InvalidIssuedAt` invented | Context (`IssuedAt` getter not listed) and ability |
| `Slug.GenerateSlug` | Different: null becomes `""` | 3 private regex methods missing | Context and platform (no regex crate) |
| `GetArticleTagsToCreate` | Retry is **wrong**: also adds tags that already exist | `distinct`, missing field `Tag`, type mismatch | Both |
| `GetArticleTagsToDelete` | Same logic | `String` against `Option<String>` | Context (field types of `ArticleTag`) |
| `Article.FavoritesCount` | Same logic | `.as_ref()` on a `Vec`, type not inferred | Ability |
| `Order.Total` | Same logic | `?` inside closure; `Decimal::zero` needs a trait | Ability |
| `OrderDto.From` | Unclear | `self` in a static function, invented `new` | Context (no struct fields) and ability |
| `OrderService.Find` | Same logic | `&str` given, constructor wants `String` | Context (constructor signature) |
| `OrderService.Get` | Different: wrong exception arguments | 1 argument given, 2 needed | Context (constructor signature) |
| `OrderService.List` | Unclear | field `status` (real: `Status`), no `sorted_by` | Both |
| `ProductsController.Delete` | Different: invented database-style calls | `find_by_id`, `delete`, `self.0` invented | Context (static `Products` not listed) |

## What the model needed (most important for the plan)

The list of what the prompt holds was read from the code (`rules/body.rs:657-706`): `use` lines, the owner's instance fields, and signatures of methods named in the source. The sent prompts are not saved, so their exact text is **UNVERIFIED**.

1. **Fields of every other type it touches**, with Rust names and types (`Order`, `ArticleTag`, `Create.Command`, `OrderDto`, `OrderLineDto`). Models guess snake_case.
2. **Constructor signatures**, or "build it with a struct literal" (`NotFoundException::new(entity: String, id: Uuid)`, `ApiException::new(code: i32, message: String)`). Constructors are not listed.
3. **Static fields** and their Rust form (`Products: LazyLock<Mutex<Vec<Product>>>`). `rules/types.rs:412` leaves static fields out.
4. **Properties that became methods** (`Order::Total()`, `IssuedAt()`, `TagList()`).
5. **The exact call names**, above all escaped keywords (`r#match`). The model kept writing `.match(` for all 3 calls; the refusal said "expected identifier or integer", which does not tell it what to change.
6. **Which crates and traits exist**: no `regex`, no `itertools`; `Decimal::ZERO`; rounding call for `rust_decimal`. Helper methods such as the generated regexes need a rule or a crate.
7. **An error list to use**: it invented `AppError::InvalidIssuedAt` and `AppError::InternalError`.

Context alone will not fix logic errors (lost loop, wrong decimal scale, lost null, case rules). Those need behaviour tests; a compile check does not see them once names are right.

## Filter refusals of correct code

None found. All 6 refused replies were invalid Rust: `product.match(...)` (keyword) and `format!="/orders/{}", ...)`.

## Speed and memory

Other agents compile on this Mac; load was **not recorded during the runs** (seen afterwards: 1.8 to 10.9 on 12 cores). Read the times as this machine on this day.

| Run | Calls | Model time | Per call (median / max) | Whole run | Free memory | Ollama memory | Swap |
|---|---|---|---|---|---|---|---|
| mini run 1 | 31 | 110 s | 3.3 / 11.5 s | 119 s | 34-70% (70% is before loading) | 10.3 GB | 0 |
| mini run 2 | 31 | 104 s | 3.1 / 10.1 s | 117 s | 31-36% | 10.6 GB | 0 |
| sample run 1 | 23 | 71 s | 3.0 / 5.7 s | 82 s | 31-36% | 10.9 GB | 0 |
| sample run 2 | 23 | 71 s | 3.1 / 5.7 s | 85 s | 28-40% | 10.6 GB | 0 |
| model off (mini / sample) | 0 | 0 | - | 9 / 8 s | - | - | - |

Mac: Apple M6, 34 GB. About 27-28 generated tokens per second. No prompt was cut (longest 1059 tokens).

**Estimate for 111 functions** (not measured): 2.6 to 2.8 calls per function and 8 to 10 s per function give **about 15 to 20 minutes** of model time plus the build checks. Basis: the 20 functions above, which are short. Most of the 111 sample stubs never reach the model today (types with no Rust match, service container, database) and are larger, so 30 minutes or more is possible. Memory fits; swap stayed at 0.

## Exact commands

Own copy: `git archive 2c88b84`, `.tools` linked, built with `env -u CARGO_TARGET_DIR CARGO_BUILD_JOBS=3 cargo build -p conv-app`. Each run, one at a time, each into a new folder:

```sh
CARGO_BUILD_JOBS=3 CONV_LLM_URL=http://127.0.0.1:11434 CONV_LLM_MODEL=qwen3:8b \
  codeconverter convert <source> --out <new folder> --name <mini|sample>_out
# model off: the same, plus --no-llm
# <source>: fixtures/csharp/mini (in the copy) or fixtures/cache/aspnetcore-realworld-example-app (commit 0b35992)
```

How things were observed, without talking to the model:

- A wrapper script started that command, timed its output, copied each new reply file from `<out>/.converter/cache` and each version of `<out>/src`, sampled memory, and saved the new part of `~/.ollama/logs/server.log`.
- Compile errors per round: the saved versions were laid over a second copy of the output and checked with `cargo check`.
- Behaviour tests: added to that second copy and run with `cargo test baseline_probe`. The output folders were not edited. These two steps compiled, and for the tests ran, filter-passed model text outside the tool's sandbox.

## Not verified

- C# behaviour was read, not run.
- The exact prompt text sent.
- Load on the Mac during the timed runs.
- Any model other than `qwen3:8b`, and any run on a different Ollama version.
