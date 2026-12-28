pub fn read_server_stderr_log() -> Option<String> {
    let candidates = [
        "logs/start_server.stderr.log",
        "../logs/start_server.stderr.log",
    ];
    for path in candidates {
        if std::path::Path::new(path).exists()
            && let Ok(content) = std::fs::read_to_string(path)
            && !content.trim().is_empty()
        {
            return Some(content);
        }
    }
    None
}

pub fn latest_oom_excerpt() -> Option<String> {
    let content = read_server_stderr_log()?;
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return None;
    }

    let mut hit_idx: Option<usize> = None;
    for (idx, line) in lines.iter().enumerate().rev() {
        let lower = line.to_lowercase();
        if lower.contains("out of memory")
            || lower.contains("cuda error")
            || lower.contains("failed to allocate")
            || lower.contains("bad allocation")
        {
            hit_idx = Some(idx);
            break;
        }
    }

    let idx = hit_idx?;
    let start = idx.saturating_sub(2);
    let end = std::cmp::min(lines.len(), idx + 3);
    let excerpt = lines[start..end].join("\n");
    if excerpt.trim().is_empty() {
        None
    } else {
        Some(excerpt)
    }
}

pub fn open_log_file(path: &str) -> Option<std::fs::File> {
    if let Some(parent) = std::path::Path::new(path).parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        eprintln!("[Logs] Could not create {}: {err}", parent.display());
    }

    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
}
