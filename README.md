<div align="center">

# GoshCoder

**A fast terminal coding agent written in Rust.**
Use your API keys or drive the coding agents you already pay for, all in one terminal UI.

[![CI](https://github.com/goshitsarch-eng/GoshCoder/actions/workflows/ci.yml/badge.svg)](https://github.com/goshitsarch-eng/GoshCoder/actions/workflows/ci.yml)

![GoshCoder reading a project's README and answering a question about it](docs/screenshots/chat.png)

</div>

GoshCoder is a single-binary terminal coding agent for Linux, macOS, and Windows. It speaks the same session and credential formats as [pi](https://github.com/earendil-works/pi), works with 43 API providers and gateways (including TypeSafe Jev), and can run eleven installed coding agents (Claude Code, Codex, Muse Code, Copilot CLI, Grok Build, Kimi Code CLI, Mistral Vibe, OpenCode, Devin, Kiro, and Antigravity) using the sign-ins you already have.

## What it does

- **Use any model or coding agent you have.** Plug in an API key, point it at OmniRoute or Tailscale Aperture, or run a vendor's CLI directly without handing GoshCoder your subscription credentials.
- **Edit code and run tools safely.** Reads, searches, edits, creates files, runs shell commands inside your project folder, and connects your MCP servers (`goshcoder mcp add`).
- **Second opinion and deadlock arbitration.** Pair your primary model with an **Advisor** (`/advisor`) to review plans, risky steps, and finished work, plus an optional read-only **Independent Arbitrator** that only steps in when the two models genuinely deadlock.
- **Intelligent Auto Mode (optional, off by default).** Powered by TypeSafe's structured **Jev** decision engine (`/auto`), Auto Mode classifies tasks against your rubric, switches configured engineering profiles (executors, advisors, arbitrators, and coding-agent bridges), safely reapplies updated profiles inside paused/active missions without losing budgets or Ralph progress (`/auto profile reapply`), prevents audit loops with post-hardening timer/Ralph resets and cooldowns, recovers boundedly from temporary provider rate limits (`Retry-After` + countdowns, never silently falling back to metered APIs), starts/resumes Ralph loops cleanly, rotates context via an independent inexpensive summarizer, runs periodic fresh-session independent audits and autonomous hardening with deterministic stage progression and completion gates (across native tools and external MCP relays without repeating completed stages or letting discretionary retention block mandatory progression), associates mandatory advisor approvals with exact audit revisions/hashes, monitors long-running background verification jobs, and delivers complete actionable advisor feedback while Rust deterministically enforces every policy, permission, and budget gate.
- **Built for long unattended runs.** Run multi-iteration **Ralph** loops (`/ralph`) and autonomous hardening phases that track long-running background tests (4-hour default ceiling), keep evidence fresh, and survive compaction and restarts (`-continue`, `-resume`).
- **Model-first Engineering Team sidebar & Provider Usage visibility.** Shows every configured engineering role simultaneously — Executor, Advisor, Arbitrator, Jev Decision Engine, Summarizer, Ralph Mission Manager, Lifecycle, and Background Verification — displaying the **actual resolved AI model** prominently (for example `Astra 6.3` over `Codex CLI · ChatGPT subscription`, `Opus 5.5` over `Claude Code · Subscription`, `Wonder Full 1.0` over `Muse Code · Subscription`), with a compact **`PROVIDER USAGE`** section in available vertical space beneath Lifecycle showing deduplicated subscription allowances, live reset countdowns, per-model metered API spend, and configured task budget vs. official provider key balances. Includes Expanded details (`F2`), independent scrolling/folding (`F3`), a narrow-terminal Team overlay (`F4`), truthful live-vs-persisted CLI status, and honest freshness/unavailable reporting.
- **Plan before touching code.** `/planner` drafts a plan you can review and annotate in your browser before edits begin, and `/btw` answers quick side questions without cluttering your thread.
- **Stays snappy while waiting and on huge sessions.** Auto Mode Jev calls, summarization, advisor reviews, provider usage refreshes, and background checks run off the TUI event loop so keypresses, scrolling, sidebar inspection, terminal resizes, and `Esc` cancellation stay responsive during long waits, while incremental transcript rendering keeps multi-megabyte sessions fast and idle external agents shut down cleanly.

## Install

**Linux and macOS (latest published GitHub release)**

```sh
curl -fsSL https://raw.githubusercontent.com/goshitsarch-eng/goshcoder/main/install.sh | sh
```

**Windows PowerShell (latest published GitHub release)**

```powershell
irm https://raw.githubusercontent.com/goshitsarch-eng/goshcoder/main/install.ps1 | iex
```

**Install the newest build directly from GitHub `main` (source build, preserves `~/.goshcoder/agent/` and workspace sessions)**

```sh
# Linux / macOS
curl -fsSL https://raw.githubusercontent.com/goshitsarch-eng/goshcoder/main/install.sh | sh -s -- --from-source
```

```powershell
# Windows (PowerShell)
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/goshitsarch-eng/goshcoder/main/install.ps1))) -FromSource
```

Both release installers check SHA-256 checksums before installing. Source installs require [rustup](https://rustup.rs) (which installs the pinned toolchain from `rust-toolchain.toml` automatically), or you can clone the repo and run `make install`. Pre-built cross-platform CI archives for every commit on `main` are also available on the [GitHub Actions CI page](https://github.com/goshitsarch-eng/GoshCoder/actions/workflows/ci.yml).

## Quick start

Run `goshcoder` in any project folder:

```sh
goshcoder                              # open the terminal UI (picks a provider on first run)
goshcoder providers                    # see which APIs and coding agents are ready
goshcoder -m claude-code/default       # start directly with an installed coding agent
goshcoder auto status                  # inspect live or persisted Auto Mode status (Manual by default)
goshcoder auto profile reapply         # safely apply updated profile assignments to a paused mission
goshcoder run -tools "fix the tests"   # one-shot run for scripts
```

Handy commands and shortcuts inside chat:

| Input | Action |
| --- | --- |
| `/` | Open the command palette |
| `Ctrl+L` or `/model` | Switch model or coding agent |
| `/login` | Add an API key |
| `/auto` | Configure Intelligent Auto Mode (Jev, profiles, rubrics, summarizer, audits, rate-limit recovery) |
| `/auto profile reapply` | Safely apply updated profile assignments to the active/paused mission without losing state |
| `/advisor` | Configure the Advisor and optional Independent Arbitrator |
| `/ralph` | Start or manage an autonomous multi-iteration loop |
| `/sidebar` | Control the Engineering Team & Provider Usage sidebar (`compact`, `expanded`, `focus`, `overlay`, `toggle`) |
| `F2` / `Alt+E` | Toggle Engineering Team sidebar between Compact roster and Expanded details (including full Provider Usage) |
| `F3` / `Alt+S` | Focus sidebar (`↑↓` scroll, `Enter` fold section, `Esc` return) or open Team view on narrow screens |
| `F4` / `Alt+T` | Open or close full-width Engineering Team view (always available down to `80×24`) |
| `/planner` | Draft and review a plan in the browser |
| `/resume` or `-continue` | Pick up an earlier session (automatically restores active Auto Mode unless `-auto=manual` is passed) |
| `/compact` | Compact conversation context |
| `Esc` | Stop the current reply, rate-limit backoff, classification, summarization, consultation, or arbitration |

## In action

**Engineering Team & Provider Usage sidebar (`2.3.5`).** Resolved AI models take prominence (`Astra 6.3` over `Codex CLI · ChatGPT subscription`, `Opus 5.5` over `Claude Code · Subscription`, `Wonder Full 1.0` over `Muse Code · Subscription`), while **`PROVIDER USAGE`** occupies spare vertical space beneath Lifecycle with deduplicated subscription allowances, live reset countdowns, per-model OpenRouter API spend, and configured task budget:

![GoshCoder 2.3.5 compact sidebar showing model-first Engineering Team cards and Provider Usage](docs/handbook/screenshots/provider-usage-sidebar.png)

**Expanded sidebar (`F2`) with full Provider Usage breakdown.** Pins the compact team roster while scrolling full per-role metadata, freshness status, deduplicated subscription accounts, session vs. task API spend, and official OpenRouter key balance separated cleanly from the configured task budget:

![GoshCoder 2.3.5 expanded sidebar with Provider Usage details](docs/handbook/screenshots/provider-usage-expanded.png)

**Independent Arbitrator settings.** Off by default, read-only, separate from advisor fallback, and dormant until a real technical deadlock happens:

![Advisor settings panel scrolled to the Independent Arbitrator section](docs/handbook/screenshots/arbitrator-settings.png)

**Driving an external coding agent.** Inline diffs, questions, and permission prompts right in the terminal:

![A session where an external coding agent asked a question and now asks permission before editing a file](docs/screenshots/agents.png)

## Documentation

The README stays short on purpose. Deeper docs live here:

- **[User Guide](docs/guide.md):** Using the 11 coding agents, model-first Engineering Team & Provider Usage sidebar, Auto Mode architecture/lifecycle overview and 8 worked examples, Advisor & Independent Arbitrator workflow, overnight Ralph config, and the usage/allowance matrix.
- **[Practical Auto Mode User Guide](docs/auto-mode-guide.md):** Step-by-step setup (Jev, cheap summarizer, profiles, validated PowerShell script, rubrics, budgets, rate-limit recovery), deterministic lifecycle progression & external MCP relay reconciliation (`2.3.5`), Provider Usage & model identity visibility, preventing audit loops, safe profile reassignment, non-destructive GoshDOS `2.3.4` Stage 1 recovery and `2.3.1`/`2.3.2`/`2.3.3` recovery commands, Tiered AI Engineering methodology, troubleshooting, live-provider acceptance checklist, and GoshDOS orchestration readiness.
- **[Reference](docs/reference.md):** Every CLI flag, `/auto` and `/sidebar` command, `auto.json` setting (including `rateLimitRecovery` and anti-audit-loop cooldowns), deterministic lifecycle invariants & advisor review association, Jev API detail, provider usage mechanisms & limitations, policy rules, MCP options, and security boundaries.
- **[Illustrated Handbook](docs/handbook/index.html):** Full searchable manual with screenshots and architecture notes (open in a browser).
- **[Changelog](CHANGELOG.md):** Release notes for 2.3.5 and earlier versions.
- **[CONTINUE.md](CONTINUE.md):** Maintainer and contributor notes.

## Credits & License

Built on [pi](https://github.com/earendil-works/pi) by Mario Zechner and the pi extensions credited in [NOTICE](NOTICE) (not affiliated with or endorsed by them). Licensed under the [MIT License](LICENSE).
