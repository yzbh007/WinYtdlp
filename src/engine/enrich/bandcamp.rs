use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use crate::config::DownloadOptions;
use crate::engine::enrich::{
    extract_og_image_url, fetch_single_video_thumbnail_via_ytdlp, is_image_url_dead, metadata_http_client,
};
use crate::models::VideoInfo;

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
pub(super) async fn enrich_bandcamp_playlist(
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
    use crate::command_builder::is_bandcamp_url;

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
}
