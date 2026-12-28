use super::*;
use helix_core::types::{PermissionRequest, PermissionRequester};

pub(super) struct GuiAutoApproved {
    pub tx: Sender,
    pub cancel: CancellationToken,
    pub already_approved: bool,
    pub snapshot_id: Option<String>,
}

#[async_trait::async_trait]
impl PermissionRequester for GuiAutoApproved {
    async fn request_permission(&self, request: PermissionRequest) -> PermissionResponse {
        if self.already_approved {
            return PermissionResponse::Allow;
        }
        let (response, rx) = oneshot::channel();
        let event = RuntimeUiEvent::ToolCallRequested(Request {
            name: request.tool_name,
            args: request.arguments,
            snapshot_id: self.snapshot_id.clone(),
            response,
            cancel: self.cancel.clone(),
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
