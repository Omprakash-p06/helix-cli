use rune::Tx;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    ModelTray,
    TelemetryPopover,
    OffloadPopover,
    CommandPalette,
    ShortcutsSheet,
}
impl Overlay {
    pub fn focus(self) -> &'static str {
        match self {
            Self::ModelTray => "filter",
            Self::CommandPalette => "commands",
            Self::TelemetryPopover => "telemetry",
            Self::OffloadPopover => "offload",
            Self::ShortcutsSheet => "shortcuts",
        }
    }
}
#[derive(Default, Debug)]
pub struct OverlayStack(pub Vec<(Overlay, String)>);
impl OverlayStack {
    pub fn top(&self) -> Option<Overlay> {
        self.0.last().map(|v| v.0)
    }
    pub fn pop(&mut self, tx: &mut Tx) -> bool {
        if let Some((_, focus)) = self.0.pop() {
            tx.focus_when_shown(focus, false);
            true
        } else {
            false
        }
    }
    pub fn toggle(&mut self, o: Overlay, tx: &mut Tx) {
        if self.top() == Some(o) {
            self.pop(tx);
            return;
        }
        if let Some(index) = self.0.iter().position(|v| v.0 == o) {
            self.0.truncate(index + 1)
        } else {
            self.0
                .push((o, tx.focused().unwrap_or("composer").to_owned()))
        }
        tx.focus_when_shown(o.focus(), false)
    }
}
