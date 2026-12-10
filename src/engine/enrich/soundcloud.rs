use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use crate::config::DownloadOptions;
use crate::engine::enrich::{
    extract_og_image_url, fetch_single_video_thumbnail_via_ytdlp, is_image_url_dead, metadata_http_client,
};
use crate::models::VideoInfo;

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

/// Populate `info.thumbnail` and missing entry titles/durations/artwork for SoundCloud
/// user/set playlists whose `--flat-playlist` output omits cover artwork or per-track metadata.
pub(super) async fn enrich_soundcloud_playlist(
    info: &mut VideoInfo,
    url: &str,
    ytdlp_exe: &Path,
    options: &DownloadOptions,
) {
    let client = metadata_http_client(options);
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
