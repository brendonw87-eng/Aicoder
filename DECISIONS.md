# Decision register
- Preserve GoshCoder baseline and notices rather than inventing a separate LLM stack (existing roadmap).
- Start with loopback graphical browser UI before desktop packaging; remote access deferred (existing roadmap).
- Single active native session; process-global bridge constraint (existing roadmap).
- Fail closed in strict conversational modes; requested read-only is not enforced containment (existing roadmap).
- No silent metered fallback, no inherited full permission/Auto Mode, no public secrets or private project data (existing roadmap).
- Draft PR and feature branch only; verified acceptance before merge consideration, never merge autonomously (owner constraints).
- 2026-12-15: establish repo-based continuity, retain inherited CONTINUE.md and CHANGELOG.md unchanged, and use a separate Aicoder development log linked from HANDOVER.md to avoid conflating upstream releases and fork checkpoints (owner-approved continuity task; file layout implementation decision).
- Current verification checkpoint: fix confirmed defects only; no feature expansion or paid model calls (available owner conversation).
Record future decisions with date, source, rationale, alternatives and verification impact. Earlier rejected approaches not recoverable from inspected material remain unknown.

- 2026-12-15 owner decision: remove macOS from Aicoder acceptance scope. Keep Windows/Linux and all security gates; preserve inherited macOS code and main/release controls. This is a scope change, not a claim that macOS tests passed. Continue autonomously with milestone reports and optional Continue (X).
