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
Chat/history/project creation/plan draft native fixture demonstrated; live vendor acceptance outstanding. Project memory CRUD exists; provenance and migration require assessment. Plan revision/approval and execution records exist; Plan model runtime and Build/Audit dispatch not accepted. Attachments, Council, provider rotation and graphical provider picker not established by reviewed evidence. Windows/Linux comprehensive CI and packaging passed at 2c3ad98; Windows native install and final acceptance outstanding. Initial Plan primitives added next, not yet wired or verified.
