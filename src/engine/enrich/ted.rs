use std::collections::HashMap;

use crate::config::DownloadOptions;
use crate::engine::enrich::metadata_http_client;
use crate::models::VideoInfo;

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

pub(super) async fn enrich_ted_playlist(info: &mut VideoInfo, url: &str, options: &DownloadOptions) {
    let Some(client) = metadata_http_client(options) else {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
