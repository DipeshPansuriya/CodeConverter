# Round 3: whole-app Angular to React, and can it be 100% (ledger row 2783)

Researcher: Neha. Date: 2026-12-23. Reader: Mahesh. Adds to `gap-research-angular.md`, does not repeat it. Nothing was installed, run, cloned, uploaded or signed up to.
Marks: `[Sn]` = source list at end, opened by me (pages were read through a fetch tool that summarises, so check exact quotes before reusing them). `[vendor]` = seller's claim. `[search]` = seen only as a search summary, treat as UNVERIFIED. `[inference]` = my reasoning. `[UNVERIFIED]` = could not check.

## Page one

**Answer: "100%" is supportable only for "every file, class and statement is accounted for". It is not supportable for "builds, starts, renders, looks and behaves the same, all converted, with nobody helping". I found nobody who has shown that, and no published pass rate for any Angular to React tool** (searches were broad, not exhaustive).

| "100%" means | Can we promise it? | Why |
|---|---|---|
| Every file has an output or a stated reason | Yes, by construction `[inference]` | Our own accounting; stubs and wrapped parts must be counted apart |
| Builds | Only if we allow stubs `[inference]` | Best whole-app agent in a Java framework benchmark: 87% compile [S9] |
| Starts | Only if we allow stubs or wrappers | Same benchmark: 40% deploy, 12% tests [S9] |
| Every route renders | Target, not a promise | AWS screenshots every route, publishes no pass rate [S1] |
| Looks the same | No | One agent port: identical computed styles, yet 16 of 40 screenshots failed [S13] |
| Behaves the same | No, and cannot be proven | Only tested behaviour is checked. 60 of 88 migrations that passed all fixed checks were then broken by an adversarial verifier [S8] |

**Nearest things to "give a project, get a running React app"**
1. AWS Transform `early-access-angular-to-react-migration`: Angular 14+, mock backend, Playwright scenarios, per-route pixel diff, report [S1][S2]. Early access.
2. Lovable import: ZIP up to 250 MB, rebuilds (not converts) on TanStack Start, checks it builds and opens pages; moves database and users to Lovable's cloud [S5]. Not Angular-specific, no rates.
3. Everything else is a paste box, an agent skill with approval steps, or a small script [S6][S7][S16]-[S19].

**Ranked changes to Track A** (facts support the direction; effects are my estimate, Mahesh decides)

| # | Change | Expected effect | Confidence |
|---|---|---|---|
| 1 | Move "build, run and record the original" from A7 to right after A1, as a preflight gate. No baseline, no "same" claim. AWS does this [S1] | Setup failures surface in minutes, not after conversion. Every later step gets an oracle | High |
| 2 | Report a ladder per route: accounted, converted, wrapped, stubbed, builds, starts, renders, looks same, behaves same (tested). Never one percentage | Honest answer to "100%"; stubs cannot pass as success [S8] | High |
| 3 | Add a hybrid fallback: an unconverted component or route stays Angular, mounted inside React, clearly marked "wrapped, not converted" (details 3) | App can run from early on; converted share does not change | Medium. Needs a spike first |
| 4 | Generate the mock backend and fixed data ourselves (from recorded traffic when a backend exists, else from types and our API graph) | Pages render with no backend and no user. Proves "same against the mock" only | Medium |
| 5 | Repair loop: feed structured differences (DOM, computed style, request log), not only screenshots; spend effort on context before the loop | In a UI repair study: 46.3% repaired with structured diff vs 34.0% with screenshots, fewer new defects [S10]. Most compile fixes come in round one [S11] | Medium (other UI stacks, not Angular) |
| 6 | Audit against cheating: no `@angular/*` left in "converted" parts, stubs cannot fake a response, held-out checks, one adversarial verifier pass | Stops false green [S8] | Medium-high |
| 7 | Model tiers: rules first, strong hosted model for DI, RxJS, custom directives; promise nothing for local until measured on about 30 real components | Local 27B-class did poorly on a comparable UI port until the pipeline improved [S11] | Medium |

## Comparison

### Paste one component (not project tools)
| Tool | Input | Output | Runs app? | Price | Code leaves machine? |
|---|---|---|---|---|---|
| Syntha [S17] | paste, 4,000-char box | code text | No | free | Yes, to OpenAI `[vendor]` |
| Taskade [S18] | paste into an agent chat | code text | No | plan credits, Pro $10/month billed yearly | Yes `[inference]` |
| CodingFleet [S16] | paste, files, ZIP, GitHub import | code text; agent mode may run code | Not a project guarantee | 3 free guest runs, 20 credits/month free account | Yes to the model and, in agent mode, its sandbox |

### Whole project
| Tool | Input | Automatic | Output builds and runs? | Verification | Reported rates, who | Size shown | Price | Code upload |
|---|---|---|---|---|---|---|---|---|
| AWS Transform custom, Angular to React (early access) [S1]-[S4] `[vendor]` | local git repo; user installs packages and confirms `ng build` first | analysis, Vite, components, JSX, mock API, tests, screenshots, commits | Sample app migrated to React 18; an independent user saw theirs start [S3] | Playwright scenarios, pixel diff per route | **None** | Todo app, 60 files changed (AWS); 50 files, 5,864 lines (user) | $0.035 per agent minute; 130 min = $4.55; 152 min = $5.33 | Model runs in AWS; content may be used to improve service unless opted out [S4] |
| Lovable import [S5] `[vendor]` | ZIP, up to 250 MB | reads code, rebuilds on TanStack Start, keeps routes, moves DB and users | Says it builds and opens pages before "complete" | own check plus one sample flow | None | not stated | first build of first import free, then credits | Yes, upload and hosted |
| Cobuild `angular-to-react` Claude plugin (MIT) [S6] | repo open in Claude Code | assess, plan, one unit per run; user approves and says continue | Not promised; "cannot guarantee a bug-free migration" | read-only parity reviewer | None | not stated | user's Claude usage | to Anthropic `[inference]` |
| sonivaibhav agent skill [S7] | one page at a time, Copilot | port behind a Playwright baseline, stops at custom components | per page | Playwright baseline | None | not stated | user's Copilot | to Copilot `[inference]` |
| devashishkumar script [S19] | GitHub URL + Gemini key | file-by-file translation | No check | "review the output" | None; 0 stars | not stated | API usage | Yes, to Gemini |
| Legacyleap [S20] `[vendor]` | upload AngularJS code; lists Angular to React separately | diffs and pull requests | not stated | QA agent | "~70%" automated, own claim, AngularJS wording | not stated | enterprise, on request | not stated |

### Real migrations and demos (not products)
| Case | Size | Result | Human part |
|---|---|---|---|
| Devin port of Angular 9 Hacker News app [S12] | small PWA | 48/48 screenshots pass at 1% tolerance, never merged | bot review only |
| Second parity harness on the same repo [S13] | same app | DOM, CSS, function 59/59; screenshots 3 pass, 21 warn, 16 fail (mobile page 2718 px vs 2122 px) | author left gate red |
| Crunch-IS, Angular 12 with single-spa [S14] `[vendor]` | enterprise, size not given | 40% in React after 5 months (page also says one third) | developers review all |
| Miro, **AngularJS** removal with Claude Code [S15] | 56 PRs, about 1,101 files | done in about 30 working days, one P3 bug reached production | author approved every change; about $14,000 model spend |
| ZoomInfo (in round 1) | 938 files | agents plus humans for the last edge cases; lead Claude Opus, 15 Sonnet [S21] | yes |

## Details

### 1 and 2. What has been shown
- AWS says third-party widget libraries (Material, PrimeNG, ng-bootstrap) have no 1:1 twin and may not match pixels; NgRx, complex RxJS, resolvers, `canDeactivate`, i18n and SSR need review [S1]. Its sample used React Router v6, a Zustand store or hooks for services, React Hook Form for reactive forms [S1]. Round 1 flagged React Hook Form as unsafe for disabled controls.
- Against our approach: this AWS flow already covers mock backend, behaviour scenarios, pixel diff and report. What I did not see in it: a published pass rate, statement-level accounting, or a local-only mode.
- SWE Refactor Bench [S8] (24 Aug 2026): 20 whole-repo migrations, 520 runs, 28 (5.4%) accepted, 13 tasks never accepted. Its Vue 2 to React 18 task (2,261 lines): all 26 runs migrated, 5 passed every fixed check, 2 accepted. 30 runs across the benchmark passed all behaviour checks **without migrating anything**.
- ScarfBench [S9] (May 2026, enterprise Java): "build- or deploy-only oracles substantially overstate migration quality"; one of all agent migrations passed its full test suite.
- DesignBench [S22] (generation, not migration): Angular compile success 0.60 to 0.76 across models, far below React for most.

### 3. Closing the last part without a person
| Method | What the evidence says | Limit |
|---|---|---|
| Type-check and build repair | Claude Sonnet 4.6 rose 26% to 85% compile success with compiler feedback, 94% with a screenshot; Qwen3.6-27B only 20% to 26%. Ten rounds rescued only 3 of 80 more files than five [S11] (ArkUI port, not Angular) | Fixes compile, not behaviour |
| Screenshot comparison | Useful as detector [S1]; weak as repair feedback next to structured diffs [S10] | Height drift, fonts, data; tolerance choice flips the verdict [S12][S13] |
| Recorded runs as oracle | AWS [S1], agent skill [S7], ports [S13] all record the Angular app first | Only covers what was driven |
| Both apps side by side on identical mock data | Done in [S13] | Same |
| Adversarial verifier agents | Found counterexamples in median 17 minutes on broken work [S8] | Cost; cannot prove absence |

**Fallback: mount unconverted Angular inside React**
- Mechanism: `createCustomElement()` wraps one component; inputs become dash-case attributes, outputs become `CustomEvent`s, an Angular injector is required [S23]. single-spa runs whole apps side by side [S24].
- Day one running? For a **whole app** hosted in a React shell, very likely yes, and it is 0% converted `[inference]`. For **component by component**, not automatic:
  - Projected content is read when the element is initialised; content React adds later is not re-projected (read from source [S25]; needs a spike).
  - Re-attaching a destroyed element is a documented problem [S23].
  - Services come from the injector you pass; component-level or route-level providers above the element in a converted React tree do not exist for Angular `[inference]`.
  - Exactly one `zone.js` per page; two routers need base-href and catch-all care [S24]. Angular 21+ is zoneless by default, which removes the zone part for such apps.
  - `single-spa-angular` docs list versions only up to Angular 18 on the page I read [S24].
- Cost: both frameworks in the bundle, legacy half does not shrink until the end, duplicated API calls, two sets of test selectors (reported for AngularJS [S26]). The output still needs Angular's compiler in its build `[inference]`, and compiler-cli 22 needs TypeScript 6.0.x [S27] while Track A lists TypeScript 7.1.2 for output: **a conflict to resolve**.
- Can it be called converted? **No.** Count it as "running, not converted". The SWE Refactor Bench audit would reject a result that keeps the old stack [S8].

### 4. Path-only start
| Need | Can the tool do it alone? | What others do | Truly needs the user |
|---|---|---|---|
| Angular version | Yes: `package.json`, lock file | AWS detects version, build, routes, state, UI, API [S1] | No. Below 21: our plan needs an upgrade step first; AWS accepts 14+ and has a separate upgrade transform [S1][S2] |
| Workspace type, several apps | Yes: `angular.json` etc. `[inference]` | not documented | Only if we refuse to "convert all" |
| Node version | Detect yes [S27]; getting that Node onto the machine is an install | AWS: user needs Node 22+ [S1] | Consent to download `[inference]` |
| Package install | Mostly | AWS: user runs `npm install` [S1]. npm 12 blocks dependency install scripts unless listed in `allowScripts` [S28], so an unattended install can silently skip a native build | Approval of scripts (security choice). General agents bootstrap environments at best 62.4% overall, 57.4% on repo setup [S29] (not JS-specific) |
| Private registry | Only if a token is already on the machine | npm: token in an env var referenced from `.npmrc` [S30] | **Yes**, the token |
| Environment files | `fileReplacements` readable from `angular.json` [S31]; missing generated files can be placeholders | AWS walkthrough: user writes `{}` placeholder for `amplify_outputs.json` [S1] | **Yes** for real URLs and keys. Never invent them |
| Backend to render pages | Mock: yes, partial | AWS builds an Express mock [S1]; [S13] fixtures | Real data and server rules |
| Login | Against a mock, probably a fake session `[inference]` | Playwright saves cookies and storage after a real login [S32] | **Yes** for real accounts, SSO, MFA |
| Original does not build | Sometimes repairable `[inference]` | AWS asks user to confirm it builds first [S1] | Often. Without a running original there is no behaviour baseline |

So "user only sets a path" can hold for: a self-contained app, public packages, a supported or upgradable version, mocks accepted as the backend. Otherwise the tool should ask once, up front, with the exact list, and continue with what it can.

### 5. Model tier
| Evidence | Result | Cost |
|---|---|---|
| SWE Refactor Bench, whole repo, not Angular [S8] | Opus 5 best 47.0/100, 5 of 20 accepted; Sonnet 5 best 15.0, 1 of 20; Qwen 3.8 Max (hosted) 10.0; Kimi K3 19.5 | about $74.90, $11.90, $14.50, $28.90 per task |
| ArkUI port [S11] | Qwen3.6-27B: 0% zero-shot, 20% with repair; 70% and 64% once the pipeline cut entry errors from 58.3 to 4.8 per file. Large models 85% to 100% | not given |
| DesignBench [S22] | Small open models compile worst (Qwen-7B about 0.13) | not given |
| AWS [S1][S3] | tiny Todo app | $4.55 to $5.33 |

No published result for any local 32 GB model on Angular to React `[UNVERIFIED that none exists]`. The reading that fits the evidence `[inference]`: local is credible for small, tightly framed pieces after rules have done the structure; whole-component judgement needs a strong hosted model. Measure before promising.

## Not covered, and how to close it
1. AWS tool's real pass and pixel-diff figures: needs a run on a public app (AWS account, upload, money: owner approval).
2. Hybrid fallback: spike on RealWorld with projection, DI, router, TypeScript 6 vs 7.
3. No Angular-to-React pass rate exists to quote; only our own benchmark on 2 or 3 public apps can give one.
4. Not opened: Replit, Bolt, v0 conversion behaviour; GitHub Copilot modernisation for front ends; a paper reporting 54.1% full functional coverage for generated React apps `[search]`; EnvBench numbers `[search]`.

## Sources (opened 2026-12-23; dates are publish or update dates where shown)
- S1 AWS blog, Angular to React with Transform custom (2026-10-05) `[vendor]`: https://aws.amazon.com/blogs/migration-and-modernization/migrating-your-angular-applications-to-react-using-aws-transform-custom/
- S2 AWS-managed transformations list (undated): https://docs.aws.amazon.com/transform/latest/userguide/transform-aws-customs.html ; pricing: https://aws.amazon.com/transform/pricing/
- S3 User slide deck, Japanese (2026-04-01): https://speakerdeck.com/0air/ainiyorida-fu-niqiang-hua-sareta-aws-transform-customwohong-tutemiru
- S4 https://docs.aws.amazon.com/transform/latest/userguide/data-protection.html and `.../service-improvement.html`
- S5 https://docs.lovable.dev/features/projects/import-project.md (undated) `[vendor]`
- S6 https://github.com/cobuild-tech/cbx-plugins/tree/main/angular-to-react (undated)
- S7 https://github.com/sonivaibhav/migration-agent-skill/blob/main/angular-to-react-agent-skill/README.md (undated)
- S8 SWE Refactor Bench, arXiv 2608.23564 (2026-08-24), first 100,000 characters: https://arxiv.org/html/2608.23564v1
- S9 ScarfBench, arXiv 2605.06754v2 (2026-05-18), first 100,000 characters: https://arxiv.org/html/2605.06754
- S10 LiveWorkspace, arXiv 2611.12112 (2026-11): https://arxiv.org/html/2611.12112
- S11 ArkUI migration with feedback, arXiv 2606.07085 (2026-06), first 100,000 characters: https://arxiv.org/html/2606.07085
- S12 https://github.com/COG-GTM/angular2-hn/pull/321 (opened 2026-06-10, closed 2026-09-23)
- S13 https://github.com/COG-GTM/angular2-hn/pull/323 (closed 2026-09-23)
- S14 https://crunch-is.com/case-study/ai-powered-migration-from-angular-to-react-using-microfrontends/ (undated)
- S15 https://miro.com/articles/engineering/how-miro-got-rid-of-angular-in-thirty-working-days/ (2026-11-23)
- S16 https://codingfleet.com/code-converter/angular/react/
- S17 https://syntha.ai/converters/angular-to-react
- S18 https://www.taskade.com/convert/coding/angular-to-react
- S19 https://github.com/devashishkumar/app-language-coverter
- S20 https://www.legacyleap.ai/services/angularjs-migration/
- S21 https://engineering.zoominfo.com/experience-with-multi-agent-ai-for-framework-migration-at-zoominfo (2026-04-08)
- S22 DesignBench, arXiv 2506.06251v3 (2026-03-15): https://arxiv.org/html/2506.06251
- S23 https://angular.dev/guide/elements
- S24 https://single-spa.js.org/docs/ecosystem-angular/
- S25 https://github.com/angular/angular/blob/main/packages/elements/src/component-factory-strategy.ts (`initializeComponent`, line 202 on main) and `extract-projectable-nodes.ts`
- S26 https://cutover.com/blog/angularjs-to-react-migration-production-frontend (2026-12-10)
- S27 https://angular.dev/reference/versions
- S28 https://docs.npmjs.com/cli/v12/commands/npm-install-scripts
- S29 SetupBench, arXiv 2507.09063: https://arxiv.org/html/2507.09063
- S30 https://docs.npmjs.com/using-private-packages-in-a-ci-cd-workflow
- S31 https://angular.dev/tools/cli/environments
- S32 https://playwright.dev/docs/auth
