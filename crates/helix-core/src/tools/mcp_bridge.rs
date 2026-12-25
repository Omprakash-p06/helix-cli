//! `rmcp` client bridge for the official MCP servers, gated end-to-end.
//!
//! Every mutating filesystem, OS, or Git tool call must clear four gates
//! before the server ever sees it:
//!
//! 1. `security::policy` evaluation (tier + injection screening),
//! 2. explicit approval through [`PermissionRequester`] (`tui/approval.rs`),
//! 3. a pre-execution snapshot via [`SnapshotManager`],
//! 4. a tamper-evident entry in [`AuditStore`].
//!
//! Non-mutating (read/list/search) calls still produce an audit entry so the
//! trail stays complete, but skip approval and snapshots.

use std::path::Path;
use std::time::{Duration, Instant};

use rmcp::model::{CallToolRequestParams, CallToolResult, Tool};
use rmcp::service::{RoleClient, RunningService, serve_client};
use rmcp::transport::TokioChildProcess;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::process::Command;

use crate::agent_core::repair::snapshots::SnapshotManager;
use crate::audit::{AuditStore, hash_payload};
use crate::security::policy::{PolicyContext, PolicyDecision, evaluate_tool_call};
use crate::types::{PermissionRequest, PermissionRequester, PermissionResponse};

/// How long a spawned MCP server may take to complete the handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

/// Official MCP servers helix can drive over the stdio child-process transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpServer {
    /// `@modelcontextprotocol/server-filesystem`
    Filesystem,
    /// `@modelcontextprotocol/server-git`
    Git,
    /// `@modelcontextprotocol/server-github`
    Github,
}

impl McpServer {
    /// The npm package that provides this server.
    pub fn package(self) -> &'static str {
        match self {
            Self::Filesystem => "@modelcontextprotocol/server-filesystem",
            Self::Git => "@modelcontextprotocol/server-git",
            Self::Github => "@modelcontextprotocol/server-github",
        }
    }

    /// Stable identifier used in audit entries and CLI output.
    pub fn label(self) -> &'static str {
        match self {
            Self::Filesystem => "filesystem",
            Self::Git => "git",
            Self::Github => "github",
        }
    }

    /// All servers the bridge knows how to start.
    pub fn all() -> &'static [Self] {
        &[Self::Filesystem, Self::Git, Self::Github]
    }
}

const MUTATING_MARKERS: &[&str] = &[
    "write", "edit", "create", "delete", "move", "rename", "commit", "push", "add", "remove",
    "apply", "patch", "revert", "reset", "update",
];

const READ_ONLY_PREFIXES: &[&str] = &[
    "read", "list", "search", "get", "status", "log", "diff", "show", "describe", "fetch",
];

/// Classify whether an MCP tool mutates workspace state.
///
/// Read-only prefixes win over mutating markers so `get_file_contents` or
/// `list_directory` stay ungated while `write_file` and `git_commit` do not.
pub fn is_mutating_tool(tool_name: &str) -> bool {
    let lowered = tool_name.to_ascii_lowercase();
    if READ_ONLY_PREFIXES
        .iter()
        .any(|prefix| lowered.starts_with(prefix))
    {
        return false;
    }
    MUTATING_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker))
}

/// Result of walking the four gates for a single tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateDecision {
    /// Gates passed; `snapshot` records the pre-execution snapshot path.
    Authorized {
        snapshot: Option<String>,
    },
    DeniedByPolicy {
        reason_code: String,
        message: String,
    },
    DeniedByUser,
    SnapshotFailed {
        detail: String,
    },
}

/// Everything a gated call needs from the host application.
pub struct McpToolGate<'a> {
    pub policy: &'a PolicyContext,
    pub approver: &'a dyn PermissionRequester,
    pub snapshots: &'a SnapshotManager,
    pub audit: &'a AuditStore,
}

impl std::fmt::Debug for McpToolGate<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpToolGate")
            .field("policy", &self.policy)
            .field("snapshots", &self.snapshots)
            .finish_non_exhaustive()
    }
}

/// A completed bridge call: the gate decision plus the server response.
#[derive(Debug)]
pub struct GatedCall {
    pub decision: GateDecision,
    pub result: Option<CallToolResult>,
}

/// A live MCP client session over a stdio child process.
pub struct McpBridge {
    server: McpServer,
    service: RunningService<RoleClient, ()>,
}

impl std::fmt::Debug for McpBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpBridge")
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

impl McpBridge {
    /// Spawn the server's `npx` child process and complete the MCP handshake.
    pub async fn connect(server: McpServer, workspace_root: &Path) -> anyhow::Result<Self> {
        Self::connect_with_env(server, workspace_root, &[]).await
    }

    /// Like [`Self::connect`], additionally exporting environment variables to
    /// the child process (for example `GITHUB_PERSONAL_ACCESS_TOKEN`).
    pub async fn connect_with_env(
        server: McpServer,
        workspace_root: &Path,
        env: &[(&str, &str)],
    ) -> anyhow::Result<Self> {
        let mut command = Command::new("npx");
        command
            .arg("-y")
            .arg(server.package())
            .arg(workspace_root.as_os_str())
            .envs(env.iter().copied());

        let transport = TokioChildProcess::new(command).map_err(|err| {
            anyhow::anyhow!("failed to spawn MCP server {}: {err}", server.label())
        })?;

        let service = tokio::time::timeout(HANDSHAKE_TIMEOUT, serve_client((), transport))
            .await
            .map_err(|_| anyhow::anyhow!("MCP server {} handshake timed out", server.label()))?
            .map_err(|err| {
                anyhow::anyhow!("MCP server {} handshake failed: {err}", server.label())
            })?;

        Ok(Self { server, service })
    }

    /// Which server this session is attached to.
    pub fn server(&self) -> McpServer {
        self.server
    }

    /// Enumerate the tools the server advertises.
    pub async fn list_tools(&self) -> anyhow::Result<Vec<Tool>> {
        let result = self
            .service
            .list_tools(None)
            .await
            .map_err(|err| anyhow::anyhow!("tools/list failed: {err}"))?;
        Ok(result.tools)
    }

    /// Terminate the child process and wait for the session to close.
    pub async fn shutdown(self) -> anyhow::Result<()> {
        self.service
            .cancel()
            .await
            .map_err(|err| anyhow::anyhow!("MCP session shutdown failed: {err}"))?;
        Ok(())
    }

    /// Gate and execute one tool call.
    ///
    /// Returns the gate decision even when the call is denied, so callers can
    /// surface the reason without inspecting the audit log.
    pub async fn call_tool(
        &self,
        tool_name: &str,
        arguments: Map<String, Value>,
        gate: &McpToolGate<'_>,
    ) -> anyhow::Result<GatedCall> {
        let args = Value::Object(arguments.clone());
        let args_hash = hash_payload(&args.to_string());
        let decision = authorize_mutating_call(tool_name, &args, gate).await;

        if !matches!(decision, GateDecision::Authorized { .. }) {
            return Ok(GatedCall {
                decision,
                result: None,
            });
        }

        let started = Instant::now();
        let params = CallToolRequestParams::new(tool_name.to_string()).with_arguments(arguments);
        let result = self
            .service
            .call_tool(params)
            .await
            .map_err(|err| anyhow::anyhow!("tools/call {tool_name} failed: {err}"))?;

        let elapsed_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        let output_hash = hash_payload(&format!("{:?}", result.content));
        let outcome = if result.is_error.unwrap_or(false) {
            "failure"
        } else {
            "success"
        };
        gate.audit.append_event(
            "agent",
            "mcp",
            "execution",
            tool_name,
            Some("allow"),
            Some(outcome),
            None,
            None,
            &args_hash,
            Some(&output_hash),
            Some(elapsed_ms),
        )?;

        Ok(GatedCall {
            decision,
            result: Some(result),
        })
    }
}

/// Walk policy, approval, and snapshot gates for a tool call, writing an audit
/// entry for every outcome.
///
/// Exposed separately from [`McpBridge`] so the gating contract can be tested
/// without spawning an MCP server.
pub async fn authorize_mutating_call(
    tool_name: &str,
    arguments: &Value,
    gate: &McpToolGate<'_>,
) -> GateDecision {
    let args_hash = hash_payload(&arguments.to_string());
    let mutating = is_mutating_tool(tool_name);

    let audit = |decision: &str,
                 outcome: &str,
                 reason: Option<&str>,
                 remediation: Option<&str>,
                 output_hash: Option<&str>| {
        let _ = gate.audit.append_event(
            "agent",
            "mcp",
            "policy",
            tool_name,
            Some(decision),
            Some(outcome),
            reason,
            remediation,
            &args_hash,
            output_hash,
            None,
        );
    };

    match evaluate_tool_call(tool_name, arguments, gate.policy) {
        PolicyDecision::Deny {
            reason_code,
            message,
            remediation,
        } => {
            audit(
                "deny",
                "blocked",
                Some(&reason_code),
                Some(&remediation),
                None,
            );
            return GateDecision::DeniedByPolicy {
                reason_code,
                message,
            };
        }
        PolicyDecision::Allow | PolicyDecision::RequireApproval { .. } => {}
    }

    if !mutating {
        audit("allow", "read-only", None, None, None);
        return GateDecision::Authorized { snapshot: None };
    }

    let approval = gate
        .approver
        .request_permission(PermissionRequest {
            tool_name: tool_name.to_string(),
            arguments: arguments.clone(),
            reason: format!("MCP tool `{tool_name}` mutates workspace state"),
        })
        .await;

    if approval != PermissionResponse::Allow {
        audit("deny", "approval-denied", None, None, None);
        return GateDecision::DeniedByUser;
    }

    match gate.snapshots.create_snapshot() {
        Ok(snapshot) => {
            audit("allow", "snapshot-created", None, None, Some(&snapshot));
            GateDecision::Authorized {
                snapshot: Some(snapshot),
            }
        }
        Err(err) => {
            let detail = format!("{err:?}");
            audit("deny", "snapshot-failed", Some(&detail), None, None);
            GateDecision::SnapshotFailed { detail }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::policy::{PermissionTier, TrustLevel};
    use async_trait::async_trait;

    struct AlwaysAllow;

    #[async_trait]
    impl PermissionRequester for AlwaysAllow {
        async fn request_permission(&self, _request: PermissionRequest) -> PermissionResponse {
            PermissionResponse::Allow
        }
    }

    struct AlwaysDeny;

    #[async_trait]
    impl PermissionRequester for AlwaysDeny {
        async fn request_permission(&self, _request: PermissionRequest) -> PermissionResponse {
            PermissionResponse::Deny
        }
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        audit: AuditStore,
        snapshots: SnapshotManager,
        policy: PolicyContext,
    }

    fn fixture(tier: PermissionTier) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let audit = AuditStore::new(dir.path().join("audit.db")).unwrap();
        let source = dir.path().join("a.txt");
        std::fs::write(&source, "before").unwrap();
        let snapshots = SnapshotManager::with_sources(dir.path().join("snapshots"), vec![source]);
        std::fs::create_dir_all(dir.path().join("snapshots")).unwrap();
        let policy = PolicyContext {
            permission_tier: tier,
            trust_level: TrustLevel::from_permission_tier(tier),
            exec_mode: "agentic".to_string(),
            workspace_root: dir.path().to_path_buf(),
            sandbox_interpreters: true,
        };
        Fixture {
            _dir: dir,
            audit,
            snapshots,
            policy,
        }
    }

    #[test]
    fn mutating_classification_prefers_read_only_prefixes() {
        assert!(is_mutating_tool("write_file"));
        assert!(is_mutating_tool("git_commit"));
        assert!(is_mutating_tool("create_pull_request"));
        assert!(!is_mutating_tool("read_file"));
        assert!(!is_mutating_tool("get_file_contents"));
        assert!(!is_mutating_tool("list_directory"));
        assert!(!is_mutating_tool("search_files"));
    }

    #[tokio::test]
    async fn read_only_calls_skip_approval_and_snapshots() {
        let fx = fixture(PermissionTier::WorkspaceWrite);
        let gate = McpToolGate {
            policy: &fx.policy,
            approver: &AlwaysDeny,
            snapshots: &fx.snapshots,
            audit: &fx.audit,
        };
        let decision = authorize_mutating_call("get_file_contents", &Value::Null, &gate).await;
        assert_eq!(decision, GateDecision::Authorized { snapshot: None });
    }

    #[tokio::test]
    async fn mutating_calls_require_approval() {
        let fx = fixture(PermissionTier::WorkspaceWrite);
        let gate = McpToolGate {
            policy: &fx.policy,
            approver: &AlwaysDeny,
            snapshots: &fx.snapshots,
            audit: &fx.audit,
        };
        let decision =
            authorize_mutating_call("write_file", &serde_json::json!({"path": "a.txt"}), &gate)
                .await;
        assert_eq!(decision, GateDecision::DeniedByUser);
    }

    #[tokio::test]
    async fn mutating_calls_take_a_snapshot_then_authorize() {
        let fx = fixture(PermissionTier::WorkspaceWrite);
        let gate = McpToolGate {
            policy: &fx.policy,
            approver: &AlwaysAllow,
            snapshots: &fx.snapshots,
            audit: &fx.audit,
        };
        let decision =
            authorize_mutating_call("write_file", &serde_json::json!({"path": "a.txt"}), &gate)
                .await;
        let snapshot = if let GateDecision::Authorized { snapshot } = &decision {
            snapshot.clone().unwrap_or_default()
        } else {
            String::new()
        };
        assert!(
            snapshot.contains("snapshot_"),
            "expected an authorized call with a snapshot, got {decision:?}"
        );
    }

    #[tokio::test]
    async fn read_only_tier_denies_mutating_tools() {
        let fx = fixture(PermissionTier::ReadOnly);
        let gate = McpToolGate {
            policy: &fx.policy,
            approver: &AlwaysAllow,
            snapshots: &fx.snapshots,
            audit: &fx.audit,
        };
        let decision = authorize_mutating_call("git_commit", &serde_json::json!({}), &gate).await;
        assert!(
            matches!(decision, GateDecision::DeniedByPolicy { .. }),
            "read-only tier must deny mutating calls, got {decision:?}"
        );
    }
}
