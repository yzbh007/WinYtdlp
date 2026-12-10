use futures_util::StreamExt;
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, ETAG, IF_RANGE, LAST_MODIFIED, RANGE};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::command_builder::build_download_args;
use crate::config::{DownloadOptions, OverwriteMode};
use crate::engine::binary_mgr::configure_subprocess;
use crate::engine::prober::{format_ytdlp_primary_error, infer_filename_from_url};
use crate::engine::process_guard::{ProcessJobGuard, attach_job_guard, mark_dir_hidden};
use crate::models::{EngineKind, TaskProgress, TaskStatus};
use crate::progress_parser::{ParsedLine, parse_ytdlp_line};

/// Events sent from background workers to the GUI / scheduler.
#[derive(Debug, Clone)]
pub enum WorkerEvent {
    StatusChanged {
        task_id: Uuid,
        status: TaskStatus,
    },
    Progress {
        task_id: Uuid,
        progress: TaskProgress,
    },
    OutputFile {
        task_id: Uuid,
        path: PathBuf,
    },
    LogLine {
        task_id: Uuid,
        line: String,
    },
    Finished {
        task_id: Uuid,
        final_path: Option<PathBuf>,
        file_size: Option<u64>,
        error: Option<String>,
        was_paused: bool,
        was_cancelled: bool,
    },
}

pub struct DownloadJob {
    pub task_id: Uuid,
    pub url: String,
    pub options: DownloadOptions,
    pub engine_kind: EngineKind,
    pub ytdlp_path: Option<PathBuf>,
    pub ffmpeg_path: Option<PathBuf>,
    pub is_live: bool,
    pub cancel_token: CancellationToken,
    pub pause_flag: Arc<AtomicBool>,
}

/// Execute a download task using either `yt-dlp.exe` or the native Rust HTTP downloader.
pub async fn run_download_job(job: DownloadJob, tx: mpsc::UnboundedSender<WorkerEvent>) {
    let _ = tx.send(WorkerEvent::StatusChanged {
        task_id: job.task_id,
        status: TaskStatus::Downloading,
    });

    if let Err(e) = tokio::fs::create_dir_all(&job.options.save_dir).await {
        let _ = tx.send(WorkerEvent::Finished {
            task_id: job.task_id,
            final_path: None,
            file_size: None,
            error: Some(format!("无法创建输出目录: {e}")),
            was_paused: false,
            was_cancelled: false,
        });
        return;
    }

    match job.engine_kind {
        EngineKind::YtDlp => {
            if let Some(ytdlp_exe) = job.ytdlp_path.clone() {
                run_ytdlp_process(&job, &ytdlp_exe, &tx).await;
            } else {
                let _ = tx.send(WorkerEvent::Finished {
                    task_id: job.task_id,
                    final_path: None,
                    file_size: None,
                    error: Some("未找到 yt-dlp.exe，请先在【内核与环境】一键安装内核".to_string()),
                    was_paused: false,
                    was_cancelled: false,
                });
            }
        }
        EngineKind::NativeHttp => {
            run_native_http(&job, &tx).await;
        }
    }
}

static RESERVED_PATHS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

struct ReservedPathGuard(PathBuf);

impl Drop for ReservedPathGuard {
    fn drop(&mut self) {
        if let Some(m) = RESERVED_PATHS.get()
            && let Ok(mut set) = m.lock()
        {
            set.remove(&self.0);
        }
    }
}

/// Find the next unused `stem (N).ext` path on disk (also avoiding paths currently reserved
/// by concurrent workers).
pub(crate) fn find_next_available_path(target: &Path) -> PathBuf {
    let lock = RESERVED_PATHS.get_or_init(|| Mutex::new(HashSet::new()));
    let set = lock.lock().unwrap_or_else(|e| e.into_inner());
    find_next_available_path_locked(target, &set)
}

fn find_next_available_path_locked(target: &Path, reserved: &HashSet<PathBuf>) -> PathBuf {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let stem = target.file_stem().and_then(|s| s.to_str()).unwrap_or("output");
    let ext = target.extension().and_then(|s| s.to_str()).unwrap_or("");

    for idx in 1..=9999usize {
        let name = if ext.is_empty() {
            format!("{stem} ({idx})")
        } else {
            format!("{stem} ({idx}).{ext}")
        };
        let candidate = parent.join(&name);
        let part_candidate = parent.join(format!("{name}.part"));
        if !candidate.exists() && !part_candidate.exists() && !reserved.contains(&candidate) {
            return candidate;
        }
    }
    let short_id = &Uuid::new_v4().simple().to_string()[..8];
    let fallback_name = if ext.is_empty() {
        format!("{stem} ({short_id})")
    } else {
        format!("{stem} ({short_id}).{ext}")
    };
    parent.join(fallback_name)
}

/// Atomically reserve the next unused output path across concurrent download workers.
fn reserve_available_path(target: &Path) -> ReservedPathGuard {
    let lock = RESERVED_PATHS.get_or_init(|| Mutex::new(HashSet::new()));
    let mut set = lock.lock().unwrap_or_else(|e| e.into_inner());
    let candidate = find_next_available_path_locked(target, &set);
    set.insert(candidate.clone());
    ReservedPathGuard(candidate)
}

enum PathReservation {
    Reserved(ReservedPathGuard),
    SkipExisting(PathBuf),
}

fn acquire_output_path(target: &Path, mode: OverwriteMode) -> PathReservation {
    let lock = RESERVED_PATHS.get_or_init(|| Mutex::new(HashSet::new()));
    let mut set = lock.lock().unwrap_or_else(|e| e.into_inner());

    match mode {
        OverwriteMode::SkipExisting if target.exists() => PathReservation::SkipExisting(target.to_path_buf()),
        OverwriteMode::AutoRename | OverwriteMode::SkipExisting => {
            let chosen = if !target.exists() && !set.contains(target) {
                target.to_path_buf()
            } else {
                find_next_available_path_locked(target, &set)
            };
            set.insert(chosen.clone());
            PathReservation::Reserved(ReservedPathGuard(chosen))
        }
        OverwriteMode::ForceOverwrite => {
            let chosen = if !set.contains(target) {
                target.to_path_buf()
            } else {
                find_next_available_path_locked(target, &set)
            };
            set.insert(chosen.clone());
            PathReservation::Reserved(ReservedPathGuard(chosen))
        }
    }
}

/// Build an output template relative to `save_dir` for a renamed target path without mutating `save_dir`.
fn build_relative_renamed_template(save_dir: &Path, next_path: &Path) -> String {
    let rel_dir = next_path
        .parent()
        .and_then(|p| p.strip_prefix(save_dir).ok())
        .filter(|rel| !rel.as_os_str().is_empty());
    let escaped_stem = next_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video")
        .replace('%', "%%");
    match rel_dir {
        Some(rel) => {
            let rel_norm = rel.to_string_lossy().replace('\\', "/").replace('%', "%%");
            format!("{rel_norm}/{escaped_stem}.%(ext)s")
        }
        None => format!("{escaped_stem}.%(ext)s"),
    }
}

/// Best-effort preflight collision check for probed single-video downloads when
/// `OverwriteMode::AutoRename` is active.
///
/// Expands the user's custom `output_template` with probed metadata; if every placeholder
/// resolves and the target file already exists, rewrites `options` to target the next
/// available `stem (N).%(ext)s` path so `yt-dlp` doesn't waste a full extraction pass.
/// Resolve the expected final output path for a probed download, rewriting `options`
/// to `stem (N).%(ext)s` if `OverwriteMode::AutoRename` is active and the target
/// already exists on disk or is claimed by another active/queued task.
pub fn resolve_probe_output_path(
    info: &crate::models::VideoInfo,
    options: &mut DownloadOptions,
    active_paths: &[PathBuf],
) -> Option<PathBuf> {
    if info.is_live || info.engine_hint == crate::models::EngineKind::NativeHttp {
        return None;
    }

    let exts: Vec<&str> = if options.audio_extract {
        let fmt = options.audio_format.trim();
        if fmt.is_empty() || fmt.eq_ignore_ascii_case("best") {
            return None;
        }
        vec![fmt]
    } else {
        let fmt = options.merge_output_format.trim();
        if !fmt.is_empty() && !fmt.eq_ignore_ascii_case("auto") {
            vec![fmt]
        } else {
            match options.quality_preset {
                crate::config::QualityPreset::BestMp4 | crate::config::QualityPreset::Compat1080p => vec!["mp4"],
                crate::config::QualityPreset::BestMkv4K => vec!["mkv"],
                _ => vec!["mp4", "mkv", "webm"],
            }
        }
    };

    let raw_tpl = options.output_template.trim();
    let effective_tpl = if raw_tpl == "%(title)s [%(id)s].%(ext)s" {
        match options.quality_preset {
            crate::config::QualityPreset::CustomFormat => "%(title)s [%(id)s] [%(format_id)s].%(ext)s",
            crate::config::QualityPreset::BestMkv4K => "%(title)s [%(id)s] [4K].%(ext)s",
            _ => raw_tpl,
        }
    } else {
        raw_tpl
    };

    let title = crate::models::sanitize_windows_filename(info.title.trim());
    let id = crate::models::sanitize_windows_filename(info.id.trim());
    let mut base = effective_tpl.replace("%(title)s", &title).replace("%(id)s", &id);
    if let Some(uploader) = info.uploader.as_deref() {
        base = base.replace(
            "%(uploader)s",
            &crate::models::sanitize_windows_filename(uploader.trim()),
        );
    }
    if let Some(channel) = info.channel.as_deref() {
        base = base.replace("%(channel)s", &crate::models::sanitize_windows_filename(channel.trim()));
    }

    let mut first_candidate: Option<PathBuf> = None;
    for ext in exts {
        let expanded = base.replace("%(ext)s", ext);
        if expanded.contains("%(") {
            return None;
        }
        let mut candidate = options.save_dir.clone();
        for seg in expanded.split(['/', '\\']).filter(|s| !s.is_empty()) {
            candidate.push(seg);
        }
        if first_candidate.is_none() {
            first_candidate = Some(candidate.clone());
        }
        let part_candidate = candidate.with_extension(format!("{ext}.part"));
        let in_active = active_paths.iter().any(|p| p == &candidate);
        if options.overwrite_mode == OverwriteMode::AutoRename
            && (candidate.exists() || part_candidate.exists() || in_active)
        {
            let lock = RESERVED_PATHS.get_or_init(|| Mutex::new(HashSet::new()));
            let mut combined = lock.lock().unwrap_or_else(|e| e.into_inner()).clone();
            combined.extend(active_paths.iter().cloned());
            let next_path = find_next_available_path_locked(&candidate, &combined);
            options.output_template = build_relative_renamed_template(&options.save_dir, &next_path);
            options.overwrite_mode = OverwriteMode::SkipExisting;
            return Some(next_path);
        }
    }
    first_candidate
}

const TEMP_ROOT_NAME: &str = ".winytdlp_tmp";

pub fn task_temp_dir(save_dir: &Path, task_id: Uuid) -> PathBuf {
    save_dir.join(TEMP_ROOT_NAME).join(task_id.to_string())
}

pub fn cleanup_task_temp_dir(save_dir: &Path, task_id: Uuid) {
    let dir = task_temp_dir(save_dir, task_id);
    if dir.exists() {
        for attempt in 0..4 {
            match std::fs::remove_dir_all(&dir) {
                Ok(()) => break,
                Err(_) if attempt < 3 => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }
    }
    let root = save_dir.join(TEMP_ROOT_NAME);
    if root.exists() {
        // Only removes the hidden temp root once no active/paused task folders remain.
        let _ = std::fs::remove_dir(&root);
    }
}

fn cleanup_partial_output_files(path: &Path) {
    let raw = path.to_string_lossy();
    for suffix in [".part", ".ytdl"] {
        let candidate = PathBuf::from(format!("{raw}{suffix}"));
        if candidate.exists() {
            let _ = std::fs::remove_file(&candidate);
        }
    }
}

enum YtdlpRunOutcome {
    Finished,
    NeedsAutoRename(PathBuf),
    RetryWithoutEmbedThumbnail,
}

async fn run_ytdlp_process(job: &DownloadJob, ytdlp_exe: &Path, tx: &mpsc::UnboundedSender<WorkerEvent>) {
    let mut current_opts = job.options.clone();
    let mut rename_attempts: u8 = 0;
    let mut allow_thumbnail_fallback = true;
    let mut _reserved_guard: Option<ReservedPathGuard> = None;

    loop {
        match run_ytdlp_once(
            job,
            ytdlp_exe,
            &current_opts,
            tx,
            rename_attempts < 3,
            allow_thumbnail_fallback,
        )
        .await
        {
            YtdlpRunOutcome::Finished => break,
            YtdlpRunOutcome::NeedsAutoRename(existing_path) => {
                rename_attempts += 1;
                let guard = reserve_available_path(&existing_path);
                let next_path = guard.0.clone();
                _reserved_guard = Some(guard);
                current_opts.output_template = build_relative_renamed_template(&current_opts.save_dir, &next_path);
                current_opts.overwrite_mode = OverwriteMode::SkipExisting;

                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line: format!("[WinYtdlp] 检测到同名文件已存在，自动重命名为: {}", next_path.display()),
                });
                let _ = tx.send(WorkerEvent::OutputFile {
                    task_id: job.task_id,
                    path: next_path,
                });
                let _ = tx.send(WorkerEvent::StatusChanged {
                    task_id: job.task_id,
                    status: TaskStatus::Downloading,
                });
                let _ = tx.send(WorkerEvent::Progress {
                    task_id: job.task_id,
                    progress: TaskProgress {
                        stage_label: "发现同名文件，正在自动编号重下...".to_string(),
                        ..Default::default()
                    },
                });
            }
            YtdlpRunOutcome::RetryWithoutEmbedThumbnail => {
                allow_thumbnail_fallback = false;
                current_opts.embed_thumbnail = false;
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line: "[WinYtdlp] 封面图转换失败（AVIF 等特殊封面不被 yt-dlp 的 ffmpeg 参数兼容），已自动跳过封面嵌入并完成保存".to_string(),
                });
                let _ = tx.send(WorkerEvent::StatusChanged {
                    task_id: job.task_id,
                    status: TaskStatus::Downloading,
                });
                let _ = tx.send(WorkerEvent::Progress {
                    task_id: job.task_id,
                    progress: TaskProgress {
                        percent: 99.0,
                        stage_label: "跳过不兼容封面，正在完成保存...".to_string(),
                        ..Default::default()
                    },
                });
            }
        }
    }
}

#[derive(Clone)]
struct SidecarCandidate {
    actual_path: PathBuf,
    final_target: Option<(PathBuf, bool)>,
}

fn cleanup_owned_sidecars(sidecars: &[SidecarCandidate], temp_dir: &Path, run_started_at: SystemTime) {
    for sc in sidecars {
        if sc.actual_path.starts_with(temp_dir) {
            let _ = std::fs::remove_file(&sc.actual_path);
        } else if let Ok(meta) = std::fs::metadata(&sc.actual_path)
            && meta
                .created()
                .or_else(|_| meta.modified())
                .is_ok_and(|t| t >= run_started_at)
        {
            let _ = std::fs::remove_file(&sc.actual_path);
        }
        if let Some((ref dst, existed_before)) = sc.final_target
            && !existed_before
            && dst.exists()
        {
            let _ = std::fs::remove_file(dst);
        }
    }
}

async fn run_ytdlp_once(
    job: &DownloadJob,
    ytdlp_exe: &Path,
    options: &DownloadOptions,
    tx: &mpsc::UnboundedSender<WorkerEvent>,
    allow_auto_rename: bool,
    allow_thumbnail_fallback: bool,
) -> YtdlpRunOutcome {
    let run_started_at = SystemTime::now();
    let mut args = build_download_args(&job.url, options, job.ffmpeg_path.as_deref(), false);

    let mut desired_live_ext: Option<&'static str> = None;
    let mut archived_live_segs: Vec<PathBuf> = Vec::new();
    let temp_root = options.save_dir.join(TEMP_ROOT_NAME);
    let temp_dir = task_temp_dir(&options.save_dir, job.task_id);
    let using_temp_dir = tokio::fs::create_dir_all(&temp_dir).await.is_ok();
    if job.is_live {
        desired_live_ext = prepare_live_args_and_desired_ext(&mut args);
        if using_temp_dir {
            archived_live_segs = archive_live_segments(&temp_dir).await;
            if !archived_live_segs.is_empty() {
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line: format!(
                        "[WinYtdlp] 已保留 {} 个历史直播分段，本次新录片段将在结束后自动无损合并",
                        archived_live_segs.len()
                    ),
                });
            }
        }
    }
    if using_temp_dir {
        mark_dir_hidden(&temp_root);
        let insert_at = args.len().saturating_sub(1);
        args.insert(insert_at, "-P".to_string());
        args.insert(insert_at + 1, format!("temp:{}", temp_dir.to_string_lossy()));
    }

    let mut cmd = Command::new(ytdlp_exe);
    configure_subprocess(&mut cmd);
    cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(WorkerEvent::Finished {
                task_id: job.task_id,
                final_path: None,
                file_size: None,
                error: Some(format!("启动 yt-dlp.exe 失败: {e}")),
                was_paused: false,
                was_cancelled: false,
            });
            return YtdlpRunOutcome::Finished;
        }
    };

    let mut job_guard = attach_job_guard(&child);

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (line_tx, mut line_rx) = mpsc::channel::<(bool, String)>(1024);

    if let Some(out) = stdout {
        let ltx = line_tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::with_capacity(512);
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf).trim_end().to_string();
                        if !line.is_empty() && ltx.send((false, line)).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });
    }

    if let Some(err) = stderr {
        let ltx = line_tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::with_capacity(512);
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf).trim_end().to_string();
                        if !line.is_empty() && ltx.send((true, line)).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });
    }
    drop(line_tx);

    let mut last_error_line: Option<String> = None;
    let mut detected_output_path: Option<PathBuf> = None;
    let mut fallback_sidecar_path: Option<PathBuf> = None;
    let mut downloaded_sidecars: Vec<SidecarCandidate> = Vec::new();
    let mut tentative_output_path: Option<PathBuf> = None;
    let mut last_media_dest_path: Option<PathBuf> = None;
    let mut saw_video_remuxer = false;
    let mut remux_dest_path: Option<PathBuf> = None;
    let mut saw_thumbnail_convertor = false;
    let mut was_cancelled = false;
    let mut was_paused = false;
    let saw_media_download = std::sync::atomic::AtomicBool::new(false);
    let mut current_dest_is_sidecar = false;
    let mut was_already_downloaded = false;
    let entered_postprocessing = std::sync::atomic::AtomicBool::new(false);
    let mut stream_max_percent: f32 = 0.0;
    let stream_max_downloaded = std::sync::atomic::AtomicU64::new(0);
    let mut last_progress_emit: Option<Instant> = None;
    let mut exit_status: Option<std::io::Result<std::process::ExitStatus>> = None;

    let mut handle_line = |is_err: bool, line: String| {
        if is_err && (line.contains("ERROR:") || line.to_ascii_lowercase().contains("error")) {
            last_error_line = Some(line.clone());
        }
        if line.starts_with("[VideoRemuxer]") {
            saw_video_remuxer = true;
            if let Some((_, dest)) = line.split_once("; Destination: ") {
                remux_dest_path = Some(PathBuf::from(dest.trim().trim_matches('"')));
            }
        } else if line.starts_with("[ThumbnailsConvertor]") {
            saw_thumbnail_convertor = true;
        } else if let Some(merged) = line.strip_prefix("[Merger] Merging formats into ") {
            let merged_path = PathBuf::from(merged.trim().trim_matches('"'));
            last_media_dest_path = Some(merged_path);
        }
        match parse_ytdlp_line(&line) {
            ParsedLine::Progress(mut progress) => {
                if job.is_live {
                    progress.stage_label = "正在录制直播流（实时流无总进度）".to_string();
                }
                if !current_dest_is_sidecar {
                    saw_media_download.store(true, Ordering::Relaxed);
                }
                // Keep per-stream progress monotonic so concurrent fragment workers (-N 4)
                // and fluctuating total_bytes_estimate never make the bar jitter backward.
                if let (Some(fi), Some(fc)) = (progress.fragment_index, progress.fragment_count)
                    && fc > 1
                    && fi < fc
                    && progress.percent >= 99.9
                {
                    progress.percent = ((fi as f32 / fc as f32) * 100.0).clamp(0.0, 99.9);
                }
                if progress.percent < stream_max_percent {
                    progress.percent = stream_max_percent;
                } else {
                    stream_max_percent = progress.percent;
                }
                let max_dl = stream_max_downloaded.load(Ordering::Relaxed);
                if progress.downloaded_bytes < max_dl {
                    progress.downloaded_bytes = max_dl;
                } else {
                    stream_max_downloaded.store(progress.downloaded_bytes, Ordering::Relaxed);
                }
                if let Some(total) = progress.total_bytes
                    && total < progress.downloaded_bytes
                {
                    progress.total_bytes = Some(progress.downloaded_bytes);
                }
                if progress.percent >= 99.9
                    || last_progress_emit.is_none_or(|t| t.elapsed() >= Duration::from_millis(80))
                {
                    last_progress_emit = Some(Instant::now());
                    let _ = tx.send(WorkerEvent::Progress {
                        task_id: job.task_id,
                        progress,
                    });
                }
            }
            ParsedLine::Stage(stage_label) => {
                let _ = tx.send(WorkerEvent::Progress {
                    task_id: job.task_id,
                    progress: TaskProgress {
                        percent: stream_max_percent,
                        downloaded_bytes: stream_max_downloaded.load(Ordering::Relaxed),
                        total_bytes: None,
                        speed_bytes_per_sec: None,
                        eta_seconds: None,
                        fragment_index: None,
                        fragment_count: None,
                        stage_label,
                    },
                });
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line,
                });
            }
            ParsedLine::PostProcessing(stage) => {
                entered_postprocessing.store(true, Ordering::Relaxed);
                let _ = tx.send(WorkerEvent::StatusChanged {
                    task_id: job.task_id,
                    status: TaskStatus::PostProcessing(stage),
                });
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line,
                });
            }
            ParsedLine::Destination(path) => {
                // Starting a new output stream (e.g. audio after video): reset per-stream high-water marks.
                stream_max_percent = 0.0;
                stream_max_downloaded.store(0, Ordering::Relaxed);
                last_progress_emit = None;
                current_dest_is_sidecar = is_auxiliary_sidecar_path(&path);
                if !current_dest_is_sidecar {
                    last_media_dest_path = Some(path.clone());
                }
                let is_temp = using_temp_dir && path.starts_with(&temp_dir);
                if current_dest_is_sidecar {
                    let final_target = if is_temp {
                        path.file_name().map(|fname| {
                            let dst = options.save_dir.join(fname);
                            let existed = dst.exists();
                            (dst, existed)
                        })
                    } else {
                        None
                    };
                    downloaded_sidecars.push(SidecarCandidate {
                        actual_path: path.clone(),
                        final_target,
                    });
                    if !is_temp {
                        fallback_sidecar_path = Some(path);
                    }
                } else if !is_temp {
                    detected_output_path = Some(path.clone());
                    let _ = tx.send(WorkerEvent::OutputFile {
                        task_id: job.task_id,
                        path,
                    });
                } else if detected_output_path.is_none()
                    && let Some(fname) = path.file_name()
                {
                    tentative_output_path = Some(options.save_dir.join(fname));
                }
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line,
                });
            }
            ParsedLine::AlreadyDownloaded(path) => {
                current_dest_is_sidecar = is_auxiliary_sidecar_path(&path);
                if !current_dest_is_sidecar {
                    last_media_dest_path = Some(path.clone());
                }
                let is_temp = using_temp_dir && path.starts_with(&temp_dir);
                if !current_dest_is_sidecar {
                    was_already_downloaded = true;
                    if !is_temp {
                        detected_output_path = Some(path.clone());
                        let _ = tx.send(WorkerEvent::OutputFile {
                            task_id: job.task_id,
                            path,
                        });
                    }
                } else if !is_temp {
                    fallback_sidecar_path = Some(path);
                }
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line,
                });
            }
            ParsedLine::Log(msg) => {
                if !msg.is_empty() {
                    let _ = tx.send(WorkerEvent::LogLine {
                        task_id: job.task_id,
                        line: msg,
                    });
                }
            }
        }
    };

    let mut live_poll_tick = tokio::time::interval(Duration::from_secs(1));
    live_poll_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_live_poll_bytes: u64 = 0;
    let mut last_live_poll_at = tokio::time::Instant::now();

    loop {
        tokio::select! {
            _ = live_poll_tick.tick(), if job.is_live && using_temp_dir && !entered_postprocessing.load(Ordering::Relaxed) => {
                if let Some(bytes) = sum_temp_media_bytes(&temp_dir).await {
                    let now = tokio::time::Instant::now();
                    let elapsed = now.duration_since(last_live_poll_at).as_secs_f64();
                    let speed = if elapsed > 0.2 && bytes >= last_live_poll_bytes {
                        Some((bytes - last_live_poll_bytes) as f64 / elapsed)
                    } else {
                        None
                    };
                    last_live_poll_bytes = bytes;
                    last_live_poll_at = now;
                    if bytes > stream_max_downloaded.load(Ordering::Relaxed) {
                        stream_max_downloaded.store(bytes, Ordering::Relaxed);
                    }
                    saw_media_download.store(true, Ordering::Relaxed);
                    let _ = tx.send(WorkerEvent::Progress {
                        task_id: job.task_id,
                        progress: TaskProgress {
                            percent: 0.0,
                            downloaded_bytes: stream_max_downloaded.load(Ordering::Relaxed),
                            total_bytes: None,
                            speed_bytes_per_sec: speed,
                            eta_seconds: None,
                            fragment_index: None,
                            fragment_count: None,
                            stage_label: "正在录制直播流（实时流无总进度）".to_string(),
                        },
                    });
                }
            }
            _ = job.cancel_token.cancelled() => {
                was_paused = job.pause_flag.load(Ordering::SeqCst);
                was_cancelled = !was_paused;
                terminate_child_tree(&mut child, &mut job_guard).await;
                break;
            }
            res = child.wait() => {
                exit_status = Some(res);
                // Drain remaining buffered stdout/stderr lines briefly so we don't hang if a
                // grandchild inherited the pipe, then terminate any remaining job descendants.
                let deadline = tokio::time::Instant::now() + Duration::from_millis(300);
                while let Ok(Some((is_err, line))) =
                    tokio::time::timeout_at(deadline, line_rx.recv()).await
                {
                    handle_line(is_err, line);
                }
                break;
            }
            maybe_line = line_rx.recv() => {
                match maybe_line {
                    Some((is_err, line)) => handle_line(is_err, line),
                    None => break,
                }
            }
        }
    }

    // Ensure no descendant (e.g. stray ffmpeg.exe) can outlive this yt-dlp invocation or hold locks.
    if let Some(mut guard) = job_guard.take() {
        guard.terminate();
    }

    if was_cancelled || was_paused {
        if using_temp_dir && (was_cancelled || entered_postprocessing.load(Ordering::Relaxed)) {
            cleanup_task_temp_dir(&options.save_dir, job.task_id);
            if was_paused && entered_postprocessing.load(Ordering::Relaxed) {
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line: "[WinYtdlp] 后处理阶段暂停，已清理残缺临时文件以确保下次继续时正常完成".to_string(),
                });
            }
        }
        if was_cancelled {
            cleanup_owned_sidecars(&downloaded_sidecars, &temp_dir, run_started_at);
            if let Some(ref p) = detected_output_path {
                cleanup_partial_output_files(p);
            }
            if let Some(ref p) = tentative_output_path {
                cleanup_partial_output_files(p);
            }
        }
        let _ = tx.send(WorkerEvent::Finished {
            task_id: job.task_id,
            final_path: if was_cancelled { None } else { detected_output_path },
            file_size: None,
            error: None,
            was_paused,
            was_cancelled,
        });
        return YtdlpRunOutcome::Finished;
    }

    let exit = match exit_status {
        Some(res) => res,
        None => child.wait().await,
    };
    match exit {
        Ok(status) if status.success() => {
            if allow_auto_rename
                && options.overwrite_mode == OverwriteMode::AutoRename
                && was_already_downloaded
                && !saw_media_download.load(Ordering::Relaxed)
                && let Some(existing_path) = detected_output_path
            {
                // Clean up only sidecar files newly created by this pre-rename pass so
                // pre-existing user subtitles/thumbnails are never deleted.
                cleanup_owned_sidecars(&downloaded_sidecars, &temp_dir, run_started_at);
                return YtdlpRunOutcome::NeedsAutoRename(existing_path);
            }

            if detected_output_path.is_none()
                && let Some(tentative) = tentative_output_path
                && tentative.exists()
            {
                detected_output_path = Some(tentative);
            }
            if detected_output_path.is_none() {
                detected_output_path = fallback_sidecar_path;
            }

            if job.is_live && (!archived_live_segs.is_empty() || desired_live_ext.is_some()) {
                let _ = tx.send(WorkerEvent::StatusChanged {
                    task_id: job.task_id,
                    status: TaskStatus::PostProcessing("正在无损合并/封装直播视频...".to_string()),
                });
                if let Some(merged) = finalize_live_output(LiveFinalizeParams {
                    temp_dir: &temp_dir,
                    save_dir: &options.save_dir,
                    ffmpeg_path: job.ffmpeg_path.as_deref(),
                    archived_segs: &archived_live_segs,
                    final_seg: detected_output_path.clone(),
                    desired_ext: desired_live_ext,
                    task_id: job.task_id,
                    tx,
                    cancel_token: &job.cancel_token,
                })
                .await
                {
                    detected_output_path = Some(merged);
                }
                if job.cancel_token.is_cancelled() {
                    let paused_now = job.pause_flag.load(Ordering::SeqCst);
                    let cancelled_now = !paused_now;
                    if cancelled_now && using_temp_dir {
                        cleanup_task_temp_dir(&options.save_dir, job.task_id);
                    }
                    let _ = tx.send(WorkerEvent::Finished {
                        task_id: job.task_id,
                        final_path: if cancelled_now { None } else { detected_output_path },
                        file_size: None,
                        error: None,
                        was_paused: paused_now,
                        was_cancelled: cancelled_now,
                    });
                    return YtdlpRunOutcome::Finished;
                }
            }

            if using_temp_dir {
                cleanup_task_temp_dir(&options.save_dir, job.task_id);
            }

            let file_size = detected_output_path
                .as_ref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len());
            if was_already_downloaded && !saw_media_download.load(Ordering::Relaxed) {
                let _ = tx.send(WorkerEvent::Progress {
                    task_id: job.task_id,
                    progress: TaskProgress {
                        percent: 100.0,
                        downloaded_bytes: file_size.unwrap_or(0),
                        total_bytes: file_size,
                        stage_label: "目标文件已存在（已跳过，未重复下载）".to_string(),
                        ..Default::default()
                    },
                });
            }
            let _ = tx.send(WorkerEvent::Finished {
                task_id: job.task_id,
                final_path: detected_output_path,
                file_size,
                error: None,
                was_paused: false,
                was_cancelled: false,
            });
        }
        Ok(status) => {
            if job.is_live && using_temp_dir && !job.cancel_token.is_cancelled() {
                let mut rescue_segs = archived_live_segs;
                let extra = archive_live_segments(&temp_dir).await;
                rescue_segs.extend(extra);
                if !rescue_segs.is_empty() {
                    let _ = tx.send(WorkerEvent::LogLine {
                        task_id: job.task_id,
                        line: format!(
                            "[WinYtdlp] 直播已结束或中断，正在自动抢救并合并 {} 个已录分段...",
                            rescue_segs.len()
                        ),
                    });
                    let _ = tx.send(WorkerEvent::StatusChanged {
                        task_id: job.task_id,
                        status: TaskStatus::PostProcessing("正在合并保存已录直播分段...".to_string()),
                    });
                    if let Some(rescued) = finalize_live_output(LiveFinalizeParams {
                        temp_dir: &temp_dir,
                        save_dir: &options.save_dir,
                        ffmpeg_path: job.ffmpeg_path.as_deref(),
                        archived_segs: &rescue_segs,
                        final_seg: None,
                        desired_ext: desired_live_ext,
                        task_id: job.task_id,
                        tx,
                        cancel_token: &job.cancel_token,
                    })
                    .await
                    {
                        cleanup_task_temp_dir(&options.save_dir, job.task_id);
                        let file_size = std::fs::metadata(&rescued).ok().map(|m| m.len());
                        let _ = tx.send(WorkerEvent::Finished {
                            task_id: job.task_id,
                            final_path: Some(rescued),
                            file_size,
                            error: None,
                            was_paused: false,
                            was_cancelled: false,
                        });
                        return YtdlpRunOutcome::Finished;
                    }
                    if job.cancel_token.is_cancelled() {
                        let paused_now = job.pause_flag.load(Ordering::SeqCst);
                        let cancelled_now = !paused_now;
                        if cancelled_now {
                            cleanup_task_temp_dir(&options.save_dir, job.task_id);
                        }
                        let _ = tx.send(WorkerEvent::Finished {
                            task_id: job.task_id,
                            final_path: None,
                            file_size: None,
                            error: None,
                            was_paused: paused_now,
                            was_cancelled: cancelled_now,
                        });
                        return YtdlpRunOutcome::Finished;
                    }
                }
            }
            if saw_video_remuxer
                && last_error_line.as_deref().is_some_and(is_remux_conversion_error)
                && let Some(src_path) = last_media_dest_path.as_deref()
                && let Some(rescued) = rescue_remux_failed_source(
                    src_path,
                    remux_dest_path.as_deref(),
                    using_temp_dir.then_some(temp_dir.as_path()),
                    options,
                )
                .await
            {
                if using_temp_dir {
                    cleanup_task_temp_dir(&options.save_dir, job.task_id);
                }
                let file_size = std::fs::metadata(&rescued).ok().map(|m| m.len());
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line: format!(
                        "[WinYtdlp] 转封装 MP4 失败（原片编码/轨道与 MP4 容器不兼容），已直接保留原始母版文件: {}",
                        rescued.display()
                    ),
                });
                let _ = tx.send(WorkerEvent::OutputFile {
                    task_id: job.task_id,
                    path: rescued.clone(),
                });
                let _ = tx.send(WorkerEvent::Progress {
                    task_id: job.task_id,
                    progress: TaskProgress {
                        percent: 100.0,
                        downloaded_bytes: file_size.unwrap_or(0),
                        total_bytes: file_size,
                        stage_label: "转封装 MP4 失败，已保留原始母版文件".to_string(),
                        ..Default::default()
                    },
                });
                let _ = tx.send(WorkerEvent::Finished {
                    task_id: job.task_id,
                    final_path: Some(rescued),
                    file_size,
                    error: None,
                    was_paused: false,
                    was_cancelled: false,
                });
                return YtdlpRunOutcome::Finished;
            }
            if saw_thumbnail_convertor
                && options.embed_thumbnail
                && last_error_line.as_deref().is_some_and(is_thumbnail_convert_error)
            {
                if let Some(src_path) = last_media_dest_path.as_deref()
                    && let Some(rescued) = rescue_remux_failed_source(
                        src_path,
                        None,
                        using_temp_dir.then_some(temp_dir.as_path()),
                        options,
                    )
                    .await
                {
                    if using_temp_dir {
                        cleanup_task_temp_dir(&options.save_dir, job.task_id);
                    }
                    let file_size = std::fs::metadata(&rescued).ok().map(|m| m.len());
                    let _ = tx.send(WorkerEvent::LogLine {
                        task_id: job.task_id,
                        line: format!(
                            "[WinYtdlp] 封面图格式不兼容，已跳过封面嵌入并直接保存已下载成品: {}",
                            rescued.display()
                        ),
                    });
                    let _ = tx.send(WorkerEvent::OutputFile {
                        task_id: job.task_id,
                        path: rescued.clone(),
                    });
                    let _ = tx.send(WorkerEvent::Finished {
                        task_id: job.task_id,
                        final_path: Some(rescued),
                        file_size,
                        error: None,
                        was_paused: false,
                        was_cancelled: false,
                    });
                    return YtdlpRunOutcome::Finished;
                }
                if allow_thumbnail_fallback {
                    return YtdlpRunOutcome::RetryWithoutEmbedThumbnail;
                }
            }
            let err_msg = last_error_line
                .map(|line| format_ytdlp_primary_error(&line, &line))
                .unwrap_or_else(|| format!("yt-dlp 异常退出 (code: {:?})", status.code()));
            let _ = tx.send(WorkerEvent::Finished {
                task_id: job.task_id,
                final_path: detected_output_path.filter(|p| p.exists()),
                file_size: None,
                error: Some(err_msg),
                was_paused: false,
                was_cancelled: false,
            });
        }
        Err(e) => {
            let _ = tx.send(WorkerEvent::Finished {
                task_id: job.task_id,
                final_path: detected_output_path.filter(|p| p.exists()),
                file_size: None,
                error: Some(format!("等待进程结束失败: {e}")),
                was_paused: false,
                was_cancelled: false,
            });
        }
    }
    YtdlpRunOutcome::Finished
}

/// Terminate a child process and its entire descendant process tree (e.g. PyInstaller worker + ffmpeg).
async fn terminate_child_tree(child: &mut tokio::process::Child, job_guard: &mut Option<ProcessJobGuard>) {
    let used_job = if let Some(guard) = job_guard.as_mut()
        && guard.is_assigned()
    {
        guard.terminate()
    } else {
        false
    };

    #[cfg(windows)]
    if !used_job && let Some(pid) = child.id() {
        let mut kill_cmd = Command::new("taskkill");
        configure_subprocess(&mut kill_cmd);
        kill_cmd
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = kill_cmd.status().await;
    }

    let _ = child.kill().await;
    let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
    // Drop job handle after waiting to guarantee kernel cleanup.
    let _ = job_guard.take();
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct NativePartMeta {
    url: String,
    etag: Option<String>,
    last_modified: Option<String>,
    total_bytes: Option<u64>,
}

fn parse_native_http_max_retries(raw: &str) -> u32 {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("infinite") {
        10
    } else {
        trimmed.parse::<u32>().unwrap_or(3).min(20)
    }
}

async fn run_native_http(job: &DownloadJob, tx: &mpsc::UnboundedSender<WorkerEvent>) {
    let filename = infer_filename_from_url(&job.url);
    let raw_target = job.options.save_dir.join(&filename);

    let _reserved_guard = match acquire_output_path(&raw_target, job.options.overwrite_mode) {
        PathReservation::SkipExisting(existing) => {
            let size = std::fs::metadata(&existing).ok().map(|m| m.len());
            let _ = tx.send(WorkerEvent::OutputFile {
                task_id: job.task_id,
                path: existing.clone(),
            });
            let _ = tx.send(WorkerEvent::LogLine {
                task_id: job.task_id,
                line: format!("[NativeHTTP] 文件已存在，跳过下载: {}", existing.display()),
            });
            let _ = tx.send(WorkerEvent::Progress {
                task_id: job.task_id,
                progress: TaskProgress {
                    percent: 100.0,
                    downloaded_bytes: size.unwrap_or(0),
                    total_bytes: size,
                    stage_label: "目标文件已存在（已跳过，未重复下载）".to_string(),
                    ..Default::default()
                },
            });
            let _ = tx.send(WorkerEvent::Finished {
                task_id: job.task_id,
                final_path: Some(existing),
                file_size: size,
                error: None,
                was_paused: false,
                was_cancelled: false,
            });
            return;
        }
        PathReservation::Reserved(guard) => guard,
    };
    let final_path = _reserved_guard.0.clone();
    if final_path != raw_target {
        let _ = tx.send(WorkerEvent::LogLine {
            task_id: job.task_id,
            line: format!("[NativeHTTP] 检测到同名冲突，自动重命名为: {}", final_path.display()),
        });
    }

    let temp_root = job.options.save_dir.join(TEMP_ROOT_NAME);
    let temp_dir = task_temp_dir(&job.options.save_dir, job.task_id);
    if let Err(e) = tokio::fs::create_dir_all(&temp_dir).await {
        let _ = tx.send(WorkerEvent::Finished {
            task_id: job.task_id,
            final_path: None,
            file_size: None,
            error: Some(format!("创建临时目录失败: {e}")),
            was_paused: false,
            was_cancelled: false,
        });
        return;
    }
    mark_dir_hidden(&temp_root);
    let part_path = temp_dir.join(format!("{filename}.part"));
    let meta_path = temp_dir.join("part.meta.json");

    let _ = tx.send(WorkerEvent::OutputFile {
        task_id: job.task_id,
        path: final_path.clone(),
    });

    let mut builder = reqwest::Client::builder()
        .user_agent("WinYtdlp/0.1 (Windows; Rust)")
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30));
    let proxy_raw = job.options.proxy.trim();
    if !proxy_raw.is_empty() {
        match reqwest::Proxy::all(proxy_raw) {
            Ok(proxy) => builder = builder.proxy(proxy),
            Err(e) => {
                let _ = tx.send(WorkerEvent::Finished {
                    task_id: job.task_id,
                    final_path: None,
                    file_size: None,
                    error: Some(format!("代理配置无效 ({proxy_raw}): {e}")),
                    was_paused: false,
                    was_cancelled: false,
                });
                return;
            }
        }
    }

    let client = match builder.build() {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(WorkerEvent::Finished {
                task_id: job.task_id,
                final_path: None,
                file_size: None,
                error: Some(format!("创建 HTTP 客户端失败: {e}")),
                was_paused: false,
                was_cancelled: false,
            });
            return;
        }
    };

    let max_retries = parse_native_http_max_retries(&job.options.retries);
    let mut attempt: u32 = 0;

    let emit_cancelled = |pause_flag: &AtomicBool| {
        let was_paused = pause_flag.load(Ordering::SeqCst);
        if !was_paused {
            cleanup_task_temp_dir(&job.options.save_dir, job.task_id);
        }
        let _ = tx.send(WorkerEvent::Finished {
            task_id: job.task_id,
            final_path: None,
            file_size: None,
            error: None,
            was_paused,
            was_cancelled: !was_paused,
        });
    };

    let (final_downloaded, final_total_bytes) = 'attempt: loop {
        let saved_meta: Option<NativePartMeta> = tokio::fs::read_to_string(&meta_path)
            .await
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
        let meta_valid = saved_meta.as_ref().is_some_and(|m| m.url == job.url);
        let mut existing_len = if meta_valid && part_path.exists() {
            tokio::fs::metadata(&part_path).await.map(|m| m.len()).unwrap_or(0)
        } else {
            0
        };

        let mut req = client.get(&job.url);
        if existing_len > 0 {
            req = req.header(RANGE, format!("bytes={existing_len}-"));
            if let Some(ref meta) = saved_meta {
                if let Some(ref etag) = meta.etag
                    && !etag.starts_with("W/")
                {
                    req = req.header(IF_RANGE, etag);
                } else if let Some(ref lm) = meta.last_modified {
                    req = req.header(IF_RANGE, lm);
                }
            }
        }

        let send_res = tokio::select! {
            _ = job.cancel_token.cancelled() => {
                emit_cancelled(&job.pause_flag);
                return;
            }
            res = req.send() => res,
        };

        let mut resp = match send_res {
            Ok(r) => r,
            Err(e) => {
                if (e.is_timeout() || e.is_connect()) && attempt < max_retries {
                    attempt += 1;
                    let _ = tx.send(WorkerEvent::LogLine {
                        task_id: job.task_id,
                        line: format!(
                            "[NativeHTTP] HTTP 请求超时或连接失败 ({e})，正在第 {attempt}/{max_retries} 次自动重试..."
                        ),
                    });
                    tokio::select! {
                        _ = job.cancel_token.cancelled() => {
                            emit_cancelled(&job.pause_flag);
                            return;
                        }
                        _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                    }
                    continue 'attempt;
                }
                let _ = tx.send(WorkerEvent::Finished {
                    task_id: job.task_id,
                    final_path: None,
                    file_size: None,
                    error: Some(format!("HTTP 请求失败: {e}")),
                    was_paused: false,
                    was_cancelled: false,
                });
                return;
            }
        };

        if resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing_len > 0 {
            if let Some(ref meta) = saved_meta
                && meta.total_bytes == Some(existing_len)
            {
                break 'attempt (existing_len, Some(existing_len));
            }
            let _ = tokio::fs::remove_file(&part_path).await;
            let _ = tokio::fs::remove_file(&meta_path).await;
            existing_len = 0;
            let _ = tx.send(WorkerEvent::LogLine {
                task_id: job.task_id,
                line: "[NativeHTTP] 远端返回 416 Range Not Satisfiable，已自动清理旧分片并重新全量下载".to_string(),
            });
            let retry_res = tokio::select! {
                _ = job.cancel_token.cancelled() => {
                    emit_cancelled(&job.pause_flag);
                    return;
                }
                res = client.get(&job.url).send() => res,
            };
            resp = match retry_res {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(WorkerEvent::Finished {
                        task_id: job.task_id,
                        final_path: None,
                        file_size: None,
                        error: Some(format!("HTTP 重试请求失败: {e}")),
                        was_paused: false,
                        was_cancelled: false,
                    });
                    return;
                }
            };
        }

        if !resp.status().is_success() {
            let _ = tx.send(WorkerEvent::Finished {
                task_id: job.task_id,
                final_path: None,
                file_size: None,
                error: Some(format!("服务器返回 HTTP {}", resp.status())),
                was_paused: false,
                was_cancelled: false,
            });
            return;
        }

        let resumed = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        let total_bytes = if resumed {
            resp.headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.rsplit('/').next())
                .and_then(|n| n.parse::<u64>().ok())
                .or_else(|| {
                    resp.headers()
                        .get(CONTENT_LENGTH)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.parse::<u64>().ok())
                        .map(|len| len + existing_len)
                })
        } else {
            resp.content_length()
        };

        let new_meta = NativePartMeta {
            url: job.url.clone(),
            etag: resp
                .headers()
                .get(ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string),
            last_modified: resp
                .headers()
                .get(LAST_MODIFIED)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string),
            total_bytes,
        };
        if let Ok(json) = serde_json::to_string(&new_meta) {
            let _ = tokio::fs::write(&meta_path, json).await;
        }

        let mut downloaded = if resumed { existing_len } else { 0 };
        let mut file = match if resumed {
            tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part_path)
                .await
        } else {
            tokio::fs::File::create(&part_path).await
        } {
            Ok(f) => f,
            Err(e) => {
                let _ = tx.send(WorkerEvent::Finished {
                    task_id: job.task_id,
                    final_path: None,
                    file_size: None,
                    error: Some(format!("打开临时文件失败: {e}")),
                    was_paused: false,
                    was_cancelled: false,
                });
                return;
            }
        };

        if attempt == 0 {
            let _ = tx.send(WorkerEvent::LogLine {
                task_id: job.task_id,
                line: format!(
                    "[NativeHTTP] 开始{}下载 -> {}",
                    if resumed { "断点续传" } else { "直链" },
                    final_path.display()
                ),
            });
        }

        let mut stream = resp.bytes_stream();
        let start_time = Instant::now();
        let start_bytes = downloaded;
        let mut last_emit = Instant::now();
        let mut stream_err: Option<String> = None;

        loop {
            tokio::select! {
                _ = job.cancel_token.cancelled() => {
                    let was_paused = job.pause_flag.load(Ordering::SeqCst);
                    if was_paused {
                        let _ = file.flush().await;
                    }
                    drop(file);
                    emit_cancelled(&job.pause_flag);
                    return;
                }
                next_chunk = stream.next() => {
                    match next_chunk {
                        Some(Ok(bytes)) => {
                            if let Err(e) = file.write_all(&bytes).await {
                                let _ = tx.send(WorkerEvent::Finished {
                                    task_id: job.task_id,
                                    final_path: None,
                                    file_size: None,
                                    error: Some(format!("写入磁盘失败: {e}")),
                                    was_paused: false,
                                    was_cancelled: false,
                                });
                                return;
                            }
                            downloaded += bytes.len() as u64;
                            if last_emit.elapsed().as_millis() >= 150 {
                                last_emit = Instant::now();
                                let elapsed = start_time.elapsed().as_secs_f64().max(0.05);
                                let speed = (downloaded.saturating_sub(start_bytes)) as f64 / elapsed;
                                let percent = total_bytes
                                    .map(|t| ((downloaded as f64 / t.max(1) as f64) * 100.0) as f32)
                                    .unwrap_or(0.0)
                                    .clamp(0.0, 100.0);
                                let eta_seconds = total_bytes.and_then(|t| {
                                    if speed > 1.0 && t > downloaded {
                                        Some(((t - downloaded) as f64 / speed) as u64)
                                    } else {
                                        None
                                    }
                                });
                                let _ = tx.send(WorkerEvent::Progress {
                                    task_id: job.task_id,
                                    progress: TaskProgress {
                                        percent,
                                        downloaded_bytes: downloaded,
                                        total_bytes,
                                        speed_bytes_per_sec: Some(speed),
                                        eta_seconds,
                                        fragment_index: None,
                                        fragment_count: None,
                                        stage_label: "Rust 原生 HTTP 流式传输".to_string(),
                                    },
                                });
                            }
                        }
                        Some(Err(e)) => {
                            stream_err = Some(e.to_string());
                            break;
                        }
                        None => break,
                    }
                }
            }
        }

        let _ = file.flush().await;
        drop(file);

        if let Some(err_str) = stream_err {
            if attempt < max_retries {
                attempt += 1;
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line: format!(
                        "[NativeHTTP] 流式读取中断 ({err_str})，正在第 {attempt}/{max_retries} 次自动续传重试..."
                    ),
                });
                tokio::select! {
                    _ = job.cancel_token.cancelled() => {
                        emit_cancelled(&job.pause_flag);
                        return;
                    }
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
                continue 'attempt;
            }
            let _ = tx.send(WorkerEvent::Finished {
                task_id: job.task_id,
                final_path: None,
                file_size: None,
                error: Some(format!("流式读取中断: {err_str}")),
                was_paused: false,
                was_cancelled: false,
            });
            return;
        }

        if let Some(total) = total_bytes
            && downloaded < total
        {
            if attempt < max_retries {
                attempt += 1;
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line: format!(
                        "[NativeHTTP] 连接提前断开（已下载 {downloaded} / {total} 字节），正在第 {attempt}/{max_retries} 次自动续传重试..."
                    ),
                });
                tokio::select! {
                    _ = job.cancel_token.cancelled() => {
                        emit_cancelled(&job.pause_flag);
                        return;
                    }
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
                continue 'attempt;
            }
            let _ = tx.send(WorkerEvent::Finished {
                task_id: job.task_id,
                final_path: None,
                file_size: None,
                error: Some(format!(
                    "下载未完成：服务器提前断开连接（已接收 {downloaded} / {total} 字节）"
                )),
                was_paused: false,
                was_cancelled: false,
            });
            return;
        }

        break 'attempt (downloaded, total_bytes);
    };

    if final_path.exists() {
        let _ = tokio::fs::remove_file(&final_path).await;
    }
    if let Err(e) = tokio::fs::rename(&part_path, &final_path).await {
        let _ = tx.send(WorkerEvent::Finished {
            task_id: job.task_id,
            final_path: None,
            file_size: None,
            error: Some(format!("重命名输出文件失败: {e}")),
            was_paused: false,
            was_cancelled: false,
        });
        return;
    }
    cleanup_task_temp_dir(&job.options.save_dir, job.task_id);

    let _ = tx.send(WorkerEvent::Progress {
        task_id: job.task_id,
        progress: TaskProgress {
            percent: 100.0,
            downloaded_bytes: final_downloaded,
            total_bytes: final_total_bytes.or(Some(final_downloaded)),
            speed_bytes_per_sec: None,
            eta_seconds: Some(0),
            fragment_index: None,
            fragment_count: None,
            stage_label: "下载完成".to_string(),
        },
    });
    let _ = tx.send(WorkerEvent::Finished {
        task_id: job.task_id,
        final_path: Some(final_path),
        file_size: Some(final_downloaded),
        error: None,
        was_paused: false,
        was_cancelled: false,
    });
}

/// Rewrite live-stream `yt-dlp` arguments so recording uses a crash-safe streaming container
/// (`mkv` instead of `mp4` when merging, no mid-stream remux), and return the user's desired
/// final container extension (`"mp4"` / `"mkv"`) for post-recording remuxing.
fn prepare_live_args_and_desired_ext(args: &mut Vec<String>) -> Option<&'static str> {
    let mut desired: Option<&'static str> = None;
    let mut i = 0;
    while i + 1 < args.len() {
        if args[i] == "--remux-video" {
            let val = args[i + 1].to_ascii_lowercase();
            if val == "mp4" {
                desired = Some("mp4");
            } else if val == "mkv" {
                desired = Some("mkv");
            }
            args.drain(i..=i + 1);
            continue;
        }
        if args[i] == "--merge-output-format" {
            let val = args[i + 1].to_ascii_lowercase();
            if val == "mp4" {
                desired.get_or_insert("mp4");
                args[i + 1] = "mkv".to_string();
            } else if val == "mkv" {
                desired.get_or_insert("mkv");
            }
        }
        i += 1;
    }
    desired
}

async fn archive_live_segments(temp_dir: &Path) -> Vec<PathBuf> {
    let Ok(mut rd) = tokio::fs::read_dir(temp_dir).await else {
        return Vec::new();
    };
    let mut existing_archived: Vec<(usize, PathBuf)> = Vec::new();
    let mut pending: Vec<(std::time::SystemTime, PathBuf, String)> = Vec::new();

    while let Ok(Some(entry)) = rd.next_entry().await {
        let path = entry.path();
        let Ok(meta) = entry.metadata().await else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if fname.eq_ignore_ascii_case("concat.txt") || is_auxiliary_sidecar_path(&path) {
            continue;
        }
        if let Some(rest) = fname.strip_prefix("__live_seg_")
            && let Some((num_str, _)) = rest.split_once('.')
            && let Ok(idx) = num_str.parse::<usize>()
        {
            existing_archived.push((idx, path));
            continue;
        }
        if meta.len() == 0 {
            let _ = tokio::fs::remove_file(&path).await;
            continue;
        }
        let stripped = fname.strip_suffix(".part").unwrap_or(fname);
        let raw_ext = Path::new(stripped)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mkv")
            .to_ascii_lowercase();
        if !matches!(raw_ext.as_str(), "flv" | "mkv" | "ts" | "mp4" | "fmp4" | "webm") {
            continue;
        }
        let real_ext = if raw_ext == "fmp4" { "ts".to_string() } else { raw_ext };
        let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        pending.push((modified, path, real_ext));
    }

    existing_archived.sort_by_key(|(idx, _)| *idx);
    let mut next_idx = existing_archived.last().map(|(i, _)| i + 1).unwrap_or(1);
    pending.sort_by_key(|(ts, _, _)| *ts);

    let mut result: Vec<PathBuf> = existing_archived.into_iter().map(|(_, p)| p).collect();
    for (_, src, ext) in pending {
        let dst = temp_dir.join(format!("__live_seg_{next_idx:03}.{ext}"));
        if tokio::fs::rename(&src, &dst).await.is_ok() {
            result.push(dst);
            next_idx += 1;
        }
    }
    result
}

struct LiveFinalizeParams<'a> {
    temp_dir: &'a Path,
    save_dir: &'a Path,
    ffmpeg_path: Option<&'a Path>,
    archived_segs: &'a [PathBuf],
    final_seg: Option<PathBuf>,
    desired_ext: Option<&'a str>,
    task_id: Uuid,
    tx: &'a mpsc::UnboundedSender<WorkerEvent>,
    cancel_token: &'a CancellationToken,
}

async fn run_ffmpeg_cancellable(
    mut cmd: Command,
    cancel_token: &CancellationToken,
) -> Option<std::process::ExitStatus> {
    if cancel_token.is_cancelled() {
        return None;
    }
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let mut job_guard = attach_job_guard(&child);
    tokio::select! {
        _ = cancel_token.cancelled() => {
            terminate_child_tree(&mut child, &mut job_guard).await;
            None
        }
        res = child.wait() => {
            if let Some(mut g) = job_guard.take() {
                g.terminate();
            }
            res.ok()
        }
    }
}

async fn finalize_live_output(params: LiveFinalizeParams<'_>) -> Option<PathBuf> {
    let LiveFinalizeParams {
        temp_dir,
        save_dir,
        ffmpeg_path,
        archived_segs,
        final_seg,
        desired_ext,
        task_id,
        tx,
        cancel_token,
    } = params;
    let ffmpeg = ffmpeg_path
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("ffmpeg"));

    // Fast path: single uninterrupted recording that just needs container remuxing (e.g. flv/mkv -> mp4).
    if archived_segs.is_empty()
        && let Some(ref out) = final_seg
        && out.exists()
    {
        if let Some(target_ext) = desired_ext
            && !out
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(target_ext))
        {
            let target_out = out.with_extension(target_ext);
            let target_out = if target_out.exists() {
                find_next_available_path(&target_out)
            } else {
                target_out
            };
            let mut cmd = Command::new(&ffmpeg);
            configure_subprocess(&mut cmd);
            cmd.args([
                "-y",
                "-i",
                &out.to_string_lossy(),
                "-c",
                "copy",
                &target_out.to_string_lossy(),
            ]);
            if let Some(status) = run_ffmpeg_cancellable(cmd, cancel_token).await
                && status.success()
                && target_out.exists()
            {
                let _ = tokio::fs::remove_file(out).await;
                return Some(target_out);
            }
            if cancel_token.is_cancelled() {
                let _ = tokio::fs::remove_file(&target_out).await;
                return None;
            }
        }
        return Some(out.clone());
    }

    let mut all_segs: Vec<PathBuf> = archived_segs.to_vec();
    let final_seg_existing = final_seg.filter(|p| p.exists());
    if let Some(ref p) = final_seg_existing {
        all_segs.push(p.clone());
    }
    if all_segs.is_empty() {
        return None;
    }

    let fallback_ext = all_segs
        .last()
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .unwrap_or("mp4");
    let out_ext = desired_ext.unwrap_or(fallback_ext);

    let mut target_out = if let Some(ref p) = final_seg_existing {
        p.with_extension(out_ext)
    } else {
        // Offline rescue: infer video title from thumbnail sidecar in temp_dir if available.
        let mut stem: Option<String> = None;
        if let Ok(mut rd) = tokio::fs::read_dir(temp_dir).await {
            while let Ok(Some(entry)) = rd.next_entry().await {
                let p = entry.path();
                if is_auxiliary_sidecar_path(&p)
                    && let Some(s) = p.file_stem().and_then(|s| s.to_str())
                {
                    stem = Some(s.to_string());
                    break;
                }
            }
        }
        let base_stem = stem.unwrap_or_else(|| format!("live_{}", &task_id.to_string()[..8]));
        save_dir.join(format!("{base_stem}.{out_ext}"))
    };

    if target_out.exists() && final_seg_existing.as_ref() != Some(&target_out) {
        target_out = find_next_available_path(&target_out);
    }

    let temp_merged = temp_dir.join(format!("__live_merged.{out_ext}"));
    let ok = if all_segs.len() == 1 {
        let mut cmd = Command::new(&ffmpeg);
        configure_subprocess(&mut cmd);
        cmd.args([
            "-y",
            "-i",
            &all_segs[0].to_string_lossy(),
            "-c",
            "copy",
            &temp_merged.to_string_lossy(),
        ]);
        run_ffmpeg_cancellable(cmd, cancel_token)
            .await
            .is_some_and(|s| s.success())
    } else {
        let concat_file = temp_dir.join("concat.txt");
        let mut content = String::new();
        for seg in &all_segs {
            let norm = seg.to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
            content.push_str(&format!("file '{norm}'\n"));
        }
        if tokio::fs::write(&concat_file, content).await.is_err() {
            return final_seg_existing;
        }
        let mut cmd = Command::new(&ffmpeg);
        configure_subprocess(&mut cmd);
        cmd.args([
            "-y",
            "-fflags",
            "+genpts",
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
            &concat_file.to_string_lossy(),
            "-c",
            "copy",
            &temp_merged.to_string_lossy(),
        ]);
        run_ffmpeg_cancellable(cmd, cancel_token)
            .await
            .is_some_and(|s| s.success())
    };

    if cancel_token.is_cancelled() {
        let _ = tokio::fs::remove_file(&temp_merged).await;
        return None;
    }

    if ok && temp_merged.exists() {
        if let Some(ref old_final) = final_seg_existing {
            let _ = tokio::fs::remove_file(old_final).await;
        }
        if tokio::fs::rename(&temp_merged, &target_out).await.is_ok() {
            let _ = tx.send(WorkerEvent::LogLine {
                task_id,
                line: format!(
                    "[WinYtdlp] 已无损合并 {} 个直播分段至: {}",
                    all_segs.len(),
                    target_out.display()
                ),
            });
            return Some(target_out);
        }
    }
    final_seg_existing
}

fn is_remux_conversion_error(err_line: &str) -> bool {
    let lower = err_line.to_ascii_lowercase();
    lower.contains("postprocessing:") && lower.contains("conversion failed")
}

fn is_thumbnail_convert_error(err_line: &str) -> bool {
    let lower = err_line.to_ascii_lowercase();
    lower.contains("postprocessing:") && lower.contains("invalid argument")
}

/// When `yt-dlp` downloads a valid source container (such as Vimeo `.mov` ProRes/PCM)
/// and `--remux-video mp4` fails at `[VideoRemuxer]`, preserve the original master
/// file in `save_dir` instead of leaving it stranded in `.winytdlp_tmp`.
async fn rescue_remux_failed_source(
    src_path: &Path,
    remux_dest_path: Option<&Path>,
    temp_dir: Option<&Path>,
    options: &DownloadOptions,
) -> Option<PathBuf> {
    let meta = tokio::fs::metadata(src_path).await.ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }

    // Remove the empty 0-byte target created by ffmpeg before it exited.
    if let Some(dest) = remux_dest_path
        && dest != src_path
        && let Ok(dest_meta) = tokio::fs::metadata(dest).await
        && dest_meta.is_file()
        && dest_meta.len() == 0
    {
        let _ = tokio::fs::remove_file(dest).await;
    }

    let in_temp = temp_dir.is_some_and(|dir| src_path.starts_with(dir));
    if !in_temp {
        return Some(src_path.to_path_buf());
    }

    let fname = src_path.file_name()?;
    let mut target_out = options.save_dir.join(fname);
    let _guard = if target_out.exists() {
        if options.overwrite_mode == OverwriteMode::ForceOverwrite {
            let _ = tokio::fs::remove_file(&target_out).await;
            None
        } else {
            let guard = reserve_available_path(&target_out);
            target_out = guard.0.clone();
            Some(guard)
        }
    } else {
        None
    };

    if tokio::fs::rename(src_path, &target_out).await.is_ok() {
        return Some(target_out);
    }
    if tokio::fs::copy(src_path, &target_out).await.is_ok() {
        let _ = tokio::fs::remove_file(src_path).await;
        return Some(target_out);
    }
    None
}

async fn sum_temp_media_bytes(dir: &Path) -> Option<u64> {
    let mut rd = tokio::fs::read_dir(dir).await.ok()?;
    let mut total: u64 = 0;
    while let Ok(Some(entry)) = rd.next_entry().await {
        let path = entry.path();
        if is_auxiliary_sidecar_path(&path) {
            continue;
        }
        if let Ok(meta) = entry.metadata().await
            && meta.is_file()
        {
            total = total.saturating_add(meta.len());
        }
    }
    Some(total)
}

fn is_auxiliary_sidecar_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "srt"
            | "vtt"
            | "ass"
            | "ssa"
            | "lrc"
            | "ttml"
            | "srv1"
            | "srv2"
            | "srv3"
            | "json3"
            | "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "description"
            | "json"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_auxiliary_sidecar_extensions() {
        assert!(is_auxiliary_sidecar_path(Path::new("video.ja.srt")));
        assert!(is_auxiliary_sidecar_path(Path::new("video.zh-TW.VTT")));
        assert!(is_auxiliary_sidecar_path(Path::new("thumb.webp")));
        assert!(!is_auxiliary_sidecar_path(Path::new("video.mp4")));
        assert!(!is_auxiliary_sidecar_path(Path::new("video.mkv")));
        assert!(!is_auxiliary_sidecar_path(Path::new("audio.m4a")));
    }

    #[test]
    fn preflight_auto_rename_respects_custom_template_and_skips_complex_ones() {
        let dir = std::env::temp_dir().join(format!("winytdlp_preflight_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let existing = dir.join("Alice - Demo Video.mp4");
        std::fs::write(&existing, b"existing").unwrap();

        let info = crate::models::VideoInfo {
            id: "abc123".to_string(),
            title: "Demo Video".to_string(),
            uploader: Some("Alice".to_string()),
            channel: None,
            duration: Some(10.0),
            duration_string: None,
            view_count: None,
            like_count: None,
            upload_date: None,
            webpage_url: "https://example.com/v/abc123".to_string(),
            extractor: None,
            extractor_key: None,
            thumbnail: None,
            description: None,
            is_live: false,
            formats: vec![],
            subtitles: Default::default(),
            automatic_captions: Default::default(),
            entries: vec![],
            is_playlist: false,
            playlist_title: None,
            playlist_count: None,
            engine_hint: EngineKind::YtDlp,
        };

        let mut opts = DownloadOptions {
            save_dir: dir.clone(),
            output_template: "%(uploader)s - %(title)s.%(ext)s".to_string(),
            merge_output_format: "mp4".to_string(),
            overwrite_mode: OverwriteMode::AutoRename,
            ..Default::default()
        };

        let renamed = resolve_probe_output_path(&info, &mut opts, &[]).expect("should rename");
        assert_eq!(renamed, dir.join("Alice - Demo Video (1).mp4"));
        assert_eq!(opts.output_template, "Alice - Demo Video (1).%(ext)s");
        assert_eq!(opts.overwrite_mode, OverwriteMode::SkipExisting);

        // Complex unexpanded template should return None without mutating options.
        let mut complex_opts = DownloadOptions {
            save_dir: dir.clone(),
            output_template: "%(upload_date>%Y-%m)s/%(title)s.%(ext)s".to_string(),
            overwrite_mode: OverwriteMode::AutoRename,
            ..Default::default()
        };
        assert!(resolve_probe_output_path(&info, &mut complex_opts, &[]).is_none());
        assert_eq!(complex_opts.overwrite_mode, OverwriteMode::AutoRename);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_probe_output_path_avoids_active_concurrent_collision() {
        let dir = std::env::temp_dir().join(format!("winytdlp_concurrent_rename_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let info = crate::models::VideoInfo {
            id: "KbI-PCrmHoM".to_string(),
            title: "Pet Shop Boys - Go West (Lyrics)".to_string(),
            uploader: None,
            channel: None,
            duration: None,
            duration_string: None,
            view_count: None,
            like_count: None,
            upload_date: None,
            webpage_url: "https://www.youtube.com/watch?v=KbI-PCrmHoM".to_string(),
            extractor: None,
            extractor_key: None,
            thumbnail: None,
            description: None,
            is_live: false,
            formats: Vec::new(),
            subtitles: Default::default(),
            automatic_captions: Default::default(),
            entries: Vec::new(),
            is_playlist: false,
            playlist_title: None,
            playlist_count: None,
            engine_hint: EngineKind::YtDlp,
        };

        let mut first_opts = DownloadOptions {
            save_dir: dir.clone(),
            quality_preset: crate::config::QualityPreset::BestMp4,
            overwrite_mode: OverwriteMode::AutoRename,
            ..Default::default()
        };
        let first_target = resolve_probe_output_path(&info, &mut first_opts, &[]).expect("first target");
        assert_eq!(
            first_target,
            dir.join("Pet Shop Boys - Go West (Lyrics) [KbI-PCrmHoM].mp4")
        );

        // Even before the first file exists on disk, a concurrent second task must auto-rename.
        let mut second_opts = DownloadOptions {
            save_dir: dir.clone(),
            quality_preset: crate::config::QualityPreset::Compat1080p,
            overwrite_mode: OverwriteMode::AutoRename,
            ..Default::default()
        };
        let second_target = resolve_probe_output_path(&info, &mut second_opts, std::slice::from_ref(&first_target))
            .expect("second target");
        assert_eq!(
            second_target,
            dir.join("Pet Shop Boys - Go West (Lyrics) [KbI-PCrmHoM] (1).mp4")
        );
        assert_eq!(
            second_opts.output_template,
            "Pet Shop Boys - Go West (Lyrics) [KbI-PCrmHoM] (1).%(ext)s"
        );
        assert_eq!(second_opts.overwrite_mode, OverwriteMode::SkipExisting);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prepares_live_args_with_crash_safe_container() {
        let mut args = vec![
            "-f".to_string(),
            "bv+ba".to_string(),
            "--merge-output-format".to_string(),
            "mp4".to_string(),
            "--remux-video".to_string(),
            "mp4".to_string(),
            "https://www.youtube.com/watch?v=live123".to_string(),
        ];
        let desired = prepare_live_args_and_desired_ext(&mut args);
        assert_eq!(desired, Some("mp4"));
        assert!(!args.contains(&"--remux-video".to_string()));
        let m_idx = args.iter().position(|a| a == "--merge-output-format").unwrap();
        assert_eq!(args[m_idx + 1], "mkv");
    }

    #[tokio::test]
    async fn archives_live_segments_in_order_and_drops_empty_parts() {
        let dir = std::env::temp_dir().join(format!("winytdlp_liveseg_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("part_a.flv.part"), b"data1").unwrap();
        std::fs::write(dir.join("empty.flv.part"), b"").unwrap();
        std::fs::write(dir.join("thumb.jpg"), b"img").unwrap();

        let segs1 = archive_live_segments(&dir).await;
        assert_eq!(segs1.len(), 1);
        assert!(segs1[0].ends_with("__live_seg_001.flv"));
        assert!(!dir.join("empty.flv.part").exists());

        std::fs::write(dir.join("part_b.fmp4.part"), b"data2").unwrap();
        let segs2 = archive_live_segments(&dir).await;
        assert_eq!(segs2.len(), 2);
        assert!(segs2[1].ends_with("__live_seg_002.ts"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn rescues_original_mov_when_remux_fails() {
        let root = std::env::temp_dir().join(format!("winytdlp_remux_rescue_{}", Uuid::new_v4()));
        let temp_dir = root.join(".winytdlp_tmp").join("task1");
        std::fs::create_dir_all(&temp_dir).unwrap();

        let src_mov = temp_dir.join("sample [1172290245].mov");
        let empty_mp4 = temp_dir.join("sample [1172290245].mp4");
        std::fs::write(&src_mov, b"prores-master-bytes").unwrap();
        std::fs::write(&empty_mp4, b"").unwrap();

        let opts = DownloadOptions {
            save_dir: root.clone(),
            ..Default::default()
        };

        assert!(is_remux_conversion_error("ERROR: Postprocessing: Conversion failed!"));
        assert!(!is_remux_conversion_error("ERROR: Unable to download webpage"));
        assert!(is_thumbnail_convert_error(
            "ERROR: Postprocessing: Error opening output files: Invalid argument"
        ));
        assert!(!is_thumbnail_convert_error("ERROR: Unable to download webpage"));

        let rescued = rescue_remux_failed_source(&src_mov, Some(&empty_mp4), Some(&temp_dir), &opts)
            .await
            .expect("should rescue original mov");

        assert_eq!(rescued, root.join("sample [1172290245].mov"));
        assert!(rescued.exists());
        assert!(!src_mov.exists());
        assert!(!empty_mp4.exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sidecar_cleanup_preserves_preexisting_user_files() {
        let root = std::env::temp_dir().join(format!("winytdlp_sidecar_guard_{}", Uuid::new_v4()));
        let temp_dir = root.join(".winytdlp_tmp").join("task1");
        std::fs::create_dir_all(&temp_dir).unwrap();

        let existing_sub = root.join("video.zh-Hans.srt");
        std::fs::write(&existing_sub, b"user-crafted-sub").unwrap();
        let temp_sub = temp_dir.join("video.zh-Hans.srt");
        std::fs::write(&temp_sub, b"new-temp-sub").unwrap();
        let newly_created_sub = root.join("video.en.srt");
        std::fs::write(&newly_created_sub, b"newly-created").unwrap();

        let sidecars = vec![
            SidecarCandidate {
                actual_path: temp_sub.clone(),
                final_target: Some((existing_sub.clone(), true)),
            },
            SidecarCandidate {
                actual_path: temp_dir.join("video.en.srt"),
                final_target: Some((newly_created_sub.clone(), false)),
            },
        ];

        cleanup_owned_sidecars(&sidecars, &temp_dir, SystemTime::now());
        assert!(existing_sub.exists(), "pre-existing user sidecar must never be deleted");
        assert!(!temp_sub.exists(), "temp sidecar should be removed");
        assert!(!newly_created_sub.exists(), "newly created sidecar should be removed");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn acquire_output_path_prevents_concurrent_same_name_collision() {
        let root = std::env::temp_dir().join(format!("winytdlp_reserve_{}", Uuid::new_v4()));
        let target = root.join("movie.mp4");

        let PathReservation::Reserved(g1) = acquire_output_path(&target, OverwriteMode::AutoRename) else {
            panic!("expected first reservation");
        };
        let PathReservation::Reserved(g2) = acquire_output_path(&target, OverwriteMode::AutoRename) else {
            panic!("expected second reservation");
        };
        assert_eq!(g1.0, target);
        assert_eq!(g2.0, root.join("movie (1).mp4"));
        drop(g1);
        drop(g2);

        let tpl = build_relative_renamed_template(&root, &root.join("uploader").join("clip (1).mp4"));
        assert_eq!(tpl, "uploader/clip (1).%(ext)s");
    }

    #[tokio::test]
    async fn native_http_rejects_invalid_proxy_without_connecting() {
        let root = std::env::temp_dir().join(format!("winytdlp_bad_proxy_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let opts = DownloadOptions {
            save_dir: root.clone(),
            proxy: "://not-a-valid-proxy".to_string(),
            retries: "0".to_string(),
            ..Default::default()
        };
        let job = DownloadJob {
            task_id: Uuid::new_v4(),
            url: "http://127.0.0.1:1/demo.mp4".to_string(),
            options: opts,
            engine_kind: EngineKind::NativeHttp,
            ytdlp_path: None,
            ffmpeg_path: None,
            is_live: false,
            cancel_token: CancellationToken::new(),
            pause_flag: Arc::new(AtomicBool::new(false)),
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        run_native_http(&job, &tx).await;
        drop(tx);

        let mut err_msg = None;
        while let Some(ev) = rx.recv().await {
            if let WorkerEvent::Finished { error, .. } = ev {
                err_msg = error;
            }
        }
        assert!(err_msg.as_deref().is_some_and(|m| m.contains("代理配置无效")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn native_http_detects_premature_eof_and_resumes_on_retry() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let payload: Vec<u8> = (0..100u8).collect();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let payload_clone = payload.clone();
        let server = tokio::spawn(async move {
            for conn_idx in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut req_buf = [0u8; 1024];
                let n = sock.read(&mut req_buf).await.unwrap();
                let req_str = String::from_utf8_lossy(&req_buf[..n]);
                if conn_idx == 0 {
                    let hdr = "HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n";
                    sock.write_all(hdr.as_bytes()).await.unwrap();
                    sock.write_all(&payload_clone[..30]).await.unwrap();
                    let _ = sock.shutdown().await;
                } else {
                    assert!(req_str.to_ascii_lowercase().contains("range: bytes=30-"));
                    let hdr = "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 30-99/100\r\nContent-Length: 70\r\nConnection: close\r\n\r\n";
                    sock.write_all(hdr.as_bytes()).await.unwrap();
                    sock.write_all(&payload_clone[30..]).await.unwrap();
                    let _ = sock.shutdown().await;
                }
            }
        });

        let root = std::env::temp_dir().join(format!("winytdlp_trunc_resume_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let task_id = Uuid::new_v4();
        let opts = DownloadOptions {
            save_dir: root.clone(),
            retries: "2".to_string(),
            ..Default::default()
        };
        let job = DownloadJob {
            task_id,
            url: format!("http://{addr}/video.mp4"),
            options: opts,
            engine_kind: EngineKind::NativeHttp,
            ytdlp_path: None,
            ffmpeg_path: None,
            is_live: false,
            cancel_token: CancellationToken::new(),
            pause_flag: Arc::new(AtomicBool::new(false)),
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        run_native_http(&job, &tx).await;
        drop(tx);
        server.await.unwrap();

        let mut finished = None;
        while let Some(ev) = rx.recv().await {
            if let WorkerEvent::Finished {
                final_path,
                file_size,
                error,
                ..
            } = ev
            {
                finished = Some((final_path, file_size, error));
            }
        }
        let (final_path, file_size, error) = finished.expect("finished event");
        assert!(error.is_none(), "unexpected error: {error:?}");
        assert_eq!(file_size, Some(100));
        let out_file = final_path.unwrap();
        assert_eq!(std::fs::read(&out_file).unwrap(), payload);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn native_http_fails_and_keeps_part_when_truncated_with_zero_retries() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req_buf = [0u8; 1024];
            let _ = sock.read(&mut req_buf).await.unwrap();
            let hdr = "HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n";
            sock.write_all(hdr.as_bytes()).await.unwrap();
            sock.write_all(b"0123456789").await.unwrap();
            let _ = sock.shutdown().await;
        });

        let root = std::env::temp_dir().join(format!("winytdlp_trunc_fail_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let task_id = Uuid::new_v4();
        let opts = DownloadOptions {
            save_dir: root.clone(),
            retries: "0".to_string(),
            ..Default::default()
        };
        let job = DownloadJob {
            task_id,
            url: format!("http://{addr}/clip.mp4"),
            options: opts,
            engine_kind: EngineKind::NativeHttp,
            ytdlp_path: None,
            ffmpeg_path: None,
            is_live: false,
            cancel_token: CancellationToken::new(),
            pause_flag: Arc::new(AtomicBool::new(false)),
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        run_native_http(&job, &tx).await;
        drop(tx);
        server.await.unwrap();

        let mut finished = None;
        while let Some(ev) = rx.recv().await {
            if let WorkerEvent::Finished { final_path, error, .. } = ev {
                finished = Some((final_path, error));
            }
        }
        let (final_path, error) = finished.expect("finished event");
        assert!(final_path.is_none());
        assert!(error.is_some());
        assert!(!root.join("clip.mp4").exists());
        assert!(task_temp_dir(&root, task_id).join("clip.mp4.part").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn native_http_force_overwrite_resumes_part_and_overwrites_final_file() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let payload: Vec<u8> = (0..100u8).collect();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let payload_clone = payload.clone();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req_buf = [0u8; 1024];
            let n = sock.read(&mut req_buf).await.unwrap();
            let req_str = String::from_utf8_lossy(&req_buf[..n]);
            assert!(
                req_str.to_ascii_lowercase().contains("range: bytes=40-"),
                "expected Range resume request, got: {req_str}"
            );
            let hdr = "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 40-99/100\r\nContent-Length: 60\r\nConnection: close\r\n\r\n";
            sock.write_all(hdr.as_bytes()).await.unwrap();
            sock.write_all(&payload_clone[40..]).await.unwrap();
            let _ = sock.shutdown().await;
        });

        let root = std::env::temp_dir().join(format!("winytdlp_force_resume_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("clip.mp4"), b"STALE_EXISTING_CONTENT").unwrap();

        let task_id = Uuid::new_v4();
        let url = format!("http://{addr}/clip.mp4");
        let tmp_dir = task_temp_dir(&root, task_id);
        std::fs::create_dir_all(&tmp_dir).unwrap();
        std::fs::write(tmp_dir.join("clip.mp4.part"), &payload[..40]).unwrap();
        let meta = NativePartMeta {
            url: url.clone(),
            etag: None,
            last_modified: None,
            total_bytes: Some(100),
        };
        std::fs::write(tmp_dir.join("part.meta.json"), serde_json::to_string(&meta).unwrap()).unwrap();

        let opts = DownloadOptions {
            save_dir: root.clone(),
            overwrite_mode: OverwriteMode::ForceOverwrite,
            retries: "0".to_string(),
            ..Default::default()
        };
        let job = DownloadJob {
            task_id,
            url,
            options: opts,
            engine_kind: EngineKind::NativeHttp,
            ytdlp_path: None,
            ffmpeg_path: None,
            is_live: false,
            cancel_token: CancellationToken::new(),
            pause_flag: Arc::new(AtomicBool::new(false)),
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        run_native_http(&job, &tx).await;
        drop(tx);
        server.await.unwrap();

        let mut finished = None;
        while let Some(ev) = rx.recv().await {
            if let WorkerEvent::Finished { final_path, error, .. } = ev {
                finished = Some((final_path, error));
            }
        }
        let (final_path, error) = finished.expect("finished event");
        assert!(error.is_none(), "unexpected error: {error:?}");
        assert_eq!(final_path.as_deref(), Some(root.join("clip.mp4").as_path()));
        assert_eq!(std::fs::read(root.join("clip.mp4")).unwrap(), payload);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn native_http_restarts_from_zero_when_temp_part_deleted_before_resume() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let payload: Vec<u8> = (0..80u8).collect();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let payload_clone = payload.clone();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req_buf = [0u8; 1024];
            let n = sock.read(&mut req_buf).await.unwrap();
            let req_str = String::from_utf8_lossy(&req_buf[..n]);
            assert!(
                !req_str.to_ascii_lowercase().contains("range:"),
                "did not expect Range header when .part was deleted, got: {req_str}"
            );
            let hdr = "HTTP/1.1 200 OK\r\nContent-Length: 80\r\nConnection: close\r\n\r\n";
            sock.write_all(hdr.as_bytes()).await.unwrap();
            sock.write_all(&payload_clone).await.unwrap();
            let _ = sock.shutdown().await;
        });

        let root = std::env::temp_dir().join(format!("winytdlp_deleted_part_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let task_id = Uuid::new_v4();
        let url = format!("http://{addr}/clip.mp4");
        let tmp_dir = task_temp_dir(&root, task_id);
        std::fs::create_dir_all(&tmp_dir).unwrap();
        // Simulate stale metadata left behind after user deleted clip.mp4.part (or deleted whole temp dir).
        let meta = NativePartMeta {
            url: url.clone(),
            etag: None,
            last_modified: None,
            total_bytes: Some(80),
        };
        std::fs::write(tmp_dir.join("part.meta.json"), serde_json::to_string(&meta).unwrap()).unwrap();

        let opts = DownloadOptions {
            save_dir: root.clone(),
            overwrite_mode: OverwriteMode::ForceOverwrite,
            retries: "0".to_string(),
            ..Default::default()
        };
        let job = DownloadJob {
            task_id,
            url,
            options: opts,
            engine_kind: EngineKind::NativeHttp,
            ytdlp_path: None,
            ffmpeg_path: None,
            is_live: false,
            cancel_token: CancellationToken::new(),
            pause_flag: Arc::new(AtomicBool::new(false)),
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        run_native_http(&job, &tx).await;
        drop(tx);
        server.await.unwrap();

        let mut finished = None;
        while let Some(ev) = rx.recv().await {
            if let WorkerEvent::Finished { final_path, error, .. } = ev {
                finished = Some((final_path, error));
            }
        }
        let (final_path, error) = finished.expect("finished event");
        assert!(error.is_none(), "unexpected error: {error:?}");
        assert_eq!(std::fs::read(final_path.unwrap()).unwrap(), payload);
        let _ = std::fs::remove_dir_all(&root);
    }
}
