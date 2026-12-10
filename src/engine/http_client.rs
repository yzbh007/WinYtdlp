use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Reusable HTTP client profiles tailored for probing, downloading, and release redirect resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum HttpClientProfile {
    /// Short timeout + browser User-Agent for site API/HTML metadata enrichment.
    MetadataProbe,
    /// Medium timeout for direct HTTP `HEAD`/`Range` link inspection.
    DirectProbe,
    /// Long-lived streaming client (connect + read timeout, no total request timeout).
    StreamingDownload,
    /// Redirect-disabled client used to inspect GitHub `/releases/latest` `Location` headers.
    NoRedirect,
}

static HTTP_CLIENTS: OnceLock<Mutex<HashMap<(String, HttpClientProfile), reqwest::Client>>> = OnceLock::new();

/// Return a cached `reqwest::Client` keyed by normalized proxy string and [`HttpClientProfile`].
///
/// Reusing `reqwest::Client` instances enables connection pooling and TLS session reuse across
/// probes, metadata lookups, binary updates, and native HTTP downloads.
pub(crate) fn shared_http_client(proxy: Option<&str>, profile: HttpClientProfile) -> anyhow::Result<reqwest::Client> {
    let proxy_key = proxy.map(str::trim).unwrap_or("").to_string();
    let cache = HTTP_CLIENTS.get_or_init(|| Mutex::new(HashMap::new()));

    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(client) = guard.get(&(proxy_key.clone(), profile)) {
            return Ok(client.clone());
        }
    }

    let mut builder = match profile {
        HttpClientProfile::MetadataProbe => reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(8)),
        HttpClientProfile::DirectProbe => reqwest::Client::builder()
            .user_agent("WinYtdlp/0.1 (Windows; Rust)")
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(20)),
        HttpClientProfile::StreamingDownload => reqwest::Client::builder()
            .user_agent(concat!("WinYtdlp/", env!("CARGO_PKG_VERSION"), " (Windows; Rust)"))
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30)),
        HttpClientProfile::NoRedirect => reqwest::Client::builder()
            .user_agent(concat!("WinYtdlp/", env!("CARGO_PKG_VERSION"), " (Windows; Rust)"))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none()),
    };

    if !proxy_key.is_empty() {
        builder = builder.proxy(reqwest::Proxy::all(&proxy_key)?);
    }

    let built = builder.build()?;
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    let entry = guard.entry((proxy_key, profile)).or_insert_with(|| built);
    Ok(entry.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_http_client_caches_by_proxy_and_rejects_invalid_proxy() {
        let c1 = shared_http_client(None, HttpClientProfile::DirectProbe).unwrap();
        let c2 = shared_http_client(Some("   "), HttpClientProfile::DirectProbe).unwrap();
        let _c3 = shared_http_client(Some("http://127.0.0.1:18080"), HttpClientProfile::StreamingDownload).unwrap();
        // Both `None` and whitespace-only normalize to the same empty proxy key without rebuilding.
        let cache = HTTP_CLIENTS.get().unwrap().lock().unwrap();
        assert!(cache.contains_key(&(String::new(), HttpClientProfile::DirectProbe)));
        assert!(cache.contains_key(&(
            "http://127.0.0.1:18080".to_string(),
            HttpClientProfile::StreamingDownload
        )));
        drop(cache);
        drop((c1, c2));

        assert!(shared_http_client(Some("://bad-proxy"), HttpClientProfile::MetadataProbe).is_err());
    }
}
