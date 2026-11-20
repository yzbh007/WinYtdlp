use futures_util::StreamExt;
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::command_builder::build_download_args;
use crate::config::{DownloadOptions, OverwriteMode};
use crate::engine::binary_mgr::configure_subprocess;
use crate::engine::prober::infer_filename_from_url;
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

async fn run_ytdlp_process(
    job: &DownloadJob,
    ytdlp_exe: &Path,
    tx: &mpsc::UnboundedSender<WorkerEvent>,
) {
    let args = build_download_args(
        &job.url,
        &job.options,
        job.ffmpeg_path.as_deref(),
        false,
    );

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
            return;
        }
    };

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
    let mut was_cancelled = false;
    let mut was_paused = false;

    loop {
        tokio::select! {
            _ = job.cancel_token.cancelled() => {
                was_paused = job.pause_flag.load(Ordering::SeqCst);
                was_cancelled = !was_paused;
                let _ = child.kill().await;
                break;
            }
            maybe_line = line_rx.recv() => {
                match maybe_line {
                    Some((is_err, line)) => {
                        if is_err && (line.contains("ERROR:") || line.to_ascii_lowercase().contains("error")) {
                            last_error_line = Some(line.clone());
                        }
                        match parse_ytdlp_line(&line) {
                            ParsedLine::Progress(progress) => {
                                let _ = tx.send(WorkerEvent::Progress {
                                    task_id: job.task_id,
                                    progress,
                                });
                            }
                            ParsedLine::PostProcessing(stage) => {
                                let _ = tx.send(WorkerEvent::StatusChanged {
                                    task_id: job.task_id,
                                    status: TaskStatus::PostProcessing(stage),
                                });
                                let _ = tx.send(WorkerEvent::LogLine {
                                    task_id: job.task_id,
                                    line,
                                });
                            }
                            ParsedLine::Destination(path) | ParsedLine::AlreadyDownloaded(path) => {
                                detected_output_path = Some(path.clone());
                                let _ = tx.send(WorkerEvent::OutputFile {
                                    task_id: job.task_id,
                                    path,
                                });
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
                    }
                    None => break,
                }
            }
        }
    }

    if was_cancelled || was_paused {
        let _ = tx.send(WorkerEvent::Finished {
            task_id: job.task_id,
            final_path: detected_output_path,
            file_size: None,
            error: None,
            was_paused,
            was_cancelled,
        });
        return;
    }

    let exit = child.wait().await;
    match exit {
        Ok(status) if status.success() => {
            let file_size = detected_output_path
                .as_ref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len());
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
                final_path: detected_output_path,
                file_size: None,
                error: Some(err_msg),
                was_paused: false,
                was_cancelled: false,
            });
        }
        Err(e) => {
            let _ = tx.send(WorkerEvent::Finished {
                task_id: job.task_id,
                final_path: detected_output_path,
                file_size: None,
                error: Some(format!("等待进程结束失败: {e}")),
                was_paused: false,
                was_cancelled: false,
            });
        }
    }
}

async fn run_native_http(job: &DownloadJob, tx: &mpsc::UnboundedSender<WorkerEvent>) {
    let filename = infer_filename_from_url(&job.url);
    let final_path = job.options.save_dir.join(&filename);
    let part_path = job.options.save_dir.join(format!("{filename}.part"));

    let _ = tx.send(WorkerEvent::OutputFile {
        task_id: job.task_id,
        path: final_path.clone(),
    });

    if final_path.exists() && job.options.overwrite_mode != OverwriteMode::ForceOverwrite {
        let size = std::fs::metadata(&final_path).ok().map(|m| m.len());
        let _ = tx.send(WorkerEvent::LogLine {
            task_id: job.task_id,
            line: format!("[NativeHTTP] 文件已存在，跳过下载: {}", final_path.display()),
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

    let existing_len = if job.options.overwrite_mode == OverwriteMode::ContinueOrSkip
        && part_path.exists()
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
