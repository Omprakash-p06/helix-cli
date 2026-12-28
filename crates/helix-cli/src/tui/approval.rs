use helix_core::security::policy::blocked_command_reason;
use helix_core::types::{PermissionRequest, PermissionRequester, PermissionResponse};
use std::io::{self, IsTerminal, Write};
use tokio::task;

#[derive(Debug)]
pub struct TerminalPermissionRequester;

#[async_trait::async_trait]
impl PermissionRequester for TerminalPermissionRequester {
    async fn request_permission(&self, request: PermissionRequest) -> PermissionResponse {
        if request.tool_name == "run_terminal_command"
            && let Some(command) = request
                .arguments
                .get("command")
                .and_then(|value| value.as_str())
            && let Some(reason) = blocked_command_reason(command)
        {
            eprintln!("COMMAND BLOCKED: {} ({})", command, reason);
            return PermissionResponse::Deny;
        }

        let prompt = format!(
            "Tool '{}' wants to execute with arguments:\n{}\nReason: {}\nAllow execution?",
            request.tool_name,
            serde_json::to_string_pretty(&request.arguments)
                .unwrap_or_else(|_| "Error serializing arguments".to_string()),
            request.reason
        );

        let res = task::spawn_blocking(move || -> io::Result<bool> {
            if !io::stdin().is_terminal() {
                return Ok(false);
            }
            eprint!("{prompt} [y/N] ");
            io::stderr().flush()?;
            let mut answer = String::new();
            io::stdin().read_line(&mut answer)?;
            Ok(matches!(
                answer.trim().to_ascii_lowercase().as_str(),
                "y" | "yes"
            ))
        })
        .await;

        match res {
            Ok(Ok(true)) => PermissionResponse::Allow,
            _ => PermissionResponse::Deny,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mockall::mock;
    use mockall::predicate;

    mock! {
        pub Requester {}
        #[async_trait::async_trait]
        impl PermissionRequester for Requester {
            async fn request_permission(&self, request: PermissionRequest) -> PermissionResponse;
        }
    }

    #[tokio::test]
    async fn test_permission_requester_mock() {
        let mut mock = MockRequester::new();
        let request = PermissionRequest {
            tool_name: "test_tool".to_string(),
            arguments: serde_json::json!({"arg1": "val1"}),
            reason: "testing".to_string(),
        };

        let request_clone = request.clone();
        mock.expect_request_permission()
            .with(predicate::eq(request_clone))
            .times(1)
            .returning(|_| PermissionResponse::Allow);

        let response = mock.request_permission(request).await;
        assert_eq!(response, PermissionResponse::Allow);
    }
}
