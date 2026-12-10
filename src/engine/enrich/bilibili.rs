use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

use crate::command_builder::build_probe_args;
use crate::config::DownloadOptions;
use crate::engine::binary_mgr::configure_subprocess;
use crate::engine::enrich::{metadata_http_client, normalize_https_url};
use crate::engine::prober::run_ytdlp_captured;
use crate::models::VideoInfo;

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
    let client = metadata_http_client(options)?;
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

pub(super) async fn enrich_bilibili_multipart(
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
            .map(|t| normalize_https_url(&t));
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

pub(super) async fn enrich_bilibili_bangumi_season(info: &mut VideoInfo, url: &str, options: &DownloadOptions) {
    let Some((param_name, id)) = extract_bilibili_bangumi_query(url, info) else {
        return;
    };
    let Some(client) = metadata_http_client(options) else {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
