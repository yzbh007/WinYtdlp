pub mod tab_probe;
pub mod tab_queue;
pub mod tab_settings;
pub mod tab_toolbox;
pub mod theme;
pub mod toast;

use chrono::Utc;
use eframe::egui;
use egui::{CornerRadius, Margin, RichText, Stroke};
use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

use crate::command_builder::{
    build_task_command_preview, can_auto_retry_with_firefox_cookies, has_firefox_cookie_db, is_instagram_url,
    is_vimeo_url,
};
use crate::config::{AppConfig, CookieBrowser, DownloadOptions, QualityPreset, SavedPreset};
use crate::engine::downloader::{WorkerEvent, cleanup_task_temp_dir, find_next_available_path};
use crate::engine::prober::{infer_filename_from_url, looks_like_direct_media_url};
use crate::engine::{EngineEvent, EngineHandle};
use crate::models::{
    BinaryStatus, CompletionOutcome, DownloadTask, EngineKind, QueueTaskSnapshot, TaskStatus, VideoInfo,
    parse_file_lock_error, sanitize_windows_filename,
};
use crate::storage::normalize_restored_task;
use crate::ui::tab_probe::{ProbeAction, ProbeTabState, render_probe_tab};
use crate::ui::tab_queue::{QueueAction, QueueSubTab, QueueTabState, render_queue_tab};
use crate::ui::tab_settings::{SettingsAction, SettingsTabState, render_settings_tab};
use crate::ui::tab_toolbox::{ToolboxAction, ToolboxContext, ToolboxTabState, render_toolbox_tab};
use crate::ui::theme::{NavIcon, Palette, apply_theme, badge, paint_nav_icon};
use crate::ui::toast::{ToastHost, ToastKind, ToastTheme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTab {
    Probe,
    Queue,
    Settings,
    Toolbox,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ValidationBatchState {
    seq: u64,
    is_batch: bool,
    total: usize,
    succeeded: usize,
    failed: usize,
    switched_tab: bool,
}

impl ValidationBatchState {
    fn new_single(seq: u64) -> Self {
        Self {
            seq,
            is_batch: false,
            total: 1,
            succeeded: 0,
            failed: 0,
            switched_tab: false,
        }
    }

    fn new_batch(seq: u64, total: usize, preflight_failed: usize) -> Self {
        Self {
            seq,
            is_batch: true,
            total,
            succeeded: 0,
            failed: preflight_failed,
            switched_tab: false,
        }
    }

    fn record_success(&mut self, current_tab: AppTab) -> (bool, Option<(ToastKind, String)>) {
        self.succeeded += 1;
        let should_switch = if !self.is_batch {
            true
        } else if !self.switched_tab {
            self.switched_tab = true;
            current_tab == AppTab::Probe
        } else {
            false
        };
        let summary = if self.is_batch && self.is_finished() {
            Some(self.summary_toast())
        } else {
            None
        };
        (should_switch, summary)
    }

    fn record_failure(&mut self) -> Option<(ToastKind, String)> {
        self.failed += 1;
        if self.is_batch && self.is_finished() {
            Some(self.summary_toast())
        } else {
            None
        }
    }

    fn is_finished(&self) -> bool {
        self.succeeded + self.failed >= self.total
    }

    fn summary_toast(&self) -> (ToastKind, String) {
        if self.failed == 0 {
            (ToastKind::Success, format!("批量导入完成：成功 {} 条", self.succeeded))
        } else if self.succeeded > 0 {
            (
                ToastKind::Warn,
                format!("批量导入完成：成功 {} 条，失败 {} 条", self.succeeded, self.failed),
            )
        } else {
            (
                ToastKind::Error,
                format!("批量导入完成：成功 0 条，失败 {} 条", self.failed),
            )
        }
    }
}

pub struct WinYtdlpApp {
    tab: AppTab,
    render_mode: &'static str,
    config: AppConfig,
    saved_config: AppConfig,
    config_read_blocked: bool,
    binaries: BinaryStatus,
    binaries_checked: bool,
    engine: EngineHandle,
    event_rx: mpsc::UnboundedReceiver<EngineEvent>,

    probe_state: ProbeTabState,
    validation_batch: Option<ValidationBatchState>,
    queue_state: QueueTabState,
    settings_state: SettingsTabState,
    toolbox_state: ToolboxTabState,

    tasks: Vec<DownloadTask>,
    speed_history: VecDeque<f64>,
    last_speed_sample: Instant,
    queue_progress_dirty: bool,
    last_queue_progress_flush: Instant,
    shut_down: bool,

    clipboard: Option<arboard::Clipboard>,

    toasts: ToastHost,
}

impl WinYtdlpApp {
    pub fn init_with_ctx(
        ctx: &egui::Context,
        render_mode: &'static str,
        config: AppConfig,
        config_warning: Option<String>,
        engine: EngineHandle,
        event_rx: mpsc::UnboundedReceiver<EngineEvent>,
    ) -> Self {
        egui_extras::install_image_loaders(ctx);
        theme::install_windows_cjk_fonts(ctx);

        let palette = Palette::from_dark(config.dark_mode);
        apply_theme(ctx, palette);

        engine.bind_egui_context(ctx.clone());
        engine.detect_binaries(config.custom_ytdlp_path.clone(), config.custom_ffmpeg_path.clone());

        let mut tasks = engine.load_queue_sync();
        let mut normalized_any = false;
        for task in &mut tasks {
            let (changed, needs_cleanup) = normalize_restored_task(task);
            if changed {
                normalized_any = true;
            }
            if needs_cleanup {
                cleanup_task_temp_dir(&task.options.save_dir, task.id);
            }
        }
        if normalized_any {
            let snapshots: Vec<QueueTaskSnapshot> = tasks.iter().map(QueueTaskSnapshot::from).collect();
            engine.schedule_queue_save(snapshots);
        }

        let mut clipboard = arboard::Clipboard::new().ok();
        let initial_clip = clipboard.as_mut().and_then(|cb| cb.get_text().ok()).unwrap_or_default();
        engine.start_clipboard_watcher(config.clipboard_monitor, initial_clip);

        const SPEED_HISTORY_LEN: usize = 120;
        let mut speed_history = VecDeque::with_capacity(SPEED_HISTORY_LEN);
        for _ in 0..SPEED_HISTORY_LEN {
            speed_history.push_back(0.0);
        }

        let config_read_blocked = config_warning
            .as_deref()
            .is_some_and(|w| w.starts_with("读取配置文件失败"));
        let mut toasts = ToastHost::new().with_max_visible(1);
        if let Some(warn) = config_warning {
            toasts.push(ToastKind::Warn, warn);
        }

        let saved_config = config.clone();
        Self {
            tab: AppTab::Probe,
            render_mode,
            config,
            saved_config,
            config_read_blocked,
            binaries: BinaryStatus::default(),
            binaries_checked: false,
            engine,
            event_rx,
            probe_state: ProbeTabState::default(),
            validation_batch: None,
            queue_state: QueueTabState::default(),
            settings_state: SettingsTabState::default(),
            toolbox_state: ToolboxTabState::default(),
            tasks,
            speed_history,
            last_speed_sample: Instant::now(),
            queue_progress_dirty: false,
            last_queue_progress_flush: Instant::now(),
            shut_down: false,
            clipboard,
            toasts,
        }
    }

    fn persist_queue_now(&mut self) {
        self.queue_progress_dirty = false;
        self.last_queue_progress_flush = Instant::now();
        let snapshots: Vec<QueueTaskSnapshot> = self.tasks.iter().map(QueueTaskSnapshot::from).collect();
        self.engine.schedule_queue_save(snapshots);
    }

    fn can_resume_engine(&mut self, kind: EngineKind) -> bool {
        if kind == EngineKind::YtDlp {
            if !self.binaries_checked {
                self.show_toast_kind(ToastKind::Warn, "正在检测内核环境，请稍候片刻再继续");
                return false;
            }
            if self.toolbox_state.installing_ytdlp || self.engine.is_ytdlp_updating() {
                self.show_toast_kind(ToastKind::Warn, "正在更新 yt-dlp 内核，请稍候完成后再继续");
                return false;
            }
            if self.binaries.ytdlp_path.is_none() {
                self.show_toast_kind(ToastKind::Warn, "未检测到 yt-dlp.exe，请前往「内核与环境」一键安装");
                self.tab = AppTab::Toolbox;
                return false;
            }
        }
        true
    }

    fn shutdown(&mut self) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        self.engine.pause_all_for_shutdown();
        self.drain_engine_events();

        let mut snapshot = self.tasks.clone();
        for task in &mut snapshot {
            let (_, needs_cleanup) = normalize_restored_task(task);
            if needs_cleanup {
                cleanup_task_temp_dir(&task.options.save_dir, task.id);
            }
        }
        self.engine.flush_queue_sync(&snapshot);
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toasts.push_inferred(msg);
    }

    fn show_toast_kind(&mut self, kind: ToastKind, msg: impl Into<String>) {
        self.toasts.push(kind, msg);
    }

    fn copy_to_clipboard_raw(&mut self, text: &str, ignore_watcher: bool) -> bool {
        if ignore_watcher {
            self.engine.ignore_clipboard_text(text.to_string());
        }
        self.clipboard
            .as_mut()
            .is_some_and(|cb| cb.set_text(text.to_string()).is_ok())
    }

    fn copy_to_clipboard(&mut self, text: &str, toast_msg: &str) {
        if self.copy_to_clipboard_raw(text, true) {
            self.show_toast_kind(ToastKind::Success, toast_msg);
        }
    }

    fn drain_engine_events(&mut self) {
        let log_updates = self.engine.drain_log_updates();
        for (task_id, lines) in log_updates {
            if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                for line in lines {
                    task.push_log(line);
                }
            }
        }

        let progress_updates = self.engine.drain_progress_updates();
        for (task_id, progress) in progress_updates {
            if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id)
                && matches!(
                    task.status,
                    TaskStatus::Queued | TaskStatus::Probing | TaskStatus::Downloading
                )
            {
                task.progress = progress;
                self.queue_progress_dirty = true;
            }
        }

        while let Ok(ev) = self.event_rx.try_recv() {
            match ev {
                EngineEvent::BinariesDetected(status) => {
                    self.binaries = status;
                    self.binaries_checked = true;
                }
                EngineEvent::YtdlpInstallProgress { downloaded, total } => {
                    self.toolbox_state.installing_ytdlp = true;
                    self.toolbox_state.install_downloaded = downloaded;
                    self.toolbox_state.install_total = total;
                }
                EngineEvent::YtdlpInstallFinished(res) => {
                    self.toolbox_state.installing_ytdlp = false;
                    match res {
                        Ok((path, version)) => {
                            self.toolbox_state.install_message =
                                Some(format!("成功安装 yt-dlp.exe v{version} ({})", path.display()));
                            self.show_toast_kind(ToastKind::Success, format!("yt-dlp.exe v{version} 已就绪"));
                            self.engine.detect_binaries(
                                self.config.custom_ytdlp_path.clone(),
                                self.config.custom_ffmpeg_path.clone(),
                            );
                        }
                        Err(err) => {
                            self.toolbox_state.install_message = Some(format!("下载失败: {err}"));
                        }
                    }
                }
                EngineEvent::FfmpegInstallProgress {
                    downloaded,
                    total,
                    stage,
                } => {
                    self.toolbox_state.installing_ffmpeg = true;
                    self.toolbox_state.ffmpeg_install_downloaded = downloaded;
                    self.toolbox_state.ffmpeg_install_total = total;
                    self.toolbox_state.ffmpeg_install_stage = stage;
                }
                EngineEvent::FfmpegInstallFinished(res) => {
                    self.toolbox_state.installing_ffmpeg = false;
                    match res {
                        Ok((path, version)) => {
                            self.toolbox_state.ffmpeg_install_message =
                                Some(format!("成功安装 {version} ({})", path.display()));
                            self.show_toast_kind(ToastKind::Success, "ffmpeg 套件已就绪");
                            self.engine.detect_binaries(
                                self.config.custom_ytdlp_path.clone(),
                                self.config.custom_ffmpeg_path.clone(),
                            );
                        }
                        Err(err) => {
                            self.toolbox_state.ffmpeg_install_message = Some(format!("下载或解压失败: {err}"));
                        }
                    }
                }
                EngineEvent::AppUpdateChecked(res) => {
                    self.toolbox_state.checking_app_update = false;
                    match res {
                        Ok(info) => {
                            if info.has_update {
                                self.show_toast_kind(
                                    ToastKind::Info,
                                    format!("发现 WinYtdlp 新版本 v{}", info.latest_version),
                                );
                            } else {
                                self.show_toast_kind(
                                    ToastKind::Success,
                                    format!("WinYtdlp v{} 已是最新版本", info.current_version),
                                );
                            }
                            self.toolbox_state.app_update_error = None;
                            self.toolbox_state.app_update_info = Some(info);
                        }
                        Err(err) => {
                            self.toolbox_state.app_update_error = Some(err);
                        }
                    }
                }
                EngineEvent::AppUpdateDownloadProgress { downloaded, total } => {
                    self.toolbox_state.downloading_app_update = true;
                    self.toolbox_state.app_update_downloaded = downloaded;
                    self.toolbox_state.app_update_total = total;
                }
                EngineEvent::AppUpdateDownloadFinished(res) => {
                    self.toolbox_state.downloading_app_update = false;
                    match res {
                        Ok(installer_path) => {
                            if let Err(err) = open::that(&installer_path) {
                                self.toolbox_state.app_update_error = Some(format!(
                                    "安装包已下载到 {}，但启动失败: {err}",
                                    installer_path.display()
                                ));
                            } else {
                                self.toolbox_state.app_update_error = None;
                                self.toolbox_state.app_update_message = Some(format!(
                                    "已启动安装程序（{}），请按向导完成覆盖安装",
                                    installer_path.display()
                                ));
                                self.show_toast_kind(ToastKind::Success, "已启动安装程序，请按提示完成更新");
                            }
                        }
                        Err(err) => {
                            self.toolbox_state.app_update_error = Some(format!("下载安装包失败: {err}"));
                        }
                    }
                }
                EngineEvent::ProbeFinished {
                    seq,
                    result,
                    used_firefox_fallback,
                } => {
                    if seq != self.probe_state.probe_seq {
                        continue;
                    }
                    self.probe_state.probing = false;
                    match *result {
                        Ok(info) => {
                            self.probe_state.probe_error = None;
                            self.probe_state.stream_filter = tab_probe::StreamFilter::All;
                            self.probe_state.probed_info = Some(info);
                            self.probe_state.used_firefox_cookies = used_firefox_fallback;
                            if used_firefox_fallback {
                                self.show_toast_kind(ToastKind::Info, "已借用本地 Firefox 登录态完成解析");
                            }
                        }
                        Err(err) => {
                            self.probe_state.probed_info = None;
                            self.probe_state.show_stream_selector = false;
                            self.probe_state.used_firefox_cookies = false;
                            self.probe_state.probe_error = Some(err);
                        }
                    }
                }
                EngineEvent::EnqueueValidated {
                    seq,
                    url,
                    title,
                    extractor,
                    thumbnail,
                    engine_kind,
                    used_firefox_fallback,
                    options,
                } => {
                    if seq != self.probe_state.validation_seq {
                        continue;
                    }
                    self.probe_state.pending_validations = self.probe_state.pending_validations.saturating_sub(1);
                    let display_title = title.clone();
                    let enqueued = self
                        .enqueue_task(url, title, extractor, thumbnail, false, *options, Some(engine_kind))
                        .is_some();

                    let is_batch = self
                        .validation_batch
                        .as_ref()
                        .is_some_and(|b| b.seq == seq && b.is_batch);
                    if is_batch {
                        if let Some(batch) = self.validation_batch.as_mut() {
                            let (should_switch, summary) = if enqueued {
                                batch.record_success(self.tab)
                            } else {
                                (false, batch.record_failure())
                            };
                            if should_switch {
                                self.tab = AppTab::Queue;
                            }
                            if let Some((kind, msg)) = summary {
                                self.validation_batch = None;
                                self.show_toast_kind(kind, msg);
                            }
                        }
                    } else {
                        self.validation_batch = None;
                        if enqueued {
                            self.tab = AppTab::Queue;
                            if used_firefox_fallback {
                                self.show_toast_kind(
                                    ToastKind::Success,
                                    format!("已借用 Firefox 登录态加入队列: {display_title}"),
                                );
                            } else {
                                self.show_toast_kind(ToastKind::Success, format!("已加入下载队列: {display_title}"));
                            }
                        }
                    }
                }
                EngineEvent::EnqueueRejected { seq, url, reason } => {
                    if seq != self.probe_state.validation_seq {
                        continue;
                    }
                    self.probe_state.pending_validations = self.probe_state.pending_validations.saturating_sub(1);
                    let is_batch = self
                        .validation_batch
                        .as_ref()
                        .is_some_and(|b| b.seq == seq && b.is_batch);
                    if is_batch {
                        if let Some(batch) = self.validation_batch.as_mut()
                            && let Some((kind, msg)) = batch.record_failure()
                        {
                            self.validation_batch = None;
                            self.show_toast_kind(kind, msg);
                        }
                        continue;
                    }
                    self.validation_batch = None;
                    if reason == "操作已取消" {
                        continue;
                    }
                    if self.probe_state.url_input.trim() == url {
                        self.probe_state.probed_info = None;
                        self.probe_state.show_stream_selector = false;
                        self.probe_state.probe_error = Some(reason);
                    } else {
                        self.show_toast_kind(ToastKind::Error, format!("无效的媒体链接，未加入队列: {reason}"));
                    }
                }
                EngineEvent::ClipboardUrlDetected(url) => {
                    let already_in_input = url == self.probe_state.url_input.trim();
                    let already_probed = self
                        .probe_state
                        .probed_info
                        .as_ref()
                        .is_some_and(|i| i.webpage_url == url);
                    if !self.probe_state.probing && !already_in_input && !already_probed {
                        self.probe_state.url_input = url.clone();
                        self.tab = AppTab::Probe;
                        if !self.binaries_checked {
                            self.show_toast_kind(ToastKind::Info, "已捕获剪贴板链接，正在检测内核环境...");
                        } else if self.binaries.ytdlp_path.is_none() {
                            if looks_like_direct_media_url(&url) {
                                self.show_toast_kind(
                                    ToastKind::Info,
                                    "已捕获剪贴板直链，未安装 yt-dlp，可直接按回车或点击「直接下载」",
                                );
                            } else {
                                self.show_toast_kind(
                                    ToastKind::Warn,
                                    "已捕获剪贴板链接，需先安装 yt-dlp.exe 后才可解析",
                                );
                            }
                        } else {
                            self.start_probe(url);
                            self.show_toast_kind(ToastKind::Info, "已捕获剪贴板链接并开始解析");
                        }
                    }
                }
                EngineEvent::TaskThumbnailUpdated { task_id, thumbnail } => {
                    if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                        task.thumbnail = Some(thumbnail);
                        self.persist_queue_now();
                    }
                }
                EngineEvent::LockedFileResolved {
                    task_id,
                    target_path,
                    temp_path,
                    stage_label,
                    result,
                } => match result {
                    Ok(sz) => {
                        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                            task.output_path = Some(target_path.clone());
                            task.status = TaskStatus::Completed;
                            task.completed_at = Some(Utc::now());
                            task.progress.percent = 100.0;
                            task.progress.downloaded_bytes = sz;
                            task.progress.total_bytes = Some(sz);
                            task.progress.stage_label = stage_label.clone();
                        }
                        self.persist_queue_now();
                        let name = target_path
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| target_path.display().to_string());
                        self.show_toast_kind(ToastKind::Success, format!("{stage_label}: {name}"));
                    }
                    Err(err) => {
                        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                            task.status = TaskStatus::FileLocked {
                                target_path,
                                temp_path: Some(temp_path),
                            };
                            task.progress.stage_label = "目标文件被占用，等待处理".to_string();
                        }
                        self.show_toast_kind(ToastKind::Warn, format!("保存文件失败（可能仍被占用）: {err}"));
                    }
                },
                EngineEvent::Worker(wev) => {
                    self.handle_worker_event(wev);
                }
            }
        }
    }

    fn handle_worker_event(&mut self, ev: WorkerEvent) {
        match ev {
            WorkerEvent::StatusChanged { task_id, status } => {
                if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                    if let TaskStatus::PostProcessing(ref stage) = status {
                        task.progress.stage_label = stage.clone();
                    }
                    task.status = status;
                    self.persist_queue_now();
                }
            }
            WorkerEvent::Progress { task_id, mut progress } => {
                if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                    if task.status.is_active() {
                        if progress.speed_bytes_per_sec.is_none() {
                            progress.speed_bytes_per_sec = task.progress.speed_bytes_per_sec;
                        }
                        if progress.eta_seconds.is_none() {
                            progress.eta_seconds = task.progress.eta_seconds;
                        }
                    }
                    task.progress = progress;
                    self.queue_progress_dirty = true;
                }
            }
            WorkerEvent::OutputFile { task_id, path } => {
                if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                    update_title_from_output_path(task, &path);
                    task.output_path = Some(path);
                    self.persist_queue_now();
                }
            }
            WorkerEvent::LogLine { task_id, line } => {
                if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                    task.push_log(line);
                }
            }
            WorkerEvent::Finished {
                task_id,
                final_path,
                file_size,
                error,
                was_paused,
                was_cancelled,
            } => {
                if was_cancelled {
                    let before = self.tasks.len();
                    self.tasks.retain(|t| t.id != task_id);
                    if self.tasks.len() != before {
                        self.engine.delete_task_logs(vec![task_id]);
                        self.persist_queue_now();
                    }
                    return;
                }
                let mut logs_to_save = None;
                let mut found = false;
                if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                    found = true;
                    if let Some(p) = final_path {
                        update_title_from_output_path(task, &p);
                        task.output_path = Some(p);
                    }
                    if was_paused {
                        task.status = TaskStatus::Paused;
                        task.progress.speed_bytes_per_sec = None;
                        task.progress.eta_seconds = None;
                        task.progress.stage_label = "已暂停（支持断点续传）".to_string();
                    } else if let Some(err) = error {
                        task.progress.speed_bytes_per_sec = None;
                        task.progress.eta_seconds = None;
                        task.push_log(format!("[ERROR] {err}"));

                        if can_auto_retry_with_firefox_cookies(&task.url, &err, &task.options)
                            && has_firefox_cookie_db()
                        {
                            task.options.cookie_browser = CookieBrowser::Firefox;
                            task.command_preview = build_task_command_preview(
                                &task.url,
                                &task.options,
                                task.engine_kind,
                                self.binaries.ytdlp_path.as_deref(),
                                self.binaries.ffmpeg_path.as_deref(),
                            );
                            task.status = TaskStatus::Queued;
                            task.progress.stage_label = "使用 Firefox Cookie 重试中...".to_string();
                            let retry_reason = if is_vimeo_url(&task.url) {
                                "检测到 Vimeo 需要登录态，自动追加 --cookies-from-browser firefox 重试"
                            } else if is_instagram_url(&task.url) {
                                "检测到 Instagram 需要登录态，自动追加 --cookies-from-browser firefox 重试"
                            } else {
                                "检测到 YouTube 人机验证，自动追加 --cookies-from-browser firefox 重试"
                            };
                            task.push_log(format!("[INFO] {retry_reason}"));
                            let retry_url = task.url.clone();
                            let retry_opts = task.options.clone();
                            let retry_engine = task.engine_kind;
                            let retry_is_live = task.is_live;
                            self.persist_queue_now();
                            self.engine.enqueue_download(
                                task_id,
                                retry_url,
                                retry_opts,
                                retry_engine,
                                self.binaries.ytdlp_path.clone(),
                                self.binaries.ffmpeg_path.clone(),
                                retry_is_live,
                            );
                            return;
                        }

                        if let Some((target_path, temp_path)) = parse_file_lock_error(&err, task.output_path.as_deref())
                        {
                            task.output_path = Some(target_path.clone());
                            task.status = TaskStatus::FileLocked { target_path, temp_path };
                            task.progress.stage_label = "目标文件被占用".to_string();
                        } else {
                            if task.output_path.as_ref().is_some_and(|p| !p.exists()) {
                                task.output_path = None;
                            }
                            task.status = TaskStatus::Failed(err);
                            task.progress.stage_label = "下载出错".to_string();
                        }
                    } else {
                        task.status = TaskStatus::Completed;
                        task.completed_at = Some(Utc::now());
                        task.progress.percent = 100.0;
                        task.progress.speed_bytes_per_sec = None;
                        task.progress.eta_seconds = Some(0);
                        if task.progress.effective_outcome() == CompletionOutcome::Normal {
                            if let Some(expected_ext) = task.options.expected_video_container_ext()
                                && let Some(actual_ext) = task
                                    .output_path
                                    .as_deref()
                                    .and_then(|p| p.extension())
                                    .and_then(|e| e.to_str())
                                && !actual_ext.eq_ignore_ascii_case(expected_ext)
                            {
                                task.progress.outcome_kind = CompletionOutcome::PreservedMaster;
                                task.progress.stage_label = format!(
                                    "未封装为 {}，已保留原始母版 (.{})",
                                    expected_ext.to_ascii_uppercase(),
                                    actual_ext.to_ascii_lowercase()
                                );
                            } else {
                                task.progress.stage_label = "已完成".to_string();
                            }
                        }
                        if let Some(sz) = file_size {
                            task.progress.downloaded_bytes = sz;
                            task.progress.total_bytes = Some(sz);
                        }
                    }
                    logs_to_save = Some(task.logs.clone());
                }
                if found {
                    self.persist_queue_now();
                    if let Some(logs) = logs_to_save {
                        self.engine.save_task_logs(task_id, logs);
                    }
                }
            }
        }
    }

    fn reset_probe_options_to_template(&mut self) {
        let template_opts = self
            .probe_state
            .selected_preset_name
            .as_deref()
            .and_then(|name| {
                self.config
                    .saved_presets
                    .iter()
                    .find(|p| p.name == name)
                    .map(|p| p.options.clone())
            })
            .unwrap_or_else(|| self.config.default_options.clone());
        self.probe_state.preset_options = Some(template_opts);
    }

    fn start_probe(&mut self, url: String) {
        self.probe_state.probe_history.clear();
        self.start_probe_inner(url);
    }

    fn start_probe_inner(&mut self, url: String) {
        if !self.binaries_checked {
            self.show_toast_kind(ToastKind::Warn, "正在检测内核环境，请稍候片刻再解析");
            return;
        }
        if self.toolbox_state.installing_ytdlp || self.engine.is_ytdlp_updating() {
            self.show_toast_kind(ToastKind::Warn, "正在更新 yt-dlp 内核，请稍候完成后再解析");
            return;
        }
        if self.binaries.ytdlp_path.is_none() {
            self.show_toast_kind(
                ToastKind::Warn,
                "未检测到 yt-dlp.exe，请先前往「内核与环境」安装，或使用「直接下载」",
            );
            return;
        }
        let is_new_url = self
            .probe_state
            .probed_info
            .as_ref()
            .is_none_or(|i| i.webpage_url != url);
        self.probe_state.probing = true;
        self.probe_state.probe_seq = self.probe_state.probe_seq.wrapping_add(1);
        self.probe_state.probe_error = None;
        self.probe_state.used_firefox_cookies = false;
        self.probe_state.show_stream_selector = false;
        if is_new_url || self.probe_state.preset_options.is_none() {
            self.reset_probe_options_to_template();
        }
        let active_opts = self
            .probe_state
            .preset_options
            .get_or_insert_with(|| self.config.default_options.clone());
        if active_opts.selected_video_format_id.is_some() || active_opts.selected_audio_format_id.is_some() {
            active_opts.clear_selected_streams();
        }
        let probe_opts = active_opts.clone();
        self.engine.probe(
            self.probe_state.probe_seq,
            url,
            probe_opts,
            self.binaries.ytdlp_path.clone(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_task(
        &mut self,
        url: String,
        title: String,
        extractor: Option<String>,
        thumbnail: Option<String>,
        is_live: bool,
        options: DownloadOptions,
        engine_override: Option<EngineKind>,
    ) -> Option<uuid::Uuid> {
        if !self.binaries_checked {
            self.show_toast_kind(ToastKind::Warn, "正在检测内核环境，请稍候片刻再加入队列");
            return None;
        }
        let engine_kind = if let Some(kind) = engine_override {
            kind
        } else if self.binaries.ytdlp_path.is_some() {
            EngineKind::YtDlp
        } else if looks_like_direct_media_url(&url) {
            EngineKind::NativeHttp
        } else {
            self.show_toast_kind(ToastKind::Warn, "未检测到 yt-dlp.exe，请前往「内核与环境」一键安装");
            self.tab = AppTab::Toolbox;
            return None;
        };

        let cmd_preview = build_task_command_preview(
            &url,
            &options,
            engine_kind,
            self.binaries.ytdlp_path.as_deref(),
            self.binaries.ffmpeg_path.as_deref(),
        );

        let task = DownloadTask::new(
            url.clone(),
            title,
            extractor,
            thumbnail,
            options.clone(),
            cmd_preview,
            engine_kind,
        )
        .with_live(is_live);
        let task_id = task.id;
        self.tasks.push(task);
        self.queue_state.sub_tab = QueueSubTab::Downloading;
        self.persist_queue_now();

        self.engine.enqueue_download(
            task_id,
            url,
            options,
            engine_kind,
            self.binaries.ytdlp_path.clone(),
            self.binaries.ffmpeg_path.clone(),
            is_live,
        );
        Some(task_id)
    }

    fn enqueue_playlist_selected(&mut self, info: VideoInfo, mut options: DownloadOptions) {
        let selected: Vec<_> = info.entries.iter().filter(|e| e.selected).collect();
        if selected.is_empty() {
            return;
        }
        if options.quality_preset != QualityPreset::CustomFormat || options.custom_format_expr.trim().is_empty() {
            options.clear_selected_streams();
        }
        for entry in selected {
            let mut entry_opts = options.clone();
            entry_opts.output_template = expand_playlist_template(&entry_opts.output_template, &info, entry.index);
            let has_direct_entry_url = entry.url.starts_with("http://") || entry.url.starts_with("https://");
            let entry_url = if has_direct_entry_url {
                entry_opts.playlist_mode = crate::config::PlaylistMode::SingleVideo;
                entry_opts.playlist_items.clear();
                entry.url.clone()
            } else {
                info.webpage_url.clone()
            };
            let needs_entry_thumb = entry.thumbnail.is_none() && has_direct_entry_url;
            let task_id = self.enqueue_task(
                entry_url.clone(),
                format!("#{:02} {}", entry.index, entry.title),
                info.extractor_key.clone().or(info.extractor.clone()),
                entry.thumbnail.clone().or_else(|| info.thumbnail.clone()),
                false,
                entry_opts.clone(),
                None,
            );
            if needs_entry_thumb && let Some(task_id) = task_id {
                self.engine
                    .resolve_task_thumbnail(task_id, entry_url, entry_opts, self.binaries.ytdlp_path.clone());
            }
        }
        self.tab = AppTab::Queue;
        self.show_toast_kind(ToastKind::Success, "已将选中的播放列表条目加入队列");
    }

    fn sample_bandwidth(&mut self) {
        if self.last_speed_sample.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.last_speed_sample = Instant::now();
        let total_speed: f64 = self
            .tasks
            .iter()
            .filter(|t| t.status.is_active())
            .filter_map(|t| t.progress.speed_bytes_per_sec)
            .sum();
        if self.speed_history.len() >= 120 {
            self.speed_history.pop_front();
        }
        self.speed_history.push_back(total_speed);
    }
}

impl Drop for WinYtdlpApp {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl eframe::App for WinYtdlpApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_inside(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown();
    }
}

impl egui_software_backend::App for WinYtdlpApp {
    fn ui(&mut self, ui: &mut egui::Ui, _backend: &mut egui_software_backend::SoftwareBackend) {
        self.render_inside(ui);
    }
}

impl WinYtdlpApp {
    fn render_inside(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.drain_engine_events();
        self.sample_bandwidth();

        if self.queue_progress_dirty && self.last_queue_progress_flush.elapsed() >= Duration::from_secs(2) {
            self.persist_queue_now();
        }

        if self.tasks.iter().any(|t| t.status.is_active())
            || self.toolbox_state.installing_ytdlp
            || self.toolbox_state.installing_ffmpeg
        {
            ctx.request_repaint_after(Duration::from_millis(450));
        }

        let palette = Palette::from_dark(self.config.dark_mode);
        let sidebar_collapsed = self.config.sidebar_collapsed;

        // Left navigation sidebar
        egui::Panel::left("nav_sidebar")
            .resizable(false)
            .exact_size(if sidebar_collapsed { 74.0 } else { 216.0 })
            .show_separator_line(false)
            .frame(
                egui::Frame::NONE
                    .fill(palette.bg_sidebar)
                    .stroke(Stroke::NONE)
                    .inner_margin(if sidebar_collapsed {
                        Margin::symmetric(10, 14)
                    } else {
                        Margin::same(14)
                    }),
            )
            .show_inside(ui, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 30.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        if sidebar_collapsed {
                            ui.centered_and_justified(|ui| {
                                ui.add(
                                    egui::Image::new(egui::include_image!("../../assets/sidebar_icon.png"))
                                        .fit_to_exact_size(egui::vec2(28.0, 28.0)),
                                );
                            });
                        } else {
                            ui.add(
                                egui::Image::new(egui::include_image!("../../assets/sidebar_icon.png"))
                                    .fit_to_exact_size(egui::vec2(26.0, 26.0)),
                            );
                            ui.label(RichText::new("WinYtdlp").size(22.0).strong().color(palette.accent));
                        }
                    },
                );
                ui.add_space(14.0);

                let downloading_tab_count = self
                    .tasks
                    .iter()
                    .filter(|t| !matches!(t.status, TaskStatus::Completed))
                    .count();
                let nav_items = [
                    (AppTab::Probe, NavIcon::Probe, "新建与解析"),
                    (AppTab::Queue, NavIcon::Queue, "下载队列"),
                    (AppTab::Settings, NavIcon::Settings, "进阶配置"),
                    (AppTab::Toolbox, NavIcon::Toolbox, "内核与环境"),
                ];

                for (target, icon, label) in nav_items {
                    let selected = self.tab == target;
                    let item_id = ui.id().with(("nav_item", format!("{target:?}")));
                    let hovered = !selected && ui.ctx().read_response(item_id).is_some_and(|r| r.hovered());
                    let fill = if selected {
                        palette.accent_soft
                    } else if hovered {
                        palette.accent_soft.gamma_multiply(0.45)
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let stroke = if selected {
                        Stroke::new(1.2_f32, palette.accent)
                    } else if hovered {
                        Stroke::new(1.2_f32, palette.accent.gamma_multiply(0.6))
                    } else {
                        Stroke::new(1.2_f32, egui::Color32::TRANSPARENT)
                    };
                    let text_col = if selected { palette.accent } else { palette.text_primary };

                    let frame_resp = egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(if sidebar_collapsed { 10 } else { 8 }))
                        .inner_margin(if sidebar_collapsed {
                            Margin::symmetric(0, 11)
                        } else {
                            Margin::symmetric(14, 11)
                        })
                        .show(ui, |ui| {
                            let row_w = ui.available_width();
                            ui.set_width(row_w);
                            if sidebar_collapsed {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(row_w, 22.0),
                                    egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                                    |ui| {
                                        paint_nav_icon(ui, icon, text_col);
                                    },
                                );
                            } else {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(row_w, 22.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 10.0;
                                        paint_nav_icon(ui, icon, text_col);
                                        ui.add(
                                            egui::Label::new(RichText::new(label).size(15.0).strong().color(text_col))
                                                .selectable(false),
                                        );
                                        if target == AppTab::Queue && downloading_tab_count > 0 {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                badge(
                                                    ui,
                                                    &downloading_tab_count.to_string(),
                                                    palette.accent,
                                                    palette.accent_soft,
                                                );
                                            });
                                        }
                                    },
                                );
                            }
                        });
                    if sidebar_collapsed && target == AppTab::Queue && downloading_tab_count > 0 {
                        let dot_pos = egui::pos2(
                            frame_resp.response.rect.right() - 10.0,
                            frame_resp.response.rect.top() + 9.0,
                        );
                        ui.painter().circle_filled(dot_pos, 3.5, palette.accent);
                    }
                    let mut resp = ui
                        .interact(frame_resp.response.rect, item_id, egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if sidebar_collapsed {
                        let tip = if target == AppTab::Queue && downloading_tab_count > 0 {
                            format!("{label} ({downloading_tab_count})")
                        } else {
                            label.to_string()
                        };
                        resp = resp.on_hover_text(tip);
                    }
                    if resp.clicked() {
                        self.tab = target;
                    }
                    ui.add_space(6.0);
                }

                egui::Panel::bottom("sidebar_footer")
                    .frame(egui::Frame::NONE)
                    .show_separator_line(false)
                    .show_inside(ui, |ui| {
                        if sidebar_collapsed {
                            let (theme_icon, theme_tip) = if self.config.dark_mode {
                                (NavIcon::Sun, "切换为浅色主题")
                            } else {
                                (NavIcon::Moon, "切换为深色主题")
                            };
                            if sidebar_collapsed_icon_btn(
                                ui,
                                palette,
                                "sidebar_theme_toggle_collapsed",
                                theme_icon,
                                None,
                                theme_tip,
                            ) {
                                self.config.dark_mode = !self.config.dark_mode;
                                let new_pal = Palette::from_dark(self.config.dark_mode);
                                apply_theme(&ctx, new_pal);
                                if !self.config_read_blocked {
                                    let _ = self.config.save();
                                }
                            }

                            ui.add_space(2.0);
                            if sidebar_collapsed_icon_btn(
                                ui,
                                palette,
                                "sidebar_expand_btn",
                                NavIcon::SidebarExpand,
                                None,
                                "展开侧边栏",
                            ) {
                                self.config.sidebar_collapsed = false;
                                if !self.config_read_blocked {
                                    let _ = self.config.save();
                                }
                            }
                            return;
                        }

                        let status_card_id = ui.id().with("sidebar_kernel_status_card");
                        let status_hovered = ui.ctx().read_response(status_card_id).is_some_and(|r| r.hovered());
                        let status_stroke = if status_hovered {
                            Stroke::new(1.0_f32, palette.accent.gamma_multiply(0.7))
                        } else {
                            Stroke::new(1.0_f32, palette.border)
                        };
                        let status_frame_resp = egui::Frame::NONE
                            .fill(palette.bg_card)
                            .stroke(status_stroke)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new("内核状态")
                                            .size(11.5)
                                            .strong()
                                            .color(palette.text_secondary),
                                    )
                                    .selectable(false),
                                );
                                let ytdlp_lbl = if self.binaries.ytdlp_path.is_some() {
                                    "● yt-dlp 已就绪"
                                } else {
                                    "○ yt-dlp 未安装"
                                };
                                let ytdlp_col = if self.binaries.ytdlp_path.is_some() {
                                    palette.success
                                } else {
                                    palette.warning
                                };
                                ui.add(
                                    egui::Label::new(RichText::new(ytdlp_lbl).size(11.5).color(ytdlp_col))
                                        .selectable(false),
                                );

                                let ff_lbl = if self.binaries.ffmpeg_path.is_some() {
                                    "● ffmpeg 已就绪"
                                } else {
                                    "○ ffmpeg 未安装"
                                };
                                let ff_col = if self.binaries.ffmpeg_path.is_some() {
                                    palette.success
                                } else {
                                    palette.warning
                                };
                                ui.add(
                                    egui::Label::new(RichText::new(ff_lbl).size(11.5).color(ff_col)).selectable(false),
                                );

                                let is_gpu = self.render_mode.contains("GPU");
                                let render_lbl = if is_gpu {
                                    "● 渲染：GPU 加速"
                                } else {
                                    "● 渲染：CPU 软件"
                                };
                                let render_col = if is_gpu {
                                    palette.success
                                } else {
                                    palette.text_secondary
                                };
                                ui.add(
                                    egui::Label::new(RichText::new(render_lbl).size(11.5).color(render_col))
                                        .selectable(false),
                                );
                            });
                        if ui
                            .interact(status_frame_resp.response.rect, status_card_id, egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("点击前往「内核与环境」")
                            .clicked()
                        {
                            self.tab = AppTab::Toolbox;
                        }

                        ui.add_space(8.0);
                        let (theme_icon, theme_btn_label) = if self.config.dark_mode {
                            (NavIcon::Sun, "切换为浅色主题")
                        } else {
                            (NavIcon::Moon, "切换为深色主题")
                        };
                        if sidebar_footer_menu_row(
                            ui,
                            palette,
                            "sidebar_theme_toggle",
                            theme_icon,
                            palette.text_secondary,
                            theme_btn_label,
                        ) {
                            self.config.dark_mode = !self.config.dark_mode;
                            let new_pal = Palette::from_dark(self.config.dark_mode);
                            apply_theme(&ctx, new_pal);
                            if !self.config_read_blocked {
                                let _ = self.config.save();
                            }
                        }

                        ui.add_space(2.0);
                        if sidebar_footer_menu_row(
                            ui,
                            palette,
                            "sidebar_collapse_btn",
                            NavIcon::SidebarCollapse,
                            palette.text_secondary,
                            "收起侧边栏",
                        ) {
                            self.config.sidebar_collapsed = true;
                            if !self.config_read_blocked {
                                let _ = self.config.save();
                            }
                        }
                    });
            });

        // Main central panel
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(palette.bg_canvas).inner_margin(Margin::same(16)))
            .show_inside(ui, |ui| {
                if self.tab == AppTab::Settings {
                    let is_dirty = self.has_unsaved_settings();
                    let actions =
                        render_settings_tab(ui, palette, &mut self.settings_state, &mut self.config, is_dirty);
                    self.handle_settings_actions(actions);
                } else if self.tab == AppTab::Queue {
                    let actions = render_queue_tab(
                        ui,
                        palette,
                        &mut self.queue_state,
                        &mut self.tasks,
                        &mut self.config.max_concurrent_downloads,
                        &self.speed_history,
                    );
                    self.handle_queue_actions(actions);
                } else {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| match self.tab {
                            AppTab::Probe => {
                                let ytdlp_ready = !self.binaries_checked || self.binaries.ytdlp_path.is_some();
                                let actions = render_probe_tab(
                                    ui,
                                    palette,
                                    &mut self.probe_state,
                                    &self.config.default_options,
                                    &self.config.saved_presets,
                                    ytdlp_ready,
                                );
                                self.handle_probe_actions(actions);
                            }
                            AppTab::Queue | AppTab::Settings => unreachable!(),
                            AppTab::Toolbox => {
                                let ytdlp_in_use = self.is_ytdlp_in_use();
                                let ffmpeg_in_use = self.is_ffmpeg_in_use();
                                let actions = render_toolbox_tab(
                                    ui,
                                    palette,
                                    &mut self.toolbox_state,
                                    ToolboxContext {
                                        binaries: &self.binaries,
                                        config: &self.config,
                                        render_mode: self.render_mode,
                                        ytdlp_in_use,
                                        ffmpeg_in_use,
                                    },
                                );
                                self.handle_toolbox_actions(actions);
                            }
                        });
                }
            });

        self.toasts.show(&ctx, ToastTheme::from_dark(palette.dark));
    }
}

impl WinYtdlpApp {
    fn handle_probe_actions(&mut self, actions: Vec<ProbeAction>) {
        for act in actions {
            match act {
                ProbeAction::StartProbe(url) => {
                    self.probe_state.url_input = url.clone();
                    self.start_probe(url);
                }
                ProbeAction::CancelActive => {
                    self.probe_state.probing = false;
                    self.probe_state.pending_validations = 0;
                    self.probe_state.validation_seq = self.probe_state.validation_seq.wrapping_add(1);
                    self.validation_batch = None;
                    self.engine.cancel_active_probe_and_validations();
                    self.show_toast_kind(ToastKind::Info, "已取消当前解析或校验操作");
                }
                ProbeAction::DrillDown(url) => {
                    if let Some(prev) = self.probe_state.probed_info.clone() {
                        self.probe_state
                            .probe_history
                            .push((self.probe_state.url_input.clone(), prev));
                    }
                    self.probe_state.url_input = url.clone();
                    self.start_probe_inner(url);
                }
                ProbeAction::GoBack => {
                    if self.probe_state.probing {
                        self.probe_state.pending_validations = 0;
                        self.probe_state.validation_seq = self.probe_state.validation_seq.wrapping_add(1);
                        self.validation_batch = None;
                        self.engine.cancel_active_probe_and_validations();
                    }
                    if let Some((prev_url, prev_info)) = self.probe_state.probe_history.pop() {
                        self.probe_state.probing = false;
                        self.probe_state.probe_seq = self.probe_state.probe_seq.wrapping_add(1);
                        self.probe_state.probe_error = None;
                        self.probe_state.url_input = prev_url;
                        self.probe_state.probed_info = Some(prev_info);
                    }
                }
                ProbeAction::EnqueueSingle {
                    url,
                    title,
                    extractor,
                    thumbnail,
                    is_live,
                    options,
                } => {
                    if title == url {
                        if !self.binaries_checked {
                            self.show_toast_kind(ToastKind::Warn, "正在检测内核环境，请稍候片刻再加入队列");
                        } else if (self.toolbox_state.installing_ytdlp || self.engine.is_ytdlp_updating())
                            && !looks_like_direct_media_url(&url)
                        {
                            self.show_toast_kind(ToastKind::Warn, "正在更新 yt-dlp 内核，请稍候完成后再加入队列");
                        } else if self.binaries.ytdlp_path.is_none() && !looks_like_direct_media_url(&url) {
                            self.show_toast_kind(ToastKind::Warn, "未检测到 yt-dlp.exe，请前往「内核与环境」一键安装");
                            self.tab = AppTab::Toolbox;
                        } else {
                            self.probe_state.validation_seq = self.probe_state.validation_seq.wrapping_add(1);
                            let seq = self.probe_state.validation_seq;
                            self.probe_state.pending_validations = 1;
                            self.validation_batch = Some(ValidationBatchState::new_single(seq));
                            self.engine.validate_and_prepare_enqueue(
                                seq,
                                url,
                                *options,
                                self.binaries.ytdlp_path.clone(),
                            );
                            self.show_toast_kind(ToastKind::Info, "正在校验链接并加入下载队列...");
                        }
                    } else {
                        let mut task_opts = *options;
                        if self.probe_state.used_firefox_cookies
                            && task_opts.cookie_browser == CookieBrowser::None
                            && task_opts.cookies_file.trim().is_empty()
                        {
                            task_opts.cookie_browser = CookieBrowser::Firefox;
                        }
                        let active_paths: Vec<std::path::PathBuf> = self
                            .tasks
                            .iter()
                            .filter(|t| !matches!(t.status, TaskStatus::Completed | TaskStatus::Failed(_)))
                            .filter_map(|t| t.output_path.clone().or_else(|| t.predicted_output_path.clone()))
                            .collect();
                        let predicted_path = self
                            .probe_state
                            .probed_info
                            .as_ref()
                            .filter(|info| info.webpage_url == url)
                            .and_then(|info| {
                                crate::engine::downloader::resolve_probe_output_path(
                                    info,
                                    &mut task_opts,
                                    &active_paths,
                                )
                            });
                        if let Some(task_id) =
                            self.enqueue_task(url, title, extractor, thumbnail, is_live, task_opts, None)
                        {
                            if let Some(t) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                                t.predicted_output_path = predicted_path;
                            }
                            self.tab = AppTab::Queue;
                            self.show_toast_kind(ToastKind::Success, "已加入下载队列");
                        }
                    }
                }
                ProbeAction::EnqueueBatchUrls {
                    urls,
                    options,
                    skipped_note,
                } => {
                    if urls.is_empty() {
                        continue;
                    }
                    if !self.binaries_checked {
                        self.show_toast_kind(ToastKind::Warn, "正在检测内核环境，请稍候片刻再加入队列");
                        continue;
                    }
                    if (self.toolbox_state.installing_ytdlp || self.engine.is_ytdlp_updating())
                        && urls.iter().any(|u| !looks_like_direct_media_url(u))
                    {
                        self.show_toast_kind(ToastKind::Warn, "正在更新 yt-dlp 内核，请稍候完成后再加入队列");
                        continue;
                    }
                    let mut to_validate = Vec::with_capacity(urls.len());
                    let mut missing_ytdlp_count = 0usize;
                    for url in urls {
                        if self.binaries.ytdlp_path.is_some() || looks_like_direct_media_url(&url) {
                            to_validate.push(url);
                        } else {
                            missing_ytdlp_count += 1;
                        }
                    }
                    if to_validate.is_empty() {
                        self.show_toast_kind(ToastKind::Warn, "未检测到 yt-dlp.exe，请前往「内核与环境」一键安装");
                        self.tab = AppTab::Toolbox;
                        continue;
                    }

                    let total = to_validate.len() + missing_ytdlp_count;
                    self.probe_state.validation_seq = self.probe_state.validation_seq.wrapping_add(1);
                    let seq = self.probe_state.validation_seq;
                    self.probe_state.pending_validations = to_validate.len();
                    self.validation_batch = Some(ValidationBatchState::new_batch(seq, total, missing_ytdlp_count));
                    for url in to_validate {
                        self.engine.validate_and_prepare_enqueue(
                            seq,
                            url,
                            (*options).clone(),
                            self.binaries.ytdlp_path.clone(),
                        );
                    }
                    if let Some(note) = skipped_note {
                        self.show_toast_kind(
                            ToastKind::Warn,
                            format!("已跳过 {note}，开始校验其余 {total} 条链接..."),
                        );
                    } else {
                        self.show_toast_kind(ToastKind::Info, format!("开始校验 {total} 条链接..."));
                    }
                }
                ProbeAction::EnqueuePlaylistSelected { info, options } => {
                    let mut task_opts = *options;
                    if self.probe_state.used_firefox_cookies
                        && task_opts.cookie_browser == CookieBrowser::None
                        && task_opts.cookies_file.trim().is_empty()
                    {
                        task_opts.cookie_browser = CookieBrowser::Firefox;
                    }
                    self.enqueue_playlist_selected(*info, task_opts);
                }
                ProbeAction::CopyError(err) => {
                    self.copy_to_clipboard_raw(&err, true);
                }
                ProbeAction::ShowToast(msg) => {
                    self.show_toast(msg);
                }
                ProbeAction::OpenToolbox => {
                    self.tab = AppTab::Toolbox;
                }
            }
        }
    }

    fn handle_queue_actions(&mut self, actions: Vec<QueueAction>) {
        for act in actions {
            match act {
                QueueAction::Pause(id) => {
                    if self.engine.pause_task(id)
                        && let Some(t) = self.tasks.iter_mut().find(|t| t.id == id)
                    {
                        t.progress.stage_label = "正在暂停并清理进程...".to_string();
                    }
                }
                QueueAction::RetryOverwriteLocked(id) => {
                    let locked = self.tasks.iter().find(|t| t.id == id).and_then(|t| {
                        if let TaskStatus::FileLocked { target_path, temp_path } = &t.status {
                            Some((target_path.clone(), temp_path.clone(), t.options.save_dir.clone()))
                        } else {
                            None
                        }
                    });
                    let Some((target_path, temp_opt, save_dir)) = locked else {
                        continue;
                    };

                    if let Some(tmp) = temp_opt.filter(|p| p.exists()) {
                        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
                            task.status = TaskStatus::PostProcessing("正在覆盖保存目标文件...".to_string());
                            task.progress.stage_label = "正在后台覆盖保存...".to_string();
                        }
                        self.engine
                            .resolve_locked_file(id, tmp, target_path, save_dir, true, "已覆盖保存");
                        continue;
                    }

                    if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
                        task.options.overwrite_mode = crate::config::OverwriteMode::ForceOverwrite;
                    }
                    self.handle_queue_actions(vec![QueueAction::ResumeOrRetry(id)]);
                }
                QueueAction::ResumeOrRetry(id) => {
                    let Some(kind) = self.tasks.iter().find(|t| t.id == id).map(|t| t.engine_kind) else {
                        continue;
                    };
                    if !self.can_resume_engine(kind) {
                        continue;
                    }
                    let requeue = self.tasks.iter_mut().find(|t| t.id == id).map(|t| {
                        t.status = TaskStatus::Queued;
                        t.progress.stage_label = "重新排队中".to_string();
                        (t.url.clone(), t.options.clone(), t.engine_kind, t.is_live)
                    });
                    if let Some((url, opts, kind, is_live)) = requeue {
                        self.persist_queue_now();
                        self.engine.enqueue_download(
                            id,
                            url,
                            opts,
                            kind,
                            self.binaries.ytdlp_path.clone(),
                            self.binaries.ffmpeg_path.clone(),
                            is_live,
                        );
                    }
                }
                QueueAction::Prioritize(id) => {
                    let Some(idx) = self.tasks.iter().position(|t| t.id == id) else {
                        continue;
                    };
                    let status = self.tasks[idx].status.clone();
                    let kind = self.tasks[idx].engine_kind;
                    match status {
                        TaskStatus::Queued => {
                            let task = self.tasks.remove(idx);
                            let target_idx = self
                                .tasks
                                .iter()
                                .rposition(|t| t.status.is_active())
                                .map(|i| i + 1)
                                .unwrap_or(0);
                            self.tasks.insert(target_idx, task);
                            self.engine.prioritize_queued_task(id);
                            self.persist_queue_now();
                        }
                        TaskStatus::Paused | TaskStatus::Failed(_) => {
                            if !self.can_resume_engine(kind) {
                                continue;
                            }
                            let mut task = self.tasks.remove(idx);
                            task.status = TaskStatus::Queued;
                            task.progress.stage_label = "优先排队中".to_string();
                            let url = task.url.clone();
                            let opts = task.options.clone();
                            let is_live = task.is_live;
                            let target_idx = self
                                .tasks
                                .iter()
                                .rposition(|t| t.status.is_active())
                                .map(|i| i + 1)
                                .unwrap_or(0);
                            self.tasks.insert(target_idx, task);
                            self.persist_queue_now();
                            self.engine.enqueue_download_priority(
                                id,
                                url,
                                opts,
                                kind,
                                self.binaries.ytdlp_path.clone(),
                                self.binaries.ffmpeg_path.clone(),
                                is_live,
                            );
                        }
                        _ => {}
                    }
                }
                QueueAction::Cancel(id) | QueueAction::Remove(id) => {
                    if let Some((save_dir, extra_temps)) = self
                        .tasks
                        .iter()
                        .find(|t| t.id == id)
                        .map(|t| (t.options.save_dir.clone(), collect_extra_temp_paths(t)))
                    {
                        self.engine.remove_task_and_cleanup(id, save_dir, extra_temps);
                    } else {
                        self.engine.cancel_task(id);
                    }
                    self.tasks.retain(|t| t.id != id);
                    self.queue_state.completed_file_exists.remove(&id);
                    self.engine.delete_task_logs(vec![id]);
                    self.persist_queue_now();
                }
                QueueAction::SaveTempAutoRename(id) => {
                    self.resolve_locked_task(id, false);
                }
                QueueAction::SaveTempAs(id) => {
                    self.resolve_locked_task(id, true);
                }
                QueueAction::PauseAll => {
                    let ids: Vec<_> = self
                        .tasks
                        .iter()
                        .filter(|t| t.status.is_active() || matches!(t.status, TaskStatus::Queued))
                        .map(|t| t.id)
                        .collect();
                    for id in ids {
                        self.engine.pause_task(id);
                        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
                            t.progress.stage_label = "正在暂停并清理进程...".to_string();
                        }
                    }
                }
                QueueAction::ResumeAllPaused => {
                    let needs_ytdlp = self
                        .tasks
                        .iter()
                        .any(|t| matches!(t.status, TaskStatus::Paused) && t.engine_kind == EngineKind::YtDlp);
                    if needs_ytdlp && !self.can_resume_engine(EngineKind::YtDlp) {
                        continue;
                    }
                    let to_resume: Vec<_> = self
                        .tasks
                        .iter_mut()
                        .filter(|t| matches!(t.status, TaskStatus::Paused))
                        .map(|t| {
                            t.status = TaskStatus::Queued;
                            t.progress.stage_label = "重新排队中".to_string();
                            (t.id, t.url.clone(), t.options.clone(), t.engine_kind, t.is_live)
                        })
                        .collect();
                    if !to_resume.is_empty() {
                        self.persist_queue_now();
                        for (id, url, opts, kind, is_live) in to_resume {
                            self.engine.enqueue_download(
                                id,
                                url,
                                opts,
                                kind,
                                self.binaries.ytdlp_path.clone(),
                                self.binaries.ffmpeg_path.clone(),
                                is_live,
                            );
                        }
                    }
                }
                QueueAction::RetryAllFailed => {
                    let needs_ytdlp = self
                        .tasks
                        .iter()
                        .any(|t| matches!(t.status, TaskStatus::Failed(_)) && t.engine_kind == EngineKind::YtDlp);
                    if needs_ytdlp && !self.can_resume_engine(EngineKind::YtDlp) {
                        continue;
                    }
                    let to_retry: Vec<_> = self
                        .tasks
                        .iter_mut()
                        .filter(|t| matches!(t.status, TaskStatus::Failed(_)))
                        .map(|t| {
                            t.status = TaskStatus::Queued;
                            t.progress.stage_label = "重新排队中".to_string();
                            (t.id, t.url.clone(), t.options.clone(), t.engine_kind, t.is_live)
                        })
                        .collect();
                    if !to_retry.is_empty() {
                        self.persist_queue_now();
                        for (id, url, opts, kind, is_live) in to_retry {
                            self.engine.enqueue_download(
                                id,
                                url,
                                opts,
                                kind,
                                self.binaries.ytdlp_path.clone(),
                                self.binaries.ffmpeg_path.clone(),
                                is_live,
                            );
                        }
                    }
                }
                QueueAction::RefreshCompleted => {
                    self.queue_state.completed_file_exists.clear();
                    let mut updated = false;
                    for task in self
                        .tasks
                        .iter_mut()
                        .filter(|t| matches!(t.status, TaskStatus::Completed))
                    {
                        if let Some(path) = task.output_path.as_deref() {
                            let exists = path.exists();
                            self.queue_state.completed_file_exists.insert(task.id, exists);
                            if exists && let Ok(meta) = std::fs::metadata(path) {
                                let sz = meta.len();
                                if task.progress.total_bytes != Some(sz) || task.progress.downloaded_bytes != sz {
                                    task.progress.downloaded_bytes = sz;
                                    task.progress.total_bytes = Some(sz);
                                    updated = true;
                                }
                            }
                        }
                    }
                    if updated {
                        self.persist_queue_now();
                    }
                    self.show_toast_kind(ToastKind::Info, "已刷新已完成列表");
                }
                QueueAction::ClearAllCompleted => {
                    let removed: Vec<_> = self
                        .tasks
                        .iter()
                        .filter(|t| matches!(t.status, TaskStatus::Completed))
                        .map(|t| (t.id, t.options.save_dir.clone()))
                        .collect();
                    let removed_ids: Vec<_> = removed.iter().map(|(id, _)| *id).collect();
                    for (id, save_dir) in removed {
                        self.engine.remove_task_and_cleanup(id, save_dir, Vec::new());
                    }
                    self.tasks.retain(|t| !matches!(t.status, TaskStatus::Completed));
                    self.queue_state.completed_file_exists.clear();
                    self.engine.delete_task_logs(removed_ids);
                    self.persist_queue_now();
                    self.show_toast_kind(ToastKind::Info, "已清空已完成记录");
                }
                QueueAction::CopyUrl(url) => {
                    self.copy_to_clipboard_raw(&url, false);
                }
                QueueAction::CopyError(err) => {
                    self.copy_to_clipboard_raw(&err, true);
                }
                QueueAction::CopyCommand(cmd) => {
                    self.copy_to_clipboard(&cmd, "已复制任务命令");
                }
                QueueAction::CopyLogs(logs) => {
                    if logs.trim().is_empty() {
                        self.show_toast_kind(ToastKind::Warn, "当前暂无日志可复制");
                    } else {
                        self.copy_to_clipboard(&logs, "已复制任务日志");
                    }
                }
                QueueAction::OpenFile(path) => {
                    if !path.exists() {
                        for task in self
                            .tasks
                            .iter()
                            .filter(|t| t.output_path.as_deref() == Some(path.as_path()))
                        {
                            self.queue_state.completed_file_exists.insert(task.id, false);
                        }
                        self.show_toast_kind(ToastKind::Warn, "目标文件或目录不存在（可能已被移动或删除）");
                    } else {
                        let _ = open::that(&path);
                    }
                }
                QueueAction::RevealInExplorer(path) => {
                    if !path.exists() {
                        for task in self
                            .tasks
                            .iter()
                            .filter(|t| t.output_path.as_deref() == Some(path.as_path()))
                        {
                            self.queue_state.completed_file_exists.insert(task.id, false);
                        }
                        self.show_toast_kind(ToastKind::Warn, "目标文件不存在（可能已被移动或删除）");
                    } else {
                        reveal_in_explorer(&path);
                    }
                }
                QueueAction::ConcurrencyChanged(limit) => {
                    self.engine.set_max_concurrent(limit);
                    self.saved_config.max_concurrent_downloads = limit;
                    if !self.config_read_blocked {
                        let _ = self.config.save();
                    }
                }
            }
        }
    }

    fn resolve_locked_task(&mut self, id: uuid::Uuid, ask_dialog: bool) {
        let locked_info = self.tasks.iter().find(|t| t.id == id).and_then(|t| {
            if let TaskStatus::FileLocked { target_path, temp_path } = &t.status {
                Some((target_path.clone(), temp_path.clone(), t.options.save_dir.clone()))
            } else {
                None
            }
        });

        let Some((target_path, Some(temp_path), save_dir)) = locked_info else {
            self.show_toast_kind(ToastKind::Warn, "未找到可用的临时下载文件");
            return;
        };

        let dest = if ask_dialog {
            let suggested = find_next_available_path(&target_path);
            let mut dialog = rfd::FileDialog::new();
            if let Some(parent) = suggested.parent() {
                dialog = dialog.set_directory(parent);
            }
            if let Some(name) = suggested.file_name() {
                dialog = dialog.set_file_name(name.to_string_lossy().as_ref());
            }
            match dialog.save_file() {
                Some(p) => p,
                None => return,
            }
        } else {
            find_next_available_path(&target_path)
        };

        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
            task.status = TaskStatus::PostProcessing("正在另存为目标文件...".to_string());
            task.progress.stage_label = "正在后台写入目标文件...".to_string();
        }
        self.engine
            .resolve_locked_file(id, temp_path, dest, save_dir, false, "已另存为新文件");
    }

    fn has_unsaved_settings(&self) -> bool {
        self.config.default_options != self.saved_config.default_options
            || self.config.saved_presets != self.saved_config.saved_presets
            || self.config.clipboard_monitor != self.saved_config.clipboard_monitor
    }

    fn revert_unsaved_settings(&mut self) {
        self.config.default_options = self.saved_config.default_options.clone();
        self.config.saved_presets = self.saved_config.saved_presets.clone();
        self.config.clipboard_monitor = self.saved_config.clipboard_monitor;
        self.config.max_concurrent_downloads = self.saved_config.max_concurrent_downloads;
    }

    fn handle_settings_actions(&mut self, actions: Vec<SettingsAction>) {
        for act in actions {
            match act {
                SettingsAction::SaveGlobalConfig => match self.config.save() {
                    Ok(()) => {
                        self.config_read_blocked = false;
                        self.saved_config = self.config.clone();
                        self.engine.set_clipboard_monitor(self.saved_config.clipboard_monitor);
                        self.reset_probe_options_to_template();
                        let msg = match self.settings_state.editing_preset_name.as_deref() {
                            Some(name) => format!("模板「{name}」配置已保存到本地"),
                            None => "「通用默认配置」已保存到本地".to_string(),
                        };
                        self.show_toast_kind(ToastKind::Success, msg);
                    }
                    Err(e) => {
                        self.show_toast_kind(ToastKind::Error, format!("保存配置失败: {e:#}"));
                    }
                },
                SettingsAction::SaveAsPreset { name, options } => {
                    // Revert unsaved edits on the source template so saving as a new preset
                    // never pollutes 通用默认配置 or the source template.
                    self.revert_unsaved_settings();
                    self.config.saved_presets.retain(|p| p.name != name);
                    self.config.saved_presets.push(SavedPreset {
                        name: name.clone(),
                        options: *options,
                    });
                    match self.config.save() {
                        Ok(()) => {
                            self.saved_config = self.config.clone();
                            self.settings_state.editing_preset_name = Some(name.clone());
                            self.show_toast_kind(ToastKind::Success, format!("已保存模板: {name}"));
                        }
                        Err(e) => {
                            self.show_toast_kind(ToastKind::Error, format!("保存模板失败: {e}"));
                        }
                    }
                }
                SettingsAction::DiscardChanges => {
                    self.revert_unsaved_settings();
                    self.show_toast_kind(ToastKind::Info, "已取消未保存的更改");
                }
                SettingsAction::ResetDefaults => {
                    apply_default_settings(&mut self.config);
                    self.engine.set_clipboard_monitor(self.config.clipboard_monitor);
                    if self.config.save().is_ok() {
                        self.saved_config = self.config.clone();
                    }
                    self.reset_probe_options_to_template();
                    self.show_toast_kind(ToastKind::Success, "已恢复默认下载参数");
                }
                SettingsAction::OpenDirectory(path) => {
                    let _ = std::fs::create_dir_all(&path);
                    let _ = open::that(&path);
                }
                SettingsAction::ShowToast(msg) => {
                    self.show_toast(msg);
                }
            }
        }
        self.settings_state.busy = false;
    }

    fn is_ytdlp_in_use(&self) -> bool {
        self.probe_state.probing
            || self.probe_state.is_validating()
            || self.engine.has_active_ytdlp_ops()
            || self.tasks.iter().any(|t| {
                t.engine_kind == EngineKind::YtDlp && (t.status.is_active() || matches!(t.status, TaskStatus::Queued))
            })
    }

    fn is_ffmpeg_in_use(&self) -> bool {
        self.tasks.iter().any(|t| t.status.is_active())
    }

    fn handle_toolbox_actions(&mut self, actions: Vec<ToolboxAction>) {
        for act in actions {
            match act {
                ToolboxAction::RedetectBinaries => {
                    self.engine.detect_binaries(
                        self.config.custom_ytdlp_path.clone(),
                        self.config.custom_ffmpeg_path.clone(),
                    );
                    self.show_toast_kind(ToastKind::Info, "正在重新扫描内核路径...");
                }
                ToolboxAction::InstallOrUpdateYtdlp => {
                    if self.toolbox_state.installing_ytdlp || self.engine.is_ytdlp_updating() {
                        self.show_toast_kind(ToastKind::Info, "yt-dlp 正在更新中，请稍候");
                        continue;
                    }
                    if self.is_ytdlp_in_use() {
                        self.show_toast_kind(ToastKind::Warn, "请先等待解析或下载任务完成后再更新 yt-dlp");
                        continue;
                    }
                    self.toolbox_state.installing_ytdlp = true;
                    self.toolbox_state.install_downloaded = 0;
                    self.toolbox_state.install_total = None;
                    self.toolbox_state.install_message =
                        Some("正在连接 GitHub Releases 下载最新 yt-dlp.exe ...".to_string());
                    let proxy = (!self.config.default_options.proxy.trim().is_empty())
                        .then(|| self.config.default_options.proxy.trim().to_string());
                    self.engine.install_or_update_ytdlp(proxy);
                }
                ToolboxAction::InstallOrUpdateFfmpeg => {
                    if self.is_ffmpeg_in_use() {
                        self.show_toast_kind(ToastKind::Warn, "请先等待下载或后处理任务完成后再更新 ffmpeg");
                        continue;
                    }
                    self.toolbox_state.installing_ffmpeg = true;
                    self.toolbox_state.ffmpeg_install_downloaded = 0;
                    self.toolbox_state.ffmpeg_install_total = None;
                    self.toolbox_state.ffmpeg_install_stage = "正在连接 GitHub".to_string();
                    self.toolbox_state.ffmpeg_install_message =
                        Some("正在下载 yt-dlp/FFmpeg-Builds 最新 win64-gpl 套件...".to_string());
                    let proxy = (!self.config.default_options.proxy.trim().is_empty())
                        .then(|| self.config.default_options.proxy.trim().to_string());
                    self.engine.install_or_update_ffmpeg(proxy);
                }
                ToolboxAction::UpdateCustomYtdlp(path) => {
                    self.config.custom_ytdlp_path = path;
                    if !self.config_read_blocked {
                        let _ = self.config.save();
                    }
                    self.engine.detect_binaries(
                        self.config.custom_ytdlp_path.clone(),
                        self.config.custom_ffmpeg_path.clone(),
                    );
                }
                ToolboxAction::UpdateCustomFfmpeg(path) => {
                    self.config.custom_ffmpeg_path = path;
                    if !self.config_read_blocked {
                        let _ = self.config.save();
                    }
                    self.engine.detect_binaries(
                        self.config.custom_ytdlp_path.clone(),
                        self.config.custom_ffmpeg_path.clone(),
                    );
                }
                ToolboxAction::CheckAppUpdate => {
                    self.toolbox_state.checking_app_update = true;
                    self.toolbox_state.app_update_error = None;
                    self.toolbox_state.app_update_message = None;
                    let proxy = (!self.config.default_options.proxy.trim().is_empty())
                        .then(|| self.config.default_options.proxy.trim().to_string());
                    self.engine.check_app_update(proxy);
                }
                ToolboxAction::DownloadAndInstallAppUpdate(installer_url) => {
                    if self.toolbox_state.downloading_app_update {
                        self.show_toast_kind(ToastKind::Info, "正在下载安装程序，请稍候");
                        continue;
                    }
                    self.toolbox_state.downloading_app_update = true;
                    self.toolbox_state.app_update_downloaded = 0;
                    self.toolbox_state.app_update_total = None;
                    self.toolbox_state.app_update_error = None;
                    self.toolbox_state.app_update_message = Some("正在下载 WinYtdlp 安装程序...".to_string());
                    let proxy = (!self.config.default_options.proxy.trim().is_empty())
                        .then(|| self.config.default_options.proxy.trim().to_string());
                    self.engine.download_app_installer(installer_url, proxy);
                }
                ToolboxAction::OpenUrl(url) => {
                    if let Err(err) = open::that(&url) {
                        self.show_toast_kind(ToastKind::Error, format!("打开链接失败: {err}"));
                    }
                }
                ToolboxAction::OpenPath(path) => {
                    if !path.exists() {
                        let _ = std::fs::create_dir_all(&path);
                    }
                    if let Err(err) = open::that(&path) {
                        self.show_toast_kind(ToastKind::Error, format!("打开目录失败: {err}"));
                    }
                }
            }
        }
    }
}

fn apply_default_settings(config: &mut AppConfig) {
    let defaults = AppConfig::default();
    config.default_options = defaults.default_options;
    config.clipboard_monitor = defaults.clipboard_monitor;
}

fn collect_extra_temp_paths(task: &DownloadTask) -> Vec<std::path::PathBuf> {
    let mut extras = Vec::new();
    if matches!(task.status, TaskStatus::Completed) {
        return extras;
    }
    if task.engine_kind == EngineKind::NativeHttp {
        if let Some(out) = task.output_path.as_deref() {
            if out
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("part"))
            {
                extras.push(out.to_path_buf());
            } else {
                extras.push(std::path::PathBuf::from(format!("{}.part", out.to_string_lossy())));
            }
        } else {
            let filename = infer_filename_from_url(&task.url);
            extras.push(task.options.save_dir.join(format!("{filename}.part")));
        }
    }
    if let TaskStatus::FileLocked {
        temp_path: Some(ref tmp),
        ..
    } = task.status
    {
        extras.push(tmp.clone());
    }
    extras
}

fn update_title_from_output_path(task: &mut DownloadTask, path: &Path) {
    if (task.title == task.url || task.title.starts_with("http://") || task.title.starts_with("https://"))
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        && !stem.trim().is_empty()
    {
        task.title = stem.trim().to_string();
    }
}

fn reveal_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        if path.exists() {
            let normalized = std::path::absolute(path)
                .ok()
                .map(|p| crate::command_builder::display_path_without_verbatim(&p))
                .unwrap_or_else(|| crate::command_builder::display_path_without_verbatim(path));

            if !normalized.contains('"') && !normalized.chars().any(char::is_control) {
                // Windows explorer.exe requires quotes around the path only, NOT around `/select,`.
                // Using `raw_arg` avoids Rust's `Command::arg` wrapping the entire `/select,<path>`
                // in quotes when `<path>` contains spaces (which causes Explorer to fall back to Documents).
                let _ = std::process::Command::new("explorer.exe")
                    .raw_arg(format!("/select,\"{normalized}\""))
                    .spawn();
            } else if let Some(parent) = path.parent() {
                let _ = open::that(parent);
            }
        } else if let Some(parent) = path.parent() {
            let _ = open::that(parent);
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(parent) = path.parent() {
            let _ = open::that(parent);
        }
    }
}

fn sidebar_collapsed_icon_btn(
    ui: &mut egui::Ui,
    palette: Palette,
    id_key: &str,
    icon: NavIcon,
    icon_color_override: Option<egui::Color32>,
    tooltip: &str,
) -> bool {
    let btn_id = ui.id().with(id_key);
    let hovered = ui.ctx().read_response(btn_id).is_some_and(|r| r.hovered());
    let fill = if hovered {
        palette.accent_soft.gamma_multiply(0.45)
    } else {
        egui::Color32::TRANSPARENT
    };
    let icon_col = icon_color_override.unwrap_or(if hovered {
        palette.text_primary
    } else {
        palette.text_secondary
    });

    let frame_resp = egui::Frame::NONE
        .fill(fill)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(0, 9))
        .show(ui, |ui| {
            let row_w = ui.available_width();
            ui.set_width(row_w);
            ui.allocate_ui_with_layout(
                egui::vec2(row_w, 20.0),
                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| {
                    paint_nav_icon(ui, icon, icon_col);
                },
            );
        });

    ui.interact(frame_resp.response.rect, btn_id, egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
        .clicked()
}

fn sidebar_footer_menu_row(
    ui: &mut egui::Ui,
    palette: Palette,
    id_key: &str,
    icon: NavIcon,
    icon_color: egui::Color32,
    label: &str,
) -> bool {
    let row_id = ui.id().with(id_key);
    let hovered = ui.ctx().read_response(row_id).is_some_and(|r| r.hovered());
    let fill = if hovered {
        palette.accent_soft.gamma_multiply(0.45)
    } else {
        egui::Color32::TRANSPARENT
    };
    let text_col = if hovered {
        palette.text_primary
    } else {
        palette.text_secondary
    };

    let frame_resp = egui::Frame::NONE
        .fill(fill)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(14, 9))
        .show(ui, |ui| {
            let row_w = ui.available_width();
            ui.set_width(row_w);
            ui.allocate_ui_with_layout(
                egui::vec2(row_w, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    paint_nav_icon(ui, icon, icon_color);
                    ui.add(egui::Label::new(RichText::new(label).size(14.5).color(text_col)).selectable(false));
                },
            );
        });

    ui.interact(frame_resp.response.rect, row_id, egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn sanitize_path_segment(raw: &str) -> String {
    let cleaned = sanitize_windows_filename(raw);
    if cleaned == "download" && raw.trim().is_empty() {
        "Playlist".to_string()
    } else {
        cleaned
    }
}

/// Pre-expand playlist template fields (`%(playlist_title)s`, `%(playlist_index)02d`, etc.)
/// before enqueueing individual playlist entries as standalone video tasks, preventing `yt-dlp`
/// from falling back to `NA`.
fn expand_playlist_template(template: &str, info: &VideoInfo, entry_index: usize) -> String {
    let raw_title = info
        .playlist_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| info.title.trim());
    let playlist_title = sanitize_path_segment(raw_title);

    let mut result = template
        .replace("%(playlist_title&{}/|)s", &format!("{playlist_title}/"))
        .replace("%(playlist_title&{}/)s", &format!("{playlist_title}/"))
        .replace("%(playlist_title)s", &playlist_title)
        .replace("%(playlist)s", &playlist_title);

    let playlist_id = info.id.trim();
    if !playlist_id.is_empty() {
        result = result.replace("%(playlist_id)s", &sanitize_path_segment(playlist_id));
    }

    // Handle conditional %(playlist_index&...|<default>)s patterns such as %(playlist_index&{:02d} - |)s.
    const COND_INDEX_PREFIX: &str = "%(playlist_index&";
    if result.contains(COND_INDEX_PREFIX) {
        let mut cond_out = String::with_capacity(result.len());
        let mut rest = result.as_str();
        while let Some(pos) = rest.find(COND_INDEX_PREFIX) {
            cond_out.push_str(&rest[..pos]);
            let after = &rest[pos + COND_INDEX_PREFIX.len()..];
            if let Some(end) = after.find(")s") {
                let body = &after[..end];
                let repl_fmt = body.split('|').next().unwrap_or(body);
                if let Some(expanded) = format_conditional_index(repl_fmt, entry_index) {
                    cond_out.push_str(&expanded);
                    rest = &after[end + 2..];
                    continue;
                }
            }
            cond_out.push_str(COND_INDEX_PREFIX);
            rest = after;
        }
        cond_out.push_str(rest);
        result = cond_out;
    }

    const INDEX_PREFIX: &str = "%(playlist_index)";
    if !result.contains(INDEX_PREFIX) {
        return result;
    }

    let mut out = String::with_capacity(result.len());
    let mut rest = result.as_str();
    while let Some(pos) = rest.find(INDEX_PREFIX) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + INDEX_PREFIX.len()..];
        if let Some(ch) = after.chars().next() {
            if ch == 'd' || ch == 's' {
                out.push_str(&entry_index.to_string());
                rest = &after[1..];
                continue;
            }
            if ch == '0' {
                let digits_end = after[1..].find(|c: char| !c.is_ascii_digit()).map(|i| 1 + i);
                if let Some(end) = digits_end
                    && after[end..].starts_with('d')
                    && let Ok(width) = after[1..end].parse::<usize>()
                {
                    out.push_str(&format!("{entry_index:0>width$}"));
                    rest = &after[end + 1..];
                    continue;
                }
            }
        }
        out.push_str(INDEX_PREFIX);
        rest = after;
    }
    out.push_str(rest);
    out
}

fn format_conditional_index(fmt: &str, entry_index: usize) -> Option<String> {
    if fmt.contains("{}") {
        return Some(fmt.replace("{}", &entry_index.to_string()));
    }
    if let Some(start) = fmt.find("{:0")
        && let Some(rel_end) = fmt[start + 3..].find("d}")
    {
        let width_str = &fmt[start + 3..start + 3 + rel_end];
        if let Ok(width) = width_str.parse::<usize>() {
            let placeholder = &fmt[start..start + 3 + rel_end + 2];
            return Some(fmt.replace(placeholder, &format!("{entry_index:0>width$}")));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::EngineKind;
    use std::collections::BTreeMap;

    fn sample_playlist_info(playlist_title: Option<&str>) -> VideoInfo {
        VideoInfo {
            id: "PL123".to_string(),
            title: "Fallback Title".to_string(),
            uploader: None,
            channel: None,
            duration: None,
            duration_string: None,
            view_count: None,
            like_count: None,
            upload_date: None,
            webpage_url: "https://www.youtube.com/playlist?list=PL123".to_string(),
            extractor: Some("YoutubeTab".to_string()),
            extractor_key: Some("YoutubeTab".to_string()),
            thumbnail: None,
            description: None,
            is_live: false,
            formats: Vec::new(),
            subtitles: BTreeMap::new(),
            automatic_captions: BTreeMap::new(),
            entries: Vec::new(),
            is_playlist: true,
            playlist_title: playlist_title.map(str::to_string),
            playlist_count: Some(2),
            engine_hint: EngineKind::YtDlp,
        }
    }

    #[test]
    fn expands_playlist_template_fields_and_sanitizes_title() {
        let info = sample_playlist_info(Some("Mix: Synth/Pop <80s>."));
        let tpl = "%(playlist_title)s/%(playlist_index)02d - %(title)s.%(ext)s";
        assert_eq!(
            expand_playlist_template(tpl, &info, 3),
            "Mix_ Synth_Pop _80s_/03 - %(title)s.%(ext)s"
        );
        let cond_tpl = "%(playlist_title&{}/|)s%(playlist_index&{:02d} - |)s%(title)s.%(ext)s";
        assert_eq!(
            expand_playlist_template(cond_tpl, &info, 3),
            "Mix_ Synth_Pop _80s_/03 - %(title)s.%(ext)s"
        );
        assert_eq!(
            expand_playlist_template("%(playlist_index)03d-%(playlist_id)s", &info, 7),
            "007-PL123"
        );
        assert_eq!(
            expand_playlist_template("%(playlist_index)d %(playlist_index)s", &info, 12),
            "12 12"
        );
    }

    #[test]
    fn batch_validation_switches_tab_once_and_emits_single_summary_toast() {
        let mut batch = ValidationBatchState::new_batch(7, 10, 0);
        // Item 1 succeeds while user is on Probe -> switches once, no toast yet.
        assert_eq!(batch.record_success(AppTab::Probe), (true, None));
        // User switches back to Probe; items 2..=9 succeed -> never force-switches again, no toast.
        for _ in 2..=9 {
            assert_eq!(batch.record_success(AppTab::Probe), (false, None));
        }
        // Item 10 fails -> batch finishes and emits single summary toast.
        assert_eq!(
            batch.record_failure(),
            Some((ToastKind::Warn, "批量导入完成：成功 9 条，失败 1 条".to_string()))
        );
    }

    #[test]
    fn batch_validation_all_success_and_all_failure_summaries() {
        let mut all_ok = ValidationBatchState::new_batch(1, 2, 0);
        assert_eq!(all_ok.record_success(AppTab::Settings), (false, None));
        assert_eq!(
            all_ok.record_success(AppTab::Probe),
            (false, Some((ToastKind::Success, "批量导入完成：成功 2 条".to_string())))
        );

        let mut all_err = ValidationBatchState::new_batch(2, 3, 1);
        assert_eq!(all_err.record_failure(), None);
        assert_eq!(
            all_err.record_failure(),
            Some((ToastKind::Error, "批量导入完成：成功 0 条，失败 3 条".to_string()))
        );
    }

    #[test]
    fn single_validation_always_switches_tab_without_batch_summary() {
        let mut single = ValidationBatchState::new_single(4);
        assert_eq!(single.record_success(AppTab::Probe), (true, None));
        assert!(single.is_finished());
    }

    #[test]
    fn default_settings_disable_clipboard_monitor_and_reset_restores_it() {
        let mut cfg = AppConfig {
            clipboard_monitor: true,
            saved_presets: vec![SavedPreset {
                name: "测试模板".to_string(),
                options: DownloadOptions::default(),
            }],
            ..AppConfig::default()
        };
        assert!(!AppConfig::default().clipboard_monitor);

        apply_default_settings(&mut cfg);
        assert!(!cfg.clipboard_monitor);
        assert_eq!(cfg.default_options, DownloadOptions::default());
        assert_eq!(cfg.saved_presets.len(), 1);
    }
}
