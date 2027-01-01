# Second real-model run (qwen3:8b), after S1b

Date: 2026-12-23. Row 2793. Run by the developer (arjun-fullstack), so the verdicts below are not an independent review. Code: commit `e925fa6`. Server: local Ollama `127.0.0.1:11434`, model `qwen3:8b`, temperature 0, through the app's own `convert` command into new output folders. Old numbers: `baseline-qwen3-8b.md` (commit `2c88b84`).

## The same 20 functions

Two of the 20 (`Product.match`, `Edit.ArticleData.TagList` get) are now written by rules, so the model is asked 18.

| | Baseline | Now |
|---|---|---|
| Asked | 20 (mini 11, sample 9) | 18 (mini 10, sample 8) |
| Written by rules instead | 0 | 2 |
| Refused by the reply filter, ended as a stub | 2 | 2 (`GetArticleTagsToCreate`, `HasRepeatedPattern`) |
| Did not compile, ended as a stub | 14 | 10 |
| Compiled (model) | 4 | 6 (mini 3, sample 3) |
| Judged correct (model) | 2 | 5 |
| Judged different (model) | 2 | 1 (`ProductsController.Delete`) |
| Of all 20: in the output and correct | 2 | 7 (5 model, 2 rules) |
| Of all 20: in the output and different | 2 | 1 |
| Model calls | 54 | 43 (mini 25, sample 18) |

Whole run: mini 166 s, sample 86 s (other agents were compiling; load not recorded during the runs).

## Verdicts, by reading the C# and the Rust

No behaviour tests were run this time, and the C# app was not run. A compile is not correctness.

| Function | Verdict |
|---|---|
| `Order.Total` | Same: sums `Subtotal()` of the lines from zero |
| `OrderService.Find` | Same for this function: not found gives the same exception. It returns a copy, as the rule-written signature says, so a caller's change to it does not reach the store |
| `ProductsController.Delete` | **Different**: C# `NoContent()` is 204, the Rust answers 200 with an empty body |
| `Article.TagList` | Same: skips null ids, keeps order |
| `ErrorHandlingMiddleware.ToFieldName` | Same for ASCII names; non-ASCII lower-casing not checked |
| `JwtIssuerOptions.Expiration` | Same: issued time plus `ValidFor` (was a stub) |
| `Product.match` (rule) | Same: ignore-case on the name, exact key. A few rare Greek letters may fold differently from .NET (W009) |
| `ArticleData.TagList` get (rule) | Same: returns the list or null |

## What still fails

- `?` missing on calls that return `AppResult` (`Search`, `OrderDto.From`), although the context says it.
- Iterator habits from other languages (`group_by`, `sorted_by`), `&T` against `T`, `&str` against `String`.
- Logic the model drops or cannot write (`HasRepeatedPattern`, `GenerateSlug` with generated regexes and no regex crate).
- `NoContent()` has no line in the context; the one wrong body comes from that.

## Without a model

| Project | Baseline: converted / review / manual | Now |
|---|---|---|
| mini (39) | 3 / 13 / 23 | 3 / 14 / 22 |
| sample (129) | 7 / 11 / 111 | 8 / 11 / 93, plus 17 Not needed (S1) |

At the S1 commit the sample was 8 / 10 / 94 and 17 Not needed (names and reclassification). S1b moves one function by rule in each project: `Product.match` (mini) and the `TagList` getter (sample), both marked Needs review. With the model: mini 3 / 17 / 19 (was 3 / 14 / 22), sample 8 / 14 / 90 (was 7 / 14 / 108). Both outputs compile. The pinned sample stayed unchanged (`git status` clean).
