# Fourth real-model run (qwen3:8b), after S5b

Date: 2026-12-23. Row 2816. Run by the developer (arjun-fullstack), so the verdicts below are not an independent review. Code: commit `0ad36a2`. Server: local Ollama `127.0.0.1:11434`, model `qwen3:8b`, temperature 0, only through the app's `convert`, into new output folders. Earlier runs: `baseline-qwen3-8b.md`, `s1b-qwen3-8b.md`, `s5-qwen3-8b.md`. Behaviour was not compared by test; the C# app was not run.

## What changed in the prompt

The statement map is gone from the instructions, the reply shape and the data (the numbered `statements` list was only there for the map). Nothing else in the prompt was changed or tuned: the code rules and the context are those of S5. The tool now judges coverage itself from the body.

## The same 20 functions

Two are written by rules, so the model is asked 18.

| | Baseline | After S1b | After S5 | After S5b |
|---|---|---|---|---|
| Asked | 20 | 18 | 18 | 18 (mini 10, sample 8) |
| Compiled (model) | 4 | 6 | 5 | 6 (mini 3, sample 3) |
| Judged correct (model) | 2 | 5 | 4 | 6 |
| Judged different (model) | 2 | 1 | 1 | 0 |
| Of all 20: in the output and correct | 2 | 7 | 6 | 8 |
| Of all 20: in the output and different | 2 | 1 | 1 | 0 |
| Model calls | 54 | 43 | 49 | 42 (mini 24, sample 18) |

Correct: `ProductsController.Delete` (now `NO_CONTENT`), `Order.Total`, `OrderService.Find`, `Article.TagList`, `ToFieldName`, `JwtIssuerOptions.Expiration`. No function is worse than in S5 or in S1b. The other 12 ended as stubs, the same ones as in S1b.

## What the checks said on the six compiled model bodies

| | Count |
|---|---|
| False alarms (drift or missing on a correct body) | 0 (S5: 3 on 5 bodies) |
| Misses | none to see: no body of this run was judged different |
| Source statements (all written functions, rules included): matched / missing / cannot tell | mini 19 / 0 / 0, sample 23 / 0 / 1 |

The one "cannot tell" is `var name = propertyName.Split('.')[^1];` in `ToFieldName`: it shows nothing that can be read on both sides.

The wrong bodies of earlier runs are no longer written, so they are checked as fixed replies in `csharp/rules/constructs/tests.rs`: the two of the baseline, the `Delete` with 200 for 204 and the `Expiration` with three added errors are flagged; a `Delete` with one statement left out names that statement.

## Without and with the model

| Project (converted / review / manual) | Without | With | Routes closed |
|---|---|---|---|
| mini (39) | 3 / 14 / 22 | 3 / 17 / 19 | 5 |
| sample (129, 17 Not needed) | 8 / 11 / 93 | 8 / 14 / 90 | 19 |

All four outputs compile. The pinned sample stayed unchanged (`git status` empty).

## What "matched" does not say

- It is presence, not behaviour. A statement whose only sign is a return is matched by any value the body gives back.
- Two statements with the same sign and one place in the code: the second is "cannot tell", not "missing".
- Added errors are read from text. Indexing and division written by the model are not seen, and the test that excuses an `unwrap` is matched by name.
- An error is allowed for each source construct that can raise one, wherever the body puts it.
