use helix_core::model_hub::catalog::data_dir;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub status: String,
    pub added: usize,
    pub removed: usize,
}

#[derive(Clone, Debug)]
pub struct WorkspaceRepo {
    pub root: PathBuf,
    pub name: String,
    pub monogram: String,
    pub branch: String,
    pub changed_files: Vec<ChangedFile>,
    pub added_lines: usize,
    pub removed_lines: usize,
}

impl WorkspaceRepo {
    pub fn from_path(root: PathBuf) -> Self {
        let name = repo_display_name(&root);
        let monogram = repo_monogram(&name);
        let branch = detect_branch(&root);
        let changed_files = collect_changed_files(&root);
        let added_lines = changed_files.iter().map(|f| f.added).sum();
        let removed_lines = changed_files.iter().map(|f| f.removed).sum();
        Self {
            root,
            name,
            monogram,
            branch,
            changed_files,
            added_lines,
            removed_lines,
        }
    }

    pub fn light(root: PathBuf) -> Self {
        let name = repo_display_name(&root);
        let monogram = repo_monogram(&name);
        let branch = detect_branch(&root);
        Self {
            root,
            name,
            monogram,
            branch,
            changed_files: vec![],
            added_lines: 0,
            removed_lines: 0,
        }
    }
}

pub fn repo_display_name(root: &Path) -> String {
    root.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| root.display().to_string())
}

pub fn repo_monogram(name: &str) -> String {
    let parts: Vec<&str> = name
        .split(['-', '_', ' ', '.'])
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() >= 2 {
        let mut out = String::with_capacity(2);
        if let Some(c) = parts[0].chars().next() {
            out.push(c.to_ascii_uppercase());
        }
        if let Some(c) = parts[1].chars().next() {
            out.push(c.to_ascii_uppercase());
        }
        return out;
    }
    let mut chars = name.chars().filter(|c| c.is_ascii_alphanumeric());
    let first = chars.next().map(|c| c.to_ascii_uppercase()).unwrap_or('H');
    let second = chars.next().map(|c| c.to_ascii_uppercase()).unwrap_or('X');
    format!("{first}{second}")
}

pub fn detect_branch(root: &Path) -> String {
    gix::discover(root)
        .ok()
        .and_then(|r| {
            r.head_name()
                .ok()
                .flatten()
                .map(|n| n.shorten().to_string())
        })
        .unwrap_or_default()
}

fn git_cmd(root: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(root);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn collect_changed_files(root: &Path) -> Vec<ChangedFile> {
    let Some(status_out) = git_cmd(root, &["status", "--porcelain=v1", "-uall"]) else {
        return vec![];
    };
    let mut stats = std::collections::HashMap::<String, (usize, usize)>::new();
    if let Some(numstat) = git_cmd(root, &["diff", "--numstat", "HEAD"]) {
        for line in numstat.lines() {
            let mut cols = line.splitn(3, '\t');
            let added = cols.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let removed = cols.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            if let Some(path) = cols.next() {
                stats.insert(path.replace('\\', "/"), (added, removed));
            }
        }
    }
    let mut files = Vec::new();
    for line in status_out.lines().take(200) {
        if line.len() < 4 {
            continue;
        }
        let code = line[..2].trim().to_string();
        let raw_path = line[3..].trim();
        let path = raw_path
            .rsplit(" -> ")
            .next()
            .unwrap_or(raw_path)
            .trim_matches('"')
            .replace('\\', "/");
        let (added, removed) = stats.get(&path).copied().unwrap_or((0, 0));
        files.push(ChangedFile {
            path,
            status: if code.is_empty() { "M".into() } else { code },
            added,
            removed,
        });
    }
    files
}

fn workspaces_path() -> PathBuf {
    data_dir().join("gui_workspaces.json")
}

pub fn load_recent_repos(default_root: &Path) -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = std::fs::read(workspaces_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<PathBuf>>(&bytes).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.is_dir())
        .collect();
    let canonical_default = default_root
        .canonicalize()
        .unwrap_or_else(|_| default_root.to_path_buf());
    if !list
        .iter()
        .any(|p| p.canonicalize().unwrap_or_else(|_| p.clone()) == canonical_default)
    {
        list.insert(0, default_root.to_path_buf());
    }
    list.truncate(12);
    list
}

pub fn save_recent_repos(repos: &[PathBuf]) {
    let path = workspaces_path();
    if let Err(err) = std::fs::create_dir_all(data_dir()) {
        tracing::debug!("Could not create data_dir for workspaces: {err}");
        return;
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(repos)
        && let Err(err) = std::fs::write(path, bytes)
    {
        tracing::debug!("Could not persist gui_workspaces.json: {err}");
    }
}
