# Aicoder workspace roadmap

Baseline: upstream GoshCoder 2.3.6, commit 2215d50205610e9b1eca3bbaaaa977b5b876864a. Preserve upstream notices and CLI behaviour. Develop on feature/aicoder-workspace; do not merge until acceptance evidence is reviewed.

## Scope and milestones

1. Frontend contract: explicit operating mode, permission policy, safe provider eligibility, serialized turn ownership, and event mapping. No GUI claims until a real frontend invokes the engine.
2. Local graphical chat: streaming text, cancel, error state, history, provider picker; retain terminal login and reuse native session format. Prefer a loopback-only browser UI before adding desktop packaging; evaluate native webview later.
3. Plan: separate read-only discussion and explicit approval transition; preserve planner contract; prevent auto/Ralph/MCP writes from inheriting chat permissions.
4. Project-scoped durable memory: provenance, user edits, retrieval, deletion, isolation, migration and restart tests.
5. Attachments: bounded input, explicit file selection, local storage; document content treated as untrusted data.
6. Council: independent consultations with explicit model identities, bounded costs, and no implicit execution.
7. Build and Audit: existing governed engine, approval prompts, cancellation, existing independent audit safeguards.
8. Provider rotation: opt-in, provider policy compliance, explicit costs, no silent paid fallback, context handover and usage evidence.
9. Windows/Linux packaging, secure opt-in remote/iPhone access and real-provider end-to-end acceptance for the first usable release.

## Architecture constraints

Use runtime::PreparedSession, turns::run_message, agent::Event, and native session persistence rather than spawning an unrelated LLM stack. The driven-agent bridge is process-global: do not initialize multiple active PreparedSession instances in one process without isolating or redesigning that bridge. Start with one active session. Audit read-only classification in agents.rs distinguishes enforced, requested, and unavailable. Strict conversational modes must fail closed; do not equate advisory provider prompts with containment. The planner gate on native tools is not proof that external tools are confined. SessionConfig.read_only concerns session recording; it is not a filesystem sandbox.

No API keys, user conversations, or private project files in this public repository. No automatic paid usage or provider fallback. Model/provider eligibility and billing authorization are distinct. Do not silently inherit saved full permissions or Auto Mode. Use explicit permissions and disable autonomous integrations in conversational modes. Local HTTP, if used, must bind loopback only, validate Host and Origin, use an unpredictable session token, limit request size and escape untrusted rendered content. No remote listener by default.

## Acceptance evidence

Run cargo fmt --all -- --check, cargo clippy --workspace --all-targets --all-features --locked -- -D warnings, and cargo test --locked --all-targets on existing CI. Verify unchanged CLI and session format. Use hermetic mock providers for streaming/cancellation/permission tests; separate real Windows and vendor integration validation. Record exact commit and CI result. No claim of passing until evidence exists.

## Current state

Historical Phase 0 baseline review complete. Subsequent Chat, Plan, governed Build and initial Audit milestones have mock-provider and CI evidence documented in CURRENT_STATE.md. Audit functional acceptance at bc5c52c is established; Council backend at dbd6606 awaits complete verification and graphical integration. This normative roadmap is not a substitute for commit-specific acceptance evidence.

## Owner scope amendment — 2026-12-15
Windows and Linux are required acceptance platforms. macOS compatibility and runner allocation are no longer required; do not claim macOS verification. Preserve inherited code, CLI behavior, production release controls and all security/reliability requirements. Continue autonomously through agreed milestones, reporting evidence and requesting attention only for necessary decisions or access.

## Owner project-review decisions — 2026-12-15 AEST
Source: explicit owner selections following the Aicoder project status review on 2026-12-15. These supersede conflicting earlier scope/sequence statements, not existing security controls.
- Continue the current agreed milestone sequence, starting with Council verification and completion; do not elevate provider integration ahead of it. Real provider feasibility remains a tracked risk and mandatory release gate.
- Include secure remote/iPhone access in the first usable release. Retain loopback-only default and existing local HTTP protection. Remote access must be separately secured and opt-in before exposure; no unrestricted public listener, weakened authentication or permission bypass. The transport/access mechanism is not yet selected.
- Require pre-commit verification: format/check, compile, strict Clippy and relevant regression tests in a suitable development environment before implementation commits. GitHub CI remains independent verification, not a replacement. If the environment cannot perform required checks, report the blocker and use an authorized capable environment; do not claim verification or silently waive the gate. Documentation-only changes require appropriate document/diff checks rather than recompiling unchanged source.
- Mandatory real-provider acceptance for the first usable release: demonstrate legitimate authorized subscription-backed operation and intended multi-model workflows with actual providers, preserving explicit billing authorization, no paid calls without approval and no silent metered fallback. Mock-provider tests alone cannot satisfy release acceptance.
- Preserve main, draft PR #1, Windows/Linux acceptance, single-session architecture and all existing security/billing safeguards. Continue autonomously within this revised scope; no routine approval stops.
