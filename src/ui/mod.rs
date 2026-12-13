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
use crate::i18n::{AppLanguage, tr};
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

    fn record_success(&mut self, current_tab: AppTab, lang: AppLanguage) -> (bool, Option<(ToastKind, String)>) {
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
            Some(self.summary_toast(lang))
        } else {
            None
        };
        (should_switch, summary)
    }

    fn record_failure(&mut self, lang: AppLanguage) -> Option<(ToastKind, String)> {
        self.failed += 1;
        if self.is_batch && self.is_finished() {
            Some(self.summary_toast(lang))
        } else {
            None
        }
    }

    fn is_finished(&self) -> bool {
        self.succeeded + self.failed >= self.total
    }

    fn summary_toast(&self, lang: AppLanguage) -> (ToastKind, String) {
        if self.failed == 0 {
            let msg = match lang {
                AppLanguage::ZhCn => format!("批量导入完成：成功 {} 条", self.succeeded),
                AppLanguage::ZhTw => format!("批次匯入完成：成功 {} 筆", self.succeeded),
                AppLanguage::En => format!("Batch import complete: {} succeeded", self.succeeded),
                AppLanguage::Ja => format!("一括インポート完了: {} 件成功", self.succeeded),
                AppLanguage::Ko => format!("일괄 가져오기 완료: {}개 성공", self.succeeded),
            };
            (ToastKind::Success, msg)
        } else if self.succeeded > 0 {
            let msg = match lang {
                AppLanguage::ZhCn => format!("批量导入完成：成功 {} 条，失败 {} 条", self.succeeded, self.failed),
                AppLanguage::ZhTw => format!("批次匯入完成：成功 {} 筆，失敗 {} 筆", self.succeeded, self.failed),
                AppLanguage::En => format!(
                    "Batch import complete: {} succeeded, {} failed",
                    self.succeeded, self.failed
                ),
                AppLanguage::Ja => format!("一括インポート完了: {} 件成功、{} 件失敗", self.succeeded, self.failed),
                AppLanguage::Ko => format!("일괄 가져오기 완료: {}개 성공, {}개 실패", self.succeeded, self.failed),
            };
            (ToastKind::Warn, msg)
        } else {
            let msg = match lang {
                AppLanguage::ZhCn => format!("批量导入完成：成功 0 条，失败 {} 条", self.failed),
                AppLanguage::ZhTw => format!("批次匯入完成：成功 0 筆，失敗 {} 筆", self.failed),
                AppLanguage::En => format!("Batch import complete: 0 succeeded, {} failed", self.failed),
                AppLanguage::Ja => format!("一括インポート完了: 0 件成功、{} 件失敗", self.failed),
                AppLanguage::Ko => format!("일괄 가져오기 완료: 0개 성공, {}개 실패", self.failed),
            };
            (ToastKind::Error, msg)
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
        theme::set_ui_language(ctx, config.language);
        theme::install_windows_cjk_fonts(ctx, config.language);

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
        let lang = self.saved_config.language;
        if kind == EngineKind::YtDlp {
            if !self.binaries_checked {
                self.show_toast_kind(
                    ToastKind::Warn,
                    tr(
                        lang,
                        "正在检测内核环境，请稍候片刻再继续",
                        "正在偵測核心環境，請稍候再繼續",
                        "Checking core binaries, please wait...",
                        "コア環境を検出中です。少々お待ちください",
                        "코어 바이너리를 확인 중입니다. 잠시만 기다리세요...",
                    ),
                );
                return false;
            }
            if self.toolbox_state.installing_ytdlp || self.engine.is_ytdlp_updating() {
                self.show_toast_kind(
                    ToastKind::Warn,
                    tr(
                        lang,
                        "正在更新 yt-dlp 内核，请稍候完成后再继续",
                        "正在更新 yt-dlp 核心，請稍候完成後再繼續",
                        "Updating yt-dlp, please wait...",
                        "yt-dlp を更新中です。完了までお待ちください",
                        "yt-dlp를 업데이트 중입니다. 완료 후 계속하세요...",
                    ),
                );
                return false;
            }
            if self.binaries.ytdlp_path.is_none() {
                self.show_toast_kind(
                    ToastKind::Warn,
                    tr(
                        lang,
                        "未检测到 yt-dlp.exe，请前往「内核与环境」一键安装",
                        "未偵測到 yt-dlp.exe，請前往「核心與環境」一鍵安裝",
                        "yt-dlp.exe not found; install it in Core & Env",
                        "yt-dlp.exe が未検出です。「コアと環境」からインストールしてください",
                        "yt-dlp.exe가 감지되지 않았습니다. '코어 및 환경'에서 설치하세요",
                    ),
                );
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
                    let lang = self.saved_config.language;
                    self.toolbox_state.installing_ytdlp = false;
                    match res {
                        Ok((path, version)) => {
                            let msg = match lang {
                                AppLanguage::ZhCn => format!("成功安装 yt-dlp.exe v{version} ({})", path.display()),
                                AppLanguage::ZhTw => format!("成功安裝 yt-dlp.exe v{version} ({})", path.display()),
                                AppLanguage::En => format!("Installed yt-dlp.exe v{version} ({})", path.display()),
                                AppLanguage::Ja => {
                                    format!("yt-dlp.exe v{version} をインストールしました ({})", path.display())
                                }
                                AppLanguage::Ko => format!("yt-dlp.exe v{version} 설치 완료 ({})", path.display()),
                            };
                            self.toolbox_state.install_message = Some(msg);
                            let toast = match lang {
                                AppLanguage::ZhCn => format!("yt-dlp.exe v{version} 已就绪"),
                                AppLanguage::ZhTw => format!("yt-dlp.exe v{version} 已就緒"),
                                AppLanguage::En => format!("yt-dlp.exe v{version} ready"),
                                AppLanguage::Ja => format!("yt-dlp.exe v{version} の準備が完了しました"),
                                AppLanguage::Ko => format!("yt-dlp.exe v{version} 준비 완료"),
                            };
                            self.show_toast_kind(ToastKind::Success, toast);
                            self.engine.detect_binaries(
                                self.config.custom_ytdlp_path.clone(),
                                self.config.custom_ffmpeg_path.clone(),
                            );
                        }
                        Err(err) => {
                            let prefix = tr(
                                lang,
                                "下载失败",
                                "下載失敗",
                                "Download failed",
                                "ダウンロード失敗",
                                "다운로드 실패",
                            );
                            self.toolbox_state.install_message = Some(format!("{prefix}: {err}"));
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
                    let lang = self.saved_config.language;
                    self.toolbox_state.installing_ffmpeg = false;
                    match res {
                        Ok((path, version)) => {
                            let msg = match lang {
                                AppLanguage::ZhCn => format!("成功安装 {version} ({})", path.display()),
                                AppLanguage::ZhTw => format!("成功安裝 {version} ({})", path.display()),
                                AppLanguage::En => format!("Installed {version} ({})", path.display()),
                                AppLanguage::Ja => format!("{version} をインストールしました ({})", path.display()),
                                AppLanguage::Ko => format!("{version} 설치 완료 ({})", path.display()),
                            };
                            self.toolbox_state.ffmpeg_install_message = Some(msg);
                            self.show_toast_kind(
                                ToastKind::Success,
                                tr(
                                    lang,
                                    "ffmpeg 套件已就绪",
                                    "ffmpeg 套件已就緒",
                                    "ffmpeg bundle ready",
                                    "ffmpeg の準備が完了しました",
                                    "ffmpeg 패키지 준비 완료",
                                ),
                            );
                            self.engine.detect_binaries(
                                self.config.custom_ytdlp_path.clone(),
                                self.config.custom_ffmpeg_path.clone(),
                            );
                        }
                        Err(err) => {
                            let prefix = tr(
                                lang,
                                "下载或解压失败",
                                "下載或解壓失敗",
                                "Download/extract failed",
                                "ダウンロード・展開失敗",
                                "다운로드/압축 해제 실패",
                            );
                            self.toolbox_state.ffmpeg_install_message = Some(format!("{prefix}: {err}"));
                        }
                    }
                }
                EngineEvent::AppUpdateChecked(res) => {
                    let lang = self.saved_config.language;
                    self.toolbox_state.checking_app_update = false;
                    match res {
                        Ok(info) => {
                            if info.has_update {
                                let msg = match lang {
                                    AppLanguage::ZhCn => format!("发现 WinYtdlp 新版本 v{}", info.latest_version),
                                    AppLanguage::ZhTw => format!("發現 WinYtdlp 新版本 v{}", info.latest_version),
                                    AppLanguage::En => format!("New WinYtdlp v{} available", info.latest_version),
                                    AppLanguage::Ja => format!("WinYtdlp v{} が利用可能です", info.latest_version),
                                    AppLanguage::Ko => format!("새 WinYtdlp v{} 사용 가능", info.latest_version),
                                };
                                self.show_toast_kind(ToastKind::Info, msg);
                            } else {
                                let msg = match lang {
                                    AppLanguage::ZhCn => format!("WinYtdlp v{} 已是最新版本", info.current_version),
                                    AppLanguage::ZhTw => format!("WinYtdlp v{} 已是最新版本", info.current_version),
                                    AppLanguage::En => format!("WinYtdlp v{} is up to date", info.current_version),
                                    AppLanguage::Ja => format!("WinYtdlp v{} は最新です", info.current_version),
                                    AppLanguage::Ko => format!("WinYtdlp v{}는 최신 버전입니다", info.current_version),
                                };
                                self.show_toast_kind(ToastKind::Success, msg);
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
                    let lang = self.saved_config.language;
                    self.toolbox_state.downloading_app_update = false;
                    match res {
                        Ok(installer_path) => {
                            if let Err(err) = open::that(&installer_path) {
                                let msg = match lang {
                                    AppLanguage::ZhCn => {
                                        format!("安装包已下载到 {}，但启动失败: {err}", installer_path.display())
                                    }
                                    AppLanguage::ZhTw => {
                                        format!("安裝程式已下載到 {}，但啟動失敗: {err}", installer_path.display())
                                    }
                                    AppLanguage::En => format!(
                                        "Installer saved to {}, but failed to launch: {err}",
                                        installer_path.display()
                                    ),
                                    AppLanguage::Ja => format!(
                                        "インストーラーを {} に保存しましたが起動に失敗しました: {err}",
                                        installer_path.display()
                                    ),
                                    AppLanguage::Ko => format!(
                                        "설치 프로그램을 {}에 저장했으나 실행에 실패했습니다: {err}",
                                        installer_path.display()
                                    ),
                                };
                                self.toolbox_state.app_update_error = Some(msg);
                            } else {
                                self.toolbox_state.app_update_error = None;
                                let msg = match lang {
                                    AppLanguage::ZhCn => {
                                        format!("已启动安装程序（{}），请按向导完成覆盖安装", installer_path.display())
                                    }
                                    AppLanguage::ZhTw => {
                                        format!("已啟動安裝程式（{}），請依精靈完成覆蓋安裝", installer_path.display())
                                    }
                                    AppLanguage::En => format!(
                                        "Installer launched ({}); follow the wizard to update.",
                                        installer_path.display()
                                    ),
                                    AppLanguage::Ja => format!(
                                        "インストーラーを起動しました（{}）。ウィザードに従って更新してください。",
                                        installer_path.display()
                                    ),
                                    AppLanguage::Ko => format!(
                                        "설치 프로그램을 실행했습니다 ({}). 마법사에 따라 업데이트를 완료하세요.",
                                        installer_path.display()
                                    ),
                                };
                                self.toolbox_state.app_update_message = Some(msg);
                                self.show_toast_kind(
                                    ToastKind::Success,
                                    tr(
                                        lang,
                                        "已启动安装程序，请按提示完成更新",
                                        "已啟動安裝程式，請依提示完成更新",
                                        "Installer launched; follow the prompts to update",
                                        "インストーラーを起動しました",
                                        "설치 프로그램을 실행했습니다. 안내에 따라 업데이트하세요",
                                    ),
                                );
                            }
                        }
                        Err(err) => {
                            let prefix = tr(
                                lang,
                                "下载安装包失败",
                                "下載安裝程式失敗",
                                "Failed to download installer",
                                "インストーラー取得失敗",
                                "설치 프로그램 다운로드 실패",
                            );
                            self.toolbox_state.app_update_error = Some(format!("{prefix}: {err}"));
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
                                let lang = self.saved_config.language;
                                self.show_toast_kind(
                                    ToastKind::Info,
                                    tr(
                                        lang,
                                        "已借用本地 Firefox 登录态完成解析",
                                        "已借用本機 Firefox 登入狀態完成解析",
                                        "Probed using local Firefox cookies",
                                        "Firefox の Cookie を使用して解析しました",
                                        "로컬 Firefox 쿠키로 분석을 완료했습니다",
                                    ),
                                );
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

                    let lang = self.saved_config.language;
                    let is_batch = self
                        .validation_batch
                        .as_ref()
                        .is_some_and(|b| b.seq == seq && b.is_batch);
                    if is_batch {
                        if let Some(batch) = self.validation_batch.as_mut() {
                            let (should_switch, summary) = if enqueued {
                                batch.record_success(self.tab, lang)
                            } else {
                                (false, batch.record_failure(lang))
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
                                let msg = match lang {
                                    AppLanguage::ZhCn => format!("已借用 Firefox 登录态加入队列: {display_title}"),
                                    AppLanguage::ZhTw => format!("已借用 Firefox 登入狀態加入佇列: {display_title}"),
                                    AppLanguage::En => format!("Queued with Firefox cookies: {display_title}"),
                                    AppLanguage::Ja => format!("Firefox Cookie でキューに追加: {display_title}"),
                                    AppLanguage::Ko => format!("Firefox 쿠키로 대기열에 추가됨: {display_title}"),
                                };
                                self.show_toast_kind(ToastKind::Success, msg);
                            } else {
                                let msg = match lang {
                                    AppLanguage::ZhCn => format!("已加入下载队列: {display_title}"),
                                    AppLanguage::ZhTw => format!("已加入下載佇列: {display_title}"),
                                    AppLanguage::En => format!("Added to queue: {display_title}"),
                                    AppLanguage::Ja => format!("キューに追加しました: {display_title}"),
                                    AppLanguage::Ko => format!("대기열에 추가됨: {display_title}"),
                                };
                                self.show_toast_kind(ToastKind::Success, msg);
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
                    let lang = self.saved_config.language;
                    if is_batch {
                        if let Some(batch) = self.validation_batch.as_mut()
                            && let Some((kind, msg)) = batch.record_failure(lang)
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
                        let prefix = tr(
                            lang,
                            "无效的媒体链接，未加入队列",
                            "無效的媒體連結，未加入佇列",
                            "Invalid media URL",
                            "無効なメディア URL",
                            "유효하지 않은 미디어 URL",
                        );
                        self.show_toast_kind(ToastKind::Error, format!("{prefix}: {reason}"));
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
                        let lang = self.saved_config.language;
                        if !self.binaries_checked {
                            self.show_toast_kind(
                                ToastKind::Info,
                                tr(
                                    lang,
                                    "已捕获剪贴板链接，正在检测内核环境...",
                                    "已擷取剪貼簿連結，正在偵測核心環境...",
                                    "Clipboard URL captured; checking core binaries...",
                                    "クリップボードの URL を取得しました。コアを検出中...",
                                    "클립보드 URL을 캡처했습니다. 코어 확인 중...",
                                ),
                            );
                        } else if self.binaries.ytdlp_path.is_none() {
                            if looks_like_direct_media_url(&url) {
                                self.show_toast_kind(
                                    ToastKind::Info,
                                    tr(
                                        lang,
                                        "已捕获剪贴板直链，未安装 yt-dlp，可直接按回车或点击「直接下载」",
                                        "已擷取剪貼簿直連，未安裝 yt-dlp，可直接按 Enter 或點擊「直接下載」",
                                        "Direct media URL captured; press Enter or click Direct Download",
                                        "直リンクを取得しました。Enter または「直接ダウンロード」で取得できます",
                                        "직접 링크를 캡처했습니다. Enter 또는 '직접 다운로드'를 누르세요",
                                    ),
                                );
                            } else {
                                self.show_toast_kind(
                                    ToastKind::Warn,
                                    tr(
                                        lang,
                                        "已捕获剪贴板链接，需先安装 yt-dlp.exe 后才可解析",
                                        "已擷取剪貼簿連結，需先安裝 yt-dlp.exe 後才可解析",
                                        "Clipboard URL captured; install yt-dlp.exe first to probe",
                                        "URL を取得しました。解析には yt-dlp.exe の導入が必要です",
                                        "URL을 캡처했습니다. 분석하려면 먼저 yt-dlp.exe를 설치하세요",
                                    ),
                                );
                            }
                        } else {
                            self.start_probe(url);
                            self.show_toast_kind(
                                ToastKind::Info,
                                tr(
                                    lang,
                                    "已捕获剪贴板链接并开始解析",
                                    "已擷取剪貼簿連結並開始解析",
                                    "Clipboard URL captured; probing started",
                                    "クリップボードの URL を取得し解析を開始しました",
                                    "클립보드 URL을 캡처하여 분석을 시작했습니다",
                                ),
                            );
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
        let lang = self.saved_config.language;
        if !self.binaries_checked {
            self.show_toast_kind(
                ToastKind::Warn,
                tr(
                    lang,
                    "正在检测内核环境，请稍候片刻再解析",
                    "正在偵測核心環境，請稍候再解析",
                    "Checking core binaries, please wait before probing",
                    "コア環境を検出中です。解析まで少々お待ちください",
                    "코어 바이너리를 확인 중입니다. 잠시 후 분석하세요",
                ),
            );
            return;
        }
        if self.toolbox_state.installing_ytdlp || self.engine.is_ytdlp_updating() {
            self.show_toast_kind(
                ToastKind::Warn,
                tr(
                    lang,
                    "正在更新 yt-dlp 内核，请稍候完成后再解析",
                    "正在更新 yt-dlp 核心，請稍候完成後再解析",
                    "Updating yt-dlp, please wait before probing",
                    "yt-dlp を更新中です。完了後に解析してください",
                    "yt-dlp를 업데이트 중입니다. 완료 후 분석하세요",
                ),
            );
            return;
        }
        if self.binaries.ytdlp_path.is_none() {
            self.show_toast_kind(
                ToastKind::Warn,
                tr(
                    lang,
                    "未检测到 yt-dlp.exe，请先前往「内核与环境」安装，或使用「直接下载」",
                    "未偵測到 yt-dlp.exe，請先前往「核心與環境」安裝，或使用「直接下載」",
                    "yt-dlp.exe not found; install it in Core & Env or use Direct Download",
                    "yt-dlp.exe が未検出です。「コアと環境」から導入するか「直接ダウンロード」を使用してください",
                    "yt-dlp.exe가 감지되지 않았습니다. '코어 및 환경'에서 설치하거나 '직접 다운로드'를 사용하세요",
                ),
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
        let lang = self.saved_config.language;
        if !self.binaries_checked {
            self.show_toast_kind(
                ToastKind::Warn,
                tr(
                    lang,
                    "正在检测内核环境，请稍候片刻再加入队列",
                    "正在偵測核心環境，請稍候再加入佇列",
                    "Checking core binaries, please wait...",
                    "コア環境を検出中です。少々お待ちください",
                    "코어 바이너리를 확인 중입니다. 잠시만 기다리세요",
                ),
            );
            return None;
        }
        let engine_kind = if let Some(kind) = engine_override {
            kind
        } else if self.binaries.ytdlp_path.is_some() {
            EngineKind::YtDlp
        } else if looks_like_direct_media_url(&url) {
            EngineKind::NativeHttp
        } else {
            self.show_toast_kind(
                ToastKind::Warn,
                tr(
                    lang,
                    "未检测到 yt-dlp.exe，请前往「内核与环境」一键安装",
                    "未偵測到 yt-dlp.exe，請前往「核心與環境」一鍵安裝",
                    "yt-dlp.exe not found; install it in Core & Env",
                    "yt-dlp.exe が未検出です。「コアと環境」からインストールしてください",
                    "yt-dlp.exe가 감지되지 않았습니다. '코어 및 환경'에서 설치하세요",
                ),
            );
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
        let lang = self.saved_config.language;
        self.show_toast_kind(
            ToastKind::Success,
            tr(
                lang,
                "已将选中的播放列表条目加入队列",
                "已將選取的播放清單項目加入佇列",
                "Added selected playlist items to queue",
                "選択したプレイリスト項目をキューに追加しました",
                "선택한 재생목록 항목을 대기열에 추가했습니다",
            ),
        );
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
        theme::set_ui_language(&ctx, self.saved_config.language);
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

        let lang = self.saved_config.language;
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
                    (
                        AppTab::Probe,
                        NavIcon::Probe,
                        tr(
                            lang,
                            "新建与解析",
                            "新增與解析",
                            "Probe & Download",
                            "解析と取得",
                            "새 작업 및 분석",
                        ),
                    ),
                    (
                        AppTab::Queue,
                        NavIcon::Queue,
                        tr(
                            lang,
                            "下载队列",
                            "下載佇列",
                            "Download Queue",
                            "ダウンロード",
                            "다운로드 대기열",
                        ),
                    ),
                    (
                        AppTab::Settings,
                        NavIcon::Settings,
                        tr(lang, "进阶配置", "進階設定", "Settings", "詳細設定", "고급 설정"),
                    ),
                    (
                        AppTab::Toolbox,
                        NavIcon::Toolbox,
                        tr(
                            lang,
                            "内核与环境",
                            "核心與環境",
                            "Core & Env",
                            "コアと環境",
                            "코어 및 환경",
                        ),
                    ),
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
                                (
                                    NavIcon::Sun,
                                    tr(
                                        lang,
                                        "切换为浅色主题",
                                        "切換為淺色主題",
                                        "Switch to Light Theme",
                                        "ライトテーマに切替",
                                        "라이트 테마로 전환",
                                    ),
                                )
                            } else {
                                (
                                    NavIcon::Moon,
                                    tr(
                                        lang,
                                        "切换为深色主题",
                                        "切換為深色主題",
                                        "Switch to Dark Theme",
                                        "ダークテーマに切替",
                                        "다크 테마로 전환",
                                    ),
                                )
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
                                tr(
                                    lang,
                                    "展开侧边栏",
                                    "展開側邊欄",
                                    "Expand Sidebar",
                                    "サイドバーを展開",
                                    "사이드바 펼치기",
                                ),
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
                                        RichText::new(tr(
                                            lang,
                                            "内核状态",
                                            "核心狀態",
                                            "Core Status",
                                            "コア状態",
                                            "코어 상태",
                                        ))
                                        .size(11.5)
                                        .strong()
                                        .color(palette.text_secondary),
                                    )
                                    .selectable(false),
                                );
                                let ytdlp_lbl = if self.binaries.ytdlp_path.is_some() {
                                    tr(
                                        lang,
                                        "● yt-dlp 已就绪",
                                        "● yt-dlp 已就緒",
                                        "● yt-dlp Ready",
                                        "● yt-dlp 準備完了",
                                        "● yt-dlp 준비됨",
                                    )
                                } else {
                                    tr(
                                        lang,
                                        "○ yt-dlp 未安装",
                                        "○ yt-dlp 未安裝",
                                        "○ yt-dlp Missing",
                                        "○ yt-dlp 未導入",
                                        "○ yt-dlp 미설치",
                                    )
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
                                    tr(
                                        lang,
                                        "● ffmpeg 已就绪",
                                        "● ffmpeg 已就緒",
                                        "● ffmpeg Ready",
                                        "● ffmpeg 準備完了",
                                        "● ffmpeg 준비됨",
                                    )
                                } else {
                                    tr(
                                        lang,
                                        "○ ffmpeg 未安装",
                                        "○ ffmpeg 未安裝",
                                        "○ ffmpeg Missing",
                                        "○ ffmpeg 未導入",
                                        "○ ffmpeg 미설치",
                                    )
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
                                    tr(
                                        lang,
                                        "● 渲染：GPU 加速",
                                        "● 算繪：GPU 加速",
                                        "● Render: GPU",
                                        "● 描画: GPU",
                                        "● 렌더링: GPU",
                                    )
                                } else {
                                    tr(
                                        lang,
                                        "● 渲染：CPU 软件",
                                        "● 算繪：CPU 軟體",
                                        "● Render: CPU",
                                        "● 描画: CPU",
                                        "● 렌더링: CPU",
                                    )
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
                            .on_hover_text(tr(
                                lang,
                                "点击前往「内核与环境」",
                                "點擊前往「核心與環境」",
                                "Open Core & Environment",
                                "「コアと環境」を開く",
                                "'코어 및 환경' 열기",
                            ))
                            .clicked()
                        {
                            self.tab = AppTab::Toolbox;
                        }

                        ui.add_space(8.0);
                        let (theme_icon, theme_btn_label) = if self.config.dark_mode {
                            (
                                NavIcon::Sun,
                                tr(
                                    lang,
                                    "切换为浅色主题",
                                    "切換為淺色主題",
                                    "Light Theme",
                                    "ライトテーマ",
                                    "라이트 테마",
                                ),
                            )
                        } else {
                            (
                                NavIcon::Moon,
                                tr(
                                    lang,
                                    "切换为深色主题",
                                    "切換為深色主題",
                                    "Dark Theme",
                                    "ダークテーマ",
                                    "다크 테마",
                                ),
                            )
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
                            tr(
                                lang,
                                "收起侧边栏",
                                "收合側邊欄",
                                "Collapse Sidebar",
                                "サイドバーを格納",
                                "사이드바 접기",
                            ),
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
                    self.handle_settings_actions(&ctx, actions);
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
                    let lang = self.saved_config.language;
                    self.show_toast_kind(
                        ToastKind::Info,
                        tr(
                            lang,
                            "已取消当前解析或校验操作",
                            "已取消目前解析或驗證操作",
                            "Cancelled active probe or validation",
                            "解析・検証をキャンセルしました",
                            "현재 분석 또는 검증을 취소했습니다",
                        ),
                    );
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
                        let lang = self.saved_config.language;
                        if !self.binaries_checked {
                            self.show_toast_kind(
                                ToastKind::Warn,
                                tr(
                                    lang,
                                    "正在检测内核环境，请稍候片刻再加入队列",
                                    "正在偵測核心環境，請稍候再加入佇列",
                                    "Checking core binaries, please wait...",
                                    "コア環境を検出中です。少々お待ちください",
                                    "코어 바이너리를 확인 중입니다. 잠시만 기다리세요",
                                ),
                            );
                        } else if (self.toolbox_state.installing_ytdlp || self.engine.is_ytdlp_updating())
                            && !looks_like_direct_media_url(&url)
                        {
                            self.show_toast_kind(
                                ToastKind::Warn,
                                tr(
                                    lang,
                                    "正在更新 yt-dlp 内核，请稍候完成后再加入队列",
                                    "正在更新 yt-dlp 核心，請稍候完成後再加入佇列",
                                    "Updating yt-dlp, please wait...",
                                    "yt-dlp を更新中です。完了までお待ちください",
                                    "yt-dlp를 업데이트 중입니다. 완료 후 계속하세요",
                                ),
                            );
                        } else if self.binaries.ytdlp_path.is_none() && !looks_like_direct_media_url(&url) {
                            self.show_toast_kind(
                                ToastKind::Warn,
                                tr(
                                    lang,
                                    "未检测到 yt-dlp.exe，请前往「内核与环境」一键安装",
                                    "未偵測到 yt-dlp.exe，請前往「核心與環境」一鍵安裝",
                                    "yt-dlp.exe not found; install it in Core & Env",
                                    "yt-dlp.exe が未検出です。「コアと環境」からインストールしてください",
                                    "yt-dlp.exe가 감지되지 않았습니다. '코어 및 환경'에서 설치하세요",
                                ),
                            );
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
                            self.show_toast_kind(
                                ToastKind::Info,
                                tr(
                                    lang,
                                    "正在校验链接并加入下载队列...",
                                    "正在驗證連結並加入下載佇列...",
                                    "Validating URL and adding to queue...",
                                    "URL を検証してキューに追加中...",
                                    "URL을 검증하고 대기열에 추가하는 중...",
                                ),
                            );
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
                            let lang = self.saved_config.language;
                            self.show_toast_kind(
                                ToastKind::Success,
                                tr(
                                    lang,
                                    "已加入下载队列",
                                    "已加入下載佇列",
                                    "Added to download queue",
                                    "キューに追加しました",
                                    "대기열에 추가했습니다",
                                ),
                            );
                        }
                    }
                }
                ProbeAction::EnqueueBatchUrls {
                    urls,
                    options,
                    skipped_note,
                } => {
                    let lang = self.saved_config.language;
                    if urls.is_empty() {
                        continue;
                    }
                    if !self.binaries_checked {
                        self.show_toast_kind(
                            ToastKind::Warn,
                            tr(
                                lang,
                                "正在检测内核环境，请稍候片刻再加入队列",
                                "正在偵測核心環境，請稍候再加入佇列",
                                "Checking core binaries, please wait...",
                                "コア環境を検出中です。少々お待ちください",
                                "코어 바이너리를 확인 중입니다. 잠시만 기다리세요",
                            ),
                        );
                        continue;
                    }
                    if (self.toolbox_state.installing_ytdlp || self.engine.is_ytdlp_updating())
                        && urls.iter().any(|u| !looks_like_direct_media_url(u))
                    {
                        self.show_toast_kind(
                            ToastKind::Warn,
                            tr(
                                lang,
                                "正在更新 yt-dlp 内核，请稍候完成后再加入队列",
                                "正在更新 yt-dlp 核心，請稍候完成後再加入佇列",
                                "Updating yt-dlp, please wait...",
                                "yt-dlp を更新中です。完了までお待ちください",
                                "yt-dlp를 업데이트 중입니다. 완료 후 계속하세요",
                            ),
                        );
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
                        self.show_toast_kind(
                            ToastKind::Warn,
                            tr(
                                lang,
                                "未检测到 yt-dlp.exe，请前往「内核与环境」一键安装",
                                "未偵測到 yt-dlp.exe，請前往「核心與環境」一鍵安裝",
                                "yt-dlp.exe not found; install it in Core & Env",
                                "yt-dlp.exe が未検出です。「コアと環境」からインストールしてください",
                                "yt-dlp.exe가 감지되지 않았습니다. '코어 및 환경'에서 설치하세요",
                            ),
                        );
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
                        let msg = match lang {
                            AppLanguage::ZhCn => format!("已跳过 {note}，开始校验其余 {total} 条链接..."),
                            AppLanguage::ZhTw => format!("已略過 {note}，開始驗證其餘 {total} 筆連結..."),
                            AppLanguage::En => format!("Skipped {note}; validating remaining {total} URL(s)..."),
                            AppLanguage::Ja => format!("{note} をスキップし、残り {total} 件の検証を開始..."),
                            AppLanguage::Ko => format!("{note} 건너뜀, 나머지 {total}개 URL 검증 중..."),
                        };
                        self.show_toast_kind(ToastKind::Warn, msg);
                    } else {
                        let msg = match lang {
                            AppLanguage::ZhCn => format!("开始校验 {total} 条链接..."),
                            AppLanguage::ZhTw => format!("開始驗證 {total} 筆連結..."),
                            AppLanguage::En => format!("Validating {total} URL(s)..."),
                            AppLanguage::Ja => format!("{total} 件の URL を検証中..."),
                            AppLanguage::Ko => format!("{total}개 URL 검증 중..."),
                        };
                        self.show_toast_kind(ToastKind::Info, msg);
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
                    let lang = self.saved_config.language;
                    self.show_toast_kind(
                        ToastKind::Info,
                        tr(
                            lang,
                            "已刷新已完成列表",
                            "已重新整理已完成清單",
                            "Refreshed completed list",
                            "完了一覧を更新しました",
                            "완료 목록을 새로 고쳤습니다",
                        ),
                    );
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
                    let lang = self.saved_config.language;
                    self.show_toast_kind(
                        ToastKind::Info,
                        tr(
                            lang,
                            "已清空已完成记录",
                            "已清空已完成紀錄",
                            "Cleared completed entries",
                            "完了済み記録を消去しました",
                            "완료된 기록을 지웠습니다",
                        ),
                    );
                }
                QueueAction::CopyUrl(url) => {
                    self.copy_to_clipboard_raw(&url, false);
                }
                QueueAction::CopyError(err) => {
                    self.copy_to_clipboard_raw(&err, true);
                }
                QueueAction::CopyCommand(cmd) => {
                    let lang = self.saved_config.language;
                    self.copy_to_clipboard(
                        &cmd,
                        tr(
                            lang,
                            "已复制任务命令",
                            "已複製任務命令",
                            "Copied task command",
                            "コマンドをコピーしました",
                            "작업 명령어를 복사했습니다",
                        ),
                    );
                }
                QueueAction::CopyLogs(logs) => {
                    let lang = self.saved_config.language;
                    if logs.trim().is_empty() {
                        self.show_toast_kind(
                            ToastKind::Warn,
                            tr(
                                lang,
                                "当前暂无日志可复制",
                                "目前暫無日誌可複製",
                                "No logs to copy",
                                "コピーするログがありません",
                                "복사할 로그가 없습니다",
                            ),
                        );
                    } else {
                        self.copy_to_clipboard(
                            &logs,
                            tr(
                                lang,
                                "已复制任务日志",
                                "已複製任務日誌",
                                "Copied task logs",
                                "ログをコピーしました",
                                "작업 로그를 복사했습니다",
                            ),
                        );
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
                        let lang = self.saved_config.language;
                        self.show_toast_kind(
                            ToastKind::Warn,
                            tr(
                                lang,
                                "目标文件或目录不存在（可能已被移动或删除）",
                                "目標檔案或目錄不存在（可能已被移動或刪除）",
                                "Target file or folder not found (may have been moved or deleted)",
                                "ファイルまたはフォルダが見つかりません（移動または削除された可能性があります）",
                                "대상 파일 또는 폴더를 찾을 수 없습니다 (이동되었거나 삭제되었을 수 있음)",
                            ),
                        );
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
                        let lang = self.saved_config.language;
                        self.show_toast_kind(
                            ToastKind::Warn,
                            tr(
                                lang,
                                "目标文件不存在（可能已被移动或删除）",
                                "目標檔案不存在（可能已被移動或刪除）",
                                "Target file not found (may have been moved or deleted)",
                                "ファイルが見つかりません（移動または削除された可能性があります）",
                                "대상 파일을 찾을 수 없습니다 (이동되었거나 삭제되었을 수 있음)",
                            ),
                        );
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
            let lang = self.saved_config.language;
            self.show_toast_kind(
                ToastKind::Warn,
                tr(
                    lang,
                    "未找到可用的临时下载文件",
                    "未找到可用的暫存下載檔案",
                    "No usable temporary download file found",
                    "利用可能な一時ファイルが見つかりません",
                    "사용 가능한 임시 다운로드 파일을 찾을 수 없습니다",
                ),
            );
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
        self.config.language != self.saved_config.language
            || self.config.default_options != self.saved_config.default_options
            || self.config.saved_presets != self.saved_config.saved_presets
            || self.config.clipboard_monitor != self.saved_config.clipboard_monitor
    }

    fn revert_unsaved_settings(&mut self) {
        self.config.language = self.saved_config.language;
        self.config.default_options = self.saved_config.default_options.clone();
        self.config.saved_presets = self.saved_config.saved_presets.clone();
        self.config.clipboard_monitor = self.saved_config.clipboard_monitor;
        self.config.max_concurrent_downloads = self.saved_config.max_concurrent_downloads;
    }

    fn handle_settings_actions(&mut self, ctx: &egui::Context, actions: Vec<SettingsAction>) {
        for act in actions {
            match act {
                SettingsAction::SaveGlobalConfig => match self.config.save() {
                    Ok(()) => {
                        let lang_changed = self.saved_config.language != self.config.language;
                        self.config_read_blocked = false;
                        self.saved_config = self.config.clone();
                        if lang_changed {
                            theme::set_ui_language(ctx, self.saved_config.language);
                            theme::install_windows_cjk_fonts(ctx, self.saved_config.language);
                        }
                        self.engine.set_clipboard_monitor(self.saved_config.clipboard_monitor);
                        self.reset_probe_options_to_template();
                        let lang = self.saved_config.language;
                        let msg = match (self.settings_state.editing_preset_name.as_deref(), lang) {
                            (Some(name), AppLanguage::ZhCn) => format!("模板「{name}」配置已保存到本地"),
                            (Some(name), AppLanguage::ZhTw) => format!("範本「{name}」設定已儲存到本機"),
                            (Some(name), AppLanguage::En) => format!("Preset \"{name}\" saved."),
                            (Some(name), AppLanguage::Ja) => format!("プリセット「{name}」を保存しました"),
                            (Some(name), AppLanguage::Ko) => format!("프리셋 \"{name}\"을(를) 저장했습니다."),
                            (None, AppLanguage::ZhCn) => "「通用默认配置」已保存到本地".to_string(),
                            (None, AppLanguage::ZhTw) => "「通用預設設定」已儲存到本機".to_string(),
                            (None, AppLanguage::En) => "Global Default saved.".to_string(),
                            (None, AppLanguage::Ja) => "「共通既定設定」を保存しました".to_string(),
                            (None, AppLanguage::Ko) => "\"공통 기본 설정\"을 저장했습니다.".to_string(),
                        };
                        self.show_toast_kind(ToastKind::Success, msg);
                    }
                    Err(e) => {
                        let lang = self.saved_config.language;
                        let prefix = tr(
                            lang,
                            "保存配置失败",
                            "儲存設定失敗",
                            "Failed to save config",
                            "設定の保存に失敗しました",
                            "설정 저장 실패",
                        );
                        self.show_toast_kind(ToastKind::Error, format!("{prefix}: {e:#}"));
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
                    let lang = self.saved_config.language;
                    match self.config.save() {
                        Ok(()) => {
                            self.saved_config = self.config.clone();
                            self.settings_state.editing_preset_name = Some(name.clone());
                            let msg = match lang {
                                AppLanguage::ZhCn => format!("已保存模板: {name}"),
                                AppLanguage::ZhTw => format!("已儲存範本: {name}"),
                                AppLanguage::En => format!("Saved preset: {name}"),
                                AppLanguage::Ja => format!("プリセットを保存しました: {name}"),
                                AppLanguage::Ko => format!("프리셋을 저장했습니다: {name}"),
                            };
                            self.show_toast_kind(ToastKind::Success, msg);
                        }
                        Err(e) => {
                            let prefix = tr(
                                lang,
                                "保存模板失败",
                                "儲存範本失敗",
                                "Failed to save preset",
                                "プリセットの保存に失敗",
                                "프리셋 저장 실패",
                            );
                            self.show_toast_kind(ToastKind::Error, format!("{prefix}: {e}"));
                        }
                    }
                }
                SettingsAction::DiscardChanges => {
                    self.revert_unsaved_settings();
                    let lang = self.saved_config.language;
                    self.show_toast_kind(
                        ToastKind::Info,
                        tr(
                            lang,
                            "已取消未保存的更改",
                            "已取消未儲存的變更",
                            "Discarded unsaved changes",
                            "未保存の変更を破棄しました",
                            "저장하지 않은 변경 사항을 취소했습니다",
                        ),
                    );
                }
                SettingsAction::ResetDefaults => {
                    apply_default_settings(&mut self.config);
                    self.engine.set_clipboard_monitor(self.config.clipboard_monitor);
                    if self.config.save().is_ok() {
                        self.saved_config = self.config.clone();
                    }
                    self.reset_probe_options_to_template();
                    let lang = self.saved_config.language;
                    self.show_toast_kind(
                        ToastKind::Success,
                        tr(
                            lang,
                            "已恢复默认下载参数",
                            "已還原預設下載參數",
                            "Restored default settings",
                            "既定の設定に戻しました",
                            "기본 설정으로 복원했습니다",
                        ),
                    );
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
        let lang = self.saved_config.language;
        for act in actions {
            match act {
                ToolboxAction::RedetectBinaries => {
                    self.engine.detect_binaries(
                        self.config.custom_ytdlp_path.clone(),
                        self.config.custom_ffmpeg_path.clone(),
                    );
                    self.show_toast_kind(
                        ToastKind::Info,
                        tr(
                            lang,
                            "正在重新扫描内核路径...",
                            "正在重新掃描核心路徑...",
                            "Rescanning binary paths...",
                            "バイナリパスを再スキャン中...",
                            "바이너리 경로 다시 스캔 중...",
                        ),
                    );
                }
                ToolboxAction::InstallOrUpdateYtdlp => {
                    if self.toolbox_state.installing_ytdlp || self.engine.is_ytdlp_updating() {
                        self.show_toast_kind(
                            ToastKind::Info,
                            tr(
                                lang,
                                "yt-dlp 正在更新中，请稍候",
                                "yt-dlp 正在更新中，請稍候",
                                "yt-dlp update in progress...",
                                "yt-dlp を更新中です",
                                "yt-dlp를 업데이트 중입니다",
                            ),
                        );
                        continue;
                    }
                    if self.is_ytdlp_in_use() {
                        self.show_toast_kind(
                            ToastKind::Warn,
                            tr(
                                lang,
                                "请先等待解析或下载任务完成后再更新 yt-dlp",
                                "請先等待解析或下載任務完成後再更新 yt-dlp",
                                "Wait for active probe/download tasks to finish before updating yt-dlp",
                                "解析・ダウンロード完了後に yt-dlp を更新してください",
                                "분석 또는 다운로드 작업이 끝난 후 yt-dlp를 업데이트하세요",
                            ),
                        );
                        continue;
                    }
                    self.toolbox_state.installing_ytdlp = true;
                    self.toolbox_state.install_downloaded = 0;
                    self.toolbox_state.install_total = None;
                    self.toolbox_state.install_message = Some(
                        tr(
                            lang,
                            "正在连接 GitHub Releases 下载最新 yt-dlp.exe ...",
                            "正在連線 GitHub Releases 下載最新 yt-dlp.exe ...",
                            "Connecting to GitHub Releases for latest yt-dlp.exe...",
                            "GitHub Releases から最新の yt-dlp.exe を取得中...",
                            "GitHub Releases에서 최신 yt-dlp.exe 다운로드 연결 중...",
                        )
                        .to_string(),
                    );
                    let proxy = (!self.config.default_options.proxy.trim().is_empty())
                        .then(|| self.config.default_options.proxy.trim().to_string());
                    self.engine.install_or_update_ytdlp(proxy);
                }
                ToolboxAction::InstallOrUpdateFfmpeg => {
                    if self.is_ffmpeg_in_use() {
                        self.show_toast_kind(
                            ToastKind::Warn,
                            tr(
                                lang,
                                "请先等待下载或后处理任务完成后再更新 ffmpeg",
                                "請先等待下載或後處理任務完成後再更新 ffmpeg",
                                "Wait for active download/post-processing tasks to finish before updating ffmpeg",
                                "ダウンロード・後処理完了後に ffmpeg を更新してください",
                                "다운로드 또는 후처리 작업이 끝난 후 ffmpeg를 업데이트하세요",
                            ),
                        );
                        continue;
                    }
                    self.toolbox_state.installing_ffmpeg = true;
                    self.toolbox_state.ffmpeg_install_downloaded = 0;
                    self.toolbox_state.ffmpeg_install_total = None;
                    self.toolbox_state.ffmpeg_install_stage = "正在连接 GitHub".to_string();
                    self.toolbox_state.ffmpeg_install_message = Some(
                        tr(
                            lang,
                            "正在下载 yt-dlp/FFmpeg-Builds 最新 win64-gpl 套件...",
                            "正在下載 yt-dlp/FFmpeg-Builds 最新 win64-gpl 套件...",
                            "Downloading latest yt-dlp/FFmpeg-Builds win64-gpl bundle...",
                            "yt-dlp/FFmpeg-Builds 最新版 win64-gpl をダウンロード中...",
                            "최신 yt-dlp/FFmpeg-Builds win64-gpl 패키지 다운로드 중...",
                        )
                        .to_string(),
                    );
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
                        self.show_toast_kind(
                            ToastKind::Info,
                            tr(
                                lang,
                                "正在下载安装程序，请稍候",
                                "正在下載安裝程式，請稍候",
                                "Downloading installer, please wait...",
                                "インストーラーをダウンロード中です",
                                "설치 프로그램을 다운로드 중입니다",
                            ),
                        );
                        continue;
                    }
                    self.toolbox_state.downloading_app_update = true;
                    self.toolbox_state.app_update_downloaded = 0;
                    self.toolbox_state.app_update_total = None;
                    self.toolbox_state.app_update_error = None;
                    self.toolbox_state.app_update_message = Some(
                        tr(
                            lang,
                            "正在下载 WinYtdlp 安装程序...",
                            "正在下載 WinYtdlp 安裝程式...",
                            "Downloading WinYtdlp installer...",
                            "WinYtdlp インストーラーをダウンロード中...",
                            "WinYtdlp 설치 프로그램 다운로드 중...",
                        )
                        .to_string(),
                    );
                    let proxy = (!self.config.default_options.proxy.trim().is_empty())
                        .then(|| self.config.default_options.proxy.trim().to_string());
                    self.engine.download_app_installer(installer_url, proxy);
                }
                ToolboxAction::OpenUrl(url) => {
                    if let Err(err) = open::that(&url) {
                        let prefix = tr(
                            lang,
                            "打开链接失败",
                            "開啟連結失敗",
                            "Failed to open URL",
                            "URL を開けません",
                            "URL을 열지 못했습니다",
                        );
                        self.show_toast_kind(ToastKind::Error, format!("{prefix}: {err}"));
                    }
                }
                ToolboxAction::OpenPath(path) => {
                    if !path.exists() {
                        let _ = std::fs::create_dir_all(&path);
                    }
                    if let Err(err) = open::that(&path) {
                        let prefix = tr(
                            lang,
                            "打开目录失败",
                            "開啟目錄失敗",
                            "Failed to open folder",
                            "フォルダを開けません",
                            "폴더를 열지 못했습니다",
                        );
                        self.show_toast_kind(ToastKind::Error, format!("{prefix}: {err}"));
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
        assert_eq!(batch.record_success(AppTab::Probe, AppLanguage::ZhCn), (true, None));
        // User switches back to Probe; items 2..=9 succeed -> never force-switches again, no toast.
        for _ in 2..=9 {
            assert_eq!(batch.record_success(AppTab::Probe, AppLanguage::ZhCn), (false, None));
        }
        // Item 10 fails -> batch finishes and emits single summary toast.
        assert_eq!(
            batch.record_failure(AppLanguage::ZhCn),
            Some((ToastKind::Warn, "批量导入完成：成功 9 条，失败 1 条".to_string()))
        );
    }

    #[test]
    fn batch_validation_all_success_and_all_failure_summaries() {
        let mut all_ok = ValidationBatchState::new_batch(1, 2, 0);
        assert_eq!(
            all_ok.record_success(AppTab::Settings, AppLanguage::ZhCn),
            (false, None)
        );
        assert_eq!(
            all_ok.record_success(AppTab::Probe, AppLanguage::ZhCn),
            (false, Some((ToastKind::Success, "批量导入完成：成功 2 条".to_string())))
        );

        let mut all_err = ValidationBatchState::new_batch(2, 3, 1);
        assert_eq!(all_err.record_failure(AppLanguage::ZhCn), None);
        assert_eq!(
            all_err.record_failure(AppLanguage::ZhCn),
            Some((ToastKind::Error, "批量导入完成：成功 0 条，失败 3 条".to_string()))
        );
    }

    #[test]
    fn single_validation_always_switches_tab_without_batch_summary() {
        let mut single = ValidationBatchState::new_single(4);
        assert_eq!(single.record_success(AppTab::Probe, AppLanguage::ZhCn), (true, None));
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
