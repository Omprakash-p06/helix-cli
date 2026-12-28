use crate::state::Panes;
use std::{path::PathBuf, time::Duration};
fn path() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(|p| PathBuf::from(p).join(".local/share/helix/gui_state.json"))
}
pub fn read() -> Panes {
    path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|v| serde_json::from_slice(&v).ok())
        .unwrap_or_default()
}
pub fn write(p: &Panes) -> std::io::Result<()> {
    if let Some(path) = path()
        && let Some(dir) = path.parent()
    {
        std::fs::create_dir_all(dir)?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(p)?)?;
        std::fs::rename(tmp, path)?;
    }
    Ok(())
}
#[derive(Default)]
pub struct Debounce {
    pub version: u64,
    pub due: Option<f64>,
    pub now: f64,
}
pub const DELAY: Duration = Duration::from_millis(350);
