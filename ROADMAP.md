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
9. Windows packaging and end-to-end verification; remote access deferred.
Acceptance status must be updated from implementation and tests, not inferred from ordering. Current verification gate: Linux/Windows comprehensive CI, hermeticity and release archives; see CURRENT_STATE.md. macOS compatibility is no longer required by owner direction (2026-12-15). Retain security requirements. Resume agreed roadmap after verification; advance independent safe work where blocked.

## Acceptance gap review — 2026-12-15
Current evidence is recorded in CURRENT_STATE.md; initial summaries are superseded. Chat and persisted Plan have native fixture acceptance. Governed operator/model Build and graphical approval/cancellation have mock-provider acceptance. Initial Audit read-only dispatch, persistent identity and graphical creation/resume passed at b4e8581; dedicated budget and billing tests introduced at f31e551 failed compilation and are corrected at 0878d08, awaiting CI. Council remains gated. Project memory CRUD exists; provenance and migration need further assessment. Attachments, graphical provider picker and rotation remain outstanding. Real subscription eligibility and native Windows workstation installation remain unverified. Windows/Linux required, macOS out of scope.


2026-12-15: bc5c52c Audit functional acceptance passed in all eight platform suites (10356 passes, zero failures, 32 ignored; jobs 152241387627/152241388263/152241437160/152241437373); both native and Chromium workflows passed. Push archive job 152241387944 failed aws-lc undefined symbols while PR archive 152241436667 passed checksum installation and tamper rejection; root cause unresolved. Added authenticated council_run/council_cancel with shared session exclusion, action-specific cancellation namespace, explicit confirmation and 2–4 distinct model identities, all-member OAuth subscription preflight, independent tool-free direct requests, 2048 requested tokens and 8192 output bytes per reviewer, bounded sequential dispatch and individual result/failure records. Added mock tests for isolation, all-member preflight, output bounds, forbidden tools, cancellation and API-key denial. New code not yet compiled or tested; GUI, persistence and consolidation remain pending. No paid calls/main changes.
