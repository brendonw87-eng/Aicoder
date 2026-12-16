# Aicoder project context
Goal: turn the inherited GoshCoder Rust terminal engineering orchestrator into a governed graphical coding workspace, retaining its existing CLI, session compatibility, independent review and runtime safeguards. Provide Chat, Plan, Council, Build and Audit modes, durable project-scoped memory, attachments, controlled provider selection/rotation, and Windows packaging. Prefer existing authorized coding CLI subscriptions and explicitly authorized free options; no unapproved paid inference or silent metered fallback.
Owner sets goals and approves scope changes; ChatGPT serves discussion, architecture, planning and oversight; Codex implements and tests; GitHub holds the durable approved specifications and evidence. Existing hourly development automation advances the agreed roadmap without milestone approvals, reports meaningful evidence, and stops when acceptance is met. Keep development on feature/aicoder-workspace and draft PR #1; never merge or modify main or production controls.
Sources: docs/aicoder-workspace-roadmap.md, PR #1, authorized development task and available conversation checkpoint. Earlier discussion may contain requirements not recovered here; mark missing details unknown, seek owner input only when materially necessary. Never treat undocumented assumptions as approved decisions. This is public-safe distilled technical context, not a private chat archive.

Owner scope update 2026-12-15: Windows and Linux remain required; macOS compatibility is no longer required. Continue autonomously, posting meaningful milestones and offering an optional Continue (X) action; no routine approval stops.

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
