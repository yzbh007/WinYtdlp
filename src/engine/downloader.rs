use futures_util::StreamExt;
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::command_builder::build_download_args;
use crate::config::{DownloadOptions, OverwriteMode};
use crate::engine::binary_mgr::configure_subprocess;
use crate::engine::prober::infer_filename_from_url;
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
                    error: Some("未找到 yt-dlp.exe，请先在【内核与历史】一键安装内核".to_string()),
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
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = target.extension().and_then(|s| s.to_str()).unwrap_or("");

    let mut idx = 1usize;
    loop {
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
        idx += 1;
    }
}

/// Atomically reserve the next unused output path across concurrent download workers.
fn reserve_available_path(target: &Path) -> ReservedPathGuard {
    let lock = RESERVED_PATHS.get_or_init(|| Mutex::new(HashSet::new()));
    let mut set = lock.lock().unwrap_or_else(|e| e.into_inner());
    let candidate = find_next_available_path_locked(target, &set);
    set.insert(candidate.clone());
    ReservedPathGuard(candidate)
}

/// Best-effort preflight collision check for probed single-video downloads when
/// `OverwriteMode::AutoRename` is active.
///
/// Expands the user's custom `output_template` with probed metadata; if every placeholder
/// resolves and the target file already exists, rewrites `options` to target the next
/// available `stem (N).%(ext)s` path so `yt-dlp` doesn't waste a full extraction pass.
pub fn preflight_auto_rename_options(
    info: &crate::models::VideoInfo,
    options: &mut DownloadOptions,
) -> Option<PathBuf> {
    if options.overwrite_mode != OverwriteMode::AutoRename || info.is_live {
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
            vec!["mp4", "mkv", "webm"]
        }
    };

    let title = crate::engine::prober::sanitize_windows_filename(info.title.trim());
    let id = crate::engine::prober::sanitize_windows_filename(info.id.trim());
    let mut base = options
        .output_template
        .replace("%(title)s", &title)
        .replace("%(id)s", &id);
    if let Some(uploader) = info.uploader.as_deref() {
        base = base.replace(
            "%(uploader)s",
            &crate::engine::prober::sanitize_windows_filename(uploader.trim()),
        );
    }
    if let Some(channel) = info.channel.as_deref() {
        base = base.replace(
            "%(channel)s",
            &crate::engine::prober::sanitize_windows_filename(channel.trim()),
        );
    }

    for ext in exts {
        let expanded = base.replace("%(ext)s", ext);
        if expanded.contains("%(") {
            return None;
        }
        let mut candidate = options.save_dir.clone();
        for seg in expanded.split(['/', '\\']).filter(|s| !s.is_empty()) {
            candidate.push(seg);
        }
        let part_candidate = candidate.with_extension(format!("{ext}.part"));
        if candidate.exists() || part_candidate.exists() {
            let next_path = find_next_available_path(&candidate);
            if let Some(parent) = next_path.parent() {
                options.save_dir = parent.to_path_buf();
            }
            let stem = next_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("video")
                .replace('%', "%%");
            options.output_template = format!("{stem}.%(ext)s");
            options.overwrite_mode = OverwriteMode::SkipExisting;
            return Some(next_path);
        }
    }
    None
}

const TEMP_ROOT_NAME: &str = ".winytdlp_tmp";

pub fn task_temp_dir(save_dir: &Path, task_id: Uuid) -> PathBuf {
    save_dir.join(TEMP_ROOT_NAME).join(task_id.to_string())
}

pub fn cleanup_task_temp_dir(save_dir: &Path, task_id: Uuid) {
    let dir = task_temp_dir(save_dir, task_id);
    if dir.exists() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    let root = save_dir.join(TEMP_ROOT_NAME);
    if root.exists() {
        // Only removes the hidden temp root once no active/paused task folders remain.
        let _ = std::fs::remove_dir(&root);
    }
}

enum YtdlpRunOutcome {
    Finished,
    NeedsAutoRename(PathBuf),
}

async fn run_ytdlp_process(
    job: &DownloadJob,
    ytdlp_exe: &Path,
    tx: &mpsc::UnboundedSender<WorkerEvent>,
) {
    match run_ytdlp_once(job, ytdlp_exe, &job.options, tx, true).await {
        YtdlpRunOutcome::Finished => {}
        YtdlpRunOutcome::NeedsAutoRename(existing_path) => {
            let guard = reserve_available_path(&existing_path);
            let next_path = guard.0.clone();
            let mut retry_opts = job.options.clone();
            if let Some(parent) = next_path.parent() {
                retry_opts.save_dir = parent.to_path_buf();
            }
            let stem = next_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("video")
                .replace('%', "%%");
            retry_opts.output_template = format!("{stem}.%(ext)s");
            retry_opts.overwrite_mode = OverwriteMode::SkipExisting;

            let _ = tx.send(WorkerEvent::LogLine {
                task_id: job.task_id,
                line: format!(
                    "[WinYtdlp] 检测到同名文件已存在，自动重命名为: {}",
                    next_path.display()
                ),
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

            let _ = run_ytdlp_once(job, ytdlp_exe, &retry_opts, tx, false).await;
        }
    }
}

async fn run_ytdlp_once(
    job: &DownloadJob,
    ytdlp_exe: &Path,
    options: &DownloadOptions,
    tx: &mpsc::UnboundedSender<WorkerEvent>,
    allow_auto_rename: bool,
) -> YtdlpRunOutcome {
    let mut args = build_download_args(
        &job.url,
        options,
        job.ffmpeg_path.as_deref(),
        false,
    );

    // Isolate all temporary downloads (.part, unmerged .fXXX.mp4, .webp/.png thumbnails,
    // and ffmpeg muxing temps) inside a hidden per-task subfolder on the same drive so
    // Windows Explorer never scans or locks incomplete/corrupted MP4 files in `save_dir`.
    let temp_root = options.save_dir.join(TEMP_ROOT_NAME);
    let temp_dir = task_temp_dir(&options.save_dir, job.task_id);
    let using_temp_dir = tokio::fs::create_dir_all(&temp_dir).await.is_ok();
    if using_temp_dir {
        mark_dir_hidden(&temp_root);
        let insert_at = args.len().saturating_sub(1);
        args.insert(insert_at, "-P".to_string());
        args.insert(insert_at + 1, format!("temp:{}", temp_dir.to_string_lossy()));
    }

    let mut cmd = Command::new(ytdlp_exe);
    configure_subprocess(&mut cmd);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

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
    let (line_tx, mut line_rx) = mpsc::unbounded_channel::<(bool, String)>();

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
                        if !line.is_empty() {
                            let _ = ltx.send((false, line));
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
                        if !line.is_empty() {
                            let _ = ltx.send((true, line));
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
    let mut downloaded_sidecar_paths: Vec<PathBuf> = Vec::new();
    let mut tentative_output_path: Option<PathBuf> = None;
    let mut was_cancelled = false;
    let mut was_paused = false;
    let saw_media_download = std::sync::atomic::AtomicBool::new(false);
    let mut current_dest_is_sidecar = false;
    let mut was_already_downloaded = false;
    let entered_postprocessing = std::sync::atomic::AtomicBool::new(false);
    let mut stream_max_percent: f32 = 0.0;
    let stream_max_downloaded = std::sync::atomic::AtomicU64::new(0);
    let mut exit_status: Option<std::io::Result<std::process::ExitStatus>> = None;

    let mut handle_line = |is_err: bool, line: String| {
        if is_err && (line.contains("ERROR:") || line.to_ascii_lowercase().contains("error")) {
            last_error_line = Some(line.clone());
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
                let _ = tx.send(WorkerEvent::Progress {
                    task_id: job.task_id,
                    progress,
                });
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
                current_dest_is_sidecar = is_auxiliary_sidecar_path(&path);
                let is_temp = using_temp_dir && path.starts_with(&temp_dir);
                if current_dest_is_sidecar {
                    if is_temp {
                        if let Some(fname) = path.file_name() {
                            downloaded_sidecar_paths.push(options.save_dir.join(fname));
                        }
                    } else {
                        downloaded_sidecar_paths.push(path.clone());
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
        let _ = tx.send(WorkerEvent::Finished {
            task_id: job.task_id,
            final_path: detected_output_path,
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
                // Clean up any sidecar files (e.g. subtitles) newly downloaded during this
                // pre-rename pass so they don't linger alongside the `(1)` renamed output.
                for sidecar in downloaded_sidecar_paths {
                    let _ = std::fs::remove_file(sidecar);
                }
                return YtdlpRunOutcome::NeedsAutoRename(existing_path);
            }

            if using_temp_dir {
                cleanup_task_temp_dir(&options.save_dir, job.task_id);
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
            let err_msg = last_error_line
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
async fn terminate_child_tree(
    child: &mut tokio::process::Child,
    job_guard: &mut Option<ProcessJobGuard>,
) {
    let used_job = if let Some(guard) = job_guard.as_mut()
        && guard.is_assigned()
    {
        guard.terminate();
        true
    } else {
        false
    };

    #[cfg(windows)]
    if !used_job
        && let Some(pid) = child.id()
    {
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

async fn run_native_http(job: &DownloadJob, tx: &mpsc::UnboundedSender<WorkerEvent>) {
    let filename = infer_filename_from_url(&job.url);
    let mut final_path = job.options.save_dir.join(&filename);
    let mut part_path = job.options.save_dir.join(format!("{filename}.part"));

    let mut _reserved_guard: Option<ReservedPathGuard> = None;
    if final_path.exists() {
        match job.options.overwrite_mode {
            OverwriteMode::AutoRename => {
                let guard = reserve_available_path(&final_path);
                final_path = guard.0.clone();
                _reserved_guard = Some(guard);
                let new_name = final_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&filename);
                part_path = job.options.save_dir.join(format!("{new_name}.part"));
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line: format!(
                        "[NativeHTTP] 检测到同名文件，自动重命名为: {}",
                        final_path.display()
                    ),
                });
            }
            OverwriteMode::SkipExisting => {
                let size = std::fs::metadata(&final_path).ok().map(|m| m.len());
                let _ = tx.send(WorkerEvent::OutputFile {
                    task_id: job.task_id,
                    path: final_path.clone(),
                });
                let _ = tx.send(WorkerEvent::LogLine {
                    task_id: job.task_id,
                    line: format!("[NativeHTTP] 文件已存在，跳过下载: {}", final_path.display()),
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
                    final_path: Some(final_path),
                    file_size: size,
                    error: None,
                    was_paused: false,
                    was_cancelled: false,
                });
                return;
            }
            OverwriteMode::ForceOverwrite => {}
        }
    }

    let _ = tx.send(WorkerEvent::OutputFile {
        task_id: job.task_id,
        path: final_path.clone(),
    });

    let mut builder = reqwest::Client::builder().user_agent("WinYtdlp/0.1 (Windows; Rust)");
    if !job.options.proxy.trim().is_empty()
        && let Ok(proxy) = reqwest::Proxy::all(job.options.proxy.trim())
    {
        builder = builder.proxy(proxy);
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

    let existing_len = if matches!(
        job.options.overwrite_mode,
        OverwriteMode::AutoRename | OverwriteMode::SkipExisting
    ) && part_path.exists()
    {
        tokio::fs::metadata(&part_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0)
    } else {
        0
    };

    let mut req = client.get(&job.url);
    if existing_len > 0 {
        req = req.header(RANGE, format!("bytes={existing_len}-"));
    }

    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => {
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

    let _ = tx.send(WorkerEvent::LogLine {
        task_id: job.task_id,
        line: format!(
            "[NativeHTTP] 开始{}下载 -> {}",
            if resumed { "断点续传" } else { "直链" },
            final_path.display()
        ),
    });

    let mut stream = resp.bytes_stream();
    let start_time = Instant::now();
    let start_bytes = downloaded;
    let mut last_emit = Instant::now();

    loop {
        tokio::select! {
            _ = job.cancel_token.cancelled() => {
                let was_paused = job.pause_flag.load(Ordering::SeqCst);
                let _ = file.flush().await;
                let _ = tx.send(WorkerEvent::Finished {
                    task_id: job.task_id,
                    final_path: Some(part_path),
                    file_size: None,
                    error: None,
                    was_paused,
                    was_cancelled: !was_paused,
                });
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
                        let _ = tx.send(WorkerEvent::Finished {
                            task_id: job.task_id,
                            final_path: None,
                            file_size: None,
                            error: Some(format!("流式读取中断: {e}")),
                            was_paused: false,
                            was_cancelled: false,
                        });
                        return;
                    }
                    None => break,
                }
            }
        }
    }

    let _ = file.flush().await;
    drop(file);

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

    let _ = tx.send(WorkerEvent::Progress {
        task_id: job.task_id,
        progress: TaskProgress {
            percent: 100.0,
            downloaded_bytes: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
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
        file_size: Some(downloaded),
        error: None,
        was_paused: false,
        was_cancelled: false,
    });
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

        let mut opts = DownloadOptions::default();
        opts.save_dir = dir.clone();
        opts.output_template = "%(uploader)s - %(title)s.%(ext)s".to_string();
        opts.merge_output_format = "mp4".to_string();
        opts.overwrite_mode = OverwriteMode::AutoRename;

        let renamed = preflight_auto_rename_options(&info, &mut opts).expect("should rename");
        assert_eq!(renamed, dir.join("Alice - Demo Video (1).mp4"));
        assert_eq!(opts.output_template, "Alice - Demo Video (1).%(ext)s");
        assert_eq!(opts.overwrite_mode, OverwriteMode::SkipExisting);

        // Complex unexpanded template should return None without mutating options.
        let mut complex_opts = DownloadOptions::default();
        complex_opts.save_dir = dir.clone();
        complex_opts.output_template = "%(upload_date>%Y-%m)s/%(title)s.%(ext)s".to_string();
        complex_opts.overwrite_mode = OverwriteMode::AutoRename;
        assert!(preflight_auto_rename_options(&info, &mut complex_opts).is_none());
        assert_eq!(complex_opts.overwrite_mode, OverwriteMode::AutoRename);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
