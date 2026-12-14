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

#[cfg(test)]
mod tests {
    use super::*;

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
