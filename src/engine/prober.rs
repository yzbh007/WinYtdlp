use reqwest::header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::command_builder::{
    append_youtube_js_runtime_args, build_probe_args, is_instagram_login_required_error, is_vimeo_login_required_error,
    is_youtube_bot_check_error, normalize_url_for_ytdlp,
};
use crate::config::DownloadOptions;
use crate::engine::binary_mgr::{configure_subprocess, managed_bin_dir};
use crate::engine::enrich;
use crate::engine::http_client::{HttpClientProfile, shared_http_client};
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
            if info.extractor_key.as_deref() == Some("Generic")
                && !info.formats.is_empty()
                && info.formats.iter().all(|f| is_non_media_extension(&f.ext))
            {
                anyhow::bail!("该链接指向非音视频文件，WinYtdlp 仅支持音视频下载");
            }
            if info.is_playlist && info.entries.is_empty() && info.formats.is_empty() {
                anyhow::bail!("该链接不包含可下载的视频或音频条目（播放列表为空或为非媒体页面）");
            }
            enrich::enrich_video_info(&mut info, &normalized, exe, options).await;
            if (looks_like_direct_media_url(trimmed) || info.extractor_key.as_deref() == Some("Generic"))
                && info.duration.is_none()
            {
                enrich_with_ffprobe(&mut info, trimmed, ytdlp_path, options, cancel).await;
            }
            if info.thumbnail.is_none() && looks_like_direct_media_url(trimmed) {
                info.thumbnail =
                    extract_first_frame_thumbnail(trimmed, info.duration, ytdlp_path, options, cancel).await;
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

const NON_MEDIA_EXTENSIONS: &[&str] = &[
    "zip", "rar", "7z", "tar", "gz", "bz2", "xz", "zst", "tgz", "tbz2", "exe", "msi", "msix", "appx", "dmg", "pkg",
    "deb", "rpm", "apk", "ipa", "appimage", "bat", "cmd", "ps1", "sh", "iso", "img", "vhd", "vhdx", "pdf", "doc",
    "docx", "xls", "xlsx", "ppt", "pptx", "csv", "txt", "json", "xml", "yaml", "yml", "toml", "ini", "wasm", "dll",
    "so", "dylib", "pdb",
];

fn is_non_media_extension(ext: &str) -> bool {
    let normalized = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    NON_MEDIA_EXTENSIONS.contains(&normalized.as_str())
}

fn extract_non_media_extension_from_path(path: &str) -> Option<&str> {
    let last_segment = path.rsplit('/').next().unwrap_or("");
    let (_, ext) = last_segment.rsplit_once('.')?;
    is_non_media_extension(ext).then_some(ext)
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
    if let Some(ext) = extract_non_media_extension_from_path(&path) {
        anyhow::bail!("该链接指向非音视频文件（.{ext}），WinYtdlp 仅支持音视频下载");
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
            "%(.{title,extractor_key,thumbnail})j".to_string(),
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
                let (title, extractor, mut thumbnail) = parse_validate_print_output(line, trimmed);
                if thumbnail.is_none() && enrich::bbc::is_bbc_extractor_or_url(extractor.as_deref(), trimmed) {
                    thumbnail = enrich::bbc::fetch_bbc_og_thumbnail(trimmed, options).await;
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

fn parse_validate_print_output(line: &str, fallback_title: &str) -> (String, Option<String>, Option<String>) {
    let trimmed_line = line.trim();
    if trimmed_line.starts_with('{')
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed_line)
    {
        let raw_title = val.get("title").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
        let raw_ext = val
            .get("extractor_key")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let raw_thumb = val
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let title = if raw_title.is_empty() || raw_title == "NA" {
            fallback_title.to_string()
        } else {
            raw_title.to_string()
        };
        let extractor = (!raw_ext.is_empty() && raw_ext != "NA").then(|| raw_ext.to_string());
        let thumbnail = (!raw_thumb.is_empty()
            && raw_thumb != "NA"
            && (raw_thumb.starts_with("http://") || raw_thumb.starts_with("https://")))
        .then(|| raw_thumb.to_string());
        return (title, extractor, thumbnail);
    }

    let mut parts = trimmed_line.splitn(3, '\t');
    let raw_title = parts.next().unwrap_or("").trim();
    let raw_ext = parts.next().unwrap_or("").trim();
    let raw_thumb = parts.next().unwrap_or("").trim();
    let title = if raw_title.is_empty() || raw_title == "NA" {
        fallback_title.to_string()
    } else {
        raw_title.to_string()
    };
    let extractor = (!raw_ext.is_empty() && raw_ext != "NA").then(|| raw_ext.to_string());
    let thumbnail = (!raw_thumb.is_empty()
        && raw_thumb != "NA"
        && (raw_thumb.starts_with("http://") || raw_thumb.starts_with("https://")))
    .then(|| raw_thumb.to_string());
    (title, extractor, thumbnail)
}

pub fn looks_like_direct_media_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let base = lower.split(['?', '#']).next().unwrap_or(&lower);
    [
        ".mp4", ".mkv", ".webm", ".mov", ".m4v", ".avi", ".mp3", ".m4a", ".flac", ".wav", ".ogg", ".opus", ".aac",
        ".ts",
    ]
    .iter()
    .any(|ext| base.ends_with(ext))
}

async fn probe_direct_http(url: &str, options: &DownloadOptions) -> anyhow::Result<VideoInfo> {
    let client = shared_http_client(Some(&options.proxy), HttpClientProfile::DirectProbe)?;
    let head_resp = client.head(url).send().await?;
    let resp = if matches!(
        head_resp.status(),
        reqwest::StatusCode::METHOD_NOT_ALLOWED
            | reqwest::StatusCode::FORBIDDEN
            | reqwest::StatusCode::NOT_IMPLEMENTED
            | reqwest::StatusCode::BAD_REQUEST
    ) {
        client
            .get(url)
            .header(RANGE, "bytes=0-0")
            .send()
            .await?
            .error_for_status()?
    } else {
        head_resp.error_for_status()?
    };

    let content_type = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();

    if content_type.contains("text/html") {
        anyhow::bail!("该 URL 返回 HTML 页面，需要 yt-dlp 内核才能解析页面内嵌流");
    }

    let content_length = if resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
        resp.headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit('/').next())
            .and_then(|n| n.trim().parse::<u64>().ok())
    } else {
        resp.headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
    };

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

pub(crate) fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(byte) = u8::from_str_radix(hex_str, 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn extract_filename_from_disposition(header: &str) -> Option<String> {
    let mut fallback: Option<String> = None;
    for part in header.split(';') {
        let trimmed = part.trim();
        if let Some((raw_key, raw_val)) = trimmed.split_once('=') {
            let key = raw_key.trim().to_ascii_lowercase();
            let cleaned_val = raw_val.trim().trim_matches('"').trim_matches('\'').trim();
            if key == "filename*" {
                let encoded = cleaned_val.splitn(3, '\'').nth(2).unwrap_or(cleaned_val).trim();
                let decoded = percent_decode_utf8(encoded);
                let leaf = decoded.rsplit(['/', '\\']).next().unwrap_or(&decoded).trim();
                if !leaf.is_empty() {
                    return Some(crate::models::sanitize_windows_filename(leaf));
                }
            } else if key == "filename" && fallback.is_none() {
                let leaf = cleaned_val.rsplit(['/', '\\']).next().unwrap_or(cleaned_val).trim();
                if !leaf.is_empty() {
                    fallback = Some(crate::models::sanitize_windows_filename(leaf));
                }
            }
        }
    }
    fallback
}

pub fn infer_filename_from_url(url: &str) -> String {
    let raw_segment = reqwest::Url::parse(url.trim())
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|mut segs| segs.rfind(|s| !s.is_empty()).map(str::to_string))
        })
        .unwrap_or_else(|| {
            let without_query = url.split(['?', '#']).next().unwrap_or(url);
            without_query
                .rsplit('/')
                .find(|s| !s.is_empty())
                .unwrap_or("download.bin")
                .to_string()
        });
    let decoded = percent_decode_utf8(&raw_segment);
    if decoded.trim().is_empty() {
        "download.bin".to_string()
    } else {
        crate::models::sanitize_windows_filename(&decoded)
    }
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
        assert!(
            check_known_non_media_url(
                "https://github.com/throneproj/Throne/releases/download/1.4.6/Throne-1.4.6-windows64.zip"
            )
            .is_err()
        );
        assert!(check_known_non_media_url("https://example.com/setup.EXE?dl=1").is_err());
        assert!(check_known_non_media_url("https://example.com/video.mp4").is_ok());
        assert!(is_non_media_extension("zip"));
        assert!(!is_non_media_extension("mp4"));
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
    fn parses_disposition_utf8_star_decodes_urls_and_parses_print_json() {
        assert_eq!(
            extract_filename_from_disposition(
                "attachment; filename=\"fallback.mp4\"; filename*=UTF-8''%E4%B8%AD%E6%96%87%20%E8%A7%86%E9%A2%91.mp4"
            )
            .as_deref(),
            Some("中文 视频.mp4")
        );
        assert_eq!(
            extract_filename_from_disposition("inline; FILENAME=\"../../evil:clip.mp4\"").as_deref(),
            Some("evil_clip.mp4")
        );
        assert_eq!(
            infer_filename_from_url("https://cdn.example.com/My%20Video%20%E6%B5%8B%E8%AF%95.mp4?token=1#t=10"),
            "My Video 测试.mp4"
        );
        assert!(looks_like_direct_media_url("https://cdn.example.com/clip.mp4#t=12"));
        let (title, ext, thumb) = parse_validate_print_output(
            r#"{"title":"Tab\tInside Title","extractor_key":"BiliBili","thumbnail":"https://example.com/a.jpg"}"#,
            "fallback",
        );
        assert_eq!(title, "Tab\tInside Title");
        assert_eq!(ext.as_deref(), Some("BiliBili"));
        assert_eq!(thumb.as_deref(), Some("https://example.com/a.jpg"));
    }

    #[tokio::test]
    async fn probe_direct_http_falls_back_to_range_get_when_head_returns_405() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for idx in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                if idx == 0 {
                    assert!(req.starts_with("HEAD "));
                    sock.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nConnection: close\r\n\r\n")
                        .await
                        .unwrap();
                } else {
                    assert!(req.starts_with("GET "));
                    assert!(req.to_ascii_lowercase().contains("range: bytes=0-0"));
                    let hdr = concat!(
                        "HTTP/1.1 206 Partial Content\r\n",
                        "Content-Type: video/mp4\r\n",
                        "Content-Range: bytes 0-0/4096\r\n",
                        "Content-Disposition: attachment; filename*=UTF-8''%E6%BC%94%E7%A4%BA.mp4\r\n",
                        "Content-Length: 1\r\n",
                        "Connection: close\r\n\r\n",
                        "x"
                    );
                    sock.write_all(hdr.as_bytes()).await.unwrap();
                }
                let _ = sock.shutdown().await;
            }
        });

        let info = probe_direct_http(&format!("http://{addr}/stream"), &DownloadOptions::default())
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(info.title, "演示.mp4");
        assert_eq!(info.formats[0].filesize, Some(4096));
    }
}
