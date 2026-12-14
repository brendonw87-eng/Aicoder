//! Frontend-independent workspace mode policy. This is a policy contract, not
//! a sandbox: callers must enforce the returned restrictions at dispatch.
use crate::agents::{self, Permissions};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WorkspaceMode {
    #[default]
    Chat,
    Plan,
    Council,
    Build,
    Audit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModePolicy {
    pub native_read_tools: bool,
    pub native_write_tools: bool,
    pub external_permissions: Permissions,
    pub autonomous_execution: bool,
}

impl WorkspaceMode {
    pub const fn policy(self) -> ModePolicy {
        match self {
            Self::Chat | Self::Council => ModePolicy {
                native_read_tools: false,
                native_write_tools: false,
                external_permissions: Permissions::ReadOnly,
                autonomous_execution: false,
            },
            Self::Plan | Self::Audit => ModePolicy {
                native_read_tools: true,
                native_write_tools: false,
                external_permissions: Permissions::ReadOnly,
                autonomous_execution: false,
            },
            Self::Build => ModePolicy {
                native_read_tools: true,
                native_write_tools: true,
                external_permissions: Permissions::Ask,
                autonomous_execution: false,
            },
        }
    }

    /// Reject external agents lacking an upstream-classified enforced
    /// read-only mechanism. Eligibility is not authorization to spend.
    pub fn allows_external_provider(self, provider: &str) -> bool {
        self == Self::Build || agents::audit_read_only_enforcement(provider).is_enforced()
    }
}

/// Construct the deliberately restricted initial Chat session. Other modes
/// remain unavailable until their dispatch and approval gates are implemented.
/// This config alone does not guarantee provider containment or billing safety:
/// the frontend must verify both before preparing or dispatching a session.
pub fn chat_session_config(
    workdir: std::path::PathBuf,
    model_ref: String,
) -> Result<crate::runtime::SessionConfig, &'static str> {
    if model_ref.trim().is_empty() {
        return Err("Chat requires an explicitly selected model");
    }
    Ok(crate::runtime::SessionConfig {
        model_ref,
        model_from_flag: true,
        workdir,
        enable_tools: false,
        tools_from_flag: true,
        enable_ralph: false,
        enable_planner: false,
        load_planner: false,
        agent_permissions: Permissions::ReadOnly,
        permissions_from_flag: true,
        advisor: crate::advisor_runtime::AdvisorUse::Off,
        auto_mode: Some(crate::auto_config::OperatingMode::Manual),
        ..crate::runtime::SessionConfig::default()
    })
}

/// Identifies a submitted turn independently of provider retries. A stale
/// completion or cancellation must never affect a newer turn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TurnId(u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TurnPhase {
    Idle,
    Running(TurnId),
    Cancelling(TurnId),
}

/// Frontend-owned state machine. Callers must serialize access to this state
/// and the actual agent dispatch; cancellation is a request, not completion.
#[derive(Debug)]
pub struct TurnGate {
    next: u64,
    phase: TurnPhase,
}

impl Default for TurnGate {
    fn default() -> Self {
        Self {
            next: 0,
            phase: TurnPhase::Idle,
        }
    }
}

impl TurnGate {
    pub fn phase(&self) -> TurnPhase {
        self.phase
    }

    pub fn begin(&mut self) -> Result<TurnId, &'static str> {
        if self.phase != TurnPhase::Idle {
            return Err("A turn is already active");
        }
        self.next = self.next.checked_add(1).ok_or("Turn ID exhausted")?;
        let id = TurnId(self.next);
        self.phase = TurnPhase::Running(id);
        Ok(id)
    }

    pub fn request_cancel(&mut self, id: TurnId) -> bool {
        if self.phase != TurnPhase::Running(id) {
            return false;
        }
        self.phase = TurnPhase::Cancelling(id);
        true
    }

    /// Release only after the whole turn, including retry/backoff, settles.
    pub fn finish(&mut self, id: TurnId) -> bool {
        if self.phase != TurnPhase::Running(id) && self.phase != TurnPhase::Cancelling(id) {
            return false;
        }
        self.phase = TurnPhase::Idle;
        true
    }
}

/// A minimal display projection; never expose tool arguments, reasoning or
/// credentials as part of the normal streaming text channel.
pub fn visible_text_delta(event: &crate::stream::AssistantMessageEvent) -> Option<&str> {
    (event.event_type == crate::stream::EVENT_TEXT_DELTA).then_some(event.delta.as_str())
}

/// Wrap an existing provider responder with a fixed model and credential
/// source. Initially only explicitly approved OAuth subscription models are
/// accepted; agent sign-ins and metered sources remain disabled.
pub fn restricted_chat_responder(
    catalog: crate::catalog::Catalog,
    reference: &str,
    inner: crate::agent::AssistantResponder,
) -> Result<crate::agent::AssistantResponder, String> {
    use crate::advisor::BillingKind;
    use crate::catalog::AuthMechanism;
    let (provider, id) = reference
        .split_once('/')
        .ok_or("Select an explicit provider/model")?;
    if provider.is_empty() || id.is_empty() {
        return Err("Select an explicit provider/model".into());
    }
    let resolved = catalog
        .resolve_model_requiring(reference, AuthMechanism::OauthLogin)
        .map_err(|_| "Required subscription login unavailable".to_owned())?;
    if crate::agents::is_agent_api(&resolved.model.api)
        || crate::advisor::billing(provider, AuthMechanism::OauthLogin, &[]).kind
            != BillingKind::Subscription
    {
        return Err("Provider billing or containment is not approved for Chat".into());
    }
    let expected = resolved.model;
    Ok(std::sync::Arc::new(move |model, context, mut options| {
        if model.provider != expected.provider || model.id != expected.id
            || model.api != expected.api || model.base_url != expected.base_url
            || !context.tools.is_empty()
        {
            return Err("Chat request violates the selected model or tool policy".into());
        }
        options.required_auth = Some(AuthMechanism::OauthLogin);
        inner(model, context, options)
    }))
}

/// Run a single prompt through the existing agent, projecting only visible
/// text deltas. The frontend must own the agent exclusively, enforce the
/// restricted responder above, and release its turn gate after this returns.
/// No implicit retry is initiated here.
pub fn run_chat_turn(
    agent: &crate::agent::Agent,
    prompt: &str,
    on_text: impl Fn(&str) + Send + Sync + 'static,
) -> Result<(), String> {
    if prompt.trim().is_empty() || prompt.len() > 64 * 1024 {
        return Err("Message must contain between 1 and 65536 bytes".into());
    }
    if !agent.state().tools.is_empty() {
        return Err("Chat cannot run with tools enabled".into());
    }
    let _subscription = agent.subscribe(move |event| {
        if let Some(text) = event.assistant_event.as_ref().and_then(visible_text_delta) {
            on_text(text);
        }
    });
    agent.prompt(prompt).map_err(|error| error.to_string())?;
    let state = agent.state();
    match state.messages.last() {
        Some(crate::llm::Message::Assistant(message))
            if !crate::stream::is_failure_stop_reason(&message.stop_reason) =>
        {
            Ok(())
        }
        _ => Err("Chat did not finish successfully".into()),
    }
}

/// Own the prepared session for the lifetime of a local frontend. Never
/// expose the underlying mutable agent to browser requests.
pub struct ChatSession {
    prepared: crate::runtime::PreparedSession,
}

impl ChatSession {
    /// Only construct after the operator explicitly selects a subscription
    /// model and authorizes its use. The responder pins authentication.
    pub fn open(
        catalog: &crate::catalog::Catalog,
        workdir: std::path::PathBuf,
        reference: &str,
    ) -> Result<Self, String> {
        let inner = crate::providers::assistant_responder_from_catalog(
            std::sync::Arc::new(catalog.clone()),
            crate::providers::ProviderConfig::default(),
        ).map_err(|_| "Provider initialization failed".to_owned())?;
        let responder = restricted_chat_responder(catalog.clone(), reference, inner)?;
        let config = chat_session_config(workdir, reference.to_owned())?;
        let prepared = crate::runtime::prepare_session(catalog, config, Some(responder), vec![])
            .map_err(|_| "Chat session initialization failed".to_owned())?;
        if !prepared.runtime.agent().state().tools.is_empty()
            || prepared.ralph.is_some() || prepared.planner.is_some()
        {
            return Err("Unexpected tools or extensions in Chat session".into());
        }
        Ok(Self { prepared })
    }

    /// Exclusive borrow prevents overlapping submissions through this API.
    pub fn send(
        &mut self,
        prompt: &str,
        on_text: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<(), String> {
        run_chat_turn(self.prepared.runtime.agent(), prompt, on_text)
    }
}

/// Reject non-loopback hosts and cross-origin browser requests. This is one
/// layer of the future HTTP boundary; it does not replace a session token.
pub fn local_request_allowed(
    port: u16,
    host: &str,
    origin: &str,
    expected_token: &str,
    supplied_token: &str,
) -> bool {
    let expected_host = format!("127.0.0.1:{port}");
    let expected_origin = format!("http://{expected_host}");
    port != 0
        && host == expected_host
        && origin == expected_origin
        && expected_token.len() >= 32
        && expected_token == supplied_token
}


/// Experimental single-client HTTP listener. The caller supplies a secret
/// obtained from an OS CSPRNG; this layer never creates a weak fallback.
/// No wildcard binding, CORS, filesystem serving, or unauthenticated prompts.
pub fn serve_local_chat(
    mut session: ChatSession,
    token: String,
) -> std::io::Result<()> {
    use std::io::{BufReader, Read, Write};
    use std::net::{Ipv4Addr, TcpListener};
    use std::time::Duration;
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "Expected 256-bit hexadecimal token"));
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    println!("Aicoder local endpoint: http://127.0.0.1:{port}");
    for incoming in listener.incoming() {
        let Ok(mut socket) = incoming else { continue };
        if socket.set_read_timeout(Some(Duration::from_secs(5))).is_err()
            || socket.set_write_timeout(Some(Duration::from_secs(5))).is_err() {
            continue;
        }
        let request = (|| -> std::io::Result<Option<String>> {
            let mut reader = BufReader::new(&mut socket);
            let mut header = Vec::new();
            // Bound the entire header, not just each line.
            loop {
                let mut byte = [0u8; 1];
                reader.read_exact(&mut byte)?;
                header.push(byte[0]);
                if header.ends_with(b"\r\n\r\n") { break; }
                if header.len() >= 8192 { return Ok(None); }
            }
            let Ok(header) = std::str::from_utf8(&header) else { return Ok(None) };
            let Some(length) = chat_request_length(header, port, &token) else { return Ok(None) };
            let mut body = vec![0; length];
            reader.read_exact(&mut body)?;
            Ok(String::from_utf8(body).ok())
        })();
        let (status, payload) = match request {
            Ok(Some(prompt)) => {
                let text = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
                let sink = text.clone();
                let result = session.send(&prompt, move |delta| {
                    if let Ok(mut output) = sink.lock() {
                        if output.len().saturating_add(delta.len()) <= 1024 * 1024 {
                            output.push_str(delta);
                        }
                    }
                });
                match result {
                    Ok(()) => ("200 OK", serde_json::json!({"text": text.lock().map(|v| v.clone()).unwrap_or_default()})),
                    Err(_) => ("502 Bad Gateway", serde_json::json!({"error":"Chat request failed"})),
                }
            }
            _ => ("400 Bad Request", serde_json::json!({"error":"Invalid or unauthorized request"})),
        };
        let body = payload.to_string();
        let _ = write!(socket, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{body}", body.len());
    }
    Ok(())
}

/// Strict, small HTTP/1.1 POST subset. Reject ambiguous lengths, duplicate
/// headers, transfer encodings, and unexpected routes before reading a body.
pub fn chat_request_length(header: &str, port: u16, token: &str) -> Option<usize> {
    let mut lines = header.strip_suffix("\r\n\r\n")?.split("\r\n");
    if lines.next()? != "POST /chat HTTP/1.1" { return None; }
    let mut fields = std::collections::BTreeMap::new();
    for line in lines {
        let (name, value) = line.split_once(':')?;
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || value.bytes().any(|b| b < 32 && b != b'\t' || b == 127) {
            return None;
        }
        if fields.insert(name.to_ascii_lowercase(), value.trim()).is_some() { return None; }
    }
    if fields.contains_key("transfer-encoding") || fields.contains_key("expect") {
        return None;
    }
    if !local_request_allowed(port, fields.get("host")?, fields.get("origin")?,
        token, fields.get("x-aicoder-token")?) {
        return None;
    }
    if *fields.get("content-type")? != "text/plain;charset=UTF-8" { return None; }
    let raw = *fields.get("content-length")?;
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let size: usize = raw.parse().ok()?;
    (size > 0 && size <= 65536).then_some(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_chat_parser_rejects_ambiguous_and_cross_origin_requests() {
        let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let header = format!("POST /chat HTTP/1.1\r\nHost: 127.0.0.1:8765\r\nOrigin: http://127.0.0.1:8765\r\nX-Aicoder-Token: {token}\r\nContent-Type: text/plain;charset=UTF-8\r\nContent-Length: 5\r\n\r\n");
        assert_eq!(chat_request_length(&header, 8765, token), Some(5));
        for invalid in [
            header.replace("Content-Length: 5", "Content-Length: 5\r\nContent-Length: 6"),
            header.replace("Content-Length: 5", "Content-Length: 65537"),
            header.replace("Content-Length: 5", "Content-Length: 5\r\nTransfer-Encoding: chunked"),
            header.replace("Origin: http://127.0.0.1:8765", "Origin: https://example.com"),
            header.replace(token, "wrong"),
            header.replace("POST /chat", "GET /chat"),
        ] {
            assert_eq!(chat_request_length(&invalid, 8765, token), None);
        }
    }

    #[test]
    fn local_boundary_rejects_cross_origin_and_missing_credentials() {
        let token = "0123456789abcdef0123456789abcdef";
        let valid = |host, origin, supplied| {
            local_request_allowed(8765, host, origin, token, supplied)
        };
        assert!(valid("127.0.0.1:8765", "http://127.0.0.1:8765", token));
        assert!(!valid("evil.example", "http://127.0.0.1:8765", token));
        assert!(!valid("127.0.0.1:8765", "https://evil.example", token));
        assert!(!valid("127.0.0.1:8765", "", token));
        assert!(!valid("127.0.0.1:8765", "http://127.0.0.1:8765", ""));
        assert!(!local_request_allowed(8765, "127.0.0.1:8765",
            "http://127.0.0.1:8765", "", ""));
    }

    #[test]
    fn cancellation_keeps_turn_slot_until_matching_completion() {
        let mut gate = TurnGate::default();
        let first = gate.begin().expect("first turn");
        assert!(gate.begin().is_err());
        assert!(gate.request_cancel(first));
        assert_eq!(gate.phase(), TurnPhase::Cancelling(first));
        assert!(!gate.request_cancel(first));
        assert!(gate.begin().is_err());
        assert!(gate.finish(first));
        let second = gate.begin().expect("next turn");
        assert_ne!(first, second);
        assert!(!gate.finish(first));
        assert!(!gate.request_cancel(first));
        assert_eq!(gate.phase(), TurnPhase::Running(second));
        assert!(gate.finish(second));
        assert_eq!(gate.phase(), TurnPhase::Idle);
    }

    #[test]
    fn only_text_deltas_are_projected_to_chat() {
        for kind in [
            crate::stream::EVENT_THINKING_DELTA,
            crate::stream::EVENT_TOOLCALL_DELTA,
            crate::stream::EVENT_ERROR,
            crate::stream::EVENT_TEXT_END,
        ] {
            let mut event = crate::stream::AssistantMessageEvent::new(kind);
            event.delta = "not chat text".into();
            assert_eq!(visible_text_delta(&event), None);
        }
        let mut event =
            crate::stream::AssistantMessageEvent::new(crate::stream::EVENT_TEXT_DELTA);
        event.delta = "hello".into();
        assert_eq!(visible_text_delta(&event), Some("hello"));
    }

    #[test]
    fn chat_config_rejects_implicit_model_and_disables_automation() {
        assert!(chat_session_config(".".into(), " ".into()).is_err());
        let config = chat_session_config(".".into(), "codex-cli/default".into())
            .expect("explicit model");
        assert!(config.model_from_flag);
        assert!(config.permissions_from_flag);
        assert!(config.tools_from_flag);
        assert_eq!(config.agent_permissions, Permissions::ReadOnly);
        assert!(!config.enable_tools);
        assert!(!config.enable_planner);
        assert!(!config.load_planner);
        assert!(!config.enable_ralph);
        assert_eq!(
            config.auto_mode,
            Some(crate::auto_config::OperatingMode::Manual)
        );
    }

    #[test]
    fn default_mode_is_chat() {
        assert_eq!(WorkspaceMode::default(), WorkspaceMode::Chat);
    }

    #[test]
    fn only_build_can_enable_native_writes() {
        for mode in [
            WorkspaceMode::Chat,
            WorkspaceMode::Plan,
            WorkspaceMode::Council,
            WorkspaceMode::Build,
            WorkspaceMode::Audit,
        ] {
            let policy = mode.policy();
            assert_eq!(policy.native_write_tools, mode == WorkspaceMode::Build);
            assert!(!policy.autonomous_execution);
            assert_eq!(
                policy.external_permissions,
                if mode == WorkspaceMode::Build {
                    Permissions::Ask
                } else {
                    Permissions::ReadOnly
                }
            );
        }
    }

    #[test]
    fn restricted_modes_fail_closed_for_unenforced_external_agents() {
        for mode in [
            WorkspaceMode::Chat,
            WorkspaceMode::Plan,
            WorkspaceMode::Council,
            WorkspaceMode::Audit,
        ] {
            assert!(mode.allows_external_provider("codex-cli"));
            assert!(mode.allows_external_provider("claude-code"));
            assert!(!mode.allows_external_provider("grok-build"));
            assert!(!mode.allows_external_provider("antigravity"));
            assert!(!mode.allows_external_provider("unknown"));
        }
    }
}
