# First counts on two large projects ("before S7")

Date: 2026-12-23. Row 2820. By Aditya (QA). Code: snapshot of commit `d6ffcc8` (its `crates/` includes `0ad36a2`; uncommitted builder work left out). No model (`--no-llm`).

## Short answer

- **Neither converted project builds.** So nothing is checked by a build and no function counts as built.
- No crash, no memory or time problem: at most 42 s and 1.3 GB.
- No route was reported open, so there was no wrongly open route. On `eShopOnWeb` the tool found **no routes at all** and did not say so.
- Both sources unchanged.

## The projects

| | `SimplCommerce` (held out) | `eShopOnWeb` (building) |
|---|---|---|
| Folder (git-ignored) | `fixtures/heldout/SimplCommerce` | `fixtures/cache/eShopOnWeb` |
| Commit | `3472ba02a6f2d9b6bdca7f7fb84957176aa799dc` | `67db98fcad9b428b5eaa82e7b9610bf4538b6cad` |
| Licence file, its text | `License.txt`, Apache License 2.0 | `LICENSE`, MIT License |
| Size with `.git`; tracked files | 414 MB; 1,992 | 17 MB; 809 |
| C# files / lines / code lines, all | 814 / 60,799 / 48,045 | 470 / 25,765 / 20,587 |
| without tests | 797 / 59,017 / 46,904 | 302 / 13,210 / 10,487 |
| without tests and migrations | 790 / 36,693 / 29,749 | 284 / 9,208 / 7,379 |

Cloned from GitHub at depth 1, hooks off, no submodules (neither has any), LFS content skipped, symlinks off. Never built or run. "Code lines" leaves out blank lines and `//` comment lines. Tests are folders whose name ends in `test` or `tests`. Without tests and migrations `eShopOnWeb` is **below** 10,000 lines.

## Time and memory (whole process tree, sampled every 0.2 s)

| Command | `SimplCommerce` exit, time, peak | `eShopOnWeb` exit, time, peak |
|---|---|---|
| `scan` | 0, 0.9 s, 37 MB | 0, 0.2 s, 3 MB |
| `analyze` | 0, 1.1 s, 122 MB | 0, 0.5 s, 35 MB |
| `convert --no-llm` | **1**, 41.8 s, 1,349 MB | **1**, 41.1 s, 1,120 MB |
| `status`, `report` | 0, 0.2 s | 0, 0.2 s |

Times of 0.2 s are the sampling step.

## Ladder and counts

| | `SimplCommerce` | `eShopOnWeb` |
|---|---|---|
| Source files converted / left out | 796 / 18 | 301 / 169 |
| Functions | 1,574 | 553 |
| Converted | 58 | 37 |
| Needs review | 80 | 22 |
| Manual work | 1,425 | 465 |
| Not needed | 11 | 29 |
| Has code | 138 | 59 |
| Builds | **0 (project does not build)** | **0 (project does not build)** |
| Not checked by a build | 1,563 | 524 |
| Starts, served by Rust, proven same | not measured | not measured |
| Routes found by `analyze` | 307 (97 with an unresolved link) | 0 |
| Routes reported open / closed | 0 / 305 | 0 / none listed |

### Manual work by code (each function once)

| Code | `SimplCommerce` | `eShopOnWeb` |
|---|---|---|
| X008 type with no Rust match | 591 | 118 |
| X007 no rule yet | 300 | 182 |
| X006 virtual and override | 134 | 96 |
| X003 service container | 222 | 33 |
| X002 database code | 97 | 5 |
| X014 | 2 | 8 |
| W001 or W011 only | 7 | 0 |
| no code | 72 | 23 |
| **Total** | **1,425** | **465** |

A function with `BE-W001` and an X code is counted under the X code.

## Totals that disagree

| What | `SimplCommerce` | `eShopOnWeb` |
|---|---|---|
| Functions: `analyze` and graph, then `status` and report | 1,575 and 1,574 | 557 and 553 |
| Functions: `scan` | 1,574 | 553 |
| Routes: `analyze`, then `convert` | 307 and 305 | 0 and 0 |

"Converted" (58 and 37) is still shown although no build checked any of them.

## Open routes

None reported open on either project, so no C# had to be read for an open route. `SimplCommerce`: all 305 generated handlers answer "not converted".

## Graph page, larger project

`SimplCommerce` `graph.html` (703 KB): opens, **17 boxes** at the top (limit 30), load 21 ms from `127.0.0.1` on this computer, 180 page elements, no sideways scroll at 1,200 px.

## Defects (not fixed)

**B1. Converted project does not build (blocker for the ladder), both projects.**
`eShopOnWeb`, smallest case: an ASP.NET project whose `Program.cs` holds `public enum Level { Info = 0, Error = 1 }`; run `convert --no-llm`.
Expected: builds. Actual: exit 1, `error[ambiguous_associated_items]`. In `eShopOnWeb` the first such place is the output of `src/BlazorAdmin/Services/ToastService.cs` (`ToastLevel.Error`): the generated `impl TryFrom<i32>` has `type Error` beside the variant `Error`.
`SimplCommerce` also does not build. Its compiler errors are held by QA under the held-out rule.

**B2. FastEndpoints and Razor Pages routes are missed with no word (high), `eShopOnWeb`.**
26 files under `src/` declare `Endpoint` or `EndpointWithoutRequest` classes with `Get("api/...")` and the like, and 12 `.cshtml` files start with `@page`. `analyze` says `Routes: 0`; neither `ANALYSIS.md` nor `REPORT.md` says these styles are not supported.

**B3. A Blazor browser app is converted as part of the server (low), `eShopOnWeb`.** `src/BlazorAdmin` code-behind is in the output.

## Not done here

No model run, no behaviour check, no independent call-accuracy labelling on either project.
