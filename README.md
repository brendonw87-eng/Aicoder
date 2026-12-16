<div align="center">

# Aicoder

Aicoder extends upstream [GoshCoder](https://github.com/goshitsarch-eng/GoshCoder) with a graphical workspace, persistent project memory and multi-model Council planning. The executable remains `goshcoder` for CLI and credential compatibility. **Development preview: no official Aicoder release is available yet.** Do not use upstream release binaries to test Aicoder functionality. Until a verified Aicoder release is published, use the exact development-branch CI artifacts or build the selected development commit from source. Run `goshcoder workspace setup` to inspect eligibility or `goshcoder workspace --graphical-setup` to inspect the private localhost setup page. Subscription admission remains on hold until included-allowance-only access is verified. Free API (zero additional cost) is the default graphical choice; Paid API and Mixed require explicit per-model paid authorization. During development do not activate live credentials or perform inference. Setup does not activate credentials or permit silent metered fallback.

The accepted recovery application commit `66829a14ac2890f08cea267840dc55db3d6ddfbb` passed isolated validator [49735504724](https://github.com/brendonw87-eng/Aicoder-validation/actions/runs/49735504724) and independent Linux/Windows CI, Chromium and mock native graphical integrations. Its exact tree `b2e9ab6c4b6de2ba8e252a1faaa084d9a02d1ec6` matches the PR CI merge commit. The resulting Windows archive passed hosted native Windows installation, tamper refusal and four-mode setup with no credentials. Real provider, physical Windows installation and iPhone acceptance remain outstanding.

The current recovery application `96c4ca1656b5135abd11f3f598e4a17396704c93` fixes the Free API graphical default and passed isolated validator [49746993598](https://github.com/brendonw87-eng/Aicoder-validation/actions/runs/49746993598), independent [CI 49748189876](https://github.com/brendonw87-eng/Aicoder/actions/runs/49748189876), [Chromium 49748189885](https://github.com/brendonw87-eng/Aicoder/actions/runs/49748189885) and [native graphical 49748190133](https://github.com/brendonw87-eng/Aicoder/actions/runs/49748190133). The CI application tree `a373c922f630e85081dbdbeb62604a6673dd5af2` matches the verified recovery tree. The downloadable archive below was independently digest-checked and its actual Linux amd64 and Windows amd64 executables passed credential-empty setup checks; the Windows package also passed native installation and tamper rejection. See the [owner acceptance runbook](docs/aicoder-acceptance-runbook.md) for physical Windows, iPhone and real-provider acceptance steps.

**A fast Rust terminal agent that turns your existing coding CLIs, subscriptions, and API keys into one governed engineering team.**

[![CI](https://github.com/brendonw87-eng/Aicoder/actions/workflows/ci.yml/badge.svg)](https://github.com/brendonw87-eng/Aicoder/actions/workflows/ci.yml)
[![Latest Release](https://img.shields.io/github/v/release/brendonw87-eng/Aicoder)](https://github.com/brendonw87-eng/Aicoder/releases/latest)

![GoshCoder 2.3.6 running Codex CLI, Claude Code, Muse Code, and OpenRouter together with live Provider Usage](docs/handbook/screenshots/provider-usage-sidebar.png)

</div>

GoshCoder is a single-binary terminal coding agent for Linux, macOS, and Windows (compatible with [pi](https://github.com/earendil-works/pi) session and credential formats). It connects to **43 API providers and gateways** and drives **11 installed coding agents**—Claude Code, Codex, Muse Code, Copilot CLI, Grok Build, Kimi Code CLI, Mistral Vibe, OpenCode, Devin, Kiro, and Antigravity—through the sign-ins you already have.

---

## How GoshCoder is different

Most coding tools lock you into one vendor, run one model at a time, and rely on prompts to keep long sessions on track. GoshCoder is built as a **multi-model engineering orchestrator** with hard Rust guardrails:

- **Use the subscriptions you already pay for — alongside API keys.** Drive official vendor CLIs directly without handing GoshCoder your subscription credentials, or mix in API keys and gateways (OpenRouter, OmniRoute, Tailscale Aperture). GoshCoder tracks metered spend separately from subscriptions and never silently falls back from a subscription to a paid API.
- **A real team of models, not one model grading its own homework.** Assign different providers to distinct roles: an **Executor** writes code, an independent **Advisor** (`/advisor`) reviews plans and finished work, a dormant read-only **Arbitrator** steps in only on genuine deadlocks, a fresh-session **Auditor** runs two-stage reviews without inheriting prior bias, and a cheap tool-less **Summarizer** prepares context handovers.
- **Deterministic Rust guardrails, not prompt-only autonomy.** Optional **Auto Mode** (`/auto`, off by default) pairs TypeSafe's structured **Jev** decision engine with a deterministic Rust state machine: validated audit contracts, audit-specific advisor approvals, mandatory feature-freeze hardening before returning to new features, and eight independent budget caps.
- **Built for multi-hour runs you can see and recover.** Live **Engineering Team** and **Provider Usage** panels show the actual resolved model for every role alongside subscription allowances, reset countdowns, and metered spend. Multi-iteration **Ralph** loops (`/ralph`), monitored background tests (4-hour default ceiling), and non-destructive `-continue` / `-resume` survive compaction, rate limits, and restarts.
- **Native Rust speed that stays responsive.** Network calls, advisor reviews, summarization, and usage refreshes run off the UI loop so scrolling, inspecting details (`F2`/`F3`/`F4`), and cancelling (`Esc`) stay instant even during long waits.

### At a glance

| Capability | Typical single-vendor CLI | Generic multi-model CLI | GoshCoder |
| --- | --- | --- | --- |
| **Models & billing** | Locked to one vendor | Metered API keys only | **43 API providers + 11 coding CLIs** via existing sign-ins |
| **Review & audits** | Same model self-reviews | Manual model switching | **Advisor + read-only Arbitrator + fresh two-stage Audits** |
| **Autonomous guardrails** | Prompt-driven loops | Basic retries | **Optional Jev Auto Mode + deterministic Rust policy & budgets** |
| **Long-running work** | Drifts or stalls on restart | Manual recovery | **Ralph loops, 4h background tracking & non-destructive resume** |
| **Usage visibility** | One provider at a time | Raw token totals | **Live Team + Provider Usage sidebar** (allowances, resets, spend) |

---

## Install the development preview

There is no published Aicoder release yet. Do not pipe the inherited release
installers into a shell or PowerShell for preview installation: when no release
exists they may build the repository's default branch, which is not Aicoder's
feature branch.

**Exact source build (Windows/Linux)**

Use Git and Rust stable, and check out an independently verified application
commit. Commit `96c4ca1656b5135abd11f3f598e4a17396704c93` passed
isolated validation, independent CI, browser and native integration checks.
The current preview opens with Free API (zero additional cost) selected:

```sh
git clone https://github.com/brendonw87-eng/Aicoder.git
cd Aicoder
git checkout --detach 96c4ca1656b5135abd11f3f598e4a17396704c93
cargo build --release --locked --bin goshcoder
```

Launch the resulting executable explicitly (avoid an older binary on PATH):

- Windows PowerShell: `& .\target\release\goshcoder.exe workspace --graphical-setup`
- Linux: `./target/release/goshcoder workspace --graphical-setup`

Alternatively, download the `goshcoder-Linux` artifact from the exact
[successful PR CI run](https://github.com/brendonw87-eng/Aicoder/actions/runs/49748189876)
for recovery application commit `96c4ca1656b5135abd11f3f598e4a17396704c93`
(artifact ID 16975532878), if still available. The package version is
`2.3.6-dev+ba8360a` because CI checked out the temporary PR merge commit
`ba8360a29a425f4ae60a4c9693356e653e906670`, whose Git tree is identical to the
validated recovery application. The CI bundle contains three
platform archives (Linux amd64/arm64 and Windows amd64); it does **not**
include the generated release `checksums.txt`. Verify the downloaded outer
ZIP against GitHub's artifact SHA-256 before extracting:

```text
a65d03b2926b7a03b6513fae5f39740f16be14232df1d7a12e19995dc3e7eae3
```

Use `Get-FileHash -Algorithm SHA256 .\goshcoder-Linux.zip` on Windows
or `sha256sum goshcoder-Linux.zip` on Linux (use the actual downloaded
filename). If the digest differs, or this exact artifact is unavailable,
stop and use the pinned source build instead. Extract the outer ZIP,
then extract the desired platform archive to a separate directory and
run its executable explicitly. Do not treat locally calculated inner
archive hashes as official release checksums. The current PR package passed
Linux archive round-trip CI and the actual Linux amd64 binary passed
credential-empty Free API-default/setup checks. The current Windows amd64 archive passed hosted native Windows PowerShell
installation, tamper rejection, the Free API-default four-mode graphical setup
and dedicated Free API-only setup with no credentials in [validation run
49762306872](https://github.com/brendonw87-eng/Aicoder-validation/actions/runs/49762306872). Its inner ZIP SHA-256 is
`7a234f413e4094cbd2018efd234dd0582c914609dc7b5ecf8f8be46a621f988c`
(observed from the digest-verified outer artifact, not an official release
checksum). The earlier Windows package also passed [49738651885](https://github.com/brendonw87-eng/Aicoder-validation/actions/runs/49738651885).
Physical owner workstation installation remains unverified. These are
development artifacts, not a production release.

The graphical setup page can be opened and inspected with an isolated empty
credential store. The four modes are Free API (named zero-priced routes only),
Subscription (verified included allowances only, currently fail-closed), Paid API
(explicit per-model approval required), and Mixed (same restrictions per route).
No eligible models should appear in an empty credential store. Real free and
paid routes have not been accepted on actual accounts; do not configure or
activate credentials, authorize charges or perform inference during development.


---

## Upstream GoshCoder terminal reference

The following inherited CLI examples describe upstream functionality, not the Aicoder governed graphical workspace acceptance path. Do not use them for live inference during development. For reference, upstream GoshCoder can be run in a project directory:

```sh
goshcoder                              # open the terminal UI (guided provider picker on first run)
goshcoder providers                    # list ready API providers and detected coding CLIs
goshcoder -m claude-code/default       # start directly with an installed coding agent
goshcoder -continue                    # resume your last session (restores active Auto Mode)
goshcoder run -tools "fix the tests"   # one-shot run for scripts and CI
```

### Essential commands & keys

| Input | What it does |
| --- | --- |
| `/` | Open the command palette |
| `Ctrl+L` or `/model` | Switch executor model or coding CLI |
| `/login` | Add an API key or gateway |
| `/advisor` | Configure Advisor and dormant Independent Arbitrator |
| `/auto` | Configure optional Intelligent Auto Mode (profiles, Jev, audits, budgets) |
| `/ralph` | Start or manage an autonomous multi-iteration mission |
| `/planner` | Draft and annotate a plan in your browser before editing code |
| `/btw` | Ask a side question without cluttering the main thread |
| `F2` / `F3` / `F4` | Expand sidebar details / focus & scroll team panel / narrow-screen Team overlay |
| `Esc` | Cancel the current turn, wait, backoff, review, or decision call immediately |

---

## In action

**Driving an external coding agent** — inline diffs, clarifying questions, and permission prompts directly in the terminal:

![Driving Claude Code inside GoshCoder with inline diffs and permission prompts](docs/screenshots/agents.png)

**Expanded Team & Provider Usage (`F2`)** — pins the compact team roster while scrolling full per-role metadata, deduplicated subscription accounts, session vs. task spend, and task budget:

![Expanded sidebar showing per-role details and Provider Usage breakdown](docs/handbook/screenshots/provider-usage-expanded.png)

---

## Documentation

- **[User Guide](docs/guide.md)** — Coding agents, Engineering Team & Provider Usage sidebar, Advisor/Arbitrator workflow, Ralph setup, and worked Auto Mode examples.
- **[Auto Mode Guide](docs/auto-mode-guide.md)** — Step-by-step Jev setup, engineering profiles, deterministic lifecycle & audit recovery, troubleshooting, and live acceptance checks.
- **[Reference](docs/reference.md)** — CLI flags, slash commands, `auto.json` schema, lifecycle invariants, MCP servers, and security boundaries.
- **[Illustrated Handbook](docs/handbook/index.html)** — Searchable browser manual with screenshots and architecture notes.
- **[Changelog](CHANGELOG.md)** — Release history (`2.3.6` and earlier).
- **[CONTINUE.md](CONTINUE.md)** — Maintainer and contributor handoff notes.

---

## Credits & License

Built on [pi](https://github.com/earendil-works/pi) by Mario Zechner and the pi extensions credited in [NOTICE](NOTICE) (not affiliated with or endorsed by them). Licensed under the [MIT License](LICENSE).


## Aicoder graphical workspace: experimental remote access

The workspace listens only on IPv4 localhost. Once a specific provider/model
route is eligible and separately authorized for real acceptance, the Free API
CLI can start an explicitly time-limited remote session with
`goshcoder workspace --free-api-model provider/exact-free-model --ssh-forward-minutes 30`.
The model is a placeholder for an explicitly approved eligible model reference.
The legacy `--subscription-model provider/model` launcher remains fail-closed
until included-allowance-only admission is verified. Do not activate credentials
or run inference during development. Use a separately configured SSH server
and an SSH client with verified host keys
to forward the exact localhost port shown in the host terminal. Do not expose
the HTTP listener or share the original host workspace URL.

In that same host terminal, type `add-device` to generate a separate private
URL for one client, and `revoke-device ID` (using its displayed numeric ID)
to revoke that credential. A maximum of 16 credentials may be issued per
lease. Press Enter on an empty line to revoke the whole lease; EOF and
unrecognized commands also revoke it. All credentials expire with the lease.
These are bearer credentials, not hardware-bound identities; protect the URLs
and SSH account. Revocation blocks new admissions, not previously admitted
operations. SSH server configuration, physical iPhone testing and individual
device browser acceptance are separate requirements. These CLI launchers do
not authorize paid model routes. Paid API and Mixed require explicit graphical
per-model charge authorization; the preview has no documented equivalent
remote paid launcher. There is no silent metered fallback.


## Experimental Sign in with ChatGPT integration

Aicoder is implementing the official open-source public-client protocol:
https://developers.openai.com/siwc/token-sharing-open-source/sign-in .
The first stage constructs dynamic registration and reauthorization requests,
binds callbacks to their exact IPv4 loopback URI, verifies state, preserves
the issued client ID and checks the plan-usage scope. The transport stage adds stable host identity in a private application directory,
a bounded IPv4 loopback listener, system-browser authorization, fixed HTTPS
exchange with redirects disabled, and strict token-response admission. Tokens
remain unverified and are not installed or persisted. JWKS signature and
identity validation, protected account storage, refresh, UI integration,
and allowance-only model admission remain mandatory before activation.
No purchased-credit permission, API-key fallback or inference is enabled by
this stage.

### ChatGPT identity verification

The isolated Stage 3 verifier retrieves keys only from the fixed OpenAI HTTPS
JWKS endpoint, rejects redirects, verifies RS256 signatures and enforces issuer,
client audience, expiration, issued-at, nonce and subject. Returning identities
must match the previously verified subject and client ID. Verification currently
discards tokens rather than activating credentials. Signed identity is not proof
of subscription billing eligibility; model execution remains disabled.

Offline regression fixtures exercise valid RS256 signatures, signed invalid claims,
tampered tokens, duplicate signing keys and mock registration/token/JWKS exchange.
These tests use no real account, credential activation or inference.

### Dormant account binding (Stage 4 foundation)

The isolated account-binding primitive retains only verified subject, issued client
ID and local host identity. Unix persistence requires an owner-controlled private
directory, creates a 0600 file, refuses replacement and rejects insecure files,
symlinks, hard links and invalid host bindings on load. Non-Unix persistence fails
closed until platform protection is implemented. No tokens are persisted or
activated, and no catalog, refresh or model execution is wired by this stage.

### Isolated OS protection primitives

Windows uses current-user DPAPI with identity-derived entropy and no UI or
machine scope. Linux uses a fixed /usr/bin/secret-tool Secret Service adapter,
passing synthetic or future secret material via stdin rather than command
arguments. Backend failures do not fall back to plaintext. The adapters remain
disconnected from live credentials and inference. Native platform testing,
record lifecycle, deletion, rotation and protected activation remain required.

Native Windows synthetic DPAPI round-trip and wrong-entropy rejection are
covered by a Windows-only regression. Linux Secret Service round-trip and
cleanup require an explicitly provisioned disposable unlocked test keyring;
the test is ignored by default and is not native acceptance evidence until run.

### Dormant protected record lifecycle

The candidate adds Unix private atomic no-overwrite opaque record publication,
bounded record loading, identity-bound recovery and backend-first deletion.
Windows DPAPI callers have a ten-second response deadline and a single in-flight
native operation limit; a timed-out native call is not forcibly cancelled.
Windows durable record persistence, crash recovery, rotation and Linux keyring
provisioning remain outstanding. No live tokens or inference are wired.

### Dormant Windows durable credential state

A Windows-only DPAPI record transaction uses an exclusive OS file handle,
same-directory flushed temporary state and write-through replacement. Generation
checks reject stale rotation/deletion; deletion publishes a tombstone and blocks
implicit recreation. This is logical deletion, not secure erasure or provider
revocation. It assumes a trusted owner-controlled directory; rollback by a
same-user filesystem adversary and abrupt power-loss durability have not been
established. Native synthetic Windows regression acceptance is mandatory before
activation. No live credentials, catalog activation or inference are connected.

### First-release core journey

Native graphical integration coverage now targets project memory save/search/reload,
Council consultation, refinement, synthesis, history restoration and project isolation.
Council uses an explicitly enabled Rust-test-only responder, never live inference.
Production subscription eligibility and dispatch remain unchanged. Native browser
acceptance is required independently of the isolated Rust/JS validator.

The native integration test also terminates and restarts the Rust workspace
process using the same registry, then checks memory, Council history, synthesis
and project isolation. The responder verifies the actual retrieved memory value,
not merely the keyword already present in the question. Acceptance is pending.

Mobile workspace: collapse the Projects sidebar using the header Projects button
on narrow screens. The desktop sidebar remains visible. Touch-sized navigation,
16px input text and safe-area composer spacing improve phone usability. The native
browser suite checks a 390px viewport; this is not physical iPhone acceptance.

### Project registry restart recovery

The registry uses an exclusive OS file lock held for the entire store lifetime.
The persistent `registry.lock` file is not deleted on shutdown; the OS releases
ownership on process exit. Never delete the lock file while Aicoder is running.
An old directory named `registry.lock` is rejected (it may have a live legacy
owner). Only after stopping every old Aicoder process and confirming no registry
owner remains, remove that empty legacy directory, then launch the new version.
Do not delete project snapshots. Native crash/restart and concurrent-owner tests
remain required independently of the isolated validator.

First-release acceptance requires a physical iPhone test over an independently
authenticated SSH connection with verified host keys and client loopback port
forwarding. Use a distinct device URL, verify expiry/revocation and reconnect;
never expose the workspace HTTP port or share the owner token. Real-provider
acceptance requires an explicitly authorized eligible account, model, auth
mechanism and billing route; OAuth alone does not establish included-allowance
eligibility. Do not enable paid fallback.

**Development inference hold:** do not activate live credentials or dispatch
inference during development. Subscription mode still has no verified
included-plan-only contract; discovery, login and model admission deny
unverified subscription routes, including existing OAuth credentials. Free API
supports only eligible named zero-price routes; Paid API and Mixed require
explicit paid-route and model authorization. None establishes real-provider
acceptance by itself. Offline mock-provider tests remain available only in test
binaries. The official OpenAI sign-in guide allows plan allowance or available
credits; included-allowance admission requires documented enforcement of the
owner’s no-additional-spend policy. See https://developers.openai.com/siwc/quickstart and
https://developers.openai.com/cookbook/articles/sign-in-with-chatgpt.


### Dormant ChatGPT registration recovery

The official Sign in with ChatGPT cookbook and pinned devkit authorization source (openai/sign-in-with-chatgpt-devkit, 0a36fefeb913055c8c7a1a29b63d82b96b2e841a) require storing the issued client identifier before exchanging a one-time authorization code. The dormant Unix registration path now atomically publishes only the host/client mapping in the private application directory; a failed exchange retains it for fresh PKCE/state/nonce authorization. Changed identities and invalid storage block exchange. Windows registration uses current-user DPAPI with a distinct host-bound entropy domain, rejects reparse-point registration records and publishes with write-through no-replacement rename. Non-Unix/non-Windows platforms remain fail-closed. No tokens are persisted or activated. This single-registration checkpoint is not a verified account binding, a billing grant, or permission to infer. The production included-allowance admission hold remains unchanged. OpenAI Help Center article 20001542 (https://help.openai.com/en/articles/20001542-using-your-chatgpt-plan-in-other-apps-and-sites) documents that personal-plan credit use by participating apps defaults off; the app must have a 100% limit to use credits, and a lower limit prevents credit use. Credit permission and automatic purchase are separate controls. This is a promising provider-side included-allowance-only route, but the application's open-source registration scope, runtime visibility of those controls, and operator acceptance remain unverified. Do not enable inference until the application-specific control and admission requirements are independently established.


### Included-allowance setup guidance

Isolated validator 49674129285/job 153005866565 accepted exact tree 0537b82cb78eb3b20ec3e8543abea81f6b7fa7c5 (1,386 Rust tests passed, 6 ignored; 35 JS passed, zero failures), published as b23a17eb3f8c862d9fa16168467a03a282e99919. Windows-native CI is a separate gate. The graphical and CLI setup now explain why no eligible model or login is available under the hold and direct operators to https://chatgpt.com/settings/usage without transferring a credential or opening the link automatically. For eligible personal accounts where available, disable app credit use and set the registered app limit below 100%; the settings are provider controls, not an Aicoder activation grant. The official open-source model and inference API contracts do not establish a machine-readable credit-policy attestation; no local assertion or unsupported endpoint unlocks admission. The empty included-allowance provider allowlist and no-fallback policy remain unchanged.
