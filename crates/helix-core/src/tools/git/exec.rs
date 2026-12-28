//! Safe subprocess-based Git executor and `gix`-backed repository state inspector.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_core::tool_runtime::ToolResult;

const GIT_TIMEOUT: Duration = Duration::from_secs(30);

/// Active in-progress Git repository operation state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoOperationState {
    Clean,
    Merging,
    Rebasing,
    CherryPicking,
    Bisecting,
}

impl RepoOperationState {
    /// Human-readable short label for system prompts and UI.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Merging => "merging",
            Self::Rebasing => "rebasing",
            Self::CherryPicking => "cherry_picking",
            Self::Bisecting => "bisecting",
        }
    }
}

/// Structured snapshot of a Git repository's live state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitRepoState {
    pub repo_root: PathBuf,
    pub repo_name: String,
    pub branch: Option<String>,
    pub head_sha: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: u32,
    pub unstaged: u32,
    pub untracked: u32,
    pub active_state: RepoOperationState,
    pub conflicts: Vec<String>,
}

/// Captured result of running a `git` subprocess directly via arg array.
#[derive(Debug, Clone)]
pub struct GitOutput {
    pub success: bool,
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Build an actionable JSON error `ToolResult` so local LLMs can self-correct.
pub(crate) fn tool_error(error: &str, hint: &str) -> ToolResult {
    ToolResult {
        success: false,
        output: json!({
            "is_error": true,
            "error": error,
            "hint": hint,
        })
        .to_string(),
    }
}

/// Build a structured JSON success `ToolResult`.
pub(crate) fn tool_ok(payload: Value) -> ToolResult {
    ToolResult {
        success: true,
        output: payload.to_string(),
    }
}

/// Discover the canonical Git repository working root from `start_dir` via `gix`.
pub fn discover_repo_root(start_dir: &Path) -> anyhow::Result<(PathBuf, PathBuf)> {
    let repo = gix::discover(start_dir).map_err(|err| {
        anyhow::anyhow!(
            "Not inside a Git repository ({}): {err}",
            start_dir.display()
        )
    })?;
    let git_dir = repo.git_dir().to_path_buf();
    let work_dir = repo.workdir().map(Path::to_path_buf).ok_or_else(|| {
        anyhow::anyhow!("Bare Git repositories are not supported for working-tree operations")
    })?;
    Ok((work_dir, git_dir))
}

/// Validate that a user-provided repo-relative path does not escape the repository.
pub(crate) fn validate_rel_path(path: &str) -> anyhow::Result<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Path must not be empty");
    }
    if trimmed.starts_with('-') {
        anyhow::bail!("Path '{trimmed}' must not start with '-'");
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        anyhow::bail!("Use a repository-relative path instead of absolute path '{trimmed}'");
    }
    for comp in p.components() {
        if matches!(comp, std::path::Component::ParentDir) {
            anyhow::bail!("Path traversal '..' is not allowed in '{trimmed}'");
        }
    }
    Ok(trimmed.to_string())
}

/// Validate a Git ref / branch name to prevent flag injection.
pub(crate) fn validate_ref_arg(raw: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Ref name must not be empty");
    }
    if trimmed.starts_with('-') {
        anyhow::bail!("Ref '{trimmed}' must not start with '-'");
    }
    if trimmed.contains('\0') || trimmed.contains('\n') || trimmed.contains('\r') {
        anyhow::bail!("Ref contains invalid control characters");
    }
    Ok(trimmed.to_string())
}

/// Execute `git` directly via an argument array (NEVER via a shell) with strict env and 30s timeout.
pub fn run_git(work_dir: &Path, args: &[&str]) -> anyhow::Result<GitOutput> {
    let (repo_root, _) = discover_repo_root(work_dir)?;
    let mut cmd = Command::new("git");
    cmd.current_dir(&repo_root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .arg("--no-pager")
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|err| anyhow::anyhow!("Failed to spawn git: {err}"))?;

    let deadline = Instant::now() + GIT_TIMEOUT;
    loop {
        if let Some(_status) = child.try_wait()? {
            let output = child.wait_with_output()?;
            return Ok(GitOutput {
                success: output.status.success(),
                code: output.status.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("git command timed out after {}s", GIT_TIMEOUT.as_secs());
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn detect_operation_state(git_dir: &Path) -> RepoOperationState {
    if git_dir.join("MERGE_HEAD").exists() {
        RepoOperationState::Merging
    } else if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        RepoOperationState::Rebasing
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        RepoOperationState::CherryPicking
    } else if git_dir.join("BISECT_LOG").exists() {
        RepoOperationState::Bisecting
    } else {
        RepoOperationState::Clean
    }
}

/// Inspect the current Git repository state using `gix` discovery + porcelain v2 status.
pub fn inspect_repo_state(start_dir: &Path) -> anyhow::Result<GitRepoState> {
    let (repo_root, git_dir) = discover_repo_root(start_dir)?;
    let repo_name = repo_root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo")
        .to_string();
    let active_state = detect_operation_state(&git_dir);

    let out = run_git(&repo_root, &["status", "--porcelain=v2", "--branch"])?;
    if !out.success {
        anyhow::bail!("git status failed: {}", out.stderr.trim());
    }

    let mut branch = None;
    let mut head_sha = None;
    let mut upstream = None;
    let mut ahead = 0u32;
    let mut behind = 0u32;
    let mut staged = 0u32;
    let mut unstaged = 0u32;
    let mut untracked = 0u32;
    let mut conflicts = Vec::new();

    for line in out.stdout.lines() {
        if let Some(rest) = line.strip_prefix("# branch.oid ") {
            if rest != "(initial)" {
                head_sha = Some(rest.chars().take(12).collect());
            }
        } else if let Some(rest) = line.strip_prefix("# branch.head ") {
            if rest != "(detached)" {
                branch = Some(rest.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("# branch.upstream ") {
            upstream = Some(rest.to_string());
        } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
            let mut parts = rest.split_whitespace();
            if let Some(a) = parts.next().and_then(|s| s.strip_prefix('+')) {
                ahead = a.parse::<u32>().unwrap_or(0);
            }
            if let Some(b) = parts.next().and_then(|s| s.strip_prefix('-')) {
                behind = b.parse::<u32>().unwrap_or(0);
            }
        } else if line.starts_with("? ") {
            untracked += 1;
        } else if let Some(rest) = line.strip_prefix("u ") {
            if let Some(path) = rest.split_whitespace().last() {
                conflicts.push(path.to_string());
            }
        } else if (line.starts_with("1 ") || line.starts_with("2 "))
            && let Some(xy) = line.split_whitespace().nth(1)
        {
            let bytes = xy.as_bytes();
            if bytes.first().is_some_and(|&c| c != b'.') {
                staged += 1;
            }
            if bytes.get(1).is_some_and(|&c| c != b'.') {
                unstaged += 1;
            }
        }
    }

    Ok(GitRepoState {
        repo_root,
        repo_name,
        branch,
        head_sha,
        upstream,
        ahead,
        behind,
        staged,
        unstaged,
        untracked,
        active_state,
        conflicts,
    })
}
