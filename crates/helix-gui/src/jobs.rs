use crate::{
    App,
    bridge::{self, RuntimeUiEvent, ToolsMode, Turn},
    state::*,
};
use helix_core::{
    context::workspace::*,
    model_hub::{
        DownloadProgress, DownloadRequest, LocalServerModel, ModelCatalog, discover_local_models,
        download_model,
        governor::HardwareGovernor,
        inventory::{self, ModelRow},
        revalidate_if_stale,
    },
    runtime::{self, LlamaServer},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    runtime::Runtime,
    sync::{Notify, mpsc},
};
use tokio_util::sync::CancellationToken;

/// One-shot startup gate fired by Rune's `on_ready` callback after Frame 0 paints.
#[derive(Default)]
pub struct StartupGate {
    ready: AtomicBool,
    notify: Notify,
}

impl StartupGate {
    pub fn mark_ready(&self) {
        self.ready.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }

    pub async fn wait(&self) {
        if self.ready.load(Ordering::Acquire) {
            return;
        }
        let notified = self.notify.notified();
        if self.ready.load(Ordering::Acquire) {
            return;
        }
        drop(tokio::time::timeout(Duration::from_millis(300), notified).await);
    }
}
pub enum Event {
    Chat(RuntimeUiEvent),
    Probe(HardwareGovernor, Vec<String>, Vec<LocalServerModel>),
    Repo(WorkspaceRepo),
    Catalog(Vec<ModelRow>, Option<String>),
    RemoteSearch(u64, Result<Vec<ModelRow>, String>),
    PullProgress(DownloadProgress),
    Pulled(String, Vec<ModelRow>, Option<String>),
    Opened(String, Result<Document, String>),
    Started(String, LlamaServer),
    Failure(String),
    SavedError(String),
}
#[derive(Clone)]
pub struct Bus(mpsc::Sender<Event>, rune::Waker);
impl Bus {
    pub async fn send(&self, e: Event) {
        if self.0.send(e).await.is_ok() {
            (self.1)()
        }
    }
}
pub struct Jobs {
    pub rt: Runtime,
    pub rx: mpsc::Receiver<Event>,
    pub bus: Bus,
    pub server: Option<LlamaServer>,
}
impl Jobs {
    pub fn new(
        wake: rune::Waker,
        root: PathBuf,
        startup: Arc<StartupGate>,
    ) -> std::io::Result<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let (tx, rx) = mpsc::channel(256);
        let bus = Bus(tx, wake);
        let probes = bus.clone();
        let probe_gate = Arc::clone(&startup);
        rt.spawn(async move {
            probe_gate.wait().await;
            loop {
                let (hw, mut urls, local_models) = tokio::join!(
                    tokio::task::spawn_blocking(HardwareGovernor::probe),
                    runtime::sidecar::live_endpoints(),
                    discover_local_models()
                );
                if std::env::var_os("HELIX_RUNTIME_URL").is_some()
                    && let Some(url) = runtime::detect_existing_endpoint().await
                    && !urls.contains(&url)
                {
                    urls.insert(0, url)
                }
                if let Ok(hw) = hw {
                    probes.send(Event::Probe(hw, urls, local_models)).await
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
        let swr_bus = bus.clone();
        let swr_gate = Arc::clone(&startup);
        rt.spawn(async move {
            swr_gate.wait().await;
            if helix_core::network::offline() {
                return;
            }
            if let Ok(Ok(db)) = tokio::task::spawn_blocking(ModelCatalog::open).await
                && let Ok(true) = revalidate_if_stale(&db).await
            {
                drop(db);
                if let Ok(Ok((rows, label))) = tokio::task::spawn_blocking(catalog).await {
                    swr_bus.send(Event::Catalog(rows, label)).await;
                }
            }
        });
        let files = bus.clone();
        rt.spawn(async move {
            startup.wait().await;
            loop {
                let path = root.clone();
                let scan = tokio::task::spawn_blocking(move || scan_workspace_repo(path)).await;
                match scan {
                    Ok(Ok(repo)) => files.send(Event::Repo(repo)).await,
                    Ok(Err(e)) => files.send(Event::SavedError(e.to_string())).await,
                    Err(_) => break,
                }
                tokio::time::sleep(Duration::from_secs(8)).await;
            }
        });
        Ok(Self {
            rt,
            rx,
            bus,
            server: None,
        })
    }

    /// Trigger an immediate background rescan of repository diff/files state.
    pub fn refresh_repo(&self, root: PathBuf) {
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let scan = tokio::task::spawn_blocking(move || scan_workspace_repo(root)).await;
            if let Ok(Ok(repo)) = scan {
                bus.send(Event::Repo(repo)).await;
            }
        });
    }
}

fn scan_workspace_repo(path: PathBuf) -> std::io::Result<WorkspaceRepo> {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let branch = detect_branch(&path);
    let changes = collect_changed_files(&path);
    let files = scan_repo_files(&path, &path, &mut 20000)?;
    Ok(WorkspaceRepo {
        name,
        root: path,
        branch,
        changes,
        files,
        ..Default::default()
    })
}
fn catalog() -> Result<(Vec<ModelRow>, Option<String>), String> {
    let label = {
        let db = ModelCatalog::open().map_err(|e| e.to_string())?;
        db.ensure_seed_current().map_err(|e| e.to_string())?;
        db.last_synced_age_label()
    };
    inventory::load().map(|rows| (rows, label))
}
async fn fetch(row: ModelRow, bus: Bus, cancel: CancellationToken) -> Result<Event, String> {
    if let Some(path) = row.local_path {
        if runtime::find_runtime_binary(runtime::LLAMA_SERVER_BIN).is_none() {
            runtime::install_llama_server()
                .await
                .map_err(|e| e.to_string())?;
        }
        let mut server = LlamaServer::with_model_path(path).with_fit_mode(row.fit_mode);
        server.ensure_running().await.map_err(|e| e.to_string())?;
        return Ok(Event::Started(row.name, server));
    }
    let repo_id = row.name.clone();
    let request = tokio::task::spawn_blocking(move || -> Result<DownloadRequest, String> {
        let db = ModelCatalog::open().map_err(|e| e.to_string())?;
        match db.get_model(&row.name).map_err(|e| e.to_string())? {
            Some(r) => Ok(DownloadRequest::from_record(&r, &row.quant)
                .unwrap_or_else(|_| DownloadRequest::new(row.name, row.quant, row.size))),
            None => Ok(DownloadRequest::new(row.name, row.quant, row.size)),
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    download_model(
        request,
        move |p| {
            if bus.0.try_send(Event::PullProgress(p)).is_ok() {
                (bus.1)()
            }
        },
        cancel,
    )
    .await
    .map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(catalog)
        .await
        .map_err(|e| e.to_string())?
        .map(|(rows, label)| Event::Pulled(repo_id, rows, label))
}
mod actions;
mod models;
mod models_actions;
mod offload;
