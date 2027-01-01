# Sixth real-model run (qwen3:8b), independent review

Date: 2026-12-23. Row 2867. Tester: aditya-qa. Code: commit `4d8bd1a`, a `git archive` copy under `/private/tmp` with its own target dir. Server: local Ollama `127.0.0.1:11434`, model `qwen3:8b`, only through the app's `convert`, into new output folders (empty cache), one run at a time. Earlier runs: `baseline-qwen3-8b.md`, `s1b`, `s5`, `s5b`, `row-2838-qwen3-8b.md`. The C# apps were not built or run. **One run; it is not proof of a trend.**

Independence: `baseline-qwen3-8b.md` (with its verdicts) and the row 2838 summary were read first, as the brief asked. The verdicts below were written from this run's C# and Rust text; no other per-function verdicts were opened.

## Result

- 8 of 18 asked functions compiled (mini 4, sample 4). 42 model calls (mini 24, sample 18).
- **Body text:** 10 of 20 are in the output and all 10 do the same as the C#. 0 different. 0 cannot tell. 10 are stubs.
- **As run:** 9 same, 1 different. `Create.Handler.Validator.Check` has a right body, but `ApiException::new` is a stub (`BE-X007`), so every rejected input panics instead of answering 400.

## The 20 functions

Verdict is for code in the output. "Stub" means there is no Rust to compare. Calls are read from the saved prompts and the repair lines of the run; they add up to the report's 24 and 18.

| Function | Status | Compiled | Calls | Verdict | Reason |
|---|---|---|---|---|---|
| `ProductsController.Delete` | review | yes | 2 | same | removes all with the id, 404 text if none, else 204 (probe) |
| `ProductsController.Search` | manual | no | 3 | stub | `Result<bool>` used as `bool`, borrow types |
| `Product.match` | review | yes (rule) | 0 | same | name ignores case, tag key does not (probe) |
| `OrderDto.From` | manual | no | 3 | stub | `Result` used as value, no `From` on the line type |
| `Create.Handler.Validator.Check` | review | yes | 2 | same body; **different as run** | `trim().is_empty()` and line count match; the exception it builds is a stub and panics |
| `Order.Total` | review | yes | 1 | same | sum of subtotals, 0 when empty (probe) |
| `OrderService.Find` | review | yes | 1 | same | 404 when missing; returns a copy, so a later change must be written back |
| `OrderService.Get` | manual | no | 3 | stub | invented `StatusCode::NotFound` |
| `OrderService.List` | manual | no | 3 | stub | wrong field names, no `sorted_by` |
| `OrderService.TotalsByCustomer` | manual | no | 3 | stub | no `group_by` |
| `OrdersController.Create` | manual | no | 3 | stub | invented `http::body` |
| `Article.TagList` | review | yes | 1 | same | skips null ids, keeps order (probe) |
| `Article.FavoritesCount` | manual | no | 3 | stub | type not inferred, same code repeated |
| `Edit.ArticleData.TagList` | review | yes (rule) | 0 | same | null stays null (probe) |
| `Edit.Handler.GetArticleTagsToCreate` | manual | no | 3 | stub | replies do not parse as Rust |
| `Edit.Handler.GetArticleTagsToDelete` | manual | no | 3 | stub | `String` compared with `Option<String>` |
| `Slug.GenerateSlug` | manual | no | 3 | stub | private regex methods do not exist |
| `ServicesExtensions.HasRepeatedPattern` | review | yes | 3 | same | both loops kept, 9 inputs give the C# answers (probe) |
| `ErrorHandlingMiddleware.ToFieldName` | review | yes | 1 | same | last part, first letter lower; non-ASCII not tried |
| `JwtIssuerOptions.Expiration` | review | yes | 1 | same | issued-at now plus `ValidFor` (probe: 300 s) |

"Probe" is a Rust test added to a second copy of the output; the C# expected value is from reading.

## `Check` and a blank name

1. The first reply used `CustomerName.is_empty()`, so a blank name passed (still in the reply cache).
2. After the build, the new check flagged it (`use s.trim().is_empty()`), the model was asked again and the new body was taken. The final report does not mention that this happened; its `drift` list is empty.
3. A wrong body does **not** end as "Converted". `verify.rs:868` marks every model body "Needs review". Shown end to end: a copy of the mini output was converted again with no model server. The cached `is_empty` body stayed, status "Needs review", with a `drift:` line under the function and "Flagged for behaviour the source does not have: 1". The terminal summary does not mention it.
4. Probe on the fixed body: `"Ann"` with one line is `Ok`; `""`, `"   "`, tab plus U+3000, and no lines all **panic** at `src/Errors/ApiException.rs:13` (`not implemented: BE-X007`). `REPORT.md` says only "written by the local model: read it" for `Check`. Today no route reaches `Check` (`Handler.Handle` is a stub).

## New check: false alarms

0. It flagged one body in this run, `Check`'s first reply, and that was really wrong. No compiled body in the final output was wrong and unflagged. One run, one flag: this says little about the false-alarm rate.

## "Before you share this app"

No secret values are shown in either section. The signing key is read from configuration (no hard-coded value); the fallback connection string is not anywhere in the output.

| Project | Section says | Check |
|---|---|---|
| mini | 0 secrets, 0 access, 2 open routes (`ping`, `DELETE`) | matches the source: no login check exists |
| RealWorld | 2 secrets, 1 access, 0 open routes | see below |

Wrong in the RealWorld section (all on the noisy side, nothing seen missing):

- `JwtIssuerOptions.rs line 14: ApiKey`: **wrong**. Line 14 is `Schemes = "Bearer"`, not a secret, and nothing named `ApiKey` is there (the C# has `ApiKey` only at `Program.cs:28`).
- `Constants.rs line 16: PASSWORD_TOO_SHORT`: not a secret, it is a validation message.
- `HasRepeatedPattern` under "decide who gets in": it tests the strength of the signing key, it does not decide access.

## Totals (converted / needs review / manual)

| Project | No model | With model |
|---|---|---|
| mini | 3 / 8 / 22 | 3 / 12 / 18 |
| RealWorld | 5 / 10 / 87 (17 not needed) | 5 / 14 / 83 (17 not needed) |

All four outputs compile. Model-off totals equal row 2838. With-model totals equal row 2838 run B.

## Against the earlier runs

| | Baseline | After S1b | After S5 | After S5b | Row 2838 A | Row 2838 B | Row 2867 |
|---|---|---|---|---|---|---|---|
| Asked | 20 | 18 | 18 | 18 | 18 | 18 | 18 |
| Compiled (model) | 4 | 6 | 5 | 6 | 5 (mini 2, sample 3) | 8 (mini 4, sample 4) | 8 (mini 4, sample 4) |
| Judged correct (model) | 2 | 5 | 4 | 6 | 5 | 7 | 8 (7 as run) |
| Judged different (model) | 2 | 1 | 1 | 0 | 0 | 1 | 0 (1 as run) |
| Of all 20: in the output and correct | 2 | 7 | 6 | 8 | 7 | 9 | 10 (9 as run) |
| Of all 20: in the output and different | 2 | 1 | 1 | 0 | 0 | 1 | 0 (1 as run) |
| Model calls | 54 | 43 | 49 | 42 | 44 (mini 26, sample 18) | 42 (mini 24, sample 18) | 42 (mini 24, sample 18) |

Earlier columns are copied from row 2838; they were not judged again, and they judged the body text.

## Commands and limits

```sh
env -u CARGO_TARGET_DIR cargo build --offline -p conv-app
CARGO_BUILD_JOBS=3 CARGO_NET_OFFLINE=true CONV_BUILD_DIR=<tmp>/build \
  CONV_LLM_URL=http://127.0.0.1:11434 CONV_LLM_MODEL=qwen3:8b \
  codeconverter convert <source> --out <new folder> --name <mini|sample>_out
# model off: --no-llm.  Rerun with no server: CONV_LLM_URL=http://127.0.0.1:9 on a copy of the mini output
```

- Exit code was 2 on every run (work left over).
- Run time: mini 156 s, sample 97 s. Another agent's `--no-llm` convert was using one core, so do not compare times.
- The probes compiled and ran model text outside the tool's sandbox, after it was read.
