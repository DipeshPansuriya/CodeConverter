# Fifth real-model run (qwen3:8b), with every string hidden

Date: 2026-12-23. Row 2838. Run by the developer (arjun-fullstack), so the verdicts below are not an independent review. Code: commit `24d4d76` (run A), plus the one prompt sentence of the next commit (run B). Server: local Ollama `127.0.0.1:11434`, model `qwen3:8b`, temperature 0, only through the app's `convert`, into new output folders. Earlier runs: `baseline-qwen3-8b.md`, `s1b-qwen3-8b.md`, `s5-qwen3-8b.md`, `s5b-qwen3-8b.md`. Behaviour was not compared by test; the C# app was not run.

## What changed in the prompt

The model no longer sees what any text says: each string is a `__SECRET_n__` placeholder (the rule is at the top of `conv-core/src/llm/mask.rs`). The system message says how to write a placeholder. Run B adds: a placeholder literal is a `&str`, so add `.to_string()` where a `String` is wanted.

## The same 20 functions

Two are written by rules, so the model is asked 18.

| | Baseline | After S1b | After S5 | After S5b | Row 2838 A | Row 2838 B |
|---|---|---|---|---|---|---|
| Asked | 20 | 18 | 18 | 18 | 18 | 18 |
| Compiled (model) | 4 | 6 | 5 | 6 | 5 (mini 2, sample 3) | 8 (mini 4, sample 4) |
| Judged correct (model) | 2 | 5 | 4 | 6 | 5 | 7 |
| Judged different (model) | 2 | 1 | 1 | 0 | 0 | 1 |
| Of all 20: in the output and correct | 2 | 7 | 6 | 8 | 7 | 9 |
| Of all 20: in the output and different | 2 | 1 | 1 | 0 | 0 | 1 |
| Model calls | 54 | 43 | 49 | 42 | 44 (mini 26, sample 18) | 42 (mini 24, sample 18) |

## Cost of hiding

Run A lost one function against S5b, `ProductsController.Delete`: the model passed the placeholder where a `String` is wanted and repeated that on every retry. The hint of run B brings it back. The masking is the same in A and B.

Run B also compiles `ServicesExtensions.HasRepeatedPattern` (correct, holds no string) and `Create.Handler.Validator.Check` (different: it uses `is_empty`, the source `IsNullOrWhiteSpace`, so a name of blanks passes). One run each, and the second was made after seeing the first, so the gain over S5b is not proof that the new prompt is better. The code also holds the route fixes of row 2837.

## What was checked in the output of run B

- Prompts: no text of a source string except `""`, `" "` and `"-"`; no placeholder in any file outside `.converter/`.
- Stub comments: no string value (one empty `""` is left as it is).
- `.converter/prompts` and `cache`: folders 0700, files 0600, ignored by git.
- All four outputs compile. Without the model: mini 3 converted / 8 review / 22 manual, sample 5 / 10 / 87. With it (B): mini 3 / 12 / 18, sample 5 / 14 / 83.
