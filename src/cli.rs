use clap::Parser;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::command_builder::{build_download_args, format_command_preview, normalize_url_for_ytdlp};
use crate::config::{AppConfig, CookieBrowser, DownloadOptions, PlaylistMode, QualityPreset, SponsorBlockMode};
use crate::engine::binary_mgr;
use crate::engine::downloader::{DownloadJob, WorkerEvent, run_download_job};
use crate::engine::prober::{looks_like_direct_media_url, probe_media};
use crate::models::{EngineKind, format_bytes, format_eta, format_speed};

/// WinYtdlp — Windows Rust 版 yt-dlp 客户端（不传参数默认启动精美桌面 GUI）
#[derive(Parser, Debug)]
#[command(
    name = "win-ytdlp",
    version,
    about = "Rust 打造的 Windows 版 yt-dlp 桌面端与命令行全功能客户端"
)]
pub struct CliArgs {
    /// 要下载或解析的视频/播放列表 URL（不传时启动桌面图形界面）
    #[arg(value_name = "URL")]
    pub urls: Vec<String>,

    /// 强制启动桌面图形界面
    #[arg(long)]
    pub gui: bool,

    /// 强制使用纯 CPU 软件渲染启动桌面界面（适用于无 3D 加速的虚拟机）
    #[arg(long)]
    pub cpu_render: bool,

    /// 指定下载引擎（auto / yt-dlp / native-http）
    #[arg(long = "engine", value_enum)]
    pub engine: Option<CliEngine>,

    /// 下载或更新官方 yt-dlp.exe 内核到本机托管目录
    #[arg(long)]
    pub install_ytdlp: bool,

    /// 下载或更新官方配套 ffmpeg 套件到本机托管目录
    #[arg(long)]
    pub install_ffmpeg: bool,

    /// 仅打印生成的 yt-dlp 命令而不执行下载
    #[arg(long)]
    pub print_command: bool,

    /// 探测视频元数据并输出 JSON 摘要
    #[arg(long)]
    pub dump_json: bool,

    /// 格式选择表达式（参照 yt-dlp -f），如 "bv*+ba/b" 或 "137+140"
    #[arg(short = 'f', long = "format")]
    pub format: Option<String>,

    /// 仅提取音频（参照 yt-dlp -x）
    #[arg(short = 'x', long = "extract-audio")]
    pub extract_audio: bool,

    /// 音频提取格式（mp3, flac, m4a, opus, wav）
    #[arg(long = "audio-format")]
    pub audio_format: Option<String>,

    /// 音频质量（0 为最佳，10 为最低）
    #[arg(long = "audio-quality")]
    pub audio_quality: Option<String>,

    /// 合并封装容器格式（mp4, mkv, webm）
    #[arg(long = "merge-output-format")]
    pub merge_output_format: Option<String>,

    /// 输出目录（参照 yt-dlp -P）
    #[arg(short = 'P', long = "paths")]
    pub save_dir: Option<PathBuf>,

    /// 输出文件名模板（参照 yt-dlp -o）
    #[arg(short = 'o', long = "output")]
    pub output: Option<String>,

    /// 下载字幕文件
    #[arg(long = "write-subs")]
    pub write_subs: bool,

    /// 下载自动生成字幕
    #[arg(long = "write-auto-subs")]
    pub write_auto_subs: bool,

    /// 字幕语言列表，例如 zh-Hans,en.*
    #[arg(long = "sub-langs")]
    pub sub_langs: Option<String>,

    /// 将字幕内嵌到视频容器
    #[arg(long = "embed-subs")]
    pub embed_subs: bool,

    /// 将封面内嵌到媒体文件
    #[arg(long = "embed-thumbnail")]
    pub embed_thumbnail: bool,

    /// 写入媒体元数据
    #[arg(long = "embed-metadata")]
    pub embed_metadata: bool,

    /// 写入章节信息
    #[arg(long = "embed-chapters")]
    pub embed_chapters: bool,

    /// SponsorBlock 标记类别（逗号分隔）
    #[arg(long = "sponsorblock-mark")]
    pub sponsorblock_mark: Option<String>,

    /// SponsorBlock 自动移除类别（逗号分隔，例如 sponsor,intro,outro）
    #[arg(long = "sponsorblock-remove")]
    pub sponsorblock_remove: Option<String>,

    /// 仅下载指定时间区间，例如 *00:01:00-00:02:30
    #[arg(long = "download-sections")]
    pub download_sections: Option<String>,

    /// 从浏览器读取 Cookie（edge, chrome, firefox, brave）
    #[arg(long = "cookies-from-browser")]
    pub cookies_from_browser: Option<String>,

    /// 从 cookies.txt 文件读取 Cookie
    #[arg(long = "cookies")]
    pub cookies: Option<PathBuf>,

    /// 网络代理地址（http://127.0.0.1:7890 或 socks5://...）
    #[arg(long = "proxy")]
    pub proxy: Option<String>,

    /// 分片并发线程数（参照 yt-dlp -N）
    #[arg(short = 'N', long = "concurrent-fragments")]
    pub concurrent_fragments: Option<u32>,

    /// 限速设置（如 5M, 500K）
    #[arg(short = 'r', long = "limit-rate")]
    pub limit_rate: Option<String>,

    /// 强制下载整个播放列表
    #[arg(long = "yes-playlist")]
    pub yes_playlist: bool,

    /// 仅下载当前单个视频
    #[arg(long = "no-playlist")]
    pub no_playlist: bool,

    /// 播放列表指定条目（如 1-3,5）
    #[arg(long = "playlist-items")]
    pub playlist_items: Option<String>,

    /// 追加其他原生 yt-dlp 参数字符串
    #[arg(long = "extra-args", allow_hyphen_values = true)]
    pub extra_args: Option<String>,
}

#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliEngine {
    Auto,
    YtDlp,
    NativeHttp,
}

pub enum CliDecision {
    LaunchGui,
    LaunchCpuGui,
    RunCli(Box<CliArgs>),
}

pub fn parse_cli_or_gui() -> CliDecision {
    let args = CliArgs::parse();
    if args.cpu_render {
        CliDecision::LaunchCpuGui
    } else if args.gui || (args.urls.is_empty() && !args.install_ytdlp && !args.install_ffmpeg) {
        CliDecision::LaunchGui
    } else {
        CliDecision::RunCli(Box::new(args))
    }
}

pub fn apply_cli_to_options(cli: &CliArgs, base: &DownloadOptions) -> DownloadOptions {
    let mut opts = base.clone();

    if let Some(dir) = &cli.save_dir {
        opts.save_dir = dir.clone();
    }
    if let Some(tpl) = &cli.output {
        opts.output_template = tpl.clone();
    }
    if let Some(fmt) = &cli.format {
        opts.apply_preset(QualityPreset::CustomFormat);
        opts.custom_format_expr = fmt.clone();
    }
    if cli.extract_audio {
        opts.apply_preset(QualityPreset::CustomFormat);
        opts.audio_extract = true;
    }
    if let Some(afmt) = &cli.audio_format {
        opts.audio_format = afmt.clone();
    }
    if let Some(aq) = &cli.audio_quality {
        opts.audio_quality = aq.clone();
    }
    if let Some(mfmt) = &cli.merge_output_format {
        opts.merge_output_format = mfmt.clone();
    }
    if cli.write_subs {
        opts.write_subs = true;
    }
    if cli.write_auto_subs {
        opts.write_auto_subs = true;
    }
    if let Some(langs) = &cli.sub_langs {
        opts.sub_langs = langs.clone();
    }
    if cli.embed_subs {
        opts.embed_subs = true;
    }
    if cli.embed_thumbnail {
        opts.embed_thumbnail = true;
    }
    if cli.embed_metadata {
        opts.embed_metadata = true;
    }
    if cli.embed_chapters {
        opts.embed_chapters = true;
    }
    if let Some(cats) = &cli.sponsorblock_remove {
        opts.sponsorblock_mode = SponsorBlockMode::Remove;
        opts.sponsorblock_categories = cats
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    } else if let Some(cats) = &cli.sponsorblock_mark {
        opts.sponsorblock_mode = SponsorBlockMode::Mark;
        opts.sponsorblock_categories = cats
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }
    if let Some(sec) = &cli.download_sections {
        opts.download_sections = sec.clone();
    }
    if let Some(browser) = &cli.cookies_from_browser {
        opts.cookie_browser = match browser.to_ascii_lowercase().as_str() {
            "edge" => CookieBrowser::Edge,
            "chrome" => CookieBrowser::Chrome,
            "firefox" => CookieBrowser::Firefox,
            "brave" => CookieBrowser::Brave,
            "opera" => CookieBrowser::Opera,
            "vivaldi" => CookieBrowser::Vivaldi,
            "whale" => CookieBrowser::Whale,
            _ => CookieBrowser::None,
        };
    }
    if let Some(cf) = &cli.cookies {
        opts.cookies_file = cf.to_string_lossy().to_string();
    }
    if let Some(proxy) = &cli.proxy {
        opts.proxy = proxy.clone();
    }
    if let Some(n) = cli.concurrent_fragments {
        opts.concurrent_fragments = n.clamp(1, 16);
    }
    if let Some(rate) = &cli.limit_rate {
        opts.rate_limit = rate.clone();
    }
    if cli.yes_playlist {
        opts.playlist_mode = PlaylistMode::FullPlaylist;
    } else if cli.no_playlist {
        opts.playlist_mode = PlaylistMode::SingleVideo;
    }
    if let Some(items) = &cli.playlist_items {
        opts.playlist_items = items.clone();
    }
    if let Some(extra) = &cli.extra_args {
        opts.extra_args = extra.clone();
    }

    opts
}

pub fn run_cli_mode(cli: CliArgs) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;

    rt.block_on(async move {
        let config = AppConfig::load();
        let options = apply_cli_to_options(&cli, &config.default_options);

        let proxy_opt = (!options.proxy.trim().is_empty()).then(|| options.proxy.trim().to_string());

        if cli.install_ytdlp {
            println!("[WinYtdlp] 正在从 GitHub Releases 下载最新 yt-dlp.exe ...");
            let (path, version) = binary_mgr::install_or_update_ytdlp(proxy_opt.as_deref(), |down, total| {
                if let Some(t) = total {
                    let pct = (down as f64 / t.max(1) as f64) * 100.0;
                    eprint!("\r下载进度: {pct:5.1}% ({}/{})", format_bytes(down), format_bytes(t));
                }
            })
            .await?;
            println!("\n[WinYtdlp] 安装完成: {} (版本: {})", path.display(), version);
            if cli.urls.is_empty() {
                return Ok(());
            }
        }

        if cli.install_ffmpeg {
            println!("[WinYtdlp] 正在从 yt-dlp/FFmpeg-Builds 下载并解压最新 ffmpeg ...");
            let (path, version) = binary_mgr::install_or_update_ffmpeg(proxy_opt.as_deref(), |down, total, stage| {
                if let Some(t) = total {
                    let pct = (down as f64 / t.max(1) as f64) * 100.0;
                    eprint!("\r{stage}: {pct:5.1}% ({}/{})", format_bytes(down), format_bytes(t));
                }
            })
            .await?;
            println!("\n[WinYtdlp] ffmpeg 安装完成: {} ({})", path.display(), version);
            if cli.urls.is_empty() {
                return Ok(());
            }
        }

        let binaries = binary_mgr::detect_binaries(
            config.custom_ytdlp_path.as_deref(),
            config.custom_ffmpeg_path.as_deref(),
        )
        .await;

        let mut failed_count: usize = 0;

        for url in &cli.urls {
            if cli.print_command {
                let exe_label = binaries
                    .ytdlp_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|| "yt-dlp".to_string());
                let args = build_download_args(url, &options, binaries.ffmpeg_path.as_deref(), true);
                println!("{}", format_command_preview(&exe_label, &args));
                continue;
            }

            if cli.dump_json {
                let info = probe_media(url, &options, binaries.ytdlp_path.as_deref()).await?;
                println!("{}", serde_json::to_string_pretty(&info)?);
                continue;
            }

            let engine_kind = match cli.engine.unwrap_or(CliEngine::Auto) {
                CliEngine::Auto => {
                    if binaries.ytdlp_path.is_some() {
                        EngineKind::YtDlp
                    } else if looks_like_direct_media_url(url) {
                        EngineKind::NativeHttp
                    } else {
                        anyhow::bail!(
                            "未检测到 yt-dlp.exe。请运行 `win-ytdlp --install-ytdlp` 一键安装内核，或启动 GUI 界面安装。"
                        );
                    }
                }
                CliEngine::YtDlp => {
                    if binaries.ytdlp_path.is_none() {
                        anyhow::bail!(
                            "未检测到 yt-dlp.exe，无法使用 yt-dlp 引擎。请运行 `win-ytdlp --install-ytdlp` 安装内核。"
                        );
                    }
                    EngineKind::YtDlp
                }
                CliEngine::NativeHttp => EngineKind::NativeHttp,
            };

            println!("[WinYtdlp] 开始任务 ({}) -> {}", engine_kind.label(), url);
            let (tx, mut rx) = mpsc::unbounded_channel();
            let cancel_token = CancellationToken::new();
            let pause_flag = Arc::new(AtomicBool::new(false));
            let task_id = deterministic_cli_task_id(url, &options);
            let job = DownloadJob {
                task_id,
                url: url.clone(),
                options: options.clone(),
                engine_kind,
                ytdlp_path: binaries.ytdlp_path.clone(),
                ffmpeg_path: binaries.ffmpeg_path.clone(),
                is_live: false,
                cancel_token: cancel_token.clone(),
                pause_flag: pause_flag.clone(),
            };

            let handle = tokio::spawn(async move {
                run_download_job(job, tx).await;
            });

            let mut interrupted = false;
            let mut saw_finished = false;
            loop {
                tokio::select! {
                    _ = tokio::signal::ctrl_c(), if !interrupted => {
                        interrupted = true;
                        eprintln!("\n[WinYtdlp] 收到中断信号，正在安全停止子进程（已保留断点续传临时目录）...");
                        pause_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                        cancel_token.cancel();
                    }
                    maybe_ev = rx.recv() => {
                        let Some(ev) = maybe_ev else { break; };
                        match ev {
                            WorkerEvent::Progress { progress, .. } => {
                                let speed = progress
                                    .speed_bytes_per_sec
                                    .map(format_speed)
                                    .unwrap_or_else(|| "-".to_string());
                                let eta = progress
                                    .eta_seconds
                                    .map(format_eta)
                                    .unwrap_or_else(|| "--:--".to_string());
                                eprint!(
                                    "\r[进度] {:5.1}% | 已下 {} | 速度 {} | ETA {}   ",
                                    progress.percent,
                                    format_bytes(progress.downloaded_bytes),
                                    speed,
                                    eta
                                );
                            }
                            WorkerEvent::StatusChanged { status, .. } => {
                                println!("\n[状态] {}", status.display_label(crate::i18n::AppLanguage::ZhCn));
                            }
                            WorkerEvent::OutputFile { path, .. } => {
                                println!("\n[输出] {}", path.display());
                            }
                            WorkerEvent::Finished { error: Some(err), .. } => {
                                saw_finished = true;
                                failed_count += 1;
                                eprintln!("\n[错误] {err}");
                            }
                            WorkerEvent::Finished {
                                final_path,
                                error: None,
                                was_paused,
                                was_cancelled,
                                ..
                            } => {
                                saw_finished = true;
                                if was_paused {
                                    println!("\n[已暂停] 再次运行相同命令可继续断点续传");
                                } else if was_cancelled {
                                    failed_count += 1;
                                    eprintln!("\n[已取消] 下载任务未完成");
                                } else {
                                    println!(
                                        "\n[完成] {}",
                                        final_path
                                            .map(|p| p.display().to_string())
                                            .unwrap_or_else(|| "下载已成功结束".to_string())
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            let _ = handle.await;
            if !saw_finished && !interrupted {
                failed_count += 1;
            }
            if interrupted {
                break;
            }
        }

        finalize_cli_exit(failed_count)
    })
}

fn finalize_cli_exit(failed_count: usize) -> anyhow::Result<()> {
    if failed_count > 0 {
        anyhow::bail!("{failed_count} 个下载任务失败");
    }
    Ok(())
}

fn deterministic_cli_task_id(url: &str, options: &DownloadOptions) -> Uuid {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(normalize_url_for_ytdlp(url).as_bytes());
    hasher.update(b"\0");
    hasher.update(options.save_dir.to_string_lossy().as_bytes());
    hasher.update(b"\0");
    hasher.update(options.quality_preset.label(crate::i18n::AppLanguage::ZhCn).as_bytes());
    hasher.update(b"\0");
    hasher.update(options.custom_format_expr.trim().as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    Uuid::from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_flags_map_to_download_options() {
        let cli = CliArgs::try_parse_from([
            "win-ytdlp",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "-f",
            "bv*+ba/b",
            "--merge-output-format",
            "mkv",
            "--embed-subs",
            "--sponsorblock-remove",
            "sponsor,intro",
            "--cookies-from-browser",
            "edge",
            "-N",
            "8",
        ])
        .unwrap();

        let opts = apply_cli_to_options(&cli, &DownloadOptions::default());
        assert_eq!(opts.custom_format_expr, "bv*+ba/b");
        assert_eq!(opts.merge_output_format, "mkv");
        assert!(opts.embed_subs);
        assert_eq!(opts.sponsorblock_mode, SponsorBlockMode::Remove);
        assert_eq!(
            opts.sponsorblock_categories,
            vec!["sponsor".to_string(), "intro".to_string()]
        );
        assert_eq!(opts.cookie_browser, CookieBrowser::Edge);
        assert_eq!(opts.concurrent_fragments, 8);
    }

    #[test]
    fn generated_win_ytdlp_cli_preview_args_parse_cleanly() {
        let mut opts = DownloadOptions {
            save_dir: PathBuf::from(r"C:\tmp\download"),
            proxy: "http://127.0.0.1:7890".to_string(),
            embed_subs: true,
            sub_langs: "zh-Hans,en".to_string(),
            embed_thumbnail: true,
            concurrent_fragments: 4,
            extra_args: "--referer https://example.com --no-mtime".to_string(),
            ..Default::default()
        };
        opts.apply_preset(QualityPreset::BestMp4);

        for kind in [EngineKind::NativeHttp, EngineKind::YtDlp] {
            let cli_args = crate::command_builder::build_win_ytdlp_cli_args("https://youtu.be/abc", &opts, kind);
            let mut argv = vec!["win-ytdlp".to_string()];
            argv.extend(cli_args);
            let parsed = CliArgs::try_parse_from(argv).expect("generated preview args must parse with CliArgs");
            assert_eq!(parsed.urls, vec!["https://youtu.be/abc"]);
            assert_eq!(parsed.save_dir, Some(PathBuf::from(r"C:\tmp\download")));
            if kind == EngineKind::NativeHttp {
                assert_eq!(parsed.engine, Some(CliEngine::NativeHttp));
            }
        }
    }

    #[test]
    fn cli_exit_returns_error_when_any_download_fails() {
        assert!(finalize_cli_exit(0).is_ok());
        let err = finalize_cli_exit(2).unwrap_err();
        assert!(err.to_string().contains("2"));
    }
}
