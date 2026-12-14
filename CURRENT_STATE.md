# Current state — 2026-12-15 AEST
Implementation evidence checkpoint: 6ba5bc4ecd4a2f0ccf856066a86b729d844606a8. PR #1 open, draft, unmerged; base main at 2215d50205610e9b1eca3bbaaaa977b5b876864a. GitHub reported 87 commits and 23 changed files before continuity documentation. Head commit message: Run native browser fixture in loopback-only network namespace and enable branch CI.
Actions API status observed:
- Native workspace browser verification 49412480274 and 49412491205: completed/success.
- Workspace browser verification 49412480243 and 49412491232: completed/success.
- Comprehensive CI 49412480279 and 49412491101: queued, no conclusion.
- macOS runner allocation diagnostic 49412013044: queued, no conclusion; diagnostic head 1d6bca8d8ab52bafe3d7af5f0d9794d5e65c0c56.
All six integration workflows target the implementation checkpoint above. See https://github.com/brendonw87-eng/Aicoder/actions and https://github.com/brendonw87-eng/Aicoder/pull/1.
Workflow-level metadata only; job logs, test counts, artifacts and native provider/workstation acceptance not inspected in this documentation checkpoint. Do not infer comprehensive or release readiness. Re-query current branch and runs each session; do not confuse docs-only commit with tested implementation SHA.

Owner scope update 2026-12-15: macOS compatibility is no longer required. Historical macOS results are not acceptance evidence. Linux/Windows verification remains mandatory; no security control changes authorized.

## Verified Windows/Linux CI checkpoint — 2c3ad98
Implementation and CI configuration SHA: 2c3ad981355b211a1db6053445caac85dcf2fe6d. All six runs passed: 49415348873, 49415348971, 49415348899, 49415335829, 49415335900, 49415335948. Linux jobs 152101575689 and 152101595082 each passed 1,340 standard and 1,340 hermetic tests; Windows jobs 152101575973 and 152101595759 each passed 1,217 standard and 1,217 hermetic tests. Total 10,228 passing executions, zero failures, four ignored per suite (two timing diagnostics, render generator, native subprocess fixture separately exercised). Native jobs 152101326867 and 152101278365 confirmed loopback-only namespace and blocked IPv4/IPv6 probes. Chromium, lint, audit (341 dependencies), installer syntax passed. Packaging jobs 152101575853 and 152101595302 passed, artifacts 16819429134 (27,793,103 bytes) and 16821576149 (27,793,266 bytes) unexpired at inspection. Linux installer roundtrip verified checksum and refused tampered archive; native Windows installation and real vendor acceptance outstanding. No macOS requirement. Evidence applies to the named SHA, not subsequent source changes.

Next checkpoint: restricted Plan tool factory and provider-request allowlist implemented as isolated primitives; new tests not yet run. Browser dispatch, runtime construction and explicit mode transitions remain unimplemented. Do not expose Plan as operational until verified. Existing filesystem confinement is not race-free against malicious concurrent filesystem mutation.

2026-12-15: native workflows 49419457882 and 49419449322 failed at rustfmt only (jobs 152115711651 and 152115682113); applied the three exact formatting corrections shown in their logs. Compilation and native integration were skipped; re-run CI before claiming verification. Plan runtime and GUI dispatch remain pending.

2026-12-15: 66dc343 native formatting passed both jobs, strict Clippy passed job 152116411688; other tests still running at inspection. Added native restricted Plan session construction and explicit fresh Chat/Plan conversation buttons through serialized replacement. Clears external dispatch at initialization and turn start; existing four-tool restriction and OAuth responder retained. Native browser fixture exercises Chat→Plan→Chat with mode-specific tool assertions. Plan resumes intentionally disallowed; old conversations reopen as tool-free Chat. New source and tests require formatting, compilation and CI verification; no claim of runtime acceptance yet.

2026-12-15: 34097b3 native runs 49419976394 and 49419964004 failed rustfmt; comprehensive lint job 152117741074 also failed rustfmt. Both browser streaming/history jobs passed. Applied exact nine rustfmt hunks from job 152117525001; native transition tests not yet executed. Next: verify corrected SHA before extending mode persistence and approval gates.
