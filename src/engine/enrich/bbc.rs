use crate::config::DownloadOptions;
use crate::engine::enrich::{extract_og_image_url, metadata_http_client};

pub(crate) fn is_bbc_extractor_or_url(extractor_key: Option<&str>, url: &str) -> bool {
    if extractor_key.is_some_and(|k| k.to_ascii_lowercase().starts_with("bbc")) {
        return true;
    }
    let lower = url.trim().to_ascii_lowercase();
    let Some(after_scheme) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")) else {
        return false;
    };
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    host == "bbc.com" || host.ends_with(".bbc.com") || host == "bbc.co.uk" || host.ends_with(".bbc.co.uk")
}

pub(crate) async fn fetch_bbc_og_thumbnail(url: &str, options: &DownloadOptions) -> Option<String> {
    let client = metadata_http_client(options)?;
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let html = resp.text().await.ok()?;
    extract_og_image_url(&html)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_bbc_og_image_thumbnail_and_detects_bbc_host() {
        let html = r#"<html><head><meta data-rh="true" property="og:image" content="https://ichef.bbci.co.uk/ace/branded_sport/1200/cpsprodpb/b75f/live/551fc150-f261-11f1-99b6-a35a62fa4264.jpg"/></head></html>"#;
        assert_eq!(
            extract_og_image_url(html).as_deref(),
            Some(
                "https://ichef.bbci.co.uk/ace/branded_sport/1200/cpsprodpb/b75f/live/551fc150-f261-11f1-99b6-a35a62fa4264.jpg"
            )
        );
        assert!(is_bbc_extractor_or_url(
            Some("BBC"),
            "https://www.bbc.com/sport/football/videos/cmx20ee59njpo"
        ));
        assert!(is_bbc_extractor_or_url(
            None,
            "https://www.bbc.co.uk/iplayer/episode/m0012345"
        ));
        assert!(!is_bbc_extractor_or_url(
            Some("Youtube"),
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        ));
    }
}
