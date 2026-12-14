use std::path::Path;

use crate::config::{CookieBrowser, DownloadOptions, OverwriteMode, PlaylistMode, QualityPreset, SponsorBlockMode};
use crate::models::{EngineKind, extract_current_video_id, has_list_param, is_rd_playlist_url};

/// Internal marker prefix used with `--progress-template` for structured telemetry parsing.
pub const PROGRESS_MARKER: &str = "__WINYTDLP__";

fn is_bcp47_lang_segment(seg: &str) -> bool {
    let lower = seg.to_ascii_lowercase();
    if let Some((lang, sub)) = lower.split_once('-') {
        lang.len() == 2
            && lang.bytes().all(|b| b.is_ascii_lowercase())
            && (2..=4).contains(&sub.len())
            && sub.bytes().all(|b| b.is_ascii_alphanumeric())
    } else {
        lower.len() == 2 && lower.bytes().all(|b| b.is_ascii_lowercase())
    }
}

/// Normalize localized/non-canonical media URLs into canonical forms recognized by `yt-dlp`
/// extractors (e.g. `www.bilibili.com/ja/video/BV...` -> `www.bilibili.com/video/BV...`).
pub fn normalize_url_for_ytdlp(raw: &str) -> String {
    let trimmed = raw.trim();
    let Ok(mut parsed) = reqwest::Url::parse(trimmed) else {
        return trimmed.to_string();
    };

    if let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) {
        if host_matches_domain(&host, "bilibili.com") {
            let path = parsed.path().to_string();
            if let Some(without_leading) = path.strip_prefix('/')
                && let Some((first_seg, rest)) = without_leading.split_once('/')
                && is_bcp47_lang_segment(first_seg)
                && (rest.starts_with("video/") || rest.starts_with("bangumi/"))
            {
                parsed.set_path(&format!("/{rest}"));
                return parsed.to_string();
            }
        } else if host_matches_domain(&host, "soundcloud.com") {
            let trimmed_path = parsed.path().trim_matches('/').to_string();
            let mut segs = trimmed_path.split('/');
            if let (Some(user), Some(tab), None) = (segs.next(), segs.next(), segs.next())
                && !user.is_empty()
                && tab.eq_ignore_ascii_case("popular-tracks")
            {
                parsed.set_path(&format!("/{user}/tracks"));
                return parsed.to_string();
            }
        }
    }

    trimmed.to_string()
}

/// Build arguments for probing media metadata (`--dump-single-json`).
pub fn build_probe_args(url: &str, options: &DownloadOptions) -> Vec<String> {
    let normalized_url = normalize_url_for_ytdlp(url);
    let mut args = vec![
        "--dump-single-json".to_string(),
        "--flat-playlist".to_string(),
        "--no-warnings".to_string(),
        "--encoding".to_string(),
        "utf-8".to_string(),
    ];

    append_playlist_args(&mut args, options);
    let end = options.playlist_end.trim();
    if options.playlist_mode != PlaylistMode::SingleVideo
        && options.playlist_items.trim().is_empty()
        && !end.is_empty()
        && is_rd_playlist_url(&normalized_url)
    {
        args.push("--playlist-end".to_string());
        args.push(end.to_string());
    }
    append_network_auth_args(&mut args, options, false, false);
    append_youtube_js_runtime_args(&mut args, &normalized_url, &[]);

    args.push(normalized_url);
    args
}

/// Build `yt-dlp` CLI arguments for a download task.
///
/// When `for_display` is `true`, internal telemetry flags (`--newline`, `--progress-template`)
/// are omitted so the preview string stays concise and directly runnable by users.
pub fn build_download_args(
    url: &str,
    options: &DownloadOptions,
    ffmpeg_path: Option<&Path>,
    for_display: bool,
) -> Vec<String> {
    let normalized_url = normalize_url_for_ytdlp(url);
    let mut args = Vec::new();

    if !for_display {
        args.push("--newline".to_string());
        args.push("--encoding".to_string());
        args.push("utf-8".to_string());
        args.push("--progress-template".to_string());
        args.push(format!(
            "download:{PROGRESS_MARKER}|%(progress._percent_str)s|%(progress.downloaded_bytes)s|%(progress.total_bytes,progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(progress.fragment_index)s|%(progress.fragment_count)s"
        ));
    }

    if let Some(ffmpeg) = ffmpeg_path {
        args.push("--ffmpeg-location".to_string());
        args.push(ffmpeg.to_string_lossy().to_string());
    }

    append_format_args(&mut args, options);
    append_output_args(&mut args, options, &normalized_url);
    append_subtitle_metadata_args(&mut args, options, ffmpeg_path.is_some());
    append_sponsorblock_and_cut_args(&mut args, options);
    append_playlist_args(&mut args, options);
    if options.playlist_mode == PlaylistMode::Auto
        && has_list_param(&normalized_url)
        && extract_current_video_id(&normalized_url).is_some()
    {
        args.push("--no-playlist".to_string());
    }
    append_network_auth_args(&mut args, options, true, for_display);

    let extra_args = if options.extra_args.trim().is_empty() {
        Vec::new()
    } else {
        sanitize_extra_args(split_shell_args(&options.extra_args))
    };
    append_domain_default_args(&mut args, &normalized_url, &extra_args);
    args.extend(extra_args);

    args.push(normalized_url);
    args
}

fn extract_url_host(url: &str) -> Option<String> {
    reqwest::Url::parse(url.trim())
        .ok()
        .and_then(|parsed| parsed.host_str().map(|h| h.to_ascii_lowercase()))
}

fn host_matches_domain(host: &str, domain: &str) -> bool {
    host == domain
        || (host.len() > domain.len()
            && host.ends_with(domain)
            && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

fn has_add_header(extra_args: &[String], header_name: &str) -> bool {
    let prefix = format!("{}:", header_name.to_ascii_lowercase());
    let mut iter = extra_args.iter().peekable();
    while let Some(arg) = iter.next() {
        if arg == "--add-headers" || arg == "--add-header" {
            if let Some(val) = iter.peek()
                && val.trim_start().to_ascii_lowercase().starts_with(&prefix)
            {
                return true;
            }
        } else if let Some(val) = arg
            .strip_prefix("--add-headers=")
            .or_else(|| arg.strip_prefix("--add-header="))
            && val.trim_start().to_ascii_lowercase().starts_with(&prefix)
        {
            return true;
        }
    }
    false
}

/// Detect the first available JavaScript runtime on `PATH` for `yt-dlp --js-runtimes`.
pub fn detect_js_runtime() -> Option<&'static str> {
    static DETECTED: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *DETECTED.get_or_init(|| {
        let path_var = std::env::var_os("PATH")?;
        let dirs: Vec<std::path::PathBuf> = std::env::split_paths(&path_var).collect();
        let candidates: &[(&str, &[&str])] = &[
            ("deno", &["deno.exe", "deno"]),
            ("node", &["node.exe", "node"]),
            ("bun", &["bun.exe", "bun"]),
            ("quickjs", &["qjs.exe", "qjs", "quickjs.exe", "quickjs"]),
        ];
        for (rt_name, bins) in candidates {
            for dir in &dirs {
                if bins.iter().any(|bin| dir.join(bin).is_file()) {
                    return Some(*rt_name);
                }
            }
        }
        None
    })
}

/// Return `true` when `url` points to a YouTube domain.
pub fn is_youtube_url(url: &str) -> bool {
    let Some(host) = extract_url_host(url) else {
        return false;
    };
    const YOUTUBE_DOMAINS: &[&str] = &["youtube.com", "youtu.be", "youtube-nocookie.com"];
    YOUTUBE_DOMAINS.iter().any(|d| host_matches_domain(&host, d))
}

/// Return `true` when `url` points to a Vimeo domain.
pub fn is_vimeo_url(url: &str) -> bool {
    let Some(host) = extract_url_host(url) else {
        return false;
    };
    host_matches_domain(&host, "vimeo.com")
}

/// Return `true` when `url` points to a Bandcamp domain (including `<user>.bandcamp.com`).
pub fn is_bandcamp_url(url: &str) -> bool {
    let Some(host) = extract_url_host(url) else {
        return false;
    };
    host_matches_domain(&host, "bandcamp.com")
}

/// Return `true` when `url` points to a Bilibili domain.
pub fn is_bilibili_url(url: &str) -> bool {
    let Some(host) = extract_url_host(url) else {
        return false;
    };
    const BILIBILI_DOMAINS: &[&str] = &["bilibili.com", "b23.tv", "bilivideo.com"];
    BILIBILI_DOMAINS.iter().any(|d| host_matches_domain(&host, d))
}

/// Return `true` when `url` points to an Instagram domain.
pub fn is_instagram_url(url: &str) -> bool {
    let Some(host) = extract_url_host(url) else {
        return false;
    };
    const INSTAGRAM_DOMAINS: &[&str] = &["instagram.com", "instagr.am"];
    INSTAGRAM_DOMAINS.iter().any(|d| host_matches_domain(&host, d))
}

/// Return `true` when `yt-dlp` failed due to YouTube's bot-check login prompt.
pub fn is_youtube_bot_check_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("sign in to confirm") && lower.contains("not a bot")
}

/// Return `true` when `yt-dlp` failed because Vimeo requires a logged-in session.
pub fn is_vimeo_login_required_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("only works when logged-in") || (lower.contains("[vimeo]") && lower.contains("logged-in"))
}

/// Return `true` when `yt-dlp` failed because Instagram requires a logged-in session.
pub fn is_instagram_login_required_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("can't be seen by certain audiences")
        || (lower.contains("[instagram]")
            && (lower.contains("login required")
                || lower.contains("need to log in")
                || lower.contains("logged in")
                || lower.contains("use --cookies")
                || lower.contains("http error 401")
                || lower.contains("401: unauthorized")))
}

/// Return `true` when a failed operation without cookies should auto-retry with Firefox cookies.
pub fn can_auto_retry_with_firefox_cookies(url: &str, err: &str, options: &DownloadOptions) -> bool {
    if options.cookie_browser != CookieBrowser::None || !options.cookies_file.trim().is_empty() {
        return false;
    }
    (is_youtube_url(url) && is_youtube_bot_check_error(err))
        || (is_vimeo_url(url) && is_vimeo_login_required_error(err))
        || (is_instagram_url(url) && is_instagram_login_required_error(err))
}

/// Check whether a local Firefox profile with `cookies.sqlite` exists on this machine.
pub fn has_firefox_cookie_db() -> bool {
    let Some(roaming) = dirs::data_dir() else {
        return false;
    };
    let profiles = roaming.join("Mozilla").join("Firefox").join("Profiles");
    std::fs::read_dir(profiles)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.path().join("cookies.sqlite").is_file())
}

const DANGEROUS_EXTRA_FLAGS: &[&str] = &[
    "--exec",
    "--exec-before-download",
    "--config-location",
    "--config-locations",
    "--load-info-json",
    "--batch-file",
    "-a",
    "--plugin-dirs",
    "--paths",
    "-P",
    "--output",
    "-o",
    "--progress-template",
    "--netrc-cmd",
    "--alias",
    "--downloader",
    "--external-downloader",
    "--downloader-args",
    "--external-downloader-args",
    "--ffmpeg-location",
    "--use-postprocessor",
    "--print-to-file",
    "--cache-dir",
];

fn is_attached_dangerous_short_flag(tok: &str) -> bool {
    !tok.starts_with("--") && tok.len() > 2 && (tok.starts_with("-o") || tok.starts_with("-P") || tok.starts_with("-a"))
}

/// Strip high-risk command execution, external config, path redirection, and internal telemetry flags
/// from user-supplied `extra_args`.
pub fn sanitize_extra_args(tokens: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut skip_remaining: usize = 0;
    for tok in tokens {
        if skip_remaining > 0 {
            skip_remaining -= 1;
            continue;
        }
        if is_attached_dangerous_short_flag(&tok) {
            tracing::warn!("blocked unsafe attached extra_arg in yt-dlp invocation: {}", &tok[..2]);
            continue;
        }
        let flag = tok.split('=').next().unwrap_or(&tok);
        if DANGEROUS_EXTRA_FLAGS.contains(&flag) {
            tracing::warn!("blocked unsafe extra_arg in yt-dlp invocation: {flag}");
            let arity = match flag {
                "--alias" | "--print-to-file" => 2,
                _ => 1,
            };
            skip_remaining = if tok.contains('=') { arity - 1 } else { arity };
            continue;
        }
        out.push(tok);
    }
    out
}

/// Normalize an output template so it cannot escape `save_dir` via drive prefixes, leading slashes, or `..`.
pub fn sanitize_relative_output_template(tpl: &str) -> String {
    let trimmed = tpl.trim().trim_start_matches(['/', '\\']);
    let without_drive = if trimmed.as_bytes().get(1) == Some(&b':')
        && trimmed.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
    {
        trimmed[2..].trim_start_matches(['/', '\\'])
    } else {
        trimmed
    };
    without_drive
        .split(['/', '\\'])
        .filter(|seg| !seg.is_empty())
        .map(|seg| if seg.trim() == ".." { "_" } else { seg })
        .collect::<Vec<_>>()
        .join("/")
}

/// Mask password credentials inside a proxy URL for safe UI display and persistence.
pub fn mask_proxy_credentials(proxy: &str) -> String {
    let trimmed = proxy.trim();
    if let Ok(mut parsed) = reqwest::Url::parse(trimmed)
        && parsed.password().is_some()
    {
        let _ = parsed.set_password(Some("***"));
        return parsed.to_string();
    }
    trimmed.to_string()
}

/// Append `--js-runtimes <runtime>` for YouTube URLs so `yt-dlp` can solve JS `n`/`sig` challenges
/// even when `deno` is not installed (e.g. falling back to `node` or `bun`).
pub fn append_youtube_js_runtime_args(args: &mut Vec<String>, url: &str, extra_args: &[String]) {
    if !is_youtube_url(url) {
        return;
    }
    let user_specified = extra_args
        .iter()
        .any(|a| a == "--js-runtimes" || a.starts_with("--js-runtimes=") || a == "--no-js-runtimes");
    if !user_specified && let Some(rt) = detect_js_runtime() {
        args.push("--js-runtimes".to_string());
        args.push(rt.to_string());
    }
}

/// Automatically append site-specific default yt-dlp flags based on the URL host,
/// so normal users do not need to configure custom presets for known quirks.
fn append_domain_default_args(args: &mut Vec<String>, url: &str, extra_args: &[String]) {
    append_youtube_js_runtime_args(args, url, extra_args);

    if is_bilibili_url(url) && !has_add_header(extra_args, "range") {
        args.push("--add-headers".to_string());
        args.push("Range:bytes=0-".to_string());
    }
}

fn append_format_args(args: &mut Vec<String>, options: &DownloadOptions) {
    match options.quality_preset {
        QualityPreset::BestMp4 => {
            args.push("-f".to_string());
            args.push(
                "bv*[ext=mp4]+ba[ext=m4a]/bv*[ext=mp4]+ba[ext=mp4]/b[ext=mp4] / bv*[ext!=fmp4]+ba[ext!=fmp4]/b[ext!=fmp4]"
                    .to_string(),
            );
            args.push("--merge-output-format".to_string());
            args.push("mp4".to_string());
            args.push("--remux-video".to_string());
            args.push("mp4".to_string());
        }
        QualityPreset::BestMkv4K => {
            args.push("-f".to_string());
            args.push("bv*[ext!=fmp4]+ba[ext!=fmp4]/b[ext!=fmp4]".to_string());
            args.push("--merge-output-format".to_string());
            args.push("mkv".to_string());
        }
        QualityPreset::Compat1080p => {
            args.push("-f".to_string());
            args.push(compat_1080p_format_expr());
            args.push("--merge-output-format".to_string());
            args.push("mp4".to_string());
            args.push("--remux-video".to_string());
            args.push("mp4".to_string());
        }
        QualityPreset::AudioFlac => {
            args.push("-x".to_string());
            args.push("--audio-format".to_string());
            args.push("flac".to_string());
            args.push("--audio-quality".to_string());
            args.push(options.audio_quality.clone());
        }
        QualityPreset::AudioMp3 => {
            args.push("-x".to_string());
            args.push("--audio-format".to_string());
            args.push("mp3".to_string());
            args.push("--audio-quality".to_string());
            args.push(options.audio_quality.clone());
        }
        QualityPreset::AudioM4a => {
            args.push("-x".to_string());
            args.push("--audio-format".to_string());
            args.push("m4a".to_string());
            args.push("--audio-quality".to_string());
            args.push(options.audio_quality.clone());
        }
        QualityPreset::CustomFormat => {
            let expr = options.custom_format_expr.trim();
            if !expr.is_empty() {
                args.push("-f".to_string());
                args.push(expr.to_string());
            } else {
                match (&options.selected_video_format_id, &options.selected_audio_format_id) {
                    (Some(v), Some(a)) => {
                        args.push("-f".to_string());
                        args.push(format!("{v}+{a}"));
                    }
                    (Some(v), None) => {
                        args.push("-f".to_string());
                        args.push(v.clone());
                    }
                    (None, Some(a)) => {
                        args.push("-f".to_string());
                        args.push(a.clone());
                    }
                    (None, None) => {}
                }
            }
            if !expr.is_empty()
                || options.selected_video_format_id.is_some()
                || options.selected_audio_format_id.is_some()
            {
                args.push("--compat-options".to_string());
                args.push("allow-unsafe-ext".to_string());
            }

            if options.audio_extract {
                args.push("-x".to_string());
                if !options.audio_format.trim().is_empty() {
                    args.push("--audio-format".to_string());
                    args.push(options.audio_format.trim().to_string());
                }
                args.push("--audio-quality".to_string());
                args.push(options.audio_quality.clone());
            } else if !options.merge_output_format.trim().is_empty() {
                args.push("--merge-output-format".to_string());
                args.push(options.merge_output_format.trim().to_string());
            }
        }
    }
}

/// Build a `-f` format selector for 1080p MP4 compatibility across both
/// landscape (`height<=1080`) and vertical (`width<=1080`) videos, with an
/// unconstrained H.264/MP4 fallback when no stream matches the cap.
fn compat_1080p_format_expr() -> String {
    let filters = [
        "[height=1080]",
        "[width=1080][height>1080]",
        "[height<=1080]",
        "[width<=1080]",
        "",
    ];
    let mut branches = Vec::with_capacity(filters.len() * 11);
    for f in filters {
        branches.push(format!("bv*{f}[vcodec~='^(avc|h264)']+ba[acodec^=mp4a]"));
        branches.push(format!("bv*{f}[vcodec~='^(avc|h264)']+ba[acodec=aac]"));
        branches.push(format!("bv*{f}[vcodec~='^(avc|h264)']+ba[ext=m4a]"));
        branches.push(format!("bv*{f}[vcodec~='^(avc|h264)']+ba[ext=mp4]"));
        branches.push(format!("b{f}[vcodec~='^(avc|h264)'][acodec^=mp4a]"));
        branches.push(format!("b{f}[vcodec~='^(avc|h264)'][acodec=aac]"));
        branches.push(format!("b{f}[vcodec~='^(avc|h264)'][ext=mp4]"));
        branches.push(format!("bv*{f}[ext=mp4]+ba[ext=m4a]"));
        branches.push(format!("bv*{f}+ba"));
        branches.push(format!("b{f}[ext=mp4]"));
        branches.push(format!("b{f}"));
    }
    branches.join("/")
}

fn append_output_args(args: &mut Vec<String>, options: &DownloadOptions, url: &str) {
    let save_dir = options.save_dir.to_string_lossy();
    if !save_dir.trim().is_empty() {
        args.push("-P".to_string());
        args.push(save_dir.to_string());
    }

    if let Some(effective_tpl) = resolve_effective_output_template(options, url) {
        args.push("-o".to_string());
        args.push(effective_tpl);
    }

    if options.windows_filenames {
        args.push("--windows-filenames".to_string());
    }

    match options.overwrite_mode {
        OverwriteMode::AutoRename | OverwriteMode::SkipExisting => {
            args.push("--continue".to_string());
            args.push("--no-overwrites".to_string());
        }
        OverwriteMode::ForceOverwrite => {
            args.push("--force-overwrites".to_string());
        }
    }
}

fn append_subtitle_metadata_args(args: &mut Vec<String>, options: &DownloadOptions, has_ffmpeg: bool) {
    if options.write_subs {
        args.push("--write-subs".to_string());
    }
    if options.write_auto_subs {
        args.push("--write-auto-subs".to_string());
    }
    if (options.write_subs || options.write_auto_subs || options.embed_subs) && !options.sub_langs.trim().is_empty() {
        args.push("--sub-langs".to_string());
        args.push(options.sub_langs.trim().to_string());
    }
    if (options.write_subs || options.write_auto_subs)
        && !options.sub_format.trim().is_empty()
        && options.sub_format.trim() != "best"
    {
        let fmt = options.sub_format.trim();
        args.push("--sub-format".to_string());
        args.push(fmt.to_string());
        if has_ffmpeg {
            args.push("--convert-subs".to_string());
            args.push(fmt.to_string());
        }
    }
    if options.write_subs || options.write_auto_subs {
        args.push("--sleep-subtitles".to_string());
        args.push("2".to_string());
    }
    if options.embed_subs {
        args.push("--embed-subs".to_string());
    }
    if options.write_thumbnail {
        args.push("--write-thumbnail".to_string());
    }
    if options.embed_thumbnail {
        args.push("--embed-thumbnail".to_string());
    }
    if options.embed_metadata {
        args.push("--embed-metadata".to_string());
    }
    if options.embed_chapters {
        args.push("--embed-chapters".to_string());
    }
}

fn append_sponsorblock_and_cut_args(args: &mut Vec<String>, options: &DownloadOptions) {
    if !options.sponsorblock_categories.is_empty() {
        let joined = options.sponsorblock_categories.join(",");
        match options.sponsorblock_mode {
            SponsorBlockMode::Off => {}
            SponsorBlockMode::Mark => {
                args.push("--sponsorblock-mark".to_string());
                args.push(joined);
            }
            SponsorBlockMode::Remove => {
                args.push("--sponsorblock-remove".to_string());
                args.push(joined);
            }
        }
    }

    let raw_sec = options.download_sections.trim();
    if !raw_sec.is_empty() {
        let normalized = if raw_sec.starts_with('*') || !raw_sec.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            raw_sec.to_string()
        } else {
            format!("*{raw_sec}")
        };
        args.push("--download-sections".to_string());
        args.push(normalized);
    }

    if options.split_chapters {
        args.push("--split-chapters".to_string());
    }
    if options.force_keyframes_at_cuts {
        args.push("--force-keyframes-at-cuts".to_string());
    }
}

fn append_playlist_args(args: &mut Vec<String>, options: &DownloadOptions) {
    match options.playlist_mode {
        PlaylistMode::Auto => {}
        PlaylistMode::SingleVideo => args.push("--no-playlist".to_string()),
        PlaylistMode::FullPlaylist => args.push("--yes-playlist".to_string()),
    }

    let items = options.playlist_items.trim();
    if !items.is_empty() {
        args.push("--playlist-items".to_string());
        args.push(items.to_string());
    }
}

fn append_network_auth_args(
    args: &mut Vec<String>,
    options: &DownloadOptions,
    include_download_tuning: bool,
    for_display: bool,
) {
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
        let proxy_val = if for_display {
            mask_proxy_credentials(&options.proxy)
        } else {
            options.proxy.trim().to_string()
        };
        args.push(proxy_val);
    }

    if include_download_tuning {
        if options.concurrent_fragments > 1 {
            args.push("-N".to_string());
            args.push(options.concurrent_fragments.to_string());
        }
        if !options.rate_limit.trim().is_empty() {
            args.push("-r".to_string());
            args.push(options.rate_limit.trim().to_string());
        }
        let retries = options.retries.trim();
        if !retries.is_empty() && retries != "10" {
            args.push("-R".to_string());
            args.push(retries.to_string());
        }
    }
}

fn resolve_effective_output_template(options: &DownloadOptions, url: &str) -> Option<String> {
    let tpl = options.output_template.trim();
    if tpl.is_empty() {
        return None;
    }
    let effective_tpl = if tpl == "%(title)s [%(id)s].%(ext)s" {
        if crate::engine::prober::looks_like_direct_media_url(url) {
            "%(title)s.%(ext)s".to_string()
        } else {
            match options.quality_preset {
                QualityPreset::CustomFormat => "%(title)s [%(id)s] [%(format_id)s].%(ext)s".to_string(),
                _ => tpl.to_string(),
            }
        }
    } else {
        sanitize_relative_output_template(tpl)
    };
    (!effective_tpl.is_empty()).then_some(effective_tpl)
}

/// Strip Windows verbatim path prefixes (`\\?\` and `\\?\UNC\`) for user-facing display and shell tools.
pub(crate) fn display_path_without_verbatim(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(unc_rest) = s.strip_prefix(r"\\?\UNC\").or_else(|| s.strip_prefix(r"\\?\unc\")) {
        format!(r"\\{unc_rest}")
    } else {
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
    }
}

/// Return the current `win-ytdlp` executable path for copyable CLI previews.
pub fn current_win_ytdlp_exe_display() -> String {
    std::env::current_exe()
        .map(|p| display_path_without_verbatim(&p))
        .unwrap_or_else(|_| "win-ytdlp".to_string())
}

/// Build `win-ytdlp` CLI arguments matching `CliArgs` for the selected engine.
pub fn build_win_ytdlp_cli_args(url: &str, options: &DownloadOptions, engine_kind: EngineKind) -> Vec<String> {
    let mut args = Vec::new();
    if engine_kind == EngineKind::NativeHttp {
        args.push("--engine".to_string());
        args.push("native-http".to_string());
        let save_dir = options.save_dir.to_string_lossy();
        if !save_dir.trim().is_empty() {
            args.push("-P".to_string());
            args.push(save_dir.to_string());
        }
        if !options.proxy.trim().is_empty() {
            args.push("--proxy".to_string());
            args.push(mask_proxy_credentials(&options.proxy));
        }
        args.push(url.trim().to_string());
        return args;
    }

    let normalized_url = normalize_url_for_ytdlp(url);
    match options.quality_preset {
        QualityPreset::BestMp4 => {
            args.push("-f".to_string());
            args.push(
                "bv*[ext=mp4]+ba[ext=m4a]/bv*[ext=mp4]+ba[ext=mp4]/b[ext=mp4] / bv*[ext!=fmp4]+ba[ext!=fmp4]/b[ext!=fmp4]"
                    .to_string(),
            );
            args.push("--merge-output-format".to_string());
            args.push("mp4".to_string());
        }
        QualityPreset::BestMkv4K => {
            args.push("-f".to_string());
            args.push("bv*[ext!=fmp4]+ba[ext!=fmp4]/b[ext!=fmp4]".to_string());
            args.push("--merge-output-format".to_string());
            args.push("mkv".to_string());
        }
        QualityPreset::Compat1080p => {
            args.push("-f".to_string());
            args.push(compat_1080p_format_expr());
            args.push("--merge-output-format".to_string());
            args.push("mp4".to_string());
        }
        QualityPreset::AudioFlac => {
            args.push("-x".to_string());
            args.push("--audio-format".to_string());
            args.push("flac".to_string());
            args.push("--audio-quality".to_string());
            args.push(options.audio_quality.clone());
        }
        QualityPreset::AudioMp3 => {
            args.push("-x".to_string());
            args.push("--audio-format".to_string());
            args.push("mp3".to_string());
            args.push("--audio-quality".to_string());
            args.push(options.audio_quality.clone());
        }
        QualityPreset::AudioM4a => {
            args.push("-x".to_string());
            args.push("--audio-format".to_string());
            args.push("m4a".to_string());
            args.push("--audio-quality".to_string());
            args.push(options.audio_quality.clone());
        }
        QualityPreset::CustomFormat => {
            let expr = options.custom_format_expr.trim();
            if !expr.is_empty() {
                args.push("-f".to_string());
                args.push(expr.to_string());
            } else {
                match (&options.selected_video_format_id, &options.selected_audio_format_id) {
                    (Some(v), Some(a)) => {
                        args.push("-f".to_string());
                        args.push(format!("{v}+{a}"));
                    }
                    (Some(v), None) => {
                        args.push("-f".to_string());
                        args.push(v.clone());
                    }
                    (None, Some(a)) => {
                        args.push("-f".to_string());
                        args.push(a.clone());
                    }
                    (None, None) => {}
                }
            }
            if options.audio_extract {
                args.push("-x".to_string());
                if !options.audio_format.trim().is_empty() {
                    args.push("--audio-format".to_string());
                    args.push(options.audio_format.trim().to_string());
                }
                args.push("--audio-quality".to_string());
                args.push(options.audio_quality.clone());
            } else if !options.merge_output_format.trim().is_empty() {
                args.push("--merge-output-format".to_string());
                args.push(options.merge_output_format.trim().to_string());
            }
        }
    }

    let save_dir = options.save_dir.to_string_lossy();
    if !save_dir.trim().is_empty() {
        args.push("-P".to_string());
        args.push(save_dir.to_string());
    }
    if let Some(effective_tpl) = resolve_effective_output_template(options, &normalized_url) {
        args.push("-o".to_string());
        args.push(effective_tpl);
    }

    if options.write_subs {
        args.push("--write-subs".to_string());
    }
    if options.write_auto_subs {
        args.push("--write-auto-subs".to_string());
    }
    if (options.write_subs || options.write_auto_subs || options.embed_subs) && !options.sub_langs.trim().is_empty() {
        args.push("--sub-langs".to_string());
        args.push(options.sub_langs.trim().to_string());
    }
    if options.embed_subs {
        args.push("--embed-subs".to_string());
    }
    if options.embed_thumbnail {
        args.push("--embed-thumbnail".to_string());
    }
    if options.embed_metadata {
        args.push("--embed-metadata".to_string());
    }
    if options.embed_chapters {
        args.push("--embed-chapters".to_string());
    }

    append_sponsorblock_and_cut_args(&mut args, options);
    // `CliArgs` does not expose `--split-chapters` / `--force-keyframes-at-cuts` as standalone flags.
    args.retain(|a| a != "--split-chapters" && a != "--force-keyframes-at-cuts");

    append_playlist_args(&mut args, options);
    if options.playlist_mode == PlaylistMode::Auto
        && has_list_param(&normalized_url)
        && extract_current_video_id(&normalized_url).is_some()
    {
        args.push("--no-playlist".to_string());
    }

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
        args.push(mask_proxy_credentials(&options.proxy));
    }
    if options.concurrent_fragments > 1 {
        args.push("-N".to_string());
        args.push(options.concurrent_fragments.to_string());
    }
    if !options.rate_limit.trim().is_empty() {
        args.push("-r".to_string());
        args.push(options.rate_limit.trim().to_string());
    }

    if !options.extra_args.trim().is_empty() {
        let sanitized = sanitize_extra_args(split_shell_args(&options.extra_args));
        if !sanitized.is_empty() {
            let joined = sanitized
                .iter()
                .map(|tok| {
                    if tok.chars().any(char::is_whitespace) {
                        format!("\"{}\"", tok.replace('"', "\\\""))
                    } else {
                        tok.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            args.push("--extra-args".to_string());
            args.push(joined);
        }
    }

    args.push(normalized_url);
    args
}

/// Build the full copyable PowerShell-ready `win-ytdlp` CLI command preview using the current exe path.
pub fn build_win_ytdlp_command_preview(url: &str, options: &DownloadOptions, engine_kind: EngineKind) -> String {
    let exe = current_win_ytdlp_exe_display();
    let args = build_win_ytdlp_cli_args(url, options, engine_kind);
    format_powershell_command_preview(&exe, &args)
}

/// Build the copyable PowerShell-ready command preview matching the task actual execution engine:
/// - `EngineKind::NativeHttp`: runs `win-ytdlp.exe --engine native-http ...`
/// - `EngineKind::YtDlp`: runs the resolved `yt-dlp.exe` binary with exact `build_download_args`
pub fn build_task_command_preview(
    url: &str,
    options: &DownloadOptions,
    engine_kind: EngineKind,
    ytdlp_path: Option<&Path>,
    ffmpeg_path: Option<&Path>,
) -> String {
    match engine_kind {
        EngineKind::NativeHttp => build_win_ytdlp_command_preview(url, options, EngineKind::NativeHttp),
        EngineKind::YtDlp => {
            let ytdlp_exe = ytdlp_path
                .map(display_path_without_verbatim)
                .unwrap_or_else(|| "yt-dlp.exe".to_string());
            let args = build_download_args(url, options, ffmpeg_path, true);
            format_powershell_command_preview(&ytdlp_exe, &args)
        }
    }
}

/// Format an executable + argument list as a PowerShell-copyable command string.
pub fn format_powershell_command_preview(exe: &str, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    let quoted_exe = quote_arg(exe);
    if quoted_exe.starts_with('\'') {
        parts.push(format!("& {quoted_exe}"));
    } else {
        parts.push(quoted_exe);
    }
    for arg in args {
        parts.push(quote_arg(arg));
    }
    parts.join(" ")
}

/// Format an executable + argument list as a copyable shell command string.
pub fn format_command_preview(exe: &str, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(quote_arg(exe));
    for arg in args {
        parts.push(quote_arg(arg));
    }
    parts.join(" ")
}

fn quote_arg(arg: &str) -> String {
    if arg.is_empty()
        || arg
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '&' | '|' | '<' | '>' | '^' | '*' | '%' | '$' | '`'))
    {
        let escaped = arg.replace('\'', "''");
        format!("'{escaped}'")
    } else {
        arg.to_string()
    }
}

/// Split raw CLI flags respecting single and double quotes.
pub fn split_shell_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escape_next = false;

    for ch in input.chars() {
        if escape_next {
            current.push(ch);
            escape_next = false;
            continue;
        }
        match ch {
            '\\' if in_double => escape_next = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn builds_best_mp4_preview_command() {
        let opts = DownloadOptions {
            save_dir: PathBuf::from(r"C:\My Videos"),
            quality_preset: QualityPreset::BestMp4,
            embed_subs: true,
            sub_langs: "zh-Hans,en".to_string(),
            sponsorblock_mode: SponsorBlockMode::Remove,
            sponsorblock_categories: vec!["sponsor".to_string(), "intro".to_string()],
            download_sections: "00:01:00-00:02:30".to_string(),
            ..Default::default()
        };

        let args = build_download_args("https://youtu.be/abc", &opts, None, true);
        let cmd = format_command_preview("yt-dlp", &args);

        assert!(cmd.contains("--merge-output-format mp4"));
        assert!(cmd.contains("--embed-subs"));
        assert!(cmd.contains("--sponsorblock-remove sponsor,intro"));
        assert!(cmd.contains("--download-sections '*00:01:00-00:02:30'"));
        assert!(cmd.contains("-P 'C:\\My Videos'"));
        assert!(cmd.contains("-o '%(title)s [%(id)s].%(ext)s'"));
        assert!(cmd.ends_with("https://youtu.be/abc"));
    }

    #[test]
    fn builds_custom_stream_pair_and_extra_args() {
        let mut opts = DownloadOptions::default();
        opts.apply_preset(QualityPreset::CustomFormat);
        opts.selected_video_format_id = Some("137".to_string());
        opts.selected_audio_format_id = Some("140".to_string());
        opts.extra_args = "--referer \"https://example.com/a b\" --no-mtime".to_string();

        let args = build_download_args("https://example.com/v", &opts, None, true);
        assert!(args.windows(2).any(|w| w == ["-f", "137+140"]));
        assert!(args.windows(2).any(|w| w == ["--referer", "https://example.com/a b"]));
        assert!(args.contains(&"--no-mtime".to_string()));
    }

    #[test]
    fn appends_range_header_automatically_for_bilibili_urls() {
        let opts = DownloadOptions::default();

        for url in [
            "https://www.bilibili.com/video/BV1xx411c7mD",
            "https://m.bilibili.com/video/BV1xx411c7mD",
            "https://b23.tv/abc123",
        ] {
            let args = build_download_args(url, &opts, None, true);
            assert!(
                args.windows(2).any(|w| w == ["--add-headers", "Range:bytes=0-"]),
                "expected Range header for {url}, got {args:?}"
            );
        }

        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://notbilibili.com/video/123",
        ] {
            let args = build_download_args(url, &opts, None, true);
            assert!(
                !args.iter().any(|a| a.contains("Range:bytes=0-")),
                "did not expect Range header for {url}, got {args:?}"
            );
        }
    }

    #[test]
    fn avoids_duplicate_range_header_when_already_in_extra_args() {
        let mut opts = DownloadOptions {
            extra_args: "--add-headers \"Range:bytes=0-\"".to_string(),
            ..Default::default()
        };
        let args = build_download_args("https://www.bilibili.com/video/BV1xx411c7mD", &opts, None, true);
        let range_count = args
            .windows(2)
            .filter(|w| w == &["--add-headers", "Range:bytes=0-"])
            .count();
        assert_eq!(range_count, 1);

        // Other custom headers should not suppress the automatic Range header.
        opts.extra_args = "--add-headers \"Referer:https://www.bilibili.com\"".to_string();
        let args_with_referer = build_download_args("https://www.bilibili.com/video/BV1xx411c7mD", &opts, None, true);
        assert!(
            args_with_referer
                .windows(2)
                .any(|w| w == ["--add-headers", "Range:bytes=0-"])
        );
        assert!(
            args_with_referer
                .windows(2)
                .any(|w| w == ["--add-headers", "Referer:https://www.bilibili.com"])
        );
    }

    #[test]
    fn normalizes_localized_bilibili_urls_for_ytdlp() {
        assert_eq!(
            normalize_url_for_ytdlp("https://www.bilibili.com/ja/video/BV1HUyGzPEVU/?t=10&spm_id_from=333.1007"),
            "https://www.bilibili.com/video/BV1HUyGzPEVU/?t=10&spm_id_from=333.1007"
        );
        assert_eq!(
            normalize_url_for_ytdlp("https://www.bilibili.com/zh-Hant/video/BV1HUyGzPEVU/"),
            "https://www.bilibili.com/video/BV1HUyGzPEVU/"
        );
        assert_eq!(
            normalize_url_for_ytdlp("https://www.bilibili.com/en/bangumi/play/ep12345"),
            "https://www.bilibili.com/bangumi/play/ep12345"
        );
        // Normal URLs remain unchanged.
        assert_eq!(
            normalize_url_for_ytdlp("https://www.bilibili.com/video/BV1AjyXzEEyd?t=21.4"),
            "https://www.bilibili.com/video/BV1AjyXzEEyd?t=21.4"
        );
        assert_eq!(
            normalize_url_for_ytdlp("https://www.youtube.com/ja/watch?v=abc"),
            "https://www.youtube.com/ja/watch?v=abc"
        );

        let args = build_download_args(
            "https://www.bilibili.com/ja/video/BV1HUyGzPEVU/?t=10",
            &DownloadOptions::default(),
            None,
            true,
        );
        assert_eq!(
            args.last().map(String::as_str),
            Some("https://www.bilibili.com/video/BV1HUyGzPEVU/?t=10")
        );
        assert!(args.windows(2).any(|w| w == ["--add-headers", "Range:bytes=0-"]));
    }

    #[test]
    fn normalizes_soundcloud_popular_tracks_to_tracks() {
        assert_eq!(
            normalize_url_for_ytdlp("https://soundcloud.com/footloose-80s-band/popular-tracks"),
            "https://soundcloud.com/footloose-80s-band/tracks"
        );
        assert_eq!(
            normalize_url_for_ytdlp("https://m.soundcloud.com/footloose-80s-band/popular-tracks/"),
            "https://m.soundcloud.com/footloose-80s-band/tracks"
        );
        assert_eq!(
            normalize_url_for_ytdlp("https://soundcloud.com/footloose-80s-band/sets/popular-tracks"),
            "https://soundcloud.com/footloose-80s-band/sets/popular-tracks"
        );
    }

    #[test]
    fn detects_youtube_bot_check_and_firefox_retry_eligibility() {
        let bot_err =
            "ERROR: [youtube] 4jmeBMNdhlw: Sign in to confirm you’re not a bot. This helps protect our community.";
        assert!(is_youtube_bot_check_error(bot_err));
        assert!(is_youtube_bot_check_error("Sign in to confirm you're not a bot"));
        assert!(!is_youtube_bot_check_error("HTTP Error 404: Not Found"));

        let mut opts = DownloadOptions::default();
        assert!(can_auto_retry_with_firefox_cookies(
            "https://www.youtube.com/watch?v=4jmeBMNdhlw",
            bot_err,
            &opts,
        ));
        assert!(!can_auto_retry_with_firefox_cookies(
            "https://www.bilibili.com/video/BV1xx411c7mD",
            bot_err,
            &opts,
        ));

        opts.cookie_browser = CookieBrowser::Firefox;
        assert!(!can_auto_retry_with_firefox_cookies(
            "https://www.youtube.com/watch?v=4jmeBMNdhlw",
            bot_err,
            &opts,
        ));
    }

    #[test]
    fn detects_vimeo_login_required_and_firefox_retry_eligibility() {
        let vimeo_err = "ERROR: [vimeo] 76979871: The web client only works when logged-in. Use --cookies, --cookies-from-browser, --username and --password, --netrc-cmd, or --netrc (vimeo) to provide account credentials.";
        assert!(is_vimeo_login_required_error(vimeo_err));
        assert!(!is_vimeo_login_required_error("ERROR: This format is DRM protected"));
        assert!(!is_vimeo_login_required_error("HTTP Error 404: Not Found"));

        assert!(is_vimeo_url("https://vimeo.com/76979871"));
        assert!(is_vimeo_url("https://player.vimeo.com/video/76979871"));
        assert!(!is_vimeo_url("https://notvimeo.com/76979871"));

        let mut opts = DownloadOptions::default();
        assert!(can_auto_retry_with_firefox_cookies(
            "https://vimeo.com/76979871",
            vimeo_err,
            &opts,
        ));
        assert!(!can_auto_retry_with_firefox_cookies(
            "https://www.youtube.com/watch?v=4jmeBMNdhlw",
            vimeo_err,
            &opts,
        ));

        opts.cookie_browser = CookieBrowser::Firefox;
        assert!(!can_auto_retry_with_firefox_cookies(
            "https://vimeo.com/76979871",
            vimeo_err,
            &opts,
        ));
    }

    #[test]
    fn detects_instagram_login_required_and_firefox_retry_eligibility() {
        let ig_err = "ERROR: [Instagram] DXEqBtoDwZ7: This content isn't available to everyone: It can't be seen by certain audiences.";
        assert!(is_instagram_login_required_error(ig_err));
        assert!(is_instagram_login_required_error(
            "ERROR: [Instagram] abc: Requested content is not available, rate-limit reached or login required."
        ));
        assert!(is_instagram_login_required_error(
            "ERROR: [Instagram] DXEqBtoDwZ7: Video info extraction failed: HTTP Error 401: Unauthorized (caused by <HTTPError 401: Unauthorized>)"
        ));
        assert!(!is_instagram_login_required_error("HTTP Error 404: Not Found"));

        assert!(is_instagram_url("https://www.instagram.com/reel/DXEqBtoDwZ7/"));
        assert!(is_instagram_url("https://instagr.am/p/abc/"));
        assert!(!is_instagram_url("https://notinstagram.com/reel/abc/"));

        let mut opts = DownloadOptions::default();
        assert!(can_auto_retry_with_firefox_cookies(
            "https://www.instagram.com/reel/DXEqBtoDwZ7/",
            ig_err,
            &opts,
        ));
        assert!(!can_auto_retry_with_firefox_cookies(
            "https://www.youtube.com/watch?v=4jmeBMNdhlw",
            ig_err,
            &opts,
        ));

        opts.cookie_browser = CookieBrowser::Firefox;
        assert!(!can_auto_retry_with_firefox_cookies(
            "https://www.instagram.com/reel/DXEqBtoDwZ7/",
            ig_err,
            &opts,
        ));
    }

    #[test]
    fn dailymotion_video_with_playlist_is_not_truncated_on_probe_but_uses_no_playlist_on_download() {
        let opts = DownloadOptions::default();
        let dm_url = "https://www.dailymotion.com/video/x85nytw?playlist=x758o6";
        let probe_args = build_probe_args(dm_url, &opts);
        assert!(!probe_args.iter().any(|a| a == "--playlist-end"));

        let dl_args = build_download_args(dm_url, &opts, None, true);
        assert!(dl_args.iter().any(|a| a == "--no-playlist"));

        let yt_rd_url = "https://www.youtube.com/watch?v=KbI-PCrmHoM&list=RDKbI-PCrmHoM&start_radio=1";
        let yt_rd_probe_args = build_probe_args(yt_rd_url, &opts);
        assert!(yt_rd_probe_args.windows(2).any(|w| w == ["--playlist-end", "25"]));

        for untruncated_url in [
            "https://www.youtube.com/watch?v=p-Tc81WuCzQ&list=PLliocbKHJNwvQ9LRqhgAoS2f5BY4CDZgE",
            "https://www.youtube.com/playlist?list=PLliocbKHJNwvQ9LRqhgAoS2f5BY4CDZgE",
            "https://www.youtube.com/@channel/videos",
            "https://www.bilibili.com/video/BV1xx411c7mD",
        ] {
            let args = build_probe_args(untruncated_url, &opts);
            assert!(
                !args.iter().any(|a| a == "--playlist-end"),
                "did not expect --playlist-end for {untruncated_url}, got {args:?}"
            );
        }
    }

    #[test]
    fn compat_1080p_matches_avc_and_h264_with_1080p_fallback() {
        let mut opts = DownloadOptions::default();
        opts.apply_preset(QualityPreset::Compat1080p);
        let args = build_download_args("https://www.tiktok.com/@user/video/123", &opts, None, true);
        let pos = args.iter().position(|a| a == "-f").expect("missing -f flag");
        let expr = &args[pos + 1];
        assert!(expr.starts_with("bv*[height=1080][vcodec~='^(avc|h264)']"));
        assert!(expr.contains("/b[height=1080][ext=mp4]/b[height=1080]/"));
        assert!(expr.contains("/bv*[width=1080][height>1080][vcodec~='^(avc|h264)']"));
        assert!(expr.contains("/b[height<=1080][ext=mp4]/b[height<=1080]/"));
        assert!(expr.contains("/b[width<=1080][ext=mp4]/b[width<=1080]/"));
        assert!(expr.ends_with("/b[ext=mp4]/b"));

        let out_pos = args.iter().position(|a| a == "-o").expect("missing -o flag");
        assert_eq!(args[out_pos + 1], "%(title)s [%(id)s].%(ext)s");
    }

    #[test]
    fn sanitizes_extra_args_and_output_template_and_masks_proxy_in_preview() {
        let opts = DownloadOptions {
            extra_args:
                "--exec \"calc.exe\" --exec-before-download=whoami -P C:\\evil --add-headers Referer:https://a.com"
                    .to_string(),
            output_template: r"C:\Windows\..\..\evil/%(title)s.%(ext)s".to_string(),
            proxy: "http://alice:s3cr3t@127.0.0.1:7890".to_string(),
            ..Default::default()
        };

        let display_args = build_download_args("https://example.com/watch?v=1", &opts, None, true);
        assert!(
            !display_args
                .iter()
                .any(|a| a.contains("exec") || a.contains("calc") || a.contains("whoami"))
        );
        assert!(
            display_args
                .windows(2)
                .any(|w| w == ["--add-headers", "Referer:https://a.com"])
        );
        let out_pos = display_args.iter().position(|a| a == "-o").expect("missing -o");
        assert_eq!(display_args[out_pos + 1], "Windows/_/_/evil/%(title)s.%(ext)s");
        let proxy_pos = display_args
            .iter()
            .position(|a| a == "--proxy")
            .expect("missing --proxy");
        assert!(!display_args[proxy_pos + 1].contains("s3cr3t"));
        assert!(display_args[proxy_pos + 1].contains("***"));

        let exec_args = build_download_args("https://example.com/watch?v=1", &opts, None, false);
        let exec_proxy_pos = exec_args.iter().position(|a| a == "--proxy").expect("missing --proxy");
        assert_eq!(exec_args[exec_proxy_pos + 1], "http://alice:s3cr3t@127.0.0.1:7890");
    }

    #[test]
    fn builds_win_ytdlp_cli_preview_for_native_http_and_ytdlp() {
        let opts = DownloadOptions {
            save_dir: PathBuf::from(r"C:\tmp\download"),
            proxy: "http://user:pass@127.0.0.1:7890".to_string(),
            embed_thumbnail: true,
            ..Default::default()
        };

        let native_args = build_win_ytdlp_cli_args(
            "https://code.visualstudio.com/assets/updates/1_147/release-highlights.mp4",
            &opts,
            EngineKind::NativeHttp,
        );
        assert_eq!(
            native_args,
            vec![
                "--engine",
                "native-http",
                "-P",
                r"C:\tmp\download",
                "--proxy",
                "http://user:***@127.0.0.1:7890/",
                "https://code.visualstudio.com/assets/updates/1_147/release-highlights.mp4",
            ]
        );

        let cmd_with_spaces =
            format_powershell_command_preview(r"C:\Program Files\WinYtdlp\win-ytdlp.exe", &native_args);
        assert!(cmd_with_spaces.starts_with(r"& 'C:\Program Files\WinYtdlp\win-ytdlp.exe' --engine native-http -P "));

        let ytdlp_preview = build_task_command_preview(
            "https://youtu.be/abc",
            &opts,
            EngineKind::YtDlp,
            Some(Path::new(r"C:\Program Files\WinYtdlp\yt-dlp.exe")),
            Some(Path::new(r"C:\WinYtdlp\bin\ffmpeg.exe")),
        );
        assert!(ytdlp_preview.starts_with(r"& 'C:\Program Files\WinYtdlp\yt-dlp.exe' --ffmpeg-location "));
        assert!(ytdlp_preview.contains("--remux-video mp4"));
        assert!(ytdlp_preview.contains("-o '%(title)s [%(id)s].%(ext)s'"));

        let native_preview = build_task_command_preview(
            "https://code.visualstudio.com/assets/updates/1_147/release-highlights.mp4",
            &opts,
            EngineKind::NativeHttp,
            Some(Path::new(r"C:\WinYtdlp\bin\yt-dlp.exe")),
            None,
        );
        assert!(native_preview.contains("--engine native-http"));
        assert!(!native_preview.contains("yt-dlp.exe"));
    }

    #[test]
    fn sanitize_extra_args_blocks_attached_short_flags_and_newly_blocked_flags() {
        let raw = split_shell_args(
            r#"-oC:\evil\out.mp4 -PC:\evil -aurls.txt --netrc-cmd="whoami" --alias evil "--exec whoami" --downloader aria2c --external-downloader curl --downloader-args "-x 4" --ffmpeg-location C:\bin --use-postprocessor CustomPP --print-to-file title out.txt --cache-dir C:\tmp --live-from-start --sleep-interval 2"#,
        );
        let sanitized = sanitize_extra_args(raw);
        assert_eq!(sanitized, vec!["--live-from-start", "--sleep-interval", "2"]);
    }

    #[test]
    fn display_path_without_verbatim_handles_unc_and_drive_paths() {
        assert_eq!(
            display_path_without_verbatim(Path::new(r"\\?\C:\Users\demo\video.mp4")),
            r"C:\Users\demo\video.mp4"
        );
        assert_eq!(
            display_path_without_verbatim(Path::new(r"\\?\UNC\vmware-host\Shared Folders\ytdownload\video.mp4")),
            r"\\vmware-host\Shared Folders\ytdownload\video.mp4"
        );
        assert_eq!(
            display_path_without_verbatim(Path::new(r"\\?\unc\VBoxSvr\share\video.mp4")),
            r"\\VBoxSvr\share\video.mp4"
        );
        assert_eq!(
            display_path_without_verbatim(Path::new(r"Z:\ytdownload\video.mp4")),
            r"Z:\ytdownload\video.mp4"
        );
    }
}
