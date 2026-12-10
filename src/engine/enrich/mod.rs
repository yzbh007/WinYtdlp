pub(crate) mod bandcamp;
pub(crate) mod bbc;
pub(crate) mod bilibili;
pub(crate) mod dailymotion;
pub(crate) mod soundcloud;
pub(crate) mod ted;
pub(crate) mod vimeo;

use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::process::Command;

use crate::command_builder::{build_probe_args, is_bandcamp_url, is_vimeo_url};
use crate::config::DownloadOptions;
use crate::engine::binary_mgr::configure_subprocess;
use crate::engine::http_client::{HttpClientProfile, shared_http_client};
use crate::engine::prober::run_ytdlp_captured;
use crate::models::VideoInfo;

pub(crate) async fn enrich_video_info(
    info: &mut VideoInfo,
    normalized_url: &str,
    ytdlp_exe: &Path,
    options: &DownloadOptions,
) {
    if info.is_playlist
        && info
            .extractor_key
            .as_deref()
            .is_some_and(|k| k.eq_ignore_ascii_case("BiliBili"))
        && (info.thumbnail.is_none() || info.entries.iter().any(|e| e.title == "未命名条目"))
    {
        bilibili::enrich_bilibili_multipart(info, normalized_url, ytdlp_exe, options).await;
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
        bilibili::enrich_bilibili_bangumi_season(info, normalized_url, options).await;
    }

    let is_vimeo_playlist = info.is_playlist
        && (is_vimeo_url(normalized_url)
            || info
                .extractor_key
                .as_deref()
                .is_some_and(|k| k.to_ascii_lowercase().contains("vimeo")));
    if is_vimeo_playlist && (info.thumbnail.is_none() || info.entries.iter().any(|e| e.thumbnail.is_none())) {
        vimeo::enrich_vimeo_playlist(info, normalized_url, ytdlp_exe, options).await;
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
        dailymotion::enrich_dailymotion_playlist(info, normalized_url, ytdlp_exe, options).await;
    }

    let is_ted_playlist = info.is_playlist
        && (normalized_url.to_ascii_lowercase().contains("ted.com/")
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
        ted::enrich_ted_playlist(info, normalized_url, options).await;
    }

    let is_soundcloud_playlist = info.is_playlist
        && (normalized_url.to_ascii_lowercase().contains("soundcloud.com/")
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
        soundcloud::enrich_soundcloud_playlist(info, normalized_url, ytdlp_exe, options).await;
    }

    let is_bandcamp_playlist = info.is_playlist
        && (is_bandcamp_url(normalized_url)
            || info
                .extractor_key
                .as_deref()
                .is_some_and(|k| k.to_ascii_lowercase().contains("bandcamp")));
    if is_bandcamp_playlist
        && (info.thumbnail.is_none()
            || info.entries.iter().any(|e| {
                e.thumbnail.is_none() || e.duration.is_none() || e.title == "未命名条目" || e.title.trim().is_empty()
            }))
    {
        bandcamp::enrich_bandcamp_playlist(info, normalized_url, ytdlp_exe, options).await;
    }

    if info.thumbnail.is_none() && bbc::is_bbc_extractor_or_url(info.extractor_key.as_deref(), &info.webpage_url) {
        let target = if info.webpage_url.is_empty() {
            normalized_url
        } else {
            info.webpage_url.as_str()
        };
        info.thumbnail = bbc::fetch_bbc_og_thumbnail(target, options).await;
    }
}

pub(super) fn metadata_http_client(options: &DownloadOptions) -> Option<reqwest::Client> {
    shared_http_client(Some(&options.proxy), HttpClientProfile::MetadataProbe).ok()
}

pub(super) fn normalize_https_url(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        url.to_string()
    }
}

pub(super) fn unescape_html_attr(raw: &str) -> String {
    raw.replace("&amp;", "&").trim().to_string()
}

pub(super) fn extract_og_image_url(html: &str) -> Option<String> {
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

pub(super) async fn is_image_url_dead(client: &reqwest::Client, url: &str) -> bool {
    match client.head(url).send().await {
        Ok(resp) => {
            let status = resp.status();
            (status.is_client_error() && status != reqwest::StatusCode::METHOD_NOT_ALLOWED) || status.is_server_error()
        }
        Err(_) => false,
    }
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
