use reqwest::header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use tokio::process::Command;

use crate::command_builder::{
    append_youtube_js_runtime_args, build_probe_args, normalize_url_for_ytdlp,
};
use crate::config::DownloadOptions;
use crate::engine::binary_mgr::{configure_subprocess, managed_bin_dir};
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
    check_known_non_media_url(trimmed)?;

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
                && (info.thumbnail.is_none()
                    || info.entries.iter().any(|e| e.title == "未命名条目"))
            {
                enrich_bilibili_multipart(&mut info, &normalized, exe, options).await;
            }
            if (looks_like_direct_media_url(trimmed)
                || info.extractor_key.as_deref() == Some("Generic"))
                && info.duration.is_none()
            {
                enrich_with_ffprobe(&mut info, trimmed, ytdlp_path, options).await;
            }
            if info.thumbnail.is_none() && looks_like_direct_media_url(trimmed) {
                info.thumbnail =
                    extract_first_frame_thumbnail(trimmed, info.duration, ytdlp_path, options)
                        .await;
            }
            return Ok(info);
        }

        // If yt-dlp rejected or failed, check if it's a direct media link before giving up.
        if looks_like_direct_media_url(trimmed)
            && let Ok(mut direct) = probe_direct_http(trimmed, options).await
        {
            enrich_with_ffprobe(&mut direct, trimmed, ytdlp_path, options).await;
            if direct.thumbnail.is_none() {
                direct.thumbnail =
                    extract_first_frame_thumbnail(trimmed, direct.duration, ytdlp_path, options)
                        .await;
            }
            return Ok(direct);
        }

        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = format_ytdlp_stderr_error(&stderr, output.status.code());
        anyhow::bail!("{reason}");
    }

    if looks_like_direct_media_url(trimmed) {
        let mut direct = probe_direct_http(trimmed, options).await?;
        enrich_with_ffprobe(&mut direct, trimmed, ytdlp_path, options).await;
        if direct.thumbnail.is_none() {
            direct.thumbnail =
                extract_first_frame_thumbnail(trimmed, direct.duration, ytdlp_path, options).await;
        }
        return Ok(direct);
    }

    anyhow::bail!(
        "未检测到 yt-dlp.exe 内核。请前往【内核与历史】标签页一键下载官方 yt-dlp.exe，或输入直链媒体地址（如 .mp4/.mp3/.mkv）。"
    )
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

    let lower = trimmed.to_ascii_lowercase();
    let is_geo_restricted = lower.contains("use a vpn or a proxy")
        || lower.contains("georestricted")
        || lower.contains("not available in your")
        || trimmed.contains("地区无法观看")
        || trimmed.contains("根据版权方要求");

    if is_geo_restricted {
        format!(
            "受版权/地区限制，当前网络所在地区无法观看（可在「进阶配置」中设置对应地区的代理）\n{primary_err}"
        )
    } else {
        primary_err.to_string()
    }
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
pub async fn validate_media_url(
    url: &str,
    options: &DownloadOptions,
    ytdlp_path: Option<&Path>,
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
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let output = cmd.output().await?;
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
                let extractor =
                    (!raw_ext.is_empty() && raw_ext != "NA").then(|| raw_ext.to_string());
                let thumbnail = (!raw_thumb.is_empty()
                    && raw_thumb != "NA"
                    && (raw_thumb.starts_with("http://") || raw_thumb.starts_with("https://")))
                .then(|| raw_thumb.to_string());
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

fn find_ffmpeg_tool(
    ytdlp_path: Option<&Path>,
    exe_name: &str,
    fallback_name: &str,
) -> std::path::PathBuf {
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
        .arg(&out_path)
        .stdout(Stdio::null())
        .stderr(Stdio::null());

        let Ok(Ok(status)) =
            tokio::time::timeout(std::time::Duration::from_secs(10), cmd.status()).await
        else {
            return None;
        };
        if !status.success() {
            return None;
        }
    }

    if std::fs::metadata(&out_path).ok().is_some_and(|m| m.len() > 0) {
        Some(format!(
            "file:///{}",
            out_path.to_string_lossy().replace('\\', "/")
        ))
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
) {
    let ffprobe = find_ffmpeg_tool(ytdlp_path, "ffprobe.exe", "ffprobe");

    let mut cmd = Command::new(ffprobe);
    configure_subprocess(&mut cmd);
    cmd.args([
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ]);
    if !options.proxy.trim().is_empty() {
        cmd.args(["-http_proxy", options.proxy.trim()]);
    }
    cmd.arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let Ok(Ok(output)) =
        tokio::time::timeout(std::time::Duration::from_secs(10), cmd.output()).await
    else {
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
                    vcodec = st
                        .get("codec_name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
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
                    acodec = st
                        .get("codec_name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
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

async fn fetch_bilibili_pagelist(
    bvid: &str,
    options: &DownloadOptions,
) -> Option<Vec<(usize, String, Option<f64>)>> {
    let mut builder = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .timeout(std::time::Duration::from_secs(8));
    if !options.proxy.trim().is_empty()
        && let Ok(proxy) = reqwest::Proxy::all(options.proxy.trim())
    {
        builder = builder.proxy(proxy);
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

async fn fetch_bilibili_first_part(
    url: &str,
    ytdlp_exe: &Path,
    options: &DownloadOptions,
) -> Option<VideoInfo> {
    let mut first_opts = options.clone();
    first_opts.playlist_mode = crate::config::PlaylistMode::FullPlaylist;
    first_opts.playlist_items = "1".to_string();
    let mut args = build_probe_args(url, &first_opts);
    args.retain(|a| a != "--flat-playlist");

    let mut cmd = Command::new(ytdlp_exe);
    configure_subprocess(&mut cmd);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let output = cmd.output().await.ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    VideoInfo::from_ytdlp_json(&value, url).ok()
}

async fn enrich_bilibili_multipart(
    info: &mut VideoInfo,
    url: &str,
    ytdlp_exe: &Path,
    options: &DownloadOptions,
) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_youtube_non_media_paths_and_allows_videos() {
        assert!(
            check_known_non_media_url(
                "https://www.youtube.com/playables/UgkxuGW863fNuFOCutERJCiMa9n3ttKaiTCt"
            )
            .is_err()
        );
        assert!(check_known_non_media_url("https://m.youtube.com/premium").is_err());
        assert!(
            check_known_non_media_url("https://www.youtube.com/watch?v=SndrafEEL8Q").is_ok()
        );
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
}
