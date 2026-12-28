use gpui_kit::{AppContext as _, Context, EventEmitter, SharedString};
use helix_core::model_hub::catalog::data_dir;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

const MAX_RECENT: usize = 12;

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
    pub name: SharedString,
    pub monogram: SharedString,
    pub branch: SharedString,
    pub changed_files: Vec<ChangedFile>,
    pub added_lines: usize,
    pub removed_lines: usize,
}

impl WorkspaceRepo {
    /// Cheap constructor: no `git status`, safe to call on the UI thread.
    pub fn light(root: PathBuf) -> Self {
        let name = display_name(&root);
        Self {
            monogram: monogram(&name).into(),
            branch: detect_branch(&root).into(),
            name: name.into(),
            root,
            changed_files: Vec::new(),
            added_lines: 0,
            removed_lines: 0,
        }
    }

    /// Full snapshot including changed files. Shells out to `git`; run off the UI thread.
    pub fn from_path(root: PathBuf) -> Self {
        let mut repo = Self::light(root);
        repo.changed_files = collect_changed_files(&repo.root);
        repo.added_lines = repo.changed_files.iter().map(|f| f.added).sum();
        repo.removed_lines = repo.changed_files.iter().map(|f| f.removed).sum();
        repo
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceEvent {
    /// The active repository changed.
    Switched,
    /// The active repository's git metadata was re-read.
    Refreshed,
}

/// Single source of truth for which repositories are open and which one is active.
/// Panels hold an `Entity<WorkspaceStore>` and read it on demand instead of
/// keeping their own synchronized copies.
#[derive(Debug)]
pub struct WorkspaceStore {
    repos: Vec<Arc<WorkspaceRepo>>,
    active: usize,
}

impl EventEmitter<WorkspaceEvent> for WorkspaceStore {}

impl WorkspaceStore {
    pub fn new(default_root: &Path) -> Self {
        let repos: Vec<Arc<WorkspaceRepo>> = load_recent_repos(default_root)
            .into_iter()
            .map(|root| Arc::new(WorkspaceRepo::light(root)))
            .collect();
        let active = repos
            .iter()
            .position(|r| same_dir(&r.root, default_root))
            .unwrap_or(0);
        Self { repos, active }
    }

    pub fn active(&self) -> &Arc<WorkspaceRepo> {
        &self.repos[self.active]
    }

    pub fn repos(&self) -> &[Arc<WorkspaceRepo>] {
        &self.repos
    }

    pub fn switch_index(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.repos.len() && index != self.active {
            self.active = index;
            cx.emit(WorkspaceEvent::Switched);
            self.refresh_active(cx);
            cx.notify();
        }
    }

    pub fn switch(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if !root.is_dir() {
            return;
        }
        if let Some(index) = self.repos.iter().position(|r| same_dir(&r.root, &root)) {
            self.active = index;
        } else {
            self.repos.insert(0, Arc::new(WorkspaceRepo::light(root)));
            self.repos.truncate(MAX_RECENT);
            self.active = 0;
            let roots: Vec<PathBuf> = self.repos.iter().map(|r| r.root.clone()).collect();
            cx.background_spawn(async move { save_recent_repos(&roots) })
                .detach();
        }
        cx.emit(WorkspaceEvent::Switched);
        self.refresh_active(cx);
        cx.notify();
    }

    /// Re-read git metadata for the active repository in the background.
    pub fn refresh_active(&mut self, cx: &mut Context<Self>) {
        let root = self.active().root.clone();
        let job = cx.background_spawn(async move { WorkspaceRepo::from_path(root) });
        cx.spawn(async move |this, cx| {
            let fresh = Arc::new(job.await);
            if let Err(err) = this.update(cx, |store, cx| {
                if let Some(slot) = store.repos.iter_mut().find(|r| r.root == fresh.root) {
                    *slot = fresh;
                }
                cx.emit(WorkspaceEvent::Refreshed);
                cx.notify();
            }) {
                tracing::debug!("workspace refresh dropped: {err}");
            }
        })
        .detach();
    }
}

fn display_name(root: &Path) -> String {
    root.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map_or_else(|| root.display().to_string(), ToOwned::to_owned)
}

fn monogram(name: &str) -> String {
    let mut initials = name
        .split(['-', '_', ' ', '.'])
        .filter_map(|part| part.chars().next());
    let first = initials.next().unwrap_or('H');
    let second = initials
        .next()
        .or_else(|| name.chars().filter(char::is_ascii_alphanumeric).nth(1))
        .unwrap_or('X');
    format!(
        "{}{}",
        first.to_ascii_uppercase(),
        second.to_ascii_uppercase()
    )
}

fn detect_branch(root: &Path) -> String {
    gix::discover(root)
        .ok()
        .and_then(|r| r.head_name().ok().flatten())
        .map(|n| n.shorten().to_string())
        .unwrap_or_default()
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

fn git_output(root: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(root);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn collect_changed_files(root: &Path) -> Vec<ChangedFile> {
    let Some(status) = git_output(root, &["status", "--porcelain=v1", "-uall"]) else {
        return Vec::new();
    };
    let mut stats = std::collections::HashMap::<String, (usize, usize)>::new();
    if let Some(numstat) = git_output(root, &["diff", "--numstat", "HEAD"]) {
        for line in numstat.lines() {
            let mut cols = line.splitn(3, '\t');
            let added = cols.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let removed = cols.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            if let Some(path) = cols.next() {
                stats.insert(path.replace('\\', "/"), (added, removed));
            }
        }
    }
    status
        .lines()
        .take(200)
        .filter(|line| line.len() >= 4)
        .map(|line| {
            let code = line[..2].trim();
            let raw = line[3..].trim();
            let path = raw
                .rsplit(" -> ")
                .next()
                .unwrap_or(raw)
                .trim_matches('"')
                .replace('\\', "/");
            let (added, removed) = stats.get(&path).copied().unwrap_or((0, 0));
            ChangedFile {
                path,
                status: if code.is_empty() { "M" } else { code }.to_owned(),
                added,
                removed,
            }
        })
        .collect()
}

fn workspaces_path() -> PathBuf {
    data_dir().join("gui_workspaces.json")
}

fn load_recent_repos(default_root: &Path) -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = std::fs::read(workspaces_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    list.retain(|p| p.is_dir());
    if !list.iter().any(|p| same_dir(p, default_root)) {
        list.insert(0, default_root.to_path_buf());
    }
    list.truncate(MAX_RECENT);
    list
}

fn save_recent_repos(repos: &[PathBuf]) {
    if let Err(err) = std::fs::create_dir_all(data_dir()) {
        tracing::debug!("could not create data_dir for workspaces: {err}");
        return;
    }
    match serde_json::to_vec_pretty(repos) {
        Ok(bytes) => {
            if let Err(err) = std::fs::write(workspaces_path(), bytes) {
                tracing::debug!("could not persist gui_workspaces.json: {err}");
            }
        }
        Err(err) => tracing::debug!("could not encode gui_workspaces.json: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monogram_uses_first_two_word_initials() {
        assert_eq!(monogram("helix-cli"), "HC");
        assert_eq!(monogram("helix"), "HE");
        assert_eq!(monogram("a"), "AX");
    }
}
