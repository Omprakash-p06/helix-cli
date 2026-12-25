use super::*;
pub(super) struct GuiPermission {
    pub tx: Sender,
    pub cancel: CancellationToken,
}
#[async_trait::async_trait]
impl PermissionRequester for GuiPermission {
    async fn request_permission(&self, request: PermissionRequest) -> PermissionResponse {
        let (response, rx) = oneshot::channel();
        let event = RuntimeUiEvent::ToolCallRequested(Request {
            name: request.tool_name,
            args: request.arguments,
            response,
            cancel: self.cancel.clone(),
            snapshot: None,
        });
        tokio::select! {
            biased;
            () = self.cancel.cancelled() => PermissionResponse::Deny,
            decision = async {
                if self.tx.send(event).await.is_err() {
                    return PermissionResponse::Deny;
                }
                rx.await.unwrap_or(PermissionResponse::Deny)
            } => decision,
        }
    }
}
