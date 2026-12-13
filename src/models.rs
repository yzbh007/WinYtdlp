use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use uuid::Uuid;

use crate::config::DownloadOptions;
use crate::i18n::{AppLanguage, localize_runtime_text, tr};

/// Supported download execution backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
}

impl TaskStatus {
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::PostProcessing(_)
        )
    }

    pub fn display_label(&self, lang: AppLanguage) -> String {
        match self {
            TaskStatus::Queued => tr(lang, "排队中", "排隊中", "Queued", "待機中", "대기 중").to_string(),
            TaskStatus::Probing => tr(lang, "解析中", "解析中", "Probing", "解析中", "분석 중").to_string(),
            TaskStatus::Downloading => {
                tr(lang, "下载中", "下載中", "Downloading", "ダウンロード中", "다운로드 중").to_string()
            }
            TaskStatus::PostProcessing(stage) => {
                let s = localize_runtime_text(stage, lang);
                match lang {
                    AppLanguage::ZhCn => format!("后处理: {s}"),
                    AppLanguage::ZhTw => format!("後處理: {s}"),
                    AppLanguage::En => format!("Post-processing: {s}"),
                    AppLanguage::Ja => format!("後処理: {s}"),
                    AppLanguage::Ko => format!("후처리: {s}"),
                }
            }
            TaskStatus::Paused => tr(lang, "已暂停", "已暫停", "Paused", "一時停止", "일시 중지").to_string(),
            TaskStatus::Completed => tr(lang, "已完成", "已完成", "Completed", "完了", "완료").to_string(),
            TaskStatus::FileLocked { .. } => tr(
                lang,
                "文件被占用",
                "檔案被佔用",
                "File Locked",
                "ファイルロック中",
                "파일 잠금",
            )
            .to_string(),
            TaskStatus::Failed(_) => tr(lang, "下载失败", "下載失敗", "Failed", "失敗", "실패").to_string(),
        }
    }
}

/// Structured outcome classification for completed tasks (decoupled from localized UI copy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CompletionOutcome {
    #[default]
    Normal,
    SkippedExisting,
    PreservedMaster,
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
    #[serde(default)]
    pub outcome_kind: CompletionOutcome,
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
            outcome_kind: CompletionOutcome::Normal,
        }
    }
}

impl TaskProgress {
    /// Resolve completion outcome, falling back to legacy label inspection for older persisted rows.
    pub fn effective_outcome(&self) -> CompletionOutcome {
        if self.outcome_kind != CompletionOutcome::Normal {
            return self.outcome_kind;
        }
        if self.stage_label.contains("已跳过") {
            CompletionOutcome::SkippedExisting
        } else if self.stage_label.contains("已保留原始母版") {
            CompletionOutcome::PreservedMaster
        } else {
            CompletionOutcome::Normal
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
        if self
            .acodec
            .as_deref()
            .is_some_and(|a| !a.is_empty() && a != "none" && a != "unknown")
        {
            return true;
        }
        self.acodec.as_deref() != Some("none")
            && !self.has_video()
            && (self.acodec.as_deref() == Some("unknown")
                || self
                    .resolution
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case("audio only")))
    }

    pub fn has_confirmed_no_audio(&self) -> bool {
        self.acodec.as_deref() == Some("none")
    }

    pub fn is_video_only(&self) -> bool {
        self.has_video() && self.has_confirmed_no_audio()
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

    pub fn kind_label(&self, lang: AppLanguage) -> &'static str {
        match (self.has_video(), self.has_audio(), self.has_confirmed_no_audio()) {
            (true, true, _) => tr(
                lang,
                "音视频封装",
                "影音封裝",
                "Video + Audio",
                "映像+音声",
                "영상+음성",
            ),
            (true, false, true) => tr(lang, "纯视频流", "純視訊串流", "Video Only", "映像のみ", "비디오만"),
            (true, false, false) => tr(
                lang,
                "视频流(未知音轨)",
                "視訊串流(未知音軌)",
                "Video (Audio Unknown)",
                "映像(音声不明)",
                "비디오(음성 불명)",
            ),
            (false, true, _) => tr(lang, "纯音频流", "純音訊串流", "Audio Only", "音声のみ", "오디오만"),
            (false, false, _) => tr(
                lang,
                "未知/分镜",
                "未知/分鏡",
                "Unknown / Storyboard",
                "不明 / ストーリーボード",
                "알 수 없음 / 스토리보드",
            ),
        }
    }

    pub fn resolution_display(&self, lang: AppLanguage) -> String {
        if let (Some(w), Some(h)) = (self.width, self.height) {
            format!("{w}x{h}")
        } else if let Some(res) = &self.resolution {
            if !res.is_empty() && res != "audio only" {
                res.clone()
            } else if self.is_audio_only() {
                tr(lang, "纯音频", "純音訊", "Audio Only", "音声のみ", "오디오만").to_string()
            } else {
                "-".to_string()
            }
        } else if self.is_audio_only() {
            tr(lang, "纯音频", "純音訊", "Audio Only", "音声のみ", "오디오만").to_string()
        } else {
            "-".to_string()
        }
    }

    pub fn codec_display(&self) -> String {
        let v = self.vcodec.as_deref().filter(|s| !s.is_empty() && *s != "none");
        let a = self.acodec.as_deref().filter(|s| !s.is_empty() && *s != "none");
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
    #[serde(default)]
    pub is_playlist: bool,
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
        let has_list = has_list_param(fallback_url);
        if !has_list
            && obj
                .get("formats")
                .and_then(|v| v.as_array())
                .is_none_or(|f| f.is_empty())
            && let Some(arr) = entries_raw
        {
            let mut non_null = arr.iter().filter(|item| !item.is_null());
            if let (Some(single), None) = (non_null.next(), non_null.next())
                && let Some(entry_obj) = single.as_object()
                && entry_obj
                    .get("formats")
                    .and_then(|v| v.as_array())
                    .is_some_and(|f| !f.is_empty())
            {
                let mut merged = entry_obj.clone();
                merged.remove("entries");
                merged.remove("_type");
                for key in [
                    "webpage_url",
                    "original_url",
                    "extractor",
                    "extractor_key",
                    "thumbnail",
                    "thumbnails",
                    "uploader",
                    "uploader_id",
                    "channel",
                    "description",
                    "upload_date",
                    "title",
                ] {
                    let missing = merged
                        .get(key)
                        .is_none_or(|v| v.is_null() || v.as_str().is_some_and(str::is_empty));
                    if missing && let Some(outer_val) = obj.get(key) {
                        merged.insert(key.to_string(), outer_val.clone());
                    }
                }
                return Self::from_ytdlp_json(&Value::Object(merged), fallback_url);
            }
        }

        let is_playlist = obj
            .get("_type")
            .and_then(|v| v.as_str())
            .map(|t| t == "playlist" || t == "multi_video")
            .unwrap_or(false)
            || entries_raw.is_some();

        let is_rd = is_rd_playlist_url(fallback_url);
        let current_vid = extract_current_video_id(fallback_url);
        let mut seen_ids = std::collections::HashSet::new();
        let mut matched_current = false;

        let mut entries = Vec::new();
        if let Some(arr) = entries_raw {
            for item in arr {
                if item.is_null() {
                    continue;
                }
                let entry_id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if is_rd && !entry_id.is_empty() && !seen_ids.insert(entry_id.clone()) {
                    continue;
                }
                let entry_title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("未命名条目")
                    .to_string();
                let raw_entry_url = item
                    .get("webpage_url")
                    .or_else(|| item.get("url"))
                    .and_then(|v| v.as_str());
                let entry_url = raw_entry_url.unwrap_or(fallback_url).to_string();
                let entry_duration = item.get("duration").and_then(|v| v.as_f64());
                let entry_uploader = item
                    .get("uploader")
                    .or_else(|| item.get("channel"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let entry_thumb = extract_thumbnail(item);

                let selected = if has_list {
                    match current_vid.as_deref() {
                        Some(vid) if !vid.is_empty() => {
                            let is_match = entry_id == vid
                                || (entry_id.is_empty() && raw_entry_url.is_some_and(|u| u.contains(vid)));
                            if is_match && !matched_current {
                                matched_current = true;
                                true
                            } else {
                                false
                            }
                        }
                        _ => true,
                    }
                } else {
                    true
                };

                let is_nested_playlist = is_nested_playlist_entry(item, &entry_url, entry_duration);

                entries.push(PlaylistEntry {
                    index: entries.len() + 1,
                    id: entry_id,
                    title: entry_title,
                    url: entry_url,
                    duration: entry_duration,
                    uploader: entry_uploader,
                    thumbnail: entry_thumb,
                    selected,
                    is_playlist: is_nested_playlist,
                });
            }
        }

        let mut formats = Vec::new();
        if let Some(arr) = obj.get("formats").and_then(|v| v.as_array()) {
            for item in arr {
                let format_id = item.get("format_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if format_id.is_empty() {
                    continue;
                }
                let ext = item
                    .get("ext")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_string();
                let mut vcodec = item.get("vcodec").and_then(|v| v.as_str()).map(|s| s.to_string());
                let mut acodec = item.get("acodec").and_then(|v| v.as_str()).map(|s| s.to_string());
                let format_note = item.get("format_note").and_then(|v| v.as_str()).map(|s| s.to_string());
                let video_ext = item.get("video_ext").and_then(|v| v.as_str());
                let audio_ext = item.get("audio_ext").and_then(|v| v.as_str());
                let resolution_str = item.get("resolution").and_then(|v| v.as_str());
                let width = item.get("width").and_then(|v| v.as_u64()).map(|n| n as u32);
                let height = item.get("height").and_then(|v| v.as_u64()).map(|n| n as u32);
                let is_storyboard = ext == "mhtml"
                    || format_note
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case("storyboard"));
                let is_image_ext = matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "jpg" | "jpeg" | "png" | "webp" | "gif"
                );
                let is_audio_only_res = resolution_str.is_some_and(|r| r.eq_ignore_ascii_case("audio only"));
                let has_v = vcodec.as_deref().is_some_and(|v| !v.is_empty() && v != "none")
                    || (!is_storyboard
                        && !is_image_ext
                        && !is_audio_only_res
                        && vcodec.as_deref() != Some("none")
                        && (video_ext.is_some_and(|e| !e.is_empty() && e != "none")
                            || (width.unwrap_or(0) > 0 && height.unwrap_or(0) > 0)));
                let has_a = acodec.as_deref().is_some_and(|a| !a.is_empty() && a != "none")
                    || (acodec.as_deref() != Some("none")
                        && vcodec.as_deref() == Some("none")
                        && (audio_ext.is_some_and(|e| !e.is_empty() && e != "none") || is_audio_only_res));
                if has_v && vcodec.as_deref().is_none_or(|v| v.is_empty()) {
                    vcodec = Some("unknown".to_string());
                }
                if has_a && acodec.as_deref().is_none_or(|a| a.is_empty()) {
                    acodec = Some("unknown".to_string());
                }
                if is_storyboard || (!has_v && !has_a) {
                    continue;
                }
                formats.push(FormatInfo {
                    format_id,
                    ext,
                    resolution: resolution_str.map(|s| s.to_string()),
                    width,
                    height,
                    fps: item.get("fps").and_then(|v| v.as_f64()),
                    vcodec,
                    acodec,
                    abr: item.get("abr").and_then(|v| v.as_f64()),
                    vbr: item.get("vbr").and_then(|v| v.as_f64()),
                    tbr: item.get("tbr").and_then(|v| v.as_f64()),
                    filesize: item.get("filesize").and_then(|v| v.as_u64()),
                    filesize_approx: item.get("filesize_approx").and_then(|v| v.as_u64()),
                    dynamic_range: item
                        .get("dynamic_range")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    format_note,
                    language: item.get("language").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    protocol: item.get("protocol").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    url: item.get("url").and_then(|v| v.as_str()).map(|s| s.to_string()),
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

        let extractor_key = str_field("extractor_key");
        let thumbnail = extract_thumbnail(value)
            .or_else(|| entries.iter().find_map(|e| e.thumbnail.clone()))
            .or_else(|| {
                let is_yt = extractor_key
                    .as_deref()
                    .is_some_and(|k| k.to_ascii_lowercase().contains("youtube"));
                if is_yt {
                    let vid = current_vid
                        .as_deref()
                        .filter(|v| !v.is_empty())
                        .or_else(|| entries.first().map(|e| e.id.as_str()).filter(|id| !id.is_empty()));
                    vid.map(|id| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
                } else {
                    None
                }
            });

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
            extractor_key,
            thumbnail,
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
        if let Some(sec) = self.duration {
            return format_duration(sec);
        }
        if let Some(s) = &self.duration_string {
            return s.clone();
        }
        "--:--".to_string()
    }

    pub fn best_resolution_label(&self, lang: AppLanguage) -> String {
        let max_h = self.formats.iter().filter_map(|f| f.height).max();
        match max_h {
            Some(h) if h >= 4320 => format!("{h}p (8K)"),
            Some(h) if h >= 2160 => format!("{h}p (4K)"),
            Some(h) if h >= 1440 => format!("{h}p (2K)"),
            Some(h) => format!("{h}p"),
            None => tr(lang, "未知", "未知", "Unknown", "不明", "알 수 없음").to_string(),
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

pub fn extract_url_query_param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let (_, after_q) = url.split_once('?')?;
    let query = after_q.split('#').next().unwrap_or(after_q);
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
            && !v.is_empty()
        {
            return Some(v);
        }
    }
    None
}

pub fn has_list_param(url: &str) -> bool {
    extract_url_query_param(url, "list").is_some() || extract_url_query_param(url, "playlist").is_some()
}

pub fn extract_current_video_id(url: &str) -> Option<String> {
    if let Some(vid) = extract_url_query_param(url, "v")
        && !vid.is_empty()
    {
        return Some(vid.to_string());
    }
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host == "dailymotion.com" || host.ends_with(".dailymotion.com") {
        let segments: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
        if let ["video", seg, ..] = segments.as_slice() {
            let vid = seg.split('_').next().unwrap_or("").trim();
            if !vid.is_empty() {
                return Some(vid.to_string());
            }
        }
    }
    None
}

pub fn is_rd_playlist_url(url: &str) -> bool {
    extract_url_query_param(url, "list").is_some_and(|id| id.starts_with("RD"))
}

pub fn strip_playlist_params(url: &str) -> String {
    let Some((base, after_q)) = url.split_once('?') else {
        return url.to_string();
    };
    let (query, frag) = match after_q.split_once('#') {
        Some((q, f)) => (q, Some(f)),
        None => (after_q, None),
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let key = pair.split_once('=').map(|(k, _)| k).unwrap_or(pair);
            !pair.is_empty() && !matches!(key, "list" | "playlist" | "start_radio" | "index")
        })
        .collect();
    let mut out = base.to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

fn is_avif_thumbnail_url(url: &str) -> bool {
    url.split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase()
        .ends_with(".avif")
}

fn extract_thumbnail(val: &Value) -> Option<String> {
    let top = val.get("thumbnail").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    if let Some(s) = top
        && !is_avif_thumbnail_url(s)
    {
        return Some(s.to_string());
    }
    if let Some(arr) = val.get("thumbnails").and_then(|v| v.as_array()) {
        if let Some((_, url)) = arr
            .iter()
            .filter_map(|item| {
                let url = item.get("url").and_then(|v| v.as_str()).filter(|s| !s.is_empty())?;
                if is_avif_thumbnail_url(url) {
                    return None;
                }
                let width = item.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
                let pref = item.get("preference").and_then(|v| v.as_i64()).unwrap_or(0);
                Some(((width, pref), url))
            })
            .max_by_key(|(score, _)| *score)
        {
            return Some(url.to_string());
        }
        if let Some(s) = top {
            return Some(s.to_string());
        }
        return arr
            .iter()
            .filter_map(|item| {
                let url = item.get("url").and_then(|v| v.as_str()).filter(|s| !s.is_empty())?;
                let width = item.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
                Some((width, url))
            })
            .max_by_key(|(w, _)| *w)
            .map(|(_, url)| url.to_string());
    }
    top.map(str::to_string)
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
                let name = item.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
                let url = item.get("url").and_then(|v| v.as_str()).map(|s| s.to_string());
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
    pub predicted_output_path: Option<PathBuf>,
    pub logs: VecDeque<String>,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub engine_kind: EngineKind,
    pub is_live: bool,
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
            predicted_output_path: None,
            logs: VecDeque::with_capacity(128),
            created_at: Utc::now(),
            completed_at: None,
            engine_kind,
            is_live: false,
            show_logs: false,
        }
    }

    pub fn with_live(mut self, is_live: bool) -> Self {
        self.is_live = is_live;
        self
    }

    pub fn push_log(&mut self, line: impl Into<String>) {
        if self.logs.len() >= 400 {
            self.logs.pop_front();
        }
        self.logs.push_back(line.into());
    }
}

/// Lightweight snapshot of a `DownloadTask` for SQLite persistence without cloning `logs`.
#[derive(Debug, Clone)]
pub struct QueueTaskSnapshot {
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
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub engine_kind: EngineKind,
    pub is_live: bool,
}

impl From<&DownloadTask> for QueueTaskSnapshot {
    fn from(task: &DownloadTask) -> Self {
        Self {
            id: task.id,
            url: task.url.clone(),
            title: task.title.clone(),
            extractor: task.extractor.clone(),
            thumbnail: task.thumbnail.clone(),
            options: task.options.clone(),
            command_preview: task.command_preview.clone(),
            status: task.status.clone(),
            progress: task.progress.clone(),
            output_path: task.output_path.clone(),
            created_at: task.created_at,
            completed_at: task.completed_at,
            engine_kind: task.engine_kind,
            is_live: task.is_live,
        }
    }
}

/// Persisted download history entry in SQLite.
#[cfg(test)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub id: String,
    pub url: String,
    pub title: String,
    pub format_summary: String,
    pub output_path: Option<String>,
    pub file_size: Option<u64>,
    pub status: String,
    #[serde(default)]
    pub error_message: Option<String>,
    pub engine_kind: String,
    pub created_at: String,
    pub completed_at: Option<String>,
}

/// Detected paths and versions of external binaries (`yt-dlp.exe`, `ffmpeg.exe`, and JS runtime).
#[derive(Debug, Clone, Default)]
pub struct BinaryStatus {
    pub ytdlp_path: Option<PathBuf>,
    pub ytdlp_version: Option<String>,
    pub ytdlp_source: String,
    pub ffmpeg_path: Option<PathBuf>,
    pub ffmpeg_version: Option<String>,
    pub ffmpeg_source: String,
    pub js_runtime_name: Option<String>,
    pub js_runtime_path: Option<PathBuf>,
    pub js_runtime_version: Option<String>,
}

/// Format byte sizes into human-readable units (e.g., `128.50 MB`).
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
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

pub fn format_view_count(views: u64, lang: AppLanguage) -> String {
    match lang {
        AppLanguage::ZhCn => {
            if views >= 100_000_000 {
                return format!("{:.2}亿", views as f64 / 100_000_000.0);
            } else if views >= 10_000 {
                return format!("{:.1}万", views as f64 / 10_000.0);
            }
        }
        AppLanguage::ZhTw => {
            if views >= 100_000_000 {
                return format!("{:.2}億", views as f64 / 100_000_000.0);
            } else if views >= 10_000 {
                return format!("{:.1}萬", views as f64 / 10_000.0);
            }
        }
        AppLanguage::Ja => {
            if views >= 100_000_000 {
                return format!("{:.2}億", views as f64 / 100_000_000.0);
            } else if views >= 10_000 {
                return format!("{:.1}万", views as f64 / 10_000.0);
            }
        }
        AppLanguage::Ko => {
            if views >= 100_000_000 {
                return format!("{:.2}억", views as f64 / 100_000_000.0);
            } else if views >= 10_000 {
                return format!("{:.1}만", views as f64 / 10_000.0);
            }
        }
        AppLanguage::En => {
            if views >= 1_000_000_000 {
                return format!("{:.2}B", views as f64 / 1_000_000_000.0);
            } else if views >= 1_000_000 {
                return format!("{:.1}M", views as f64 / 1_000_000.0);
            } else if views >= 1_000 {
                return format!("{:.1}K", views as f64 / 1_000.0);
            }
        }
    }
    let s = views.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn format_subtitle_summary(langs: &[String], lang: AppLanguage) -> String {
    if langs.is_empty() {
        return String::new();
    }
    let pick_best = |prefix: &str| -> Option<&str> {
        let dash_prefix = format!("{prefix}-");
        let under_prefix = format!("{prefix}_");
        langs
            .iter()
            .filter(|l| {
                let low = l.to_ascii_lowercase();
                low == prefix || low.starts_with(&dash_prefix) || low.starts_with(&under_prefix)
            })
            .min_by_key(|l| {
                let low = l.to_ascii_lowercase();
                let exact_rank = if low == prefix {
                    0
                } else if prefix == "zh" && low == "zh-hans" {
                    1
                } else if prefix == "zh" && low == "zh-cn" {
                    2
                } else if low.contains("orig") {
                    4
                } else {
                    3
                };
                (exact_rank, l.len(), low)
            })
            .map(|s| s.as_str())
    };

    let mut picked: Vec<&str> = Vec::with_capacity(3);
    for prefix in ["zh", "en", "ja"] {
        if let Some(best) = pick_best(prefix) {
            picked.push(best);
        }
    }
    if picked.len() < 3 {
        for l in langs {
            if !picked.contains(&l.as_str()) {
                picked.push(l.as_str());
                if picked.len() == 3 {
                    break;
                }
            }
        }
    }
    let preview = picked.join(", ");
    match lang {
        AppLanguage::ZhCn => format!("{preview} (共 {} 种)", langs.len()),
        AppLanguage::ZhTw => format!("{preview} (共 {} 種)", langs.len()),
        AppLanguage::En => format!("{preview} ({} total)", langs.len()),
        AppLanguage::Ja => format!("{preview} (全 {} 種)", langs.len()),
        AppLanguage::Ko => format!("{preview} (총 {}개)", langs.len()),
    }
}

#[allow(dead_code)]
pub fn format_timestamp_local(raw: &str) -> String {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
        return dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string();
    }
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S") {
        let utc_dt = chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(ndt, chrono::Utc);
        return utc_dt
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
    }
    raw.to_string()
}

/// Detect Windows file-lock / access-denied errors when renaming `.temp.<ext>` -> `<target>`.
pub fn parse_file_lock_error(err: &str, known_output: Option<&std::path::Path>) -> Option<(PathBuf, Option<PathBuf>)> {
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

/// Sanitize a filename or path segment for Windows NTFS: strips control chars and illegal
/// characters, trims trailing dots/spaces, prefixes reserved device names (`CON`, `NUL`, `COM1`...),
/// and caps length at 180 characters to prevent `MAX_PATH` issues.
pub fn sanitize_windows_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return "download".to_string();
    }
    let stem_upper = trimmed.split('.').next().unwrap_or(trimmed).to_ascii_uppercase();
    let is_reserved = matches!(
        stem_upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    let safe = if is_reserved {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    };
    if safe.chars().count() > 180 {
        safe.chars()
            .take(180)
            .collect::<String>()
            .trim_end_matches(['.', ' '])
            .to_string()
    } else {
        safe
    }
}

fn is_nested_playlist_entry(item: &Value, entry_url: &str, duration: Option<f64>) -> bool {
    if matches!(
        item.get("_type").and_then(|v| v.as_str()),
        Some("playlist" | "multi_video")
    ) {
        return true;
    }

    if let Some(ie_key) = item.get("ie_key").and_then(|v| v.as_str()) {
        let lower = ie_key.to_ascii_lowercase();
        const PLAYLIST_IE_SUFFIXES: &[&str] = &[
            "playlist",
            "set",
            "album",
            "channel",
            "user",
            "tab",
            "collection",
            "season",
            "showcase",
            "series",
        ];
        if lower.contains("playlist") || PLAYLIST_IE_SUFFIXES.iter().any(|s| lower.ends_with(s)) {
            return true;
        }
    }

    if duration.is_none() {
        let lower_url = entry_url.to_ascii_lowercase();
        if lower_url.contains("/sets/") || lower_url.contains("/playlists/") || lower_url.contains("/playlist?") {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn detects_nested_playlist_entries_across_sites() {
        let json = json!({
            "_type": "playlist",
            "id": "u1",
            "title": "User All",
            "entries": [
                {
                    "id": "set1",
                    "title": "Demo EP",
                    "url": "https://soundcloud.com/band/sets/demo-ep",
                    "ie_key": "SoundcloudSet"
                },
                {
                    "id": "pl1",
                    "title": "Channel Uploads",
                    "url": "https://www.youtube.com/playlist?list=PL123",
                    "_type": "playlist",
                    "ie_key": "YoutubePlaylist"
                },
                {
                    "id": "v1",
                    "title": "Single Track",
                    "url": "https://soundcloud.com/band/single-track",
                    "ie_key": "Soundcloud",
                    "duration": 221.0
                }
            ]
        });
        let info = VideoInfo::from_ytdlp_json(&json, "https://soundcloud.com/band").unwrap();
        assert!(info.entries[0].is_playlist);
        assert!(info.entries[1].is_playlist);
        assert!(!info.entries[2].is_playlist);
    }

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
        assert_eq!(info.best_resolution_label(AppLanguage::ZhCn), "1080p");
        assert_eq!(info.subtitle_languages(), vec!["en".to_string()]);
    }

    #[test]
    fn best_resolution_label_distinguishes_8k_4k_2k() {
        let make_info = |heights: &[u32]| {
            let formats: Vec<_> = heights
                .iter()
                .enumerate()
                .map(|(idx, &h)| {
                    serde_json::json!({
                        "format_id": format!("f{idx}"),
                        "ext": "webm",
                        "vcodec": "vp9",
                        "acodec": "none",
                        "height": h
                    })
                })
                .collect();
            let payload = serde_json::json!({
                "id": "id",
                "title": "title",
                "formats": formats
            });
            VideoInfo::from_ytdlp_json(&payload, "https://example.com").unwrap()
        };

        assert_eq!(
            make_info(&[1080, 2160, 4320]).best_resolution_label(AppLanguage::ZhCn),
            "4320p (8K)"
        );
        assert_eq!(
            make_info(&[1080, 2160]).best_resolution_label(AppLanguage::ZhCn),
            "2160p (4K)"
        );
        assert_eq!(
            make_info(&[1440]).best_resolution_label(AppLanguage::ZhCn),
            "1440p (2K)"
        );
        assert_eq!(make_info(&[1080]).best_resolution_label(AppLanguage::ZhCn), "1080p");
        assert_eq!(make_info(&[]).best_resolution_label(AppLanguage::ZhCn), "未知");
    }

    #[test]
    fn parses_audio_only_stream_with_null_acodec_like_ted() {
        let json = serde_json::json!({
            "id": "172996",
            "title": "My year living with a robot",
            "formats": [
                {
                    "format_id": "hls-audio0-high",
                    "ext": "mp4",
                    "audio_ext": "mp4",
                    "video_ext": "none",
                    "resolution": "audio only",
                    "vcodec": "none",
                    "acodec": null
                },
                {
                    "format_id": "hls-2806",
                    "ext": "mp4",
                    "width": 1280,
                    "height": 720,
                    "vcodec": "avc1.64001f",
                    "acodec": "none"
                }
            ]
        });
        let info = VideoInfo::from_ytdlp_json(&json, "https://www.ted.com/talks/example").unwrap();
        assert_eq!(info.formats.len(), 2);
        let audio = info.formats.iter().find(|f| f.format_id == "hls-audio0-high").unwrap();
        let video = info.formats.iter().find(|f| f.format_id == "hls-2806").unwrap();
        assert!(audio.is_audio_only());
        assert_eq!(audio.kind_label(AppLanguage::ZhCn), "纯音频流");
        assert!(video.is_video_only());
    }

    #[test]
    fn parses_video_streams_with_null_vcodec_like_rumble() {
        let json = serde_json::json!({
            "id": "v7j6g6i",
            "title": "How Med Beds Can Make You Dangerously Healthy",
            "formats": [
                {
                    "format_id": "audio-192p",
                    "ext": "aac",
                    "vcodec": "none",
                    "acodec": "aac",
                    "video_ext": "none",
                    "audio_ext": "aac",
                    "width": 0,
                    "height": 192,
                    "resolution": "audio only"
                },
                {
                    "format_id": "timeline-180p",
                    "ext": "mp4",
                    "vcodec": null,
                    "acodec": "none",
                    "video_ext": "mp4",
                    "audio_ext": "none",
                    "width": 320,
                    "height": 180,
                    "resolution": "320x180",
                    "format_note": "Timeline"
                },
                {
                    "format_id": "hls-6384-0",
                    "ext": "mp4",
                    "vcodec": null,
                    "acodec": null,
                    "video_ext": "mp4",
                    "audio_ext": "none",
                    "width": 2560,
                    "height": 1440,
                    "resolution": "2560x1440",
                    "tbr": 6384.0
                }
            ]
        });
        let info = VideoInfo::from_ytdlp_json(&json, "https://rumble.com/v7j6g6i.html").unwrap();
        assert_eq!(info.formats.len(), 3);

        let hls = info.formats.iter().find(|f| f.format_id == "hls-6384-0").unwrap();
        assert!(hls.has_video());
        assert_eq!(hls.kind_label(AppLanguage::ZhCn), "视频流(未知音轨)");
        assert_eq!(hls.height, Some(1440));

        let timeline = info.formats.iter().find(|f| f.format_id == "timeline-180p").unwrap();
        assert!(timeline.is_video_only());
        assert_eq!(timeline.kind_label(AppLanguage::ZhCn), "纯视频流");

        let audio = info.formats.iter().find(|f| f.format_id == "audio-192p").unwrap();
        assert!(audio.is_audio_only());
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
        assert_eq!(parsed.0, PathBuf::from(r"C:\Users\Administrator\Downloads\Demo.mp4"));
    }

    #[test]
    fn dailymotion_video_with_playlist_selects_only_current_entry_and_strips_param() {
        let url = "https://www.dailymotion.com/video/x85nytw?playlist=x758o6";
        assert!(has_list_param(url));
        assert_eq!(extract_current_video_id(url).as_deref(), Some("x85nytw"));
        assert_eq!(strip_playlist_params(url), "https://www.dailymotion.com/video/x85nytw");

        let payload = json!({
            "_type": "playlist",
            "id": "x758o6",
            "entries": [
                {"id": "x85nytw", "url": "https://www.dailymotion.com/video/x85nytw"},
                {"id": "x85m6f2", "url": "https://www.dailymotion.com/video/x85m6f2"}
            ]
        });
        let info = VideoInfo::from_ytdlp_json(&payload, url).unwrap();
        assert!(info.entries[0].selected);
        assert!(!info.entries[1].selected);
    }

    #[test]
    fn unwraps_single_entry_playlist_with_formats_into_single_video() {
        let payload = json!({
            "_type": "playlist",
            "id": "cmx20ee59njpo",
            "title": "Outer BBC Title",
            "extractor": "bbc",
            "extractor_key": "BBC",
            "webpage_url": "https://www.bbc.com/sport/football/videos/cmx20ee59njpo",
            "entries": [
                {
                    "id": "p0prz5md",
                    "title": "Inner Video Title",
                    "duration": 95.0,
                    "webpage_url": "https://www.bbc.com/sport/football/videos/cmx20ee59njpo",
                    "formats": [
                        {
                            "format_id": "hls-5070",
                            "ext": "mp4",
                            "width": 1920,
                            "height": 1080,
                            "vcodec": "avc1",
                            "acodec": "mp4a"
                        }
                    ]
                }
            ]
        });

        let info =
            VideoInfo::from_ytdlp_json(&payload, "https://www.bbc.com/sport/football/videos/cmx20ee59njpo").unwrap();
        assert!(!info.is_playlist);
        assert!(info.entries.is_empty());
        assert_eq!(info.formats.len(), 1);
        assert_eq!(info.title, "Inner Video Title");
        assert_eq!(info.extractor_key.as_deref(), Some("BBC"));
        assert_eq!(info.duration, Some(95.0));
    }

    #[test]
    fn prefers_non_avif_thumbnail_over_top_level_avif() {
        let payload = json!({
            "id": "olmllukc771",
            "title": "Demo",
            "thumbnail": "https://thumb-cdn77.example.com/xv_15_p.avif",
            "thumbnails": [
                {"url": "https://thumb-cdn77.example.com/xv_15_t.jpg", "preference": 0, "id": "0"},
                {"url": "https://thumb-cdn77.example.com/xv_15_p.avif", "preference": 1, "id": "1"}
            ],
            "formats": []
        });

        let info = VideoInfo::from_ytdlp_json(&payload, "https://www.xvideos.com/video.olmllukc771/demo").unwrap();
        assert_eq!(
            info.thumbnail.as_deref(),
            Some("https://thumb-cdn77.example.com/xv_15_t.jpg")
        );
    }

    #[test]
    fn sanitizes_windows_filenames_including_reserved_devices_and_length() {
        assert_eq!(sanitize_windows_filename("CON"), "_CON");
        assert_eq!(sanitize_windows_filename("nul.mp4"), "_nul.mp4");
        assert_eq!(sanitize_windows_filename("a<b>c:d/e\\f|g?h*... "), "a_b_c_d_e_f_g_h_");
        assert_eq!(sanitize_windows_filename("   ...  "), "download");
        let long = "x".repeat(250);
        assert_eq!(sanitize_windows_filename(&long).chars().count(), 180);
    }

    #[test]
    fn task_progress_outcome_kind_preserves_structured_and_legacy_values() {
        let legacy_json = r#"{"percent":100.0,"downloaded_bytes":10,"total_bytes":10,"speed_bytes_per_sec":null,"eta_seconds":0,"fragment_index":null,"fragment_count":null,"stage_label":"目标文件已存在（已跳过，未重复下载）"}"#;
        let legacy: TaskProgress = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(legacy.outcome_kind, CompletionOutcome::Normal);
        assert_eq!(legacy.effective_outcome(), CompletionOutcome::SkippedExisting);

        let structured = TaskProgress {
            stage_label: "custom text".to_string(),
            outcome_kind: CompletionOutcome::PreservedMaster,
            ..Default::default()
        };
        assert_eq!(structured.effective_outcome(), CompletionOutcome::PreservedMaster);
    }
}
