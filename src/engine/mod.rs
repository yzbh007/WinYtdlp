pub mod binary_mgr;
pub mod downloader;
pub mod prober;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::runtime::Runtime;
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::config::DownloadOptions;
use crate::engine::downloader::{DownloadJob, WorkerEvent, run_download_job};
use crate::models::{BinaryStatus, EngineKind, HistoryRecord, VideoInfo};
use crate::storage::HistoryStore;

/// Events delivered from the background Tokio engine to the GUI thread.
#[derive(Debug, Clone)]
pub enum EngineEvent {
    BinariesDetected(BinaryStatus),
    YtdlpInstallProgress {
        downloaded: u64,
        total: Option<u64>,
    },
    YtdlpInstallFinished(Result<(PathBuf, String), String>),
    FfmpegInstallProgress {
        downloaded: u64,
        total: Option<u64>,
        stage: String,
    },
    FfmpegInstallFinished(Result<(PathBuf, String), String>),
    ProbeFinished {
        url: String,
        result: Box<Result<VideoInfo, String>>,
    },
    Worker(WorkerEvent),
    HistoryLoaded(Vec<HistoryRecord>),
    HistoryError(String),
}

struct ActiveControl {
    cancel_token: CancellationToken,
    pause_flag: Arc<AtomicBool>,
}

struct ConcurrencyGate {
    active: AtomicUsize,
    limit: AtomicUsize,
    notify: Notify,
}

impl ConcurrencyGate {
    fn new(limit: usize) -> Self {
        Self {
            active: AtomicUsize::new(0),
            limit: AtomicUsize::new(limit.max(1)),
            notify: Notify::new(),
        }
    }

    fn set_limit(&self, new_limit: usize) {
        self.limit.store(new_limit.max(1), Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    async fn acquire(&self, cancel: &CancellationToken) -> bool {
        loop {
            if cancel.is_cancelled() {
                return false;
            }
            let current = self.active.load(Ordering::SeqCst);
            let limit = self.limit.load(Ordering::SeqCst);
            if current < limit
                && self
                    .active
                    .compare_exchange(current, current + 1, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
            {
                return true;
            }
            tokio::select! {
                _ = self.notify.notified() => {}
                _ = cancel.cancelled() => return false,
            }
        }
    }

    fn release(&self) {
        self.active.fetch_sub(1, Ordering::SeqCst);
        self.notify.notify_waiters();
    }
}

/// Thread-safe handle to spawn and control background async tasks.
#[derive(Clone)]
pub struct EngineHandle {
    runtime: Arc<Runtime>,
    event_tx: mpsc::UnboundedSender<EngineEvent>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    controls: Arc<Mutex<HashMap<Uuid, ActiveControl>>>,
    gate: Arc<ConcurrencyGate>,
    history: Arc<tokio::sync::OnceCell<Option<HistoryStore>>>,
}

impl EngineHandle {
    pub fn new(
        max_concurrent: usize,
    ) -> anyhow::Result<(Self, mpsc::UnboundedReceiver<EngineEvent>)> {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("win-ytdlp-worker")
                .build()?,
        );
        let (event_tx, event_rx) = mpsc::unbounded_channel();

        Ok((
            Self {
                runtime,
                event_tx,
                repaint_ctx: Arc::new(Mutex::new(None)),
                controls: Arc::new(Mutex::new(HashMap::new())),
                gate: Arc::new(ConcurrencyGate::new(max_concurrent)),
                history: Arc::new(tokio::sync::OnceCell::new()),
            },
            event_rx,
        ))
    }

    pub fn bind_egui_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.repaint_ctx.lock() {
            *guard = Some(ctx);
        }
    }

    pub fn set_max_concurrent(&self, max_concurrent: usize) {
        self.gate.set_limit(max_concurrent);
    }

    fn emit(&self, ev: EngineEvent) {
        let _ = self.event_tx.send(ev);
        if let Ok(guard) = self.repaint_ctx.lock()
            && let Some(ctx) = guard.as_ref()
        {
            ctx.request_repaint();
        }
    }

    async fn get_history(&self) -> Option<HistoryStore> {
        self.history
            .get_or_init(|| async { HistoryStore::open_default().await.ok() })
            .await
            .clone()
    }

    pub fn detect_binaries(&self, custom_ytdlp: Option<PathBuf>, custom_ffmpeg: Option<PathBuf>) {
        let this = self.clone();
        self.runtime.spawn(async move {
            let status =
                binary_mgr::detect_binaries(custom_ytdlp.as_deref(), custom_ffmpeg.as_deref())
                    .await;
            this.emit(EngineEvent::BinariesDetected(status));
        });
    }

    pub fn install_or_update_ytdlp(&self) {
        let this = self.clone();
        self.runtime.spawn(async move {
            let res = binary_mgr::install_or_update_ytdlp(|downloaded, total| {
                this.emit(EngineEvent::YtdlpInstallProgress { downloaded, total });
            })
            .await
            .map_err(|e| e.to_string());
            this.emit(EngineEvent::YtdlpInstallFinished(res));
        });
    }

    pub fn install_or_update_ffmpeg(&self) {
        let this = self.clone();
        self.runtime.spawn(async move {
            let res = binary_mgr::install_or_update_ffmpeg(|downloaded, total, stage| {
                this.emit(EngineEvent::FfmpegInstallProgress {
                    downloaded,
                    total,
                    stage: stage.to_string(),
                });
            })
            .await
            .map_err(|e| e.to_string());
            this.emit(EngineEvent::FfmpegInstallFinished(res));
        });
    }

    pub fn probe(&self, url: String, options: DownloadOptions, ytdlp_path: Option<PathBuf>) {
        let this = self.clone();
        self.runtime.spawn(async move {
            let result = prober::probe_media(&url, &options, ytdlp_path.as_deref())
                .await
                .map_err(|e| e.to_string());
            this.emit(EngineEvent::ProbeFinished {
                url,
                result: Box::new(result),
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_download(
        &self,
        task_id: Uuid,
        url: String,
        options: DownloadOptions,
        engine_kind: EngineKind,
        ytdlp_path: Option<PathBuf>,
        ffmpeg_path: Option<PathBuf>,
    ) {
        let cancel_token = CancellationToken::new();
        let pause_flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.controls.lock() {
            map.insert(
                task_id,
                ActiveControl {
                    cancel_token: cancel_token.clone(),
                    pause_flag: pause_flag.clone(),
                },
            );
        }

        let this = self.clone();
        self.runtime.spawn(async move {
            let acquired = this.gate.acquire(&cancel_token).await;
            if !acquired {
                let was_paused = pause_flag.load(Ordering::SeqCst);
                this.emit(EngineEvent::Worker(WorkerEvent::Finished {
                    task_id,
                    final_path: None,
                    file_size: None,
                    error: None,
                    was_paused,
                    was_cancelled: !was_paused,
                }));
                if let Ok(mut map) = this.controls.lock() {
                    map.remove(&task_id);
                }
                return;
            }

            let (wtx, mut wrx) = mpsc::unbounded_channel();
            let relay_this = this.clone();
            let relay_handle = tokio::spawn(async move {
                while let Some(ev) = wrx.recv().await {
                    relay_this.emit(EngineEvent::Worker(ev));
                }
            });

            run_download_job(
                DownloadJob {
                    task_id,
                    url,
                    options,
                    engine_kind,
                    ytdlp_path,
                    ffmpeg_path,
                    cancel_token,
                    pause_flag,
                },
                wtx,
            )
            .await;

            let _ = relay_handle.await;
            this.gate.release();
            if let Ok(mut map) = this.controls.lock() {
                map.remove(&task_id);
            }
        });
    }

    pub fn pause_task(&self, task_id: Uuid) {
        if let Ok(map) = self.controls.lock()
            && let Some(ctrl) = map.get(&task_id)
        {
            ctrl.pause_flag.store(true, Ordering::SeqCst);
            ctrl.cancel_token.cancel();
        }
    }

    pub fn cancel_task(&self, task_id: Uuid) {
        if let Ok(map) = self.controls.lock()
            && let Some(ctrl) = map.get(&task_id)
        {
            ctrl.pause_flag.store(false, Ordering::SeqCst);
            ctrl.cancel_token.cancel();
        }
    }

    pub fn load_history(&self) {
        let this = self.clone();
        self.runtime.spawn(async move {
            if let Some(store) = this.get_history().await {
                match store.list_recent(200).await {
                    Ok(items) => this.emit(EngineEvent::HistoryLoaded(items)),
                    Err(e) => this.emit(EngineEvent::HistoryError(e.to_string())),
                }
            }
        });
    }

    pub fn upsert_history(&self, record: HistoryRecord) {
        let this = self.clone();
        self.runtime.spawn(async move {
            if let Some(store) = this.get_history().await {
                let _ = store.upsert(&record).await;
                if let Ok(items) = store.list_recent(200).await {
                    this.emit(EngineEvent::HistoryLoaded(items));
                }
            }
        });
    }

    pub fn delete_history(&self, id: String) {
        let this = self.clone();
        self.runtime.spawn(async move {
            if let Some(store) = this.get_history().await {
                let _ = store.delete_one(&id).await;
                if let Ok(items) = store.list_recent(200).await {
                    this.emit(EngineEvent::HistoryLoaded(items));
                }
            }
        });
    }

    pub fn clear_history(&self) {
        let this = self.clone();
        self.runtime.spawn(async move {
            if let Some(store) = this.get_history().await {
                let _ = store.clear_all().await;
                this.emit(EngineEvent::HistoryLoaded(Vec::new()));
            }
        });
    }
}

/// Extract a clean HTTP/HTTPS URL from clipboard text if present.
pub fn extract_url_from_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let first_token = trimmed.split_whitespace().next()?;
        return Some(first_token.to_string());
    }
    for token in trimmed.split_whitespace() {
        if token.starts_with("http://") || token.starts_with("https://") {
            return Some(token.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_url_from_mixed_clipboard_text() {
        assert_eq!(
            extract_url_from_text("分享视频: https://www.bilibili.com/video/BV1xx411c7mD 快来看看"),
            Some("https://www.bilibili.com/video/BV1xx411c7mD".to_string())
        );
        assert_eq!(extract_url_from_text("plain text without url"), None);
    }
}
