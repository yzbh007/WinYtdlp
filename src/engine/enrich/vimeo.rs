use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use crate::command_builder::is_vimeo_url;
use crate::config::DownloadOptions;
use crate::engine::enrich::{
    extract_og_image_url, fetch_single_video_thumbnail_via_ytdlp, metadata_http_client, unescape_html_attr,
};
use crate::models::{PlaylistEntry, VideoInfo};

#[derive(Debug, Clone, PartialEq)]
struct VimeoFeedEntryMeta {
    thumbnail: Option<String>,
    duration: Option<f64>,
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

fn parse_vimeo_html_thumbnails(html: &str) -> (HashMap<String, String>, Option<String>) {
    static CLIP_LI_RE: OnceLock<regex::Regex> = OnceLock::new();
    static SRCSET_2X_RE: OnceLock<regex::Regex> = OnceLock::new();
    static IMG_SRC_RE: OnceLock<regex::Regex> = OnceLock::new();

    let clip_li_re =
        CLIP_LI_RE.get_or_init(|| regex::Regex::new(r#"(?s)<li\b[^>]*\bid="clip_(\d+)"[^>]*>(.*?)</li>"#).unwrap());
    let srcset_2x_re = SRCSET_2X_RE.get_or_init(|| {
        regex::Regex::new(r#"\bsrcset="[^"]*?(https://i\.vimeocdn\.com/video/[^\s",]+)\s+2x""#).unwrap()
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

fn extract_vimeo_entry_id(entry: &PlaylistEntry) -> Option<String> {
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

pub(super) async fn enrich_vimeo_playlist(
    info: &mut VideoInfo,
    url: &str,
    ytdlp_exe: &Path,
    options: &DownloadOptions,
) {
    if let Some(client) = metadata_http_client(options) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
