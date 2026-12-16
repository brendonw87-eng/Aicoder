# Aicoder agent instructions
Start every session by reading HANDOVER.md and linked documentation, then verify branch head, PR and CI. Follow existing roadmap and explicit owner scope. Work only on feature/aicoder-workspace; do not merge, modify main, weaken production controls, expose credentials/private data, or incur unapproved paid API costs. Never add private chat transcripts to this public repo.
Distinguish planned, implemented, tested and independently verified. Record exact commit, commands, job/run IDs, test counts, failures and platform gaps. Never claim passing based on static review or inherited documentation. Use deterministic/hermetic mock providers for CI and separate live vendor/workstation checks. Respect provider policies, permissions and budget boundaries.
Make bounded reviewable changes, add regression tests, inspect diffs, and use safe non-force updates; re-fetch if concurrent changes occur. Do not repeat completed work or redesign without evidence. During current verification gate correct confirmed defects; Windows and Linux are required, macOS is out of scope and must not block progress. Advance independent safe roadmap work if blocked. Continue autonomously without routine approval stops; post meaningful milestones with evidence and an optional Continue (X) action.
Continuity protocol: update CURRENT_STATE.md and HANDOVER.md at each meaningful checkpoint; update relevant roadmap, architecture, decisions, issues and docs/aicoder-development-log.md as needed. Preserve inherited CONTINUE.md and CHANGELOG.md unless a legitimate scoped change requires them. If nothing changed, do not manufacture commits. Record unknowns and next concrete steps. Report meaningful progress and necessary blockers only; no routine approval requests. Owner changes to goals must be captured with public-safe provenance.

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

## First usable release — product acceptance (owner reaffirmation, 2026-12-16 AEST)

Treat these three observable journeys as the development target, not test counts or expanding infrastructure.

- Graphical workspace: install on Windows/Linux, open the graphical setup, explicitly select an eligible subscription model, exchange a real conversational turn, navigate projects/history, and use governed coding functionality.
- Durable project memory: create two projects, record a goal or decision in one, retrieve relevant context in a new conversation after a full process restart, inspect/correct the entry, and confirm the other project cannot see it.
- Council: consult independent eligible models, display distinct opinions with provenance, refine the discussion, consolidate a plan, and require explicit user approval before governed Build. Verify cancellation and no silent paid fallback.

First-release gates also include actual Windows/Linux installation, secure opt-in physical iPhone access, and documented, explicitly authorized real included-allowance-only provider operation. Mock native integrations establish behavior but cannot satisfy the live provider gate. Preserve all existing safeguards. Do not introduce additional credential infrastructure or speculative alternate SDKs without a concrete release-blocking defect or a documented compatible route. Prefer the shortest supported path, reuse existing upstream functionality, and avoid redundant tests or further validator expansion when evidence is already sufficient. Fix demonstrated defects, not hypothetical ones. Stop when acceptance is met; don't extend scope to new features. Consult CURRENT_STATE.md and HANDOVER.md for the exact current implementation and evidence; verify live refs/CI independently every run.
