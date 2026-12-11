use super::*;

#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RunTerminalCommandInput {
    pub command: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfirmationPolicy {
    Required,
    Bypassed,
}

pub(super) struct RunTerminalCommandTool;
impl Tool for RunTerminalCommandTool {
    fn name(&self) -> String {
        "run_terminal_command".into()
    }
    fn description(&self) -> String {
        "Executes a shell command on the local system.".into()
    }
    fn schema(&self) -> Value {
        schemars::schema_for!(RunTerminalCommandInput).into()
    }
    fn execute(
        &self,
        args: Value,
        dangerous_commands: &[String],
        require_confirmation: bool,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<RunTerminalCommandInput>(args) {
            Ok(input) => execute_run_terminal_command(
                input,
                dangerous_commands,
                if require_confirmation {
                    ConfirmationPolicy::Required
                } else {
                    ConfirmationPolicy::Bypassed
                },
                _ctx,
            ),
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {}", e),
            },
        }
    }
}
fn execute_run_terminal_command(
    input: RunTerminalCommandInput,
    dangerous_commands: &[String],
    confirmation: ConfirmationPolicy,
    _policy_context: &PolicyContext,
) -> ToolResult {
    let cmd = input.command;
    if let Some(reason) = blocked_command_reason(&cmd) {
        println!("⚠️  COMMAND BLOCKED: {}", cmd);
        return ToolResult {
            success: false,
            output: format!(
                "COMMAND BLOCKED: {} — This is a non-bypassable security measure ({})",
                cmd, reason
            ),
        };
    }

    let is_dangerous = dangerous_commands
        .iter()
        .any(|bad| command_matches_block_pattern(&cmd, bad));

    if is_dangerous && confirmation == ConfirmationPolicy::Required {
        println!("⚠️  DANGEROUS COMMAND BLOCKED: {}", cmd);
        return ToolResult {
            success: false,
            output: format!(
                "Execution Blocked: '{}' is flagged as a dangerous command. Denied.",
                cmd
            ),
        };
    }

    println!("$ {}", cmd);
    let mut process = if cfg!(target_os = "windows") {
        let mut p = Command::new("cmd");
        p.arg("/C").arg(&cmd);
        p
    } else {
        let mut p = Command::new("sh");
        p.arg("-c").arg(&cmd);
        p
    };
    let output = process.current_dir(get_allowed_dir()).output();

    match output {
        Ok(out) => {
            let exit_code = out.status.code().unwrap_or(-1);
            let success = out.status.success();
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);

            let mut raw = String::new();
            if !success {
                raw.push_str(&format!("[COMMAND FAILED, exit code {}]\n", exit_code));
            }
            if !stdout.is_empty() {
                raw.push_str(&format!("STDOUT:\n{}\n", stdout));
            }
            if !stderr.is_empty() {
                raw.push_str(&format!("STDERR:\n{}\n", stderr));
            }
            if raw.is_empty() {
                raw = "Command executed successfully with no output.".to_string();
            }

            let result = tail_truncate(&raw, CMD_OUTPUT_MAX_CHARS);
            ToolResult {
                success,
                output: result,
            }
        }
        Err(e) => ToolResult {
            success: false,
            output: format!("Failed to spawn process: {}", e),
        },
    }
}
