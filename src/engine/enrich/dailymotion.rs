use std::collections::HashMap;
use std::path::Path;

use crate::config::DownloadOptions;
use crate::engine::enrich::{fetch_single_video_thumbnail_via_ytdlp, metadata_http_client};
use crate::models::{PlaylistEntry, VideoInfo};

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

fn apply_dailymotion_video_meta(entries: &mut [PlaylistEntry], meta_map: &HashMap<String, DailymotionVideoMeta>) {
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

pub(super) async fn enrich_dailymotion_playlist(
    info: &mut VideoInfo,
    url: &str,
    ytdlp_exe: &Path,
    options: &DownloadOptions,
) {
    if let Some(playlist_id) = extract_dailymotion_playlist_id(url, &info.id)
        && let Some(client) = metadata_http_client(options)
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut entries = vec![PlaylistEntry {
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
}
