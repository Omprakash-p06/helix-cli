use helix_core::agent_core::routing::{
    HardwareCapabilities, ModelCapabilities, RoutingDecision, classifier::RoutingClassifier,
};
use helix_core::runtime::sidecar::first_ready;
mod support;
#[tokio::test]
async fn priority_disconnect_malformed_then_tool_only() -> anyhow::Result<()> {
    let mut tasks = tokio::task::JoinSet::new();
    const LIVE: &str = r#"{"data":[{"id":"local"}]}"#;
    let oktin = support::serve(&mut tasks, b"GET /v1/models", LIVE).await?;
    let magnitude = support::serve(&mut tasks, b"GET /v1/models", LIVE).await?;
    let llama = support::serve(&mut tasks, b"GET /v1/models", LIVE).await?;
    let chain = [oktin.as_str(), magnitude.as_str(), llama.as_str()];
    for expected in chain {
        assert_eq!(first_ready(&chain).await.as_deref(), Some(expected));
    }
    let exited = support::serve(&mut tasks, b"GET /v1/models", "").await?;
    let broken = support::serve(&mut tasks, b"GET /v1/models", "{").await?;
    let empty = support::serve(&mut tasks, b"GET /v1/models", r#"{"data":[]}"#).await?;
    let available = first_ready(&[&exited, &broken, &empty]).await.is_some();
    assert!(!available);
    while let Some(result) = tasks.join_next().await {
        result??;
    }
    let hw = HardwareCapabilities {
        vram_gb: 0.,
        ram_gb: 8.,
        cpu_cores: 4,
        has_gpu: false,
        backend: "cpu".into(),
    };
    let model = ModelCapabilities {
        model_id: String::new(),
        context_window: 0,
        function_calling: false,
        is_available: available,
    };
    let router = RoutingClassifier::new();
    assert!(matches!(
        router.classify("explain the repo", &hw, &model),
        RoutingDecision::ToolOnlyFallback { .. }
    ));
    assert!(matches!(
        router.classify("git status", &hw, &model),
        RoutingDecision::Deterministic { .. }
    ));
    Ok(())
}
