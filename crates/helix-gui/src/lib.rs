#![forbid(unsafe_code)]
mod branding;
pub mod bridge;
mod jobs;
pub mod kernel;
mod persist;
pub mod state;
mod state_models;
pub mod theme;
mod tick;
use crate::{
    bridge::research::WebMode,
    jobs::{Event, Jobs},
    kernel::{
        commands::CommandRegistry,
        overlays::OverlayStack,
        scheduler::LifecycleScheduler,
        slots::{Slot, StateSlots},
    },
    state::*,
};
use rune::{AppSpec, KeyEvent, Tracked, Tx};
use std::sync::Arc;
pub struct App {
    panes: Tracked<Panes>,
    session: Tracked<Session>,
    repo: Tracked<Arc<WorkspaceRepo>>,
    inspector: Tracked<Inspector>,
    filters: Tracked<Filters>,
    overlays: Tracked<OverlayStack>,
    status: Tracked<RuntimeStatus>,
    web: Tracked<WebMode>,
    model: Tracked<String>,
    endpoint: String,
    slots: StateSlots,
    catalog: Slot<Models>,
    jobs: Option<Jobs>,
    branding: Option<branding::Branding>,
    pending: Vec<Event>,
    derived: tick::Derived,
    save: persist::Debounce,
}
impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App").finish_non_exhaustive()
    }
}
impl App {
    fn new() -> Self {
        let mut slots = StateSlots::default();
        let catalog = slots.insert(Models::default());
        Self {
            slots,
            catalog,
            panes: Tracked::new(Panes::default()),
            session: Tracked::new(Session {
                threads: vec![Thread::default()],
                ..Default::default()
            }),
            repo: Tracked::new(Arc::new(WorkspaceRepo::default())),
            inspector: Tracked::new(Inspector::default()),
            filters: Tracked::new(Filters::default()),
            overlays: Tracked::new(OverlayStack::default()),
            status: Tracked::new(RuntimeStatus::Offline),
            web: Tracked::new(WebMode::Off),
            model: Tracked::new("local".into()),
            endpoint: String::new(),
            jobs: None,
            branding: None,
            pending: vec![],
            derived: Default::default(),
            save: Default::default(),
        }
    }
    pub fn models(&self) -> Option<&Models> {
        self.slots.get(&self.catalog).map(|v| &**v)
    }
    pub fn filters(&self) -> &Filters {
        &self.filters
    }
    fn setup(&mut self, w: rune::Waker) {
        self.branding = Some(branding::Branding::load(w.clone()));
        if std::env::args()
            .any(|v| matches!(v.as_str(), "--scene" | "--tree" | "--snap" | "--script"))
        {
            return;
        }
        *self.panes = persist::read();
        self.filters.draft = rune::TextEdit::new(self.panes.draft.to_owned());
        self.save.version = Tracked::version(&self.panes);
        let root = std::env::args_os()
            .nth(1)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| std::env::current_dir().ok());
        if let Some(path) = root {
            Arc::make_mut(&mut self.repo).root = path.clone();
            let gate = STARTUP_GATE.get_or_init(|| Arc::new(jobs::StartupGate::default()));
            match Jobs::new(w, path, Arc::clone(gate)) {
                Ok(j) => self.jobs = Some(j),
                Err(e) => self.session.error = e.to_string(),
            }
        }
    }
}
static STARTUP_GATE: std::sync::OnceLock<Arc<jobs::StartupGate>> = std::sync::OnceLock::new();
mod scenes;
mod views;
use views::view;
fn on_key(s: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(a) = CommandRegistry::key(key) else {
        return false;
    };
    use kernel::commands::Action;
    if s.overlays.top().is_some()
        && !matches!(
            a,
            Action::Escape
                | Action::Palette
                | Action::Models
                | Action::Hardware
                | Action::Offload
                | Action::Help
                | Action::Abort
        )
    {
        return false;
    }
    s.command(a, tx)
}
static PIPE: std::sync::OnceLock<LifecycleScheduler<App>> = std::sync::OnceLock::new();
pub fn run_native() -> Result<(), String> {
    let pipeline = tick::build()?;
    if !CommandRegistry::validate() {
        return Err("Duplicate command".into());
    }
    PIPE.set(pipeline)
        .map_err(|_| "Lifecycle already initialized".to_string())?;
    branding::install_app_icon()?;
    let spec = AppSpec {
        fonts: &[],
        families: ("Inter", "IBM Plex Mono"),
        scenes: scenes::SCENES,
        setup: Some(App::setup),
        poll: Some(tick::poll),
        on_key: Some(on_key),
        ..AppSpec::new("Helix", (1280., 800.), App::new, view)
    };
    let gate = Arc::clone(STARTUP_GATE.get_or_init(|| Arc::new(jobs::StartupGate::default())));
    rune::App::new(spec)
        .ambient_fps(60.)
        .unfocused_fps(30.)
        .on_ready(move |_| gate.mark_ready())
        .run();
    Ok(())
}
