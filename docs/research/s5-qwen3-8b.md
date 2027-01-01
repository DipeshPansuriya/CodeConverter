# Third real-model run (qwen3:8b), after S5

Date: 2026-12-23. Row 2804. Run by the developer (arjun-fullstack), so the verdicts below are not an independent review. Code: commit `59e3c31`. Server: local Ollama `127.0.0.1:11434`, model `qwen3:8b`, temperature 0, only through the app's `convert`, into new output folders. Earlier runs: `baseline-qwen3-8b.md`, `s1b-qwen3-8b.md`. Behaviour was not compared by test; the C# app was not run.

## The same 20 functions

Two are written by rules, so the model is asked 18.

| | Baseline | After S1b | After S5 |
|---|---|---|---|
| Asked | 20 | 18 | 18 (mini 10, sample 8) |
| Compiled (model) | 4 | 6 | 5 (mini 2, sample 3) |
| Judged correct (model) | 2 | 5 | 4 |
| Judged different (model) | 2 | 1 | 1 |
| Of all 20: in the output and correct | 2 | 7 | 6 |
| Of all 20: in the output and different | 2 | 1 | 1 |
| Model calls | 54 | 43 | 49 |

Against S1b:

| Function | S1b | S5 |
|---|---|---|
| `ProductsController.Delete` | different (200 for 204) | correct: `StatusCode::NO_CONTENT` |
| `Order.Total` | correct | **worse: stub** (`?` inside a closure, does not compile) |
| `JwtIssuerOptions.Expiration` | correct | **worse: different**. The body now fails when `Issuer`, `Subject` or `Audience` is unset; the C# does not. **Not flagged**: an added error is not in the decided drift list |
| `OrderService.Find`, `Article.TagList`, `ToFieldName` | correct | correct |

## What the checks said on the five compiled model bodies

| Function | Flag | Judgement |
|---|---|---|
| `Delete` | statement 3 dropped as `framework_only` refused | **False alarm**: the throw is there; the model's map is wrong |
| `OrderService.Find` | statement 2 dropped as `framework_only` refused | **False alarm**: same |
| `ToFieldName` | mapped to output lines 30 and 60 of 14 | **False alarm**: the body is right, the map is invented |
| `Article.TagList` | none | correct |
| `Expiration` | none | **missed** (see above) |

No drift flag was raised in this run.

**The model's map carries almost no information.** In the replies read, `qwen3:8b` wrote `lines: [n]` for statement `n`, whatever the code said. "Accounted" for a model body therefore says little; the cross-check of literals, calls and throws is what fails, and it fails on good code too.

## Fed as replies, without a model (tests in `csharp/rules/constructs/tests.rs`)

- The two wrong bodies of the baseline (`Product.match` 4 case folds for 2 allowed; `ArticleData.TagList` a default for null) are flagged.
- The five correct bodies of the S1b run are not flagged by the drift or status check. One needed an exception in the check: `.split(..).last().unwrap_or(..)` is not counted, since a split always gives a part.
- The wrong `Delete` (no 204) is flagged.

## What the map cost

| Run | Prompt | Result |
|---|---|---|
| 1 (commit `fbbf949`) | map rules in the middle of the system message, `map` unbounded | one mini reply ran to the 300 s limit; the server was then taken as gone and 7 of 8 asked ended as stubs |
| 2 (commit `45be9e7`) | reply bounded (entries = statements, 4096 tokens) | no timeout; 3 of 18 compiled |
| 3 (commit `59e3c31`) | map instruction said last, shorter | 5 of 18 compiled (table above) |

The last prompt was chosen on these 20 functions, at temperature 0; it says nothing sure about other code.

## Without a model

| Project | S1b | S5 | Accounted (rules) |
|---|---|---|---|
| mini (39) | 3 / 14 / 22 | 3 / 14 / 22 | 11 of 17; 6 interface members have no body |
| sample (129) | 8 / 11 / 93, 17 Not needed | same | 15 of 19; 4 interface members |

With the model: mini 3 / 16 / 20, sample 8 / 14 / 90. Both outputs compile; routes closed as before (5 and 19). The pinned sample stayed unchanged (`git status` empty).
