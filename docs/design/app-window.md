# App window: design decisions (row 2840)

Prototype: [app-window.html](app-window.html) (offline; the strip under the window is for the prototype only). Pictures: [app-window/](app-window/). Design only, no code under `crates/` changed.

## Decisions
- One path: choose folder, Start, watch, result. Every question has a safe default, so Start alone works. Consent boxes (run old app, download) start unticked.
- At most one primary button per screen. Working has none: Stop is never the thing to press by default.
- The result starts with one sentence, then one small block per web address: tick and green = new code proven; dash = old app answers; dashed empty = not ready. Above about 60 addresses use one split bar with the same words.
- Green means proven only. Converted-but-not-proven is blue, things for you are amber, nothing is red. Colour always has words or a shape beside it.
- Nothing works yet: say so, say the old app was not changed, make "See what needs you" primary, turn Run off and say why.
- "What needs you" is grouped by cause, biggest first, each with a next step. No codes. Function names appear only after "Show".
- No arrows anywhere. Map = parts in plain names; one part shows "Used by | this | Uses".
- Names wrap in full. Paths break after `/`. Nothing is cut at the start.
- Keyboard: every control is a real button, radio or box; visible focus; Esc goes back.

## Numbers in the prototype
- Measured ([phase1.md](../results/phase1.md), eShopOnWeb): 26 addresses, 0 answer; 481 functions, 19 converted, 6 to check, 456 left (181, 110, 96, 33, 23, 8, 5). 7 tables and the function names and code come from the tool's output on the same project.
- Invented, marked "example": the good result (12 and 14, 340 requests), progress, download sizes, recent list, counts per part. The good-result "needs you" rows and Rust body are examples too.
- The good result needs the Rust front and the old-app comparison (not built yet). Until then "old app answers" must not be shown.

## graph.html now (same style, no egui)
1. Overview: replace boxes and arrows with part tiles ("7 of 90 converted" plus one ring or bar). Click: three columns, "Used by | this part | Uses".
2. Plain part names with the folder under them, wrapped, never cut at the start; fit the width (no cut-off column).
3. Drop the hatched bars and the symbols. Blue = converted, grey = rest, green only when proven, always with words.
4. Words: "parts" for modules, "left for you" for manual work; move "declarations without a body", codes, "Could not be read" and "Left out on purpose" behind one "More" link.
5. First line says whether any address answers. Totals must equal the report (phase1 defect D4 is still open).
6. Keep the full graph behind one link.

## Waits for the window
Folder drop and picker, recent list, "Before we start", live progress and Stop, Run, Open folder, open in editor, the side-by-side function view.

## egui parts needed
| Need | egui / eframe |
|---|---|
| Frame | `TopBottomPanel` (header, footer), `CentralPanel`, `ScrollArea`, `Frame`, `columns`, `Grid` |
| Controls | `Button` (filled = primary; disabled), `RadioButton`, `Checkbox`, `Hyperlink`-style button, `CollapsingHeader` (cause rows, details), `ProgressBar` |
| Drawn by us | rings, tick and dash blocks, dashed borders (`Painter`: lines, arcs as point paths, `Shape::dashed_line`) |
| Input | `dropped_files`; folder picker needs a crate such as `rfd` (new dependency, ask first) |
| Theme | two `Visuals` sets, follow the system; default font is egui's own |
| Screen readers | AccessKit feature; give drawn widgets a `widget_info` label |

Crate and API names above were not checked against current docs: check them in step U1.

## Version 2: two directions ([app-window-v2.html](app-window-v2.html), pictures in [app-window-v2/](app-window-v2/))
| | A Guided | B Studio |
|---|---|---|
| Idea | one thing at a time, old app to new app, next action named | side bar, live code, list with detail; dark first |
| Good | nothing to learn; same one path as "set path, start" | feels most like a pro tool; Try it on the result; quick to move around |
| Weak | long lists scroll; a return user sees less at once | more on screen, near the dense look rejected twice; four sections for a one-job tool |

**Recommendation: A.** The job is one path, so navigation is extra to learn. A keeps one main button and still shows the smart parts (found card, live C# to Rust, Try it, Let AI try). Take B's dark theme into A (already in the prototype).
Against version 1: more visual, larger type, answers before questions, live code, search and undo. The price: more drawing code, and more on screen than version 1.

**Not built yet (not said on the screens):** the window; comparing with the old app and the Rust front, so "old app answers", "proven" and real old answers in Try it; AI try from the window, its price estimate and undo; side-by-side view; search. Time left is shown only after 10 AI-written functions (PLAN-V2 7); until then only time passed.
Counts: eShopOnWeb third run ([phase1.md](../results/phase1.md), causes from its report): 15 written, 6 to check, 392 left (161, 108, 78, 18 other, 15, 7, 5), 26 addresses, 0 answering. Marked "example": later result, timing, price, old-app answer, AI success count, recent list. Progress counters on Working move for show.

**Toolkit: stay with egui 0.38** (0.38.1, MIT or Apache-2.0). It can draw both: frames with shadows, `animate_bool`/`animate_value` for motion, Modal sheets, coloured code with `LayoutJob` or `egui_extras` highlighting, sharper text since 0.34/0.35, AccessKit on by default in eframe. Costs: rings, dots, journey and icons are painted by us and need `widget_info` labels; centring is manual; no system font by default (bundling one is a new asset, ask). B costs more than A (side bar, list with detail). Shadow, Modal and highlighter details were not checked in current docs: spike in U1.
Fallback only if the spike fails: **Slint** 1.19.1 (mature; GPL-3.0, or royalty-free if the app says it uses Slint, or paid; a second UI language to learn and more work to join to our code). Not iced 0.14.0 (MIT): its own README says experimental.

## Built (row 2880, `crates/conv-window`)
Look A with egui 0.38.1: `cargo run -p conv-window` (binary `codeconverter-window`, optional folder argument). Pictures: [app-window-u1/](app-window-u1/), drawn without a window by the UI tests (`CONV_PICTURES=<folder> cargo test -p conv-window pictures -- --ignored`, then bmp to png; `small-*` are 600x480). `--shots` still takes them from a real window.

Differences from the prototype, because the tool does not know or cannot do these yet:
- No old-app comparison, "proven", Try it, price, AI undo or time left. Blue means "has real Rust code".
- Working shows the current item and two measured counts, not live C# to Rust.
- "Read one side by side" hides text in quotes and comments (C# places from the parser; a file it cannot read surely shows no code), opens both sides at the function, marks it and says "Not written yet" with the reason.
- AI choice: local model, or none.
- Run (`cargo run`, 127.0.0.1:5080, or a free port if that is taken) is offered only when at least one web address has real code that does not stop part way. Its bar is on every screen: Starting, Running (only once the app itself says it listens) or Failed with the reason, a working address, Stop and the login-check warning.
- The next step of each screen is in a bar at the bottom, so it is in sight in a small window.
- The same three words everywhere: converted; written, please check; left for you. Declarations without a body are not "to write".
- A path can be typed or pasted; `crates/conv-window/src/ui_tests.rs` keeps keyboard use, names, numbers and run states checked.
- Fonts come from the computer (see DECISIONS 22).

The egui names in "egui parts needed" above were written before the code; the code is the reference now.
