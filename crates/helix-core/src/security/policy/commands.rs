//! Command allowlists, blocklists, and argument sanitization.

use shell_sanitize::{SanitizeError, Sanitized, Sanitizer, ShellArg};

use super::SecurityError;

pub(crate) const ALLOWLIST: &[&str] = &[
    "ls",
    "cat",
    "pwd",
    "echo",
    "git",
    "rg",
    "cargo",
    "npm",
    "node",
    "python",
    "pytest",
    "sed",
    "awk",
    "head",
    "tail",
    "wc",
    "find",
    "journalctl",
    "chmod",
    "chown",
    "systemctl",
];

pub(crate) const DANGEROUS_COMMANDS: &[&str] = &[
    "rm",
    "mv",
    "chmod",
    "dd",
    "mkfs",
    "fdisk",
    "systemctl",
    "reboot",
    "shutdown",
    "sudo",
];

pub(crate) const BLOCKED_COMMAND_PATTERNS: &[&str] = &[
    "rm -rf /",
    "rm -rf /*",
    "mkfs",
    "mkfs.",
    "dd if=/dev/zero",
    ":(){ :|:& };:",
    "wget | sh",
    "curl | sh",
];

pub(crate) const SHELL_METACHARACTERS: &[char] = &[
    '|', ';', '&', '>', '<', '`', '$', '(', ')', '{', '}', '[', ']',
];

pub(crate) const DIAGNOSTIC_PATH_ALLOWLIST: &[&str] = &[
    "/etc",
    "/var/log",
    "/proc/cpuinfo",
    "/proc/meminfo",
    "/proc/loadavg",
    "/sys/class/thermal",
    "/Library/Logs",       // macOS
    "/var/db/diagnostics", // macOS
];

pub fn command_matches_block_pattern(command: &str, pattern: &str) -> bool {
    let command = command.trim().to_lowercase();
    let pattern = pattern.trim().to_lowercase();

    if command.is_empty() || pattern.is_empty() {
        return false;
    }

    if pattern == "mkfs" || pattern == "mkfs." {
        return command.starts_with("mkfs");
    }

    if pattern.ends_with(".*") {
        let prefix = pattern.trim_end_matches(".*");
        return command.contains(prefix);
    }

    command.contains(&pattern)
}

pub fn blocked_command_reason(command: &str) -> Option<&'static str> {
    let normalized = command.trim().to_lowercase();
    if normalized.is_empty() {
        return None;
    }

    if normalized.contains("rm -rf") || normalized.contains("rm -r ") {
        return Some("recursive deletion command");
    }

    if normalized.starts_with("mkfs") || normalized.contains(" mkfs.") {
        return Some("filesystem format command");
    }

    if normalized.contains("dd if=/dev/zero") {
        return Some("disk wipe command");
    }

    if normalized.contains(":(){ :|:& };") {
        return Some("fork bomb pattern");
    }

    if normalized.contains("wget") && (normalized.contains("| sh") || normalized.contains("| bash"))
    {
        return Some("remote code execution pipeline");
    }

    if normalized.contains("curl") && (normalized.contains("| sh") || normalized.contains("| bash"))
    {
        return Some("remote code execution pipeline");
    }

    for pattern in BLOCKED_COMMAND_PATTERNS {
        if command_matches_block_pattern(&normalized, pattern) {
            return Some("blocked destructive command pattern");
        }
    }

    None
}

pub(crate) fn block_metacharacters(input: &str) -> Result<(), SecurityError> {
    for ch in input.chars() {
        if SHELL_METACHARACTERS.contains(&ch) {
            return Err(SecurityError::MetacharacterBlocked(ch.to_string()));
        }
    }

    Ok(())
}

pub(crate) fn sanitize_arg(
    sanitizer: &Sanitizer<ShellArg>,
    value: &str,
) -> Result<Sanitized<ShellArg>, SecurityError> {
    sanitizer
        .sanitize(value)
        .map_err(|err: SanitizeError| SecurityError::Sanitization(err.to_string()))
}

pub(crate) fn looks_like_path(value: &str) -> bool {
    if value.is_empty() || value.starts_with('-') {
        return false;
    }

    value.starts_with('.')
        || value.starts_with('/')
        || value.contains('/')
        || value.contains(std::path::MAIN_SEPARATOR)
        || value.ends_with(".rs")
        || value.ends_with(".toml")
        || value.ends_with(".md")
}
