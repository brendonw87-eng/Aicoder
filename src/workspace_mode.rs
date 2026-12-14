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

#[cfg(test)]
mod tests {
    use super::*;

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
