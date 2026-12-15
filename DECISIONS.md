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
