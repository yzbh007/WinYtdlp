use crate::i18n::{AppLanguage, tr};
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

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            QualityPreset::BestMp4 => tr(
                lang,
                "最佳画质 MP4",
                "最佳畫質 MP4",
                "Best Quality MP4",
                "最高画質 MP4",
                "최고 화질 MP4",
            ),
            QualityPreset::BestMkv4K => tr(
                lang,
                "原画 4K/8K MKV",
                "原畫 4K/8K MKV",
                "Original 4K/8K MKV",
                "オリジナル 4K/8K MKV",
                "원본 4K/8K MKV",
            ),
            QualityPreset::Compat1080p => tr(
                lang,
                "1080p 高兼容",
                "1080p 高相容",
                "1080p Compatible",
                "1080p 高互換",
                "1080p 고호환",
            ),
            QualityPreset::AudioFlac => tr(
                lang,
                "FLAC 音频（转码）",
                "FLAC 音訊（轉碼）",
                "FLAC Audio (Transcode)",
                "FLAC 音声（変換）",
                "FLAC 오디오 (변환)",
            ),
            QualityPreset::AudioMp3 => tr(
                lang,
                "通用音频 MP3",
                "通用音訊 MP3",
                "Universal Audio MP3",
                "汎用音声 MP3",
                "범용 오디오 MP3",
            ),
            QualityPreset::AudioM4a => tr(
                lang,
                "高音质 M4A",
                "高音質 M4A",
                "High-Quality M4A",
                "高音質 M4A",
                "고음질 M4A",
            ),
            QualityPreset::CustomFormat => tr(
                lang,
                "自定义流 / -f 表达式",
                "自訂串流 / -f 運算式",
                "Custom Stream / -f Expr",
                "カスタムストリーム / -f 式",
                "사용자 지정 스트림 / -f 식",
            ),
        }
    }

    pub fn subtitle(self, lang: AppLanguage) -> &'static str {
        match self {
            QualityPreset::BestMp4 => tr(
                lang,
                "不限分辨率与编码，优先 MP4+M4A",
                "不限解析度與編碼，優先 MP4+M4A",
                "Unlimited resolution & codec, prefer MP4+M4A",
                "解像度・コーデック無制限、MP4+M4A 優先",
                "해상도·코덱 무제한, MP4+M4A 우선",
            ),
            QualityPreset::BestMkv4K => tr(
                lang,
                "无损混流最高可用编码 (VP9/AV1/Opus)",
                "無損混流最高可用編碼 (VP9/AV1/Opus)",
                "Lossless muxing of best codecs (VP9/AV1/Opus)",
                "最高画質コーデックを無劣化結合 (VP9/AV1/Opus)",
                "최상급 코덱 무손실 병합 (VP9/AV1/Opus)",
            ),
            QualityPreset::Compat1080p => tr(
                lang,
                "优先 1080p H.264+AAC, 剪辑/手机友好",
                "優先 1080p H.264+AAC，剪輯/手機友善",
                "Prefer 1080p H.264+AAC, editor/mobile friendly",
                "1080p H.264+AAC 優先、編集・スマホ向け",
                "1080p H.264+AAC 우선, 편집·모바일 호환",
            ),
            QualityPreset::AudioFlac => tr(
                lang,
                "提取最佳音轨并转为 FLAC 无损",
                "擷取最佳音軌並轉為 FLAC 無損",
                "Extract best audio and transcode to lossless FLAC",
                "最高音質トラックを抽出し FLAC へ可逆変換",
                "최고 음질 트랙을 추출하여 무손실 FLAC 변환",
            ),
            QualityPreset::AudioMp3 => tr(
                lang,
                "提取最佳音轨并转为高音质 MP3",
                "擷取最佳音軌並轉為高音質 MP3",
                "Extract best audio and transcode to high-quality MP3",
                "最高音質トラックを抽出し高音質 MP3 へ変換",
                "최고 음질 트랙을 추출하여 고음질 MP3 변환",
            ),
            QualityPreset::AudioM4a => tr(
                lang,
                "提取最佳音轨为 M4A 并支持内嵌封面",
                "擷取最佳音軌為 M4A 並支援內嵌封面",
                "Extract best audio as M4A with embedded cover",
                "M4A として音声抽出しカバー埋め込みに対応",
                "M4A로 오디오 추출 및 앨범 아트 삽입 지원",
            ),
            QualityPreset::CustomFormat => tr(
                lang,
                "从流选择器勾选或直接输入 -f 表达式",
                "從串流選擇器勾選或直接輸入 -f 運算式",
                "Pick from stream selector or enter -f expression",
                "ストリーム選択または -f 式を直接入力",
                "스트림 선택기에서 고르거나 -f 식 직접 입력",
            ),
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

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            OverwriteMode::AutoRename => tr(
                lang,
                "自动添加数字序号另存",
                "自動加上數字序號另存",
                "Auto-rename with numeric suffix",
                "連番を付けて自動リネーム保存",
                "숫자 접미사를 붙여 자동 이름 변경 저장",
            ),
            OverwriteMode::SkipExisting => tr(
                lang,
                "跳过已存在文件 (--no-overwrites)",
                "略過已存在檔案 (--no-overwrites)",
                "Skip existing files (--no-overwrites)",
                "既存ファイルをスキップ (--no-overwrites)",
                "기존 파일 건너뛰기 (--no-overwrites)",
            ),
            OverwriteMode::ForceOverwrite => tr(
                lang,
                "覆盖已有文件 (--force-overwrites)",
                "覆寫已有檔案 (--force-overwrites)",
                "Force overwrite existing (--force-overwrites)",
                "既存ファイルを上書き (--force-overwrites)",
                "기존 파일 덮어쓰기 (--force-overwrites)",
            ),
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

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            CookieBrowser::None => tr(
                lang,
                "不使用浏览器 Cookie",
                "不使用瀏覽器 Cookie",
                "Do not use browser cookies",
                "ブラウザの Cookie を使用しない",
                "브라우저 쿠키 사용 안 함",
            ),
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

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            SponsorBlockMode::Off => tr(lang, "关闭", "關閉", "Off", "オフ", "끄기"),
            SponsorBlockMode::Mark => tr(
                lang,
                "仅标记章节 (--sponsorblock-mark)",
                "僅標記章節 (--sponsorblock-mark)",
                "Mark chapters only (--sponsorblock-mark)",
                "チャプターのみマーク (--sponsorblock-mark)",
                "챕터만 표시 (--sponsorblock-mark)",
            ),
            SponsorBlockMode::Remove => tr(
                lang,
                "自动剪除片段 (--sponsorblock-remove)",
                "自動剪除片段 (--sponsorblock-remove)",
                "Remove segments (--sponsorblock-remove)",
                "該当区間を自動カット (--sponsorblock-remove)",
                "해당 구간 자동 제거 (--sponsorblock-remove)",
            ),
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

    pub fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            PlaylistMode::Auto => tr(lang, "自动识别", "自動識別", "Auto-detect", "自動判別", "자동 감지"),
            PlaylistMode::SingleVideo => tr(
                lang,
                "仅下载当前单视频 (--no-playlist)",
                "僅下載目前單一影片 (--no-playlist)",
                "Single video only (--no-playlist)",
                "単一動画のみ (--no-playlist)",
                "단일 동영상만 (--no-playlist)",
            ),
            PlaylistMode::FullPlaylist => tr(
                lang,
                "下载整个播放列表 (--yes-playlist)",
                "下載整個播放清單 (--yes-playlist)",
                "Full playlist (--yes-playlist)",
                "プレイリスト全体 (--yes-playlist)",
                "전체 재생목록 (--yes-playlist)",
            ),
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

pub fn output_template_label(idx: usize, lang: AppLanguage) -> &'static str {
    match idx {
        0 => tr(
            lang,
            "标题 [ID] (默认)",
            "標題 [ID] (預設)",
            "Title [ID] (Default)",
            "タイトル [ID] (既定)",
            "제목 [ID] (기본)",
        ),
        1 => tr(
            lang,
            "作者文件夹/标题",
            "作者資料夾/標題",
            "Uploader Folder / Title",
            "投稿者フォルダ/タイトル",
            "업로더 폴더/제목",
        ),
        2 => tr(
            lang,
            "日期前缀 - 标题",
            "日期前綴 - 標題",
            "Date Prefix - Title",
            "日付接頭辞 - タイトル",
            "날짜 접두사 - 제목",
        ),
        3 => tr(
            lang,
            "播放列表目录/序号 - 标题",
            "播放清單目錄/序號 - 標題",
            "Playlist Folder / Index - Title",
            "プレイリスト/連番 - タイトル",
            "재생목록/번호 - 제목",
        ),
        4 => tr(
            lang,
            "标题 [分辨率]",
            "標題 [解析度]",
            "Title [Resolution]",
            "タイトル [解像度]",
            "제목 [해상도]",
        ),
        _ => "",
    }
}

pub fn template_variable_label(var: &str, lang: AppLanguage) -> &'static str {
    match var {
        "%(title)s" => tr(lang, "视频标题", "影片標題", "Title", "動画タイトル", "동영상 제목"),
        "%(id)s" => tr(lang, "视频ID", "影片ID", "Video ID", "動画ID", "동영상 ID"),
        "%(uploader)s" => tr(lang, "作者/UP主", "作者/頻道", "Uploader", "投稿者", "업로더"),
        "%(upload_date>%Y-%m-%d)s" => tr(lang, "发布日期", "發布日期", "Upload Date", "投稿日", "업로드 날짜"),
        "%(height)sp" => tr(lang, "视频高度", "影片高度", "Height", "解像度(高さ)", "세로 해상도"),
        "%(playlist_title)s" => tr(
            lang,
            "列表名称",
            "清單名稱",
            "Playlist Title",
            "プレイリスト名",
            "재생목록 이름",
        ),
        "%(playlist_index)02d" => tr(
            lang,
            "列表序号",
            "清單序號",
            "Playlist Index",
            "リスト連番",
            "목록 번호",
        ),
        "%(ext)s" => tr(lang, "扩展名", "副檔名", "Extension", "拡張子", "확장자"),
        _ => "",
    }
}

pub fn subtitle_language_label<'a>(pattern: &'a str, lang: AppLanguage) -> &'a str {
    match pattern {
        "zh-Hans(-[A-Za-z0-9_-]{11})?" => tr(
            lang,
            "简体中文",
            "簡體中文",
            "Simplified Chinese",
            "簡体字中国語",
            "중국어(간체)",
        ),
        "zh-Hant(-[A-Za-z0-9_-]{11})?,zh-TW(-[A-Za-z0-9_-]{11})?" => tr(
            lang,
            "繁体中文",
            "繁體中文",
            "Traditional Chinese",
            "繁体字中国語",
            "중국어(번체)",
        ),
        "en(-[A-Za-z0-9_-]{11})?" => tr(lang, "英文", "英文", "English", "英語", "영어"),
        "ja(-[A-Za-z0-9_-]{11})?" => tr(lang, "日文", "日文", "Japanese", "日本語", "일본어"),
        "ko(-[A-Za-z0-9_-]{11})?" => tr(lang, "韩文", "韓文", "Korean", "韓国語", "한국어"),
        "fr(-[A-Za-z0-9_-]{11})?" => tr(lang, "法文", "法文", "French", "フランス語", "프랑스어"),
        "de(-[A-Za-z0-9_-]{11})?" => tr(lang, "德文", "德文", "German", "ドイツ語", "독일어"),
        "es(-[A-Za-z0-9_-]{11})?" => tr(lang, "西班牙文", "西班牙文", "Spanish", "スペイン語", "스페인어"),
        "ru(-[A-Za-z0-9_-]{11})?" => tr(lang, "俄文", "俄文", "Russian", "ロシア語", "러시아어"),
        "pt(-[A-Za-z0-9_-]{11})?" => tr(lang, "葡萄牙文", "葡萄牙文", "Portuguese", "ポルトガル語", "포르투갈어"),
        "ar(-[A-Za-z0-9_-]{11})?" => tr(lang, "阿拉伯文", "阿拉伯文", "Arabic", "アラビア語", "아랍어"),
        _ => pattern,
    }
}

pub fn sponsorblock_category_label<'a>(cat: &'a str, lang: AppLanguage) -> &'a str {
    match cat {
        "sponsor" => tr(
            lang,
            "恰饭赞助 (sponsor)",
            "業配贊助 (sponsor)",
            "Sponsor (sponsor)",
            "スポンサー広告 (sponsor)",
            "스폰서 광고 (sponsor)",
        ),
        "selfpromo" => tr(
            lang,
            "自我推广 (selfpromo)",
            "自我推廣 (selfpromo)",
            "Self-Promotion (selfpromo)",
            "自己宣伝 (selfpromo)",
            "자기 홍보 (selfpromo)",
        ),
        "interaction" => tr(
            lang,
            "求三连/互动 (interaction)",
            "按讚訂閱提醒 (interaction)",
            "Interaction Reminder (interaction)",
            "高評価・登録促進 (interaction)",
            "좋아요/구독 유도 (interaction)",
        ),
        "intro" => tr(
            lang,
            "片头过场 (intro)",
            "片頭過場 (intro)",
            "Intro / Intermission (intro)",
            "イントロ (intro)",
            "인트로 (intro)",
        ),
        "outro" => tr(
            lang,
            "片尾/鸣谢 (outro)",
            "片尾/鳴謝 (outro)",
            "Outro / Credits (outro)",
            "アウトロ (outro)",
            "아웃트로 (outro)",
        ),
        "preview" => tr(
            lang,
            "下集预告/回顾 (preview)",
            "下集預告/回顧 (preview)",
            "Preview / Recap (preview)",
            "予告・振り返り (preview)",
            "예고편/요약 (preview)",
        ),
        "music_offtopic" => tr(
            lang,
            "非音乐片段 (music_offtopic)",
            "非音樂片段 (music_offtopic)",
            "Non-Music Section (music_offtopic)",
            "非音楽パート (music_offtopic)",
            "비음악 구간 (music_offtopic)",
        ),
        "filler" => tr(
            lang,
            "注水闲聊 (filler)",
            "閒聊灌水 (filler)",
            "Filler / Tangent (filler)",
            "雑談・余談 (filler)",
            "잡담/여담 (filler)",
        ),
        _ => cat,
    }
}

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

    pub fn format_summary(&self, lang: AppLanguage) -> String {
        if self.quality_preset == QualityPreset::CustomFormat {
            if !self.custom_format_expr.trim().is_empty() {
                return match lang {
                    AppLanguage::ZhCn => format!("自定义 ({})", self.custom_format_expr.trim()),
                    AppLanguage::ZhTw => format!("自訂 ({})", self.custom_format_expr.trim()),
                    AppLanguage::En => format!("Custom ({})", self.custom_format_expr.trim()),
                    AppLanguage::Ja => format!("カスタム ({})", self.custom_format_expr.trim()),
                    AppLanguage::Ko => format!("사용자 지정 ({})", self.custom_format_expr.trim()),
                };
            }
            match (&self.selected_video_format_id, &self.selected_audio_format_id) {
                (Some(v), Some(a)) => match lang {
                    AppLanguage::ZhCn => format!("自定义流 {v}+{a}"),
                    AppLanguage::ZhTw => format!("自訂串流 {v}+{a}"),
                    AppLanguage::En => format!("Custom {v}+{a}"),
                    AppLanguage::Ja => format!("カスタム {v}+{a}"),
                    AppLanguage::Ko => format!("사용자 지정 {v}+{a}"),
                },
                (Some(v), None) => {
                    if self.selected_video_is_combined == Some(true) {
                        match lang {
                            AppLanguage::ZhCn => format!("音视频封装 {v}"),
                            AppLanguage::ZhTw => format!("影音封裝 {v}"),
                            AppLanguage::En => format!("Combined {v}"),
                            AppLanguage::Ja => format!("映像+音声 {v}"),
                            AppLanguage::Ko => format!("영상+음성 {v}"),
                        }
                    } else {
                        match lang {
                            AppLanguage::ZhCn => format!("视频流 {v}"),
                            AppLanguage::ZhTw => format!("視訊串流 {v}"),
                            AppLanguage::En => format!("Video {v}"),
                            AppLanguage::Ja => format!("映像ストリーム {v}"),
                            AppLanguage::Ko => format!("비디오 스트림 {v}"),
                        }
                    }
                }
                (None, Some(a)) => match lang {
                    AppLanguage::ZhCn => format!("音频流 {a}"),
                    AppLanguage::ZhTw => format!("音訊串流 {a}"),
                    AppLanguage::En => format!("Audio {a}"),
                    AppLanguage::Ja => format!("音声ストリーム {a}"),
                    AppLanguage::Ko => format!("오디오 스트림 {a}"),
                },
                (None, None) => tr(
                    lang,
                    "自定义 (默认最佳)",
                    "自訂 (預設最佳)",
                    "Custom (Best Default)",
                    "カスタム (既定最高)",
                    "사용자 지정 (기본 최상)",
                )
                .to_string(),
            }
        } else {
            self.quality_preset.label(lang).to_string()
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
    #[serde(default = "AppLanguage::detect_system_language")]
    pub language: AppLanguage,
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
            language: AppLanguage::detect_system_language(),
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
                let lang = AppLanguage::detect_system_language();
                let warn = match lang {
                    AppLanguage::ZhCn => format!("读取配置文件失败 ({e})，已临时使用默认配置（请检查权限或文件占用）"),
                    AppLanguage::ZhTw => format!("讀取設定檔失敗 ({e})，已暫時使用預設設定（請檢查權限或檔案佔用）"),
                    AppLanguage::En => format!(
                        "Failed to read config file ({e}); using default settings temporarily (check permissions or file lock)."
                    ),
                    AppLanguage::Ja => format!(
                        "設定ファイルの読み込みに失敗しました ({e})。一時的に既定設定を使用します（権限やファイルロックを確認してください）。"
                    ),
                    AppLanguage::Ko => format!(
                        "설정 파일을 읽지 못했습니다 ({e}). 임시로 기본 설정을 사용합니다 (권한 또는 파일 잠금을 확인하세요)."
                    ),
                };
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
                let lang = AppLanguage::detect_system_language();
                let warn = match lang {
                    AppLanguage::ZhCn => format!("配置文件解析失败 ({e})，已备份至 {} 并恢复默认配置", bak.display()),
                    AppLanguage::ZhTw => format!("設定檔解析失敗 ({e})，已備份至 {} 並還原預設設定", bak.display()),
                    AppLanguage::En => format!(
                        "Failed to parse config file ({e}); backed up to {} and restored defaults.",
                        bak.display()
                    ),
                    AppLanguage::Ja => format!(
                        "設定ファイルの解析に失敗しました ({e})。{} にバックアップし、既定設定を復元しました。",
                        bak.display()
                    ),
                    AppLanguage::Ko => format!(
                        "설정 파일 파싱에 실패했습니다 ({e}). {}에 백업하고 기본 설정을 복원했습니다.",
                        bak.display()
                    ),
                };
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
        assert!(warn2.is_some());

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
