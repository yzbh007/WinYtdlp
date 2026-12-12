use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Curated one-click download quality presets aligned with yt-dlp best practices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QualityPreset {
    BestMp4,
    BestMkv4K,
    Compat1080p,
    AudioFlac,
    AudioMp3,
    AudioM4a,
    CustomFormat,
}

impl QualityPreset {
    pub const ALL: [QualityPreset; 7] = [
        QualityPreset::BestMp4,
        QualityPreset::BestMkv4K,
        QualityPreset::Compat1080p,
        QualityPreset::AudioFlac,
        QualityPreset::AudioMp3,
        QualityPreset::AudioM4a,
        QualityPreset::CustomFormat,
    ];

    pub fn label(self) -> &'static str {
        match self {
            QualityPreset::BestMp4 => "最佳画质 MP4",
            QualityPreset::BestMkv4K => "原画 4K/8K MKV",
            QualityPreset::Compat1080p => "1080p 高兼容",
            QualityPreset::AudioFlac => "FLAC 音频（转码）",
            QualityPreset::AudioMp3 => "通用音频 MP3",
            QualityPreset::AudioM4a => "高音质 M4A",
            QualityPreset::CustomFormat => "自定义流 / -f 表达式",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            QualityPreset::BestMp4 => "不限分辨率与编码，优先 MP4+M4A",
            QualityPreset::BestMkv4K => "无损混流最高可用编码 (VP9/AV1/Opus)",
            QualityPreset::Compat1080p => "优先 1080p H.264+AAC, 剪辑/手机友好",
            QualityPreset::AudioFlac => "提取最佳音轨并转为 FLAC 无损",
            QualityPreset::AudioMp3 => "提取最佳音轨并转为高音质 MP3",
            QualityPreset::AudioM4a => "提取最佳音轨为 M4A 并支持内嵌封面",
            QualityPreset::CustomFormat => "从流选择器勾选或直接输入 -f 表达式",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OverwriteMode {
    AutoRename,
    #[serde(alias = "ContinueOrSkip", alias = "NoClobber")]
    SkipExisting,
    ForceOverwrite,
}

impl OverwriteMode {
    pub const ALL: [OverwriteMode; 3] = [
        OverwriteMode::AutoRename,
        OverwriteMode::SkipExisting,
        OverwriteMode::ForceOverwrite,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OverwriteMode::AutoRename => "自动添加数字序号另存",
            OverwriteMode::SkipExisting => "跳过已存在文件 (--no-overwrites)",
            OverwriteMode::ForceOverwrite => "覆盖已有文件 (--force-overwrites)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CookieBrowser {
    None,
    Edge,
    Chrome,
    Firefox,
    Brave,
    Opera,
    Vivaldi,
    Whale,
}

impl CookieBrowser {
    pub const ALL: [CookieBrowser; 8] = [
        CookieBrowser::None,
        CookieBrowser::Edge,
        CookieBrowser::Chrome,
        CookieBrowser::Firefox,
        CookieBrowser::Brave,
        CookieBrowser::Opera,
        CookieBrowser::Vivaldi,
        CookieBrowser::Whale,
    ];

    pub fn as_cli_value(self) -> Option<&'static str> {
        match self {
            CookieBrowser::None => None,
            CookieBrowser::Edge => Some("edge"),
            CookieBrowser::Chrome => Some("chrome"),
            CookieBrowser::Firefox => Some("firefox"),
            CookieBrowser::Brave => Some("brave"),
            CookieBrowser::Opera => Some("opera"),
            CookieBrowser::Vivaldi => Some("vivaldi"),
            CookieBrowser::Whale => Some("whale"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CookieBrowser::None => "不使用浏览器 Cookie",
            CookieBrowser::Edge => "Microsoft Edge",
            CookieBrowser::Chrome => "Google Chrome",
            CookieBrowser::Firefox => "Mozilla Firefox",
            CookieBrowser::Brave => "Brave",
            CookieBrowser::Opera => "Opera",
            CookieBrowser::Vivaldi => "Vivaldi",
            CookieBrowser::Whale => "Whale",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SponsorBlockMode {
    Off,
    Mark,
    Remove,
}

impl SponsorBlockMode {
    pub const ALL: [SponsorBlockMode; 3] = [SponsorBlockMode::Off, SponsorBlockMode::Mark, SponsorBlockMode::Remove];

    pub fn label(self) -> &'static str {
        match self {
            SponsorBlockMode::Off => "关闭",
            SponsorBlockMode::Mark => "仅标记章节 (--sponsorblock-mark)",
            SponsorBlockMode::Remove => "自动剪除片段 (--sponsorblock-remove)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlaylistMode {
    Auto,
    SingleVideo,
    FullPlaylist,
}

impl PlaylistMode {
    pub const ALL: [PlaylistMode; 3] = [
        PlaylistMode::Auto,
        PlaylistMode::SingleVideo,
        PlaylistMode::FullPlaylist,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PlaylistMode::Auto => "自动识别",
            PlaylistMode::SingleVideo => "仅下载当前单视频 (--no-playlist)",
            PlaylistMode::FullPlaylist => "下载整个播放列表 (--yes-playlist)",
        }
    }
}

/// Curated yt-dlp `-o` output templates for quick selection.
pub const OUTPUT_TEMPLATE_PRESETS: &[(&str, &str)] = &[
    ("标题 [ID] (默认)", "%(title)s [%(id)s].%(ext)s"),
    ("作者文件夹/标题", "%(uploader)s/%(title)s.%(ext)s"),
    ("日期前缀 - 标题", "%(upload_date>%Y-%m-%d)s - %(title)s.%(ext)s"),
    (
        "播放列表目录/序号 - 标题",
        "%(playlist_title&{}/|)s%(playlist_index&{:02d} - |)s%(title)s.%(ext)s",
    ),
    ("标题 [分辨率]", "%(title)s [%(height)sp].%(ext)s"),
];

/// Clickable template variables inserted into the output template input box.
pub const TEMPLATE_VARIABLES: &[(&str, &str)] = &[
    ("%(title)s", "视频标题"),
    ("%(id)s", "视频ID"),
    ("%(uploader)s", "作者/UP主"),
    ("%(upload_date>%Y-%m-%d)s", "发布日期"),
    ("%(height)sp", "视频高度"),
    ("%(playlist_title)s", "列表名称"),
    ("%(playlist_index)02d", "列表序号"),
    ("%(ext)s", "扩展名"),
];

/// Curated major subtitle languages for the multi-select dropdown (`yt-dlp --sub-langs`).
/// Optional `(-[A-Za-z0-9_-]{11})?` matches YouTube creator-uploaded tracks with an 11-char
/// track ID (e.g. `zh-TW-Wjt7clTlax8`, `en-iGJpuh49ngc`) without matching auto-translated
/// cross-language tracks (e.g. `zh-Hans-zh-TW-Wjt7clTlax8`).
pub const SUBTITLE_LANGUAGE_OPTIONS: &[(&str, &str)] = &[
    ("zh-Hans(-[A-Za-z0-9_-]{11})?", "简体中文"),
    ("zh-Hant(-[A-Za-z0-9_-]{11})?,zh-TW(-[A-Za-z0-9_-]{11})?", "繁体中文"),
    ("en(-[A-Za-z0-9_-]{11})?", "英文"),
    ("ja(-[A-Za-z0-9_-]{11})?", "日文"),
    ("ko(-[A-Za-z0-9_-]{11})?", "韩文"),
    ("fr(-[A-Za-z0-9_-]{11})?", "法文"),
    ("de(-[A-Za-z0-9_-]{11})?", "德文"),
    ("es(-[A-Za-z0-9_-]{11})?", "西班牙文"),
    ("ru(-[A-Za-z0-9_-]{11})?", "俄文"),
    ("pt(-[A-Za-z0-9_-]{11})?", "葡萄牙文"),
    ("ar(-[A-Za-z0-9_-]{11})?", "阿拉伯文"),
];

pub const SPONSORBLOCK_CATEGORIES: &[(&str, &str)] = &[
    ("sponsor", "恰饭赞助 (sponsor)"),
    ("selfpromo", "自我推广 (selfpromo)"),
    ("interaction", "求三连/互动 (interaction)"),
    ("intro", "片头过场 (intro)"),
    ("outro", "片尾/鸣谢 (outro)"),
    ("preview", "下集预告/回顾 (preview)"),
    ("music_offtopic", "非音乐片段 (music_offtopic)"),
    ("filler", "注水闲聊 (filler)"),
];

/// Complete set of yt-dlp options configured via UI or CLI.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DownloadOptions {
    pub save_dir: PathBuf,
    pub output_template: String,
    pub windows_filenames: bool,
    pub overwrite_mode: OverwriteMode,
    pub quality_preset: QualityPreset,
    pub custom_format_expr: String,
    pub selected_video_format_id: Option<String>,
    pub selected_audio_format_id: Option<String>,
    #[serde(default)]
    pub selected_video_is_combined: Option<bool>,
    pub merge_output_format: String,
    pub audio_extract: bool,
    pub audio_format: String,
    pub audio_quality: String,
    pub write_subs: bool,
    pub write_auto_subs: bool,
    pub sub_langs: String,
    pub sub_format: String,
    pub embed_subs: bool,
    pub embed_thumbnail: bool,
    pub write_thumbnail: bool,
    pub embed_metadata: bool,
    pub embed_chapters: bool,
    pub sponsorblock_mode: SponsorBlockMode,
    pub sponsorblock_categories: Vec<String>,
    pub download_sections: String,
    pub split_chapters: bool,
    pub force_keyframes_at_cuts: bool,
    pub cookie_browser: CookieBrowser,
    pub cookies_file: String,
    pub proxy: String,
    pub concurrent_fragments: u32,
    pub rate_limit: String,
    pub retries: String,
    pub playlist_mode: PlaylistMode,
    pub playlist_items: String,
    #[serde(default = "default_playlist_end")]
    pub playlist_end: String,
    pub extra_args: String,
}

fn default_playlist_end() -> String {
    "25".to_string()
}

impl Default for DownloadOptions {
    fn default() -> Self {
        let save_dir = dirs::download_dir()
            .or_else(dirs::video_dir)
            .unwrap_or_else(|| PathBuf::from("."));

        Self {
            save_dir,
            output_template: "%(title)s [%(id)s].%(ext)s".to_string(),
            windows_filenames: true,
            overwrite_mode: OverwriteMode::AutoRename,
            quality_preset: QualityPreset::BestMp4,
            custom_format_expr: String::new(),
            selected_video_format_id: None,
            selected_audio_format_id: None,
            selected_video_is_combined: None,
            merge_output_format: String::new(),
            audio_extract: false,
            audio_format: "mp3".to_string(),
            audio_quality: "0".to_string(),
            write_subs: false,
            write_auto_subs: false,
            sub_langs: "zh-Hans(-[A-Za-z0-9_-]{11})?,en(-[A-Za-z0-9_-]{11})?,ja(-[A-Za-z0-9_-]{11})?".to_string(),
            sub_format: "srt".to_string(),
            embed_subs: false,
            embed_thumbnail: true,
            write_thumbnail: false,
            embed_metadata: true,
            embed_chapters: true,
            sponsorblock_mode: SponsorBlockMode::Off,
            sponsorblock_categories: vec![
                "sponsor".to_string(),
                "selfpromo".to_string(),
                "intro".to_string(),
                "outro".to_string(),
            ],
            download_sections: String::new(),
            split_chapters: false,
            force_keyframes_at_cuts: false,
            cookie_browser: CookieBrowser::None,
            cookies_file: String::new(),
            proxy: String::new(),
            concurrent_fragments: 4,
            rate_limit: String::new(),
            retries: "10".to_string(),
            playlist_mode: PlaylistMode::Auto,
            playlist_items: String::new(),
            playlist_end: default_playlist_end(),
            extra_args: String::new(),
        }
    }
}

impl DownloadOptions {
    /// Clear any manually selected video/audio stream IDs.
    pub fn clear_selected_streams(&mut self) {
        self.selected_video_format_id = None;
        self.selected_audio_format_id = None;
        self.selected_video_is_combined = None;
    }

    /// Apply a `QualityPreset` cleanly onto format/audio fields.
    pub fn apply_preset(&mut self, preset: QualityPreset) {
        self.quality_preset = preset;
        if preset != QualityPreset::CustomFormat {
            self.clear_selected_streams();
        }
        match preset {
            QualityPreset::BestMp4 | QualityPreset::BestMkv4K | QualityPreset::Compat1080p => {
                self.audio_extract = false;
                self.merge_output_format.clear();
            }
            QualityPreset::AudioFlac => {
                self.audio_extract = true;
                self.audio_format = "flac".to_string();
            }
            QualityPreset::AudioMp3 => {
                self.audio_extract = true;
                self.audio_format = "mp3".to_string();
            }
            QualityPreset::AudioM4a => {
                self.audio_extract = true;
                self.audio_format = "m4a".to_string();
            }
            QualityPreset::CustomFormat => {
                self.audio_extract = false;
                self.merge_output_format.clear();
            }
        }
    }

    pub fn format_summary(&self) -> String {
        if self.quality_preset == QualityPreset::CustomFormat {
            if !self.custom_format_expr.trim().is_empty() {
                return format!("自定义 ({})", self.custom_format_expr.trim());
            }
            match (&self.selected_video_format_id, &self.selected_audio_format_id) {
                (Some(v), Some(a)) => format!("自定义流 {v}+{a}"),
                (Some(v), None) => {
                    if self.selected_video_is_combined == Some(true) {
                        format!("音视频封装 {v}")
                    } else {
                        format!("视频流 {v}")
                    }
                }
                (None, Some(a)) => format!("音频流 {a}"),
                (None, None) => "自定义 (默认最佳)".to_string(),
            }
        } else {
            self.quality_preset.label().to_string()
        }
    }

    /// Expected video container extension (e.g. `"mp4"` or `"mkv"`) when a preset or
    /// custom merge format expresses a target container.
    pub fn expected_video_container_ext(&self) -> Option<&str> {
        match self.quality_preset {
            QualityPreset::BestMp4 | QualityPreset::Compat1080p => Some("mp4"),
            QualityPreset::BestMkv4K => Some("mkv"),
            QualityPreset::CustomFormat if !self.audio_extract => {
                let mf = self.merge_output_format.trim();
                if mf.is_empty() || mf.eq_ignore_ascii_case("auto") {
                    None
                } else {
                    Some(mf)
                }
            }
            _ => None,
        }
    }
}

/// User-defined named preset template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPreset {
    pub name: String,
    pub options: DownloadOptions,
}

/// Persisted global application configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub dark_mode: bool,
    pub sidebar_collapsed: bool,
    pub max_concurrent_downloads: usize,
    pub clipboard_monitor: bool,
    pub custom_ytdlp_path: Option<PathBuf>,
    pub custom_ffmpeg_path: Option<PathBuf>,
    pub default_options: DownloadOptions,
    pub saved_presets: Vec<SavedPreset>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            dark_mode: true,
            sidebar_collapsed: false,
            max_concurrent_downloads: 3,
            clipboard_monitor: false,
            custom_ytdlp_path: None,
            custom_ffmpeg_path: None,
            default_options: DownloadOptions::default(),
            saved_presets: Vec::new(),
        }
    }
}

impl AppConfig {
    pub fn app_data_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("WinYtdlp")
    }

    pub fn config_file_path() -> PathBuf {
        Self::app_data_dir().join("config.json")
    }

    pub fn load() -> Self {
        Self::load_checked().0
    }

    pub fn load_checked() -> (Self, Option<String>) {
        let path = Self::config_file_path();
        Self::load_checked_from_path(&path)
    }

    pub fn load_checked_from_path(path: &std::path::Path) -> (Self, Option<String>) {
        let raw = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => {
                let warn = format!("读取配置文件失败 ({e})，已临时使用默认配置（请检查权限或文件占用）");
                tracing::warn!("{warn}");
                return (Self::default(), Some(warn));
            }
        };
        match serde_json::from_str::<Self>(&raw) {
            Ok(mut cfg) => {
                migrate_legacy_sub_langs(&mut cfg.default_options.sub_langs);
                for p in &mut cfg.saved_presets {
                    migrate_legacy_sub_langs(&mut p.options.sub_langs);
                }
                (cfg, None)
            }
            Err(e) => {
                let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
                let bak = path.with_file_name(format!("config.json.corrupt.{ts}.bak"));
                let _ = std::fs::copy(path, &bak);
                let warn = format!("配置文件解析失败 ({e})，已备份至 {} 并恢复默认配置", bak.display());
                tracing::warn!("{warn}");
                (Self::default(), Some(warn))
            }
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::config_file_path();
        self.save_to_path(&path)
    }

    pub fn save_to_path(&self, path: &std::path::Path) -> anyhow::Result<()> {
        use anyhow::Context;
        use std::io::Write;
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        std::fs::create_dir_all(dir).with_context(|| format!("创建配置目录失败: {}", dir.display()))?;
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("config.json");
        let tmp_path = dir.join(format!("{file_name}.tmp"));
        let json = serde_json::to_string_pretty(self)?;
        let mut file =
            std::fs::File::create(&tmp_path).with_context(|| format!("创建临时配置失败: {}", tmp_path.display()))?;
        file.write_all(json.as_bytes())
            .with_context(|| format!("写入临时配置失败: {}", tmp_path.display()))?;
        file.sync_all()
            .with_context(|| format!("同步临时配置到磁盘失败: {}", tmp_path.display()))?;
        drop(file);
        std::fs::rename(&tmp_path, path).with_context(|| format!("替换配置文件失败: {}", path.display()))?;
        Ok(())
    }
}

/// Migrate legacy short subtitle language codes (e.g. `zh-Hans`, `en`) to exact regex patterns
/// while preserving any unknown/custom user-specified `yt-dlp` language tokens untouched.
pub fn migrate_legacy_sub_langs(sub_langs: &mut String) {
    let mut cleaned: Vec<String> = Vec::new();
    for raw in sub_langs.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let mapped = match raw {
            "zh-Hans" | "zh.*" => "zh-Hans(-[A-Za-z0-9_-]{11})?",
            "zh-Hant" => "zh-Hant(-[A-Za-z0-9_-]{11})?",
            "zh-TW" => "zh-TW(-[A-Za-z0-9_-]{11})?",
            "en" | "en.*" => "en(-[A-Za-z0-9_-]{11})?",
            "ja" => "ja(-[A-Za-z0-9_-]{11})?",
            "ko" => "ko(-[A-Za-z0-9_-]{11})?",
            "fr" => "fr(-[A-Za-z0-9_-]{11})?",
            "de" => "de(-[A-Za-z0-9_-]{11})?",
            "es" => "es(-[A-Za-z0-9_-]{11})?",
            "ru" => "ru(-[A-Za-z0-9_-]{11})?",
            "pt" => "pt(-[A-Za-z0-9_-]{11})?",
            "ar" => "ar(-[A-Za-z0-9_-]{11})?",
            other => other,
        };
        if !cleaned.iter().any(|s| s == mapped) {
            cleaned.push(mapped.to_string());
        }
    }
    *sub_langs = cleaned.join(",");
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_checked_distinguishes_missing_from_non_not_found_io_error_and_saves_atomically() {
        let root = std::env::temp_dir().join(format!("winytdlp_cfg_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();

        let missing = root.join("missing.json");
        let (_cfg, warn) = AppConfig::load_checked_from_path(&missing);
        assert!(warn.is_none());

        // Reading a directory triggers a non-NotFound IO error (IsADirectory / PermissionDenied).
        let dir_as_file = root.join("dir_cfg");
        std::fs::create_dir_all(&dir_as_file).unwrap();
        let (_cfg2, warn2) = AppConfig::load_checked_from_path(&dir_as_file);
        assert!(warn2.is_some_and(|w| w.contains("读取配置文件失败")));

        let real_cfg_path = root.join("config.json");
        let cfg = AppConfig {
            max_concurrent_downloads: 5,
            ..AppConfig::default()
        };
        cfg.save_to_path(&real_cfg_path).unwrap();
        let (loaded, warn3) = AppConfig::load_checked_from_path(&real_cfg_path);
        assert!(warn3.is_none());
        assert_eq!(loaded.max_concurrent_downloads, 5);

        let _ = std::fs::remove_dir_all(&root);
    }
}
