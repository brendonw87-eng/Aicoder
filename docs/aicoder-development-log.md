# Aicoder development log
Upstream release history remains in root CHANGELOG.md and CONTINUE.md.
## 2026-12-15 — continuity bootstrap
- Established durable public-safe project context, architecture/roadmap indexes, decision register, known gaps, agent instructions and handover.
- Verified draft PR #1 metadata and Actions run-level outcomes at implementation SHA 6ba5bc4ecd4a2f0ccf856066a86b729d844606a8; four browser workflow successes, two comprehensive CI runs and one macOS diagnostic queued.
- No application code, workflow, production controls or upstream release history changed by this checkpoint.
- Next: inspect comprehensive CI and diagnostic job evidence; update documentation with confirmed results.

## 2026-12-15 — owner scope update
macOS compatibility no longer required; Windows/Linux gates retained. Feature-branch CI matrix scoped accordingly, without changing main or production release workflows. Autonomous milestone reporting continues; no routine approvals.

## Verified Windows/Linux CI checkpoint — 2c3ad98
Implementation and CI configuration SHA: 2c3ad981355b211a1db6053445caac85dcf2fe6d. All six runs passed: 49415348873, 49415348971, 49415348899, 49415335829, 49415335900, 49415335948. Linux jobs 152101575689 and 152101595082 each passed 1,340 standard and 1,340 hermetic tests; Windows jobs 152101575973 and 152101595759 each passed 1,217 standard and 1,217 hermetic tests. Total 10,228 passing executions, zero failures, four ignored per suite (two timing diagnostics, render generator, native subprocess fixture separately exercised). Native jobs 152101326867 and 152101278365 confirmed loopback-only namespace and blocked IPv4/IPv6 probes. Chromium, lint, audit (341 dependencies), installer syntax passed. Packaging jobs 152101575853 and 152101595302 passed, artifacts 16819429134 (27,793,103 bytes) and 16821576149 (27,793,266 bytes) unexpired at inspection. Linux installer roundtrip verified checksum and refused tampered archive; native Windows installation and real vendor acceptance outstanding. No macOS requirement. Evidence applies to the named SHA, not subsequent source changes.

Implemented initial restricted Plan primitives: explicit four-tool factory, exact provider-request allowlist and config keeping general tools off. New regression assertions require CI; no browser wiring yet.

2026-12-15: native workflows 49419457882 and 49419449322 failed at rustfmt only (jobs 152115711651 and 152115682113); applied the three exact formatting corrections shown in their logs. Compilation and native integration were skipped; re-run CI before claiming verification. Plan runtime and GUI dispatch remain pending.

2026-12-15: 66dc343 native formatting passed both jobs, strict Clippy passed job 152116411688; other tests still running at inspection. Added native restricted Plan session construction and explicit fresh Chat/Plan conversation buttons through serialized replacement. Clears external dispatch at initialization and turn start; existing four-tool restriction and OAuth responder retained. Native browser fixture exercises Chat→Plan→Chat with mode-specific tool assertions. Plan resumes intentionally disallowed; old conversations reopen as tool-free Chat. New source and tests require formatting, compilation and CI verification; no claim of runtime acceptance yet.

2026-12-15: 34097b3 native runs 49419976394 and 49419964004 failed rustfmt; comprehensive lint job 152117741074 also failed rustfmt. Both browser streaming/history jobs passed. Applied exact nine rustfmt hunks from job 152117525001; native transition tests not yet executed. Next: verify corrected SHA before extending mode persistence and approval gates.

2026-12-15: 8994561 both native formatting steps passed. Chromium job 152118309059 ran seven tests, six passed and one failed because the expected conversation status omitted the intentional (chat) suffix. Updated exact UI expectation and added explicit Chat switch payload assertion; no production source changes. Native transition results not yet available. Persistent mode identity, Plan-specific containment tests and governed Build remain pending.
