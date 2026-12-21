mod backend;
pub use backend::probe_backend_capabilities;
use serde::Deserialize;

use crate::security::policy::PermissionTier;

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct AppConfig {
    pub base_url: String,
    pub model_name: String,
    pub context_size: usize,
    pub require_confirmation: bool,
    pub dangerous_commands: Vec<String>,
    pub exec_mode: String,
    pub chat_system_prompt: String,
    pub agentic_system_prompt: String,
    pub tool_permission_tier: String,
    pub audit_enabled: bool,
    pub audit_db_path: String,
    #[serde(default = "default_sandbox_interpreters")]
    pub sandbox_interpreters: bool,
    #[serde(skip)]
    pub permission_tier: PermissionTier,
    #[serde(skip)]
    pub backend_capabilities: BackendCapabilities,
}

fn default_sandbox_interpreters() -> bool {
    true
}

/// Audit database next to the model catalog: `HELIX_DATA_DIR`, `XDG_DATA_HOME`,
/// or `~/.local/share/helix`. Keeping it out of the working directory stops a
/// plain `helix-agent` run from writing `audit.db` into whatever repo it is in.
fn default_audit_db_path() -> String {
    crate::model_hub::catalog::data_dir()
        .join("audit.db")
        .display()
        .to_string()
}

#[derive(Debug, Clone, serde::Serialize, Deserialize, Default)]
pub struct BackendCapabilities {
    pub function_calling: bool,
    pub streaming: bool,
    pub grammar_sampling: bool,
    pub context_window: u32,
    pub model_id: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:8080/v1".to_string(),
            model_name: "test-model".to_string(),
            context_size: 4096,
            require_confirmation: false,
            dangerous_commands: vec![],
            exec_mode: "agentic".to_string(),
            chat_system_prompt: String::new(),
            agentic_system_prompt: String::new(),
            tool_permission_tier: "workspace_write".to_string(),
            audit_enabled: true,
            audit_db_path: default_audit_db_path(),
            sandbox_interpreters: true,
            permission_tier: PermissionTier::WorkspaceWrite,
            backend_capabilities: BackendCapabilities::default(),
        }
    }
}

impl AppConfig {
    pub fn confirmation_policy(&self) -> crate::tools::ConfirmationPolicy {
        use crate::tools::ConfirmationPolicy;
        if self.require_confirmation {
            ConfirmationPolicy::Required
        } else {
            ConfirmationPolicy::Bypassed
        }
    }

    /// Load configuration from defaults, an optional JSON file, and env vars.
    ///
    /// File lookup order: `$HELIX_CONFIG`, `$XDG_CONFIG_HOME/helix/config.json`,
    /// then `~/.config/helix/config.json`.
    pub fn load() -> Result<Self, String> {
        let mut config = Self::default();

        if let Some(path) = config_file_path()
            && path.exists()
        {
            let raw = std::fs::read_to_string(&path)
                .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
            config = serde_json::from_str(&raw)
                .map_err(|err| format!("invalid config {}: {err}", path.display()))?;
        }

        config.apply_env_overrides();
        config.ensure_prompts();

        config.permission_tier =
            PermissionTier::from_config_value(&config.tool_permission_tier).unwrap_or_else(|| {
                eprintln!(
                    "[Config Warning] Invalid TOOL_PERMISSION_TIER='{}'. Falling back to 'workspace_write'.",
                    config.tool_permission_tier
                );
                PermissionTier::WorkspaceWrite
            });

        Ok(config)
    }

    fn apply_env_overrides(&mut self) {
        if let Ok(value) = std::env::var("HELIX_BASE_URL") {
            self.base_url = value;
        }
        if let Ok(value) = std::env::var("HELIX_MODEL_NAME") {
            self.model_name = value;
        }
        if let Ok(value) = std::env::var("HELIX_EXEC_MODE") {
            self.exec_mode = value;
        }
        if let Ok(value) = std::env::var("HELIX_CONTEXT_SIZE")
            && let Ok(parsed) = value.parse::<usize>()
        {
            self.context_size = parsed;
        }
        if let Ok(value) = std::env::var("TOOL_PERMISSION_TIER") {
            self.tool_permission_tier = value;
        }
        if let Ok(value) = std::env::var("HELIX_AUDIT_ENABLED")
            && let Ok(parsed) = value.parse::<bool>()
        {
            self.audit_enabled = parsed;
        }
    }

    fn ensure_prompts(&mut self) {
        if self.chat_system_prompt.is_empty() {
            self.chat_system_prompt = format!(
                "You are Helix, a helpful local AI assistant running {}. Be brief, direct, and friendly.",
                self.model_name
            );
        }
        if self.agentic_system_prompt.is_empty() {
            self.agentic_system_prompt = format!(
                "You are Helix, a local systems developer agent running {}. Be concise, precise, and practical. Execute minimal safe commands and report errors exactly.",
                self.model_name
            );
        }
    }
}

fn config_file_path() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("HELIX_CONFIG") {
        return Some(std::path::PathBuf::from(path));
    }
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
        return Some(
            std::path::PathBuf::from(dir)
                .join("helix")
                .join("config.json"),
        );
    }
    std::env::var("HOME").ok().map(|home| {
        std::path::PathBuf::from(home)
            .join(".config")
            .join("helix")
            .join("config.json")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_permission_tier_defaults_to_workspace_write_when_missing_equivalent() {
        let parsed = PermissionTier::from_config_value("workspace_write").unwrap_or_default();
        assert_eq!(parsed, PermissionTier::WorkspaceWrite);
    }

    #[test]
    fn valid_tool_permission_tier_values_map_correctly() {
        assert_eq!(
            PermissionTier::from_config_value("read_only"),
            Some(PermissionTier::ReadOnly)
        );
        assert_eq!(
            PermissionTier::from_config_value("workspace_write"),
            Some(PermissionTier::WorkspaceWrite)
        );
        assert_eq!(
            PermissionTier::from_config_value("full_exec"),
            Some(PermissionTier::FullExec)
        );
    }

    #[test]
    fn invalid_tool_permission_tier_falls_back_to_workspace_write() {
        let parsed = PermissionTier::from_config_value("invalid-tier")
            .unwrap_or(PermissionTier::WorkspaceWrite);
        assert_eq!(parsed, PermissionTier::WorkspaceWrite);
    }

    #[test]
    fn backend_capabilities_default_values() {
        let caps = BackendCapabilities::default();
        assert!(!caps.function_calling);
        assert!(!caps.streaming);
        assert_eq!(caps.context_window, 0);
        assert!(caps.model_id.is_empty());
    }
}
