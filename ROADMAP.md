# Roadmap index
The canonical milestone specification remains [docs/aicoder-workspace-roadmap.md](docs/aicoder-workspace-roadmap.md). Do not replace it with this summary.
1. Frontend mode/permission/provider/turn/event contract.
2. Local graphical streaming Chat, cancel, history, errors and provider picker; native sessions.
3. Read-only Plan and explicit approval transition.
4. Durable project memory with provenance, editing, deletion, isolation, migration and restart tests.
5. Bounded attachments.
6. Independent Council.
7. Governed Build and Audit.
8. Opt-in provider rotation and explicit billing/context handover.
9. Windows/Linux packaging, secure opt-in remote/iPhone access and real-provider end-to-end release acceptance.
Acceptance status must be updated from implementation and tests, not inferred from ordering. Current verification gate: Linux/Windows comprehensive CI, hermeticity and release archives; see CURRENT_STATE.md. macOS compatibility is no longer required by owner direction (2026-12-15). Retain security requirements. Resume agreed roadmap after verification; advance independent safe work where blocked.

## Acceptance gap review — 2026-12-15
Current evidence is recorded in CURRENT_STATE.md; initial summaries are superseded. Chat and persisted Plan have native fixture acceptance. Governed operator/model Build and graphical approval/cancellation have mock-provider acceptance. Initial Audit read-only dispatch, persistent identity and graphical creation/resume passed at b4e8581; dedicated budget and billing tests introduced at f31e551 failed compilation and are corrected at 0878d08, awaiting CI. Council remains gated. Project memory CRUD exists; provenance and migration need further assessment. Attachments, graphical provider picker and rotation remain outstanding. Real subscription eligibility and native Windows workstation installation remain unverified. Windows/Linux required, macOS out of scope.


2026-12-15: bc5c52c Audit functional acceptance passed in all eight platform suites (10356 passes, zero failures, 32 ignored; jobs 152241387627/152241388263/152241437160/152241437373); both native and Chromium workflows passed. Push archive job 152241387944 failed aws-lc undefined symbols while PR archive 152241436667 passed checksum installation and tamper rejection; root cause unresolved. Added authenticated council_run/council_cancel with shared session exclusion, action-specific cancellation namespace, explicit confirmation and 2–4 distinct model identities, all-member OAuth subscription preflight, independent tool-free direct requests, 2048 requested tokens and 8192 output bytes per reviewer, bounded sequential dispatch and individual result/failure records. Added mock tests for isolation, all-member preflight, output bounds, forbidden tools, cancellation and API-key denial. New code not yet compiled or tested; GUI, persistence and consolidation remain pending. No paid calls/main changes.

## Owner project-review decisions — 2026-12-15 AEST
Source: explicit owner selections following the Aicoder project status review on 2026-12-15. These supersede conflicting earlier scope/sequence statements, not existing security controls.
- Continue the current agreed milestone sequence, starting with Council verification and completion; do not elevate provider integration ahead of it. Real provider feasibility remains a tracked risk and mandatory release gate.
- Include secure remote/iPhone access in the first usable release. Retain loopback-only default and existing local HTTP protection. Remote access must be separately secured and opt-in before exposure; no unrestricted public listener, weakened authentication or permission bypass. The transport/access mechanism is not yet selected.
- Require pre-commit verification: format/check, compile, strict Clippy and relevant regression tests in a suitable development environment before implementation commits. GitHub CI remains independent verification, not a replacement. If the environment cannot perform required checks, report the blocker and use an authorized capable environment; do not claim verification or silently waive the gate. Documentation-only changes require appropriate document/diff checks rather than recompiling unchanged source.
- Mandatory real-provider acceptance for the first usable release: demonstrate legitimate authorized subscription-backed operation and intended multi-model workflows with actual providers, preserving explicit billing authorization, no paid calls without approval and no silent metered fallback. Mock-provider tests alone cannot satisfy release acceptance.
- Preserve main, draft PR #1, Windows/Linux acceptance, single-session architecture and all existing security/billing safeguards. Continue autonomously within this revised scope; no routine approval stops.

# Aicoder — owner-confirmed product scope

Confirmed 2026-12-15 AEST. Aicoder is the product name; upstream [GoshCoder](https://github.com/goshitsarch-eng/GoshCoder) is its open-source foundation. Preserve upstream attribution and reuse compatible native functionality rather than recreating it.

## Three core objectives

1. ChatGPT-style graphical interface: conversational streaming, project and history navigation, model selection and access to existing coding functionality.
2. Dedicated long-term project memory: durable project goals, architecture, decisions, progress and relevant context retrieval across conversations and restarts, with inspectable and correctable memory.
3. Multi-model conversational planning: independent model opinions, bounded collaborative refinement and consolidated plans through the graphical workspace.

## Delivery priorities

Complete Council graphical conversational integration, then project memory and interface completion, then compatible upstream agent/provider integration and first usable release. Retain useful Build/Audit and validator work, but avoid speculative hardening or expansion unrelated to the three objectives. Fix confirmed defects and genuine security risks. Existing security, billing, single-session, Windows/Linux, secure opt-in remote/iPhone and real authorized provider acceptance requirements remain in force. No paid inference, silent metered fallback, unrestricted shell/external agents in restricted modes, production main changes or autonomous merge. Mandatory pre-commit formatting, compilation, strict Clippy and relevant regression verification; independent CI afterwards.

## Current verified checkpoint
Council formatting and exhaustive-match correction published at 885583cf0a4bd4599773358559b202c30a9c061a, exact validated tree cc80b257b6638f34ede2da55081d315d60702b6b. Separate validator workflow 49462211926/job 152261804739 passed isolated offline Linux formatting, compilation, strict Clippy, 1360 Rust tests (0 failures, 4 ignored), browser unit tests and final tree verification. Independent push CI 49463441061/49463441049/49463441167 and PR CI 49463447348/49463447249/49463447275 pending at checkpoint. Council graphical integration remains next; do not claim complete or real-provider acceptance. Main preserved. Validator handles existing Rust source replacements only; extend narrowly if needed for actual feature work. Scope supersedes conflicting older sequencing; no security/billing gate removed.

2026-12-15: graphical Council and subscription metadata discovery published at 1f6786ee5859cf575c7d77059b30d288e1cad550, exact isolated pre-commit validated tree 024dd1f006ced5ffcb20ab1b587ee6d79b2f54ca. Validator run 49464746084/job 152270319408 passed format, compile, strict Clippy, 1360 Rust tests (4 ignored), 27 JS tests including all five dedicated Council regressions, final identity. No real-provider or native Windows acceptance claimed. Persistent project-owned Council history candidate 97652ad failed rustfmt only in run 49465527400/job 152272893825; functional checks skipped. Next correct exact formatting hunks, test history restoration and continue bounded follow-up and consolidation. Preserve the three core objectives and existing safeguards. No paid inference.

2026-12-15: project-owned persistent Council history published at 1b8938deb529fd3a9845e159f115707def414f3d, exact tree 6af60493d1d0c53a9b97e43a3e10a59f9b2f256d. Isolated validator run 49465961161/job 152274340242 passed rustfmt, compile, strict Clippy, 1361 Rust tests (4 ignored), 29 JS tests including seven Council GUI regressions, and final source identity. Synthesis candidate 85d1784 failed five rustfmt hunks in run 49466714290/job 152276827066 before compile. Plan review candidate 2f52060 includes the same pending synthesis changes and its prior base is superseded by this publication. Next rebase, apply exact formatting, verify synthesis and review, then implement bounded relevant project memory retrieval across Chat and Council. Preserve main and billing/tool safeguards; no paid inference or real-provider acceptance claimed.

2026-12-15: consolidated Council refinement, synthesis and graphical proposal review published at fdfbe553cad80602b3935f678e92668f3e826d2d, exact validated tree fd4401cfc321f9b2a5cc39912215de0507f2d1b6. Validator 49467144983/job 152278265046 passed format, compile, strict Clippy, 1363 Rust tests (4 ignored), 32 JS tests including ten dedicated Council graphical regressions and exact identity. Independent CI pending. Memory candidate 444823c must be rebased and corrected to remove redundant initial context and fail closed on owner lookup failure. Next: memory acceptance, graphical usability, Windows/Linux and authorized subscription-provider acceptance, first release. No paid inference; preserve main and existing safeguards.
