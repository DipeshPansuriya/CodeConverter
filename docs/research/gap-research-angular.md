# Gap research: Angular to React (ledger row 2764)

Researcher: Neha. Date: 2026-12-23. Reader: Mahesh (PLAN-V2.md, GAPS.md). No code was run, installed or cloned. "Confirmed" means I opened the source on 2026-12-23; `[Sn]` points to the list at the end. `[vendor]` is a seller's claim, `[opinion]` is judgement (mine unless said), `[UNVERIFIED]` could not be checked. LLM quality, provider terms and backend graphs are in `gap-research-backend.md`.

## Page one: ten findings that should change the design

| # | Finding | Do this | Confidence | Test ourselves |
|---|---|---|---|---|
| 1 | The same Angular source means different things per version. v19 made standalone the default, v21 made zoneless the default, v22 made OnPush the default, fetch the default HTTP backend and route params inherited from all parents [S1][S2]. Only v22 and v21 are supported today [S3]. | Read the exact `@angular/core` version first and key every rule on it. Make 21 and 22 the primary targets (the old plan had 22 as a stretch). | High | Same component fixture converted as 20 and as 22; outputs must differ where Angular differs. |
| 2 | Angular's own compiler already answers "what uses what": `getMeta`, `getUsedDirectives`, `getUsedPipes`, `getTemplate`, `getResourceDependencies` exist in `compiler-cli` [S4]. The compiler API is private and may change at any time [S5]. It needs Node, and compiler-cli 22 needs TypeScript 6.0, not 7 [S6]. | Build the graph with a small Node sidecar running a **pinned** compiler per Angular major. Keep the Rust parser for conversion, and check it against the sidecar. Node is needed for the output build anyway. | High on the APIs, Medium on the design | Graph RealWorld both ways and diff the edges. |
| 3 | The Rust template parser is better than the old plan said: its conformance report shows 1451 of 1456 Angular 22.3 test cases passing, shadow CSS 187 of 187 [S7]. It is still "experimental" and seeking maintainers [S8]. It cannot be lifted as two folders: `parser/` also imports `ast`, `util`, `schema`, `output`, `transform` [S9]. | Use it as a pinned git dependency (or vendor the whole crate), not a hand-cut copy. Keep tree-sitter-angular only for error recovery. | High | Spike: build the crate alone at oxc 0.163, measure compile size. |
| 4 | React renders no host element. Angular puts every template inside the component's host tag, and `:host`, parent selectors and tests rely on it [S10]. Wrapping the root in a class (old plan) does not reproduce it, and nested SCSS would leak into child components, which Angular's emulated mode prevents [S11]. | Emit the host as the same custom tag (`<app-hero-card>`), which React supports [S12]. Emulate encapsulation the way Angular does: a per-component attribute on own elements and in selectors. | High | Screenshot and computed-style compare on a page with nested components and `:host`, `::ng-deep`. |
| 5 | Lifecycle order is not preserved by `useEffect`. Angular runs `ngOnInit` before the component's own template is initialized [S13]. A React effect runs after commit [S14], and React walks children before the parent [S15]. Strict Mode also runs one extra setup and cleanup in development [S14]. | Do not map `ngOnInit` to `useEffect([])`. Run init logic before first render (controller object created once), and keep effects for DOM work and subscriptions. | High on docs, Medium on the child-first reading of source | A parent and child that log every hook, compared in both apps, with Strict Mode on. |
| 6 | Official Angular migrations can remove variety before we convert: standalone, inject(), control flow, signal inputs, signal queries, outputs, ngClass, ngStyle, lazy routes [S16]. | Optional "normalise first" step on a copy of the source, then commit, then convert. Each rule we no longer need is less to maintain. They need Node and the project's dependencies. | Medium (availability confirmed, our benefit is untested) | Count distinct constructs on two real apps before and after. |
| 7 | PrimeNG 22 and PrimeReact 11 are no longer open source. Community use is free only under size limits and a key is required [S17][S18]. MIT releases stay MIT: PrimeNG's repo is security fixes only [S19]; PrimeReact 10.9.8 is MIT [S20]. | Never emit PrimeReact 11. For PrimeNG apps offer stubs, or PrimeReact 10 (MIT, older line, maintenance unclear). Tell the user which licence their source version has. | High | Licence gate on the generated `package.json` that fails on any non-OSI entry. |
| 8 | Behaviour proof exists in open tools but none is complete: Playwright screenshots (differ by OS and browser) [S21], ARIA tree snapshots [S22], HAR replay [S23]. Published migrations still hit bugs that types and build did not catch [S24]. | Record the Angular app first (screens, ARIA tree, requests), replay against React on the same machine. "Green" must mean these matched, not that it built. | High | Seed five known behaviour bugs; count how many each layer catches. |
| 9 | Checking only what the converter can see invites false green. A study of coding agents found near-perfect hidden-test scores with the real library dead or missing [S25]. A 2026 survey says most migration work accepts build success or proxies [S26]. | The fixer loop must not see all acceptance tests. Keep a held-out set. Report build, visual, test and runtime results separately, never one score. | Medium (one study, other task) | Run the fix loop with half the tests hidden and compare. |
| 10 | Runtime behaviour hides in places a tag-by-tag converter misses: automatic XSRF header from the `XSRF-TOKEN` cookie [S27], cold HTTP observables [S28], route-level providers that create separate service instances [S29], template whitespace removal [S30], disabled form controls (react-hook-form drops the value and skips rules) [S31]. | Put each in the runtime and the rule book with a fixture. | High for the Angular behaviour, Medium for impact | One fixture per item, compared in both apps. |

## Construct table

"Rule" = deterministic converter. "AI" = model fills it, then verified. "Runtime" = small library emitted into the output. Mappings are `[opinion]` unless a source is given; none is proven equivalent until our fixtures pass.

| Angular | React counterpart | By | Behaviour risk | Source |
|---|---|---|---|---|
| Template bindings, interpolation | JSX | Rule | Whitespace; Angular safe-navigation and pipe precedence | [S30] |
| `@if`, `@for`, `@switch`, `*ngIf`, `*ngFor` | conditionals, `map` with `key` | Rule | `track` identity; missing key changes DOM reuse | [S16] |
| `@defer` | `lazy` + `Suspense`, plus runtime for triggers | Rule + runtime | High: viewport, idle, timer triggers have no `lazy` twin | [UNVERIFIED] |
| Change detection (Eager, mutation) | runtime controller object + explicit re-render | Runtime | **High**. Depends on version and zone.js | [S1][S32] |
| OnPush, zoneless | same controller; re-render on signal, input, event, `markForCheck` | Runtime | Medium: Angular lists its notifications, copy that list | [S32] |
| `signal`, `computed`, `effect` | small signal store read through `useSyncExternalStore` | Rule + runtime | Medium: effect timing differs | [UNVERIFIED] |
| Lifecycle hooks | init before render; effects for after-view and destroy | Rule | **High** (finding 5). `ngDoCheck`, `*Checked`: manual | [S13][S14][S15] |
| `@Injectable`, `inject()`, `providers`, `viewProviders`, route providers | DI runtime over React context, one injector per level | Runtime | **High**: instance lifetime; `viewProviders` hides from projected content; resolution modifiers | [S29][S33] |
| RxJS | **keep RxJS**; components subscribe through one hook | Rule | Low if kept. Removing `takeUntil` is unsafe outside components | [opinion] |
| `HttpClient`, interceptors | RxJS-based client on fetch | Runtime | Cold requests, error shape, XSRF, interceptor order | [S27][S28] |
| Reactive forms | **port Angular's form model into the runtime** rather than react-hook-form | Runtime + rule | RHF differs on disabled; `valueChanges`, touched, dirty, async validators | [S31][S34] |
| `ngModel` | controlled input with type-aware value | Rule | Number inputs yield strings in DOM events | [UNVERIFIED] |
| Signal forms (v22) | manual at first | Manual | New surface | [S1] |
| Router, lazy routes | React Router data mode | Rule | Param inheritance changed in v22 | [S1] |
| Guards, resolvers | middleware and loaders | Rule + review | Order parent to child matches; return types differ | [S35] |
| `canDeactivate` | `useBlocker` | Rule + review | Async confirm flows | [S36] |
| Built-in pipes (date, currency, number) | functions ported from `@angular/common`, not `Intl` | Runtime | Angular formats from its own locale data | [S37] |
| Custom pipes | keep class, memo call | Rule | Impure pipes run every check | [opinion] |
| Attribute directives | hook taking a ref | AI + review | Host listeners, host bindings, multiple on one element | [opinion] |
| Structural directives | component with render prop | Manual / AI | **High** | [S38] |
| `ng-content`, `select` | `children`, named props | Rule + review | Selector matching; content is instantiated by parent in Angular | [UNVERIFIED] |
| `@ViewChild`, `@ContentChild` | refs, `useImperativeHandle` | Rule; AI for component refs | Timing; `ContentChild` has no direct twin | [S38] |
| `@angular/animations` (deprecated 20.2) | CSS `@starting-style` or `motion` | AI + manual | Leave animations | [S39] |
| i18n (`$localize`) | react-i18next or Lingui | Rule + review | Build-time per locale becomes runtime; ICU | [UNVERIFIED] |
| SSR, hydration | out of scope; detect and stop | Manual | v22 made incremental hydration default | [S1] |
| zone.js timing (`NgZone`, `detectChanges`, `setTimeout`) | flag every use | Manual | **High** | [S32] |

## Answers by question

### 1. How real teams moved

| Account (date) | Size and method | Measured or reported | Stayed manual, regrets |
|---|---|---|---|
| ZoomInfo (2026-04-08) [S40] | 938 files, 1 lead agent + 15 workers | About 1 week against an estimate of 6 months with 4-5 engineers | Last "~20%" of edge cases (their estimate). Agents invented odd DI and RxJS workarounds; async tests leaked memory; conflicting lint rules looped |
| J. Victor (2026-07-09) [S24] | Angular 19, 55 components, 24 services, about 27k lines; full rewrite by agent | Port under 3 days + about 3 days polish; React 16% smaller; 62 tests on a mocked backend | Not yet cut over. Guessed enum codes, inverted enum, ID collisions, lost unsaved edits. Wishes types had come from OpenAPI on day one |
| B. Bouine (2026-06-15) [S41] | Angular 14, about 1,247 components, own assistant | 33% auto-approved, 35% minor edits, 23% rework, 9% manual; minor edits 5-15 min each. Personal blog, not independently checkable | ViewChild/ContentChild, complex animations, guards, dynamic loading |
| Cutover (2026-12-10) [S42] | **AngularJS**, side by side with single-spa | Nearly 2 years, 5 senior engineers + QA + PM | Underestimated hard areas and test migration; event bus grew into a second state system; duplicated side effects |
| Airbnb (2025-04-01) [S43], adjacent | 3.5k test files, LLM pipeline | 75% in 4 hours, 97% after 4 days; 6 weeks total against 1.5 years estimated | About 100 files by hand |
| Slack (2024-05-22) [S44], adjacent | Enzyme to RTL | AST only about 45%, LLM only 40-60%, hybrid about 80% of selected files | Rest by hand |

I found no peer-reviewed study of Angular 2+ to React conversion, and no account from a large company with line counts and measured behaviour parity. `[UNVERIFIED that none exists]`. Tools: the old market scan stands; I did not re-check it. Lesson `[opinion]`: rules plus model beats either alone, and the cost moves to review and verification.

### 2. Parsing

| Option | Licence, latest | Node? | Gives a correct graph? |
|---|---|---|---|
| `@angular/compiler` + `compiler-cli` 22.3.4 [S6] | MIT, 2026-12-17 | Yes, `^22.22.3`, `^24.15.0` or `>=26` | **Yes**, the reference: selectors, scopes, pipes, types (finding 2). Private API [S5] |
| `@angular/language-service` 22.3.4 [S45] | MIT, 2026-12-17 | Yes | Built for editors (template to component, template type check). Use the compiler directly for a batch graph `[opinion]` |
| `oxc_angular_compiler` [S7][S8] | MIT; npm `@oxc-angular/vite` 0.0.48, 2026-12-15; crate not on crates.io | No for Rust use | Parses and transforms templates. Whether it resolves project-wide selector scopes, especially NgModule ones, is `[UNVERIFIED]`. oxc has no type checker; its type-aware lint borrows TypeScript 7 [S46] |
| `tree-sitter-angular` 0.9.2 [S47] | MIT, 2026-05-15, small project | No | Syntax only. Lists support to v21.2; open issues report templates Angular accepts and it rejects |

Decorators, standalone, NgModules and signals live in TypeScript, so oxc reads them; meaning across files needs the compiler. What no static tool resolves: dynamic `createComponent`, runtime tokens and factories, string route paths built at run time `[opinion]`. The graph must show these as "unknown edge", not omit them.

Security `[opinion]`: run our own pinned compiler, not the one inside the user's `node_modules`, which is untrusted code.

### 3. Constructs and behaviour

See the table. Design choice `[opinion]`: the safest first output keeps Angular's semantics in a runtime (controller objects, injectors, form model, HttpClient, pipes), then offers idiomatic rewrites one at a time, each re-verified. The cost is output that React developers may dislike; say so to the user. Angular's source is MIT [S48], so porting form and formatting logic is allowed with the notice kept.

### 4. Libraries (version, date from npm on 2026-12-23 [S49])

| Angular side | Target | Licence, latest | Gap |
|---|---|---|---|
| `@ngrx/store`, `effects` 22.0.1 (2026-09-10) | `@reduxjs/toolkit` 2.16.0 (2026-11-29), listeners for effects | MIT, MIT | Effects with rich operators; entity and router-store |
| `@ngrx/signals` 22.0.1 | `zustand` 5.1.1 (2026-12-22) | MIT, MIT | `signalStore` features have no twin |
| `@angular/material`, `cdk` 22.3.4 (2026-12-16) | `@mui/material` 9.6.0 (2026-11-23) or `@base-ui/react` 1.10.0 (2026-12-18) / `react-aria-components` 1.23.0 (2026-12-02, Apache-2.0) | all open | No pixel twin. CDK: `@dnd-kit/react` 0.5.4, `@tanstack/react-virtual` 3.15.4, `@floating-ui/react` 0.27.20; CDK portals, tree, stepper, a11y utilities need work |
| `primeng` 22 (PrimeUI licence) | stubs, or `primereact` 10.9.8 (2026-05-14, MIT) | see finding 7 | PrimeReact 10 is not API-equal to PrimeNG |
| `@ngx-translate/core` 18.2.0 | `react-i18next` 18.0.4 + `i18next` 27.2.16 (2026-12) | MIT | Placeholder syntax and loaders differ |
| `@jsverse/transloco` 8.4.1 | same | MIT | Old `@ngneat/transloco` is deprecated |
| `ag-grid-angular` 37.0.0 | `ag-grid-react` 37.0.0 | MIT (community) | Cell renderers are components to convert. Enterprise modules are paid `[UNVERIFIED here]` |
| `ng-zorro-antd` 22.2.1 | `antd` 6.7.4 | MIT | Closest design match, still not pixel equal |
| `@ng-bootstrap` 21.0.0, `ngx-bootstrap` 22.0.1 | `react-bootstrap` 2.10.10 (2025-05-11) | MIT | Keeps Bootstrap CSS, low risk `[opinion]` |
| `@ng-select/ng-select` 24.2.5 | `react-select` 5.10.2 | MIT | Props differ |
| `@ngx-formly/core` 11.4.1 | `@rjsf/core` 6.11.1 (Apache-2.0) | open | **No real equivalent** (field-config model) |
| `@swimlane/ngx-charts` 25.0.4; `ng2-charts` 11.0.0 | `recharts` 3.11.3; `react-chartjs-2` 6.0.2 | MIT | ngx-charts to recharts is a rewrite |
| `ngx-toastr`, `ngx-mask`, `ngx-quill`, `@fullcalendar/angular` | `sonner`, `react-imask`, `react-quill-new`, `@fullcalendar/react` | MIT | Mask syntax differs |
| `keycloak-angular`, `angular-oauth2-oidc`, `@auth0/auth0-angular` | `keycloak-js` 26.2.5 (Apache-2.0), `react-oidc-context` 3.3.1, Auth0 React SDK `[UNVERIFIED]` | open | Security behaviour: always manual review |
| `@angular/fire`, `@angular/google-maps`, `apollo-angular` | Firebase/Maps React libs `[UNVERIFIED]`, `@apollo/client` 4.3.12 | MIT | Manual |

Unknown library: keep it as a named stub plus a report line, never a silent substitute `[opinion]`.

### 5. Styles
- Emulated mode (default) scopes to elements in the component's own template using a generated attribute; `:host-context` is compiled by Angular even though browsers deprecated it; `::ng-deep` turns the rest of the selector global [S11].
- `ShadowDom` changes event propagation and slots, not only CSS [S11]: manual.
- Material theming uses Sass `@use '@angular/material'` and emits CSS variables `--mat-sys-*` [S50]. Removing Material breaks that stylesheet build. Compile the theme once from the Angular project and keep the variables, or map them to the target library's theme `[opinion]`.
- Plan `[opinion]`: keep `.scss` files; a build step applies the attribute scoping after Sass. The Rust port of Angular's shadow CSS passes its extracted cases [S7]. CSS Modules changes class names and breaks e2e selectors, so keep it optional.

### 6. Proving the same behaviour

| Layer | Open tool | Misses |
|---|---|---|
| Pixels | Playwright `toHaveScreenshot` [S21]; `pixelmatch` 8.0.0 (ISC), `odiff` 4.5.1 (MIT) [S49] | Hidden states, OS font noise, anything not visited |
| Accessibility tree | Playwright ARIA snapshots [S22]; `@axe-core/playwright` 4.14.1 (MPL-2.0) | Styling, timing |
| DOM | Normalised tree diff (strip `_ng*` attributes); feasible if host tags are kept | No ready open tool found `[UNVERIFIED]` |
| Network | Playwright HAR record and replay [S23]; `msw` 3.0.13 | Order and timing; WebSockets `[UNVERIFIED]` |
| Unit tests | Angular's `refactor-jasmine-vitest` schematic, experimental [S51]; then `TestBed` to React Testing Library by rule + AI | Spies on private members, `fakeAsync`, `HttpTestingController` |
| E2E | Cypress and Playwright tests run unchanged if tags, text and selectors survive `[opinion]` | Selectors on `ng-reflect-*` (already removed by Angular [S2]) or Angular classes such as `ng-invalid` |

Also: coverage of the Angular app decides what "same" can mean. Report "screens and branches never exercised". Do not delete `ng-valid`, `ng-touched` classes: emit them, because CSS and tests use them `[opinion]`.

### 7. One graph across front end and API
- Best case: the app uses a generated client (OpenAPI Generator, Apache-2.0 [S52]; `openapi-typescript`, `orval`, `@hey-api/openapi-ts`, MIT [S49]). The spec gives the edges and types.
- Otherwise match statically: resolve each `HttpClient` call's method and URL (constants, `environment.apiUrl`, interceptor prefixes, proxy config) to route templates of method + path [opinion]. Cloud static analysis work matches calls to endpoint signatures the same way [S53].
- Prior open project: AylaKassis/GraphQA (MIT, 0 stars, created 2026-12-09) claims an Angular adapter [S54]. Too young to depend on. I found no paper or mature tool for Angular-to-backend matching `[UNVERIFIED that none exists]`.
- Design `[opinion]`: edge states "matched", "ambiguous", "unmatched"; confirm with recorded traffic; emit an OpenAPI file from the backend side and diff with `oasdiff` (Apache-2.0 [S55]) before and after conversion. This also checks that the Rust backend kept the contract.

### 8. Test subjects (GitHub API, 2026-12-23 [S56]; counts are file names, so `*.component.ts` misses new-style names)

| Size | Repo | Licence | Angular | TS / component / spec files | Backend, tests |
|---|---|---|---|---|---|
| Small | realworld-apps/angular-realworld-example-app | MIT (file opened) | 21.2.12 | 50 / 18 / 6 | Playwright config; shared e2e specs in submodule [S57]; matching MIT ASP.NET Core backend [S58] |
| Small, legacy | johnpapa/angular-tour-of-heroes | Apache-2.0 | 6.0.0 | 19 / 5 / 0 | None; stale 2023. Poor target: unsupported version |
| Medium | spring-petclinic/spring-petclinic-angular | Apache-2.0 | 22.3.3 | 97 / 23 / 30 | Separate Spring REST backend, Apache-2.0 [S59] |
| Medium | trungvose/jira-clone-angular | MIT | ^20.3 | 103 / 42 / 19 | 3 e2e-folder files; no backend found |
| Medium | ng-matero/ng-matero | MIT | ^22.2 | 211 / n.a. / 11 | Material-heavy admin template |
| Medium | trungvose/angular-spotify | MIT | 17.3.2 | 532 / 63 / 14 | Calls Spotify's API |
| Large | openMF/web-app | MPL-2.0 | 20.3 | 2722 / 969 / 756 | Apache Fineract backend (Apache-2.0); 188 e2e-folder files |
| Large | ghostfolio/ghostfolio | **AGPL-3.0** | 22.1.2 | 1094 / 161 / 135 | NestJS backend in repo |
| Large | bitwarden/clients | mixed, check file | 21.2.20 | 7787 / 1004 / 1939 | Used as oxc compiler benchmark [S8] |

Recommended ladder `[opinion]`: RealWorld, then PetClinic (forms, many templates), then openMF web-app. Use AGPL repos for local testing only and never copy their code into fixtures.

### 9. The case against automated conversion

| Argument | Evidence | Must we answer it? |
|---|---|---|
| Incremental replacement is less risky than a cut-over | Fowler's strangler fig [S60] | **Yes.** Offer a graph-ordered route-by-route mode later; keep output paths one to one now |
| Side by side avoids a freeze | But Cutover reports two state systems, duplicated calls, long duration [S42] | Explain the trade, do not claim either is free |
| Output is "Angular written in React" | Follows from a compat runtime `[opinion]` | **Yes.** Show the runtime share per file; offer staged idiomatic rewrites |
| Build success proves little | [S24][S25][S26] | **Yes**, the core answer (findings 8 and 9) |
| Source keeps changing during conversion | Cutover carried urgent fixes across [S42] | **Yes.** Re-convert only changed files and keep user edits |
| Libraries have no twin | Section 4 | **Yes.** Say before starting how much will be stubbed |
| Staying on Angular is cheaper | Angular still ships and provides migrations [S16] `[opinion]` | Pre-analysis should be allowed to say "do not convert" |
| Small apps are quicker to rewrite with an agent | [S24] | Our edge must be repeatability, graph, proof and offline use `[opinion]` |

## Archived plan: claims checked

| Claim | Verdict |
|---|---|
| Both Rust parsers stop at Angular v21 | **Wrong.** oxc compiler tests against 22.3 [S7]; tree-sitter lists to 21.2 [S47] |
| Vendor only `parser/html` + `parser/expression` | **Wrong**: further crate modules are imported [S9] |
| `ngOnInit` becomes `useEffect([])` | **Wrong** for order and timing (finding 5) |
| Wrapping styles in a component class replaces encapsulation | **Wrong** (finding 4) |
| NgModule providers all registered in `main.tsx` | **Wrong** for lazy and route providers, which scope instances [S29] |
| 22 is a stretch goal | **Outdated**: 22 is the current release, only 22 and 21 supported [S3] |
| PrimeNG handled by stubs, licence not mentioned | **Missed** (finding 7) |
| RHF keeps reactive-form behaviour with mapped validators | **Unsafe** [S31] |
| `oxc_angular_compiler`: MIT, experimental, not on crates.io, pins oxc 0.163 | Confirmed [S7][S8][S9]; an update to 0.164 is an open PR |
| `@angular/compiler` 22.3.4; react-router 8.5.5; rxjs 7.8.2; react-hook-form 7.94.0; typescript 7.1.2; sass 2.3.0; zustand 5.1.1; MUI 9.6.0 | Confirmed [S49] |
| RealWorld is MIT and Angular 21.2.12 | Confirmed [S56][S57] |
| 60-80% of files need no hand edits; 80% of expression syntax is JS-like; size figures | **UNVERIFIED**, do not repeat to users |

Also not re-checked: AWS Transform price and scope, the market scan's tool list, egui and crate versions.

## What would close the gaps
1. Spike the compiler sidecar and the Rust parser on RealWorld and diff them.
2. Behaviour fixtures for findings 4, 5 and 10 run in Angular and React side by side.
3. Count constructs on PetClinic and openMF web-app, before and after the official migrations.
4. Seeded-bug test of the verification layers.

## Sources (opened 2026-12-23 unless a date is given; GitHub paths are in the default branch)
- S1 Angular CHANGELOG, 22.0.0 (2026-06-03): https://github.com/angular/angular/blob/main/CHANGELOG.md
- S2 Same file, v19 to v21 breaking changes. Zoneless guide: https://angular.dev/guide/zoneless
- S3 https://angular.dev/reference/releases
- S4 https://github.com/angular/angular/blob/main/packages/compiler-cli/src/ngtsc/core/src/compiler.ts and `.../ngtsc/typecheck/api/checker.ts`
- S5 https://github.com/angular/angular/blob/main/contributing-docs/public-api-surface.md
- S6 https://www.npmjs.com/package/@angular/compiler-cli (22.3.4, 2026-12-17; peer typescript `>=6.0 <6.1`)
- S7 https://github.com/voidzero-dev/oxc-angular-compiler/tree/main/crates/angular_conformance (README and `snapshots/angular.snap.md`; the README's older figure is 1432/1456)
- S8 https://github.com/voidzero-dev/oxc-angular-compiler (README; head 365a5292d8, 2026-12-19)
- S9 Same repo, `crates/oxc_angular_compiler` (`Cargo.toml`, `src/parser/`)
- S10 https://angular.dev/guide/components/host-elements
- S11 https://angular.dev/guide/components/styling
- S12 https://react.dev/reference/react-dom/components#custom-html-elements
- S13 https://angular.dev/guide/components/lifecycle
- S14 https://react.dev/reference/react/useEffect
- S15 https://github.com/facebook/react/blob/main/packages/react-reconciler/src/ReactFiberCommitWork.js (`commitPassiveMountOnFiber`: recurses into children, then runs the fiber's effects)
- S16 https://github.com/angular/angular/blob/main/packages/core/schematics/collection.json
- S17 https://primeui.dev/nextchapter [vendor] (undated, 2026)
- S18 https://unpkg.com/primeng@22.1.6/LICENSE.md
- S19 https://github.com/primefaces/primeng (README)
- S20 https://unpkg.com/primereact@10.9.8/LICENSE.md
- S21 https://playwright.dev/docs/test-snapshots
- S22 https://playwright.dev/docs/aria-snapshots
- S23 https://playwright.dev/docs/mock#mocking-with-har-files
- S24 https://www.joaovictord.dev/blog/migrating-an-app-from-angular-to-react (2026-07-09)
- S25 https://arxiv.org/abs/2606.28430 (2026-06-26)
- S26 https://arxiv.org/abs/2611.29942 (2026-11-23)
- S27 https://github.com/angular/angular/blob/main/packages/common/http/src/xsrf.ts
- S28 https://angular.dev/guide/http/making-requests
- S29 https://angular.dev/guide/di/defining-dependency-providers#route-providers
- S30 https://angular.dev/guide/templates/whitespace
- S31 https://react-hook-form.com/docs/useform/register
- S32 https://angular.dev/guide/zoneless#requirements-for-zoneless-compatibility
- S33 https://angular.dev/guide/di/hierarchical-dependency-injection
- S34 https://github.com/angular/angular/blob/main/packages/forms/src/model/abstract_model.ts and `validators.ts`
- S35 https://reactrouter.com/how-to/middleware
- S36 https://reactrouter.com/how-to/navigation-blocking
- S37 https://github.com/angular/angular/blob/main/packages/common/src/pipes/date_pipe.ts
- S38 S41 reports these as manual in one project
- S39 https://angular.dev/guide/animations/overview and `packages/animations/src/animation_metadata.ts`
- S40 https://engineering.zoominfo.com/experience-with-multi-agent-ai-for-framework-migration-at-zoominfo (2026-04-08)
- S41 https://www.brahimbouine.com/blog/claude-code-migration-assistant/ (2026-06-15)
- S42 https://cutover.com/blog/angularjs-to-react-migration-production-frontend (2026-12-10)
- S43 https://airbnb.tech/infrastructure/accelerating-large-scale-test-migration-with-llms/ (2025-04-01)
- S44 https://slack.engineering/balancing-old-tricks-with-new-feats-ai-powered-conversion-from-enzyme-to-react-testing-library-at-slack/ (2024-05-22)
- S45 https://github.com/angular/angular/blob/main/packages/language-service/api.ts
- S46 https://github.com/oxc-project/tsgolint
- S47 https://github.com/dlvandenberg/tree-sitter-angular (README; issues 102, 108)
- S48 https://github.com/angular/angular (LICENSE: MIT per GitHub)
- S49 https://registry.npmjs.org/<package> (version, publish date, licence field)
- S50 https://github.com/angular/components/blob/main/guides/theming.md
- S51 https://angular.dev/guide/testing/migrating-to-vitest
- S52 https://github.com/OpenAPITools/openapi-generator
- S53 https://arxiv.org/pdf/2205.08527 (seen as a search summary only)
- S54 https://github.com/AylaKassis/GraphQA (features from search summary; licence and dates from GitHub)
- S55 https://github.com/oasdiff/oasdiff
- S56 GitHub REST API: repository metadata, `package.json`, file trees
- S57 https://github.com/realworld-apps/angular-realworld-example-app (LICENSE, `.gitmodules`) and https://github.com/realworld-apps/realworld/tree/main/specs/e2e
- S58 https://github.com/realworld-apps/aspnetcore-realworld-example-app
- S59 https://github.com/spring-petclinic/spring-petclinic-rest
- S60 https://martinfowler.com/bliki/StranglerFigApplication.html (seen as a search summary only)
