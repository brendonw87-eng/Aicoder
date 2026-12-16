# Decision register
- Preserve GoshCoder baseline and notices rather than inventing a separate LLM stack (existing roadmap).
- Start with loopback graphical browser UI before desktop packaging; remote access originally deferred (superseded for first usable release by owner decision below).
- Single active native session; process-global bridge constraint (existing roadmap).
- Fail closed in strict conversational modes; requested read-only is not enforced containment (existing roadmap).
- No silent metered fallback, no inherited full permission/Auto Mode, no public secrets or private project data (existing roadmap).
- Draft PR and feature branch only; verified acceptance before merge consideration, never merge autonomously (owner constraints).
- 2026-12-15: establish repo-based continuity, retain inherited CONTINUE.md and CHANGELOG.md unchanged, and use a separate Aicoder development log linked from HANDOVER.md to avoid conflating upstream releases and fork checkpoints (owner-approved continuity task; file layout implementation decision).
- Current verification checkpoint: fix confirmed defects only; no feature expansion or paid model calls (available owner conversation).
Record future decisions with date, source, rationale, alternatives and verification impact. Earlier rejected approaches not recoverable from inspected material remain unknown.

- 2026-12-15 owner decision: remove macOS from Aicoder acceptance scope. Keep Windows/Linux and all security gates; preserve inherited macOS code and main/release controls. This is a scope change, not a claim that macOS tests passed. Continue autonomously with milestone reports and optional Continue (X).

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
