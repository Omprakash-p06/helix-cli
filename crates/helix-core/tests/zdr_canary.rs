use anyhow::Context;
use helix_core::{
    context::{ContextEngine, ContextQuery},
    runtime::{client::send_with_retry, sidecar::detect_existing_endpoint},
};
use std::{net::TcpListener, process::Command};

#[test]
fn no_http_even_through_proxy() -> anyhow::Result<()> {
    let trap = TcpListener::bind("127.0.0.1:0")?;
    trap.set_nonblocking(true)?;
    let url = format!("http://{}", trap.local_addr()?);
    for flag in ["HELIX_OFFLINE", "HELIX_ZDR"] {
        let child = Command::new(std::env::current_exe()?)
            .args(["--exact", "local_paths"])
            .env(flag, "1")
            .env("HELIX_RUNTIME_URL", &url)
            .env("CANARY_PROXY", &url)
            .status()?;
        assert!(child.success());
        assert_eq!(
            trap.accept().err().context("outbound connection")?.kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    Ok(())
}

#[tokio::test]
async fn local_paths() -> anyhow::Result<()> {
    let Ok(proxy) = std::env::var("CANARY_PROXY") else {
        return Ok(());
    };
    let client = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all(proxy)?)
        .timeout(std::time::Duration::from_secs(1))
        .build()?;
    assert!(detect_existing_endpoint().await.is_none());
    let error = send_with_retry(
        &client,
        "https://external.invalid",
        &serde_json::json!({}),
        1,
    )
    .await
    .err()
    .context("expected offline refusal")?;
    assert!(error.to_string().contains("offline policy"));
    let dir = tempfile::tempdir()?;
    let workspace = dir.path().join("src");
    std::fs::create_dir(&workspace)?;
    std::fs::write(workspace.join("lib.rs"), "pub fn local_canary() {}")?;
    let mut engine = ContextEngine::new(dir.path().join("index.db"), workspace)?;
    engine.initialize()?;
    assert!(engine.web_research.is_none());
    assert!(engine.build_repo_skeleton(1024).contains("local_canary"));
    let query = ContextQuery {
        query: "local_canary".into(),
        ..ContextQuery::default()
    };
    assert!(engine.build_context(&query)?.contains("local_canary"));
    assert!(
        helix_core::model_hub::spec_reader::fetch_orchestration_spec_at(
            "https://external.invalid",
            &client,
            "org/model",
            None
        )
        .await
        .is_err()
    );
    Ok(())
}
