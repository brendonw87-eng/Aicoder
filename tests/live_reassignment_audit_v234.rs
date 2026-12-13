//! Compiled-binary integration tests for GoshCoder 2.3.4 live integration fixes:
//!
//! 1. Exact reproduction of the live GoshDOS Neon -> Codex CLI (`gpt-6.3-astra`)
//!    provider reassignment, profile drift detection, pre-switch validation without
//!    silent fallback, audit-independence preservation (archiving incomplete Neon
//!    evidence and restarting Stage 1 cleanly without double-counting unique audits),
//!    model identity resolution (`codex-cli/default` -> `Astra 6.3`), Full Auto
//!    restoration on `-continue`, and structured audit registration.
//! 2. Sustained development between independent audit cycles (anti-audit-loop):
//!    hardening completion resets timers/Ralph checkpoints/baseline commit, never
//!    re-triggers another audit immediately, resumes Ralph preserving exact iteration
//!    counts, ignores docs-only commits, and sustains development across restarts.
//! 3. Configurable provider HTTP 429 rate-limit recovery with `Retry-After` support,
//!    bounded backoff, same-provider automatic continuation, and zero silent fallback
//!    to another provider or metered API.
//!
//! Strictly hermetic: isolated `HOME`, `CODEX_HOME`, `GOSHCODER_AGENT_DIR`,
//! loopback HTTP servers, and a local stand-in `codex` app-server script.
//! Note: simulated protocol fixtures do NOT claim live third-party provider verification.

#![cfg(unix)]

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

static SEQ: AtomicU32 = AtomicU32::new(1);

struct Sandbox {
    root: PathBuf,
    workspace: PathBuf,
    agent_dir: PathBuf,
    home_dir: PathBuf,
    codex_home: PathBuf,
}

impl Sandbox {
    fn new(label: &str) -> Self {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "goshcoder-live234-{label}-{}-{seq}",
            std::process::id()
        ));
        let workspace = root.join("workspace");
        let agent_dir = root.join("agent");
        let home_dir = root.join("home");
        let codex_home = root.join("codex-home");
        fs::create_dir_all(workspace.join("src")).expect("create workspace");
        fs::create_dir_all(&agent_dir).expect("create agent dir");
        fs::create_dir_all(&home_dir).expect("create home dir");
        fs::create_dir_all(&codex_home).expect("create codex home");
        fs::write(
            workspace.join("Cargo.toml"),
            "[package]\nname = \"goshdos-sim\"\nversion = \"0.1.0\"\n",
        )
        .expect("write Cargo.toml");
        fs::write(
            workspace.join("src/usb.rs"),
            "pub fn init_4kn() -> bool { true }\n",
        )
        .expect("write usb.rs");
        fs::write(workspace.join("README.md"), "# GoshDOS\n").expect("write README");

        // Initialize a real local git repository so baseline commit & docs-only diff
        // checks exercise the exact production git codepaths.
        let run_git = |args: &[&str]| {
            let status = Command::new("git")
                .args(args)
                .current_dir(&workspace)
                .env("GIT_AUTHOR_NAME", "Vaughan")
                .env("GIT_AUTHOR_EMAIL", "vaughan@example.invalid")
                .env("GIT_COMMITTER_NAME", "Vaughan")
                .env("GIT_COMMITTER_EMAIL", "vaughan@example.invalid")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .expect("run git");
            assert!(status.success(), "git {args:?} failed");
        };
        run_git(&["init", "-q"]);
        run_git(&["add", "."]);
        run_git(&["commit", "-q", "-m", "initial goshdos snapshot"]);

        Self {
            root,
            workspace,
            agent_dir,
            home_dir,
            codex_home,
        }
    }

    fn git_head(&self) -> String {
        let out = Command::new("git")
            .args(["rev-parse", "--short=12", "HEAD"])
            .current_dir(&self.workspace)
            .output()
            .expect("git rev-parse");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn git_commit_file(&self, rel: &str, contents: &str, msg: &str) -> String {
        let path = self.workspace.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(&path, contents).expect("write file");
        for args in [vec!["add", rel], vec!["commit", "-q", "-m", msg]] {
            let status = Command::new("git")
                .args(&args)
                .current_dir(&self.workspace)
                .env("GIT_AUTHOR_NAME", "Vaughan")
                .env("GIT_AUTHOR_EMAIL", "vaughan@example.invalid")
                .env("GIT_COMMITTER_NAME", "Vaughan")
                .env("GIT_COMMITTER_EMAIL", "vaughan@example.invalid")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .expect("run git");
            assert!(status.success(), "git {args:?} failed");
        }
        self.git_head()
    }

    fn write_agent_file(&self, rel: &str, content: &str) {
        let path = self.agent_dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir agent parent");
        }
        fs::write(path, content).expect("write agent file");
    }

    fn auto_state_path(&self) -> PathBuf {
        let canonical =
            fs::canonicalize(&self.workspace).unwrap_or_else(|_| self.workspace.clone());
        let digest = Sha256::digest(canonical.to_string_lossy().as_bytes());
        let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
        self.agent_dir
            .join("auto")
            .join(format!("state-{hex}.json"))
    }

    fn read_auto_state(&self) -> Value {
        let text = fs::read_to_string(self.auto_state_path()).expect("read persisted auto state");
        serde_json::from_str(&text).expect("parse auto state json")
    }

    fn write_codex_config(&self, toml: &str) {
        fs::write(self.codex_home.join("config.toml"), toml).expect("write codex config");
    }

    fn write_fake_codex(&self, script: &str) -> PathBuf {
        let path = self.root.join("fake-codex");
        fs::write(&path, script).expect("write fake codex");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod fake codex");
        path
    }

    fn run_cli(
        &self,
        args: &[&str],
        envs: &[(&str, &str)],
        remove_envs: &[&str],
    ) -> (bool, String, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_goshcoder"));
        cmd.args(args)
            .current_dir(&self.workspace)
            .env("HOME", &self.home_dir)
            .env("CODEX_HOME", &self.codex_home)
            .env("GOSHCODER_AGENT_DIR", &self.agent_dir)
            .env("TMPDIR", &self.root)
            .env("BROWSER", "true")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        for var in [
            "TYPESAFE_API_KEY",
            "OPENROUTER_API_KEY",
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "GEMINI_API_KEY",
            "GOOGLE_API_KEY",
            "GOSHCODER_CODEX_BIN",
            "GOSHCODER_CLAUDE_BIN",
            "GOSHCODER_MUSE_BIN",
            "AWS_ACCESS_KEY_ID",
            "AWS_SECRET_ACCESS_KEY",
            "AWS_SESSION_TOKEN",
            "AWS_REGION",
            "AWS_DEFAULT_REGION",
            "AWS_PROFILE",
        ] {
            cmd.env_remove(var);
        }
        for var in remove_envs {
            cmd.env_remove(var);
        }
        for (k, v) in envs {
            cmd.env(k, v);
        }

        let output = cmd.output().expect("spawn goshcoder");
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

type Resp = (u16, String, Vec<(String, String)>, String);

struct MockServer {
    addr: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockServer {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(&str, &str, &str) -> Resp + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("set nonblocking");
        let addr = format!("http://{}", listener.local_addr().expect("local addr"));
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let handler = Arc::new(handler);
        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let handler = Arc::clone(&handler);
                        thread::spawn(move || {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                            let mut req_line = String::new();
                            if reader.read_line(&mut req_line).is_err() {
                                return;
                            }
                            let mut parts = req_line.split_whitespace();
                            let method = parts.next().unwrap_or("GET").to_owned();
                            let path = parts.next().unwrap_or("/").to_owned();
                            let mut content_len = 0usize;
                            loop {
                                let mut hdr = String::new();
                                if reader.read_line(&mut hdr).is_err() || hdr.trim().is_empty() {
                                    break;
                                }
                                if let Some((k, v)) = hdr.split_once(':')
                                    && k.trim().eq_ignore_ascii_case("content-length")
                                {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                            let mut body_bytes = vec![0u8; content_len];
                            if content_len > 0 {
                                let _ = reader.read_exact(&mut body_bytes);
                            }
                            let body = String::from_utf8_lossy(&body_bytes).into_owned();
                            let (status, ctype, extra_headers, resp_body) =
                                handler(&method, &path, &body);
                            let reason = match status {
                                200 => "OK",
                                429 => "Too Many Requests",
                                500 => "Internal Server Error",
                                _ => "Status",
                            };
                            let mut head = format!(
                                "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n",
                                resp_body.len()
                            );
                            for (hk, hv) in extra_headers {
                                head.push_str(&format!("{hk}: {hv}\r\n"));
                            }
                            head.push_str("\r\n");
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(resp_body.as_bytes());
                            let _ = stream.flush();
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn sse_chat_response(model: &str, text: &str, cost_usd: f64) -> String {
    let chunk1 = json!({
        "id": "chatcmpl-live234",
        "object": "chat.completion.chunk",
        "model": model,
        "choices": [{
            "index": 0,
            "delta": {"role": "assistant", "content": text},
            "finish_reason": null
        }]
    });
    let chunk2 = json!({
        "id": "chatcmpl-live234",
        "object": "chat.completion.chunk",
        "model": model,
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": "stop"
        }],
        "usage": {
            "prompt_tokens": 800,
            "completion_tokens": 120,
            "total_tokens": 920,
            "cost": cost_usd
        }
    });
    format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n")
}

fn jev_json_response(body: &str) -> String {
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let mut answers = serde_json::Map::new();
    if let Some(qs) = parsed.get("questions").and_then(Value::as_object) {
        for (qid, q) in qs {
            let qtype = q.get("type").and_then(Value::as_str).unwrap_or("choice");
            if qid == "situation" {
                let crit = q.get("criteria").and_then(Value::as_object);
                let pick = crit
                    .and_then(|c| {
                        [
                            "productive_progress",
                            "hardening_verified",
                            "continue_productive",
                            "continue",
                        ]
                        .into_iter()
                        .find(|k| c.contains_key(*k))
                        .map(str::to_owned)
                        .or_else(|| c.keys().next().cloned())
                    })
                    .unwrap_or_else(|| "continue".to_owned());
                answers.insert(
                    qid.clone(),
                    json!({
                        "type": "choice",
                        "choice": pick,
                        "probabilities": { pick.clone(): 0.94 },
                        "confidence": 0.94
                    }),
                );
            } else if qid == "is_continuation" {
                answers.insert(
                    qid.clone(),
                    json!({ "type": "noul", "noul": 0.95, "confidence": 0.94 }),
                );
            } else if qid == "context_strategy" {
                answers.insert(
                    qid.clone(),
                    json!({
                        "type": "choice",
                        "choice": "continue",
                        "probabilities": { "continue": 0.95 },
                        "confidence": 0.95
                    }),
                );
            } else if qtype == "score" {
                answers.insert(
                    qid.clone(),
                    json!({ "type": "score", "score": 3.0, "probabilities": {"3": 0.94}, "confidence": 0.94 }),
                );
            } else if qtype == "choice" {
                let crit = q.get("criteria").and_then(Value::as_object);
                let pick = crit
                    .and_then(|c| {
                        ["sustained", "simple", "continue", "routine_implementation"]
                            .into_iter()
                            .find(|k| c.contains_key(*k))
                            .map(str::to_owned)
                            .or_else(|| c.keys().next().cloned())
                    })
                    .unwrap_or_else(|| "continue".to_owned());
                answers.insert(
                    qid.clone(),
                    json!({ "type": "choice", "choice": pick, "probabilities": { pick.clone(): 0.94 }, "confidence": 0.94 }),
                );
            } else {
                answers.insert(
                    qid.clone(),
                    json!({ "type": "noul", "noul": 0.10, "confidence": 0.90 }),
                );
            }
        }
    }
    json!({
        "model": "jev-1.14-20261014",
        "answers": answers,
        "usage": {
            "input_tokens": 200,
            "output_tokens": 0,
            "cost": 0.0002
        }
    })
    .to_string()
}

fn write_models_json(sb: &Sandbox, base_url: &str) {
    let omni = json!({
        "serverUrl": base_url,
        "models": [
            {
                "id": "google/gemini-neon",
                "name": "Gemini Neon",
                "reasoning": true,
                "contextWindow": 200000,
                "maxTokens": 8192,
                "toolCalling": true,
                "cost": {"input": 2.0, "output": 8.0, "cacheRead": 0.2, "cacheWrite": 0.0}
            },
            {
                "id": "anthropic/claude-haiku-5-5",
                "name": "Claude Haiku 5.5",
                "reasoning": false,
                "contextWindow": 200000,
                "maxTokens": 8192,
                "toolCalling": true,
                "cost": {"input": 0.8, "output": 4.0, "cacheRead": 0.08, "cacheWrite": 0.0}
            }
        ]
    });
    sb.write_agent_file(
        "omniroute.json",
        &serde_json::to_string_pretty(&omni).unwrap(),
    );
}

fn python_is_available() -> bool {
    Command::new("python3")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Writes a persisted GoshCoder session JSONL file for `workspace` whose recorded
/// model is `omni/google/gemini-neon` so `-continue` and `auto profile reapply`
/// observe the exact drifted live session state from GoshDOS 2.3.3.
fn write_drifted_neon_session(sb: &Sandbox) -> PathBuf {
    let canonical = fs::canonicalize(&sb.workspace).unwrap_or_else(|_| sb.workspace.clone());
    let slug = canonical
        .to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_owned();
    let dir = sb.agent_dir.join("sessions").join(format!("--{slug}--"));
    fs::create_dir_all(&dir).expect("mkdir sessions");
    let path = dir.join("2026-12-13T01-00-00-000Z_goshdos-neon-audit.jsonl");
    let header = json!({
        "type": "session",
        "version": 3,
        "id": "goshdos-neon-audit",
        "timestamp": "2026-12-13T01:00:00.000Z",
        "cwd": canonical.to_string_lossy(),
        "name": "GoshDOS Audit (Neon)"
    });
    let model_entry = json!({
        "type": "model_change",
        "id": "e1",
        "parentId": null,
        "timestamp": "2026-12-13T01:00:01.000Z",
        "provider": "omni",
        "modelId": "google/gemini-neon"
    });
    let thinking_entry = json!({
        "type": "thinking_level_change",
        "id": "e2",
        "parentId": "e1",
        "timestamp": "2026-12-13T01:00:02.000Z",
        "thinkingLevel": "xhigh"
    });
    let user_entry = json!({
        "type": "message",
        "id": "e3",
        "parentId": "e2",
        "timestamp": "2026-12-13T01:00:03.000Z",
        "message": {
            "role": "user",
            "content": [{"type": "text", "text": "Audit the GoshDOS USB 4Kn path independently."}],
            "timestamp": 1797123603000i64
        }
    });
    let asst_entry = json!({
        "type": "message",
        "id": "e4",
        "parentId": "e3",
        "timestamp": "2026-12-13T01:00:10.000Z",
        "message": {
            "role": "assistant",
            "content": [{"type": "text", "text": "Narrative audit report: found potential 4Kn descriptor issue (interrupted before structured registration)."}],
            "provider": "omni",
            "model": "google/gemini-neon",
            "api": "openai-completions",
            "stopReason": "stop",
            "timestamp": 1797123610000i64,
            "usage": {"input": 4000, "output": 300, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 4300, "cost": {"input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0, "total": 0.0}}
        }
    });
    let content = [header, model_entry, thinking_entry, user_entry, asst_entry]
        .into_iter()
        .map(|v| serde_json::to_string(&v).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&path, content).expect("write session jsonl");
    path
}

fn write_ralph_loop(sb: &Sandbox, name: &str, iteration: u64, status: &str) {
    let dir = sb.workspace.join(".ralph");
    fs::create_dir_all(&dir).expect("mkdir .ralph");
    let task_file = format!(".ralph/{name}.md");
    fs::write(
        dir.join(format!("{name}.md")),
        "# GoshDOS\n- [ ] Continue kernel USB 4Kn verification\n",
    )
    .expect("write ralph md");
    let state = json!({
        "name": name,
        "taskFile": task_file,
        "iteration": iteration,
        "maxIterations": 100,
        "itemsPerIteration": 1,
        "reflectEvery": 5,
        "reflectInstructions": "",
        "active": status == "active",
        "status": status,
        "startedAt": "2026-12-13T00:00:00Z",
        "lastReflectionAt": 10,
        "ownerSessionId": "goshdos-neon-audit"
    });
    fs::write(
        dir.join(format!("{name}.state.json")),
        serde_json::to_string_pretty(&state).unwrap(),
    )
    .expect("write ralph state");
}

fn read_ralph_state(sb: &Sandbox, name: &str) -> Value {
    let text = fs::read_to_string(
        sb.workspace
            .join(".ralph")
            .join(format!("{name}.state.json")),
    )
    .expect("read ralph state");
    serde_json::from_str(&text).expect("parse ralph state")
}

#[test]
fn live_goshdos_neon_to_astra_reassignment_validation_audit_independence_and_anti_loop() {
    if !python_is_available() {
        eprintln!("skipping codex stand-in integration test: python3 unavailable");
        return;
    }

    let sb = Sandbox::new("neon-to-astra");
    let head_commit = sb.git_head();
    let neon_calls = Arc::new(AtomicUsize::new(0));
    let neon_calls_srv = Arc::clone(&neon_calls);
    let server = MockServer::start(move |method, path, body| {
        if path.contains("/decisions") {
            return (
                200,
                "application/json".to_owned(),
                vec![],
                jev_json_response(body),
            );
        }
        if method == "GET" && path.contains("/key") {
            return (
                200,
                "application/json".to_owned(),
                vec![],
                json!({"data": {"label": "sim", "limit": 500.0, "limit_remaining": 412.0, "usage": 88.0}})
                    .to_string(),
            );
        }
        if method == "GET" {
            return (
                200,
                "application/json".to_owned(),
                vec![],
                json!({"status": "ok", "data": []}).to_string(),
            );
        }
        if body.contains("gemini-neon") {
            neon_calls_srv.fetch_add(1, Ordering::Relaxed);
        }
        (
            200,
            "text/event-stream".to_owned(),
            vec![],
            sse_chat_response("google/gemini-neon", "Simulated OpenRouter response.", 0.05),
        )
    });

    write_models_json(&sb, &server.addr);
    // User's Codex configuration resolves `codex-cli/default` -> `gpt-6.3-astra` XHigh on ChatGPT subscription.
    sb.write_codex_config(
        "model = \"gpt-6.3-astra\"\nmodel_reasoning_effort = \"xhigh\"\nforced_login_method = \"chatgpt\"\n",
    );

    // Fake `codex app-server` stand-in returning verified runtime `gpt-6.3-astra` + ChatGPT
    // subscription AND a valid structured clean audit JSON block on audit turns!
    let codex_log = sb.root.join("codex-calls.log");
    let fake_codex = sb.write_fake_codex(&format!(
        r#"#!/usr/bin/env python3
import json, sys, os

log_path = {log_path:?}
head_commit = {head_commit:?}

def log(obj):
    with open(log_path, "a", encoding="utf-8") as f:
        f.write(json.dumps(obj) + "\n")

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

turn_n = 0
for raw in sys.stdin:
    raw = raw.strip()
    if not raw:
        continue
    msg = json.loads(raw)
    method = msg.get("method")
    mid = msg.get("id")
    params = msg.get("params") or {{}}
    log({{"method": method, "params": params}})
    if method == "initialize":
        send({{"id": mid, "result": {{"userAgent": "codex-sim/1.0"}}}})
    elif method == "account/read":
        send({{"id": mid, "result": {{"account": {{"type": "chatgpt", "planType": "pro"}}, "requiresOpenaiAuth": True}}}})
    elif method == "account/rateLimits/read":
        send({{"id": mid, "result": {{"rateLimits": {{"planType": "pro", "primary": {{"usedPercent": 18.0, "windowDurationMins": 300}}, "secondary": {{"usedPercent": 26.0, "windowDurationMins": 10080}}}}}}}})
    elif method == "model/list":
        send({{"id": mid, "result": {{"data": [{{"id": "gpt-6.3-astra", "model": "gpt-6.3-astra", "displayName": "Astra 6.3", "isDefault": True}}]}}}})
    elif method in ("thread/start", "thread/resume"):
        send({{"id": mid, "result": {{"thread": {{"id": "thr_astra_1"}}, "model": "gpt-6.3-astra", "reasoningEffort": "xhigh"}}}})
    elif method == "turn/start":
        turn_n += 1
        prompt = ""
        for item in params.get("input", []):
            if item.get("type") == "text":
                prompt += item.get("text", "")
        send({{"id": mid, "result": {{"turn": {{"id": f"turn_{{turn_n}}", "model": "gpt-6.3-astra", "reasoningEffort": "xhigh"}}}}}})
        if "audit" in prompt.lower() or "submit_audit_result" in prompt.lower():
            reply = (
                "Independent audit verified on Astra 6.3.\n\n"
                "```goshcoder-audit-result-v1\n"
                + json.dumps({{
                    "auditId": "audit-1-2",
                    "stage": 1,
                    "status": "completed-clean",
                    "summary": "Independent code review of GoshDOS USB 4Kn path verified clean with zero blocking defects.",
                    "scopeReviewed": ["src/usb.rs"],
                    "gitCommit": head_commit,
                    "confirmedFindings": [],
                    "suspectedFindings": [],
                    "roadmapRecommendations": [],
                    "verificationStatus": "passed",
                    "verificationSummary": "cargo check and targeted unit tests passed",
                    "requiresHardening": False
                }})
                + "\n```"
            )
        else:
            reply = f"Implemented development turn {{turn_n}} on Astra 6.3 cleanly."
        send({{"method": "item/started", "params": {{"threadId": "thr_astra_1", "turnId": f"turn_{{turn_n}}", "item": {{"type": "agentMessage", "id": f"m{{turn_n}}", "text": ""}}}}}})
        send({{"method": "item/agentMessage/delta", "params": {{"threadId": "thr_astra_1", "turnId": f"turn_{{turn_n}}", "itemId": f"m{{turn_n}}", "delta": reply}}}})
        send({{"method": "item/completed", "params": {{"threadId": "thr_astra_1", "turnId": f"turn_{{turn_n}}", "item": {{"type": "agentMessage", "id": f"m{{turn_n}}", "text": reply}}}}}})
        send({{"method": "turn/completed", "params": {{"threadId": "thr_astra_1", "turn": {{"id": f"turn_{{turn_n}}", "status": "completed", "items": [], "error": None}}}}}})
    elif method in ("turn/interrupt", "thread/unsubscribe"):
        send({{"id": mid, "result": {{}}}})
"#,
        log_path = codex_log.to_string_lossy(),
        head_commit = head_commit
    ));

    // Updated global auto.json: engineering profiles switched from metered Gemini Neon
    // to `codex-cli/default` XHigh, with 15-Ralph / 180-min periodic audit defaults intact.
    let auto_cfg = json!({
        "version": 1,
        "mode": "full",
        "nonInteractive": true,
        "defaultProfile": "sustained",
        "decision": {
            "provider": "openrouter",
            "openrouterSurface": "decisions",
            "model": "typesafe/jev-1.14",
            "endpoint": format!("{}/api/v1/decisions", server.addr),
            "timeoutSeconds": 10,
            "maxRetries": 0,
            "minIntervalSeconds": 0,
            "cacheEnabled": false,
            "confidenceThreshold": 0.70,
            "highImpactConfidenceThreshold": 0.85,
            "onFailure": "retain-current"
        },
        "summarizer": {
            "enabled": false,
            "provider": "omni",
            "model": "anthropic/claude-haiku-5-5"
        },
        "audit": {
            "enabled": true,
            "twoStageIndependent": false,
            "auditProfile": "audit",
            "hardeningProfile": "hardening",
            "returnProfile": "sustained",
            "everyNRalphIterations": 15,
            "everyNMinutes": 180,
            "minVerifiedChangedFiles": 12,
            "minDevelopmentTurnsBetweenAudits": 3,
            "minDevelopmentMinutesBetweenAudits": 15,
            "maxAuditsPerTask": 6
        },
        "budgets": {
            "totalTask": {"maxSpendUsd": 100.0}
        },
        "profiles": {
            "sustained": {
                "name": "sustained",
                "role": "sustained",
                "executor": {"provider": "codex-cli", "model": "default", "thinking": "xhigh"},
                "advisorEnabled": false,
                "ralphEnabled": true
            },
            "audit": {
                "name": "audit",
                "role": "audit",
                "executor": {"provider": "codex-cli", "model": "default", "thinking": "xhigh"},
                "advisorEnabled": false
            },
            "hardening": {
                "name": "hardening",
                "role": "hardening",
                "executor": {"provider": "codex-cli", "model": "default", "thinking": "xhigh"},
                "advisorEnabled": false
            }
        }
    });
    sb.write_agent_file(
        "auto.json",
        &serde_json::to_string_pretty(&auto_cfg).unwrap(),
    );

    // Persist the exact drifted live GoshDOS 2.3.3 state:
    // - Session JSONL still bound to omni/google/gemini-neon
    // - Persisted Auto state in paused IndependentAuditStage1 with audits_in_task = 2,
    //   $8.42 accumulated metered spend, 1 prior resolved finding, and Ralph paused at iter 14!
    let _session_path = write_drifted_neon_session(&sb);
    write_ralph_loop(&sb, "goshdos", 14, "paused");
    let now_ms = 1_800_000_000_000i64;
    let drifted_state = json!({
        "version": 1,
        "taskId": 1,
        "lastEffectiveMode": "full",
        "phase": "paused",
        "prePausePhase": "independent-audit-stage-1",
        "paused": true,
        "pauseReason": "Interrupted during independent audit on Gemini Neon",
        "activeProfile": "audit",
        "taskStartedAtMs": now_ms - 3_600_000,
        "auditsInTask": 2,
        "auditAttemptsInTask": 2,
        "auditRestartsInTask": 0,
        "lastAuditTriggerReason": "completed 15 Ralph iterations since last audit",
        "activeAudit": {
            "auditId": "audit-1-2",
            "stage": 1,
            "revisionNumber": 0,
            "status": "in-progress",
            "gitCommit": head_commit,
            "confirmedFindings": [],
            "suspectedFindings": [],
            "roadmapRecommendations": []
        },
        "auditFindings": [{
            "id": 1,
            "findingId": "F-01",
            "auditId": "audit-1-1",
            "severity": "high",
            "summary": "Previously fixed 4Kn buffer alignment bug",
            "evidence": "src/usb.rs:1",
            "blocking": true,
            "resolved": true,
            "resolutionEvidence": "fixed and verified in audit 1"
        }],
        "nextFindingId": 2,
        "budgets": {
            "executor": {
                "calls": 12,
                "inputTokens": 40000,
                "outputTokens": 12000,
                "meteredCostUsd": 8.42
            },
            "byModel": {
                "omni/google/gemini-neon": {
                    "provider": "omni",
                    "model": "google/gemini-neon",
                    "calls": 12,
                    "inputTokens": 40000,
                    "outputTokens": 12000,
                    "meteredCostUsd": 8.42,
                    "unknownCostCalls": 0,
                    "roles": ["Executor"]
                }
            }
        }
    });
    fs::create_dir_all(sb.auto_state_path().parent().unwrap()).expect("mkdir auto");
    fs::write(
        sb.auto_state_path(),
        serde_json::to_string_pretty(&drifted_state).unwrap(),
    )
    .expect("write drifted state");

    // 1. `goshcoder auto status` detects configured vs runtime drift AND resolves
    //    `codex-cli/default` -> `Astra 6.3` from CODEX_HOME/config.toml!
    let (ok_status, out_status, err_status) = sb.run_cli(
        &["auto", "status"],
        &[
            ("OPENROUTER_API_KEY", "test-or-key"),
            ("OMNIROUTE_API_KEY", "test-omni-key"),
            ("GOSHCODER_CODEX_BIN", fake_codex.to_str().unwrap()),
        ],
        &[],
    );
    assert!(ok_status, "auto status failed: {err_status}\n{out_status}");
    assert!(
        out_status.contains("Astra 6.3") && out_status.contains("gpt-6.3-astra"),
        "auto status must resolve codex-cli/default to Astra 6.3:\n{out_status}"
    );
    assert!(
        out_status.contains("PROFILE DRIFT DETECTED") && out_status.contains("gemini-neon"),
        "auto status must surface Neon vs Codex drift:\n{out_status}"
    );
    assert!(
        out_status.contains("Next scheduled audit:")
            && out_status.contains("Previous audit reason:"),
        "auto status must display audit schedule and previous audit reason:\n{out_status}"
    );

    // 2. Pre-switch validation failure: when `codex` binary is unavailable, `auto profile reapply`
    //    MUST fail cleanly WITHOUT silently falling back to Neon or losing state!
    let (ok_bad, out_bad, err_bad) = sb.run_cli(
        &["auto", "profile", "reapply"],
        &[
            ("OPENROUTER_API_KEY", "test-or-key"),
            ("OMNIROUTE_API_KEY", "test-omni-key"),
            ("PATH", ""),
        ],
        &[],
    );
    assert!(
        !ok_bad,
        "reapply must fail when codex binary is missing; stdout={out_bad} stderr={err_bad}"
    );
    let combined_bad = format!("{out_bad}\n{err_bad}");
    assert!(
        combined_bad.to_ascii_lowercase().contains("codex")
            || combined_bad.to_ascii_lowercase().contains("not installed")
            || combined_bad.to_ascii_lowercase().contains("path"),
        "expected clear validation failure mentioning codex/binary, got:\n{combined_bad}"
    );
    let state_after_bad = sb.read_auto_state();
    assert_eq!(state_after_bad["auditsInTask"], 2);
    assert!(
        (state_after_bad["budgets"]["executor"]["meteredCostUsd"]
            .as_f64()
            .unwrap()
            - 8.42)
            .abs()
            < 1e-6
    );
    assert_eq!(neon_calls.load(Ordering::Relaxed), 0);

    // 3. Valid `goshcoder auto profile reapply --resume` validates Codex, archives incomplete Neon audit
    //    evidence, opens a fresh isolated Stage 1 session on `codex-cli/default`, unpauses into
    //    Stage 1, and preserves budgets ($8.42), prior findings, Ralph iteration 14, and unique audit count (2)!
    let (ok_reapply, out_reapply, err_reapply) = sb.run_cli(
        &["auto", "profile", "reapply", "--resume"],
        &[
            ("OPENROUTER_API_KEY", "test-or-key"),
            ("OMNIROUTE_API_KEY", "test-omni-key"),
            ("GOSHCODER_CODEX_BIN", fake_codex.to_str().unwrap()),
        ],
        &[],
    );
    assert!(
        ok_reapply,
        "auto profile reapply failed: stdout={out_reapply}\nstderr={err_reapply}"
    );
    let state_after_reapply = sb.read_auto_state();
    assert_eq!(state_after_reapply["phase"], "independent-audit-stage-1");
    assert_eq!(
        state_after_reapply["auditsInTask"], 2,
        "replacing interrupted auditor must NOT double-count unique audits"
    );
    assert_eq!(state_after_reapply["auditRestartsInTask"], 1);
    assert_eq!(state_after_reapply["auditAttemptsInTask"], 3);
    assert!(
        (state_after_reapply["budgets"]["executor"]["meteredCostUsd"]
            .as_f64()
            .unwrap()
            - 8.42)
            .abs()
            < 1e-6,
        "accumulated metered spend must be preserved across provider reassignment"
    );
    assert_eq!(
        state_after_reapply["auditFindings"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "prior findings must be preserved"
    );
    assert!(
        !state_after_reapply["archivedSessions"]
            .as_array()
            .unwrap_or(&vec![])
            .is_empty(),
        "incomplete Neon audit session must be archived non-destructively"
    );
    assert_eq!(
        read_ralph_state(&sb, "goshdos")["iteration"],
        14,
        "Ralph iteration 14 must be preserved"
    );

    // 4. Resume the session with `-continue` WITHOUT passing `-auto=full` explicitly:
    //    GoshCoder MUST restore Full Auto (not Manual!), execute the clean audit on Astra 6.3
    //    (ZERO OpenRouter Neon calls!), register the structured result, return to `sustained`,
    //    reset periodic audit timers/Ralph checkpoint, and resume Ralph!
    let (ok_cont, out_cont, err_cont) = sb.run_cli(
        &[
            "run",
            "-ralph",
            "-continue",
            "Complete the independent audit and submit structured findings.",
        ],
        &[
            ("OPENROUTER_API_KEY", "test-or-key"),
            ("OMNIROUTE_API_KEY", "test-omni-key"),
            ("GOSHCODER_CODEX_BIN", fake_codex.to_str().unwrap()),
        ],
        &[],
    );
    assert!(
        ok_cont,
        "resumed Astra audit run failed: stdout={out_cont}\nstderr={err_cont}"
    );
    assert_eq!(
        neon_calls.load(Ordering::Relaxed),
        0,
        "must NEVER silently fall back to OpenRouter Gemini Neon after switching to Codex Astra!"
    );
    assert!(
        codex_log.exists(),
        "fake codex app-server must have been invoked"
    );
    let state_after_audit = sb.read_auto_state();
    assert_eq!(
        state_after_audit["phase"], "implementation",
        "clean structured audit must return to sustained implementation:\nSTDOUT:\n{out_cont}\nSTDERR:\n{err_cont}\nSTATE:\n{state_after_audit}"
    );
    assert_eq!(state_after_audit["activeProfile"], "sustained");
    assert_eq!(state_after_audit["auditsInTask"], 2);
    assert_eq!(
        state_after_audit["lastAuditResult"]["status"], "completed-clean",
        "structured audit result must be registered cleanly"
    );
    assert_eq!(
        state_after_audit["lastAuditCompletedRalphIteration"], 14,
        "Ralph checkpoint must reset to 14 on audit completion"
    );
    assert!(
        err_cont.contains("Resumed existing Ralph loop \"goshdos\" at iteration 14/100"),
        "Ralph loop must automatically resume at iteration 14 after audit completion:\nSTDERR:\n{err_cont}"
    );
    let ralph_after = read_ralph_state(&sb, "goshdos");
    assert_eq!(
        ralph_after["iteration"], 15,
        "Resumed Ralph loop must actually execute and advance to iteration 15 on Astra:\nRALPH:\n{ralph_after}\nSTDERR:\n{err_cont}"
    );
    assert_ne!(
        ralph_after["ownerSessionId"], "goshdos-neon-audit",
        "Resumed Ralph loop must transfer session ownership to the fresh Astra session"
    );

    // 5. Sustained development after audit completion: docs-only commit + routine dev turn
    //    must NOT trigger another audit loop!
    let _doc_commit = sb.git_commit_file("README.md", "# GoshDOS\nUpdated docs.\n", "docs update");
    let (ok_dev1, out_dev1, err_dev1) = sb.run_cli(
        &[
            "run",
            "-ralph",
            "-continue",
            "Continue implementing USB 4Kn queue logic.",
        ],
        &[
            ("OPENROUTER_API_KEY", "test-or-key"),
            ("OMNIROUTE_API_KEY", "test-omni-key"),
            ("GOSHCODER_CODEX_BIN", fake_codex.to_str().unwrap()),
        ],
        &[],
    );
    assert!(ok_dev1, "dev turn 1 failed: {err_dev1}\n{out_dev1}");
    let state_after_dev1 = sb.read_auto_state();
    assert_eq!(
        state_after_dev1["phase"], "implementation",
        "docs-only commit and routine development turn must NOT re-trigger an audit loop"
    );
    assert_eq!(state_after_dev1["auditsInTask"], 2);
    assert_eq!(neon_calls.load(Ordering::Relaxed), 0);
}

#[test]
fn configurable_rate_limit_recovery_honors_retry_after_and_continues_on_same_provider() {
    let sb = Sandbox::new("rate-limit-recovery");
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_srv = Arc::clone(&attempts);
    let seen_models = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_models_srv = Arc::clone(&seen_models);

    let server = MockServer::start(move |method, path, body| {
        if path.contains("/decisions") {
            return (
                200,
                "application/json".to_owned(),
                vec![],
                jev_json_response(body),
            );
        }
        if method == "GET" && path.contains("/key") {
            return (
                200,
                "application/json".to_owned(),
                vec![],
                json!({"data": {"label": "rl-sim", "limit": 500.0, "limit_remaining": 499.0, "usage": 1.0}})
                    .to_string(),
            );
        }
        if method == "GET" {
            return (
                200,
                "application/json".to_owned(),
                vec![],
                json!({"status": "ok", "data": []}).to_string(),
            );
        }
        if let Ok(v) = serde_json::from_str::<Value>(body)
            && let Some(m) = v.get("model").and_then(Value::as_str)
        {
            seen_models_srv.lock().unwrap().push(m.to_owned());
        }
        let n = attempts_srv.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            return (
                429,
                "application/json".to_owned(),
                vec![("Retry-After".to_owned(), "1".to_owned())],
                json!({"error": {"message": "Rate limit exceeded, retry in 1s", "code": 429}})
                    .to_string(),
            );
        }
        (
            200,
            "text/event-stream".to_owned(),
            vec![],
            sse_chat_response(
                "google/gemini-neon",
                "Recovered cleanly on same provider after Retry-After wait.",
                0.04,
            ),
        )
    });

    sb.write_agent_file(
        "omniroute.json",
        &serde_json::to_string_pretty(&json!({
            "serverUrl": server.addr,
            "models": [{
                "id": "google/gemini-neon",
                "name": "Gemini Neon",
                "reasoning": true,
                "contextWindow": 200000,
                "maxTokens": 8192,
                "toolCalling": true,
                "cost": {"input": 2.0, "output": 8.0, "cacheRead": 0.2, "cacheWrite": 0.0}
            }]
        }))
        .unwrap(),
    );
    let auto_cfg = json!({
        "version": 1,
        "mode": "full",
        "nonInteractive": true,
        "defaultProfile": "simple",
        "decision": {
            "provider": "openrouter",
            "openrouterSurface": "decisions",
            "model": "typesafe/jev-1.14",
            "endpoint": format!("{}/api/v1/decisions", server.addr),
            "timeoutSeconds": 10,
            "maxRetries": 0,
            "minIntervalSeconds": 0,
            "cacheEnabled": false,
            "onFailure": "retain-current"
        },
        "rateLimitRecovery": {
            "enabled": true,
            "maxRetries": 3,
            "initialBackoffSeconds": 1,
            "maxBackoffSeconds": 5,
            "respectRetryAfter": true,
            "maxTotalWaitSeconds": 10,
            "autoContinueAfterWait": true,
            "neverFallbackToMetered": true
        },
        "profiles": {
            "simple": {
                "name": "simple",
                "role": "simple",
                "executor": {"provider": "omni", "model": "google/gemini-neon", "thinking": "high"},
                "advisorEnabled": false
            }
        }
    });
    sb.write_agent_file(
        "auto.json",
        &serde_json::to_string_pretty(&auto_cfg).unwrap(),
    );

    let (ok, out, err) = sb.run_cli(
        &[
            "run",
            "-auto=full",
            "-model",
            "omni/google/gemini-neon",
            "Check rate-limit recovery behavior.",
        ],
        &[
            ("OPENROUTER_API_KEY", "test-or-key"),
            ("OMNIROUTE_API_KEY", "test-omni-key"),
        ],
        &[],
    );
    assert!(
        ok,
        "rate-limit recovery run should succeed after bounded Retry-After backoff: stdout={out}\nstderr={err}"
    );
    assert!(
        out.contains("Recovered cleanly on same provider"),
        "expected continued response after 429 backoff:\n{out}"
    );
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        2,
        "expected exactly 1 failed 429 attempt + 1 recovered retry"
    );
    let models = seen_models.lock().unwrap();
    assert!(
        models.iter().all(|m| m == "google/gemini-neon"),
        "must retry on the exact same provider/model with zero silent fallback: {models:?}"
    );
    let _ = Path::new(".");
}
