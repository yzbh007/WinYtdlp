use crate::models::{CompletionOutcome, TaskProgress};
use regex::Regex;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Parsed event produced from a single stdout/stderr line of `yt-dlp`.
#[derive(Debug, Clone, PartialEq)]
pub enum ParsedLine {
    Progress(TaskProgress),
    Stage(String),
    PostProcessing(String),
    Destination(PathBuf),
    AlreadyDownloaded(PathBuf),
    Log(String),
}

static STD_PROGRESS_RE: OnceLock<Regex> = OnceLock::new();
static FRAG_RE: OnceLock<Regex> = OnceLock::new();
static FFMPEG_PROGRESS_RE: OnceLock<Regex> = OnceLock::new();

fn std_progress_re() -> &'static Regex {
    STD_PROGRESS_RE.get_or_init(|| {
        Regex::new(
            r"\[download\]\s+(\d+(?:\.\d+)?)%\s+of\s+~?\s*([\d.]+)\s*([KMGT]?i?B)\s+at\s+([\d.]+|Unknown)\s*([KMGT]?i?B/s)?(?:\s+ETA\s+(\S+))?",
        )
        .expect("valid std progress regex")
    })
}

fn frag_re() -> &'static Regex {
    FRAG_RE.get_or_init(|| Regex::new(r"\(frag\s+(\d+)/(\d+)\)").expect("valid frag regex"))
}

fn ffmpeg_progress_re() -> &'static Regex {
    FFMPEG_PROGRESS_RE.get_or_init(|| {
        Regex::new(
            r"(?:^|\s)size=\s*(\d+(?:\.\d+)?)\s*([KMGT]?i?B)\s+time=\S+\s+bitrate=\s*(?:(\d+(?:\.\d+)?)\s*([kMG]?bits/s)|N/A)",
        )
        .expect("valid ffmpeg progress regex")
    })
}

const PROGRESS_PREFIX: &str = "__WINYTDLP__|";

/// Parse one output line from `yt-dlp` into structured progress, stage, or destination info.
pub fn parse_ytdlp_line(raw_line: &str) -> ParsedLine {
    let line = raw_line.trim();
    if line.is_empty() {
        return ParsedLine::Log(String::new());
    }

    if let Some(rest) = line.strip_prefix(PROGRESS_PREFIX)
        && let Some(progress) = parse_template_payload(rest)
    {
        return ParsedLine::Progress(progress);
    }

    if let Some(caps) = std_progress_re().captures(line) {
        let percent = caps
            .get(1)
            .and_then(|m| m.as_str().parse::<f32>().ok())
            .unwrap_or(0.0)
            .clamp(0.0, 100.0);

        let total_bytes = caps
            .get(2)
            .zip(caps.get(3))
            .and_then(|(num, unit)| parse_size_unit(num.as_str(), unit.as_str()));

        let downloaded_bytes = total_bytes
            .map(|total| ((total as f64) * (percent as f64 / 100.0)) as u64)
            .unwrap_or(0);

        let speed_bytes_per_sec = caps.get(4).zip(caps.get(5)).and_then(|(num, unit)| {
            let unit_clean = unit.as_str().trim_end_matches("/s");
            parse_size_unit(num.as_str(), unit_clean).map(|v| v as f64)
        });

        let eta_seconds = caps.get(6).and_then(|m| parse_eta_str(m.as_str()));

        let (fragment_index, fragment_count) = frag_re()
            .captures(line)
            .map(|fc| {
                (
                    fc.get(1).and_then(|m| m.as_str().parse::<u32>().ok()),
                    fc.get(2).and_then(|m| m.as_str().parse::<u32>().ok()),
                )
            })
            .unwrap_or((None, None));

        return ParsedLine::Progress(TaskProgress {
            percent,
            downloaded_bytes,
            total_bytes,
            speed_bytes_per_sec,
            eta_seconds,
            fragment_index,
            fragment_count,
            stage_label: "下载媒体流".to_string(),
            outcome_kind: CompletionOutcome::Normal,
        });
    }

    if let Some(rest) = line.strip_prefix("[MoveFiles] Moving file ") {
        let dest = if let Some((_, rhs)) = rest.split_once(r#"" to ""#) {
            trim_quotes(rhs)
        } else if let Some((_, rhs)) = rest.rsplit_once(" to ") {
            trim_quotes(rhs)
        } else {
            ""
        };
        if !dest.is_empty() {
            return ParsedLine::Destination(PathBuf::from(dest));
        }
    }
    if let Some(dest) = line.strip_prefix("[Merger] Merging formats into ") {
        let path = trim_quotes(dest);
        return ParsedLine::Destination(PathBuf::from(path));
    }
    if let Some(dest) = line.strip_prefix("[ExtractAudio] Destination: ") {
        return ParsedLine::Destination(PathBuf::from(trim_quotes(dest)));
    }
    if let Some(dest) = line.strip_prefix("[download] Destination: ") {
        return ParsedLine::Destination(PathBuf::from(trim_quotes(dest)));
    }
    if let Some(rest) = line.strip_prefix("[download] ")
        && let Some(path) = rest.strip_suffix(" has already been downloaded")
    {
        return ParsedLine::AlreadyDownloaded(PathBuf::from(trim_quotes(path)));
    }

    if line.starts_with("[Merger]") {
        return ParsedLine::PostProcessing("正在混流音视频 (ffmpeg)".to_string());
    }
    if line.starts_with("[VideoRemuxer]") {
        return ParsedLine::PostProcessing("正在转换视频容器 (ffmpeg)".to_string());
    }
    if line.starts_with("[ExtractAudio]") {
        return ParsedLine::PostProcessing("正在提取并转码音频".to_string());
    }
    if line.starts_with("[EmbedSubtitle]") {
        return ParsedLine::PostProcessing("正在内嵌字幕".to_string());
    }
    if line.starts_with("[EmbedThumbnail]") {
        return ParsedLine::PostProcessing("正在写入视频封面".to_string());
    }
    if line.starts_with("[Metadata]") || line.starts_with("[FFmpegMetadata]") {
        return ParsedLine::PostProcessing("正在写入媒体元数据".to_string());
    }
    if line.starts_with("[SponsorBlock]") || line.starts_with("[ModifyChapters]") {
        return ParsedLine::PostProcessing("正在处理 SponsorBlock 章节/剪辑".to_string());
    }
    if line.starts_with("[SplitChapters]") {
        return ParsedLine::PostProcessing("正在按章节拆分视频".to_string());
    }

    if let Some(rest) = line.strip_prefix("[download] Sleeping ") {
        let secs = rest
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<f64>().ok())
            .map(|v| {
                if (v.fract()).abs() < 0.05 {
                    format!("{:.0}", v)
                } else {
                    format!("{:.1}", v)
                }
            })
            .unwrap_or_else(|| "数".to_string());
        return ParsedLine::Stage(format!("站点要求等待 {secs} 秒..."));
    }
    if line.starts_with("[info] Downloading video thumbnail") {
        return ParsedLine::Stage("正在下载视频封面...".to_string());
    }
    if line.contains("Extracting URL:")
        || line.contains("Downloading webpage")
        || line.contains("Solving JS challenges")
        || line.contains("Downloading m3u8 information")
    {
        return ParsedLine::Stage("正在解析视频流信息...".to_string());
    }

    let tail = line.rsplit('\r').map(str::trim).find(|s| !s.is_empty()).unwrap_or(line);
    if let Some(caps) = ffmpeg_progress_re().captures(tail)
        && let Some(downloaded_bytes) = caps
            .get(1)
            .zip(caps.get(2))
            .and_then(|(n, u)| parse_size_unit(n.as_str(), u.as_str()))
    {
        let speed_bytes_per_sec = caps.get(3).zip(caps.get(4)).and_then(|(n, u)| {
            let val = n.as_str().parse::<f64>().ok()?;
            let mult = match u.as_str() {
                "bits/s" => 1.0 / 8.0,
                "kbits/s" => 1_000.0 / 8.0,
                "Mbits/s" => 1_000_000.0 / 8.0,
                "Gbits/s" => 1_000_000_000.0 / 8.0,
                _ => return None,
            };
            Some(val * mult)
        });
        return ParsedLine::Progress(TaskProgress {
            percent: 0.0,
            downloaded_bytes,
            total_bytes: None,
            speed_bytes_per_sec,
            eta_seconds: None,
            fragment_index: None,
            fragment_count: None,
            stage_label: "正在通过 ffmpeg 下载媒体流".to_string(),
            outcome_kind: CompletionOutcome::Normal,
        });
    }

    ParsedLine::Log(line.to_string())
}

fn parse_template_payload(payload: &str) -> Option<TaskProgress> {
    let parts: Vec<&str> = payload.split('|').collect();
    if parts.len() < 7 {
        return None;
    }
    let raw_percent = parts[0]
        .trim()
        .trim_end_matches('%')
        .parse::<f32>()
        .ok()
        .unwrap_or(0.0)
        .clamp(0.0, 100.0);

    let downloaded_bytes = parse_opt_u64(parts[1]).unwrap_or(0);
    let total_bytes = parse_opt_u64(parts[2]);
    let speed_bytes_per_sec = parse_opt_f64(parts[3]);
    let eta_seconds = parse_opt_u64(parts[4]);
    let fragment_index = parse_opt_u64(parts[5]).map(|v| v as u32);
    let fragment_count = parse_opt_u64(parts[6]).map(|v| v as u32);

    // For fragmented streams (HLS/DASH), yt-dlp often reports 100.0% for the first fragment
    // when total_bytes is unknown. Use fragment_index / fragment_count instead so the bar
    // never jumps straight to 100% at the start of a multi-fragment download.
    let percent = if let (Some(fi), Some(fc)) = (fragment_index, fragment_count)
        && fc > 1
        && fi < fc
        && (total_bytes.is_none() || raw_percent >= 99.9)
    {
        ((fi as f32 / fc as f32) * 100.0).clamp(0.0, 99.9)
    } else if let Some(total) = total_bytes
        && total > 0
        && raw_percent >= 99.9
        && downloaded_bytes < total
    {
        ((downloaded_bytes as f64 / total as f64) * 100.0).clamp(0.0, 99.9) as f32
    } else {
        raw_percent
    };

    Some(TaskProgress {
        percent,
        downloaded_bytes,
        total_bytes,
        speed_bytes_per_sec,
        eta_seconds,
        fragment_index,
        fragment_count,
        stage_label: "下载媒体流".to_string(),
        outcome_kind: CompletionOutcome::Normal,
    })
}

fn parse_opt_u64(s: &str) -> Option<u64> {
    let t = s.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("na") || t.eq_ignore_ascii_case("none") {
        return None;
    }
    t.parse::<f64>().ok().map(|v| v.max(0.0) as u64)
}

fn parse_opt_f64(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("na") || t.eq_ignore_ascii_case("none") {
        return None;
    }
    t.parse::<f64>().ok()
}

fn parse_size_unit(num_str: &str, unit: &str) -> Option<u64> {
    let val = num_str.parse::<f64>().ok()?;
    let mult: f64 = match unit.to_ascii_lowercase().as_str() {
        "b" => 1.0,
        "kib" => 1024.0,
        "kb" => 1000.0,
        "mib" => 1024.0 * 1024.0,
        "mb" => 1000.0 * 1000.0,
        "gib" => 1024.0 * 1024.0 * 1024.0,
        "gb" => 1000.0 * 1000.0 * 1000.0,
        "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        "tb" => 1000.0 * 1000.0 * 1000.0 * 1000.0,
        _ => return None,
    };
    Some((val * mult) as u64)
}

fn parse_eta_str(raw: &str) -> Option<u64> {
    let clean = raw.trim();
    if clean.eq_ignore_ascii_case("unknown") || clean.is_empty() {
        return None;
    }
    let nums: Vec<u64> = clean.split(':').filter_map(|p| p.parse::<u64>().ok()).collect();
    match nums.as_slice() {
        [s] => Some(*s),
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

fn trim_quotes(s: &str) -> &str {
    s.trim().trim_matches('"').trim_matches('\'')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_template_line() {
        let line = "__WINYTDLP__| 42.5%|53687091|126322567|8388608.0|9|12|30";
        match parse_ytdlp_line(line) {
            ParsedLine::Progress(p) => {
                assert!((p.percent - 42.5).abs() < 0.01);
                assert_eq!(p.downloaded_bytes, 53_687_091);
                assert_eq!(p.total_bytes, Some(126_322_567));
                assert_eq!(p.speed_bytes_per_sec, Some(8_388_608.0));
                assert_eq!(p.eta_seconds, Some(9));
                assert_eq!(p.fragment_index, Some(12));
                assert_eq!(p.fragment_count, Some(30));
            }
            other => panic!("unexpected parsed variant: {other:?}"),
        }
    }

    #[test]
    fn parses_standard_progress_and_merger() {
        let line = "[download]  64.0% of  100.00MiB at   10.00MiB/s ETA 00:04 (frag 3/10)";
        match parse_ytdlp_line(line) {
            ParsedLine::Progress(p) => {
                assert!((p.percent - 64.0).abs() < 0.01);
                assert_eq!(p.eta_seconds, Some(4));
                assert_eq!(p.fragment_index, Some(3));
                assert_eq!(p.fragment_count, Some(10));
            }
            other => panic!("unexpected parsed variant: {other:?}"),
        }

        let merge_line = r#"[Merger] Merging formats into "C:\Downloads\demo.mp4""#;
        match parse_ytdlp_line(merge_line) {
            ParsedLine::Destination(path) => {
                assert_eq!(path, PathBuf::from(r"C:\Downloads\demo.mp4"));
            }
            other => panic!("unexpected parsed variant: {other:?}"),
        }

        let move_line =
            r#"[MoveFiles] Moving file "C:\Downloads\.winytdlp_tmp\123\demo.mp4" to "C:\Downloads\demo.mp4""#;
        match parse_ytdlp_line(move_line) {
            ParsedLine::Destination(path) => {
                assert_eq!(path, PathBuf::from(r"C:\Downloads\demo.mp4"));
            }
            other => panic!("unexpected parsed variant: {other:?}"),
        }

        let move_with_to_in_title = r#"[MoveFiles] Moving file "D:\cook video\ytdownloads\.winytdlp_tmp\123\it's going to be great [1].mp4" to "D:\cook video\ytdownloads\it's going to be great [1].mp4""#;
        match parse_ytdlp_line(move_with_to_in_title) {
            ParsedLine::Destination(path) => {
                assert_eq!(
                    path,
                    PathBuf::from(r"D:\cook video\ytdownloads\it's going to be great [1].mp4")
                );
            }
            other => panic!("unexpected parsed variant: {other:?}"),
        }
    }

    #[test]
    fn parses_ffmpeg_live_progress() {
        let line = "frame= 1240 fps= 30 q=-1.0 size=   56320KiB time=00:05:12.30 bitrate=1476.8kbits/s speed=1.00x";
        match parse_ytdlp_line(line) {
            ParsedLine::Progress(p) => {
                assert_eq!(p.percent, 0.0);
                assert_eq!(p.downloaded_bytes, 56_320 * 1024);
                assert_eq!(p.total_bytes, None);
                assert!(p.speed_bytes_per_sec.is_some());
                assert!(p.stage_label.contains("ffmpeg"));
            }
            other => panic!("unexpected parsed variant: {other:?}"),
        }
    }

    #[test]
    fn parses_prepare_stages_and_site_sleep() {
        assert_eq!(
            parse_ytdlp_line("[download] Sleeping 6.00 seconds as required by the site..."),
            ParsedLine::Stage("站点要求等待 6 秒...".to_string())
        );
        assert_eq!(
            parse_ytdlp_line("[info] Downloading video thumbnail 41 ..."),
            ParsedLine::Stage("正在下载视频封面...".to_string())
        );
        assert_eq!(
            parse_ytdlp_line("[youtube] [jsc:node] Solving JS challenges using node"),
            ParsedLine::Stage("正在解析视频流信息...".to_string())
        );
    }
}
