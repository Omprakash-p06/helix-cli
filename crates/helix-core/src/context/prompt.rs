//! Stable tool definitions and repository instructions precede changing messages.
use crate::{
    ChatMessage,
    model_hub::{ModelCatalog, OrchestrationProfile, ToolCallFormat},
    runtime::client::{ExecutionMode, chat_max_tokens},
    tools::git::{GitRepoState, inspect_repo_state},
};
use serde_json::{Value, json};
use std::path::Path;

pub fn system(instructions: &str, skeleton: &str) -> String {
    format!("{}\n\n{}", instructions.trim_end(), skeleton.trim_end())
}

/// Format a compact 3-line Git context block strictly for the volatile tail
/// (never placed into the static KV-cache prefix `messages[0]`).
pub fn format_git_context_tail(state: &GitRepoState) -> String {
    let branch_display = state.branch.as_deref().unwrap_or("detached-HEAD");
    let sha = state.head_sha.as_deref().unwrap_or("unborn");
    format!(
        "[Repo Context]\nrepo: {} | branch: {} ({})\ndirty: staged={} unstaged={} untracked={} | state={} | conflicts={}",
        state.repo_name,
        branch_display,
        sha,
        state.staged,
        state.unstaged,
        state.untracked,
        state.active_state.as_str(),
        state.conflicts.len(),
    )
}

/// Inspect `repo_dir` and build the 3-line volatile Git context block if inside a Git repo.
pub fn volatile_git_context_tail(repo_dir: &Path) -> Option<String> {
    let state = inspect_repo_state(repo_dir).ok()?;
    Some(format_git_context_tail(&state))
}

/// Attach dynamic Git context strictly to the volatile tail of `messages`,
/// preserving the byte-exact static KV-cache prefix in `messages[0]`.
pub fn with_volatile_tail(
    messages: &[ChatMessage],
    volatile_tail: Option<&str>,
) -> Vec<ChatMessage> {
    let mut out = messages.to_vec();
    if let Some(tail) = volatile_tail.map(str::trim).filter(|s| !s.is_empty()) {
        out.push(ChatMessage {
            role: "user".to_string(),
            content: Some(tail.to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        });
    }
    out
}

pub fn cached_profile(model: &str) -> Option<OrchestrationProfile> {
    ModelCatalog::open().ok()?.get_spec(model).ok().flatten()
}

/// The server's native template supplies the grammar for strict function calls.
/// Raw GBNF is reserved for backends that accept it alongside the tool list.
pub fn tool_grammar(
    mode: ExecutionMode,
    flavor: crate::ServerFlavor,
    tools: &Value,
    profile: Option<&OrchestrationProfile>,
) -> String {
    if mode.is_chat() || !tools.as_array().is_some_and(|items| !items.is_empty()) {
        return String::new();
    }
    let advertised = profile.is_some_and(|p| p.tool_format == ToolCallFormat::LlamaJson)
        && flavor == crate::ServerFlavor::LlamaCpp
        && std::env::var_os("HELIX_FORCE_TOOL_GRAMMAR").is_none();
    if advertised || crate::runtime::client::should_enable_tool_grammar(mode, flavor) {
        crate::tools::generate_tool_grammar(tools)
    } else {
        String::new()
    }
}

pub fn constrain_tools(tools: &mut Value, profile: Option<&OrchestrationProfile>) {
    let Some(items) = tools.as_array_mut() else {
        return;
    };
    items.sort_by(|a, b| {
        a["function"]["name"]
            .as_str()
            .cmp(&b["function"]["name"].as_str())
    });
    if !profile.is_some_and(|p| {
        matches!(
            p.tool_format,
            ToolCallFormat::OpenAiJson | ToolCallFormat::LlamaJson
        )
    }) {
        return;
    }
    for tool in items {
        if let Some(function) = tool.get_mut("function")
            && function["parameters"]["type"] == "object"
        {
            function["strict"] = json!(true);
            function["parameters"]["additionalProperties"] = json!(false);
        }
    }
}

#[derive(Debug)]
pub struct Completion<'a> {
    pub model: &'a str,
    pub tools: &'a Value,
    pub grammar: &'a str,
    pub mode: ExecutionMode,
    pub context: usize,
}

impl Completion<'_> {
    pub fn request(&self, messages: &[ChatMessage], temperature: f64) -> Value {
        let mut body = json!({
            "model":self.model,"messages":messages,"temperature":temperature,
            "max_tokens":if self.mode.is_chat(){chat_max_tokens()}else{self.context.min(8192)},
            "stream":true
        });
        if self.mode.is_chat() {
            body["chat_template_kwargs"] = json!({"enable_thinking":false});
        } else if self.tools.as_array().is_some_and(|tools| !tools.is_empty()) {
            body["tools"] = self.tools.clone();
            if !self.grammar.is_empty() {
                body["grammar"] = json!(self.grammar);
            }
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_share_exact_prefix_and_schema() -> anyhow::Result<()> {
        let mut profile = crate::runtime::default_profile("local", 4096);
        profile.tool_format = ToolCallFormat::OpenAiJson;
        let mut tools = json!([{"function":{"name":"write","parameters":{"type":"object"}}},{"function":{"name":"read","parameters":{"type":"object"}}}]);
        constrain_tools(&mut tools, Some(&profile));
        let request = Completion {
            model: "local",
            tools: &tools,
            grammar: "",
            mode: ExecutionMode::Agentic,
            context: 4096,
        };
        let mut history = vec![];
        crate::runtime::client::sync_system_prompt_message(
            &mut history,
            &system("instructions", "fn main()"),
        );
        history.push(crate::critic_message("first"));
        let first = request.request(&history, 0.2);
        history.push(crate::critic_message("second"));
        let second = request.request(&history, 0.2);
        let prefix = serde_json::to_vec(&first["messages"])?;
        assert!(serde_json::to_vec(&second["messages"])?.starts_with(&prefix[..prefix.len() - 1]));
        assert_eq!(first["tools"], second["tools"]);
        assert_eq!(first["tools"][0]["function"]["name"], "read");
        assert_eq!(first["tools"][0]["function"]["strict"], true);
        assert_eq!(
            first["tools"][0]["function"]["parameters"]["additionalProperties"],
            false
        );
        let chat = Completion {
            mode: ExecutionMode::Chat,
            ..request
        };
        assert!(chat.request(&history, 0.2).get("tools").is_none());

        // Verify volatile Git tail preserves exact KV-cache prefix in messages[0]
        let state_a = GitRepoState {
            repo_root: std::path::PathBuf::from("/tmp/repo"),
            repo_name: "helix-cli".into(),
            branch: Some("main".into()),
            head_sha: Some("1111111".into()),
            upstream: None,
            ahead: 0,
            behind: 0,
            staged: 0,
            unstaged: 0,
            untracked: 0,
            active_state: crate::tools::git::RepoOperationState::Clean,
            conflicts: vec![],
        };
        let mut state_b = state_a.clone();
        state_b.branch = Some("feat/new".into());
        state_b.unstaged = 3;
        let tail_a = format_git_context_tail(&state_a);
        let tail_b = format_git_context_tail(&state_b);
        assert_eq!(tail_a.lines().count(), 3);
        let msgs_a = with_volatile_tail(&history, Some(&tail_a));
        let msgs_b = with_volatile_tail(&history, Some(&tail_b));
        assert_eq!(msgs_a[0].content, msgs_b[0].content);
        assert_ne!(
            msgs_a.last().and_then(|m| m.content.as_deref()),
            msgs_b.last().and_then(|m| m.content.as_deref())
        );
        Ok(())
    }
}
