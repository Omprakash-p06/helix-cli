use super::*;
use std::fs;

const READ_FILE_MAX_CHARS: usize = 12_000;

#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ReadFileInput {
    pub absolute_path: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WriteFileInput {
    pub absolute_path: String,
    pub content: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AppendFileInput {
    pub absolute_path: String,
    pub content: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ListDirectoryInput {
    pub absolute_path: String,
}
pub(super) struct ReadFileTool;
impl Tool for ReadFileTool {
    fn name(&self) -> String {
        "read_file".into()
    }
    fn description(&self) -> String {
        "Call when the user asks to inspect or read a file in the workspace. Example: {\"absolutePath\": \"Cargo.toml\"}.".into()
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "absolutePath": {
                    "type": "string",
                    "description": "Path to the file to read."
                }
            },
            "required": ["absolutePath"],
            "additionalProperties": false
        })
    }
    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: crate::tools::ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<ReadFileInput>(args) {
            Ok(input) => execute_read_file(input),
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {}", e),
            },
        }
    }
}

pub(super) struct WriteFileTool;
impl Tool for WriteFileTool {
    fn name(&self) -> String {
        "write_file".into()
    }
    fn description(&self) -> String {
        "Call when the user asks to create or overwrite a file in the workspace. Example: {\"absolutePath\": \"notes.md\", \"content\": \"hello\"}.".into()
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "absolutePath": {
                    "type": "string",
                    "description": "Path to the file to write."
                },
                "content": {
                    "type": "string",
                    "description": "Full text content to write."
                }
            },
            "required": ["absolutePath", "content"],
            "additionalProperties": false
        })
    }
    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: crate::tools::ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<WriteFileInput>(args) {
            Ok(input) => execute_write_file(input),
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {}", e),
            },
        }
    }
}

pub(super) struct AppendFileTool;
impl Tool for AppendFileTool {
    fn name(&self) -> String {
        "append_file".into()
    }
    fn description(&self) -> String {
        "Appends content to a file at the specified absolute path.".into()
    }
    fn schema(&self) -> Value {
        schemars::schema_for!(AppendFileInput).into()
    }
    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: crate::tools::ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<AppendFileInput>(args) {
            Ok(input) => execute_append_file(input),
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {}", e),
            },
        }
    }
}

pub(super) struct ListDirectoryTool;
impl Tool for ListDirectoryTool {
    fn name(&self) -> String {
        "list_directory".into()
    }
    fn description(&self) -> String {
        "Lists the contents of a directory.".into()
    }
    fn schema(&self) -> Value {
        schemars::schema_for!(ListDirectoryInput).into()
    }
    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: crate::tools::ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<ListDirectoryInput>(args) {
            Ok(input) => execute_list_directory(input),
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {}", e),
            },
        }
    }
}

fn execute_read_file(input: ReadFileInput) -> ToolResult {
    let resolved_path = match enforce_sandbox(&input.absolute_path) {
        Ok(p) => p,
        Err(e) => {
            return ToolResult {
                success: false,
                output: e,
            };
        }
    };

    println!("Reading: {}", resolved_path.display());
    match fs::read_to_string(&resolved_path) {
        Ok(content) => {
            let chars: Vec<char> = content.chars().collect();
            if chars.len() > READ_FILE_MAX_CHARS {
                let truncated: String = chars[..READ_FILE_MAX_CHARS].iter().collect();
                let output = format!(
                    "{}\n\n[Rust Orchestrator] File truncated at {READ_FILE_MAX_CHARS} chars ({} total). Use search_codebase or a targeted read for deeper context.",
                    truncated,
                    chars.len()
                );
                ToolResult {
                    success: true,
                    output,
                }
            } else {
                ToolResult {
                    success: true,
                    output: content,
                }
            }
        }
        Err(e) => ToolResult {
            success: false,
            output: format!("Error reading file: {}", e),
        },
    }
}

fn execute_write_file(input: WriteFileInput) -> ToolResult {
    let resolved_path = match enforce_sandbox(&input.absolute_path) {
        Ok(p) => p,
        Err(e) => {
            return ToolResult {
                success: false,
                output: e,
            };
        }
    };

    println!("Writing: {}", resolved_path.display());
    if let Some(parent) = resolved_path.parent()
        && let Err(e) = fs::create_dir_all(parent)
    {
        return ToolResult {
            success: false,
            output: format!("Failed to create parent directories: {}", e),
        };
    }

    match fs::write(&resolved_path, input.content) {
        Ok(_) => ToolResult {
            success: true,
            output: format!("Successfully wrote to {}", resolved_path.display()),
        },
        Err(e) => ToolResult {
            success: false,
            output: format!("Error writing file: {}", e),
        },
    }
}

fn execute_append_file(input: AppendFileInput) -> ToolResult {
    let resolved_path = match enforce_sandbox(&input.absolute_path) {
        Ok(p) => p,
        Err(e) => {
            return ToolResult {
                success: false,
                output: e,
            };
        }
    };

    println!("Appending to: {}", resolved_path.display());
    if let Some(parent) = resolved_path.parent()
        && let Err(e) = fs::create_dir_all(parent)
    {
        return ToolResult {
            success: false,
            output: format!("Failed to create parent directories: {}", e),
        };
    }

    use std::io::Write;
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&resolved_path)
    {
        Ok(mut file) => match file.write_all(input.content.as_bytes()) {
            Ok(_) => ToolResult {
                success: true,
                output: format!("Successfully appended to {}", resolved_path.display()),
            },
            Err(e) => ToolResult {
                success: false,
                output: format!("Error appending to file: {}", e),
            },
        },
        Err(e) => ToolResult {
            success: false,
            output: format!("Error opening file for append: {}", e),
        },
    }
}

fn execute_list_directory(input: ListDirectoryInput) -> ToolResult {
    let resolved_path = match enforce_sandbox(&input.absolute_path) {
        Ok(p) => p,
        Err(e) => {
            return ToolResult {
                success: false,
                output: e,
            };
        }
    };

    if !resolved_path.is_dir() {
        return ToolResult {
            success: false,
            output: format!("'{}' is not a directory.", resolved_path.display()),
        };
    }

    println!("Listing: {}", resolved_path.display());
    let mut lines: Vec<String> = vec![format!("📁 {}/", resolved_path.display())];

    fn walk(dir: &Path, prefix: &str, depth: usize, lines: &mut Vec<String>) {
        if depth > 2 {
            return;
        }
        let Ok(mut entries) = fs::read_dir(dir) else {
            return;
        };
        let mut entries_vec: Vec<_> = entries.by_ref().flatten().collect();
        entries_vec.sort_by_key(|e| e.file_name());

        for entry in entries_vec {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            // Skip hidden dirs and build artifacts
            if name.starts_with('.') || name == "target" || name == "__pycache__" {
                continue;
            }

            if path.is_dir() {
                lines.push(format!("{prefix}├── 📁 {name}/"));
                walk(&path, &format!("{prefix}│   "), depth + 1, lines);
            } else {
                let size = path.metadata().map(|m| m.len()).unwrap_or(0);
                let size_str = if size > 1024 * 1024 {
                    let tenths = size.saturating_mul(10) / 1_048_576;
                    format!("{}.{}MB", tenths / 10, tenths % 10)
                } else if size > 1024 {
                    let tenths = size.saturating_mul(10) / 1024;
                    format!("{}.{}KB", tenths / 10, tenths % 10)
                } else {
                    format!("{size}B")
                };
                lines.push(format!("{prefix}├── 📄 {name} ({size_str})"));
            }
        }
    }

    walk(&resolved_path, "", 0, &mut lines);
    ToolResult {
        success: true,
        output: lines.join("\n"),
    }
}
