use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use uuid::Uuid;

use crate::config::DownloadOptions;

/// Supported download execution backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngineKind {
    YtDlp,
    NativeHttp,
}

impl EngineKind {
    pub fn label(self) -> &'static str {
        match self {
            EngineKind::YtDlp => "yt-dlp",
            EngineKind::NativeHttp => "Rust HTTP",
        }
    }
}

/// Lifecycle state of a download task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskStatus {
    Queued,
    Probing,
    Downloading,
    PostProcessing(String),
    Paused,
    Completed,
    FileLocked {
        target_path: PathBuf,
        temp_path: Option<PathBuf>,
    },
    Failed(String),
    Cancelled,
}

impl TaskStatus {
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::PostProcessing(_)
        )
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            TaskStatus::Completed
                | TaskStatus::FileLocked { .. }
                | TaskStatus::Failed(_)
                | TaskStatus::Cancelled
        )
    }

    pub fn display_label(&self) -> String {
        match self {
            TaskStatus::Queued => "排队中".to_string(),
            TaskStatus::Probing => "解析中".to_string(),
            TaskStatus::Downloading => "下载中".to_string(),
            TaskStatus::PostProcessing(stage) => format!("后处理: {stage}"),
            TaskStatus::Paused => "已暂停".to_string(),
            TaskStatus::Completed => "已完成".to_string(),
            TaskStatus::FileLocked { .. } => "文件被占用".to_string(),
            TaskStatus::Failed(_) => "下载失败".to_string(),
            TaskStatus::Cancelled => "已取消".to_string(),
        }
    }
}

/// Real-time progress metrics emitted by yt-dlp or the native HTTP engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskProgress {
    pub percent: f32,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bytes_per_sec: Option<f64>,
    pub eta_seconds: Option<u64>,
    pub fragment_index: Option<u32>,
    pub fragment_count: Option<u32>,
    pub stage_label: String,
}

impl Default for TaskProgress {
    fn default() -> Self {
        Self {
            percent: 0.0,
            downloaded_bytes: 0,
            total_bytes: None,
            speed_bytes_per_sec: None,
            eta_seconds: None,
            fragment_index: None,
            fragment_count: None,
            stage_label: "等待调度".to_string(),
        }
    }
}

/// Single media stream/format entry parsed from yt-dlp JSON metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatInfo {
    pub format_id: String,
    pub ext: String,
    pub resolution: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    pub abr: Option<f64>,
    pub vbr: Option<f64>,
    pub tbr: Option<f64>,
    pub filesize: Option<u64>,
    pub filesize_approx: Option<u64>,
    pub dynamic_range: Option<String>,
    pub format_note: Option<String>,
    pub language: Option<String>,
    pub protocol: Option<String>,
    pub url: Option<String>,
}

impl FormatInfo {
    pub fn has_video(&self) -> bool {
        self.vcodec
            .as_deref()
            .map(|v| !v.is_empty() && v != "none")
            .unwrap_or(false)
    }

    pub fn has_audio(&self) -> bool {
        self.acodec
            .as_deref()
            .map(|a| !a.is_empty() && a != "none")
            .unwrap_or(false)
    }

    pub fn is_video_only(&self) -> bool {
        self.has_video() && !self.has_audio()
    }

    pub fn is_audio_only(&self) -> bool {
        !self.has_video() && self.has_audio()
    }

    pub fn is_combined(&self) -> bool {
        self.has_video() && self.has_audio()
    }

    pub fn effective_size(&self) -> Option<u64> {
        self.filesize.or(self.filesize_approx)
    }

    pub fn kind_label(&self) -> &'static str {
        match (self.has_video(), self.has_audio()) {
            (true, true) => "音视频封装",
            (true, false) => "纯视频流",
            (false, true) => "纯音频流",
            (false, false) => "未知/分镜",
        }
    }

    pub fn resolution_display(&self) -> String {
        if let (Some(w), Some(h)) = (self.width, self.height) {
            format!("{w}x{h}")
        } else if let Some(res) = &self.resolution {
            if !res.is_empty() && res != "audio only" {
                res.clone()
            } else if self.is_audio_only() {
                "纯音频".to_string()
            } else {
                "-".to_string()
            }
        } else if self.is_audio_only() {
            "纯音频".to_string()
        } else {
            "-".to_string()
        }
    }

    pub fn codec_display(&self) -> String {
        let v = self
            .vcodec
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "none");
        let a = self
            .acodec
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "none");
        match (v, a) {
            (Some(vc), Some(ac)) => format!("{vc} + {ac}"),
            (Some(vc), None) => vc.to_string(),
            (None, Some(ac)) => ac.to_string(),
            (None, None) => "-".to_string(),
        }
    }

    pub fn bitrate_display(&self) -> String {
        if let Some(tbr) = self.tbr {
            format!("{tbr:.0} kbps")
        } else if let Some(vbr) = self.vbr {
            format!("{vbr:.0} kbps")
        } else if let Some(abr) = self.abr {
            format!("{abr:.0} kbps")
        } else {
            "-".to_string()
        }
    }
}

/// Subtitle stream metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleTrack {
    pub ext: String,
    pub name: Option<String>,
    pub url: Option<String>,
}

/// Entry inside a probed playlist or multi-part video.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistEntry {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub url: String,
    pub duration: Option<f64>,
    pub uploader: Option<String>,
    pub thumbnail: Option<String>,
    pub selected: bool,
}

/// Complete probed media metadata for a URL (single video, playlist, or direct HTTP link).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoInfo {
    pub id: String,
    pub title: String,
    pub uploader: Option<String>,
    pub channel: Option<String>,
    pub duration: Option<f64>,
    pub duration_string: Option<String>,
    pub view_count: Option<u64>,
    pub like_count: Option<u64>,
    pub upload_date: Option<String>,
    pub webpage_url: String,
    pub extractor: Option<String>,
    pub extractor_key: Option<String>,
    pub thumbnail: Option<String>,
    pub description: Option<String>,
    pub is_live: bool,
    pub formats: Vec<FormatInfo>,
    pub subtitles: BTreeMap<String, Vec<SubtitleTrack>>,
    pub automatic_captions: BTreeMap<String, Vec<SubtitleTrack>>,
    pub entries: Vec<PlaylistEntry>,
    pub is_playlist: bool,
    pub playlist_title: Option<String>,
    pub playlist_count: Option<usize>,
    pub engine_hint: EngineKind,
}

impl VideoInfo {
    /// Parse `yt-dlp --dump-single-json` output into `VideoInfo`.
    pub fn from_ytdlp_json(value: &Value, fallback_url: &str) -> anyhow::Result<Self> {
        let obj = value
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("yt-dlp 返回的 JSON 根节点不是对象"))?;

        let str_field = |k: &str| -> Option<String> {
            obj.get(k)
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
        };

        let entries_raw = obj.get("entries").and_then(|v| v.as_array());
        let is_playlist = obj
            .get("_type")
            .and_then(|v| v.as_str())
            .map(|t| t == "playlist" || t == "multi_video")
            .unwrap_or(false)
            || entries_raw.is_some();

        let mut entries = Vec::new();
        if let Some(arr) = entries_raw {
            for (idx, item) in arr.iter().enumerate() {
                if item.is_null() {
                    continue;
                }
                let entry_id = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let entry_title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("未命名条目")
                    .to_string();
                let entry_url = item
                    .get("webpage_url")
                    .or_else(|| item.get("url"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(fallback_url)
                    .to_string();
                let entry_duration = item.get("duration").and_then(|v| v.as_f64());
                let entry_uploader = item
                    .get("uploader")
                    .or_else(|| item.get("channel"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let entry_thumb = item
                    .get("thumbnail")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());

                entries.push(PlaylistEntry {
                    index: idx + 1,
                    id: entry_id,
                    title: entry_title,
                    url: entry_url,
                    duration: entry_duration,
                    uploader: entry_uploader,
                    thumbnail: entry_thumb,
                    selected: true,
                });
            }
        }

        let mut formats = Vec::new();
        if let Some(arr) = obj.get("formats").and_then(|v| v.as_array()) {
            for item in arr {
                let format_id = item
                    .get("format_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if format_id.is_empty() {
                    continue;
                }
                let ext = item
                    .get("ext")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_string();
                formats.push(FormatInfo {
                    format_id,
                    ext,
                    resolution: item
                        .get("resolution")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    width: item.get("width").and_then(|v| v.as_u64()).map(|n| n as u32),
                    height: item
                        .get("height")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u32),
                    fps: item.get("fps").and_then(|v| v.as_f64()),
                    vcodec: item
                        .get("vcodec")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    acodec: item
                        .get("acodec")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    abr: item.get("abr").and_then(|v| v.as_f64()),
                    vbr: item.get("vbr").and_then(|v| v.as_f64()),
                    tbr: item.get("tbr").and_then(|v| v.as_f64()),
                    filesize: item.get("filesize").and_then(|v| v.as_u64()),
                    filesize_approx: item.get("filesize_approx").and_then(|v| v.as_u64()),
                    dynamic_range: item
                        .get("dynamic_range")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    format_note: item
                        .get("format_note")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    language: item
                        .get("language")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    protocol: item
                        .get("protocol")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    url: item
                        .get("url")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                });
            }
        }

        // Sort formats from highest resolution/bitrate down for easy selection.
        formats.sort_by(|a, b| {
            let ha = a.height.unwrap_or(0);
            let hb = b.height.unwrap_or(0);
            hb.cmp(&ha)
                .then_with(|| {
                    b.tbr
                        .unwrap_or(0.0)
                        .partial_cmp(&a.tbr.unwrap_or(0.0))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| a.format_id.cmp(&b.format_id))
        });

        let subtitles = parse_subtitles_map(obj.get("subtitles"));
        let automatic_captions = parse_subtitles_map(obj.get("automatic_captions"));

        let playlist_title = if is_playlist { str_field("title") } else { None };
        let title = str_field("title")
            .or_else(|| str_field("fulltitle"))
            .unwrap_or_else(|| fallback_url.to_string());

        let webpage_url = str_field("webpage_url")
            .or_else(|| str_field("original_url"))
            .unwrap_or_else(|| fallback_url.to_string());

        let playlist_count = obj
            .get("playlist_count")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .or_else(|| (!entries.is_empty()).then_some(entries.len()));

        Ok(Self {
            id: str_field("id").unwrap_or_else(|| "unknown".to_string()),
            title,
            uploader: str_field("uploader").or_else(|| str_field("uploader_id")),
            channel: str_field("channel"),
            duration: obj.get("duration").and_then(|v| v.as_f64()),
            duration_string: str_field("duration_string"),
            view_count: obj.get("view_count").and_then(|v| v.as_u64()),
            like_count: obj.get("like_count").and_then(|v| v.as_u64()),
            upload_date: str_field("upload_date"),
            webpage_url,
            extractor: str_field("extractor"),
            extractor_key: str_field("extractor_key"),
            thumbnail: str_field("thumbnail"),
            description: str_field("description"),
            is_live: obj.get("is_live").and_then(|v| v.as_bool()).unwrap_or(false),
            formats,
            subtitles,
            automatic_captions,
            entries,
            is_playlist,
            playlist_title,
            playlist_count,
            engine_hint: EngineKind::YtDlp,
        })
    }

    pub fn formatted_duration(&self) -> String {
        if let Some(s) = &self.duration_string {
            return s.clone();
        }
        match self.duration {
            Some(sec) => format_duration(sec),
            None => "--:--".to_string(),
        }
    }

    pub fn best_resolution_label(&self) -> String {
        let max_h = self.formats.iter().filter_map(|f| f.height).max();
        match max_h {
            Some(h) if h >= 2160 => format!("{h}p (4K)"),
            Some(h) if h >= 1440 => format!("{h}p (2K)"),
            Some(h) => format!("{h}p"),
            None => "未知".to_string(),
        }
    }

    pub fn subtitle_languages(&self) -> Vec<String> {
        let mut langs: Vec<String> = self.subtitles.keys().cloned().collect();
        for key in self.automatic_captions.keys() {
            if !langs.contains(key) {
                langs.push(key.clone());
            }
        }
        langs
    }
}

fn parse_subtitles_map(val: Option<&Value>) -> BTreeMap<String, Vec<SubtitleTrack>> {
    let mut map = BTreeMap::new();
    let Some(obj) = val.and_then(|v| v.as_object()) else {
        return map;
    };
    for (lang, arr_val) in obj {
        let Some(arr) = arr_val.as_array() else {
            continue;
        };
        let tracks = arr
            .iter()
            .filter_map(|item| {
                let ext = item.get("ext")?.as_str()?.to_string();
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let url = item
                    .get("url")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                Some(SubtitleTrack { ext, name, url })
            })
            .collect();
        map.insert(lang.clone(), tracks);
    }
    map
}

/// Active or queued download task displayed in the Queue tab.
#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub id: Uuid,
    pub url: String,
    pub title: String,
    pub extractor: Option<String>,
    pub thumbnail: Option<String>,
    pub options: DownloadOptions,
    pub command_preview: String,
    pub status: TaskStatus,
    pub progress: TaskProgress,
    pub output_path: Option<PathBuf>,
    pub logs: VecDeque<String>,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub engine_kind: EngineKind,
    pub show_logs: bool,
}

impl DownloadTask {
    pub fn new(
        url: String,
        title: String,
        extractor: Option<String>,
        thumbnail: Option<String>,
        options: DownloadOptions,
        command_preview: String,
        engine_kind: EngineKind,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            url,
            title,
            extractor,
            thumbnail,
            options,
            command_preview,
            status: TaskStatus::Queued,
            progress: TaskProgress::default(),
            output_path: None,
            logs: VecDeque::with_capacity(128),
            created_at: Utc::now(),
            completed_at: None,
            engine_kind,
            show_logs: false,
        }
    }

    pub fn push_log(&mut self, line: impl Into<String>) {
        if self.logs.len() >= 400 {
            self.logs.pop_front();
        }
        self.logs.push_back(line.into());
    }
}

/// Persisted download history entry in SQLite.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub id: String,
    pub url: String,
    pub title: String,
    pub format_summary: String,
    pub output_path: Option<String>,
    pub file_size: Option<u64>,
    pub status: String,
    pub engine_kind: String,
    pub created_at: String,
    pub completed_at: Option<String>,
}

/// Detected paths and versions of external binaries (`yt-dlp.exe` and `ffmpeg.exe`).
#[derive(Debug, Clone, Default)]
pub struct BinaryStatus {
    pub ytdlp_path: Option<PathBuf>,
    pub ytdlp_version: Option<String>,
    pub ytdlp_source: String,
    pub ffmpeg_path: Option<PathBuf>,
    pub ffmpeg_version: Option<String>,
    pub ffmpeg_source: String,
}

/// Format byte sizes into human-readable IEC units (e.g., `128.50 MiB`).
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes == 0 {
        return "0 B".to_string();
    }
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{val:.2} {}", UNITS[idx])
    }
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    if bytes_per_sec <= 0.0 || !bytes_per_sec.is_finite() {
        return "-".to_string();
    }
    format!("{}/s", format_bytes(bytes_per_sec as u64))
}

pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "--:--".to_string();
    }
    let total = seconds.round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn format_eta(seconds: u64) -> String {
    format_duration(seconds as f64)
}

/// Detect Windows file-lock / access-denied errors when renaming `.temp.<ext>` -> `<target>`.
pub fn parse_file_lock_error(
    err: &str,
    known_output: Option<&std::path::Path>,
) -> Option<(PathBuf, Option<PathBuf>)> {
    let lower = err.to_ascii_lowercase();
    let is_lock_err = lower.contains("winerror 5")
        || lower.contains("winerror 32")
        || lower.contains("access is denied")
        || lower.contains("being used by another process")
        || err.contains("拒绝访问");

    if !is_lock_err {
        return None;
    }

    // Parse pattern: `'src' -> 'dst'` (yt-dlp Python os.replace error format)
    if let Some(arrow_idx) = err.find("' -> '") {
        let left = &err[..arrow_idx];
        let right = &err[arrow_idx + 6..];
        if let (Some(src_start), Some(dst_end)) = (left.rfind('\''), right.find('\'')) {
            let src_raw = left[src_start + 1..].replace("\\\\", "\\");
            let dst_raw = right[..dst_end].replace("\\\\", "\\");
            let src = PathBuf::from(src_raw);
            let dst = PathBuf::from(dst_raw);
            let temp_opt = src.exists().then_some(src);
            return Some((dst, temp_opt));
        }
    }

    known_output.map(|p| (p.to_path_buf(), None))
}

/// Generate the next non-colliding file path like `name (1).ext`, `name (2).ext`.
pub fn next_available_path(target: &std::path::Path) -> PathBuf {
    let parent = target.parent().unwrap_or_else(|| std::path::Path::new("."));
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "video".to_string());
    let ext = target
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    for idx in 1..=999 {
        let candidate = parent.join(format!("{stem} ({idx}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem} (copy){ext}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_single_video_json() {
        let payload = json!({
            "id": "dQw4w9WgXcQ",
            "title": "Sample Video",
            "uploader": "ChannelA",
            "duration": 212.0,
            "webpage_url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "extractor": "youtube",
            "formats": [
                {
                    "format_id": "137",
                    "ext": "mp4",
                    "width": 1920,
                    "height": 1080,
                    "fps": 30.0,
                    "vcodec": "avc1.640028",
                    "acodec": "none",
                    "tbr": 4200.0,
                    "filesize": 52428800u64
                },
                {
                    "format_id": "140",
                    "ext": "m4a",
                    "vcodec": "none",
                    "acodec": "mp4a.40.2",
                    "abr": 128.0,
                    "tbr": 128.0,
                    "filesize": 3145728u64
                }
            ],
            "subtitles": {
                "en": [{"ext": "vtt", "name": "English"}]
            }
        });

        let info = VideoInfo::from_ytdlp_json(&payload, "https://example.com").unwrap();
        assert_eq!(info.id, "dQw4w9WgXcQ");
        assert!(!info.is_playlist);
        assert_eq!(info.formats.len(), 2);
        assert_eq!(info.formats[0].format_id, "137");
        assert!(info.formats[0].is_video_only());
        assert!(info.formats[1].is_audio_only());
        assert_eq!(info.best_resolution_label(), "1080p");
        assert_eq!(info.subtitle_languages(), vec!["en".to_string()]);
    }

    #[test]
    fn parses_playlist_json() {
        let payload = json!({
            "_type": "playlist",
            "id": "PL123",
            "title": "Rust Course",
            "webpage_url": "https://www.youtube.com/playlist?list=PL123",
            "entries": [
                {"id": "v1", "title": "Lesson 1", "url": "https://youtu.be/v1", "duration": 600.0},
                {"id": "v2", "title": "Lesson 2", "url": "https://youtu.be/v2", "duration": 900.0}
            ]
        });

        let info = VideoInfo::from_ytdlp_json(&payload, "https://youtu.be/list").unwrap();
        assert!(info.is_playlist);
        assert_eq!(info.entries.len(), 2);
        assert_eq!(info.entries[0].index, 1);
        assert_eq!(info.entries[1].title, "Lesson 2");
    }

    #[test]
    fn parses_winerror5_file_lock_paths() {
        let err = r"ERROR: [WinError 5] 拒绝访问。: 'C:\\Users\\Administrator\\Downloads\\Demo.temp.mp4' -> 'C:\\Users\\Administrator\\Downloads\\Demo.mp4'";
        let parsed = parse_file_lock_error(err, None).unwrap();
        assert_eq!(
            parsed.0,
            PathBuf::from(r"C:\Users\Administrator\Downloads\Demo.mp4")
        );
    }
}
