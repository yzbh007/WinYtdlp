use reqwest::header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use tokio::process::Command;

use crate::command_builder::build_probe_args;
use crate::config::DownloadOptions;
use crate::engine::binary_mgr::configure_subprocess;
use crate::models::{EngineKind, FormatInfo, VideoInfo};

/// Probe media information for a URL using `yt-dlp --dump-single-json`,
/// falling back to direct HTTP HEAD inspection for direct file URLs.
pub async fn probe_media(
    url: &str,
    options: &DownloadOptions,
    ytdlp_path: Option<&Path>,
) -> anyhow::Result<VideoInfo> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        anyhow::bail!("请输入有效的视频或媒体链接");
    }

    if let Some(exe) = ytdlp_path {
        let args = build_probe_args(trimmed, options);
        let mut cmd = Command::new(exe);
        configure_subprocess(&mut cmd);
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let output = cmd.output().await?;
        if output.status.success() && !output.stdout.is_empty() {
            let value: serde_json::Value = serde_json::from_slice(&output.stdout)
                .map_err(|e| anyhow::anyhow!("解析 yt-dlp JSON 失败: {e}"))?;
            return VideoInfo::from_ytdlp_json(&value, trimmed);
        }

        // If yt-dlp rejected or failed, check if it's a direct media link before giving up.
        if looks_like_direct_media_url(trimmed)
            && let Ok(direct) = probe_direct_http(trimmed, options).await
        {
            return Ok(direct);
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let reason = if stderr.is_empty() {
            format!("进程退出码 {:?}", output.status.code())
        } else {
            stderr
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or(&stderr)
                .to_string()
        };
        anyhow::bail!("yt-dlp 解析失败: {reason}");
    }

    if looks_like_direct_media_url(trimmed) {
        return probe_direct_http(trimmed, options).await;
    }

    anyhow::bail!(
        "未检测到 yt-dlp.exe 内核。请前往【内核与历史】标签页一键下载官方 yt-dlp.exe，或输入直链媒体地址（如 .mp4/.mp3/.mkv）。"
    )
}

pub fn looks_like_direct_media_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let base = lower.split('?').next().unwrap_or(&lower);
    [
        ".mp4", ".mkv", ".webm", ".mov", ".m4v", ".avi", ".mp3", ".m4a", ".flac", ".wav", ".ogg",
        ".opus", ".aac", ".ts",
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

    let is_audio = matches!(
        ext.as_str(),
        "mp3" | "flac" | "m4a" | "wav" | "ogg" | "opus" | "aac"
    );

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
    sanitize_windows_filename(candidate)
}

pub fn sanitize_windows_filename(name: &str) -> String {
    name.chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect()
}
