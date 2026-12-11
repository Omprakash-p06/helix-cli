//! §9: the `gix` reviewer emits structured comments for a multi-hunk diff.

use std::path::Path;
use std::process::Command;

use helix_core::agent_core::git_reviewer::{Severity, review_diff};

#[expect(
    clippy::expect_used,
    reason = "Test fixture setup must fail loudly when git is unavailable"
)]
fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git must be installed for the reviewer fixture");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[expect(
    clippy::expect_used,
    reason = "Test fixture writes must succeed in a fresh temp directory"
)]
fn write(dir: &Path, name: &str, contents: &str) {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("fixture directories must be creatable");
    }
    std::fs::write(path, contents).expect("fixture files must be writable");
}

#[test]
fn git_reviewer_flags_unsafe_lines_in_multi_hunk_diff() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "reviewer@example.com"]);
    git(root, &["config", "user.name", "Helix Reviewer"]);
    git(root, &["config", "commit.gpgsign", "false"]);

    let base_lines: Vec<String> = (1..=30).map(|n| format!("fn filler_{n}() {{}}")).collect();
    write(root, "src/app.rs", &format!("{}\n", base_lines.join("\n")));
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "base"]);

    let mut head_lines = base_lines;
    head_lines[4] = "    let parsed = response().unwrap();".to_string();
    head_lines[19] = "    const TOKEN: &str = \"ghp_exampletokenvalue\";".to_string();
    head_lines[27] = "    let total = 1 + 1;".to_string();
    write(root, "src/app.rs", &format!("{}\n", head_lines.join("\n")));
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "head"]);

    let comments = review_diff(root, "HEAD~1", "HEAD").expect("review must succeed");

    let panics: Vec<_> = comments
        .iter()
        .filter(|comment| comment.message.contains("Panic on error path"))
        .collect();
    assert_eq!(
        panics.len(),
        1,
        "one `.unwrap()` finding expected: {comments:?}"
    );
    assert_eq!(panics[0].file, "src/app.rs");
    assert_eq!(panics[0].line, 5);
    assert_eq!(panics[0].severity, Severity::Error);

    let secrets: Vec<_> = comments
        .iter()
        .filter(|comment| comment.message.contains("Hardcoded"))
        .collect();
    assert_eq!(
        secrets.len(),
        1,
        "one secret finding expected: {comments:?}"
    );
    assert_eq!(secrets[0].line, 20);
    assert!(
        comments.iter().all(|comment| comment.line != 28),
        "benign lines must not be reported"
    );
}
