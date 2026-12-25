use super::*;

#[tokio::test]
async fn coalescer_flushes_before_phase_changes_and_finalization() {
    let (tx, rx) = mpsc::channel(8);
    let (out, mut events) = mpsc::channel(8);
    for event in [
        ThinkingDelta("a".into()),
        ThinkingDelta("b".into()),
        TokenDelta("c".into()),
        TokenDelta("d".into()),
        TurnFinalized(Ok(())),
    ] {
        assert!(tx.try_send(event).is_ok());
    }
    drop(tx);
    coalesce(rx, out).await;
    assert!(matches!(events.recv().await,Some(ThinkingDelta(t)) if t=="ab"));
    assert!(matches!(events.recv().await,Some(TokenDelta(t)) if t=="cd"));
    assert!(matches!(events.recv().await, Some(TurnFinalized(Ok(())))));
    assert!(events.recv().await.is_none());
}

#[tokio::test]
async fn cancelling_a_pending_card_fails_closed() {
    let (tx, mut events) = mpsc::channel(1);
    let cancel = CancellationToken::new();
    let requester = approval::GuiPermission {
        tx,
        cancel: cancel.clone(),
    };
    let pending = requester.request_permission(PermissionRequest {
        tool_name: "read_file".into(),
        arguments: json!({"absolutePath":"Cargo.toml"}),
        reason: "Workspace read".into(),
    });
    let (decision, card) = tokio::join!(pending, async {
        let card = events.recv().await;
        cancel.cancel();
        card
    });
    assert_eq!(decision, PermissionResponse::Deny);
    assert!(matches!(card,Some(ToolCallRequested(req)) if req.response.is_closed()));
}
