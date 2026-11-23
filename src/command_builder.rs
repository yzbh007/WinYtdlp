use std::path::Path;

use crate::config::{DownloadOptions, OverwriteMode, PlaylistMode, QualityPreset, SponsorBlockMode};
use crate::models::{extract_url_query_param, has_list_param};

/// Internal marker prefix used with `--progress-template` for structured telemetry parsing.
pub const PROGRESS_MARKER: &str = "__WINYTDLP__";

/// Build arguments for probing media metadata (`--dump-single-json`).
pub fn build_probe_args(url: &str, options: &DownloadOptions) -> Vec<String> {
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
        && has_list_param(url)
    {
        args.push("--playlist-end".to_string());
        args.push(end.to_string());
    }
    append_network_auth_args(&mut args, options, false);

    args.push(url.to_string());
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
    append_output_args(&mut args, options, url);
    append_subtitle_metadata_args(&mut args, options);
    append_sponsorblock_and_cut_args(&mut args, options);
    append_playlist_args(&mut args, options);
    if options.playlist_mode == PlaylistMode::Auto
        && has_list_param(url)
        && extract_url_query_param(url, "v").is_some()
    {
        args.push("--no-playlist".to_string());
    }
    append_network_auth_args(&mut args, options, true);

    if !options.extra_args.trim().is_empty() {
        args.extend(split_shell_args(&options.extra_args));
    }

    args.push(url.to_string());
    args
}

fn append_format_args(args: &mut Vec<String>, options: &DownloadOptions) {
    match options.quality_preset {
        QualityPreset::BestMp4 => {
            args.push("-f".to_string());
            args.push("bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4] / bv*+ba/b".to_string());
            args.push("--merge-output-format".to_string());
            args.push("mp4".to_string());
        }
        QualityPreset::BestMkv4K => {
            args.push("-f".to_string());
            args.push("bv*+ba/b".to_string());
            args.push("--merge-output-format".to_string());
            args.push("mkv".to_string());
        }
        QualityPreset::Compat1080p => {
            args.push("-f".to_string());
            args.push("bv*[height<=1080][vcodec^=avc]+ba[acodec^=mp4a]/b[height<=1080]".to_string());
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
                match (
                    &options.selected_video_format_id,
                    &options.selected_audio_format_id,
                ) {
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
}

fn append_output_args(args: &mut Vec<String>, options: &DownloadOptions, url: &str) {
    let save_dir = options.save_dir.to_string_lossy();
    if !save_dir.trim().is_empty() {
        args.push("-P".to_string());
        args.push(save_dir.to_string());
    }

    let tpl = options.output_template.trim();
    if !tpl.is_empty() {
        let effective_tpl = if tpl == "%(title)s [%(id)s].%(ext)s" {
            if crate::engine::prober::looks_like_direct_media_url(url) {
                "%(title)s.%(ext)s"
            } else {
                match options.quality_preset {
                    QualityPreset::CustomFormat => "%(title)s [%(id)s] [%(format_id)s].%(ext)s",
                    QualityPreset::Compat1080p => "%(title)s [%(id)s] [1080p].%(ext)s",
                    QualityPreset::BestMkv4K => "%(title)s [%(id)s] [4K].%(ext)s",
                    _ => tpl,
                }
            }
        } else {
            tpl
        };
        args.push("-o".to_string());
        args.push(effective_tpl.to_string());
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

fn append_subtitle_metadata_args(args: &mut Vec<String>, options: &DownloadOptions) {
    if options.write_subs {
        args.push("--write-subs".to_string());
    }
    if options.write_auto_subs {
        args.push("--write-auto-subs".to_string());
    }
    if (options.write_subs || options.write_auto_subs || options.embed_subs)
        && !options.sub_langs.trim().is_empty()
    {
        args.push("--sub-langs".to_string());
        args.push(options.sub_langs.trim().to_string());
    }
    if (options.write_subs || options.write_auto_subs)
        && !options.sub_format.trim().is_empty()
        && options.sub_format.trim() != "best"
    {
        args.push("--sub-format".to_string());
        args.push(options.sub_format.trim().to_string());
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
        args.push(options.proxy.trim().to_string());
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
            .any(|c| c.is_whitespace() || matches!(c, '"' | '&' | '|' | '<' | '>' | '^' | '*'))
    {
        let escaped = arg.replace('"', "\\\"");
        format!("\"{escaped}\"")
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
        assert!(cmd.contains("--download-sections \"*00:01:00-00:02:30\""));
        assert!(cmd.contains("-P \"C:\\My Videos\""));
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
}
