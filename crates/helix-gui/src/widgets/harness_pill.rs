use crate::{
    panels::chat::{ChatPanel, Tray},
    widgets::button,
};
use gpui_kit::{component::popover::Popover, *};
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub enum HarnessAdapter {
    #[default]
    Native,
    Aider,
    OpenCode,
    Codex,
}
impl HarnessAdapter {
    pub fn name(self) -> &'static str {
        match self {
            Self::Native => "Helix Native",
            Self::Aider => "Aider",
            Self::OpenCode => "OpenCode",
            Self::Codex => "Codex",
        }
    }
    pub fn executable(self) -> Option<std::path::PathBuf> {
        if self == Self::Native {
            return None;
        }
        let path = helix_core::model_hub::catalog::data_dir()
            .join("harnesses")
            .join(self.name().to_lowercase());
        path.is_file().then_some(path)
    }
}
pub(crate) fn pill(chat: &ChatPanel, cx: &mut Context<ChatPanel>) -> impl IntoElement {
    let owner = cx.weak_entity();
    Popover::new("harness-menu")
        .trigger(button("harness", format!("{} ▾", chat.harness.name())))
        .open(chat.tray == Some(Tray::Harness))
        .on_open_change(cx.listener(|this, open: &bool, w, cx| {
            this.set_tray(open.then_some(Tray::Harness), w, cx)
        }))
        .content(move |_, _, _| {
            let mut row = div().flex().flex_col().gap_1().p_2();
            for adapter in [
                HarnessAdapter::Native,
                HarnessAdapter::Aider,
                HarnessAdapter::OpenCode,
                HarnessAdapter::Codex,
            ] {
                let installed = adapter == HarnessAdapter::Native || adapter.executable().is_some();
                let owner = owner.clone();
                row = row.child(
                    button(
                        adapter.name(),
                        format!("{} {}", if installed { "●" } else { "○" }, adapter.name()),
                    )
                    .tooltip(if installed {
                        "Use harness"
                    } else {
                        "Install in the Helix harnesses directory"
                    })
                    .on_click(move |_, w, cx| {
                        if let Some(chat) = owner.upgrade() {
                            chat.update(cx, |s, cx| {
                                if installed {
                                    s.harness = adapter
                                } else {
                                    s.status = format!("{} is not installed", adapter.name())
                                }
                                s.set_tray(None, w, cx)
                            })
                        }
                    }),
                )
            }
            row
        })
}
impl HarnessAdapter {
    pub(crate) async fn submit(
        self,
        endpoint: &str,
        model: &str,
        messages: &[serde_json::Value],
        tx: &tokio::sync::mpsc::Sender<crate::bridge::RuntimeUiEvent>,
    ) -> Result<(), String> {
        use std::process::Stdio;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let executable = self.executable().ok_or("Harness unavailable")?;
        let mut child = tokio::process::Command::new(executable)
            .arg("--helix-stdio")
            .env("OPENAI_BASE_URL", format!("{endpoint}/v1"))
            .env("HELIX_RUNTIME_URL", endpoint)
            .env("HELIX_MODEL_NAME", model)
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let input =
            serde_json::json!({"endpoint":endpoint,"model":model,"messages":messages,"tools":[]});
        child
            .stdin
            .take()
            .ok_or("Missing harness input")?
            .write_all(format!("{input}\n").as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        let mut lines =
            BufReader::new(child.stdout.take().ok_or("Missing harness output")?).lines();
        while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
            tx.send(crate::bridge::RuntimeUiEvent::TokenDelta(format!(
                "{line}\n"
            )))
            .await
            .map_err(|e| e.to_string())?;
        }
        if child.wait().await.map_err(|e| e.to_string())?.success() {
            Ok(())
        } else {
            Err(format!("{} failed", self.name()))
        }
    }
}
