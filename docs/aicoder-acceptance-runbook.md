# Aicoder — owner acceptance runbook

This is a development-preview checklist, not a release or a claim of physical
device or real-provider acceptance. Keep main and both draft PRs unmerged.
No live credential activation or inference during development. Preparation and
credential-empty setup inspection are authorized; the provider-dependent steps
below are conditional on the specific authorized scope and safe account preflight.

**Owner acceptance authorization (2026-12-16 AEST):** the owner explicitly authorized final real-provider acceptance using only `openrouter/google/gemma-4-26b-a4b-it:free` and `openrouter/google/gemma-4-31b-it:free` via the normal OpenRouter API key mechanism, zero monetary spend, no credit purchases and no paid fallback. This is a tightly scoped acceptance authorization, not authorization for other routes, metered inference, subscription activation, or autonomous release/merge. Account preflight (Free plan, no purchased credits/payment method/auto top-up/BYOK; current zero prices and remaining allowance), isolated credentials, usage/balance evidence and physical-device steps remain mandatory. Only the owner enters the key locally; never request it in chat or persist it in Git. No account/key/inference or physical test was executed in this checkpoint. Follow the runbook and stop on ambiguity or charge.

## A. Credential-empty Windows workstation check

Use the exact verified Windows CI artifact identified in README, not an upstream
release or an installer that may fall back to the default branch. Verify the
outer archive SHA-256 before unpacking it. Extract the Windows amd64 inner ZIP
to a new private directory; do not modify PATH, overwrite an existing install,
or use a production project. Record the application commit, CI artifact ID,
outer hash and reported executable version. The CI version suffix may identify
the temporary PR merge commit whose Git tree matches the application commit.

Use Windows PowerShell or PowerShell 7 in the directory containing the extracted
`goshcoder.exe`. This test deliberately passes no ambient provider variables
and uses a new disposable agent directory and project, not the normal
credential store. Do not enter any key, token, or paid approval.

```powershell
$exe = (Resolve-Path -LiteralPath '.\goshcoder.exe').Path
$root = Join-Path ([System.IO.Path]::GetTempPath()) ("aicoder-accept-" + [guid]::NewGuid())
$homeDir = Join-Path $root 'home'
$project = Join-Path $root 'project'
$tempDir = Join-Path $root 'temp'
$agent = Join-Path $homeDir 'agent'
$appData = Join-Path $homeDir 'appdata'
$localAppData = Join-Path $homeDir 'localappdata'
$homeDir,$project,$tempDir,$agent,$appData,$localAppData |
    ForEach-Object { New-Item -ItemType Directory -Path $_ -Force | Out-Null }

function Start-AicoderPreview([string]$argString) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exe
    $psi.Arguments = $argString
    $psi.WorkingDirectory = $project
    $psi.UseShellExecute = $false
    $psi.EnvironmentVariables.Clear()
    $psi.EnvironmentVariables['SystemRoot'] = $env:SystemRoot
    $psi.EnvironmentVariables['WINDIR'] = $env:SystemRoot
    $psi.EnvironmentVariables['PATH'] = (Join-Path $env:SystemRoot 'System32')
    $psi.EnvironmentVariables['HOME'] = $homeDir
    $psi.EnvironmentVariables['USERPROFILE'] = $homeDir
    $psi.EnvironmentVariables['APPDATA'] = $appData
    $psi.EnvironmentVariables['LOCALAPPDATA'] = $localAppData
    $psi.EnvironmentVariables['TEMP'] = $tempDir
    $psi.EnvironmentVariables['TMP'] = $tempDir
    $psi.EnvironmentVariables['GOSHCODER_AGENT_DIR'] = $agent
    [System.Diagnostics.Process]::Start($psi)
}

$p = Start-AicoderPreview 'version'
$p.WaitForExit()
if ($p.ExitCode -ne 0) { throw 'Version check failed; stop.' }
$p = Start-AicoderPreview 'workspace setup'
$p.WaitForExit()
if ($p.ExitCode -ne 0) { throw 'Setup discovery failed; stop.' }
$p = Start-AicoderPreview 'workspace --graphical-setup'
```

Open only the private localhost setup URL printed by the last process in the
host browser. Don't share the URL or include it in screenshots or logs.

- [ ] CLI version corresponds to the downloaded CI package; setup reports zero
  eligible configured models for Free API, Subscription, Paid API and Mixed.
- [ ] Initial graphical billing choice is Free API (zero cost); no paid
  approval and no eligible model are present; Open workspace is disabled.
- [ ] Switching each mode still exposes no eligible configured model, and no
  inference takes place. Do not check the paid authorization box.
- [ ] Stop the setup process (`Stop-Process -Id $p.Id` if it is still running).
  Start `$p = Start-AicoderPreview 'workspace --free-api-setup'` and confirm
  the selector exposes only Free API with no eligible configured model.
- [ ] Stop the test process and close the private browser tab. Keep any
  non-secret result summary, then delete only the newly created disposable
  `$root` directory if it is no longer needed. Do not remove existing user
  credentials or project data. Record pass/fail and Windows version.

If any criterion fails, stop and record the exact error without keys, private
URLs, credentials, or real project data. This is a physical Windows
credential-empty portable preview installation/setup check; it does not prove
a real model works or replace the hosted script-installation evidence. The exact current archive has hosted native Windows installation, tamper
rejection and credential-empty four-mode and Free API-only setup evidence in
[49762306872](https://github.com/brendonw87-eng/Aicoder-validation/actions/runs/49762306872). Do not repeat this check solely to increase counts.

## B. Physical iPhone access — provider-dependent and preflight-gated

The production workspace requires an eligible model to start. Mock-browser
and lease tests prove mechanics, not physical iPhone access. Do not bypass
model admission, share the setup/owner token, or introduce a public listener
to unblock this check. The host must have separately configured, authenticated
SSH access; verify host keys out of band. The application remains bound to
IPv4 loopback.

Only after the owner separately authorizes the specific real free route and
it is eligible, launch from the host against a disposable project:

```text
goshcoder workspace --free-api-model provider/exact-free-model --ssh-forward-minutes 10
```

Here the model reference is a placeholder, not a valid model selection;
use the explicitly approved eligible reference. The CLI also has an explicit
subscription launcher, but that route remains fail-closed while included-only
admission is unverified. Paid API/Mixed require explicit graphical authorization
and do not have an equivalent documented remote launcher in this preview.

Use an SSH client on the iPhone supporting local-port forwards. Configure the
equivalent of the exact command printed by the host (same port on both ends,
client bind `127.0.0.1`, independently verified SSH host key, authenticated
host account). Do not disable host-key checking, port-forward the application's
HTTP port directly through a firewall/router, or publish the workspace URL.

- [ ] Host terminal `add-device` issues a distinct device URL and numeric ID;
  open only that device URL in the phone's browser through the private SSH
  tunnel. Keep the owner workspace URL exclusively on the host.
- [ ] Open project navigation and chat layout. Use a second device credential
  if practical; verify `revoke-device ID` blocks new admissions from the
  revoked URL without revoking the other device or owner.
- [ ] Check that a newly issued device URL works while the lease is valid and
  fails after expiry or global revocation (press Enter on an empty host line).
  Do not claim revocation rolls back operations that were already admitted.
- [ ] Close the tunnel and confirm the phone cannot directly reach the
  localhost-bound service. Stop the host workspace and discard the test data.
  Record iOS/browser version, success or precise failure and revocation results,
  not private device URLs, SSH credentials or host addresses.

## C. Real-provider and product acceptance — exact owner-authorized scope

No accounts, keys, credits, subscriptions or inference are to be activated
during development. Before real acceptance, obtain owner approval for an exact
provider, credential mechanism and named model route. Confirm current provider
published terms and zero-price eligibility, account billing policy, and usage
visibility; do not purchase credits or rely on a provider/model name alone.
Subscription requires a verified included-allowance-only contract. Paid API
or Mixed usage requires separate explicit charge authorization; it is not
authorized by this runbook. If the named free route is unavailable or returns a
limit error, stop; do not rotate to an unapproved metered model.

For later zero-cost acceptance, the inspected application catalog contains
`openrouter/google/gemma-4-26b-a4b-it:free` and
`openrouter/google/gemma-4-31b-it:free`, both with zero input, output and cache
rates and the direct OpenRouter API endpoint. These are two distinct named
model identities through the same gateway, not two verified providers or
proof of live eligibility. Check the current provider catalog/terms and
actual account admission again before authorizing either; do not activate a
key or send a request as part of this documentation check.

### Candidate route preflight (public documentation, 2026-12-16 AEST)

The exact current provider pages list [Gemma 4 26B A4B (free)](https://openrouter.ai/google/gemma-4-26b-a4b-it:free)
and [Gemma 4 31B (free)](https://openrouter.ai/google/gemma-4-31b-it:free) as
free with function-calling support. Both currently identify Google AI Studio
as the serving provider; this is model diversity, not vendor independence.
OpenRouter's [pricing](https://openrouter.ai/pricing) and [limits](https://openrouter.ai/docs/api/reference/limits)
describe a no-payment Free plan, 20 requests per minute and 50 per day
without purchasing credits. Provider capacity/eligibility can change;
these public observations are not account or inference acceptance.

For the separate owner-authorized acceptance phase only, propose the following
scope: **Free API only**, those two exact catalog references, the normal
OpenRouter API key mechanism, a disposable project containing synthetic data,
and zero monetary spend. No credit purchase, payment method, auto top-up,
BYOK, paid model authorization, automatic model selection or fallback. Prefer
an eligible account on the provider's Free plan with zero purchased credit
and no billing method; do not create additional accounts to circumvent limits.
If a safe account cannot be confirmed, stop without activating a credential.

After explicit approval and only on the owner-controlled host:

1. Inspect account plan, available credits, payment/auto top-up configuration
   and Activity before use. Recheck both named model pages and function calling.
2. Use the existing `OPENROUTER_API_KEY` environment credential in an isolated
   process or the existing interactive `goshcoder auth set openrouter` command
   against the disposable agent directory. Do not place a key in command-line
   arguments, chat, screenshots, Git, or persistent global environment settings.
   Keep other provider and gateway credentials absent. Revoke a dedicated test
   key after acceptance and discard only the isolated state when no longer needed.
3. The provider's authenticated read-only `GET /api/v1/key` is documented to
   expose key spend (`usage`, `usage_daily`), free-tier metadata,
   `free_model_daily_requests` (used/limit/remaining), and any BYOK spend.
   After authorization, the owner can inspect these fields locally before and
   after each acceptance stage alongside account Activity. Retain only the
   numeric usage/quota fields and pass/fail status, not full responses,
   account identifiers, credentials or prompts. The available quota is a
   request ceiling, not a guarantee of capacity.
4. Run the packaged executable's `workspace setup` and
   `workspace --free-api-setup` within that isolated environment. Require
   both exact named free models to appear; choose one explicitly. Do not
   admit a different route merely because the desired model is missing.
   For the approved phone stage only, the explicit launcher is
   `goshcoder workspace --free-api-model openrouter/google/gemma-4-26b-a4b-it:free --ssh-forward-minutes 10`
   (see section B; no public listener). Keep the host owner token private.
5. Stage the real journey below (Chat, memory, Council, then Build) and check
   actual request usage and cost between stages. Do not equate a conversational
   turn with one provider request: Council and tool loops can consume several.
   Stop if there is insufficient allowance for the next stage, a charge or
   unverifiable spend, a credential/model mismatch, or a 402/429 rejection.
   Do not top up or retry against another model/account to overcome a limit.

No credential, account, or inference was accessed to prepare this preflight.
It does not lift the subscription admission hold, satisfy provider acceptance,
or alter application billing policy.

After separate approval, execute the shortest real acceptance path with an
isolated project and minimal explicitly requested real turns:

- Record the exact application commit, selected provider/model and auth
  mechanism, billing mode, and account usage/balance evidence before the run.
  Do not log secrets or private project content.
- Verify a real graphical Chat turn, streaming, cancellation/error behavior,
  and project/history navigation. Verify scoped memory retrieval, correction,
  full process restart and isolation across two disposable projects.
- If two eligible approved model identities are available, consult both in
  Council, verify separate provenance, refine and consolidate a plan; require
  explicit owner approval before governed Build on disposable files. If only
  one route is available, Council's real-model gate remains open; don't
  substitute a mock or paid route.
- Record after-run usage/balance and absence of unauthorized metered charges;
  fail closed on ambiguity or charge. Provider policy, transport and actual
  billing evidence are distinct from the earlier offline tests.

Release acceptance is complete only when the owner-observed Windows/iPhone
checks and authorized real-provider journeys are documented with evidence.
Do not merge, tag, publish a release or enable paid fallback automatically.
