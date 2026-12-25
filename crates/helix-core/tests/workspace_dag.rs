use anyhow::Context;
use serde_json::Value;
use std::process::Command;

#[test]
fn workspace_boundaries() -> anyhow::Result<()> {
    let output = Command::new(env!("CARGO"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let meta: Value = serde_json::from_slice(&output.stdout)?;
    let packages = meta["packages"]
        .as_array()
        .context("missing workspace metadata")?;
    let defaults = meta["workspace_default_members"]
        .as_array()
        .context("missing workspace metadata")?;
    for name in ["helix-core", "helix-cli", "helix-gui"] {
        let package = packages
            .iter()
            .find(|p| p["name"] == name)
            .context("missing workspace metadata")?;
        assert_eq!(defaults.contains(&package["id"]), name != "helix-gui");
        for dep in package["dependencies"]
            .as_array()
            .context("missing workspace metadata")?
        {
            let target = dep["name"].as_str().context("missing workspace metadata")?;
            assert!(
                !matches!(
                    (name, target),
                    ("helix-core", "helix-cli" | "helix-gui") | ("helix-cli", "helix-gui")
                ),
                "{name} -> {target}"
            );
        }
    }
    Ok(())
}
