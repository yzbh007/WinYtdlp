use reqwest::header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::command_builder::{
    append_youtube_js_runtime_args, build_probe_args, is_bandcamp_url, is_instagram_login_required_error,
    is_vimeo_login_required_error, is_vimeo_url, is_youtube_bot_check_error, normalize_url_for_ytdlp,
};
use crate::config::DownloadOptions;
use crate::engine::binary_mgr::{configure_subprocess, managed_bin_dir};
use crate::models::{EngineKind, FormatInfo, VideoInfo};

/// Execute a `yt-dlp` subprocess with a Job Object guard, timeout, and optional cancellation token.
async fn run_subprocess_status_cancellable(
    mut cmd: Command,
    timeout_dur: Duration,
    cancel: Option<&CancellationToken>,
) -> anyhow::Result<std::process::ExitStatus> {
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = cmd.spawn()?;
    let mut job_guard = crate::engine::process_guard::attach_job_guard(&child);
    let wait_fut = child.wait();

    if let Some(token) = cancel {
        tokio::select! {
            res = tokio::time::timeout(timeout_dur, wait_fut) => {
                if let Some(mut g) = job_guard.take() {
                    let _ = g.terminate();
                }
                match res {
                    Ok(status) => Ok(status?),
                    Err(_) => {
                        let _ = child.kill().await;
                        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                        anyhow::bail!("子进程执行超时（超过 {} 秒）", timeout_dur.as_secs())
                    }
                }
            }
            _ = token.cancelled() => {
                if let Some(mut g) = job_guard.take() {
                    let _ = g.terminate();
                }
                let _ = child.kill().await;
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                anyhow::bail!("操作已取消")
            }
        }
    } else {
        match tokio::time::timeout(timeout_dur, wait_fut).await {
            Ok(status) => {
                if let Some(mut g) = job_guard.take() {
                    let _ = g.terminate();
                }
                Ok(status?)
            }
            Err(_) => {
                if let Some(mut g) = job_guard.take() {
                    let _ = g.terminate();
                }
                let _ = child.kill().await;
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                anyhow::bail!("子进程执行超时（超过 {} 秒）", timeout_dur.as_secs())
            }
        }
    }
}

pub async fn run_ytdlp_captured(
    mut cmd: Command,
    timeout_dur: Duration,
    cancel: Option<&CancellationToken>,
) -> anyhow::Result<std::process::Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = cmd.spawn()?;
    let mut job_guard = crate::engine::process_guard::attach_job_guard(&child);
    let wait_fut = child.wait_with_output();

    if let Some(token) = cancel {
        tokio::select! {
            res = tokio::time::timeout(timeout_dur, wait_fut) => {
                if let Some(mut g) = job_guard.take() {
                    let _ = g.terminate();
                }
                match res {
                    Ok(out) => Ok(out?),
                    Err(_) => anyhow::bail!(
                        "连接或解析超时（超过 {} 秒未响应），请检查网络或代理设置",
                        timeout_dur.as_secs()
                    ),
                }
            }
            _ = token.cancelled() => {
                if let Some(mut g) = job_guard.take() {
                    let _ = g.terminate();
                }
                anyhow::bail!("操作已取消")
            }
        }
    } else {
        match tokio::time::timeout(timeout_dur, wait_fut).await {
            Ok(out) => {
                if let Some(mut g) = job_guard.take() {
                    let _ = g.terminate();
                }
                Ok(out?)
            }
            Err(_) => {
                if let Some(mut g) = job_guard.take() {
                    let _ = g.terminate();
                }
                anyhow::bail!(
                    "连接或解析超时（超过 {} 秒未响应），请检查网络或代理设置",
                    timeout_dur.as_secs()
                )
            }
        }
    }
}

/// Probe media information for a URL using `yt-dlp --dump-single-json`,
/// falling back to direct HTTP HEAD inspection for direct file URLs.
#[allow(dead_code)]
pub async fn probe_media(url: &str, options: &DownloadOptions, ytdlp_path: Option<&Path>) -> anyhow::Result<VideoInfo> {
    probe_media_cancellable(url, options, ytdlp_path, None).await
}

pub async fn probe_media_cancellable(
    url: &str,
    options: &DownloadOptions,
    ytdlp_path: Option<&Path>,
    cancel: Option<&CancellationToken>,
) -> anyhow::Result<VideoInfo> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        anyhow::bail!("请输入有效的视频或媒体链接");
    }
    check_known_non_media_url(trimmed)?;

    if let Some(exe) = ytdlp_path {
        let args = build_probe_args(trimmed, options);
        let mut cmd = Command::new(exe);
        configure_subprocess(&mut cmd);
        cmd.args(&args);

        let output = run_ytdlp_captured(cmd, Duration::from_secs(45), cancel).await?;
        if output.status.success() && !output.stdout.is_empty() {
            let value: serde_json::Value =
                serde_json::from_slice(&output.stdout).map_err(|e| anyhow::anyhow!("解析 yt-dlp JSON 失败: {e}"))?;
            let normalized = normalize_url_for_ytdlp(trimmed);
            let mut info = VideoInfo::from_ytdlp_json(&value, &normalized)?;
            if info.is_playlist && info.entries.is_empty() && info.formats.is_empty() {
                anyhow::bail!("该链接不包含可下载的视频或音频条目（播放列表为空或为非媒体页面）");
            }
            if info.is_playlist
                && info
                    .extractor_key
                    .as_deref()
                    .is_some_and(|k| k.eq_ignore_ascii_case("BiliBili"))
                && (info.thumbnail.is_none() || info.entries.iter().any(|e| e.title == "未命名条目"))
            {
                enrich_bilibili_multipart(&mut info, &normalized, exe, options).await;
            }
            if info.is_playlist
                && info.extractor_key.as_deref().is_some_and(|k| {
                    k.eq_ignore_ascii_case("BiliBiliBangumiSeason") || k.eq_ignore_ascii_case("BiliBiliBangumi")
                })
                && (info.thumbnail.is_none()
                    || info
                        .entries
                        .iter()
                        .any(|e| e.title == "未命名条目" || e.title.trim().is_empty()))
            {
                enrich_bilibili_bangumi_season(&mut info, &normalized, options).await;
            }
            let is_vimeo_playlist = info.is_playlist
                && (is_vimeo_url(&normalized)
                    || info
                        .extractor_key
                        .as_deref()
                        .is_some_and(|k| k.to_ascii_lowercase().contains("vimeo")));
            if is_vimeo_playlist && (info.thumbnail.is_none() || info.entries.iter().any(|e| e.thumbnail.is_none())) {
                enrich_vimeo_playlist(&mut info, &normalized, exe, options).await;
            }
            let is_dailymotion_playlist = info.is_playlist
                && info
                    .extractor_key
                    .as_deref()
                    .is_some_and(|k| k.to_ascii_lowercase().contains("dailymotion"));
            if is_dailymotion_playlist
                && (info.thumbnail.is_none()
                    || info.playlist_title.is_none()
                    || info
                        .entries
                        .iter()
                        .any(|e| e.title == "未命名条目" || e.thumbnail.is_none()))
            {
                enrich_dailymotion_playlist(&mut info, &normalized, exe, options).await;
            }
            let is_ted_playlist = info.is_playlist
                && (normalized.to_ascii_lowercase().contains("ted.com/")
                    || info
                        .extractor_key
                        .as_deref()
                        .is_some_and(|k| k.to_ascii_lowercase().contains("ted")));
            if is_ted_playlist
                && (info.thumbnail.is_none()
                    || info
                        .entries
                        .iter()
                        .any(|e| e.title == "未命名条目" || e.thumbnail.is_none()))
            {
                enrich_ted_playlist(&mut info, &normalized, options).await;
            }
            let is_soundcloud_playlist = info.is_playlist
                && (normalized.to_ascii_lowercase().contains("soundcloud.com/")
                    || info
                        .extractor_key
                        .as_deref()
                        .is_some_and(|k| k.to_ascii_lowercase().contains("soundcloud")));
            if is_soundcloud_playlist
                && (info.thumbnail.is_none()
                    || info
                        .entries
                        .iter()
                        .any(|e| e.title == "未命名条目" || e.title.trim().is_empty()))
            {
                enrich_soundcloud_playlist(&mut info, &normalized, exe, options).await;
            }
            let is_bandcamp_playlist = info.is_playlist
                && (is_bandcamp_url(&normalized)
                    || info
                        .extractor_key
                        .as_deref()
                        .is_some_and(|k| k.to_ascii_lowercase().contains("bandcamp")));
            if is_bandcamp_playlist
                && (info.thumbnail.is_none()
                    || info.entries.iter().any(|e| {
                        e.thumbnail.is_none()
                            || e.duration.is_none()
                            || e.title == "未命名条目"
                            || e.title.trim().is_empty()
                    }))
            {
                enrich_bandcamp_playlist(&mut info, &normalized, exe, options).await;
            }
            if (looks_like_direct_media_url(trimmed) || info.extractor_key.as_deref() == Some("Generic"))
                && info.duration.is_none()
            {
                enrich_with_ffprobe(&mut info, trimmed, ytdlp_path, options, cancel).await;
            }
            if info.thumbnail.is_none() && looks_like_direct_media_url(trimmed) {
                info.thumbnail =
                    extract_first_frame_thumbnail(trimmed, info.duration, ytdlp_path, options, cancel).await;
            }
            if info.thumbnail.is_none() && is_bbc_extractor_or_url(info.extractor_key.as_deref(), &info.webpage_url) {
                let target = if info.webpage_url.is_empty() {
                    normalized.as_str()
                } else {
                    info.webpage_url.as_str()
                };
                info.thumbnail = fetch_bbc_og_thumbnail(target, options).await;
            }
            return Ok(info);
        }

        // If yt-dlp rejected or failed, check if it's a direct media link before giving up.
        if looks_like_direct_media_url(trimmed)
            && let Ok(mut direct) = probe_direct_http(trimmed, options).await
        {
            enrich_with_ffprobe(&mut direct, trimmed, ytdlp_path, options, cancel).await;
            if direct.thumbnail.is_none() {
                direct.thumbnail =
                    extract_first_frame_thumbnail(trimmed, direct.duration, ytdlp_path, options, cancel).await;
            }
            return Ok(direct);
        }

        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = format_ytdlp_stderr_error(&stderr, output.status.code());
        anyhow::bail!("{reason}");
    }

    if looks_like_direct_media_url(trimmed) {
        let mut direct = probe_direct_http(trimmed, options).await?;
        enrich_with_ffprobe(&mut direct, trimmed, ytdlp_path, options, cancel).await;
        if direct.thumbnail.is_none() {
            direct.thumbnail =
                extract_first_frame_thumbnail(trimmed, direct.duration, ytdlp_path, options, cancel).await;
        }
        return Ok(direct);
    }

    anyhow::bail!(
        "未检测到 yt-dlp.exe 内核。请前往【内核与环境】标签页一键下载官方 yt-dlp.exe，或输入直链媒体地址（如 .mp4/.mp3/.mkv）。"
    )
}

const GEO_RESTRICTED_PREFIX: &str = "受版权/地区限制，当前网络 IP 或所在地区无法观看";
const DRM_PROTECTED_PREFIX: &str =
    "受数字版权加密保护，无法直接下载（若该视频有其他未加密清晰度，可尝试更换格式后再试）";
const YOUTUBE_BOT_LOGIN_PREFIX: &str = "请先用 Firefox 登录 www.youtube.com 后再试";
const VIMEO_LOGIN_PREFIX: &str = "请先用 Firefox 登录 vimeo.com 后再试";
const INSTAGRAM_LOGIN_PREFIX: &str = "请先用 Firefox 登录 www.instagram.com 后再试";
const VIDEO_UNAVAILABLE_PREFIX: &str = "该视频已失效、被删除或设为私密，无法获取";

fn with_chinese_prefix(primary_err: &str, prefix: &str) -> String {
    if primary_err.starts_with(prefix) {
        primary_err.to_string()
    } else {
        format!("{prefix}\n{primary_err}")
    }
}

/// Prepend a concise Chinese explanation before known extractor/download error messages
/// (login prompts, DRM, geo/IP restrictions, unavailable/deleted/private videos) while keeping
/// the original error line intact underneath.
pub fn format_ytdlp_primary_error(primary_err: &str, context: &str) -> String {
    let lower = context.to_ascii_lowercase();

    if is_youtube_bot_check_error(context) {
        return with_chinese_prefix(primary_err, YOUTUBE_BOT_LOGIN_PREFIX);
    }

    if is_vimeo_login_required_error(context) {
        return with_chinese_prefix(primary_err, VIMEO_LOGIN_PREFIX);
    }

    if is_instagram_login_required_error(context) {
        return with_chinese_prefix(primary_err, INSTAGRAM_LOGIN_PREFIX);
    }

    if lower.contains("drm protected") {
        return with_chinese_prefix(primary_err, DRM_PROTECTED_PREFIX);
    }

    if lower.contains("this video may be deleted") {
        return with_chinese_prefix(primary_err, VIDEO_UNAVAILABLE_PREFIX);
    }

    let is_geo_or_ip_restricted = lower.contains("your ip address is blocked")
        || lower.contains("use a vpn or a proxy")
        || lower.contains("georestricted")
        || lower.contains("geo-restricted")
        || lower.contains("not available in your")
        || lower.contains("not made this video available in your")
        || lower.contains("blocked in your country")
        || lower.contains("blocked it in your country")
        || lower.contains("restrictions on copyright areas")
        || context.contains("地区无法观看")
        || context.contains("根据版权方要求");
    if is_geo_or_ip_restricted {
        return with_chinese_prefix(primary_err, GEO_RESTRICTED_PREFIX);
    }

    let is_video_unavailable = lower.contains("video unavailable")
        || lower.contains("this video is unavailable")
        || lower.contains("this video is not available")
        || lower.contains("this content isn't available")
        || lower.contains("this content is not available")
        || lower.contains("this video has been removed")
        || lower.contains("video has been removed")
        || lower.contains("this video is no longer available")
        || lower.contains("playlist is no longer available")
        || lower.contains("private video")
        || lower.contains("this video is private")
        || lower.contains("account associated with this video has been terminated");
    if is_video_unavailable {
        return with_chinese_prefix(primary_err, VIDEO_UNAVAILABLE_PREFIX);
    }

    primary_err.to_string()
}

fn format_ytdlp_stderr_error(stderr: &str, exit_code: Option<i32>) -> String {
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        return format!("无法解析该链接 (退出码 {exit_code:?})");
    }

    let primary_err = trimmed
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.starts_with("ERROR:"))
        .or_else(|| trimmed.lines().rev().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or(trimmed);

    format_ytdlp_primary_error(primary_err, trimmed)
}

pub fn is_valid_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if let Ok(parsed) = reqwest::Url::parse(trimmed) {
        matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
    } else {
        false
    }
}

fn check_known_non_media_url(raw: &str) -> anyhow::Result<()> {
    let Ok(parsed) = reqwest::Url::parse(raw.trim()) else {
        return Ok(());
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    let is_youtube = host == "youtube.com" || host.ends_with(".youtube.com");
    if is_youtube
        && (path == "/playables"
            || path.starts_with("/playables/")
            || path == "/premium"
            || path.starts_with("/premium/")
            || path == "/about"
            || path.starts_with("/about/"))
    {
        anyhow::bail!("该链接不是音视频页面（例如 YouTube Playables 小游戏或介绍页），无法下载");
    }
    Ok(())
}

/// Lightweight pre-check before enqueueing an unprobed URL: verifies it is a valid media link
/// and fetches its title + extractor without downloading or serializing full format lists.
#[allow(dead_code)]
pub async fn validate_media_url(
    url: &str,
    options: &DownloadOptions,
    ytdlp_path: Option<&Path>,
) -> anyhow::Result<(String, Option<String>, Option<String>, EngineKind)> {
    validate_media_url_cancellable(url, options, ytdlp_path, None).await
}

pub async fn validate_media_url_cancellable(
    url: &str,
    options: &DownloadOptions,
    ytdlp_path: Option<&Path>,
    cancel: Option<&CancellationToken>,
) -> anyhow::Result<(String, Option<String>, Option<String>, EngineKind)> {
    let trimmed = url.trim();
    if !is_valid_http_url(trimmed) {
        anyhow::bail!("请输入有效的 http:// 或 https:// 链接");
    }
    check_known_non_media_url(trimmed)?;

    if let Some(exe) = ytdlp_path {
        let normalized = normalize_url_for_ytdlp(trimmed);
        let mut args = vec![
            "--no-playlist".to_string(),
            "--simulate".to_string(),
            "--ignore-no-formats-error".to_string(),
            "--no-warnings".to_string(),
            "--encoding".to_string(),
            "utf-8".to_string(),
            "--print".to_string(),
            "%(title)s\t%(extractor_key)s\t%(thumbnail)s".to_string(),
        ];
        if let Some(browser) = options.cookie_browser.as_cli_value() {
            args.push("--cookies-from-browser".to_string());
            args.push(browser.to_string());
        }
        if !options.cookies_file.trim().is_empty() {
            args.push("--cookies".to_string());
            args.push(options.cookies_file.trim().to_string());
        }
        if !options.proxy.trim().is_empty() {
            args.push("--proxy".to_string());
            args.push(options.proxy.trim().to_string());
        }
        append_youtube_js_runtime_args(&mut args, &normalized, &[]);
        args.push(normalized);

        let mut cmd = Command::new(exe);
        configure_subprocess(&mut cmd);
        cmd.args(&args);

        let output = run_ytdlp_captured(cmd, Duration::from_secs(25), cancel).await?;
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Some(line) = stdout.lines().find(|l| !l.trim().is_empty()) {
                let mut parts = line.splitn(3, '\t');
                let raw_title = parts.next().unwrap_or("").trim();
                let raw_ext = parts.next().unwrap_or("").trim();
                let raw_thumb = parts.next().unwrap_or("").trim();
                let title = if raw_title.is_empty() || raw_title == "NA" {
                    trimmed.to_string()
                } else {
                    raw_title.to_string()
                };
                let extractor = (!raw_ext.is_empty() && raw_ext != "NA").then(|| raw_ext.to_string());
                let mut thumbnail = (!raw_thumb.is_empty()
                    && raw_thumb != "NA"
                    && (raw_thumb.starts_with("http://") || raw_thumb.starts_with("https://")))
                .then(|| raw_thumb.to_string());
                if thumbnail.is_none() && is_bbc_extractor_or_url(extractor.as_deref(), trimmed) {
                    thumbnail = fetch_bbc_og_thumbnail(trimmed, options).await;
                }
                return Ok((title, extractor, thumbnail, EngineKind::YtDlp));
            }
            anyhow::bail!("该链接不包含可下载的视频或音频资源");
        }

        if looks_like_direct_media_url(trimmed)
            && let Ok(direct) = probe_direct_http(trimmed, options).await
        {
            return Ok((
                direct.title,
                direct.extractor_key,
                direct.thumbnail,
                EngineKind::NativeHttp,
            ));
        }

        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = format_ytdlp_stderr_error(&stderr, output.status.code());
        anyhow::bail!("{reason}");
    }

    if looks_like_direct_media_url(trimmed) {
        let direct = probe_direct_http(trimmed, options).await?;
        return Ok((
            direct.title,
            direct.extractor_key,
            direct.thumbnail,
            EngineKind::NativeHttp,
        ));
    }

    anyhow::bail!("未检测到 yt-dlp.exe 内核，无法解析网页链接")
}

pub fn looks_like_direct_media_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let base = lower.split('?').next().unwrap_or(&lower);
    [
        ".mp4", ".mkv", ".webm", ".mov", ".m4v", ".avi", ".mp3", ".m4a", ".flac", ".wav", ".ogg", ".opus", ".aac",
        ".ts",
    ]
    .iter()
    .any(|ext| base.ends_with(ext))
}

async fn probe_direct_http(url: &str, options: &DownloadOptions) -> anyhow::Result<VideoInfo> {
    let mut builder = reqwest::Client::builder().user_agent("WinYtdlp/0.1 (Windows; Rust)");
    if !options.proxy.trim().is_empty() {
        builder = builder.proxy(reqwest::Proxy::all(options.proxy.trim())?);
    }
    let client = builder.build()?;
    let resp = client.head(url).send().await?.error_for_status()?;

    let content_type = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();

    if content_type.contains("text/html") {
        anyhow::bail!("该 URL 返回 HTML 页面，需要 yt-dlp 内核才能解析页面内嵌流");
    }

    let content_length = resp
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());

    let filename = resp
        .headers()
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(extract_filename_from_disposition)
        .unwrap_or_else(|| infer_filename_from_url(url));

    let ext = filename
        .rsplit('.')
        .next()
        .filter(|e| e.len() <= 6 && *e != filename)
        .unwrap_or("mp4")
        .to_ascii_lowercase();

    let is_audio = matches!(ext.as_str(), "mp3" | "flac" | "m4a" | "wav" | "ogg" | "opus" | "aac");

    let fmt = FormatInfo {
        format_id: "direct".to_string(),
        ext: ext.clone(),
        resolution: if is_audio {
            Some("audio only".to_string())
        } else {
            Some("直链原画".to_string())
        },
        width: None,
        height: None,
        fps: None,
        vcodec: if is_audio {
            Some("none".to_string())
        } else {
            Some(content_type.clone())
        },
        acodec: Some(content_type),
        abr: None,
        vbr: None,
        tbr: None,
        filesize: content_length,
        filesize_approx: None,
        dynamic_range: None,
        format_note: Some("Rust 原生 HTTP 直链".to_string()),
        language: None,
        protocol: Some("https".to_string()),
        url: Some(url.to_string()),
    };

    Ok(VideoInfo {
        id: "direct-http".to_string(),
        title: filename,
        uploader: Some("HTTP 直链服务器".to_string()),
        channel: None,
        duration: None,
        duration_string: None,
        view_count: None,
        like_count: None,
        upload_date: None,
        webpage_url: url.to_string(),
        extractor: Some("NativeHTTP".to_string()),
        extractor_key: Some("NativeHTTP".to_string()),
        thumbnail: None,
        description: Some("由 WinYtdlp Rust 原生异步 HTTP 引擎探测的直链资源。".to_string()),
        is_live: false,
        formats: vec![fmt],
        subtitles: BTreeMap::new(),
        automatic_captions: BTreeMap::new(),
        entries: Vec::new(),
        is_playlist: false,
        playlist_title: None,
        playlist_count: None,
        engine_hint: EngineKind::NativeHttp,
    })
}

fn extract_filename_from_disposition(header: &str) -> Option<String> {
    for part in header.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix("filename=") {
            let cleaned = val.trim_matches('"').trim_matches('\'').trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_string());
            }
        }
    }
    None
}

pub fn infer_filename_from_url(url: &str) -> String {
    let without_query = url.split('?').next().unwrap_or(url);
    let candidate = without_query
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("download.bin");
    crate::models::sanitize_windows_filename(candidate)
}

/// Remove stale extracted thumbnail cache files older than `max_age_days` from `%TEMP%\winy_thumbs`.
pub fn cleanup_stale_thumb_cache(max_age_days: u64) {
    let thumb_dir = std::env::temp_dir().join("winy_thumbs");
    let Ok(entries) = std::fs::read_dir(thumb_dir) else {
        return;
    };
    let max_age = Duration::from_secs(max_age_days.saturating_mul(86_400));
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && let Ok(meta) = entry.metadata()
            && let Ok(modified) = meta.modified()
            && now.duration_since(modified).is_ok_and(|age| age > max_age)
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn find_ffmpeg_tool(ytdlp_path: Option<&Path>, exe_name: &str, fallback_name: &str) -> std::path::PathBuf {
    if let Some(p) = ytdlp_path {
        let sibling = p.with_file_name(exe_name);
        if sibling.exists() {
            return sibling;
        }
    }
    let managed = managed_bin_dir().join(exe_name);
    if managed.exists() {
        return managed;
    }
    std::path::PathBuf::from(fallback_name)
}

async fn extract_first_frame_thumbnail(
    url: &str,
    duration: Option<f64>,
    ytdlp_path: Option<&Path>,
    options: &DownloadOptions,
    cancel: Option<&CancellationToken>,
) -> Option<String> {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut hasher);
    let thumb_dir = std::env::temp_dir().join("winy_thumbs");
    std::fs::create_dir_all(&thumb_dir).ok()?;
    let out_path = thumb_dir.join(format!("v3_{:016x}.jpg", hasher.finish()));

    if !out_path.exists() || std::fs::metadata(&out_path).ok().is_none_or(|m| m.len() == 0) {
        let ffmpeg = find_ffmpeg_tool(ytdlp_path, "ffmpeg.exe", "ffmpeg");
        let seek_sec = duration
            .map(|d| if d < 2.5 { (d * 0.3).max(0.0) } else { 2.0 })
            .unwrap_or(2.0);
        let seek_arg = format!("{seek_sec:.2}");

        let mut cmd = Command::new(ffmpeg);
        configure_subprocess(&mut cmd);
        cmd.args(["-y", "-v", "error"]);
        if !options.proxy.trim().is_empty() {
            cmd.args(["-http_proxy", options.proxy.trim()]);
        }
        cmd.args([
            "-ss",
            &seek_arg,
            "-i",
            url,
            "-frames:v",
            "1",
            "-vf",
            "scale=480:-1",
            "-q:v",
            "2",
        ])
        .arg(&out_path);

        let Ok(status) = run_subprocess_status_cancellable(cmd, std::time::Duration::from_secs(10), cancel).await
        else {
            return None;
        };
        if !status.success() {
            return None;
        }
    }

    if std::fs::metadata(&out_path).ok().is_some_and(|m| m.len() > 0) {
        Some(format!("file:///{}", out_path.to_string_lossy().replace('\\', "/")))
    } else {
        None
    }
}

fn parse_ffprobe_fps(rate: &str) -> Option<f64> {
    if let Some((num, den)) = rate.split_once('/') {
        let n: f64 = num.parse().ok()?;
        let d: f64 = den.parse().ok()?;
        if d > 0.0 && n > 0.0 {
            return Some((n / d * 100.0).round() / 100.0);
        }
    }
    rate.parse::<f64>().ok().filter(|v| *v > 0.0)
}

async fn enrich_with_ffprobe(
    info: &mut VideoInfo,
    url: &str,
    ytdlp_path: Option<&Path>,
    options: &DownloadOptions,
    cancel: Option<&CancellationToken>,
) {
    let ffprobe = find_ffmpeg_tool(ytdlp_path, "ffprobe.exe", "ffprobe");

    let mut cmd = Command::new(ffprobe);
    configure_subprocess(&mut cmd);
    cmd.args(["-v", "quiet", "-print_format", "json", "-show_format", "-show_streams"]);
    if !options.proxy.trim().is_empty() {
        cmd.args(["-http_proxy", options.proxy.trim()]);
    }
    cmd.arg(url);

    let Ok(output) = run_ytdlp_captured(cmd, std::time::Duration::from_secs(10), cancel).await else {
        return;
    };
    if !output.status.success() || output.stdout.is_empty() {
        return;
    }
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return;
    };

    let fmt_obj = val.get("format");
    if info.duration.is_none()
        && let Some(dur) = fmt_obj
            .and_then(|f| f.get("duration"))
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok())
    {
        info.duration = Some(dur);
    }

    let size_bytes = fmt_obj
        .and_then(|f| f.get("size"))
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<u64>().ok());
    let total_kbps = fmt_obj
        .and_then(|f| f.get("bit_rate"))
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .map(|b| b / 1000.0);

    let mut width = None;
    let mut height = None;
    let mut fps = None;
    let mut vcodec = None;
    let mut acodec = None;
    let mut vbr = None;
    let mut abr = None;

    if let Some(streams) = val.get("streams").and_then(|s| s.as_array()) {
        for st in streams {
            match st.get("codec_type").and_then(|v| v.as_str()) {
                Some("video") if vcodec.is_none() => {
                    vcodec = st.get("codec_name").and_then(|v| v.as_str()).map(|s| s.to_string());
                    width = st.get("width").and_then(|v| v.as_u64()).map(|n| n as u32);
                    height = st.get("height").and_then(|v| v.as_u64()).map(|n| n as u32);
                    fps = st
                        .get("avg_frame_rate")
                        .or_else(|| st.get("r_frame_rate"))
                        .and_then(|v| v.as_str())
                        .and_then(parse_ffprobe_fps);
                    vbr = st
                        .get("bit_rate")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<f64>().ok())
                        .map(|b| b / 1000.0);
                }
                Some("audio") if acodec.is_none() => {
                    acodec = st.get("codec_name").and_then(|v| v.as_str()).map(|s| s.to_string());
                    abr = st
                        .get("bit_rate")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<f64>().ok())
                        .map(|b| b / 1000.0);
                }
                _ => {}
            }
        }
    }

    if let Some(fmt) = info.formats.first_mut() {
        if fmt.width.is_none() {
            fmt.width = width;
        }
        if fmt.height.is_none() {
            fmt.height = height;
        }
        if fmt.resolution.is_none()
            && let (Some(w), Some(h)) = (fmt.width, fmt.height)
        {
            fmt.resolution = Some(format!("{w}x{h}"));
        }
        if fmt.fps.is_none() {
            fmt.fps = fps;
        }
        if fmt.vcodec.is_none() {
            fmt.vcodec = vcodec;
        }
        if fmt.acodec.is_none() {
            fmt.acodec = acodec;
        }
        if fmt.vbr.is_none() {
            fmt.vbr = vbr;
        }
        if fmt.abr.is_none() {
            fmt.abr = abr;
        }
        if fmt.tbr.is_none() {
            fmt.tbr = total_kbps;
        }
        if fmt.filesize.is_none() && fmt.filesize_approx.is_none() {
            fmt.filesize = size_bytes;
        }
    }
}

fn extract_bvid(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    for i in 0..bytes.len() {
        if raw[i..].starts_with("BV1") {
            let end = raw[i..]
                .find(|c: char| !c.is_ascii_alphanumeric())
                .map(|off| i + off)
                .unwrap_or(raw.len());
            if end - i >= 12 {
                return Some(raw[i..i + 12].to_string());
            }
        }
    }
    None
}

async fn fetch_bilibili_pagelist(bvid: &str, options: &DownloadOptions) -> Option<Vec<(usize, String, Option<f64>)>> {
    let mut builder = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .timeout(std::time::Duration::from_secs(8));
    if !options.proxy.trim().is_empty() {
        builder = builder.proxy(reqwest::Proxy::all(options.proxy.trim()).ok()?);
    }
    let client = builder.build().ok()?;
    let api_url = format!("https://api.bilibili.com/x/player/pagelist?bvid={bvid}");
    let resp = client
        .get(&api_url)
        .header(reqwest::header::REFERER, "https://www.bilibili.com/")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let json: serde_json::Value = resp.json().await.ok()?;
    let arr = json.get("data")?.as_array()?;
    let mut pages = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let page = item
            .get("page")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .unwrap_or(idx + 1);
        let part = item
            .get("part")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let duration = item.get("duration").and_then(|v| v.as_f64());
        if !part.is_empty() {
            pages.push((page, part, duration));
        }
    }
    Some(pages)
}

async fn fetch_bilibili_first_part(url: &str, ytdlp_exe: &Path, options: &DownloadOptions) -> Option<VideoInfo> {
    let mut first_opts = options.clone();
    first_opts.playlist_mode = crate::config::PlaylistMode::FullPlaylist;
    first_opts.playlist_items = "1".to_string();
    let mut args = build_probe_args(url, &first_opts);
    args.retain(|a| a != "--flat-playlist");

    let mut cmd = Command::new(ytdlp_exe);
    configure_subprocess(&mut cmd);
    cmd.args(&args);

    let output = run_ytdlp_captured(cmd, Duration::from_secs(20), None).await.ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    VideoInfo::from_ytdlp_json(&value, url).ok()
}

async fn enrich_bilibili_multipart(info: &mut VideoInfo, url: &str, ytdlp_exe: &Path, options: &DownloadOptions) {
    let bvid = extract_bvid(url).or_else(|| extract_bvid(&info.id));
    let pagelist_fut = async {
        match bvid.as_deref() {
            Some(bv) => fetch_bilibili_pagelist(bv, options).await,
            None => None,
        }
    };
    let first_part_fut = fetch_bilibili_first_part(url, ytdlp_exe, options);

    let (pages_opt, first_opt) = tokio::join!(pagelist_fut, first_part_fut);

    if let Some(pages) = pages_opt {
        for (page, part, duration) in pages {
            if let Some(entry) = info.entries.iter_mut().find(|e| e.index == page) {
                entry.title = part;
                if entry.duration.is_none() {
                    entry.duration = duration;
                }
            }
        }
    }

    if let Some(first) = first_opt {
        let thumb = first
            .thumbnail
            .or_else(|| first.entries.first().and_then(|e| e.thumbnail.clone()))
            .map(|t| {
                if let Some(rest) = t.strip_prefix("http://") {
                    format!("https://{rest}")
                } else {
                    t
                }
            });
        if info.thumbnail.is_none() {
            info.thumbnail = thumb.clone();
        }
        if info.uploader.is_none() {
            info.uploader = first.uploader;
        }
        if info.formats.is_empty() {
            info.formats = first.formats;
        }
        if let Some(first_entry) = first.entries.first()
            && let Some(target_entry) = info.entries.first_mut()
        {
            if target_entry.title == "未命名条目" && !first_entry.title.is_empty() {
                target_entry.title = first_entry.title.clone();
            }
            if target_entry.thumbnail.is_none() {
                target_entry.thumbnail = thumb;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct BilibiliBangumiEpisodeMeta {
    title: String,
    duration: Option<f64>,
    cover: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct BilibiliBangumiSeasonMeta {
    title: Option<String>,
    cover: Option<String>,
    uploader: Option<String>,
    episodes: HashMap<String, BilibiliBangumiEpisodeMeta>,
}

fn normalize_https_url(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        url.to_string()
    }
}

fn extract_digits_after_prefix(raw: &str, prefix: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let mut start = 0;
    while let Some(pos) = lower[start..].find(prefix) {
        let idx = start + pos;
        let prev_ok = idx == 0 || !lower.as_bytes()[idx - 1].is_ascii_alphanumeric();
        let after = idx + prefix.len();
        if prev_ok && after < lower.len() {
            let digits_len = lower[after..].bytes().take_while(|b| b.is_ascii_digit()).count();
            if digits_len > 0 {
                return Some(raw[after..after + digits_len].to_string());
            }
        }
        start = after;
    }
    None
}

fn extract_bilibili_bangumi_query(url: &str, info: &VideoInfo) -> Option<(&'static str, String)> {
    let info_id = info.id.trim();
    if !info_id.is_empty() && info_id.bytes().all(|b| b.is_ascii_digit()) {
        return Some(("season_id", info_id.to_string()));
    }
    if let Some(season_id) = extract_digits_after_prefix(url, "ss") {
        return Some(("season_id", season_id));
    }
    if let Some(ep_id) = extract_digits_after_prefix(url, "ep") {
        return Some(("ep_id", ep_id));
    }
    info.entries.iter().find_map(|entry| {
        let eid = entry.id.trim().strip_prefix("ep").unwrap_or(entry.id.trim());
        if !eid.is_empty() && eid.bytes().all(|b| b.is_ascii_digit()) {
            Some(("ep_id", eid.to_string()))
        } else {
            extract_digits_after_prefix(&entry.url, "ep").map(|id| ("ep_id", id))
        }
    })
}

fn collect_bilibili_bangumi_episodes(
    arr: &[serde_json::Value],
    episodes: &mut HashMap<String, BilibiliBangumiEpisodeMeta>,
) {
    for item in arr {
        let id = item
            .get("id")
            .or_else(|| item.get("ep_id"))
            .and_then(|v| {
                v.as_u64()
                    .map(|n| n.to_string())
                    .or_else(|| v.as_str().map(|s| s.trim().to_string()))
            })
            .filter(|s| !s.is_empty());
        let Some(ep_id) = id else {
            continue;
        };

        let short_title = item.get("title").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
        let long_title = item
            .get("long_title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let title = match (short_title.is_empty(), long_title.is_empty()) {
            (false, false) => format!("{short_title} {long_title}"),
            (false, true) => short_title.to_string(),
            (true, false) => long_title.to_string(),
            (true, true) => String::new(),
        };

        // PGC season API returns episode duration in milliseconds.
        let duration = item
            .get("duration")
            .and_then(|v| v.as_f64())
            .filter(|&ms| ms > 0.0)
            .map(|ms| ms / 1000.0);
        let cover = item
            .get("cover")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(normalize_https_url);

        episodes.insert(ep_id, BilibiliBangumiEpisodeMeta { title, duration, cover });
    }
}

fn parse_bilibili_bangumi_season_json(json: &serde_json::Value) -> Option<BilibiliBangumiSeasonMeta> {
    if json.get("code").and_then(|v| v.as_i64()).is_some_and(|c| c != 0) {
        return None;
    }
    let result = json.get("result")?.as_object()?;
    let title = result
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let cover = result
        .get("cover")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(normalize_https_url);
    let uploader = result
        .get("up_info")
        .and_then(|u| u.get("uname"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let mut episodes = HashMap::new();
    if let Some(arr) = result.get("episodes").and_then(|v| v.as_array()) {
        collect_bilibili_bangumi_episodes(arr, &mut episodes);
    }
    if let Some(sections) = result.get("section").and_then(|v| v.as_array()) {
        for section in sections {
            if let Some(arr) = section.get("episodes").and_then(|v| v.as_array()) {
                collect_bilibili_bangumi_episodes(arr, &mut episodes);
            }
        }
    }

    Some(BilibiliBangumiSeasonMeta {
        title,
        cover,
        uploader,
        episodes,
    })
}

fn apply_bilibili_bangumi_season_meta(info: &mut VideoInfo, meta: &BilibiliBangumiSeasonMeta) {
    if info.playlist_title.is_none() {
        info.playlist_title = meta.title.clone();
    }
    if info.uploader.is_none() {
        info.uploader = meta.uploader.clone();
    }
    for entry in &mut info.entries {
        let lookup_id = entry.id.trim().strip_prefix("ep").unwrap_or(entry.id.trim());
        let ep_opt = meta
            .episodes
            .get(lookup_id)
            .or_else(|| extract_digits_after_prefix(&entry.url, "ep").and_then(|id| meta.episodes.get(&id)));
        if let Some(ep) = ep_opt {
            if (entry.title == "未命名条目" || entry.title.trim().is_empty()) && !ep.title.is_empty() {
                entry.title = ep.title.clone();
            }
            if entry.duration.is_none() {
                entry.duration = ep.duration;
            }
            if entry.thumbnail.is_none() {
                entry.thumbnail = ep.cover.clone();
            }
        }
    }
    if info.thumbnail.is_none() {
        info.thumbnail = meta
            .cover
            .clone()
            .or_else(|| info.entries.iter().find_map(|e| e.thumbnail.clone()));
    }
}

async fn enrich_bilibili_bangumi_season(info: &mut VideoInfo, url: &str, options: &DownloadOptions) {
    let Some((param_name, id)) = extract_bilibili_bangumi_query(url, info) else {
        return;
    };
    let Some(client) = build_metadata_http_client(options) else {
        return;
    };
    let api_url = format!("https://api.bilibili.com/pgc/view/web/season?{param_name}={id}");
    let Ok(resp) = client
        .get(&api_url)
        .header(reqwest::header::REFERER, "https://www.bilibili.com/")
        .send()
        .await
    else {
        return;
    };
    let Ok(resp) = resp.error_for_status() else {
        return;
    };
    let Ok(json) = resp.json::<serde_json::Value>().await else {
        return;
    };
    if let Some(meta) = parse_bilibili_bangumi_season_json(&json) {
        apply_bilibili_bangumi_season_meta(info, &meta);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct VimeoFeedEntryMeta {
    thumbnail: Option<String>,
    duration: Option<f64>,
}

fn build_metadata_http_client(options: &DownloadOptions) -> Option<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .timeout(std::time::Duration::from_secs(8));
    if !options.proxy.trim().is_empty() {
        builder = builder.proxy(reqwest::Proxy::all(options.proxy.trim()).ok()?);
    }
    builder.build().ok()
}

fn vimeo_playlist_rss_url(url: &str) -> Option<String> {
    if !is_vimeo_url(url) {
        return None;
    }
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    let segments: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
    match segments.as_slice() {
        ["groups", group_id, ..] if !group_id.is_empty() => {
            Some(format!("https://vimeo.com/groups/{group_id}/videos/rss"))
        }
        ["channels", channel_slug, ..] if !channel_slug.is_empty() => {
            Some(format!("https://vimeo.com/channels/{channel_slug}/videos/rss"))
        }
        ["categories", cat_slug, ..] if !cat_slug.is_empty() => {
            Some(format!("https://vimeo.com/categories/{cat_slug}/videos/rss"))
        }
        [user_slug] | [user_slug, "videos", ..]
            if !user_slug.is_empty()
                && !user_slug.bytes().all(|b| b.is_ascii_digit())
                && !matches!(
                    user_slug.to_ascii_lowercase().as_str(),
                    "album"
                        | "showcase"
                        | "video"
                        | "videos"
                        | "watch"
                        | "search"
                        | "home"
                        | "groups"
                        | "channels"
                        | "categories"
                ) =>
        {
            Some(format!("https://vimeo.com/{user_slug}/videos/rss"))
        }
        _ => None,
    }
}

fn unescape_html_attr(raw: &str) -> String {
    raw.replace("&amp;", "&").trim().to_string()
}

fn parse_vimeo_rss_metadata(xml: &str) -> HashMap<String, VimeoFeedEntryMeta> {
    static ITEM_RE: OnceLock<regex::Regex> = OnceLock::new();
    static GUID_ID_RE: OnceLock<regex::Regex> = OnceLock::new();
    static LINK_ID_RE: OnceLock<regex::Regex> = OnceLock::new();
    static THUMB_RE: OnceLock<regex::Regex> = OnceLock::new();
    static DURATION_RE: OnceLock<regex::Regex> = OnceLock::new();

    let item_re = ITEM_RE.get_or_init(|| regex::Regex::new(r"(?s)<item\b[^>]*>(.*?)</item>").unwrap());
    let guid_id_re = GUID_ID_RE.get_or_init(|| regex::Regex::new(r":clip(\d+)<").unwrap());
    let link_id_re = LINK_ID_RE.get_or_init(|| regex::Regex::new(r"vimeo\.com/(?:[^<\s]*/)?(\d+)").unwrap());
    let thumb_re = THUMB_RE.get_or_init(|| regex::Regex::new(r#"<media:thumbnail\b[^>]*\burl="([^"]+)""#).unwrap());
    let duration_re =
        DURATION_RE.get_or_init(|| regex::Regex::new(r#"<media:content\b[^>]*\bduration="(\d+(?:\.\d+)?)""#).unwrap());

    let mut out = HashMap::new();
    for cap in item_re.captures_iter(xml) {
        let body = &cap[1];
        let id = guid_id_re
            .captures(body)
            .or_else(|| link_id_re.captures(body))
            .map(|c| c[1].to_string());
        let Some(vid) = id else {
            continue;
        };
        let thumbnail = thumb_re.captures(body).map(|c| unescape_html_attr(&c[1]));
        let duration = duration_re.captures(body).and_then(|c| c[1].parse::<f64>().ok());
        if thumbnail.is_some() || duration.is_some() {
            out.insert(vid, VimeoFeedEntryMeta { thumbnail, duration });
        }
    }
    out
}

fn is_bbc_extractor_or_url(extractor_key: Option<&str>, url: &str) -> bool {
    if extractor_key.is_some_and(|k| k.to_ascii_lowercase().starts_with("bbc")) {
        return true;
    }
    let lower = url.trim().to_ascii_lowercase();
    let Some(after_scheme) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")) else {
        return false;
    };
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    host == "bbc.com" || host.ends_with(".bbc.com") || host == "bbc.co.uk" || host.ends_with(".bbc.co.uk")
}

async fn fetch_bbc_og_thumbnail(url: &str, options: &DownloadOptions) -> Option<String> {
    let client = build_metadata_http_client(options)?;
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let html = resp.text().await.ok()?;
    extract_og_image_url(&html)
}

fn extract_og_image_url(html: &str) -> Option<String> {
    static OG_IMG_RE: OnceLock<regex::Regex> = OnceLock::new();
    let og_img_re = OG_IMG_RE.get_or_init(|| {
        regex::Regex::new(
            r#"(?is)<meta\b[^>]*\b(?:property|name)=["'](?:og:image|twitter:image)["'][^>]*\bcontent=["']([^"']+)["']"#,
        )
        .unwrap()
    });
    og_img_re
        .captures(html)
        .map(|c| unescape_html_attr(&c[1]))
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
}

fn parse_vimeo_html_thumbnails(html: &str) -> (HashMap<String, String>, Option<String>) {
    static CLIP_LI_RE: OnceLock<regex::Regex> = OnceLock::new();
    static SRCSET_2X_RE: OnceLock<regex::Regex> = OnceLock::new();
    static IMG_SRC_RE: OnceLock<regex::Regex> = OnceLock::new();

    let clip_li_re =
        CLIP_LI_RE.get_or_init(|| regex::Regex::new(r#"(?s)<li\b[^>]*\bid="clip_(\d+)"[^>]*>(.*?)</li>"#).unwrap());
    let srcset_2x_re = SRCSET_2X_RE.get_or_init(|| {
        regex::Regex::new(r#"\bsrcset="[^"]*?(https://i\.vimeocdn\.com/video/[^\s",]+)\s+2x"#).unwrap()
    });
    let img_src_re =
        IMG_SRC_RE.get_or_init(|| regex::Regex::new(r#"\bsrc="(https://i\.vimeocdn\.com/video/[^"]+)""#).unwrap());

    let mut by_id = HashMap::new();
    for cap in clip_li_re.captures_iter(html) {
        let vid = cap[1].to_string();
        let body = &cap[2];
        let thumb = srcset_2x_re
            .captures(body)
            .or_else(|| img_src_re.captures(body))
            .map(|c| unescape_html_attr(&c[1]));
        if let Some(url) = thumb {
            by_id.insert(vid, url);
        }
    }
    (by_id, extract_og_image_url(html))
}

fn extract_vimeo_entry_id(entry: &crate::models::PlaylistEntry) -> Option<String> {
    let trimmed_id = entry.id.trim();
    if !trimmed_id.is_empty() {
        return Some(trimmed_id.to_string());
    }
    entry
        .url
        .split(['/', '?', '#'])
        .rfind(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_string)
}

pub(crate) async fn fetch_single_video_thumbnail_via_ytdlp(
    entry_url: &str,
    ytdlp_exe: &Path,
    options: &DownloadOptions,
) -> Option<String> {
    let mut single_opts = options.clone();
    single_opts.playlist_mode = crate::config::PlaylistMode::SingleVideo;
    let mut args = build_probe_args(entry_url, &single_opts);
    args.retain(|a| a != "--flat-playlist");

    let mut cmd = Command::new(ytdlp_exe);
    configure_subprocess(&mut cmd);
    cmd.args(&args);

    let output = run_ytdlp_captured(cmd, Duration::from_secs(15), None).await.ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    VideoInfo::from_ytdlp_json(&value, entry_url).ok()?.thumbnail
}

async fn enrich_vimeo_playlist(info: &mut VideoInfo, url: &str, ytdlp_exe: &Path, options: &DownloadOptions) {
    if let Some(client) = build_metadata_http_client(options) {
        if let Some(rss_url) = vimeo_playlist_rss_url(url)
            && let Ok(resp) = client.get(&rss_url).send().await
            && let Ok(ok_resp) = resp.error_for_status()
            && let Ok(xml) = ok_resp.text().await
        {
            let rss_meta = parse_vimeo_rss_metadata(&xml);
            for entry in &mut info.entries {
                if let Some(vid) = extract_vimeo_entry_id(entry)
                    && let Some(meta) = rss_meta.get(&vid)
                {
                    if entry.thumbnail.is_none() {
                        entry.thumbnail = meta.thumbnail.clone();
                    }
                    if entry.duration.is_none() {
                        entry.duration = meta.duration;
                    }
                }
            }
        }

        if (info.thumbnail.is_none() || info.entries.iter().any(|e| e.thumbnail.is_none()))
            && let Ok(resp) = client.get(url).send().await
            && let Ok(ok_resp) = resp.error_for_status()
            && let Ok(html) = ok_resp.text().await
        {
            let (html_thumbs, og_thumb) = parse_vimeo_html_thumbnails(&html);
            for entry in &mut info.entries {
                if entry.thumbnail.is_none()
                    && let Some(vid) = extract_vimeo_entry_id(entry)
                    && let Some(thumb) = html_thumbs.get(&vid)
                {
                    entry.thumbnail = Some(thumb.clone());
                }
            }
            if info.thumbnail.is_none() {
                info.thumbnail = info.entries.iter().find_map(|e| e.thumbnail.clone()).or(og_thumb);
            }
        }
    }

    if info.thumbnail.is_none() {
        info.thumbnail = info.entries.iter().find_map(|e| e.thumbnail.clone());
    }

    // Fallback for cookie-gated/showcase Vimeo playlists where unauthenticated HTTP returned no thumbnails:
    // probe only the first entry so the playlist card still receives a cover quickly.
    if info.thumbnail.is_none()
        && let Some(first_entry) = info.entries.first_mut()
        && let Some(thumb) = fetch_single_video_thumbnail_via_ytdlp(&first_entry.url, ytdlp_exe, options).await
    {
        if first_entry.thumbnail.is_none() {
            first_entry.thumbnail = Some(thumb.clone());
        }
        info.thumbnail = Some(thumb);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct DailymotionVideoMeta {
    title: Option<String>,
    duration: Option<f64>,
    thumbnail: Option<String>,
    uploader: Option<String>,
}

fn extract_dailymotion_playlist_id(url: &str, info_id: &str) -> Option<String> {
    let trimmed_id = info_id.trim();
    if !trimmed_id.is_empty() && trimmed_id != "unknown" {
        return Some(trimmed_id.to_string());
    }
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    let segments: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
    if let ["playlist", seg, ..] = segments.as_slice() {
        let id = seg.split('_').next().unwrap_or("").trim();
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    None
}

fn non_empty_json_str(obj: &serde_json::Value, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_dailymotion_playlist_info(json: &serde_json::Value) -> (Option<String>, Option<String>, Option<String>) {
    let title = non_empty_json_str(json, "name");
    let thumbnail = non_empty_json_str(json, "thumbnail_720_url")
        .or_else(|| non_empty_json_str(json, "thumbnail_large_url"))
        .or_else(|| non_empty_json_str(json, "thumbnail_240_url"));
    let uploader = non_empty_json_str(json, "owner.screenname");
    (title, thumbnail, uploader)
}

fn parse_dailymotion_playlist_videos(json: &serde_json::Value) -> (HashMap<String, DailymotionVideoMeta>, bool) {
    let has_more = json.get("has_more").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut out = HashMap::new();
    let Some(list) = json.get("list").and_then(|v| v.as_array()) else {
        return (out, false);
    };
    for item in list {
        let Some(vid) = non_empty_json_str(item, "id") else {
            continue;
        };
        let meta = DailymotionVideoMeta {
            title: non_empty_json_str(item, "title"),
            duration: item.get("duration").and_then(|v| v.as_f64()),
            thumbnail: non_empty_json_str(item, "thumbnail_720_url")
                .or_else(|| non_empty_json_str(item, "thumbnail_large_url"))
                .or_else(|| non_empty_json_str(item, "thumbnail_240_url")),
            uploader: non_empty_json_str(item, "owner.screenname"),
        };
        out.insert(vid, meta);
    }
    (out, has_more)
}

fn apply_dailymotion_video_meta(
    entries: &mut [crate::models::PlaylistEntry],
    meta_map: &HashMap<String, DailymotionVideoMeta>,
) {
    for entry in entries {
        let vid = if !entry.id.trim().is_empty() {
            entry.id.trim()
        } else {
            entry
                .url
                .rsplit('/')
                .next()
                .and_then(|s| s.split(['?', '#']).next())
                .unwrap_or("")
        };
        let Some(meta) = meta_map.get(vid) else {
            continue;
        };
        if (entry.title == "未命名条目" || entry.title.trim().is_empty())
            && let Some(title) = &meta.title
        {
            entry.title = title.clone();
        }
        if entry.thumbnail.is_none() {
            entry.thumbnail = meta.thumbnail.clone();
        }
        if entry.duration.is_none() {
            entry.duration = meta.duration;
        }
        if entry.uploader.is_none() {
            entry.uploader = meta.uploader.clone();
        }
    }
}

fn dailymotion_playlist_videos_url(playlist_id: &str, page: u32) -> String {
    format!(
        "https://api.dailymotion.com/playlist/{playlist_id}/videos\
         ?fields=id,title,duration,thumbnail_240_url,thumbnail_720_url,owner.screenname\
         &limit=100&page={page}&family_filter=false"
    )
}

async fn fetch_dailymotion_json(client: &reqwest::Client, url: &str) -> Option<serde_json::Value> {
    let resp = client.get(url).send().await.ok()?.error_for_status().ok()?;
    resp.json::<serde_json::Value>().await.ok()
}

async fn enrich_dailymotion_playlist(info: &mut VideoInfo, url: &str, ytdlp_exe: &Path, options: &DownloadOptions) {
    if let Some(playlist_id) = extract_dailymotion_playlist_id(url, &info.id)
        && let Some(client) = build_metadata_http_client(options)
    {
        let info_url = format!(
            "https://api.dailymotion.com/playlist/{playlist_id}?fields=id,name,thumbnail_large_url,thumbnail_720_url,owner.screenname"
        );
        let page1_url = dailymotion_playlist_videos_url(&playlist_id, 1);
        let (pl_json_opt, page1_json_opt) = tokio::join!(
            fetch_dailymotion_json(&client, &info_url),
            fetch_dailymotion_json(&client, &page1_url)
        );

        if let Some(pl_json) = pl_json_opt {
            let (pl_title, pl_thumb, pl_uploader) = parse_dailymotion_playlist_info(&pl_json);
            if let Some(name) = pl_title {
                if info.playlist_title.is_none() {
                    info.playlist_title = Some(name.clone());
                }
                if info.title == url || info.title == info.webpage_url || info.title.trim().is_empty() {
                    info.title = name;
                }
            }
            if info.thumbnail.is_none() {
                info.thumbnail = pl_thumb;
            }
            if info.uploader.is_none() {
                info.uploader = pl_uploader;
            }
        }

        let mut has_more = false;
        if let Some(page1_json) = page1_json_opt {
            let (meta_map, more) = parse_dailymotion_playlist_videos(&page1_json);
            apply_dailymotion_video_meta(&mut info.entries, &meta_map);
            has_more = more;
        }

        let mut page = 2u32;
        while has_more
            && page <= 20
            && info
                .entries
                .iter()
                .any(|e| e.title == "未命名条目" || e.thumbnail.is_none())
        {
            let page_url = dailymotion_playlist_videos_url(&playlist_id, page);
            let Some(page_json) = fetch_dailymotion_json(&client, &page_url).await else {
                break;
            };
            let (meta_map, more) = parse_dailymotion_playlist_videos(&page_json);
            if meta_map.is_empty() {
                break;
            }
            apply_dailymotion_video_meta(&mut info.entries, &meta_map);
            has_more = more;
            page += 1;
        }

        let missing_ids: Vec<&str> = info
            .entries
            .iter()
            .filter(|e| e.title == "未命名条目" && !e.id.trim().is_empty())
            .map(|e| e.id.trim())
            .take(50)
            .collect();
        if !missing_ids.is_empty() {
            let batch_url = format!(
                "https://api.dailymotion.com/videos\
                 ?ids={}&fields=id,title,duration,thumbnail_240_url,thumbnail_720_url,owner.screenname\
                 &family_filter=false",
                missing_ids.join(",")
            );
            if let Some(batch_json) = fetch_dailymotion_json(&client, &batch_url).await {
                let (meta_map, _) = parse_dailymotion_playlist_videos(&batch_json);
                apply_dailymotion_video_meta(&mut info.entries, &meta_map);
            }
        }
    }

    if info.thumbnail.is_none() {
        info.thumbnail = info.entries.iter().find_map(|e| e.thumbnail.clone());
    }

    if info.thumbnail.is_none()
        && let Some(first_entry) = info.entries.first_mut()
        && let Some(thumb) = fetch_single_video_thumbnail_via_ytdlp(&first_entry.url, ytdlp_exe, options).await
    {
        if first_entry.thumbnail.is_none() {
            first_entry.thumbnail = Some(thumb.clone());
        }
        info.thumbnail = Some(thumb);
    }
}

fn pick_ted_image_url(image_set: Option<&serde_json::Value>) -> Option<String> {
    let items = image_set?.as_array()?;
    let preferred_ratios = ["16x9", "400x209", "4x3", "1x1"];
    for ratio in preferred_ratios {
        if let Some(url) = items.iter().find_map(|item| {
            let r = item.get("aspectRatioName")?.as_str()?;
            if r == ratio {
                item.get("url")?.as_str().map(|s| s.to_string())
            } else {
                None
            }
        }) {
            return Some(url);
        }
    }
    items
        .iter()
        .find_map(|item| item.get("url")?.as_str().map(|s| s.to_string()))
}

fn apply_ted_playlist_html(info: &mut VideoInfo, html: &str) {
    let Some(marker_pos) = html.find("__NEXT_DATA__") else {
        return;
    };
    let after_marker = &html[marker_pos..];
    let Some(gt_offset) = after_marker.find('>') else {
        return;
    };
    let json_start = &after_marker[gt_offset + 1..];
    let Some(script_end) = json_start.find("</script>") else {
        return;
    };
    let json_str = json_start[..script_end].trim();
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return;
    };
    let Some(playlist) = root.pointer("/props/pageProps/playlist") else {
        return;
    };

    if info.thumbnail.is_none() {
        info.thumbnail = pick_ted_image_url(playlist.get("primaryImageSet"));
    }

    let Some(nodes) = playlist.pointer("/videos/nodes").and_then(|v| v.as_array()) else {
        return;
    };

    let mut by_slug: HashMap<String, &serde_json::Value> = HashMap::new();
    for node in nodes {
        if let Some(slug) = node.get("slug").and_then(|v| v.as_str()) {
            by_slug.insert(slug.trim().to_string(), node);
        }
    }

    let entries_len = info.entries.len();
    for (idx, entry) in info.entries.iter_mut().enumerate() {
        let slug = entry
            .url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .split('?')
            .next()
            .unwrap_or("");
        let node = by_slug
            .get(slug)
            .copied()
            .or_else(|| (nodes.len() == entries_len).then(|| &nodes[idx]));
        let Some(node) = node else {
            continue;
        };

        if entry.id.trim().is_empty()
            && let Some(id) = node.get("id").and_then(|v| v.as_str())
        {
            entry.id = id.to_string();
        }
        if (entry.title.trim().is_empty() || entry.title == "未命名条目")
            && let Some(title) = node.get("title").and_then(|v| v.as_str())
        {
            let trimmed = title.trim();
            if !trimmed.is_empty() {
                entry.title = trimmed.to_string();
            }
        }
        if entry.duration.is_none() {
            entry.duration = node.get("duration").and_then(|v| v.as_f64());
        }
        if entry.uploader.is_none()
            && let Some(presenter) = node.get("presenterDisplayName").and_then(|v| v.as_str())
        {
            let trimmed = presenter.trim();
            if !trimmed.is_empty() {
                entry.uploader = Some(trimmed.to_string());
            }
        }
        if entry.thumbnail.is_none() {
            entry.thumbnail = pick_ted_image_url(node.get("primaryImageSet"));
        }
    }

    if info.thumbnail.is_none() {
        info.thumbnail = info.entries.iter().find_map(|e| e.thumbnail.clone());
    }
}

async fn enrich_ted_playlist(info: &mut VideoInfo, url: &str, options: &DownloadOptions) {
    let Some(client) = build_metadata_http_client(options) else {
        return;
    };
    let Ok(resp) = client.get(url).send().await else {
        return;
    };
    let Ok(ok_resp) = resp.error_for_status() else {
        return;
    };
    let Ok(html) = ok_resp.text().await else {
        return;
    };
    apply_ted_playlist_html(info, &html);
}

fn soundcloud_slug_to_title(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if lower.contains("api.soundcloud.com/") || lower.contains("api-v2.soundcloud.com/") {
        return None;
    }
    let path = url.split(['?', '#']).next()?.trim_end_matches('/');
    let slug = path.rsplit('/').next()?.trim();
    if slug.is_empty() || slug.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let cleaned = slug
        .replace(['-', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() { None } else { Some(cleaned) }
}

type SoundcloudTrackMeta = (Option<String>, Option<f64>, Option<String>);

fn collect_soundcloud_track_meta(tracks: &[serde_json::Value], out: &mut HashMap<String, SoundcloudTrackMeta>) {
    for track in tracks {
        let id = match track.get("id") {
            Some(v) if v.is_u64() => v.as_u64().map(|n| n.to_string()),
            Some(v) if v.is_i64() => v.as_i64().map(|n| n.to_string()),
            Some(v) => v.as_str().map(str::to_string),
            None => None,
        };
        let Some(id) = id else {
            continue;
        };
        let title = track
            .get("title")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let duration = track
            .get("duration")
            .and_then(|v| v.as_f64())
            .filter(|d| *d > 0.0)
            .map(|ms| ms / 1000.0);
        let artwork = track
            .get("artwork_url")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"));
        if title.is_some() || duration.is_some() || artwork.is_some() {
            out.insert(id, (title, duration, artwork));
        }
    }
}

fn apply_soundcloud_tracks_meta(info: &mut VideoInfo, by_id: &HashMap<String, SoundcloudTrackMeta>) {
    for entry in &mut info.entries {
        if let Some((title, duration, artwork)) = by_id.get(entry.id.trim()) {
            if (entry.title == "未命名条目" || entry.title.trim().is_empty())
                && let Some(t) = title
            {
                entry.title = t.clone();
            }
            if entry.duration.is_none() {
                entry.duration = *duration;
            }
            if entry.thumbnail.is_none() {
                entry.thumbnail = artwork.clone();
            }
        }
    }
}

fn apply_soundcloud_playlist_html(info: &mut VideoInfo, html: &str) {
    if info.thumbnail.is_none() {
        info.thumbnail = extract_og_image_url(html);
    }

    static SC_HYDRATION_RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = SC_HYDRATION_RE
        .get_or_init(|| regex::Regex::new(r#"(?s)__sc_hydration\s*=\s*(\[.*?\]);\s*</script>"#).unwrap());
    if let Some(cap) = re.captures(html)
        && let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(&cap[1])
    {
        let mut by_id = HashMap::new();
        for item in &items {
            if item.get("hydratable").and_then(|v| v.as_str()) != Some("playlist") {
                continue;
            }
            if let Some(tracks) = item.pointer("/data/tracks").and_then(|v| v.as_array()) {
                collect_soundcloud_track_meta(tracks, &mut by_id);
            }
        }
        apply_soundcloud_tracks_meta(info, &by_id);
    }
}

async fn resolve_soundcloud_client_id(client: &reqwest::Client, html: &str) -> Option<String> {
    static CACHED_CLIENT_ID: OnceLock<tokio::sync::RwLock<Option<String>>> = OnceLock::new();
    let cache = CACHED_CLIENT_ID.get_or_init(|| tokio::sync::RwLock::new(None));
    if let Some(cached) = cache.read().await.clone() {
        return Some(cached);
    }

    static SCRIPT_RE: OnceLock<regex::Regex> = OnceLock::new();
    static CLIENT_ID_RE: OnceLock<regex::Regex> = OnceLock::new();
    let script_re =
        SCRIPT_RE.get_or_init(|| regex::Regex::new(r#"https://a-v2\.sndcdn\.com/assets/[^"'\s]+\.js"#).unwrap());
    let cid_re = CLIENT_ID_RE.get_or_init(|| regex::Regex::new(r#"client_id:"([a-zA-Z0-9]{32})""#).unwrap());

    let scripts: Vec<&str> = script_re.find_iter(html).map(|m| m.as_str()).collect();
    for script_url in scripts.into_iter().rev() {
        let Ok(resp) = client.get(script_url).send().await else {
            continue;
        };
        let Ok(ok_resp) = resp.error_for_status() else {
            continue;
        };
        let Ok(js) = ok_resp.text().await else {
            continue;
        };
        if let Some(cap) = cid_re.captures(&js) {
            let cid = cap[1].to_string();
            *cache.write().await = Some(cid.clone());
            return Some(cid);
        }
    }
    None
}

async fn fetch_soundcloud_tracks_batch(
    client: &reqwest::Client,
    client_id: &str,
    ids: &[String],
) -> HashMap<String, SoundcloudTrackMeta> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(50) {
        let joined = chunk.join(",");
        let Ok(resp) = client
            .get("https://api-v2.soundcloud.com/tracks")
            .query(&[("ids", joined.as_str()), ("client_id", client_id)])
            .send()
            .await
        else {
            continue;
        };
        let Ok(ok_resp) = resp.error_for_status() else {
            continue;
        };
        let Ok(tracks) = ok_resp.json::<Vec<serde_json::Value>>().await else {
            continue;
        };
        collect_soundcloud_track_meta(&tracks, &mut out);
    }
    out
}

async fn is_image_url_dead(client: &reqwest::Client, url: &str) -> bool {
    match client.head(url).send().await {
        Ok(resp) => {
            let status = resp.status();
            (status.is_client_error() && status != reqwest::StatusCode::METHOD_NOT_ALLOWED) || status.is_server_error()
        }
        Err(_) => false,
    }
}

/// Populate `info.thumbnail` and missing entry titles/durations/artwork for SoundCloud
/// user/set playlists whose `--flat-playlist` output omits cover artwork or per-track metadata.
async fn enrich_soundcloud_playlist(info: &mut VideoInfo, url: &str, ytdlp_exe: &Path, options: &DownloadOptions) {
    let client = build_metadata_http_client(options);
    if let Some(ref client) = client
        && let Ok(resp) = client.get(url).send().await
        && let Ok(ok_resp) = resp.error_for_status()
        && let Ok(html) = ok_resp.text().await
    {
        apply_soundcloud_playlist_html(info, &html);

        let missing_ids: Vec<String> = info
            .entries
            .iter()
            .filter(|e| {
                !e.id.trim().is_empty()
                    && (e.title == "未命名条目"
                        || e.title.trim().is_empty()
                        || e.duration.is_none()
                        || e.thumbnail.is_none())
            })
            .map(|e| e.id.trim().to_string())
            .collect();
        if !missing_ids.is_empty()
            && let Some(cid) = resolve_soundcloud_client_id(client, &html).await
        {
            let batch_meta = fetch_soundcloud_tracks_batch(client, &cid, &missing_ids).await;
            apply_soundcloud_tracks_meta(info, &batch_meta);
        }

        if let Some(ref thumb) = info.thumbnail
            && is_image_url_dead(client, thumb).await
        {
            info.thumbnail = None;
        }
    }

    for entry in &mut info.entries {
        if (entry.title == "未命名条目" || entry.title.trim().is_empty())
            && let Some(slug_title) = soundcloud_slug_to_title(&entry.url)
        {
            entry.title = slug_title;
        }
    }

    if info.thumbnail.is_none()
        && let Some(entry_thumb) = info.entries.iter().find_map(|e| e.thumbnail.clone())
    {
        let dead = if let Some(ref client) = client {
            is_image_url_dead(client, &entry_thumb).await
        } else {
            false
        };
        if !dead {
            info.thumbnail = Some(entry_thumb);
        }
    }

    if info.thumbnail.is_none()
        && let Some(first) = info.entries.first_mut()
        && !first.url.trim().is_empty()
        && let Some(thumb) = fetch_single_video_thumbnail_via_ytdlp(&first.url, ytdlp_exe, options).await
    {
        let dead = if let Some(ref client) = client {
            is_image_url_dead(client, &thumb).await
        } else {
            false
        };
        if !dead {
            info.thumbnail = Some(thumb.clone());
            if first.thumbnail.is_none() {
                first.thumbnail = Some(thumb);
            }
        }
    }
}

fn unescape_html_entities(raw: &str) -> String {
    raw.replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn apply_bandcamp_playlist_html(info: &mut VideoInfo, html: &str) {
    if info.thumbnail.is_none() {
        info.thumbnail = extract_og_image_url(html);
    }

    static TRALBUM_RE: OnceLock<regex::Regex> = OnceLock::new();
    let tralbum_re = TRALBUM_RE.get_or_init(|| regex::Regex::new(r#"(?is)\bdata-tralbum=["']([^"']+)["']"#).unwrap());
    let mut is_album_page = info
        .extractor_key
        .as_deref()
        .is_some_and(|k| k.eq_ignore_ascii_case("BandcampAlbum"));

    if let Some(cap) = tralbum_re.captures(html) {
        let decoded = unescape_html_entities(&cap[1]);
        if let Ok(tralbum) = serde_json::from_str::<serde_json::Value>(&decoded) {
            if info.thumbnail.is_none()
                && let Some(art_id) = tralbum.get("art_id").and_then(|v| v.as_u64())
            {
                info.thumbnail = Some(format!("https://f4.bcbits.com/img/a{art_id:010}_5.jpg"));
            }
            if info.uploader.is_none()
                && let Some(artist) = tralbum
                    .get("artist")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            {
                info.uploader = Some(artist.to_string());
            }
            if let Some(tracks) = tralbum.get("trackinfo").and_then(|v| v.as_array()) {
                is_album_page = true;
                let mut by_id: HashMap<String, (Option<String>, Option<f64>)> = HashMap::new();
                for track in tracks {
                    let id = track
                        .get("track_id")
                        .or_else(|| track.get("id"))
                        .and_then(|v| v.as_u64())
                        .map(|n| n.to_string());
                    let Some(id) = id else {
                        continue;
                    };
                    let title = track
                        .get("title")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let duration = track.get("duration").and_then(|v| v.as_f64()).filter(|&d| d > 0.0);
                    by_id.insert(id, (title, duration));
                }
                for entry in &mut info.entries {
                    if let Some((title, duration)) = by_id.get(entry.id.trim()) {
                        if (entry.title == "未命名条目" || entry.title.trim().is_empty())
                            && let Some(t) = title
                        {
                            entry.title = t.clone();
                        }
                        if entry.duration.is_none() {
                            entry.duration = *duration;
                        }
                    }
                }
            }
        }
    }

    if is_album_page && let Some(ref album_thumb) = info.thumbnail {
        for entry in &mut info.entries {
            if entry.thumbnail.is_none() {
                entry.thumbnail = Some(album_thumb.clone());
            }
        }
    }
}

/// Populate `info.thumbnail`, track durations, and album artwork for Bandcamp
/// album/artist playlists whose `--flat-playlist` output omits cover artwork.
async fn enrich_bandcamp_playlist(info: &mut VideoInfo, url: &str, ytdlp_exe: &Path, options: &DownloadOptions) {
    let client = build_metadata_http_client(options);
    if let Some(ref client) = client
        && let Ok(resp) = client.get(url).send().await
        && let Ok(ok_resp) = resp.error_for_status()
        && let Ok(html) = ok_resp.text().await
    {
        apply_bandcamp_playlist_html(info, &html);

        if let Some(thumb) = info.thumbnail.clone()
            && is_image_url_dead(client, &thumb).await
        {
            info.thumbnail = None;
            for entry in &mut info.entries {
                if entry.thumbnail.as_deref() == Some(thumb.as_str()) {
                    entry.thumbnail = None;
                }
            }
        }
    }

    if info.thumbnail.is_none()
        && let Some(entry_thumb) = info.entries.iter().find_map(|e| e.thumbnail.clone())
    {
        let dead = if let Some(ref client) = client {
            is_image_url_dead(client, &entry_thumb).await
        } else {
            false
        };
        if !dead {
            info.thumbnail = Some(entry_thumb);
        }
    }

    if info.thumbnail.is_none()
        && let Some(first) = info.entries.first_mut()
        && !first.url.trim().is_empty()
        && let Some(thumb) = fetch_single_video_thumbnail_via_ytdlp(&first.url, ytdlp_exe, options).await
    {
        let dead = if let Some(ref client) = client {
            is_image_url_dead(client, &thumb).await
        } else {
            false
        };
        if !dead {
            info.thumbnail = Some(thumb.clone());
            if first.thumbnail.is_none() {
                first.thumbnail = Some(thumb);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_youtube_non_media_paths_and_allows_videos() {
        assert!(
            check_known_non_media_url("https://www.youtube.com/playables/UgkxuGW863fNuFOCutERJCiMa9n3ttKaiTCt")
                .is_err()
        );
        assert!(check_known_non_media_url("https://m.youtube.com/premium").is_err());
        assert!(check_known_non_media_url("https://www.youtube.com/watch?v=SndrafEEL8Q").is_ok());
        assert!(check_known_non_media_url("https://youtu.be/SndrafEEL8Q").is_ok());
    }

    #[test]
    fn extracts_bvid_from_bilibili_urls() {
        assert_eq!(
            extract_bvid("https://m.bilibili.com/video/BV1bK411W797?p=2"),
            Some("BV1bK411W797".to_string())
        );
        assert_eq!(
            extract_bvid("https://www.bilibili.com/video/BV1bK411W797"),
            Some("BV1bK411W797".to_string())
        );
        assert_eq!(extract_bvid("https://www.youtube.com/watch?v=123"), None);
    }

    #[test]
    fn formats_geo_restricted_stderr_with_clear_chinese_reason() {
        let stderr = "\
ERROR: [BiliBiliBangumi] ep267851: This video is not available in your area.\n\
You might want to use a VPN or a proxy server (with --proxy) to workaround.\n";
        let formatted = format_ytdlp_stderr_error(stderr, Some(1));
        assert!(formatted.contains("受版权/地区限制"));
        assert!(formatted.contains("ERROR: [BiliBiliBangumi] ep267851"));
        assert!(!formatted.starts_with("You might want"));
    }

    #[test]
    fn formats_drm_protected_error_with_clear_chinese_reason() {
        let drm_err = "ERROR: This format is DRM protected; Try selecting another format with --format or add --check-formats to automatically fallback to the next best format";
        let formatted_line = format_ytdlp_primary_error(drm_err, drm_err);
        assert!(formatted_line.starts_with("受数字版权加密保护，无法直接下载"));
        assert!(formatted_line.ends_with(drm_err));
        assert_eq!(formatted_line.lines().count(), 2);

        let stderr = format!("[hlsnative] Downloading m3u8 manifest\n{drm_err}\n");
        let formatted_stderr = format_ytdlp_stderr_error(&stderr, Some(1));
        assert_eq!(formatted_stderr, formatted_line);

        let unrelated = "ERROR: HTTP Error 404: Not Found";
        assert_eq!(format_ytdlp_primary_error(unrelated, unrelated), unrelated);
    }

    #[test]
    fn formats_geo_ip_block_and_unavailable_errors_concisely_across_sites() {
        let tiktok_ip_err = "ERROR: [TikTok] 7206382937372134662: Your IP address is blocked from accessing this post";
        let yt_geo =
            "ERROR: [youtube] abc: Video unavailable. The uploader has not made this video available in your country.";
        for raw in [tiktok_ip_err, yt_geo] {
            let formatted = format_ytdlp_stderr_error(raw, Some(1));
            assert_eq!(formatted, format!("{GEO_RESTRICTED_PREFIX}\n{raw}"));
            assert!(!formatted.contains("yt-dlp"));
        }

        let yt_unavail = "ERROR: [youtube] 00000000000: This video is unavailable";
        let yt_removed = "ERROR: [youtube] abc: Video unavailable. This video has been removed by the uploader";
        let yt_private = "ERROR: [youtube] abc: Video unavailable. This video is private";
        let bili_deleted = "ERROR: [BiliBili] BV1xx411c7mD: This video may be deleted or geo-restricted. You might want to try a VPN or a proxy server (with --proxy)";
        for raw in [yt_unavail, yt_removed, yt_private, bili_deleted] {
            let formatted = format_ytdlp_stderr_error(raw, Some(1));
            assert_eq!(formatted, format!("{VIDEO_UNAVAILABLE_PREFIX}\n{raw}"));
            assert!(!formatted.contains("yt-dlp"));
        }
    }

    #[test]
    fn formats_vimeo_and_youtube_login_errors_with_chinese_prefix_line() {
        let vimeo_err = "ERROR: [vimeo] 1237618682: The web client only works when logged-in. Use --cookies, --cookies-from-browser, --username and --password, --netrc-cmd, or --netrc (vimeo) to provide account credentials.";
        let formatted_vimeo = format_ytdlp_stderr_error(vimeo_err, Some(1));
        assert_eq!(
            formatted_vimeo,
            format!("请先用 Firefox 登录 vimeo.com 后再试\n{vimeo_err}")
        );
        // Must remain eligible for Firefox auto-retry even after formatting.
        assert!(crate::command_builder::can_auto_retry_with_firefox_cookies(
            "https://vimeo.com/1237618682",
            &formatted_vimeo,
            &DownloadOptions::default(),
        ));

        let yt_err = "ERROR: [youtube] abc: Sign in to confirm you're not a bot.";
        let formatted_yt = format_ytdlp_stderr_error(yt_err, Some(1));
        assert_eq!(
            formatted_yt,
            format!("请先用 Firefox 登录 www.youtube.com 后再试\n{yt_err}")
        );
        assert!(crate::command_builder::can_auto_retry_with_firefox_cookies(
            "https://www.youtube.com/watch?v=abc",
            &formatted_yt,
            &DownloadOptions::default(),
        ));

        let ig_err = "ERROR: [Instagram] DXEqBtoDwZ7: This content isn't available to everyone: It can't be seen by certain audiences.";
        let formatted_ig = format_ytdlp_stderr_error(ig_err, Some(1));
        assert_eq!(
            formatted_ig,
            format!("请先用 Firefox 登录 www.instagram.com 后再试\n{ig_err}")
        );
        assert!(crate::command_builder::can_auto_retry_with_firefox_cookies(
            "https://www.instagram.com/reel/DXEqBtoDwZ7/",
            &formatted_ig,
            &DownloadOptions::default(),
        ));
    }

    #[test]
    fn resolves_vimeo_rss_and_parses_thumbnails_from_rss_and_html() {
        assert_eq!(
            vimeo_playlist_rss_url("https://vimeo.com/groups/226346"),
            Some("https://vimeo.com/groups/226346/videos/rss".to_string())
        );
        assert_eq!(
            vimeo_playlist_rss_url("https://vimeo.com/channels/staffpicks/videos"),
            Some("https://vimeo.com/channels/staffpicks/videos/rss".to_string())
        );
        assert_eq!(vimeo_playlist_rss_url("https://vimeo.com/76979871"), None);
        assert_eq!(
            vimeo_playlist_rss_url("https://www.youtube.com/playlist?list=PL1"),
            None
        );

        let rss = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/">
<channel>
<item><link>https://vimeo.com/groups/226346/videos/114587678</link><guid isPermaLink="false">tag:vimeo,2014-12-17:clip114587678</guid><media:content medium="video" duration="15"><media:thumbnail height="540" width="960" url="https://i.vimeocdn.com/video/500311718-abc-d_960?region=us&amp;foo=1"/></media:content></item>
</channel></rss>"#;
        let parsed_rss = parse_vimeo_rss_metadata(rss);
        assert_eq!(
            parsed_rss.get("114587678"),
            Some(&VimeoFeedEntryMeta {
                thumbnail: Some("https://i.vimeocdn.com/video/500311718-abc-d_960?region=us&foo=1".to_string()),
                duration: Some(15.0),
            })
        );

        let html = r#"
<meta property="og:image" content="https://i.vimeocdn.com/video/cover.jpg?a=1&amp;b=2" />
<li id="clip_97326138" data-position="2">
  <a href="/groups/226346/videos/97326138" title="Stand Out">
    <img src="https://i.vimeocdn.com/video/477661284-d_295x166?region=us" srcset="https://i.vimeocdn.com/video/477661284-d_590x332?region=us 2x" alt="">
  </a>
</li>
<li id="clip_80407516" data-position="5">
  <img src="https://i.vimeocdn.com/video/456320964-d_295x166?region=us" alt="">
</li>"#;
        let (parsed_html, og) = parse_vimeo_html_thumbnails(html);
        assert_eq!(
            parsed_html.get("97326138").map(String::as_str),
            Some("https://i.vimeocdn.com/video/477661284-d_590x332?region=us")
        );
        assert_eq!(
            parsed_html.get("80407516").map(String::as_str),
            Some("https://i.vimeocdn.com/video/456320964-d_295x166?region=us")
        );
        assert_eq!(og.as_deref(), Some("https://i.vimeocdn.com/video/cover.jpg?a=1&b=2"));
    }

    #[test]
    fn extracts_dailymotion_playlist_id_and_parses_api_metadata() {
        assert_eq!(
            extract_dailymotion_playlist_id("https://www.dailymotion.com/playlist/x758o6", ""),
            Some("x758o6".to_string())
        );
        assert_eq!(
            extract_dailymotion_playlist_id("https://www.dailymotion.com/playlist/x758o6_news-slug", "unknown"),
            Some("x758o6".to_string())
        );
        assert_eq!(
            extract_dailymotion_playlist_id("https://www.dailymotion.com/playlist/x758o6", "x758o6"),
            Some("x758o6".to_string())
        );
        assert!(dailymotion_playlist_videos_url("x758o6", 1).contains("family_filter=false"));

        let pl_json = serde_json::json!({
            "id": "x758o6",
            "name": "JAPAN DAILY TOP NEWS",
            "thumbnail_large_url": "https://s2.dmcdn.net/v/TPbKK1gwb62JPu7Im/x240",
            "thumbnail_720_url": "https://s1.dmcdn.net/v/TPbKK1gwb627NClys/x720",
            "owner.screenname": "Xin Chào TV"
        });
        assert_eq!(
            parse_dailymotion_playlist_info(&pl_json),
            (
                Some("JAPAN DAILY TOP NEWS".to_string()),
                Some("https://s1.dmcdn.net/v/TPbKK1gwb627NClys/x720".to_string()),
                Some("Xin Chào TV".to_string()),
            )
        );

        let videos_json = serde_json::json!({
            "has_more": true,
            "list": [{
                "id": "x85nytw",
                "title": "Japan Daily Top News - 18.11.2021",
                "duration": 432,
                "thumbnail_240_url": "https://s2.dmcdn.net/v/TPbKK1gwb62JPu7Im/x240",
                "thumbnail_720_url": "https://s1.dmcdn.net/v/TPbKK1gwb627NClys/x720",
                "owner.screenname": "Xin Chào TV"
            }]
        });
        let (meta_map, has_more) = parse_dailymotion_playlist_videos(&videos_json);
        assert!(has_more);
        let mut entries = vec![crate::models::PlaylistEntry {
            index: 1,
            id: "x85nytw".to_string(),
            title: "未命名条目".to_string(),
            url: "https://www.dailymotion.com/video/x85nytw".to_string(),
            duration: None,
            uploader: None,
            thumbnail: None,
            selected: true,
            is_playlist: false,
        }];
        apply_dailymotion_video_meta(&mut entries, &meta_map);
        assert_eq!(entries[0].title, "Japan Daily Top News - 18.11.2021");
        assert_eq!(entries[0].duration, Some(432.0));
        assert_eq!(
            entries[0].thumbnail.as_deref(),
            Some("https://s1.dmcdn.net/v/TPbKK1gwb627NClys/x720")
        );
        assert_eq!(entries[0].uploader.as_deref(), Some("Xin Chào TV"));
    }

    #[test]
    fn parses_ted_playlist_next_data_into_cover_and_entries() {
        let html = r#"<html><head><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"playlist":{"title":"Robots!","primaryImageSet":[{"url":"https://pi.tedcdn.com/r/robots-2000x2000.jpg","aspectRatioName":"1x1"},{"url":"https://pi.tedcdn.com/r/robots-1200x627.jpg","aspectRatioName":"400x209"}],"videos":{"nodes":[{"id":"172996","title":"My year living with a robot","slug":"emily_kate_genatowski_my_year_living_with_a_robot","duration":612,"presenterDisplayName":"Emily Kate Genatowski","primaryImageSet":[{"url":"https://pi.tedcdn.com/r/embed.jpg","aspectRatioName":"16x9"}]}]}}}}}</script></head></html>"#;
        let mut info = VideoInfo::from_ytdlp_json(
            &serde_json::json!({
                "id": "916",
                "title": "Robots!",
                "_type": "playlist",
                "extractor_key": "TedPlaylist",
                "entries": [{
                    "ie_key": "TedTalk",
                    "_type": "url",
                    "url": "https://www.ted.com/talks/emily_kate_genatowski_my_year_living_with_a_robot"
                }]
            }),
            "https://www.ted.com/playlists/916/robots",
        )
        .unwrap();
        apply_ted_playlist_html(&mut info, html);
        assert_eq!(
            info.thumbnail.as_deref(),
            Some("https://pi.tedcdn.com/r/robots-1200x627.jpg")
        );
        assert_eq!(info.entries[0].id, "172996");
        assert_eq!(info.entries[0].title, "My year living with a robot");
        assert_eq!(info.entries[0].duration, Some(612.0));
        assert_eq!(info.entries[0].uploader.as_deref(), Some("Emily Kate Genatowski"));
        assert_eq!(
            info.entries[0].thumbnail.as_deref(),
            Some("https://pi.tedcdn.com/r/embed.jpg")
        );
    }

    #[test]
    fn extracts_bilibili_bangumi_query_from_info_and_url() {
        let mut info = VideoInfo::from_ytdlp_json(
            &serde_json::json!({
                "id": "48928",
                "title": "2024最美的夜 bilibili跨年晚会",
                "_type": "playlist",
                "extractor_key": "BiliBiliBangumiSeason",
                "entries": [{
                    "ie_key": "BiliBiliBangumi",
                    "id": "1323377",
                    "_type": "url",
                    "url": "https://www.bilibili.com/bangumi/play/ep1323377"
                }]
            }),
            "https://www.bilibili.com/bangumi/play/ss48928?from_spmid=666.10.0.0",
        )
        .unwrap();
        assert_eq!(
            extract_bilibili_bangumi_query("https://www.bilibili.com/bangumi/play/ss48928", &info),
            Some(("season_id", "48928".to_string()))
        );

        info.id = String::new();
        assert_eq!(
            extract_bilibili_bangumi_query("https://www.bilibili.com/bangumi/play/ss48928?from_spmid=666", &info),
            Some(("season_id", "48928".to_string()))
        );
        assert_eq!(
            extract_bilibili_bangumi_query("https://www.bilibili.com/bangumi/play/ep1323377", &info),
            Some(("ep_id", "1323377".to_string()))
        );
    }

    #[test]
    fn parses_and_applies_bilibili_bangumi_season_meta() {
        let mut info = VideoInfo::from_ytdlp_json(
            &serde_json::json!({
                "id": "48928",
                "title": "2024最美的夜 bilibili跨年晚会",
                "_type": "playlist",
                "extractor_key": "BiliBiliBangumiSeason",
                "entries": [
                    {
                        "ie_key": "BiliBiliBangumi",
                        "id": "1323377",
                        "_type": "url",
                        "url": "https://www.bilibili.com/bangumi/play/ep1323377"
                    },
                    {
                        "ie_key": "BiliBiliBangumi",
                        "id": "1344093",
                        "_type": "url",
                        "url": "https://www.bilibili.com/bangumi/play/ep1344093"
                    }
                ]
            }),
            "https://www.bilibili.com/bangumi/play/ss48928?from_spmid=666.10.0.0",
        )
        .unwrap();

        let api_json = serde_json::json!({
            "code": 0,
            "message": "success",
            "result": {
                "title": "2024最美的夜 bilibili跨年晚会",
                "cover": "http://i0.hdslb.com/bfs/bangumi/image/season_cover.jpg",
                "episodes": [
                    {
                        "id": 1323377,
                        "title": "第一篇章：日落",
                        "long_title": "晚会全程回顾",
                        "duration": 5083216,
                        "cover": "http://i0.hdslb.com/bfs/archive/ep1.jpg"
                    }
                ],
                "section": [
                    {
                        "episodes": [
                            {
                                "id": 1344093,
                                "title": "先导片上线！",
                                "long_title": "争做跨晚大富翁  ",
                                "duration": 5486000,
                                "cover": "https://i0.hdslb.com/bfs/archive/ep2.jpg"
                            }
                        ]
                    }
                ]
            }
        });

        let meta = parse_bilibili_bangumi_season_json(&api_json).expect("should parse PGC season json");
        apply_bilibili_bangumi_season_meta(&mut info, &meta);

        assert_eq!(
            info.thumbnail.as_deref(),
            Some("https://i0.hdslb.com/bfs/bangumi/image/season_cover.jpg")
        );
        assert_eq!(info.entries[0].title, "第一篇章：日落 晚会全程回顾");
        assert_eq!(info.entries[0].duration, Some(5083.216));
        assert_eq!(
            info.entries[0].thumbnail.as_deref(),
            Some("https://i0.hdslb.com/bfs/archive/ep1.jpg")
        );
        assert_eq!(info.entries[1].title, "先导片上线！ 争做跨晚大富翁");
        assert_eq!(info.entries[1].duration, Some(5486.0));
        assert_eq!(
            info.entries[1].thumbnail.as_deref(),
            Some("https://i0.hdslb.com/bfs/archive/ep2.jpg")
        );
    }

    #[test]
    fn extracts_soundcloud_og_image_thumbnail() {
        let html = r#"<html><head><meta property="og:image" content="https://i1.sndcdn.com/avatars-000013960219-rz8rag-t500x500.jpg"></head></html>"#;
        assert_eq!(
            extract_og_image_url(html).as_deref(),
            Some("https://i1.sndcdn.com/avatars-000013960219-rz8rag-t500x500.jpg")
        );
    }

    #[test]
    fn parses_soundcloud_set_hydration_and_slug_fallback() {
        let html = r#"<html><head><meta property="og:image" content="https://i1.sndcdn.com/artworks-set-t500x500.jpg"></head><body><script>window.__sc_hydration = [{"hydratable":"playlist","data":{"tracks":[{"id":53494735,"title":"Ivan Torrent - \"Human Legacy\"","duration":298902,"artwork_url":"https://i1.sndcdn.com/artworks-001-large.jpg"},{"id":701685055}]}}];</script></body></html>"#;
        let ytdlp_json = serde_json::json!({
            "_type": "playlist",
            "id": "set1",
            "title": "ENGLISH MUSIC",
            "webpage_url": "https://soundcloud.com/yzbh007/sets/good-english-song",
            "extractor": "SoundcloudSet",
            "extractor_key": "SoundcloudSet",
            "entries": [
                {
                    "id": "53494735",
                    "url": "https://soundcloud.com/ivantorrentmusic/human-legacy-teaser"
                },
                {
                    "id": "701685055",
                    "url": "https://soundcloud.com/italo-disco-forever-and-m/electric-city-cowboys-calling-your-name"
                }
            ]
        });
        let mut info = VideoInfo::from_ytdlp_json(&ytdlp_json, "https://soundcloud.com/yzbh007/sets/good-english-song")
            .expect("should parse soundcloud set json");

        apply_soundcloud_playlist_html(&mut info, html);
        if (info.entries[1].title == "未命名条目" || info.entries[1].title.trim().is_empty())
            && let Some(slug_title) = soundcloud_slug_to_title(&info.entries[1].url)
        {
            info.entries[1].title = slug_title;
        }

        assert_eq!(
            info.thumbnail.as_deref(),
            Some("https://i1.sndcdn.com/artworks-set-t500x500.jpg")
        );
        assert_eq!(info.entries[0].title, "Ivan Torrent - \"Human Legacy\"");
        assert_eq!(info.entries[0].duration, Some(298.902));
        assert_eq!(
            info.entries[0].thumbnail.as_deref(),
            Some("https://i1.sndcdn.com/artworks-001-large.jpg")
        );
        assert_eq!(info.entries[1].title, "electric city cowboys calling your name");
        assert_eq!(
            soundcloud_slug_to_title("https://api-v2.soundcloud.com/tracks/727431628"),
            None
        );
    }

    #[test]
    fn enriches_bandcamp_album_thumbnail_and_track_durations() {
        let html = r#"<html><head><meta property="og:image" content="https://f4.bcbits.com/img/a0722176663_5.jpg"></head><body data-tralbum="{&quot;art_id&quot;:722176663,&quot;artist&quot;:&quot;Les Louanges&quot;,&quot;trackinfo&quot;:[{&quot;track_id&quot;:4076657383,&quot;title&quot;:&quot;Je confirme ma présence&quot;,&quot;duration&quot;:108.064}]}"></body></html>"#;
        let ytdlp_json = serde_json::json!({
            "_type": "playlist",
            "id": "alouette",
            "uploader_id": "leslouanges",
            "title": "Alouette!",
            "webpage_url": "https://leslouanges.bandcamp.com/album/alouette",
            "extractor": "Bandcamp:album",
            "extractor_key": "BandcampAlbum",
            "entries": [
                {
                    "id": "4076657383",
                    "title": "Je confirme ma présence",
                    "url": "https://leslouanges.bandcamp.com/track/je-confirme-ma-pr-sence"
                }
            ]
        });
        let mut info = VideoInfo::from_ytdlp_json(&ytdlp_json, "https://leslouanges.bandcamp.com/album/alouette")
            .expect("should parse bandcamp album json");

        apply_bandcamp_playlist_html(&mut info, html);

        assert!(is_bandcamp_url("https://leslouanges.bandcamp.com/album/alouette"));
        assert!(is_bandcamp_url("https://bandcamp.com/discover"));
        assert!(!is_bandcamp_url("https://notbandcamp.com/album/foo"));
        assert_eq!(
            info.thumbnail.as_deref(),
            Some("https://f4.bcbits.com/img/a0722176663_5.jpg")
        );
        assert_eq!(info.uploader.as_deref(), Some("leslouanges"));
        assert_eq!(info.entries[0].duration, Some(108.064));
        assert_eq!(
            info.entries[0].thumbnail.as_deref(),
            Some("https://f4.bcbits.com/img/a0722176663_5.jpg")
        );
    }

    #[test]
    fn extracts_bbc_og_image_thumbnail_and_detects_bbc_host() {
        let html = r#"<html><head><meta data-rh="true" property="og:image" content="https://ichef.bbci.co.uk/ace/branded_sport/1200/cpsprodpb/b75f/live/551fc150-f261-11f1-99b6-a35a62fa4264.jpg"/></head></html>"#;
        assert_eq!(
            extract_og_image_url(html).as_deref(),
            Some(
                "https://ichef.bbci.co.uk/ace/branded_sport/1200/cpsprodpb/b75f/live/551fc150-f261-11f1-99b6-a35a62fa4264.jpg"
            )
        );
        assert!(is_bbc_extractor_or_url(
            Some("BBC"),
            "https://www.bbc.com/sport/football/videos/cmx20ee59njpo"
        ));
        assert!(is_bbc_extractor_or_url(
            None,
            "https://www.bbc.co.uk/iplayer/episode/m0012345"
        ));
        assert!(!is_bbc_extractor_or_url(
            Some("Youtube"),
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        ));
    }
}
