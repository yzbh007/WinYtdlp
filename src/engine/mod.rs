pub mod binary_mgr;
pub mod downloader;
pub(crate) mod enrich;
pub(crate) mod http_client;
pub mod prober;
pub mod process_guard;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::runtime::Runtime;
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::command_builder::{can_auto_retry_with_firefox_cookies, has_firefox_cookie_db};
use crate::config::{CookieBrowser, DownloadOptions};
use crate::engine::downloader::{DownloadJob, WorkerEvent, run_download_job};
use crate::models::{BinaryStatus, DownloadTask, EngineKind, QueueTaskSnapshot, TaskProgress, TaskStatus, VideoInfo};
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
    AppUpdateChecked(Result<binary_mgr::AppUpdateInfo, String>),
    AppUpdateDownloadProgress {
        downloaded: u64,
        total: Option<u64>,
    },
    AppUpdateDownloadFinished(Result<PathBuf, String>),
    ProbeFinished {
        seq: u64,
        result: Box<Result<VideoInfo, String>>,
        used_firefox_fallback: bool,
    },
    EnqueueValidated {
        seq: u64,
        url: String,
        title: String,
        extractor: Option<String>,
        thumbnail: Option<String>,
        engine_kind: EngineKind,
        used_firefox_fallback: bool,
        options: Box<DownloadOptions>,
    },
    EnqueueRejected {
        seq: u64,
        url: String,
        reason: String,
    },
    ClipboardUrlDetected(String),
    TaskThumbnailUpdated {
        task_id: Uuid,
        thumbnail: String,
    },
    LockedFileResolved {
        task_id: Uuid,
        target_path: PathBuf,
        temp_path: PathBuf,
        stage_label: String,
        result: Result<u64, String>,
    },
    Worker(WorkerEvent),
}

struct ActiveControl {
    run_id: u64,
    cancel_token: CancellationToken,
    pause_flag: Arc<AtomicBool>,
}

struct GateWaiter {
    task_id: Uuid,
    ticket: u64,
    notify: Arc<Notify>,
}

struct GateState {
    active: usize,
    limit: usize,
    waiters: VecDeque<GateWaiter>,
}

/// Strict FIFO concurrency limiter: tasks acquire download slots in queue order,
/// with support for moving a waiting task to the front without interrupting active runs.
struct ConcurrencyGate {
    state: Mutex<GateState>,
}

impl ConcurrencyGate {
    fn new(limit: usize) -> Self {
        Self {
            state: Mutex::new(GateState {
                active: 0,
                limit: limit.max(1),
                waiters: VecDeque::new(),
            }),
        }
    }

    /// Synchronously reserve a queue position before spawning the async worker so multi-threaded
    /// runtime scheduling can never reorder queued downloads.
    fn register(&self, task_id: Uuid, ticket: u64, front: bool) -> Arc<Notify> {
        let notify = Arc::new(Notify::new());
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let waiter = GateWaiter {
            task_id,
            ticket,
            notify: notify.clone(),
        };
        if front {
            guard.waiters.push_front(waiter);
        } else {
            guard.waiters.push_back(waiter);
        }
        if guard.active < guard.limit
            && let Some(front_w) = guard.waiters.front()
        {
            front_w.notify.notify_one();
        }
        notify
    }

    fn move_to_front(&self, task_id: Uuid) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pos) = guard.waiters.iter().position(|w| w.task_id == task_id) else {
            return false;
        };
        if pos > 0
            && let Some(waiter) = guard.waiters.remove(pos)
        {
            guard.waiters.push_front(waiter);
        }
        if guard.active < guard.limit
            && let Some(front_w) = guard.waiters.front()
        {
            front_w.notify.notify_one();
        }
        true
    }

    fn cancel_ticket(&self, ticket: u64) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.waiters.retain(|w| w.ticket != ticket);
        if guard.active < guard.limit
            && let Some(front_w) = guard.waiters.front()
        {
            front_w.notify.notify_one();
        }
    }

    fn set_limit(&self, new_limit: usize) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.limit = new_limit.max(1);
        if guard.active < guard.limit
            && let Some(front_w) = guard.waiters.front()
        {
            front_w.notify.notify_one();
        }
    }

    async fn acquire(&self, ticket: u64, notify: &Notify, cancel: &CancellationToken) -> bool {
        loop {
            if cancel.is_cancelled() {
                self.cancel_ticket(ticket);
                return false;
            }
            {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if guard.active < guard.limit && guard.waiters.front().is_some_and(|w| w.ticket == ticket) {
                    guard.waiters.pop_front();
                    guard.active += 1;
                    if guard.active < guard.limit
                        && let Some(next_w) = guard.waiters.front()
                    {
                        next_w.notify.notify_one();
                    }
                    return true;
                }
            }
            tokio::select! {
                _ = notify.notified() => {}
                _ = cancel.cancelled() => {
                    self.cancel_ticket(ticket);
                    return false;
                }
            }
        }
    }

    fn release(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.active = guard.active.saturating_sub(1);
        if guard.active < guard.limit
            && let Some(front_w) = guard.waiters.front()
        {
            front_w.notify.notify_one();
        }
    }
}

#[cfg(windows)]
fn clipboard_sequence_number() -> Option<u32> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
    }
    // SAFETY: `GetClipboardSequenceNumber` takes no arguments and is safe to call from any thread.
    let seq = unsafe { GetClipboardSequenceNumber() };
    (seq != 0).then_some(seq)
}

#[cfg(not(windows))]
fn clipboard_sequence_number() -> Option<u32> {
    None
}

async fn read_clipboard_text() -> Option<String> {
    tokio::task::spawn_blocking(|| arboard::Clipboard::new().ok().and_then(|mut cb| cb.get_text().ok()))
        .await
        .ok()
        .flatten()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClipboardPollAction {
    Skip,
    SnapshotTextOnly,
    Process { dedup_by_text: bool },
}

#[derive(Debug, Clone)]
struct ClipboardWatcherState {
    was_enabled: bool,
    last_seq: Option<u32>,
    last_text: String,
}

impl ClipboardWatcherState {
    fn new(initial_enabled: bool, initial_seq: Option<u32>, initial_text: String) -> Self {
        Self {
            was_enabled: initial_enabled,
            last_seq: initial_seq,
            last_text: initial_text,
        }
    }

    fn on_tick(&mut self, enabled: bool, current_seq: Option<u32>) -> ClipboardPollAction {
        if !enabled {
            self.was_enabled = false;
            return ClipboardPollAction::Skip;
        }

        if !self.was_enabled {
            self.was_enabled = true;
            self.last_seq = current_seq;
            return if current_seq.is_some() {
                ClipboardPollAction::Skip
            } else {
                ClipboardPollAction::SnapshotTextOnly
            };
        }

        if let (Some(cur), Some(prev)) = (current_seq, self.last_seq) {
            if cur == prev {
                return ClipboardPollAction::Skip;
            }
            self.last_seq = Some(cur);
            ClipboardPollAction::Process { dedup_by_text: false }
        } else {
            self.last_seq = current_seq;
            ClipboardPollAction::Process { dedup_by_text: true }
        }
    }
}

/// Thread-safe handle to spawn and control background async tasks.
#[derive(Clone)]
pub struct EngineHandle {
    runtime: Arc<Runtime>,
    event_tx: mpsc::UnboundedSender<EngineEvent>,
    latest_progress: Arc<Mutex<HashMap<Uuid, TaskProgress>>>,
    pending_logs: Arc<Mutex<HashMap<Uuid, VecDeque<String>>>>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    controls: Arc<Mutex<HashMap<Uuid, ActiveControl>>>,
    task_locks: Arc<Mutex<HashMap<Uuid, std::sync::Weak<tokio::sync::Mutex<()>>>>>,
    run_seq: Arc<AtomicU64>,
    gate: Arc<ConcurrencyGate>,
    history: Arc<tokio::sync::OnceCell<Option<HistoryStore>>>,
    queue_pending: Arc<Mutex<Option<Vec<QueueTaskSnapshot>>>>,
    queue_notify: Arc<Notify>,
    queue_write_lock: Arc<tokio::sync::Mutex<()>>,
    queue_writer_stop: Arc<AtomicBool>,
    clipboard_monitor: Arc<AtomicBool>,
    clipboard_notify: Arc<Notify>,
    ignored_clipboard_text: Arc<Mutex<Option<String>>>,
    thumbnail_semaphore: Arc<tokio::sync::Semaphore>,
    validate_semaphore: Arc<tokio::sync::Semaphore>,
    active_probe_cancel: Arc<Mutex<Option<CancellationToken>>>,
    active_validate_cancel: Arc<Mutex<CancellationToken>>,
    ytdlp_updating: Arc<AtomicBool>,
    ytdlp_update_notify: Arc<Notify>,
    active_ytdlp_ops: Arc<AtomicUsize>,
    ytdlp_ops_notify: Arc<Notify>,
}

struct YtdlpOpGuard {
    counter: Arc<AtomicUsize>,
    notify: Arc<Notify>,
}

impl Drop for YtdlpOpGuard {
    fn drop(&mut self) {
        if self.counter.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.notify.notify_waiters();
        }
    }
}

struct YtdlpUpdateGuard {
    flag: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl Drop for YtdlpUpdateGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
        self.notify.notify_waiters();
    }
}

impl EngineHandle {
    pub fn new(max_concurrent: usize) -> anyhow::Result<(Self, mpsc::UnboundedReceiver<EngineEvent>)> {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("win-ytdlp-worker")
                .build()?,
        );
        let (event_tx, event_rx) = mpsc::unbounded_channel();

        let history = Arc::new(tokio::sync::OnceCell::new());
        let queue_pending: Arc<Mutex<Option<Vec<QueueTaskSnapshot>>>> = Arc::new(Mutex::new(None));
        let queue_notify = Arc::new(Notify::new());
        let queue_write_lock = Arc::new(tokio::sync::Mutex::new(()));
        let queue_writer_stop = Arc::new(AtomicBool::new(false));

        // Low-priority startup cleanup of stale thumbnail cache files (> 7 days).
        runtime.spawn_blocking(|| {
            prober::cleanup_stale_thumb_cache(7);
        });

        // Dedicated serialized background writer that coalesces rapid queue snapshots.
        {
            let history = history.clone();
            let pending = queue_pending.clone();
            let notify = queue_notify.clone();
            let write_lock = queue_write_lock.clone();
            let stop = queue_writer_stop.clone();
            runtime.spawn(async move {
                loop {
                    let snapshot = pending.lock().ok().and_then(|mut slot| slot.take());
                    if let Some(tasks) = snapshot {
                        let _guard = write_lock.lock().await;
                        let store = history
                            .get_or_init(|| async { HistoryStore::open_default().await.ok() })
                            .await
                            .clone();
                        if let Some(store) = store
                            && let Err(e) = store.sync_queue_tasks(&tasks).await
                        {
                            tracing::warn!("failed to persist queue snapshot: {e}");
                        }
                        continue;
                    }
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    notify.notified().await;
                }
            });
        }

        Ok((
            Self {
                runtime,
                event_tx,
                latest_progress: Arc::new(Mutex::new(HashMap::new())),
                pending_logs: Arc::new(Mutex::new(HashMap::new())),
                repaint_ctx: Arc::new(Mutex::new(None)),
                controls: Arc::new(Mutex::new(HashMap::new())),
                task_locks: Arc::new(Mutex::new(HashMap::new())),
                run_seq: Arc::new(AtomicU64::new(1)),
                gate: Arc::new(ConcurrencyGate::new(max_concurrent)),
                history,
                queue_pending,
                queue_notify,
                queue_write_lock,
                queue_writer_stop,
                clipboard_monitor: Arc::new(AtomicBool::new(false)),
                clipboard_notify: Arc::new(Notify::new()),
                ignored_clipboard_text: Arc::new(Mutex::new(None)),
                thumbnail_semaphore: Arc::new(tokio::sync::Semaphore::new(4)),
                validate_semaphore: Arc::new(tokio::sync::Semaphore::new(3)),
                active_probe_cancel: Arc::new(Mutex::new(None)),
                active_validate_cancel: Arc::new(Mutex::new(CancellationToken::new())),
                ytdlp_updating: Arc::new(AtomicBool::new(false)),
                ytdlp_update_notify: Arc::new(Notify::new()),
                active_ytdlp_ops: Arc::new(AtomicUsize::new(0)),
                ytdlp_ops_notify: Arc::new(Notify::new()),
            },
            event_rx,
        ))
    }

    /// Cancel any in-flight probe or direct-enqueue validation subprocesses immediately.
    pub fn cancel_active_probe_and_validations(&self) {
        if let Ok(mut slot) = self.active_probe_cancel.lock()
            && let Some(tok) = slot.take()
        {
            tok.cancel();
        }
        if let Ok(mut slot) = self.active_validate_cancel.lock() {
            slot.cancel();
            *slot = CancellationToken::new();
        }
    }

    pub fn set_clipboard_monitor(&self, enabled: bool) {
        self.clipboard_monitor.store(enabled, Ordering::SeqCst);
        if enabled {
            self.clipboard_notify.notify_one();
        }
    }

    /// Resolve a single-entry thumbnail in the background for playlist items whose
    /// `--flat-playlist` probe omitted per-entry artwork.
    pub fn has_active_ytdlp_ops(&self) -> bool {
        self.active_ytdlp_ops.load(Ordering::SeqCst) > 0
    }

    pub fn is_ytdlp_updating(&self) -> bool {
        self.ytdlp_updating.load(Ordering::SeqCst)
    }

    async fn acquire_ytdlp_op(&self, cancel: Option<&CancellationToken>) -> Option<YtdlpOpGuard> {
        loop {
            let notified = self.ytdlp_update_notify.notified();
            tokio::pin!(notified);
            if cancel.is_some_and(CancellationToken::is_cancelled) {
                return None;
            }
            if !self.ytdlp_updating.load(Ordering::SeqCst) {
                self.active_ytdlp_ops.fetch_add(1, Ordering::SeqCst);
                if !self.ytdlp_updating.load(Ordering::SeqCst) {
                    return Some(YtdlpOpGuard {
                        counter: self.active_ytdlp_ops.clone(),
                        notify: self.ytdlp_ops_notify.clone(),
                    });
                }
                if self.active_ytdlp_ops.fetch_sub(1, Ordering::SeqCst) == 1 {
                    self.ytdlp_ops_notify.notify_waiters();
                }
                continue;
            }
            match cancel {
                Some(tok) => {
                    tokio::select! {
                        _ = notified => {}
                        _ = tok.cancelled() => return None,
                    }
                }
                None => notified.await,
            }
        }
    }

    async fn wait_for_no_active_ytdlp_ops(&self, timeout: std::time::Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.ytdlp_ops_notify.notified();
            tokio::pin!(notified);
            if self.active_ytdlp_ops.load(Ordering::SeqCst) == 0 {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.active_ytdlp_ops.load(Ordering::SeqCst) == 0;
            }
        }
    }

    pub fn resolve_task_thumbnail(
        &self,
        task_id: Uuid,
        url: String,
        options: DownloadOptions,
        ytdlp_path: Option<PathBuf>,
    ) {
        let Some(exe) = ytdlp_path else {
            return;
        };
        let this = self.clone();
        let semaphore = self.thumbnail_semaphore.clone();
        self.runtime.spawn(async move {
            let Ok(_permit) = semaphore.acquire_owned().await else {
                return;
            };
            let Some(_op_guard) = this.acquire_ytdlp_op(None).await else {
                return;
            };
            if let Some(thumb) = enrich::fetch_single_video_thumbnail_via_ytdlp(&url, &exe, &options).await
                && !thumb.trim().is_empty()
            {
                this.emit(EngineEvent::TaskThumbnailUpdated {
                    task_id,
                    thumbnail: thumb,
                });
            }
        });
    }

    pub fn ignore_clipboard_text(&self, text: String) {
        if let Ok(mut guard) = self.ignored_clipboard_text.lock() {
            *guard = Some(text);
        }
    }

    pub fn start_clipboard_watcher(&self, initial_enabled: bool, initial_text: String) {
        self.clipboard_monitor.store(initial_enabled, Ordering::SeqCst);
        let initial_seq = clipboard_sequence_number();
        let this = self.clone();
        self.runtime.spawn(async move {
            let mut state = ClipboardWatcherState::new(initial_enabled, initial_seq, initial_text);
            loop {
                if !this.clipboard_monitor.load(Ordering::SeqCst) {
                    let _ = state.on_tick(false, None);
                    if let Ok(mut guard) = this.ignored_clipboard_text.lock() {
                        *guard = None;
                    }
                    let notified = this.clipboard_notify.notified();
                    tokio::pin!(notified);
                    if !this.clipboard_monitor.load(Ordering::SeqCst) {
                        notified.await;
                    }
                    continue;
                }
                tokio::time::sleep(std::time::Duration::from_millis(650)).await;
                let enabled = this.clipboard_monitor.load(Ordering::SeqCst);
                let current_seq = if enabled { clipboard_sequence_number() } else { None };
                let was_enabled_before = state.was_enabled;
                let action = state.on_tick(enabled, current_seq);

                if (!enabled || !was_enabled_before)
                    && let Ok(mut guard) = this.ignored_clipboard_text.lock()
                {
                    *guard = None;
                }

                let dedup_by_text = match action {
                    ClipboardPollAction::Skip => continue,
                    ClipboardPollAction::SnapshotTextOnly => {
                        if let Some(text) = read_clipboard_text().await {
                            state.last_text = text;
                        }
                        continue;
                    }
                    ClipboardPollAction::Process { dedup_by_text } => dedup_by_text,
                };

                let Some(text) = read_clipboard_text().await else {
                    continue;
                };

                if dedup_by_text && text == state.last_text {
                    continue;
                }
                state.last_text = text.clone();

                let is_self_copied = this
                    .ignored_clipboard_text
                    .lock()
                    .ok()
                    .and_then(|mut g| {
                        if g.as_deref() == Some(text.as_str()) {
                            *g = None;
                            Some(true)
                        } else {
                            None
                        }
                    })
                    .unwrap_or(false);
                if is_self_copied {
                    continue;
                }

                if let Some(url) = extract_url_from_text(&text)
                    && is_supported_clipboard_media_url(&url)
                {
                    this.emit(EngineEvent::ClipboardUrlDetected(url));
                }
            }
        });
    }

    pub fn bind_egui_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.repaint_ctx.lock() {
            *guard = Some(ctx);
        }
    }

    pub fn set_max_concurrent(&self, max_concurrent: usize) {
        self.gate.set_limit(max_concurrent);
    }

    fn request_repaint(&self, throttle: bool) {
        if let Ok(guard) = self.repaint_ctx.lock()
            && let Some(ctx) = guard.as_ref()
        {
            if throttle {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            } else {
                ctx.request_repaint();
            }
        }
    }

    pub fn drain_progress_updates(&self) -> HashMap<Uuid, TaskProgress> {
        self.latest_progress
            .lock()
            .map(|mut map| std::mem::take(&mut *map))
            .unwrap_or_default()
    }

    pub fn drain_log_updates(&self) -> HashMap<Uuid, VecDeque<String>> {
        self.pending_logs
            .lock()
            .map(|mut map| std::mem::take(&mut *map))
            .unwrap_or_default()
    }

    fn emit(&self, ev: EngineEvent) {
        match ev {
            EngineEvent::Worker(WorkerEvent::Progress { task_id, progress }) => {
                if let Ok(mut map) = self.latest_progress.lock() {
                    map.insert(task_id, progress);
                }
                self.request_repaint(true);
            }
            EngineEvent::Worker(WorkerEvent::LogLine { task_id, line }) => {
                if let Ok(mut map) = self.pending_logs.lock() {
                    let buf = map.entry(task_id).or_insert_with(|| VecDeque::with_capacity(64));
                    if buf.len() >= 400 {
                        buf.pop_front();
                    }
                    buf.push_back(line);
                }
                self.request_repaint(true);
            }
            other => {
                if let EngineEvent::Worker(
                    WorkerEvent::Finished { task_id, .. }
                    | WorkerEvent::StatusChanged {
                        task_id,
                        status: TaskStatus::PostProcessing(_),
                    },
                ) = &other
                    && let Ok(mut map) = self.latest_progress.lock()
                {
                    map.remove(task_id);
                }
                let throttle = matches!(
                    other,
                    EngineEvent::YtdlpInstallProgress { .. }
                        | EngineEvent::FfmpegInstallProgress { .. }
                        | EngineEvent::AppUpdateDownloadProgress { .. }
                );
                let _ = self.event_tx.send(other);
                self.request_repaint(throttle);
            }
        }
    }

    async fn get_history(&self) -> Option<HistoryStore> {
        self.history
            .get_or_init(|| async { HistoryStore::open_default().await.ok() })
            .await
            .clone()
    }

    /// Synchronously load the persisted download queue at startup so the first UI frame
    /// renders the restored tasks without flicker or races against new user actions.
    pub fn load_queue_sync(&self) -> Vec<DownloadTask> {
        self.runtime.block_on(async {
            if let Some(store) = self.get_history().await {
                match store.load_queue_tasks().await {
                    Ok(tasks) => tasks,
                    Err(e) => {
                        tracing::warn!("failed to load persisted queue: {e}");
                        Vec::new()
                    }
                }
            } else {
                Vec::new()
            }
        })
    }

    /// Schedule an asynchronous coalesced snapshot write of the current download queue.
    pub fn schedule_queue_save(&self, tasks: Vec<QueueTaskSnapshot>) {
        if let Ok(mut slot) = self.queue_pending.lock() {
            *slot = Some(tasks);
        }
        self.queue_notify.notify_one();
    }

    /// Persist terminal/paused logs for a single task asynchronously.
    pub fn save_task_logs(&self, task_id: Uuid, logs: VecDeque<String>) {
        if logs.is_empty() {
            return;
        }
        let this = self.clone();
        self.runtime.spawn(async move {
            let _guard = this.queue_write_lock.lock().await;
            if let Some(store) = this.get_history().await
                && let Err(e) = store.save_task_logs(task_id, &logs).await
            {
                tracing::warn!("failed to persist task logs for {task_id}: {e}");
            }
        });
    }

    /// Delete persisted logs for removed queue tasks asynchronously.
    pub fn delete_task_logs(&self, task_ids: Vec<Uuid>) {
        if task_ids.is_empty() {
            return;
        }
        let this = self.clone();
        self.runtime.spawn(async move {
            let _guard = this.queue_write_lock.lock().await;
            if let Some(store) = this.get_history().await
                && let Err(e) = store.delete_task_logs(&task_ids).await
            {
                tracing::warn!("failed to delete persisted task logs: {e}");
            }
        });
    }

    /// Synchronously flush the final queue snapshot on application shutdown.
    pub fn flush_queue_sync(&self, tasks: &[DownloadTask]) {
        self.queue_writer_stop.store(true, Ordering::SeqCst);
        if let Ok(mut slot) = self.queue_pending.lock() {
            *slot = None;
        }
        self.queue_notify.notify_one();
        let snapshots: Vec<QueueTaskSnapshot> = tasks.iter().map(QueueTaskSnapshot::from).collect();
        self.runtime.block_on(async {
            let _guard = self.queue_write_lock.lock().await;
            if let Some(store) = self.get_history().await {
                if let Err(e) = store.sync_queue_tasks(&snapshots).await {
                    tracing::warn!("failed to flush persisted queue on shutdown: {e}");
                }
                if let Err(e) = store.save_all_task_logs(tasks).await {
                    tracing::warn!("failed to flush persisted task logs on shutdown: {e}");
                }
            }
        });
    }

    pub fn detect_binaries(&self, custom_ytdlp: Option<PathBuf>, custom_ffmpeg: Option<PathBuf>) {
        let this = self.clone();
        self.runtime.spawn(async move {
            let _op_guard = this.acquire_ytdlp_op(None).await;
            let status = binary_mgr::detect_binaries(custom_ytdlp.as_deref(), custom_ffmpeg.as_deref()).await;
            this.emit(EngineEvent::BinariesDetected(status));
        });
    }

    pub fn install_or_update_ytdlp(&self, proxy: Option<String>) {
        if self.ytdlp_updating.swap(true, Ordering::SeqCst) {
            self.emit(EngineEvent::YtdlpInstallFinished(Err(
                "已有 yt-dlp 更新任务正在进行中".to_string()
            )));
            return;
        }
        let this = self.clone();
        self.runtime.spawn(async move {
            let update_guard = YtdlpUpdateGuard {
                flag: this.ytdlp_updating.clone(),
                notify: this.ytdlp_update_notify.clone(),
            };
            let res = match binary_mgr::download_ytdlp_update_zip(proxy.as_deref(), |downloaded, total| {
                this.emit(EngineEvent::YtdlpInstallProgress { downloaded, total });
            })
            .await
            {
                Ok(zip_part) => {
                    if !this
                        .wait_for_no_active_ytdlp_ops(std::time::Duration::from_secs(20))
                        .await
                    {
                        let _ = tokio::fs::remove_file(&zip_part).await;
                        Err("当前仍有 yt-dlp 任务正在运行，已保留原内核文件，请等待任务结束后重试".to_string())
                    } else {
                        binary_mgr::finalize_ytdlp_update_zip(zip_part)
                            .await
                            .map_err(|e| e.to_string())
                    }
                }
                Err(e) => Err(e.to_string()),
            };
            drop(update_guard);
            this.emit(EngineEvent::YtdlpInstallFinished(res));
        });
    }

    pub fn install_or_update_ffmpeg(&self, proxy: Option<String>) {
        let this = self.clone();
        self.runtime.spawn(async move {
            let res = binary_mgr::install_or_update_ffmpeg(proxy.as_deref(), |downloaded, total, stage| {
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
    pub fn check_app_update(&self, proxy: Option<String>) {
        let this = self.clone();
        self.runtime.spawn(async move {
            let res = binary_mgr::check_app_update(proxy.as_deref())
                .await
                .map_err(|e| e.to_string());
            this.emit(EngineEvent::AppUpdateChecked(res));
        });
    }

    pub fn download_app_installer(&self, installer_url: String, proxy: Option<String>) {
        let this = self.clone();
        self.runtime.spawn(async move {
            let res = binary_mgr::download_app_installer(&installer_url, proxy.as_deref(), |downloaded, total| {
                this.emit(EngineEvent::AppUpdateDownloadProgress { downloaded, total });
            })
            .await
            .map_err(|e| e.to_string());
            this.emit(EngineEvent::AppUpdateDownloadFinished(res));
        });
    }

    pub fn probe(&self, seq: u64, url: String, options: DownloadOptions, ytdlp_path: Option<PathBuf>) {
        let cancel_token = CancellationToken::new();
        if let Ok(mut slot) = self.active_probe_cancel.lock()
            && let Some(prev) = slot.replace(cancel_token.clone())
        {
            prev.cancel();
        }
        let this = self.clone();
        self.runtime.spawn(async move {
            let _op_guard = if ytdlp_path.is_some() {
                match this.acquire_ytdlp_op(Some(&cancel_token)).await {
                    Some(g) => Some(g),
                    None => {
                        this.emit(EngineEvent::ProbeFinished {
                            seq,
                            result: Box::new(Err("操作已取消".to_string())),
                            used_firefox_fallback: false,
                        });
                        return;
                    }
                }
            } else {
                None
            };
            let mut used_firefox_fallback = false;
            let mut result =
                prober::probe_media_cancellable(&url, &options, ytdlp_path.as_deref(), Some(&cancel_token))
                    .await
                    .map_err(|e| e.to_string());
            if !cancel_token.is_cancelled()
                && let Err(ref first_err) = result
                && can_auto_retry_with_firefox_cookies(&url, first_err, &options)
                && has_firefox_cookie_db()
            {
                let mut firefox_opts = options.clone();
                firefox_opts.cookie_browser = CookieBrowser::Firefox;
                match prober::probe_media_cancellable(&url, &firefox_opts, ytdlp_path.as_deref(), Some(&cancel_token))
                    .await
                {
                    Ok(info) => {
                        used_firefox_fallback = true;
                        result = Ok(info);
                    }
                    Err(retry_err) => {
                        let retry_msg = retry_err.to_string();
                        if !retry_msg.to_ascii_lowercase().contains("cookies") {
                            result = Err(retry_msg);
                        }
                    }
                }
            }
            this.emit(EngineEvent::ProbeFinished {
                seq,
                result: Box::new(result),
                used_firefox_fallback,
            });
        });
    }

    pub fn validate_and_prepare_enqueue(
        &self,
        seq: u64,
        url: String,
        options: DownloadOptions,
        ytdlp_path: Option<PathBuf>,
    ) {
        let this = self.clone();
        let sem = self.validate_semaphore.clone();
        let cancel_token = self
            .active_validate_cancel
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        self.runtime.spawn(async move {
            let _permit = tokio::select! {
                p = sem.acquire_owned() => match p {
                    Ok(p) => p,
                    Err(_) => return,
                },
                _ = cancel_token.cancelled() => {
                    this.emit(EngineEvent::EnqueueRejected {
                        seq,
                        url,
                        reason: "操作已取消".to_string(),
                    });
                    return;
                }
            };
            let _op_guard = if ytdlp_path.is_some() {
                match this.acquire_ytdlp_op(Some(&cancel_token)).await {
                    Some(g) => Some(g),
                    None => {
                        this.emit(EngineEvent::EnqueueRejected {
                            seq,
                            url,
                            reason: "操作已取消".to_string(),
                        });
                        return;
                    }
                }
            } else {
                None
            };
            let mut active_opts = options;
            let mut used_firefox_fallback = false;
            let mut res =
                prober::validate_media_url_cancellable(&url, &active_opts, ytdlp_path.as_deref(), Some(&cancel_token))
                    .await;
            if !cancel_token.is_cancelled()
                && let Err(ref first_err) = res
                && can_auto_retry_with_firefox_cookies(&url, &first_err.to_string(), &active_opts)
                && has_firefox_cookie_db()
            {
                let mut firefox_opts = active_opts.clone();
                firefox_opts.cookie_browser = CookieBrowser::Firefox;
                match prober::validate_media_url_cancellable(
                    &url,
                    &firefox_opts,
                    ytdlp_path.as_deref(),
                    Some(&cancel_token),
                )
                .await
                {
                    Ok(ok) => {
                        active_opts = firefox_opts;
                        used_firefox_fallback = true;
                        res = Ok(ok);
                    }
                    Err(retry_err) => {
                        if !retry_err.to_string().to_ascii_lowercase().contains("cookies") {
                            res = Err(retry_err);
                        }
                    }
                }
            }
            match res {
                Ok((title, extractor, thumbnail, engine_kind)) => {
                    this.emit(EngineEvent::EnqueueValidated {
                        seq,
                        url,
                        title,
                        extractor,
                        thumbnail,
                        engine_kind,
                        used_firefox_fallback,
                        options: Box::new(active_opts),
                    });
                }
                Err(e) => {
                    this.emit(EngineEvent::EnqueueRejected {
                        seq,
                        url,
                        reason: e.to_string(),
                    });
                }
            }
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
        is_live: bool,
    ) {
        self.enqueue_download_inner(
            task_id,
            url,
            options,
            engine_kind,
            ytdlp_path,
            ffmpeg_path,
            is_live,
            false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_download_priority(
        &self,
        task_id: Uuid,
        url: String,
        options: DownloadOptions,
        engine_kind: EngineKind,
        ytdlp_path: Option<PathBuf>,
        ffmpeg_path: Option<PathBuf>,
        is_live: bool,
    ) {
        self.enqueue_download_inner(
            task_id,
            url,
            options,
            engine_kind,
            ytdlp_path,
            ffmpeg_path,
            is_live,
            true,
        );
    }

    pub fn prioritize_queued_task(&self, task_id: Uuid) -> bool {
        self.gate.move_to_front(task_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_download_inner(
        &self,
        task_id: Uuid,
        url: String,
        options: DownloadOptions,
        engine_kind: EngineKind,
        ytdlp_path: Option<PathBuf>,
        ffmpeg_path: Option<PathBuf>,
        is_live: bool,
        front: bool,
    ) {
        let run_id = self.run_seq.fetch_add(1, Ordering::SeqCst);
        let cancel_token = CancellationToken::new();
        let pause_flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.controls.lock()
            && let Some(prev) = map.insert(
                task_id,
                ActiveControl {
                    run_id,
                    cancel_token: cancel_token.clone(),
                    pause_flag: pause_flag.clone(),
                },
            )
        {
            prev.pause_flag.store(false, Ordering::SeqCst);
            prev.cancel_token.cancel();
        }

        let task_lock = self
            .task_locks
            .lock()
            .map(|mut map| {
                map.retain(|_, weak| weak.strong_count() > 0);
                if let Some(existing) = map.get(&task_id).and_then(std::sync::Weak::upgrade) {
                    existing
                } else {
                    let arc = Arc::new(tokio::sync::Mutex::new(()));
                    map.insert(task_id, Arc::downgrade(&arc));
                    arc
                }
            })
            .unwrap_or_else(|_| Arc::new(tokio::sync::Mutex::new(())));

        let gate_notify = self.gate.register(task_id, run_id, front);

        let this = self.clone();
        self.runtime.spawn(async move {
            // Serialize runs for the same task_id so a Resume can never overlap with a
            // still-terminating Pause/Cancel process tree touching the same files.
            let _task_guard = tokio::select! {
                            guard = task_lock.lock_owned() => guard,
                            _ = cancel_token.cancelled() => {
                                this.gate.cancel_ticket(run_id);
                                let was_paused = pause_flag.load(Ordering::SeqCst);
            this.emit_worker_if_current(task_id, run_id, WorkerEvent::finished_stopped(task_id, None, was_paused));
                                this.remove_control_if_current(task_id, run_id);
                                return;
                            }
                        };

            let acquired = this.gate.acquire(run_id, &gate_notify, &cancel_token).await;
            if !acquired {
                let was_paused = pause_flag.load(Ordering::SeqCst);
                this.emit_worker_if_current(
                    task_id,
                    run_id,
                    WorkerEvent::finished_stopped(task_id, None, was_paused),
                );
                this.remove_control_if_current(task_id, run_id);
                return;
            }

            let _op_guard = if engine_kind == EngineKind::YtDlp {
                match this.acquire_ytdlp_op(Some(&cancel_token)).await {
                    Some(g) => Some(g),
                    None => {
                        let was_paused = pause_flag.load(Ordering::SeqCst);
                        this.emit_worker_if_current(
                            task_id,
                            run_id,
                            WorkerEvent::finished_stopped(task_id, None, was_paused),
                        );
                        this.gate.release();
                        this.remove_control_if_current(task_id, run_id);
                        return;
                    }
                }
            } else {
                None
            };

            let (wtx, mut wrx) = mpsc::unbounded_channel();
            let relay_this = this.clone();
            let relay_handle = tokio::spawn(async move {
                while let Some(ev) = wrx.recv().await {
                    relay_this.emit_worker_if_current(task_id, run_id, ev);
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
                    is_live,
                    cancel_token,
                    pause_flag,
                },
                wtx,
            )
            .await;

            let _ = relay_handle.await;
            this.gate.release();
            this.remove_control_if_current(task_id, run_id);
        });
    }

    pub fn pause_task(&self, task_id: Uuid) -> bool {
        if let Ok(map) = self.controls.lock()
            && let Some(ctrl) = map.get(&task_id)
        {
            ctrl.pause_flag.store(true, Ordering::SeqCst);
            ctrl.cancel_token.cancel();
            return true;
        }
        false
    }

    pub fn cancel_task(&self, task_id: Uuid) {
        if let Ok(map) = self.controls.lock()
            && let Some(ctrl) = map.get(&task_id)
        {
            ctrl.pause_flag.store(false, Ordering::SeqCst);
            ctrl.cancel_token.cancel();
        }
    }

    fn is_run_current(&self, task_id: Uuid, run_id: u64) -> bool {
        self.controls
            .lock()
            .ok()
            .is_none_or(|map| map.get(&task_id).is_none_or(|c| c.run_id == run_id))
    }

    fn emit_worker_if_current(&self, task_id: Uuid, run_id: u64, ev: WorkerEvent) {
        if self.is_run_current(task_id, run_id) {
            self.emit(EngineEvent::Worker(ev));
        }
    }

    fn remove_control_if_current(&self, task_id: Uuid, run_id: u64) {
        if let Ok(mut map) = self.controls.lock()
            && map.get(&task_id).is_some_and(|c| c.run_id == run_id)
        {
            map.remove(&task_id);
        }
    }

    pub fn resolve_locked_file(
        &self,
        task_id: Uuid,
        temp_path: PathBuf,
        target_path: PathBuf,
        save_dir: PathBuf,
        remove_existing: bool,
        stage_label: impl Into<String>,
    ) {
        let this = self.clone();
        let stage_label = stage_label.into();
        self.runtime.spawn(async move {
            let tmp_clone = temp_path.clone();
            let dst_clone = target_path.clone();
            let res = tokio::task::spawn_blocking(move || -> anyhow::Result<u64> {
                if remove_existing && dst_clone.exists() {
                    std::fs::remove_file(&dst_clone)?;
                }
                if let Some(parent) = dst_clone.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                if std::fs::rename(&tmp_clone, &dst_clone).is_err() {
                    std::fs::copy(&tmp_clone, &dst_clone)?;
                    let _ = std::fs::remove_file(&tmp_clone);
                }
                let sz = std::fs::metadata(&dst_clone)?.len();
                downloader::cleanup_task_temp_dir(&save_dir, task_id);
                Ok(sz)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|inner| inner.map_err(|e| e.to_string()));

            this.emit(EngineEvent::LockedFileResolved {
                task_id,
                target_path,
                temp_path,
                stage_label,
                result: res,
            });
        });
    }

    pub fn remove_task_and_cleanup(&self, task_id: Uuid, save_dir: PathBuf, extra_temp_paths: Vec<PathBuf>) {
        self.cancel_task(task_id);
        if let Ok(mut map) = self.latest_progress.lock() {
            map.remove(&task_id);
        }
        if let Ok(mut map) = self.pending_logs.lock() {
            map.remove(&task_id);
        }
        let task_lock = self
            .task_locks
            .lock()
            .ok()
            .and_then(|mut map| map.remove(&task_id).and_then(|w| w.upgrade()));
        self.runtime.spawn(async move {
            if let Some(lock) = task_lock {
                let _guard = lock.lock_owned().await;
            }
            downloader::cleanup_task_temp_dir_async(save_dir, task_id).await;
            let _ = tokio::task::spawn_blocking(move || {
                for path in extra_temp_paths {
                    if path.exists() {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            })
            .await;
        });
    }

    /// Gracefully pause all running/queued workers during app shutdown so partial files
    /// (`.part` inside `.winytdlp_tmp/<task_id>`) are preserved for resume on next launch.
    pub fn pause_all_for_shutdown(&self) {
        let had_active = if let Ok(map) = self.controls.lock() {
            for ctrl in map.values() {
                ctrl.pause_flag.store(true, Ordering::SeqCst);
                ctrl.cancel_token.cancel();
            }
            !map.is_empty()
        } else {
            false
        };

        if !had_active {
            return;
        }

        self.runtime.block_on(async {
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(1800);
            loop {
                let remaining = self.controls.lock().map(|m| m.len()).unwrap_or(0);
                if remaining == 0 || tokio::time::Instant::now() >= deadline {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        });
    }
}

/// Extract a clean HTTP/HTTPS URL from clipboard text if present.
pub fn extract_url_from_text(text: &str) -> Option<String> {
    let start = text.find("https://").or_else(|| text.find("http://"))?;
    let rest = &text[start..];
    let end = rest
        .find(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\'' | '<' | '>' | '`' | '，' | '。' | '；' | '！' | '？' | '】' | '）'
                )
        })
        .unwrap_or(rest.len());
    let candidate = rest[..end].trim_end_matches([',', '.', ';', ')', ']']);
    if candidate == "http://" || candidate == "https://" {
        None
    } else {
        Some(candidate.to_string())
    }
}

/// Filter clipboard URLs so ordinary documentation/article web pages do not auto-probe.
pub fn is_supported_clipboard_media_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let Some(after_scheme) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")) else {
        return false;
    };

    let path_part = after_scheme.split(['?', '#']).next().unwrap_or(after_scheme);
    const MEDIA_EXTS: &[&str] = &[
        ".mp4", ".mkv", ".webm", ".mov", ".m4v", ".avi", ".flv", ".ts", ".mp3", ".m4a", ".flac", ".wav", ".ogg",
        ".opus", ".aac", ".m3u8", ".mpd",
    ];
    if MEDIA_EXTS.iter().any(|ext| path_part.ends_with(ext)) {
        return true;
    }

    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or(authority)
        .split(':')
        .next()
        .unwrap_or("");
    let req_path = path_part.split_once('/').map(|(_, p)| p).unwrap_or("");

    if matches!(host, "ted.com" | "www.ted.com" | "embed.ted.com")
        && (req_path
            .strip_prefix("talks/")
            .is_some_and(|rest| !rest.trim_matches('/').is_empty())
            || req_path
                .strip_prefix("playlists/")
                .is_some_and(|rest| !rest.trim_matches('/').is_empty()))
    {
        return true;
    }

    if (is_pinterest_host(host)
        && req_path
            .strip_prefix("pin/")
            .is_some_and(|rest| !rest.trim_matches('/').is_empty()))
        || ((host == "pin.it" || host.ends_with(".pin.it")) && !req_path.trim_matches('/').is_empty())
    {
        return true;
    }

    if is_bbc_media_url(host, req_path) || is_foxnews_media_url(host, req_path) || is_arte_media_url(host, req_path) {
        return true;
    }

    const VIDEO_DOMAINS: &[&str] = &[
        "youtube.com",
        "youtu.be",
        "youtube-nocookie.com",
        "bilibili.com",
        "b23.tv",
        "bilivideo.com",
        "x.com",
        "twitter.com",
        "t.co",
        "tiktok.com",
        "douyin.com",
        "iesdouyin.com",
        "twitch.tv",
        "vimeo.com",
        "nicovideo.jp",
        "nico.ms",
        "soundcloud.com",
        "bandcamp.com",
        "music.163.com",
        "y.qq.com",
        "kugou.com",
        "weibo.com",
        "xiaohongshu.com",
        "xhslink.com",
        "ixigua.com",
        "youku.com",
        "iqiyi.com",
        "v.qq.com",
        "acfun.cn",
        "reddit.com",
        "v.redd.it",
        "instagram.com",
        "facebook.com",
        "fb.watch",
        "threads.net",
        "dailymotion.com",
        "rumble.com",
        "odysee.com",
        "kick.com",
        "iwara.tv",
    ];

    VIDEO_DOMAINS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

fn is_pinterest_host(host: &str) -> bool {
    let mut rev = host.split('.').rev();
    let _tld = rev.next();
    let second = rev.next();
    let third = rev.next();
    second == Some("pinterest") || third == Some("pinterest")
}

fn is_bbc_media_url(host: &str, req_path: &str) -> bool {
    let is_bbc_host =
        host == "bbc.com" || host.ends_with(".bbc.com") || host == "bbc.co.uk" || host.ends_with(".bbc.co.uk");
    if !is_bbc_host {
        return false;
    }

    let path = req_path.trim_matches('/');
    if path.is_empty() {
        return false;
    }

    const BBC_MEDIA_PREFIXES: &[&str] = &["iplayer/", "sounds/play/", "programmes/"];
    if BBC_MEDIA_PREFIXES
        .iter()
        .any(|prefix| path.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty()))
    {
        return true;
    }

    path.split('/')
        .rev()
        .skip(1)
        .any(|seg| matches!(seg, "videos" | "video" | "av"))
}

fn is_foxnews_media_url(host: &str, req_path: &str) -> bool {
    let is_fox_host = host == "foxnews.com"
        || host.ends_with(".foxnews.com")
        || host == "foxbusiness.com"
        || host.ends_with(".foxbusiness.com");
    if !is_fox_host {
        return false;
    }

    let path = req_path.trim_matches('/');
    if path.is_empty() {
        return false;
    }

    if host.starts_with("video.") {
        return true;
    }

    ["video/", "media/"]
        .iter()
        .any(|prefix| path.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty()))
}

fn is_arte_media_url(host: &str, req_path: &str) -> bool {
    if host != "arte.tv" && !host.ends_with(".arte.tv") {
        return false;
    }
    let path = req_path.trim_matches('/');
    if path.is_empty() {
        return false;
    }
    if path.strip_prefix("player/").is_some_and(|rest| !rest.is_empty()) {
        return true;
    }
    path.split('/').rev().skip(1).any(|seg| seg == "videos")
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
        assert_eq!(
            extract_url_from_text("链接:https://youtu.be/dQw4w9WgXcQ，快看"),
            Some("https://youtu.be/dQw4w9WgXcQ".to_string())
        );
        assert_eq!(extract_url_from_text("plain text without url"), None);
    }

    #[test]
    fn filters_clipboard_media_urls() {
        assert!(is_supported_clipboard_media_url(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.bilibili.com/video/BV1xx411c7mD"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://cdn.example.com/media/demo.mp4?token=123"
        ));
        assert!(!is_supported_clipboard_media_url(
            "https://kaisery.github.io/trpl-zh-cn/ch07-04-bringing-paths-into-scope-with-the-use-keyword.html"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.ted.com/talks/candace_parker_how_to_break_down_barriers_and_not_accept_limits"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://embed.ted.com/talks/ken_robinson_says_schools_kill_creativity"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.ted.com/playlists/171/the_most_popular_talks_of_all"
        ));
        assert!(!is_supported_clipboard_media_url("https://www.ted.com/talks"));
        assert!(!is_supported_clipboard_media_url(
            "https://www.ted.com/about/our-organization"
        ));
        assert!(!is_supported_clipboard_media_url(
            "https://ideas.ted.com/how-to-build-a-better-habit/"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.pinterest.com/pin/1084663891475263837/"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://pinterest.com/pin/1084663891475263837/"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.pinterest.co.uk/pin/1084663891475263837/"
        ));
        assert!(is_supported_clipboard_media_url("https://pin.it/1abc23"));
        assert!(!is_supported_clipboard_media_url("https://www.pinterest.com/pin/"));
        assert!(!is_supported_clipboard_media_url(
            "https://www.pinterest.com/ideas/home-decor/935249274030/"
        ));
        assert!(!is_supported_clipboard_media_url("https://pin.it/"));
        assert!(!is_supported_clipboard_media_url("https://notpinterest.com/pin/123"));
        assert!(is_supported_clipboard_media_url(
            "https://www.bbc.com/news/videos/cx1l0r2mq906o"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.bbc.co.uk/iplayer/episode/m0012345"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.bbc.co.uk/sounds/play/m0012345"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.bbc.com/sport/av/football/12345"
        ));
        assert!(!is_supported_clipboard_media_url(
            "https://www.bbc.com/news/articles/cx1l0r2mq906o"
        ));
        assert!(!is_supported_clipboard_media_url("https://www.bbc.com/news/videos"));
        assert!(is_supported_clipboard_media_url(
            "https://www.foxnews.com/video/6409295533112"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.foxnews.com/media/the-view-hosts-call-new-york-juvenile-law-reform-blame-parents-jacky-liang-subway-attack-death"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://video.foxnews.com/v/6409295533112"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.foxbusiness.com/video/6409295533112"
        ));
        assert!(!is_supported_clipboard_media_url(
            "https://www.foxnews.com/politics/some-article"
        ));
        assert!(!is_supported_clipboard_media_url("https://www.foxnews.com/video"));
        assert!(!is_supported_clipboard_media_url("https://www.foxnews.com/media"));
        assert!(is_supported_clipboard_media_url(
            "https://www.arte.tv/en/videos/134164-000-A/pietro-mascagni-iris/"
        ));
        assert!(is_supported_clipboard_media_url(
            "https://www.arte.tv/en/videos/126492-001-A/cover-s/"
        ));
        assert!(!is_supported_clipboard_media_url("https://www.arte.tv/en/videos/"));
        assert!(!is_supported_clipboard_media_url("https://www.arte.tv/en/"));
        assert!(is_supported_clipboard_media_url(
            "https://www.iwara.tv/video/qZsjCIsKq4a7uV/srkmfbk"
        ));
    }

    #[test]
    fn clipboard_watcher_detects_recopy_via_sequence_number() {
        // 1. Copy URL while disabled -> enable monitor -> snapshots seq 10 without emitting.
        let mut state = ClipboardWatcherState::new(false, Some(9), String::new());
        assert_eq!(state.on_tick(false, Some(10)), ClipboardPollAction::Skip);
        assert_eq!(state.on_tick(true, Some(10)), ClipboardPollAction::Skip);
        // No change yet
        assert_eq!(state.on_tick(true, Some(10)), ClipboardPollAction::Skip);
        // 2. Re-copying the exact same URL increments seq to 11 -> must process without text dedup.
        assert_eq!(
            state.on_tick(true, Some(11)),
            ClipboardPollAction::Process { dedup_by_text: false }
        );
        // Next tick at seq 11 skips
        assert_eq!(state.on_tick(true, Some(11)), ClipboardPollAction::Skip);
    }

    #[test]
    fn clipboard_watcher_falls_back_to_text_diff_without_sequence() {
        let mut state = ClipboardWatcherState::new(false, None, String::new());
        assert_eq!(state.on_tick(false, None), ClipboardPollAction::Skip);
        assert_eq!(state.on_tick(true, None), ClipboardPollAction::SnapshotTextOnly);
        assert_eq!(
            state.on_tick(true, None),
            ClipboardPollAction::Process { dedup_by_text: true }
        );
    }

    #[tokio::test]
    async fn concurrency_gate_acquires_strictly_in_fifo_ticket_order() {
        let gate = Arc::new(ConcurrencyGate::new(1));
        let order = Arc::new(Mutex::new(Vec::<u64>::new()));
        let mut handles = Vec::new();

        for ticket in 1..=10u64 {
            let notify = gate.register(Uuid::new_v4(), ticket, false);
            let gate_c = gate.clone();
            let order_c = order.clone();
            handles.push(tokio::spawn(async move {
                let cancel = CancellationToken::new();
                assert!(gate_c.acquire(ticket, &notify, &cancel).await);
                order_c.lock().unwrap().push(ticket);
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                gate_c.release();
            }));
        }

        for h in handles {
            h.await.unwrap();
        }
        assert_eq!(*order.lock().unwrap(), (1..=10).collect::<Vec<u64>>());
    }

    #[tokio::test]
    async fn concurrency_gate_prioritize_moves_waiter_to_front_without_interrupting_active() {
        let gate = Arc::new(ConcurrencyGate::new(1));
        let order = Arc::new(Mutex::new(Vec::<u64>::new()));

        let id1 = Uuid::new_v4();
        let id2 = Uuid::new_v4();
        let id3 = Uuid::new_v4();
        let id4 = Uuid::new_v4();
        let n1 = gate.register(id1, 1, false);
        let n2 = gate.register(id2, 2, false);
        let n3 = gate.register(id3, 3, false);
        let n4 = gate.register(id4, 4, false);

        // Task 1 acquires the only active slot.
        let cancel = CancellationToken::new();
        assert!(gate.acquire(1, &n1, &cancel).await);
        order.lock().unwrap().push(1);

        // Prioritize task 4 while task 1 is still running -> order should become 1, 4, 2, 3.
        assert!(gate.move_to_front(id4));

        let mut handles = Vec::new();
        for (ticket, notify) in [(2, n2), (3, n3), (4, n4)] {
            let gate_c = gate.clone();
            let order_c = order.clone();
            handles.push(tokio::spawn(async move {
                let c = CancellationToken::new();
                assert!(gate_c.acquire(ticket, &notify, &c).await);
                order_c.lock().unwrap().push(ticket);
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                gate_c.release();
            }));
        }

        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        gate.release();

        for h in handles {
            h.await.unwrap();
        }
        assert_eq!(*order.lock().unwrap(), vec![1, 4, 2, 3]);
    }

    #[test]
    fn ytdlp_update_and_op_guards_coordinate_mutual_exclusion() {
        let (engine, _rx) = EngineHandle::new(2).unwrap();
        engine.runtime.clone().block_on(async {
            // Active op prevents wait_for_no_active_ytdlp_ops until dropped.
            let op_guard = engine.acquire_ytdlp_op(None).await.expect("should acquire op");
            assert!(engine.has_active_ytdlp_ops());
            assert!(
                !engine
                    .wait_for_no_active_ytdlp_ops(std::time::Duration::from_millis(30))
                    .await
            );
            drop(op_guard);
            assert!(!engine.has_active_ytdlp_ops());
            assert!(
                engine
                    .wait_for_no_active_ytdlp_ops(std::time::Duration::from_millis(50))
                    .await
            );

            // While updating flag is set, cancelled op acquisition returns None immediately,
            // and uncancelled waiter wakes as soon as update finishes.
            engine.ytdlp_updating.store(true, Ordering::SeqCst);
            let cancel = CancellationToken::new();
            cancel.cancel();
            assert!(engine.acquire_ytdlp_op(Some(&cancel)).await.is_none());

            let eng_clone = engine.clone();
            let waiter = tokio::spawn(async move {
                let g = eng_clone.acquire_ytdlp_op(None).await;
                g.is_some()
            });
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            engine.ytdlp_updating.store(false, Ordering::SeqCst);
            engine.ytdlp_update_notify.notify_waiters();
            assert!(waiter.await.unwrap());
        });
    }

    #[test]
    fn coalesces_progress_and_caps_pending_logs_outside_event_channel() {
        let (engine, mut rx) = EngineHandle::new(2).unwrap();
        let task_id = Uuid::new_v4();

        for pct in 1..=50 {
            engine.emit(EngineEvent::Worker(WorkerEvent::Progress {
                task_id,
                progress: TaskProgress {
                    percent: pct as f32,
                    downloaded_bytes: pct * 100,
                    ..Default::default()
                },
            }));
        }
        for i in 0..450 {
            engine.emit(EngineEvent::Worker(WorkerEvent::LogLine {
                task_id,
                line: format!("line-{i}"),
            }));
        }

        // Neither Progress nor LogLine should bloat the unbounded event channel.
        assert!(rx.try_recv().is_err());

        let progress_map = engine.drain_progress_updates();
        assert_eq!(progress_map.len(), 1);
        assert_eq!(progress_map[&task_id].percent, 50.0);
        assert!(engine.drain_progress_updates().is_empty());

        let log_map = engine.drain_log_updates();
        assert_eq!(log_map[&task_id].len(), 400);
        assert_eq!(log_map[&task_id].front().map(String::as_str), Some("line-50"));
        assert_eq!(log_map[&task_id].back().map(String::as_str), Some("line-449"));
    }

    #[test]
    fn emit_worker_if_current_drops_stale_run_events() {
        let (engine, mut rx) = EngineHandle::new(2).unwrap();
        let task_id = Uuid::new_v4();
        {
            let mut map = engine.controls.lock().unwrap();
            map.insert(
                task_id,
                ActiveControl {
                    run_id: 2,
                    cancel_token: CancellationToken::new(),
                    pause_flag: Arc::new(AtomicBool::new(false)),
                },
            );
        }
        engine.emit_worker_if_current(
            task_id,
            1,
            WorkerEvent::Finished {
                task_id,
                final_path: None,
                file_size: None,
                error: None,
                was_paused: false,
                was_cancelled: true,
            },
        );
        assert!(rx.try_recv().is_err());
        engine.emit_worker_if_current(
            task_id,
            2,
            WorkerEvent::Finished {
                task_id,
                final_path: None,
                file_size: None,
                error: None,
                was_paused: false,
                was_cancelled: true,
            },
        );
        assert!(rx.try_recv().is_ok());
    }
}
