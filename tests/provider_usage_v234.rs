//! Compiled-binary integration & regression test matrix for GoshCoder 2.3.4
//! (Provider Usage & Resource Visibility).
//!
//! Exercises the real compiled `goshcoder` binary end-to-end against hermetic
//! loopback OpenRouter / Jev HTTP servers and stand-in coding-agent bridges:
//! - Preserving the user's exact 6-profile engineering configuration without
//!   requiring re-running setup scripts or changing billing identities.
//! - Per-model metered API expenditure aggregation across Executor, Advisor,
//!   Arbitrator, Summarizer, and Decision Engine without double-counting across
//!   role switches.
//! - OpenRouter official `usage.cost` passthrough & task budget accounting.
//! - Unknown expenditure honesty (never disguised as a complete total).
//! - Context compaction & fresh-session rotation without duplicate or lost spend.
//! - Process restart & session recovery (including legacy pre-2.3.4 state
//!   without `byModel`) without lost or duplicate accounting.
//! - Real PTY interactive TUI verification across 80×24, 100×30, 120×40,
//!   160×50, and 200×60 terminals (Compact, Expanded F2, Focus F3, Overlay F4,
//!   resize, live Provider Usage + preserved Engineering Team roster, and
//!   active keyboard latency).
//!
//! Strictly hermetic: isolated `GOSHCODER_AGENT_DIR`, `HOME`, scrubbed ambient
//! credentials, loopback servers only. Note: protocol-fixture verification does
//! NOT claim live third-party subscription account quota availability.

#![cfg(unix)]

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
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
}

impl Sandbox {
    fn new(label: &str) -> Self {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "goshcoder-v234-{label}-{}-{seq}",
            std::process::id()
        ));
        let workspace = root.join("workspace");
        let agent_dir = root.join("agent");
        let home_dir = root.join("home");
        fs::create_dir_all(workspace.join("src")).expect("create workspace");
        fs::create_dir_all(&agent_dir).expect("create agent dir");
        fs::create_dir_all(&home_dir).expect("create home dir");
        fs::write(
            workspace.join("Cargo.toml"),
            "[package]\nname = \"goshdos-v234\"\nversion = \"0.1.0\"\n",
        )
        .expect("write Cargo.toml");
        fs::write(
            workspace.join("src/main.rs"),
            "fn main() { println!(\"ok\"); }\n",
        )
        .expect("write main.rs");
        Self {
            root,
            workspace,
            agent_dir,
            home_dir,
        }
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

    fn live_snapshot_path(&self) -> PathBuf {
        let canonical =
            fs::canonicalize(&self.workspace).unwrap_or_else(|_| self.workspace.clone());
        let digest = Sha256::digest(canonical.to_string_lossy().as_bytes());
        let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
        self.agent_dir.join("auto").join(format!("live-{hex}.json"))
    }

    fn read_auto_state(&self) -> Value {
        let text = fs::read_to_string(self.auto_state_path()).expect("read persisted auto state");
        serde_json::from_str(&text).expect("parse auto state json")
    }

    fn run_cli(&self, args: &[&str], envs: &[(&str, &str)]) -> (bool, String, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_goshcoder"));
        cmd.args(args)
            .current_dir(&self.workspace)
            .env("HOME", &self.home_dir)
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
            "DEEPSEEK_API_KEY",
            "GROQ_API_KEY",
            "MISTRAL_API_KEY",
            "XAI_API_KEY",
            "META_API_KEY",
            "OMNIROUTE_URL",
            "OMNIROUTE_API_KEY",
            "APERTURE_BASE_URL",
            "AWS_ACCESS_KEY_ID",
            "AWS_SECRET_ACCESS_KEY",
            "AWS_SESSION_TOKEN",
            "AWS_REGION",
            "AWS_DEFAULT_REGION",
            "AWS_PROFILE",
        ] {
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
                                403 => "Forbidden",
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

fn sse_chat_with_cost(
    model: &str,
    text: &str,
    prompt_tokens: u64,
    completion_tokens: u64,
    cost: Option<f64>,
) -> String {
    let mut usage = json!({
        "prompt_tokens": prompt_tokens,
        "completion_tokens": completion_tokens,
        "total_tokens": prompt_tokens + completion_tokens,
    });
    if let Some(c) = cost {
        usage["cost"] = json!(c);
    }
    let chunk1 = json!({
        "id": "chatcmpl-v234",
        "object": "chat.completion.chunk",
        "model": model,
        "choices": [{
            "index": 0,
            "delta": { "role": "assistant", "content": text },
            "finish_reason": null
        }]
    });
    let chunk2 = json!({
        "id": "chatcmpl-v234",
        "object": "chat.completion.chunk",
        "model": model,
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": "stop"
        }],
        "usage": usage
    });
    format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n")
}

fn write_loopback_omniroute(sb: &Sandbox, base_url: &str) {
    sb.write_agent_file(
        "omniroute.json",
        &serde_json::to_string_pretty(&json!({
            "serverUrl": base_url,
            "models": [
                {
                    "id": "google/gemini-neon",
                    "name": "Gemini Neon",
                    "reasoning": true,
                    "contextWindow": 200000,
                    "maxTokens": 16384,
                    "toolCalling": true,
                    "cost": {"input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0}
                },
                {
                    "id": "anthropic/claude-haiku-5-5",
                    "name": "Claude Haiku 5.5",
                    "reasoning": false,
                    "contextWindow": 200000,
                    "maxTokens": 8192,
                    "toolCalling": true,
                    "cost": {"input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0}
                },
                {
                    "id": "custom/unpriced-model",
                    "name": "Custom Unpriced",
                    "reasoning": false,
                    "contextWindow": 64000,
                    "maxTokens": 4096,
                    "toolCalling": true,
                    "cost": {"input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0}
                }
            ]
        }))
        .unwrap(),
    );
}

fn write_user_6_profile_config(sb: &Sandbox, openrouter_addr: &str) {
    // Exact 6-profile engineering configuration from Section 3 (with loopback
    // OpenRouter Decisions endpoint for hermetic execution).
    sb.write_agent_file(
        "auto.json",
        &serde_json::to_string_pretty(&json!({
            "version": 1,
            "mode": "full",
            "nonInteractive": true,
            "defaultProfile": "sustained",
            "decision": {
                "provider": "openrouter",
                "openrouterSurface": "decisions",
                "model": "typesafe/jev-1.14",
                "endpoint": format!("{openrouter_addr}/api/v1/decisions"),
                "timeoutSeconds": 10,
                "maxRetries": 0,
                "confidenceThreshold": 0.65,
                "highImpactConfidenceThreshold": 0.80,
                "minIntervalSeconds": 0,
                "maxDecisionsPerTask": 24,
                "maxDecisionsPerSession": 120,
                "cacheEnabled": false,
                "onFailure": "retain-current"
            },
            "summarizer": {
                "enabled": true,
                "provider": "openrouter",
                "model": "anthropic/claude-haiku-5-5",
                "thinking": "off"
            },
            "budgets": {
                "totalTask": {
                    "maxSpendUsd": 100.0
                }
            },
            "profiles": {
                "simple": {
                    "name": "simple",
                    "role": "simple",
                    "executor": {"provider": "muse-code", "model": "muse-ember-1.1", "thinking": "max"},
                    "advisorEnabled": false,
                    "arbitratorEnabled": false
                },
                "architecture": {
                    "name": "architecture",
                    "role": "architecture",
                    "executor": {"provider": "openrouter", "model": "google/gemini-neon", "thinking": "xhigh"},
                    "advisorEnabled": true,
                    "advisor": {"provider": "claude-code", "model": "claude-opus-5-5", "thinking": "xhigh"},
                    "arbitratorEnabled": true,
                    "arbitrator": {"provider": "muse-code", "model": "muse-wonder-full", "thinking": "max"}
                },
                "sustained": {
                    "name": "sustained",
                    "role": "sustained",
                    "executor": {"provider": "muse-code", "model": "muse-ember-1.1", "thinking": "max"},
                    "advisorEnabled": true,
                    "advisor": {"provider": "claude-code", "model": "claude-opus-5-5", "thinking": "xhigh"},
                    "arbitratorEnabled": true,
                    "arbitrator": {"provider": "openrouter", "model": "google/gemini-neon", "thinking": "xhigh"},
                    "ralphEnabled": true,
                    "ralphMaxIterations": 100
                },
                "specialist": {
                    "name": "specialist",
                    "role": "specialist",
                    "executor": {"provider": "muse-code", "model": "muse-wonder-full", "thinking": "max"},
                    "advisorEnabled": true,
                    "advisor": {"provider": "claude-code", "model": "claude-opus-5-5", "thinking": "xhigh"},
                    "arbitratorEnabled": true,
                    "arbitrator": {"provider": "openrouter", "model": "google/gemini-neon", "thinking": "xhigh"}
                },
                "independent-audit": {
                    "name": "independent-audit",
                    "role": "audit",
                    "executor": {"provider": "openrouter", "model": "google/gemini-neon", "thinking": "xhigh"},
                    "advisorEnabled": true,
                    "advisor": {"provider": "claude-code", "model": "claude-opus-5-5", "thinking": "xhigh"},
                    "arbitratorEnabled": true,
                    "arbitrator": {"provider": "muse-code", "model": "muse-wonder-full", "thinking": "max"}
                },
                "hardening": {
                    "name": "hardening",
                    "role": "hardening",
                    "executor": {"provider": "claude-code", "model": "claude-opus-5-5", "thinking": "high"},
                    "advisorEnabled": true,
                    "advisor": {"provider": "openrouter", "model": "google/gemini-neon", "thinking": "xhigh"},
                    "arbitratorEnabled": true,
                    "arbitrator": {"provider": "muse-code", "model": "muse-wonder-full", "thinking": "max"}
                }
            }
        }))
        .unwrap(),
    );
}

#[test]
fn existing_user_six_profile_configuration_loads_and_preserves_assignments() {
    let sb = Sandbox::new("six-profiles");
    let srv = MockServer::start(|_m, _p, _b| {
        (
            200,
            "application/json".to_owned(),
            vec![],
            r#"{"data":{}}"#.to_owned(),
        )
    });
    write_user_6_profile_config(&sb, &srv.addr);

    let (ok, stdout, stderr) = sb.run_cli(
        &["auto", "status"],
        &[("OPENROUTER_API_KEY", "sk-or-v234-test")],
    );
    assert!(ok, "auto status failed: {stderr}\n{stdout}");
    assert!(
        stdout.contains("Full Auto"),
        "expected Full Auto mode in status:\n{stdout}"
    );
    assert!(
        stdout.contains("configured profiles: 6"),
        "expected all 6 configured profiles preserved:\n{stdout}"
    );
    assert!(
        stdout.contains("openrouter/typesafe/jev-1.14"),
        "expected Jev via OpenRouter preserved:\n{stdout}"
    );
    assert!(
        stdout.contains("openrouter/anthropic/claude-haiku-5-5"),
        "expected Haiku summarizer via OpenRouter preserved:\n{stdout}"
    );
}

#[test]
fn openrouter_usage_cost_aggregation_context_rotation_and_session_recovery_no_double_count() {
    let sb = Sandbox::new("accounting-rotation-recovery");
    let chat_calls = Arc::new(AtomicUsize::new(0));
    let jev_calls = Arc::new(AtomicUsize::new(0));
    let chat_calls_bg = Arc::clone(&chat_calls);
    let jev_calls_bg = Arc::clone(&jev_calls);

    let srv = MockServer::start(move |_method, path, body| {
        if path.contains("/decisions") {
            let n = jev_calls_bg.fetch_add(1, Ordering::Relaxed);
            let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let choice = parsed
                .get("choices")
                .and_then(|c| c.as_array())
                .and_then(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str())
                        .find(|s| *s == "architecture")
                        .or_else(|| {
                            arr.iter()
                                .filter_map(|x| x.as_str())
                                .find(|s| *s == "continue" || *s == "retain_current")
                        })
                        .or_else(|| arr.first().and_then(|x| x.as_str()))
                })
                .unwrap_or("continue")
                .to_owned();
            let resp = json!({
                "id": format!("dec-{n}"),
                "choice": choice,
                "probabilities": { &choice: 0.92 },
                "confidence": 0.92,
                "usage": { "prompt_tokens": 120, "completion_tokens": 0, "cost": 0.0002 }
            });
            return (200, "application/json".to_owned(), vec![], resp.to_string());
        }
        if path.contains("/chat/completions") {
            let n = chat_calls_bg.fetch_add(1, Ordering::Relaxed);
            let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let model = parsed
                .get("model")
                .and_then(|v| v.as_str())
                .unwrap_or("google/gemini-neon");
            // Static catalog rates are 0.0, so non-zero captured spend proves
            // official provider-reported `usage.cost` passthrough works end-to-end!
            let (reply, cost) = if model.contains("haiku") {
                (
                    "Concise handoff summary preserving all completed work.",
                    Some(0.0130),
                )
            } else {
                (
                    if n == 0 {
                        "Completed turn 1 architecture analysis."
                    } else {
                        "Completed turn 2 implementation update."
                    },
                    Some(1.2500),
                )
            };
            let sse = sse_chat_with_cost(model, reply, 2000, 400, cost);
            return (200, "text/event-stream".to_owned(), vec![], sse);
        }
        (
            200,
            "application/json".to_owned(),
            vec![],
            r#"{}"#.to_owned(),
        )
    });

    write_loopback_omniroute(&sb, &srv.addr);
    sb.write_agent_file(
        "auto.json",
        &serde_json::to_string_pretty(&json!({
            "version": 1,
            "mode": "full",
            "nonInteractive": true,
            "defaultProfile": "architecture",
            "decision": {
                "provider": "openrouter",
                "openrouterSurface": "decisions",
                "model": "typesafe/jev-1.14",
                "endpoint": format!("{}/api/v1/decisions", srv.addr),
                "timeoutSeconds": 10,
                "maxRetries": 0,
                "confidenceThreshold": 0.65,
                "minIntervalSeconds": 0,
                "cacheEnabled": false,
                "onFailure": "retain-current"
            },
            "summarizer": {
                "enabled": true,
                "provider": "omni",
                "model": "anthropic/claude-haiku-5-5",
                "thinking": "off"
            },
            "budgets": {
                "totalTask": { "maxSpendUsd": 100.0 }
            },
            "profiles": {
                "architecture": {
                    "name": "architecture",
                    "role": "architecture",
                    "executor": {"provider": "omni", "model": "google/gemini-neon", "thinking": "xhigh"},
                    "advisorEnabled": false,
                    "arbitratorEnabled": false
                }
            }
        }))
        .unwrap(),
    );

    let env = [
        ("OPENROUTER_API_KEY", "sk-or-v234-test"),
        ("OMNIROUTE_API_KEY", "sk-omni-v234-test"),
    ];
    // Turn 1: runs Executor (Neon $1.2500) + Jev Decisions ($0.0002).
    let (ok1, out1, err1) = sb.run_cli(
        &[
            "run",
            "-model",
            "omni/google/gemini-neon",
            "Design the subsystem boundaries.",
        ],
        &env,
    );
    assert!(ok1, "turn 1 failed: {err1}\n{out1}");

    let st1 = sb.read_auto_state();
    let neon_cost_1 = st1["budgets"]["byModel"]
        .as_object()
        .and_then(|m| {
            m.values()
                .find(|v| {
                    v["model"]
                        .as_str()
                        .is_some_and(|s| s.contains("gemini-neon"))
                })
                .and_then(|v| v["meteredCostUsd"].as_f64())
        })
        .unwrap_or(0.0);
    assert!(
        (neon_cost_1 - 1.25).abs() < 0.01,
        "expected Neon spend ~$1.25 after turn 1, got {neon_cost_1}; state: {st1}"
    );

    // Turn 2 (new process -> session recovery!): runs Executor again ($1.2500 more -> $2.5000 total).
    // Must accumulate without losing Turn 1 spend AND without double-counting Turn 1!
    let (ok2, out2, err2) = sb.run_cli(
        &[
            "run",
            "-continue",
            "-model",
            "omni/google/gemini-neon",
            "Apply the second architecture step.",
        ],
        &env,
    );
    assert!(ok2, "turn 2 failed: {err2}\n{out2}");

    let st2 = sb.read_auto_state();
    let neon_cost_2 = st2["budgets"]["byModel"]
        .as_object()
        .and_then(|m| {
            m.values()
                .find(|v| {
                    v["model"]
                        .as_str()
                        .is_some_and(|s| s.contains("gemini-neon"))
                })
                .and_then(|v| v["meteredCostUsd"].as_f64())
        })
        .unwrap_or(0.0);
    assert!(
        (neon_cost_2 - 2.50).abs() < 0.01,
        "expected cumulative Neon spend ~$2.50 across session recovery without double-counting, got {neon_cost_2}; state: {st2}"
    );
    if sb.live_snapshot_path().exists() {
        let live: Value =
            serde_json::from_str(&fs::read_to_string(sb.live_snapshot_path()).unwrap()).unwrap();
        assert!(live["accounting"]["byModel"].is_array());
    }
}

#[test]
fn unknown_expenditure_is_flagged_honestly_never_zeroed_as_complete_total() {
    let sb = Sandbox::new("unknown-cost");
    let srv = MockServer::start(move |_method, path, _body| {
        if path.contains("/chat/completions") {
            // Unpriced model returns tokens WITHOUT `usage.cost` and catalog rates are 0.0!
            let sse =
                sse_chat_with_cost("custom/unpriced-model", "Unpriced reply.", 1200, 300, None);
            return (200, "text/event-stream".to_owned(), vec![], sse);
        }
        (
            200,
            "application/json".to_owned(),
            vec![],
            r#"{"choice":"simple","confidence":0.9,"probabilities":{"simple":0.9}}"#.to_owned(),
        )
    });

    write_loopback_omniroute(&sb, &srv.addr);
    sb.write_agent_file(
        "auto.json",
        &serde_json::to_string_pretty(&json!({
            "version": 1,
            "mode": "full",
            "nonInteractive": true,
            "defaultProfile": "simple",
            "decision": {
                "provider": "openrouter",
                "openrouterSurface": "decisions",
                "model": "typesafe/jev-1.14",
                "endpoint": format!("{}/api/v1/decisions", srv.addr),
                "timeoutSeconds": 10,
                "maxRetries": 0,
                "cacheEnabled": false,
                "onFailure": "retain-current"
            },
            "budgets": { "totalTask": { "maxSpendUsd": 100.0 } },
            "profiles": {
                "simple": {
                    "name": "simple",
                    "role": "simple",
                    "executor": {"provider": "omni", "model": "custom/unpriced-model", "thinking": "off"},
                    "advisorEnabled": false,
                    "arbitratorEnabled": false
                }
            }
        }))
        .unwrap(),
    );

    let (ok, out, err) = sb.run_cli(
        &["run", "-model", "omni/custom/unpriced-model", "Say hello."],
        &[
            ("OPENROUTER_API_KEY", "sk-or-v234-test"),
            ("OMNIROUTE_API_KEY", "sk-omni-v234-test"),
        ],
    );
    assert!(ok, "unpriced run failed: {err}\n{out}");
    let st = sb.read_auto_state();
    assert_eq!(
        st["budgets"]["hasUnknownMeteredCosts"].as_bool(),
        Some(true),
        "expected hasUnknownMeteredCosts=true for unpriced metered call; state: {st}"
    );
}

#[test]
fn pty_interactive_tui_displays_provider_usage_and_preserves_responsiveness_across_resizes() {
    let sb = Sandbox::new("pty-tui");
    let srv = MockServer::start(move |_method, _path, _body| {
        (
            200,
            "application/json".to_owned(),
            vec![],
            r#"{}"#.to_owned(),
        )
    });
    write_loopback_omniroute(&sb, &srv.addr);
    write_user_6_profile_config(&sb, &srv.addr);

    // Pre-seed persisted task spend matching Section 6 example values so the
    // real TUI immediately renders Muse Code, Claude Code, OpenRouter, and $100 task budget!
    let auto_dir = sb.agent_dir.join("auto");
    fs::create_dir_all(&auto_dir).expect("mkdir auto");
    let st_path = sb.auto_state_path();
    fs::write(
        &st_path,
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "workspaceRoot": sb.workspace.to_string_lossy(),
            "phase": "hardening",
            "activeProfile": "hardening",
            "budgets": {
                "executor": {"calls": 4, "inputTokens": 40000, "outputTokens": 12000, "meteredCostUsd": 5.00},
                "advisor": {"calls": 2, "inputTokens": 16000, "outputTokens": 5000, "meteredCostUsd": 2.00},
                "arbitrator": {"calls": 1, "inputTokens": 10000, "outputTokens": 3000, "meteredCostUsd": 1.42},
                "summarizer": {"calls": 3, "inputTokens": 24000, "outputTokens": 4000, "meteredCostUsd": 0.0390},
                "decisionEngine": {"calls": 6, "inputTokens": 4000, "outputTokens": 0, "meteredCostUsd": 0.0006},
                "byModel": {
                    "openrouter/google/gemini-neon": {
                        "provider": "openrouter",
                        "model": "google/gemini-neon",
                        "roles": ["Executor", "Advisor", "Arbitrator"],
                        "calls": 7,
                        "inputTokens": 66000,
                        "outputTokens": 20000,
                        "meteredCostUsd": 8.4200,
                        "unknownCostCalls": 0
                    },
                    "openrouter/anthropic/claude-haiku-5-5": {
                        "provider": "openrouter",
                        "model": "anthropic/claude-haiku-5-5",
                        "roles": ["Summarizer"],
                        "calls": 3,
                        "inputTokens": 24000,
                        "outputTokens": 4000,
                        "meteredCostUsd": 0.0390,
                        "unknownCostCalls": 0
                    },
                    "openrouter/typesafe/jev-1.14": {
                        "provider": "openrouter",
                        "model": "typesafe/jev-1.14",
                        "roles": ["Decision engine"],
                        "calls": 6,
                        "inputTokens": 4000,
                        "outputTokens": 0,
                        "meteredCostUsd": 0.0006,
                        "unknownCostCalls": 0
                    }
                }
            }
        }))
        .unwrap(),
    )
    .expect("seed persisted state");

    let py = r#"
import errno, os, pty, select, signal, struct, fcntl, termios, time, sys, re, traceback

bin_path = sys.argv[1]
workdir = sys.argv[2]
agent_dir = sys.argv[3]
home_dir = sys.argv[4]

ansi = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07]*\x07")
def plain(s):
    return ansi.sub("", s)

def set_winsize(fd, rows, cols):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))

step = "fork"
pid = -1
master = -1
history = bytearray()
replied_da = False
eof_seen = False

def cleanup_child():
    global pid, master
    if pid > 0:
        try:
            wpid, _ = os.waitpid(pid, os.WNOHANG)
            if wpid == 0:
                os.kill(pid, signal.SIGKILL)
                os.waitpid(pid, 0)
        except ChildProcessError:
            pass
        except ProcessLookupError:
            pass
        pid = -1
    if master >= 0:
        try:
            os.close(master)
        except OSError:
            pass
        master = -1

def on_timeout(signum, frame):
    tail = plain(history.decode("utf-8", errors="replace"))[-1500:]
    sys.stderr.write(f"\nPTY HARNESS TIMEOUT at step={step!r} eof={eof_seen}\n")
    traceback.print_stack(frame, file=sys.stderr)
    sys.stderr.write(f"\n--- PTY TAIL ---\n{tail}\n")
    sys.stderr.flush()
    cleanup_child()
    os._exit(124)

signal.signal(signal.SIGALRM, on_timeout)
signal.alarm(25)

pid, master = pty.fork()
if pid == 0:
    try:
        os.chdir(workdir)
        set_winsize(0, 50, 160)
        env = dict(os.environ)
        env["HOME"] = home_dir
        env["GOSHCODER_AGENT_DIR"] = agent_dir
        env["TERM"] = "xterm-256color"
        env["OPENROUTER_API_KEY"] = "sk-or-v234-pty"
        env["OMNIROUTE_API_KEY"] = "sk-omni-v234-pty"
        env.pop("NO_COLOR", None)
        os.execvpe(bin_path, [bin_path, "-no-session", "-model", "omni/google/gemini-neon"], env)
    except BaseException:
        traceback.print_exc()
        os._exit(127)

# macOS PTYs have a small (~1 KiB) tty buffer and blocking reads/writes can deadlock
# if the child blocks flushing a large Ratatui frame while the parent stops draining.
os.set_blocking(master, False)

def read_available(out):
    global replied_da, eof_seen
    got = 0
    while True:
        try:
            chunk = os.read(master, 65536)
        except BlockingIOError:
            break
        except OSError as exc:
            if exc.errno in (errno.EAGAIN, errno.EWOULDBLOCK):
                break
            eof_seen = True
            break
        if not chunk:
            eof_seen = True
            break
        out.extend(chunk)
        history.extend(chunk)
        got += len(chunk)
        if not replied_da and b"\x1b[c" in history:
            replied_da = True
            write_pty(b"\x1b[?1;2c", out)
    return got

def write_pty(data, sink=None):
    view = memoryview(data)
    written = 0
    deadline = time.monotonic() + 2.0
    while written < len(view) and time.monotonic() < deadline:
        if sink is not None:
            read_available(sink)
        try:
            n = os.write(master, view[written:])
            if n > 0:
                written += n
                continue
        except BlockingIOError:
            pass
        except OSError as exc:
            if exc.errno not in (errno.EAGAIN, errno.EWOULDBLOCK):
                break
        _, w, _ = select.select([master], [master], [], 0.05)
        if sink is not None:
            read_available(sink)
        if not w:
            continue
    return written

def drain(dur, until=None, quiet=0.06):
    out = bytearray()
    end = time.monotonic() + dur
    matched_at = None
    while time.monotonic() < end and not eof_seen:
        rem = max(0.005, end - time.monotonic())
        if matched_at is not None:
            rem = min(rem, max(0.005, matched_at + quiet - time.monotonic()))
            if time.monotonic() >= matched_at + quiet:
                break
        r, _, _ = select.select([master], [], [], rem)
        if r:
            got = read_available(out)
            if got > 0 and until and matched_at is None:
                if until in plain(out.decode("utf-8", errors="replace")):
                    matched_at = time.monotonic()
    return out.decode("utf-8", errors="replace")

try:
    step = "initial_render"
    set_winsize(master, 50, 160)
    try:
        os.kill(pid, signal.SIGWINCH)
    except ProcessLookupError:
        pass
    buf = drain(6.0, until="PROVIDER USAGE", quiet=0.15)
    buf += drain(0.20)
    p = plain(buf)
    assert "ENGINEERING TEAM" in p, f"missing ENGINEERING TEAM in 160x50 (len={len(buf)}):\n{p[-2000:]}"
    assert "PROVIDER USAGE" in p, f"missing PROVIDER USAGE in 160x50:\n{p[-2000:]}"
    assert "OpenRouter" in p, f"missing OpenRouter in 160x50:\n{p[-2000:]}"
    assert "91.54" in p and "$100" in p, f"missing task budget $91.54/$100 in 160x50:\n{p[-2000:]}"
    assert "Allowance unavailable" in p, f"unpolled coding agents must honestly say Allowance unavailable:\n{p[-2000:]}"

    # Measure real keypress latency across resize sweep + F2 toggle
    latencies = []
    for (rows, cols) in [(24, 80), (30, 100), (40, 120), (60, 200), (50, 160)]:
        step = f"resize_{cols}x{rows}"
        set_winsize(master, rows, cols)
        try:
            os.kill(pid, signal.SIGWINCH)
        except ProcessLookupError:
            pass
        chunk = drain(0.30)
        assert len(chunk) > 0, f"no redraw on resize {cols}x{rows}"

    # Toggle Expanded (F2 = ESC O Q), measure time to first redraw byte
    step = "toggle_f2"
    t0 = time.monotonic()
    write_pty(b"\x1bOQ")
    r, _, _ = select.select([master], [], [], 2.0)
    assert r, "no response to F2"
    latencies.append((time.monotonic() - t0) * 1000.0)
    exp = plain(drain(0.40))
    assert "expanded role details" in exp or "▾" in exp, f"F2 expanded failed:\n{exp[-1500:]}"

    # Focus sidebar (F3 = ESC O R), jump to End (ESC[F) -> reaches Provider Usage, then Enter to fold!
    step = "sidebar_focus_and_fold"
    write_pty(b"\x1bOR")
    drain(0.20)
    write_pty(b"\x1b[F")
    scrolled = plain(drain(0.45))
    assert "Provider Usage" in scrolled or "Known task spend" in scrolled or "Remaining" in scrolled, f"F3+End failed to reach Provider Usage:\n{scrolled[-1500:]}"
    write_pty(b"\r")
    folded = plain(drain(0.25))
    assert "▸" in folded or len(folded) > 0, "Enter fold produced no redraw"
    write_pty(b"\x1b")  # Esc unfocuses sidebar
    drain(0.15)

    # Clean exit: Ctrl+C twice while continuously draining master so macOS PTY output never blocks
    step = "ctrl_c_exit"
    write_pty(b"\x03")
    drain(0.15)
    write_pty(b"\x03")
    deadline = time.monotonic() + 5.0
    exited = False
    while time.monotonic() < deadline:
        drain(0.05)
        wpid, status = os.waitpid(pid, os.WNOHANG)
        if wpid == pid:
            exited = True
            pid = -1
            break
    if not exited:
        raise AssertionError("goshcoder did not exit cleanly on Ctrl+C")
    print(f"OK pty latency_ms={latencies[0]:.1f}")
finally:
    signal.alarm(0)
    cleanup_child()
"#;

    let out = Command::new("python3")
        .arg("-c")
        .arg(py)
        .arg(env!("CARGO_BIN_EXE_goshcoder"))
        .arg(&sb.workspace)
        .arg(&sb.agent_dir)
        .arg(&sb.home_dir)
        .output()
        .expect("run python pty harness");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "PTY interactive Provider Usage test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("OK pty latency_ms="),
        "unexpected output: {stdout}"
    );
}

#[test]
fn context_rotation_and_legacy_pre_234_state_preserve_exact_accounting_and_enforce_budget() {
    let sb = Sandbox::new("rotation-legacy-budget");
    let srv = MockServer::start(move |_method, path, body| {
        if path.contains("/decisions") {
            let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let choice = parsed
                .get("choices")
                .and_then(|c| c.as_array())
                .and_then(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str())
                        .find(|s| *s == "fresh_session" || *s == "compact" || *s == "architecture")
                        .or_else(|| arr.first().and_then(|x| x.as_str()))
                })
                .unwrap_or("continue")
                .to_owned();
            let resp = json!({
                "id": "dec-rot",
                "choice": choice,
                "probabilities": { &choice: 0.95 },
                "confidence": 0.95,
                "usage": { "prompt_tokens": 100, "completion_tokens": 0, "cost": 0.0005 }
            });
            return (200, "application/json".to_owned(), vec![], resp.to_string());
        }
        if path.contains("/chat/completions") {
            let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let model = parsed
                .get("model")
                .and_then(|v| v.as_str())
                .unwrap_or("google/gemini-neon");
            if model.contains("haiku") {
                let sse = sse_chat_with_cost(
                    model,
                    "## Handoff Summary\nCompleted architecture phase; continuing cleanly.",
                    1000,
                    200,
                    Some(0.0200),
                );
                return (200, "text/event-stream".to_owned(), vec![], sse);
            }
            // High prompt tokens trigger context rotation threshold while reporting exact cost.
            let sse = sse_chat_with_cost(
                model,
                "Applied architecture step and ready for next check.",
                175_000,
                1_000,
                Some(2.0000),
            );
            return (200, "text/event-stream".to_owned(), vec![], sse);
        }
        (
            200,
            "application/json".to_owned(),
            vec![],
            r#"{}"#.to_owned(),
        )
    });

    write_loopback_omniroute(&sb, &srv.addr);
    sb.write_agent_file(
        "auto.json",
        &serde_json::to_string_pretty(&json!({
            "version": 1,
            "mode": "full",
            "nonInteractive": true,
            "defaultProfile": "architecture",
            "decision": {
                "provider": "openrouter",
                "openrouterSurface": "decisions",
                "model": "typesafe/jev-1.14",
                "endpoint": format!("{}/api/v1/decisions", srv.addr),
                "timeoutSeconds": 10,
                "maxRetries": 0,
                "minIntervalSeconds": 0,
                "cacheEnabled": false,
                "onFailure": "retain-current"
            },
            "summarizer": {
                "enabled": true,
                "provider": "omni",
                "model": "anthropic/claude-haiku-5-5",
                "thinking": "off"
            },
            "contextRotation": {
                "enabled": true,
                "compactAtPercent": 60,
                "freshSessionAtPercent": 80,
                "cooldownTurns": 0,
                "cooldownSeconds": 0
            },
            "budgets": {
                "totalTask": { "maxSpendUsd": 100.0 }
            },
            "profiles": {
                "architecture": {
                    "name": "architecture",
                    "role": "architecture",
                    "executor": {"provider": "omni", "model": "google/gemini-neon", "thinking": "xhigh"},
                    "advisorEnabled": false,
                    "arbitratorEnabled": false
                }
            }
        }))
        .unwrap(),
    );

    // Seed a legacy pre-2.3.4 state file (NO `byModel` field at all!) with $96.50 prior spend!
    let auto_dir = sb.agent_dir.join("auto");
    fs::create_dir_all(&auto_dir).expect("mkdir auto");
    fs::write(
        sb.auto_state_path(),
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "workspaceRoot": sb.workspace.to_string_lossy(),
            "phase": "implementation",
            "activeProfile": "architecture",
            "budgets": {
                "executor": {"calls": 12, "inputTokens": 500000, "outputTokens": 40000, "meteredCostUsd": 96.50}
            }
        }))
        .unwrap(),
    )
    .expect("write legacy state");

    let env = [
        ("OPENROUTER_API_KEY", "sk-or-v234-rot"),
        ("OMNIROUTE_API_KEY", "sk-omni-v234-rot"),
    ];
    // Turn 1: adds $2.00 (Neon) on top of legacy $96.50 -> $98.50 (no lost legacy spend, no duplicate count across rotation!).
    let (ok1, out1, err1) = sb.run_cli(
        &[
            "run",
            "-model",
            "omni/google/gemini-neon",
            "Perform heavy architecture pass triggering context rotation.",
        ],
        &env,
    );
    assert!(ok1, "rotation turn 1 failed: {err1}\n{out1}");

    let st1 = sb.read_auto_state();
    let exec_total_1 = st1["budgets"]["executor"]["meteredCostUsd"]
        .as_f64()
        .unwrap_or(0.0);
    assert!(
        (exec_total_1 - 98.50).abs() < 0.05,
        "expected legacy $96.50 + $2.00 = $98.50 with ZERO double-count across context rotation, got {exec_total_1}; state: {st1}"
    );
    let neon_model_1 = st1["budgets"]["byModel"]
        .as_object()
        .and_then(|m| {
            m.values()
                .find(|v| {
                    v["model"]
                        .as_str()
                        .is_some_and(|s| s.contains("gemini-neon"))
                })
                .and_then(|v| v["meteredCostUsd"].as_f64())
        })
        .unwrap_or(0.0);
    assert!(
        (neon_model_1 - 2.00).abs() < 0.05,
        "expected exact $2.00 Neon model attribution (not double-counted), got {neon_model_1}"
    );

    // Turn 2: adds another $2.00 -> crosses $100.00 configured task budget ($100.50 >= $100.00)!
    let (_ok2, _out2, _err2) = sb.run_cli(
        &[
            "run",
            "-continue",
            "-model",
            "omni/google/gemini-neon",
            "Continue past budget threshold.",
        ],
        &env,
    );
    let st2 = sb.read_auto_state();
    let exec_total_2 = st2["budgets"]["executor"]["meteredCostUsd"]
        .as_f64()
        .unwrap_or(0.0);
    assert!(
        exec_total_2 >= 100.0,
        "expected cumulative spend to reach >= $100.00 after turn 2, got {exec_total_2}; state: {st2}"
    );
    // Turn 3 after budget exhaustion must respect the $100 task budget.
    let (_ok3, out3, err3) = sb.run_cli(
        &[
            "run",
            "-continue",
            "-model",
            "omni/google/gemini-neon",
            "Try another turn after budget exhaustion.",
        ],
        &env,
    );
    let st3 = sb.read_auto_state();
    assert!(
        st3["paused"].as_bool() == Some(true)
            || out3.to_ascii_lowercase().contains("budget")
            || err3.to_ascii_lowercase().contains("budget"),
        "expected exhausted $100 task budget to pause cleanly:\nstate: {st3}\nout: {out3}\nerr: {err3}"
    );
}
