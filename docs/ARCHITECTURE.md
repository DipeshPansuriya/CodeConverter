# CodeConverter: architecture

**Status:** draft, 2026-12-22. Short by design; detail lives in [plan/PLAN.md](plan/PLAN.md).

| Topic | Where |
|---|---|
| Style | One desktop binary, Cargo workspace, shared core plus one crate per converter (PLAN 2, ADR-001) |
| Diagram | [plan/architecture.html](plan/architecture.html) |
| Components and crates | PLAN 3.1, 3.2 |
| Converter interface | PLAN 3.3 |
| Data flow | PLAN 3.4 |
| Behaviour, safety, security | PLAN 3.5 |
| Stack and versions | PLAN 8 |
| Quality drivers | offline, source never modified, repeatable output, honest status, same names |
| Deployment | local macOS app; no server, no hosting |
| Risks | PLAN 9 |
