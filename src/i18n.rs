use serde::{Deserialize, Serialize};

/// Supported UI display languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AppLanguage {
    #[default]
    ZhCn,
    ZhTw,
    En,
    Ja,
    Ko,
}

impl AppLanguage {
    pub const ALL: [Self; 5] = [Self::ZhCn, Self::ZhTw, Self::En, Self::Ja, Self::Ko];

    /// Native display name shown in language selectors regardless of active UI language.
    pub const fn native_label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::En => "English",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
        }
    }

    /// Detect the best initial UI language from the OS user interface locale.
    pub fn detect_system_language() -> Self {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetUserDefaultUILanguage() -> u16;
            }
            // SAFETY: Win32 query returning the current user's UI LANGID.
            let lang_id = unsafe { GetUserDefaultUILanguage() };
            let primary = lang_id & 0x03FF;
            let sub = lang_id >> 10;
            match primary {
                0x04 => match sub {
                    // SUBLANG_CHINESE_TRADITIONAL (0x01), HONGKONG (0x03), MACAU (0x05)
                    0x01 | 0x03 | 0x05 => Self::ZhTw,
                    _ => Self::ZhCn,
                },
                0x11 => Self::Ja, // LANG_JAPANESE
                0x12 => Self::Ko, // LANG_KOREAN
                _ => Self::En,
            }
        }
        #[cfg(not(windows))]
        {
            Self::En
        }
    }
}

/// Select a static string for the active language at zero runtime allocation cost.
#[inline]
pub const fn tr(
    lang: AppLanguage,
    zh: &'static str,
    zh_tw: &'static str,
    en: &'static str,
    ja: &'static str,
    ko: &'static str,
) -> &'static str {
    match lang {
        AppLanguage::ZhCn => zh,
        AppLanguage::ZhTw => zh_tw,
        AppLanguage::En => en,
        AppLanguage::Ja => ja,
        AppLanguage::Ko => ko,
    }
}

/// Translate known runtime stage labels, post-processing stages, binary sources,
/// and sentinel titles into the active language without altering persisted DB strings.
pub fn localize_runtime_text<'a>(raw: &'a str, lang: AppLanguage) -> std::borrow::Cow<'a, str> {
    if lang == AppLanguage::ZhCn {
        return std::borrow::Cow::Borrowed(raw);
    }
    let translated = match raw {
        // TaskProgress default / parser / downloader stage labels
        "等待调度" => Some(tr(lang, "", "等待排程", "Queued", "待機中", "대기 중")),
        "下载媒体流" => Some(tr(
            lang,
            "",
            "下載媒體串流",
            "Downloading media stream",
            "メディアストリームをダウンロード中",
            "미디어 스트림 다운로드 중",
        )),
        "正在通过 ffmpeg 下载媒体流" => Some(tr(
            lang,
            "",
            "正在透過 ffmpeg 下載媒體串流",
            "Downloading stream via ffmpeg",
            "ffmpeg でストリームをダウンロード中",
            "ffmpeg로 스트림 다운로드 중",
        )),
        "正在下载视频封面..." => Some(tr(
            lang,
            "",
            "正在下載影片封面...",
            "Downloading thumbnail...",
            "サムネイルをダウンロード中...",
            "썸네일 다운로드 중...",
        )),
        "正在解析视频流信息..." => Some(tr(
            lang,
            "",
            "正在解析影片串流資訊...",
            "Parsing stream info...",
            "ストリーム情報を解析中...",
            "스트림 정보 분석 중...",
        )),
        "发现同名文件，正在自动编号重下..." => Some(tr(
            lang,
            "",
            "發現同名檔案，正在自動編號重下...",
            "Duplicate filename found, auto-renaming and retrying...",
            "同名ファイルを検出、連番リネームして再試行中...",
            "중복 파일 발견, 자동 번호 부여 후 재시도 중...",
        )),
        "跳过不兼容封面，正在完成保存..." => Some(tr(
            lang,
            "",
            "略過不相容封面，正在完成儲存...",
            "Skipping incompatible thumbnail, finishing save...",
            "非互換サムネイルをスキップして保存を完了中...",
            "호환되지 않는 썸네일을 건너뛰고 저장 완료 중...",
        )),
        "正在录制直播流（实时流无总进度）" => Some(tr(
            lang,
            "",
            "正在錄製直播串流（即時串流無總進度）",
            "Recording live stream (no total progress)",
            "ライブ配信を録画中（総進捗なし）",
            "라이브 스트림 녹화 중 (전체 진행률 없음)",
        )),
        "目标文件已存在（已跳过，未重复下载）" => Some(tr(
            lang,
            "",
            "目標檔案已存在（已略過，未重複下載）",
            "Target file already exists (skipped)",
            "保存先ファイルは既に存在するためスキップしました",
            "대상 파일이 이미 존재합니다 (건너뜀)",
        )),
        "转封装 MP4 失败，已保留原始母版文件" => Some(tr(
            lang,
            "",
            "轉封裝 MP4 失敗，已保留原始母版檔案",
            "MP4 remux failed; original master file preserved",
            "MP4 再格納に失敗したため元のマスターファイルを保持しました",
            "MP4 리먹스 실패, 원본 마스터 파일을 보존했습니다",
        )),
        "Rust 原生 HTTP 流式传输" => Some(tr(
            lang,
            "",
            "Rust 原生 HTTP 串流傳輸",
            "Rust native HTTP streaming",
            "Rust ネイティブ HTTP ストリーミング",
            "Rust 네이티브 HTTP 스트리밍",
        )),
        "下载完成" => Some(tr(
            lang,
            "",
            "下載完成",
            "Download completed",
            "ダウンロード完了",
            "다운로드 완료",
        )),
        "目标文件被占用，等待处理" => Some(tr(
            lang,
            "",
            "目標檔案被佔用，等待處理",
            "Target file locked, waiting for action",
            "保存先ファイルがロック中です（操作待ち）",
            "대상 파일이 잠겨 있어 작업 대기 중",
        )),
        "使用 Firefox Cookie 重试中..." => Some(tr(
            lang,
            "",
            "使用 Firefox Cookie 重試中...",
            "Retrying with Firefox cookies...",
            "Firefox の Cookie を使用して再試行中...",
            "Firefox 쿠키로 재시도 중...",
        )),
        "目标文件被占用" => Some(tr(
            lang,
            "",
            "目標檔案被佔用",
            "Target file locked",
            "ファイルロック中",
            "파일 잠금",
        )),
        "下载出错" => Some(tr(
            lang,
            "",
            "下載出錯",
            "Download error",
            "ダウンロードエラー",
            "다운로드 오류",
        )),
        "已完成" => Some(tr(lang, "", "已完成", "Completed", "完了", "완료")),
        "正在暂停并清理进程..." => Some(tr(
            lang,
            "",
            "正在暫停並清理行程...",
            "Pausing and cleaning up process...",
            "一時停止とプロセス終了中...",
            "일시 중지 및 프로세스 정리 중...",
        )),
        "正在后台覆盖保存..." => Some(tr(
            lang,
            "",
            "正在背景覆寫儲存...",
            "Overwriting target file in background...",
            "バックグラウンドで上書き保存中...",
            "백그라운드에서 덮어쓰기 저장 중...",
        )),
        "重新排队中" => Some(tr(
            lang,
            "",
            "重新排隊中",
            "Re-queued",
            "再キュー中",
            "다시 대기열에 추가됨",
        )),
        "优先排队中" => Some(tr(
            lang,
            "",
            "優先排隊中",
            "Prioritized in queue",
            "優先キューに追加",
            "우선 대기열에 추가됨",
        )),
        "正在后台写入目标文件..." => Some(tr(
            lang,
            "",
            "正在背景寫入目標檔案...",
            "Writing target file in background...",
            "バックグラウンドで保存中...",
            "백그라운드에서 대상 파일 저장 중...",
        )),
        "正在连接 GitHub" => Some(tr(
            lang,
            "",
            "正在連線 GitHub",
            "Connecting to GitHub",
            "GitHub へ接続中",
            "GitHub 연결 중",
        )),
        // Storage / pause / resume stage labels
        "已暂停（上次退出前等待中）" => Some(tr(
            lang,
            "",
            "已暫停（上次結束前等待中）",
            "Paused (was queued before exit)",
            "一時停止（終了前は待機中）",
            "일시 중지됨 (종료 전 대기 중)",
        )),
        "已暂停（点击继续可续录并自动合并分段）" => Some(tr(
            lang,
            "",
            "已暫停（點擊繼續可續錄並自動合併分段）",
            "Paused (resume to continue recording & auto-merge)",
            "一時停止（再開で録画を続行しセグメントを自動結合）",
            "일시 중지됨 (계속을 누르면 녹화 재개 및 자동 병합)",
        )),
        "已暂停（上次退出中断，支持断点续传）" => Some(tr(
            lang,
            "",
            "已暫停（上次結束中斷，支援斷點續傳）",
            "Paused (interrupted on exit, resumable)",
            "一時停止（終了時中断・レジューム対応）",
            "일시 중지됨 (종료 시 중단, 이어받기 지원)",
        )),
        "已暂停（上次后处理中断，可继续完成）" => Some(tr(
            lang,
            "",
            "已暫停（上次後處理中斷，可繼續完成）",
            "Paused (post-processing interrupted, resumable)",
            "一時停止（後処理中断・再開可能）",
            "일시 중지됨 (후처리 중단, 재개 가능)",
        )),
        "已暂停（支持断点续传）" => Some(tr(
            lang,
            "",
            "已暫停（支援斷點續傳）",
            "Paused (resumable)",
            "一時停止（レジューム対応）",
            "일시 중지됨 (이어받기 지원)",
        )),
        // Post-processing stages
        "正在混流音视频 (ffmpeg)" => Some(tr(
            lang,
            "",
            "正在混流音訊與視訊 (ffmpeg)",
            "Muxing audio & video (ffmpeg)",
            "映像と音声を結合中 (ffmpeg)",
            "영상 및 음성 병합 중 (ffmpeg)",
        )),
        "正在转换视频容器 (ffmpeg)" => Some(tr(
            lang,
            "",
            "正在轉換影片容器 (ffmpeg)",
            "Converting video container (ffmpeg)",
            "動画コンテナを変換中 (ffmpeg)",
            "동영상 컨테이너 변환 중 (ffmpeg)",
        )),
        "正在提取并转码音频" => Some(tr(
            lang,
            "",
            "正在擷取並轉碼音訊",
            "Extracting & transcoding audio",
            "音声を抽出・変換中",
            "오디오 추출 및 변환 중",
        )),
        "正在内嵌字幕" => Some(tr(
            lang,
            "",
            "正在內嵌字幕",
            "Embedding subtitles",
            "字幕を埋め込み中",
            "자막 삽입 중",
        )),
        "正在写入视频封面" => Some(tr(
            lang,
            "",
            "正在寫入影片封面",
            "Embedding thumbnail",
            "サムネイルを書き込み中",
            "썸네일 삽입 중",
        )),
        "正在写入媒体元数据" => Some(tr(
            lang,
            "",
            "正在寫入媒體中繼資料",
            "Writing media metadata",
            "メディアメタデータを書き込み中",
            "미디어 메타데이터 기록 중",
        )),
        "正在处理 SponsorBlock 章节/剪辑" => Some(tr(
            lang,
            "",
            "正在處理 SponsorBlock 章節/剪輯",
            "Processing SponsorBlock chapters/cuts",
            "SponsorBlock チャプター/カットを処理中",
            "SponsorBlock 챕터/구간 처리 중",
        )),
        "正在按章节拆分视频" => Some(tr(
            lang,
            "",
            "正在依章節拆分影片",
            "Splitting video by chapters",
            "チャプターごとに分割中",
            "챕터별로 동영상 분할 중",
        )),
        "正在无损合并/封装直播视频..." => Some(tr(
            lang,
            "",
            "正在無損合併/封裝直播影片...",
            "Losslessly merging/remuxing live stream...",
            "ライブ映像を無劣化結合/格納中...",
            "라이브 영상 무손실 병합/저장 중...",
        )),
        "正在合并保存已录直播分段..." => Some(tr(
            lang,
            "",
            "正在合併儲存已錄直播分段...",
            "Merging recorded live segments...",
            "録画済みライブセグメントを結合中...",
            "녹화된 라이브 세그먼트 병합 중...",
        )),
        "正在覆盖保存目标文件..." => Some(tr(
            lang,
            "",
            "正在覆寫儲存目標檔案...",
            "Overwriting target file...",
            "保存先ファイルを上書き中...",
            "대상 파일 덮어쓰기 중...",
        )),
        "正在另存为目标文件..." => Some(tr(
            lang,
            "",
            "正在另存為目標檔案...",
            "Saving to new target file...",
            "別名で保存中...",
            "다른 이름으로 저장 중...",
        )),
        "混流中" => Some(tr(lang, "", "混流中", "Muxing", "結合中", "병합 중")),
        // Binary detection sources
        "未检测到" => Some(tr(lang, "", "未偵測到", "Not detected", "未検出", "감지되지 않음")),
        "自定义路径" => Some(tr(
            lang,
            "",
            "自訂路徑",
            "Custom path",
            "カスタムパス",
            "사용자 지정 경로",
        )),
        "程序同级目录" => Some(tr(
            lang,
            "",
            "程式同級目錄",
            "App directory",
            "アプリ同階層フォルダ",
            "앱 디렉터리",
        )),
        "WinYtdlp 托管内核" => Some(tr(
            lang,
            "",
            "WinYtdlp 託管核心",
            "WinYtdlp managed",
            "WinYtdlp 管理バイナリ",
            "WinYtdlp 관리 바이너리",
        )),
        "系统 PATH" => Some(tr(lang, "", "系統 PATH", "System PATH", "システム PATH", "시스템 PATH")),
        "已安装" => Some(tr(lang, "", "已安裝", "Installed", "インストール済み", "설치됨")),
        // Binary download / update progress
        "正在获取官方 SHA-256 校验清单" => Some(tr(
            lang,
            "",
            "正在取得官方 SHA-256 校驗清單",
            "Fetching official SHA-256 checksums...",
            "公式 SHA-256 チェックサムを取得中...",
            "공식 SHA-256 체크섬 가져오는 중...",
        )),
        "正在下载 ffmpeg 套件" => Some(tr(
            lang,
            "",
            "正在下載 ffmpeg 套件",
            "Downloading ffmpeg bundle...",
            "ffmpeg パッケージをダウンロード中...",
            "ffmpeg 패키지 다운로드 중...",
        )),
        "正在解压 ffmpeg.exe 与 ffprobe.exe" => Some(tr(
            lang,
            "",
            "正在解壓縮 ffmpeg.exe 與 ffprobe.exe",
            "Extracting ffmpeg.exe and ffprobe.exe...",
            "ffmpeg.exe と ffprobe.exe を展開中...",
            "ffmpeg.exe 및 ffprobe.exe 압축 해제 중...",
        )),
        // Sentinel entry title
        "未命名条目" => Some(tr(
            lang,
            "未命名条目",
            "未命名項目",
            "Untitled entry",
            "無題の項目",
            "제목 없는 항목",
        )),
        _ => None,
    };

    if let Some(t) = translated {
        return std::borrow::Cow::Borrowed(t);
    }

    if let Some(rest) = raw.strip_prefix("站点要求等待 ").and_then(|s| s.strip_suffix(" 秒...")) {
        return std::borrow::Cow::Owned(match lang {
            AppLanguage::ZhCn => raw.to_string(),
            AppLanguage::ZhTw => format!("站台要求等待 {rest} 秒..."),
            AppLanguage::En => format!("Site requested waiting {rest}s..."),
            AppLanguage::Ja => format!("サイト側の待機要求: {rest} 秒..."),
            AppLanguage::Ko => format!("사이트 대기 요청: {rest}초..."),
        });
    }

    std::borrow::Cow::Borrowed(raw)
}
