use crate::{
    App,
    bridge::{self, RuntimeUiEvent, ToolsMode, Turn},
    state::*,
};
use helix_core::{
    context::workspace::*,
    model_hub::{
        DownloadRequest, ModelCatalog, download_model,
        governor::HardwareGovernor,
        inventory::{self, ModelRow},
    },
    runtime::{self, LlamaServer},
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{runtime::Runtime, sync::mpsc};
use tokio_util::sync::CancellationToken;
pub enum Event {
    Chat(RuntimeUiEvent),
    Probe(HardwareGovernor, Vec<String>),
    Repo(WorkspaceRepo),
    Catalog(Vec<ModelRow>),
    Opened(String, Result<Document, String>),
    Started(String, LlamaServer),
    Failure(String),
    Progress(String),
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
    pub fn new(wake: rune::Waker, root: PathBuf) -> std::io::Result<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let (tx, rx) = mpsc::channel(256);
        let bus = Bus(tx, wake);
        let probes = bus.clone();
        rt.spawn(async move {
            loop {
                let (hw, mut urls) = tokio::join!(
                    tokio::task::spawn_blocking(HardwareGovernor::probe),
                    runtime::sidecar::live_endpoints()
                );
                if std::env::var_os("HELIX_RUNTIME_URL").is_some()
                    && let Some(url) = runtime::detect_existing_endpoint().await
                    && !urls.contains(&url)
                {
                    urls.insert(0, url)
                }
                if let Ok(hw) = hw {
                    probes.send(Event::Probe(hw, urls)).await
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
        let files = bus.clone();
        rt.spawn(async move {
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
fn catalog() -> Result<Vec<ModelRow>, String> {
    {
        let db = ModelCatalog::open().map_err(|e| e.to_string())?;
        if db.list_models().map_err(|e| e.to_string())?.is_empty() {
            db.seed_bundled().map_err(|e| e.to_string())?;
        }
    }
    inventory::load()
}
async fn fetch(row: ModelRow, bus: Bus) -> Result<Event, String> {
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
    let request = tokio::task::spawn_blocking(move || {
        let db = ModelCatalog::open()?;
        match db.get_model(&row.name)? {
            Some(r) => DownloadRequest::from_record(&r, &row.quant),
            None => Ok(DownloadRequest::new(row.name, row.quant, row.size)),
        }
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    download_model(
        request,
        move |p| {
            if bus
                .0
                .try_send(Event::Progress(format!(
                    "Downloading {:.0}%",
                    100. * p.fraction()
                )))
                .is_ok()
            {
                (bus.1)()
            }
        },
        CancellationToken::new(),
    )
    .await
    .map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(catalog)
        .await
        .map_err(|e| e.to_string())?
        .map(Event::Catalog)
}
mod actions;
mod models;
mod offload;
