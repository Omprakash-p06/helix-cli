use std::{path::Path, process::Command};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub status: String,
    pub added: usize,
    pub removed: usize,
}

pub fn detect_branch(root: &Path) -> String {
    gix::discover(root)
        .ok()
        .and_then(|r| r.head_name().ok().flatten())
        .map(|n| n.shorten().to_string())
        .unwrap_or_default()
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

pub fn collect_changed_files(root: &Path) -> Vec<ChangedFile> {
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

#[derive(Debug)]
pub struct Document {
    pub name: String,
    pub text: String,
    pub patch: String,
}

pub fn scan_repo_files(dir: &Path, root: &Path, left: &mut usize) -> std::io::Result<Vec<String>> {
    let mut rows = Vec::new();
    let mut entries = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by(|a, b| {
        let a_dir = a.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let b_dir = b.file_type().map(|t| t.is_dir()).unwrap_or(false);
        b_dir
            .cmp(&a_dir)
            .then_with(|| a.file_name().cmp(&b.file_name()))
    });
    for entry in entries {
        if *left == 0 {
            break;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target" | "dist") {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            continue;
        }
        *left -= 1;
        let path = entry.path();
        if kind.is_dir() {
            rows.extend(scan_repo_files(&path, root, left)?);
        } else if kind.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            rows.push(rel);
        }
    }
    Ok(rows)
}

impl Document {
    pub fn load_in(workspace_root: &Path, name: String) -> Result<Self, String> {
        let root = workspace_root.canonicalize().map_err(|e| e.to_string())?;
        let trimmed = name
            .trim()
            .trim_start_matches("./")
            .trim_start_matches(".\\");
        let path = Path::new(trimmed);
        let candidate = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        let file = candidate.canonicalize().map_err(|e| e.to_string())?;
        if !file.starts_with(&root)
            || !file.is_file()
            || file.metadata().map_err(|e| e.to_string())?.len() > 2_000_000
        {
            return Err("Select a workspace text file under 2 MB.".into());
        }
        let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let display_name = file
            .strip_prefix(&root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        let old = gix::discover(&root)
            .ok()
            .and_then(|repo| {
                let workdir = repo.workdir()?.canonicalize().ok()?;
                let relative = file.strip_prefix(&workdir).ok()?;
                let rel_git = relative.to_string_lossy().replace('\\', "/");
                let tree = repo.head_tree().ok()?;
                let entry = tree.lookup_entry_by_path(Path::new(&rel_git)).ok()??;
                let blob = entry.object().ok()?.try_into_blob().ok()?;
                String::from_utf8(blob.data.to_vec()).ok()
            })
            .unwrap_or_default();
        let old_norm = old.replace("\r\n", "\n");
        let text_norm = text.replace("\r\n", "\n");
        let patch = if old_norm.is_empty() || old_norm == text_norm {
            String::new()
        } else {
            similar::TextDiff::from_lines(&old_norm, &text_norm)
                .unified_diff()
                .header(&format!("a/{display_name}"), &format!("b/{display_name}"))
                .to_string()
        };
        Ok(Self {
            name: display_name,
            text: text_norm,
            patch,
        })
    }
}
