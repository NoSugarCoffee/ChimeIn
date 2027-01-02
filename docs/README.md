# ChimeIn Documentation Map

All repository documentation lives in five categories. Keep every document in English (intentional bilingual `zh-Hans` UI fixtures excepted) and never commit secrets, personal device names, or local user paths.

| Category | Location | Purpose |
|---|---|---|
| **Current Final-State Specs** | [PRODUCT.md](../PRODUCT.md), [DESIGN.md](../DESIGN.md), [architecture.md](architecture.md), [product-brief.md](product-brief.md), [feature-map.md](feature-map.md), [mac-v1-spec.md](mac-v1-spec.md), [mac-v1-tech-spec.md](mac-v1-tech-spec.md), [mac-v1.1-tech-spec.md](mac-v1.1-tech-spec.md), [mac-acceptance-register.csv](mac-acceptance-register.csv), [release.md](release.md) | Authoritative current behavior, UX contracts, verification matrix, and release process. Written as final state — update in place when behavior changes. |
| **Architecture Decisions** | [adr/](adr/) | Architecture Decision Records explaining *why* a design was chosen over alternatives, especially irreversible seams and privacy/UX tradeoffs. |
| **Performance & Benchmarks** | [performance/](performance/) | Platform budgets, reproducible profiling methodology, bottleneck deep-dives, and before/after benchmark ledgers. |
| **Platform Investigations** | [investigations/](investigations/) | Concise 1-page postmortems for subtle OS/platform traps: symptom → root cause → fix & regression test → PR link. |
| **Upstream & Licensing** | [upstream/HANDY_LEDGER.md](upstream/HANDY_LEDGER.md) | Upstream provenance, license attribution, and local divergence tracking for vendored or adapted components. |

## Quick Links

- **System topology & module seams:** [architecture.md](architecture.md)
- **macOS startup latency deep-dive & P0/P1/P2 ledger:** [performance/mac-startup-latency.md](performance/mac-startup-latency.md)
- **Performance budgets & profiling commands:** [performance/README.md](performance/README.md)
- **Post-dictation edit-learning noise & placeholder postmortem:** [investigations/mac-edit-learning-noise.md](investigations/mac-edit-learning-noise.md)
- **End-to-end macOS verification:** [../.agents/skills/verify-chimein/SKILL.md](../.agents/skills/verify-chimein/SKILL.md)
- **iOS build & Jetsam extension guide:** [../apps/ios/README.md](../apps/ios/README.md)
