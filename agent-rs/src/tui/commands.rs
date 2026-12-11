use super::TuiAction;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandCategory {
    Navigation,
    Input,
    View,
    Session,
    Mode,
    Tool,
    Diagnostic,
}

#[derive(Debug, Clone)]
pub struct Command {
    pub id: String,
    pub name: String,
    pub description: String,
    pub example: String,
    pub shortcut: Option<String>,
    pub category: CommandCategory,
    /// If true, the command dispatches immediately (no arguments needed).
    pub immediate: bool,
}

pub fn default_commands() -> Vec<Command> {
    vec![
        Command {
            id: "help".into(),
            name: "/help".into(),
            description: "Display keyboard shortcuts and available commands".into(),
            example: "/help".into(),
            shortcut: Some("F1".into()),
            category: CommandCategory::Navigation,
            immediate: true,
        },
        Command {
            id: "clear".into(),
            name: "/clear".into(),
            description: "Wipe chat & context history entirely".into(),
            example: "/clear".into(),
            shortcut: None,
            category: CommandCategory::Session,
            immediate: true,
        },
        Command {
            id: "model".into(),
            name: "/model".into(),
            description: "Show or change the active model".into(),
            example: "/model llama3".into(),
            shortcut: None,
            category: CommandCategory::Session,
            immediate: false,
        },
        Command {
            id: "agent".into(),
            name: "/agent".into(),
            description: "Switch to agentic mode (tools enabled)".into(),
            example: "/agent".into(),
            shortcut: None,
            category: CommandCategory::Mode,
            immediate: true,
        },
        Command {
            id: "chat".into(),
            name: "/chat".into(),
            description: "Switch to chat mode (concise, no tools)".into(),
            example: "/chat".into(),
            shortcut: None,
            category: CommandCategory::Mode,
            immediate: true,
        },
        Command {
            id: "theme".into(),
            name: "/theme".into(),
            description: "Switch color theme".into(),
            example: "/theme nord".into(),
            shortcut: None,
            category: CommandCategory::View,
            immediate: false,
        },
        Command {
            id: "diagnose".into(),
            name: "/diagnose".into(),
            description: "Run cross-platform OS & system health checks".into(),
            example: "/diagnose".into(),
            shortcut: None,
            category: CommandCategory::Diagnostic,
            immediate: true,
        },
        Command {
            id: "repair".into(),
            name: "/repair".into(),
            description: "Run guided system diagnosis and repair flow".into(),
            example: "/repair".into(),
            shortcut: None,
            category: CommandCategory::Diagnostic,
            immediate: false,
        },
        Command {
            id: "status".into(),
            name: "/status".into(),
            description: "Show backend status, model, and hardware profile".into(),
            example: "/status".into(),
            shortcut: None,
            category: CommandCategory::Session,
            immediate: true,
        },
        Command {
            id: "context".into(),
            name: "/context".into(),
            description: "Inspect repository skeleton or symbol index".into(),
            example: "/context skeleton".into(),
            shortcut: None,
            category: CommandCategory::Session,
            immediate: false,
        },
        Command {
            id: "history".into(),
            name: "/history".into(),
            description: "View durable session memories and recent edits".into(),
            example: "/history".into(),
            shortcut: None,
            category: CommandCategory::Session,
            immediate: true,
        },
        Command {
            id: "research".into(),
            name: "/research".into(),
            description: "Gather external technical intelligence before coding".into(),
            example: "/research axum 0.7 breaking changes".into(),
            shortcut: None,
            category: CommandCategory::Tool,
            immediate: false,
        },
        Command {
            id: "tools".into(),
            name: "/tools".into(),
            description: "List registered deterministic tools".into(),
            example: "/tools".into(),
            shortcut: None,
            category: CommandCategory::Tool,
            immediate: true,
        },
        Command {
            id: "quit".into(),
            name: "/quit".into(),
            description: "Exit the application".into(),
            example: "/quit".into(),
            shortcut: Some("Ctrl+C×2".into()),
            category: CommandCategory::Session,
            immediate: true,
        },
    ]
}

pub fn execute_command(cmd: &Command) -> Option<TuiAction> {
    match cmd.id.as_str() {
        "help" => Some(TuiAction::ShowHelp),
        "clear" => Some(TuiAction::SystemCommand("/clear".into())),
        "agent" => Some(TuiAction::SystemCommand("/mode agentic".into())),
        "chat" => Some(TuiAction::SystemCommand("/mode chat".into())),
        "quit" => Some(TuiAction::Quit),
        "diagnose" => Some(TuiAction::SystemCommand("/diagnose".into())),
        "status" => Some(TuiAction::SystemCommand("/status".into())),
        "history" => Some(TuiAction::SystemCommand("/history".into())),
        "context" => Some(TuiAction::SystemCommand("/context".into())),
        "research" => Some(TuiAction::SystemCommand("/research".into())),
        "repair" => Some(TuiAction::SystemCommand("/repair".into())),
        "tools" => Some(TuiAction::SystemCommand("/tools".into())),
        _ => None,
    }
}

/// Filter commands by matching against id, name, description, or example text.
pub fn filter_commands(commands: &[Command], filter: &str) -> Vec<Command> {
    if filter.trim().is_empty() {
        return commands.to_vec();
    }

    let filter_lower = filter.to_lowercase();
    commands
        .iter()
        .filter(|c| {
            c.id.to_lowercase().contains(&filter_lower)
                || c.name.to_lowercase().contains(&filter_lower)
                || c.description.to_lowercase().contains(&filter_lower)
                || c.example.to_lowercase().contains(&filter_lower)
        })
        .cloned()
        .collect()
}

fn shortcut_matches(command: &Command, filter: &str) -> bool {
    if let Some(shortcut) = &command.shortcut {
        let shortcut = shortcut.to_lowercase();
        let filter = filter.to_lowercase();
        if shortcut.starts_with(&filter) || shortcut == filter {
            return true;
        }
    }
    false
}

pub fn match_partial(commands: &[Command], filter: &str) -> Option<Command> {
    let trimmed = filter.trim();
    if trimmed.is_empty() {
        return None;
    }

    commands
        .iter()
        .find(|command| {
            command
                .name
                .to_lowercase()
                .starts_with(&trimmed.to_lowercase())
                || command
                    .id
                    .to_lowercase()
                    .starts_with(&trimmed.to_lowercase())
                || shortcut_matches(command, trimmed)
        })
        .cloned()
}
