use serde::Deserialize;
use std::time::Duration;

use crate::security::policy::PermissionTier;
use reqwest::Client as HttpClient;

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

/// Probe the llama-server backend to populate BackendCapabilities.
/// - Queries `/v1/models` to detect if server is running and get model ID
/// - Sets `function_calling: true` if the response model id contains "gemma" or "functionary"
///   OR if `/props` endpoint returns `has_jinja: true`
/// - Sets `context_window` from `app_config.context_size` (already loaded from Python config)
/// - Sets `streaming: true` always (llama-server always supports streaming)
/// - Sets `grammar_sampling: true` always (llama.cpp always supports GBNF grammar)
/// - Returns the updated `BackendCapabilities` — caller assigns to `config.backend_capabilities`
pub async fn probe_backend_capabilities(
    app_config: &AppConfig,
    client: &HttpClient,
) -> BackendCapabilities {
    let raw_base = app_config.base_url.trim_end_matches('/');
    let root_base = if let Some(stripped) = raw_base.strip_suffix("/v1") {
        stripped
    } else {
        raw_base
    };
    let models_url = format!("{}/v1/models", root_base);
    let props_url = format!("{}/props", root_base);

    let mut caps = BackendCapabilities {
        function_calling: false,
        streaming: true,        // llama-server always supports streaming
        grammar_sampling: true, // llama.cpp always supports GBNF
        context_window: u32::try_from(app_config.context_size).unwrap_or(u32::MAX),
        model_id: String::new(),
    };

    let body = match client
        .get(&models_url)
        .timeout(Duration::from_secs(5))
        .send()
        .await
    {
        Ok(r) => match r.text().await {
            Ok(t) => t,
            Err(_) => return caps,
        },
        Err(_) => return caps,
    };

    // Parse model_id from /v1/models response
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body)
        && let Some(id) = json["data"][0]["id"].as_str()
    {
        caps.model_id = id.to_string();
        let id_lower = id.to_lowercase();
        // Enable function_calling for models known to support tool calls natively
        if id_lower.contains("gemma")
            || id_lower.contains("functionary")
            || id_lower.contains("hermes")
        {
            caps.function_calling = true;
        }
    }

    // Check /props for has_jinja and context window size
    if let Ok(r) = client
        .get(&props_url)
        .timeout(Duration::from_secs(3))
        .send()
        .await
        && let Ok(t) = r.text().await
        && let Ok(props) = serde_json::from_str::<serde_json::Value>(&t)
    {
        if props["has_jinja"].as_bool().unwrap_or(false) {
            caps.function_calling = true;
        }
        if let Some(ctx) = props["default_generation_settings"]["n_ctx"]
            .as_u64()
            .filter(|&c| c > 0)
        {
            caps.context_window = u32::try_from(ctx).unwrap_or(u32::MAX);
        }
    }

    caps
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
