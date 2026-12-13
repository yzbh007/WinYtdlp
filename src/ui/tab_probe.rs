use egui::{Color32, CornerRadius, RichText, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};

use crate::config::{DownloadOptions, QualityPreset, SavedPreset};
use crate::engine::prober::is_valid_http_url;
use crate::i18n::{AppLanguage, localize_runtime_text, tr};
use crate::models::{
    EngineKind, VideoInfo, extract_current_video_id, format_bytes, format_duration, format_subtitle_summary,
    format_view_count, has_list_param, is_rd_playlist_url, strip_playlist_params,
};
use crate::ui::theme::{
    Palette, adaptive_thumb_size, attach_text_edit_context_menu, badge, card_frame, display_extractor_name,
    elevated_card_frame, primary_button, primary_button_enabled, render_error_banner, secondary_button,
    secondary_button_enabled, square_checkbox, ui_language,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamFilter {
    All,
    Combined,
    VideoOnly,
    AudioOnly,
}

impl StreamFilter {
    const ALL: [StreamFilter; 4] = [
        StreamFilter::All,
        StreamFilter::Combined,
        StreamFilter::VideoOnly,
        StreamFilter::AudioOnly,
    ];

    fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            StreamFilter::All => tr(lang, "全部流", "全部串流", "All Streams", "すべて", "전체"),
            StreamFilter::Combined => tr(lang, "音视频封装", "影音封裝", "Combined", "映像+音声", "영상+음성"),
            StreamFilter::VideoOnly => tr(lang, "纯视频流", "純視訊串流", "Video Only", "映像のみ", "비디오만"),
            StreamFilter::AudioOnly => tr(lang, "纯音频流", "純音訊串流", "Audio Only", "音声のみ", "오디오만"),
        }
    }
}

pub enum ProbeAction {
    StartProbe(String),
    CancelActive,
    DrillDown(String),
    GoBack,
    EnqueueSingle {
        url: String,
        title: String,
        extractor: Option<String>,
        thumbnail: Option<String>,
        is_live: bool,
        options: Box<DownloadOptions>,
    },
    EnqueueBatchUrls {
        urls: Vec<String>,
        options: Box<DownloadOptions>,
        skipped_note: Option<String>,
    },
    EnqueuePlaylistSelected {
        info: Box<VideoInfo>,
        options: Box<DownloadOptions>,
    },
    CopyError(String),
    ShowToast(String),
    OpenToolbox,
}

const BATCH_ENQUEUE_CONFIRM_THRESHOLD: usize = 10;

pub enum PendingBatchConfirm {
    Playlist {
        selected_count: usize,
        info: Box<VideoInfo>,
        options: Box<DownloadOptions>,
    },
    BatchUrls {
        urls: Vec<String>,
        options: Box<DownloadOptions>,
        skipped_note: Option<String>,
    },
}

pub struct ProbeTabState {
    pub url_input: String,
    pub batch_urls_input: String,
    pub show_batch_box: bool,
    pub probing: bool,
    pub pending_validations: usize,
    pub probe_seq: u64,
    pub validation_seq: u64,
    pub probe_error: Option<String>,
    pub probed_info: Option<VideoInfo>,
    pub used_firefox_cookies: bool,
    pub stream_filter: StreamFilter,
    pub show_stream_selector: bool,
    pub selected_preset_name: Option<String>,
    pub preset_options: Option<DownloadOptions>,
    pub pending_batch_confirm: Option<PendingBatchConfirm>,
    pub probe_history: Vec<(String, VideoInfo)>,
}

impl ProbeTabState {
    pub fn is_validating(&self) -> bool {
        self.pending_validations > 0
    }
}

impl Default for ProbeTabState {
    fn default() -> Self {
        Self {
            url_input: String::new(),
            batch_urls_input: String::new(),
            show_batch_box: false,
            probing: false,
            pending_validations: 0,
            probe_seq: 0,
            validation_seq: 0,
            probe_error: None,
            probed_info: None,
            used_firefox_cookies: false,
            stream_filter: StreamFilter::All,
            show_stream_selector: false,
            selected_preset_name: None,
            preset_options: None,
            pending_batch_confirm: None,
            probe_history: Vec::new(),
        }
    }
}

fn active_template_options(
    selected_preset_name: Option<&str>,
    default_options: &DownloadOptions,
    saved_presets: &[SavedPreset],
) -> DownloadOptions {
    selected_preset_name
        .and_then(|name| saved_presets.iter().find(|p| p.name == name))
        .map(|p| p.options.clone())
        .unwrap_or_else(|| default_options.clone())
}

pub fn render_probe_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut ProbeTabState,
    default_options: &DownloadOptions,
    saved_presets: &[SavedPreset],
    ytdlp_ready: bool,
) -> Vec<ProbeAction> {
    let mut actions = Vec::new();

    // Sync selected preset if it was deleted in settings.
    if let Some(name) = state.selected_preset_name.as_deref()
        && !saved_presets.iter().any(|p| p.name == name)
    {
        state.selected_preset_name = None;
        state.preset_options = Some(default_options.clone());
    }
    if state.preset_options.is_none() {
        state.preset_options = Some(default_options.clone());
    }

    let lang = ui_language(ui.ctx());
    // 1. Hero URL input card
    card_frame(palette).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = 32.0;
            ui.label(
                RichText::new(tr(
                    lang,
                    "新建任务与媒体解析",
                    "新增任務與媒體解析",
                    "New Task & Media Probe",
                    "新規タスクとメディア解析",
                    "새 작업 및 미디어 분석",
                ))
                .size(19.0)
                .strong()
                .color(palette.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(
                    ui,
                    palette,
                    if state.show_batch_box {
                        tr(lang, "收起批量导入", "收合批次匯入", "Hide Batch Import", "一括入力を閉じる", "일괄 입력 닫기")
                    } else {
                        tr(lang, "批量多链接导入", "批次多連結匯入", "Batch URL Import", "複数 URL 一括入力", "여러 URL 일괄 입력")
                    },
                )
                .clicked()
                {
                    state.show_batch_box = !state.show_batch_box;
                }

                if !saved_presets.is_empty() {
                    ui.add_space(6.0);
                    let default_lbl = tr(lang, "通用默认配置", "通用預設設定", "Global Default", "共通既定設定", "공통 기본 설정");
                    let selected_label = state.selected_preset_name.as_deref().unwrap_or(default_lbl);
                    let selected_text = match lang {
                        AppLanguage::ZhCn => format!("模板: {selected_label}"),
                        AppLanguage::ZhTw => format!("範本: {selected_label}"),
                        AppLanguage::En => format!("Preset: {selected_label}"),
                        AppLanguage::Ja => format!("プリセット: {selected_label}"),
                        AppLanguage::Ko => format!("프리셋: {selected_label}"),
                    };
                    egui::ComboBox::from_id_salt("probe_preset_combo")
                        .height(360.0)
                        .selected_text(selected_text)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(state.selected_preset_name.is_none(), default_lbl)
                                .clicked()
                            {
                                state.selected_preset_name = None;
                                state.preset_options = Some(default_options.clone());
                            }
                            for preset in saved_presets {
                                let is_sel = state.selected_preset_name.as_deref() == Some(preset.name.as_str());
                                if ui.selectable_label(is_sel, &preset.name).clicked() {
                                    state.selected_preset_name = Some(preset.name.clone());
                                    state.preset_options = Some(preset.options.clone());
                                }
                            }
                        });
                }
            });
        });

        ui.add_space(8.0);

        let avail_w = ui.available_width();
        let has_clear = !state.url_input.is_empty() || state.probed_info.is_some() || state.probe_error.is_some();
        let has_matching_probe = state.probed_info.as_ref().is_some_and(|i| {
            let trimmed = state.url_input.trim();
            !trimmed.is_empty() && i.webpage_url == trimmed
        });
        let show_direct_enqueue = !has_matching_probe;
        let single_row = avail_w >= 520.0;

        let render_url_input = |ui: &mut egui::Ui, url_input: &mut String, width: f32| -> bool {
            let resp = ui.add_sized(
                [width, 32.0],
                egui::TextEdit::singleline(url_input)
                    .vertical_align(egui::Align::Center)
                    .margin(egui::Margin::symmetric(10, 6))
                    .hint_text(tr(
                        lang,
                        "输入或粘贴视频、音频或播放列表URL...",
                        "輸入或貼上影片、音訊或播放清單 URL...",
                        "Enter or paste a video, audio, or playlist URL...",
                        "動画・音声・プレイリストの URL を入力または貼り付け...",
                        "동영상, 오디오 또는 재생목록 URL을 입력하거나 붙여넣기...",
                    )),
            );
            attach_text_edit_context_menu(&resp, url_input, false);
            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
        };

        let push_direct_enqueue = |state: &ProbeTabState, actions: &mut Vec<ProbeAction>| {
            let url = state.url_input.trim().to_string();
            if !is_valid_http_url(&url) {
                actions.push(ProbeAction::ShowToast(
                    tr(
                        lang,
                        "请输入有效的 http:// 或 https:// 链接",
                        "請輸入有效的 http:// 或 https:// 連結",
                        "Please enter a valid http:// or https:// URL",
                        "有効な http:// または https:// URL を入力してください",
                        "유효한 http:// 또는 https:// URL을 입력하세요",
                    )
                    .to_string(),
                ));
            } else {
                let template_opts =
                    active_template_options(state.selected_preset_name.as_deref(), default_options, saved_presets);
                actions.push(ProbeAction::EnqueueSingle {
                    title: url.clone(),
                    url,
                    extractor: None,
                    thumbnail: None,
                    is_live: false,
                    options: Box::new(template_opts),
                });
            }
        };

        let render_url_buttons = |ui: &mut egui::Ui,
                                  state: &mut ProbeTabState,
                                  default_options: &DownloadOptions,
                                  actions: &mut Vec<ProbeAction>| {
            let options = state.preset_options.get_or_insert_with(|| default_options.clone());

            let is_busy = state.probing || state.pending_validations > 0;
            let clear_label = if is_busy {
                tr(lang, "取消", "取消", "Cancel", "キャンセル", "취소")
            } else {
                tr(lang, "清空", "清空", "Clear", "クリア", "지우기")
            };
            let can_clear_or_cancel = is_busy || has_clear;
            if secondary_button_enabled(ui, palette, clear_label, can_clear_or_cancel).clicked() {
                if is_busy {
                    actions.push(ProbeAction::CancelActive);
                    state.probing = false;
                    state.pending_validations = 0;
                    state.probe_seq = state.probe_seq.wrapping_add(1);
                    state.validation_seq = state.validation_seq.wrapping_add(1);
                } else {
                    state.url_input.clear();
                    state.probing = false;
                    state.pending_validations = 0;
                    state.probe_seq = state.probe_seq.wrapping_add(1);
                    state.validation_seq = state.validation_seq.wrapping_add(1);
                    state.probe_error = None;
                    state.probed_info = None;
                    state.used_firefox_cookies = false;
                    state.stream_filter = StreamFilter::All;
                    state.show_stream_selector = false;
                    state.pending_batch_confirm = None;
                    state.probe_history.clear();
                    *options =
                        active_template_options(state.selected_preset_name.as_deref(), default_options, saved_presets);
                }
            }

            let can_direct = show_direct_enqueue
                && state.pending_validations == 0
                && !state.probing
                && !state.url_input.trim().is_empty();
            let direct_label = if state.pending_validations > 1 {
                let n = state.pending_validations;
                match lang {
                    AppLanguage::ZhCn => format!("校验中 (剩余 {n} 条)..."),
                    AppLanguage::ZhTw => format!("驗證中 (剩餘 {n} 筆)..."),
                    AppLanguage::En => format!("Validating ({n} left)..."),
                    AppLanguage::Ja => format!("検証中 (残り {n} 件)..."),
                    AppLanguage::Ko => format!("검증 중 ({n}개 남음)..."),
                }
            } else if state.pending_validations == 1 {
                tr(lang, "校验中...", "驗證中...", "Validating...", "検証中...", "검증 중...").to_string()
            } else {
                tr(lang, "直接下载", "直接下載", "Direct Download", "直接ダウンロード", "직접 다운로드").to_string()
            };
            if secondary_button_enabled(ui, palette, &direct_label, can_direct)
                .on_hover_text(tr(
                    lang,
                    "跳过元数据解析，按当前预设直接入队",
                    "略過中繼資料解析，依目前預設直接加入佇列",
                    "Skip metadata probe and enqueue directly with current preset.",
                    "メタデータ解析をスキップし、現在のプリセットで直接キューに追加します。",
                    "메타데이터 분석을 건너뛰고 현재 프리셋으로 바로 대기열에 추가합니다.",
                ))
                .clicked()
            {
                push_direct_enqueue(state, actions);
            }

            let can_probe =
                ytdlp_ready && !state.probing && state.pending_validations == 0 && !state.url_input.trim().is_empty();
            let mut probe_resp = primary_button_enabled(
                ui,
                palette,
                tr(lang, "解析媒体", "解析媒體", "Probe Media", "メディア解析", "미디어 분석"),
                can_probe,
            );
            if !ytdlp_ready {
                probe_resp = probe_resp
                    .on_hover_text(tr(
                        lang,
                        "未检测到 yt-dlp.exe 内核，暂不可解析媒体；直链媒体可直接点击「直接下载」或按回车",
                        "未偵測到 yt-dlp.exe 核心，暫無法解析媒體；直連媒體可直接點擊「直接下載」或按 Enter",
                        "yt-dlp.exe not detected; probing unavailable. Direct media URLs can still use Direct Download or Enter.",
                        "yt-dlp.exe が未検出のため解析できません。直リンクは「直接ダウンロード」または Enter で取得できます。",
                        "yt-dlp.exe가 감지되지 않아 분석할 수 없습니다. 직접 링크는 '직접 다운로드' 또는 Enter로 받을 수 있습니다.",
                    ));
            }
            if probe_resp.clicked() {
                actions.push(ProbeAction::StartProbe(state.url_input.trim().to_string()));
            }
        };

        let mut enter_pressed = false;
        if single_row {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 32.0;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    render_url_buttons(ui, state, default_options, &mut actions);
                    let input_w = ui.available_width().max(120.0);
                    enter_pressed = render_url_input(ui, &mut state.url_input, input_w);
                });
            });
        } else {
            enter_pressed = render_url_input(ui, &mut state.url_input, ui.available_width());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 32.0;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    render_url_buttons(ui, state, default_options, &mut actions);
                });
            });
        }
        if enter_pressed && !state.probing && state.pending_validations == 0 && !state.url_input.trim().is_empty() {
            if ytdlp_ready {
                actions.push(ProbeAction::StartProbe(state.url_input.trim().to_string()));
            } else if show_direct_enqueue {
                push_direct_enqueue(state, &mut actions);
            }
        }

        if state.show_batch_box {
            ui.add_space(8.0);
            ui.label(
                RichText::new(tr(
                    lang,
                    "批量链接（每行一条 URL，将按当前预设直接加入下载队列）：",
                    "批次連結（每行一條 URL，將依目前預設直接加入下載佇列）：",
                    "Batch URLs (one URL per line, enqueued with current preset):",
                    "一括 URL（1行につき1つの URL、現在のプリセットでキューに追加）：",
                    "일괄 URL (한 줄에 URL 하나씩, 현재 프리셋으로 대기열에 추가):",
                ))
                .size(12.5)
                .color(palette.text_secondary),
            );
            let batch_resp = ui.add(
                egui::TextEdit::multiline(&mut state.batch_urls_input)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text("https://www.youtube.com/watch?v=...\nhttps://www.bilibili.com/video/BV..."),
            );
            attach_text_edit_context_menu(&batch_resp, &mut state.batch_urls_input, true);
            ui.horizontal(|ui| {
                let can_batch_enqueue =
                    !state.probing && state.pending_validations == 0 && !state.batch_urls_input.trim().is_empty();
                if primary_button_enabled(
                    ui,
                    palette,
                    tr(lang, "全部加入下载队列", "全部加入下載佇列", "Add All to Queue", "すべてキューに追加", "모두 대기열에 추가"),
                    can_batch_enqueue,
                )
                .clicked()
                {
                    let all_lines: Vec<String> = state
                        .batch_urls_input
                        .lines()
                        .map(|l| l.trim().to_string())
                        .filter(|l| !l.is_empty())
                        .collect();
                    let mut seen_urls = std::collections::HashSet::new();
                    let mut valid_lines = Vec::new();
                    let mut dup_count = 0usize;
                    let mut invalid_count = 0usize;
                    for line in &all_lines {
                        if !is_valid_http_url(line) {
                            invalid_count += 1;
                        } else if !seen_urls.insert(line.clone()) {
                            dup_count += 1;
                        } else {
                            valid_lines.push(line.clone());
                        }
                    }
                    if valid_lines.is_empty() {
                        actions.push(ProbeAction::ShowToast(
                            tr(
                                lang,
                                "未检测到有效的 http:// 或 https:// 链接",
                                "未偵測到有效的 http:// 或 https:// 連結",
                                "No valid http:// or https:// URLs found",
                                "有効な http:// または https:// URL が見つかりません",
                                "유효한 http:// 또는 https:// URL을 찾을 수 없습니다",
                            )
                            .to_string(),
                        ));
                    } else {
                        let mut notes = Vec::new();
                        if invalid_count > 0 {
                            notes.push(match lang {
                                AppLanguage::ZhCn => format!("{invalid_count} 条无效链接"),
                                AppLanguage::ZhTw => format!("{invalid_count} 條無效連結"),
                                AppLanguage::En => format!("{invalid_count} invalid"),
                                AppLanguage::Ja => format!("無効 {invalid_count} 件"),
                                AppLanguage::Ko => format!("잘못된 링크 {invalid_count}개"),
                            });
                        }
                        if dup_count > 0 {
                            notes.push(match lang {
                                AppLanguage::ZhCn => format!("{dup_count} 条重复链接"),
                                AppLanguage::ZhTw => format!("{dup_count} 條重複連結"),
                                AppLanguage::En => format!("{dup_count} duplicate"),
                                AppLanguage::Ja => format!("重複 {dup_count} 件"),
                                AppLanguage::Ko => format!("중복 링크 {dup_count}개"),
                            });
                        }
                        let sep = tr(lang, "、", "、", ", ", "・", ", ");
                        let skipped_note = (!notes.is_empty()).then(|| notes.join(sep));
                        let template_opts = active_template_options(
                            state.selected_preset_name.as_deref(),
                            default_options,
                            saved_presets,
                        );
                        if valid_lines.len() >= BATCH_ENQUEUE_CONFIRM_THRESHOLD {
                            state.pending_batch_confirm = Some(PendingBatchConfirm::BatchUrls {
                                urls: valid_lines,
                                options: Box::new(template_opts),
                                skipped_note,
                            });
                        } else {
                            actions.push(ProbeAction::EnqueueBatchUrls {
                                urls: valid_lines,
                                options: Box::new(template_opts),
                                skipped_note,
                            });
                            state.batch_urls_input.clear();
                            state.show_batch_box = false;
                        }
                    }
                }
            });
        }

        if !ytdlp_ready {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                badge(
                    ui,
                    tr(lang, "提示: 未检测到 yt-dlp.exe", "提示: 未偵測到 yt-dlp.exe", "Notice: yt-dlp.exe not found", "注意: yt-dlp.exe 未検出", "알림: yt-dlp.exe 미감지"),
                    palette.warning,
                    palette.warning.gamma_multiply(0.15),
                );
                ui.label(
                    RichText::new(tr(
                        lang,
                        "直链媒体可直接下载；如需解析 YouTube/B站 等网页请一键安装内核：",
                        "直連媒體可直接下載；如需解析 YouTube/B站 等網頁請一鍵安裝核心：",
                        "Direct media URLs work as-is; install yt-dlp to probe YouTube, Bilibili, etc.:",
                        "直リンクはそのまま取得できます。YouTube 等を解析するにはコアを導入してください：",
                        "직접 링크는 바로 받을 수 있습니다. YouTube 등을 분석하려면 코어를 설치하세요:",
                    ))
                    .size(12.5)
                    .color(palette.text_secondary),
                );
                if secondary_button(
                    ui,
                    palette,
                    tr(lang, "前往内核与环境安装", "前往核心與環境安裝", "Go to Core & Environment", "コアと環境へ", "코어 및 환경으로 이동"),
                )
                .clicked()
                {
                    actions.push(ProbeAction::OpenToolbox);
                }
            });
        }
    });

    ui.add_space(10.0);

    let options = state.preset_options.get_or_insert_with(|| default_options.clone());

    // 2. Quality Preset Selector Cards
    let is_native_probe = state
        .probed_info
        .as_ref()
        .is_some_and(|i| i.engine_hint == EngineKind::NativeHttp);
    let presets_disabled = !ytdlp_ready || is_native_probe;

    card_frame(palette).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(tr(
                    lang,
                    "快捷画质与格式预设",
                    "快捷畫質與格式預設",
                    "Quick Quality & Format Presets",
                    "クイック画質・形式プリセット",
                    "빠른 화질 및 형식 프리셋",
                ))
                .size(16.5)
                .strong()
                .color(palette.text_primary),
            );
            let preset_hint = if !ytdlp_ready {
                tr(
                    lang,
                    "未检测到 yt-dlp 内核，直链将原样下载（暂不支持画质或格式转换预设）",
                    "未偵測到 yt-dlp 核心，直連將原樣下載（暫不支援畫質或格式轉換預設）",
                    "yt-dlp not found; direct URLs download as-is (presets disabled).",
                    "yt-dlp 未検出のため、直リンクは元ファイルのまま保存されます（プリセット無効）。",
                    "yt-dlp가 없어 직접 링크를 원본 그대로 받습니다 (프리셋 비활성).",
                )
            } else if is_native_probe {
                tr(
                    lang,
                    "当前为直链资源，将原样下载原文件（不支持切换清晰度或格式转换）",
                    "目前為直連資源，將原樣下載原檔案（不支援切換解析度或格式轉換）",
                    "Direct URL detected; original file will be downloaded as-is.",
                    "直リンクのため元ファイルをそのままダウンロードします。",
                    "직접 링크 리소스이므로 원본 파일 그대로 다운로드합니다.",
                )
            } else {
                tr(
                    lang,
                    "默认自动匹配最佳音画，选中后即可直接下载，无需手动挑流",
                    "預設自動匹配最佳影音，選中後即可直接下載，無需手動挑選串流",
                    "Automatically picks best audio/video; select a preset and download right away.",
                    "自動で最適な映像と音声を選択します。選ぶだけですぐにダウンロード可能です。",
                    "최적의 영상과 음성을 자동으로 선택합니다. 선택 후 바로 다운로드할 수 있습니다.",
                )
            };
            ui.label(RichText::new(preset_hint).size(12.0).color(if presets_disabled {
                palette.warning
            } else {
                palette.text_muted
            }));
        });
        ui.add_space(8.0);

        let spacing = 10.0_f32;
        let avail_w = ui.available_width();
        let min_card_w = 185.0_f32;
        let cols =
            (((avail_w + spacing) / (min_card_w + spacing)).floor().max(1.0) as usize).min(QualityPreset::ALL.len());
        let card_w = ((avail_w - spacing * (cols as f32 - 1.0)) / cols as f32).max(120.0);
        let card_h = 62.0_f32;

        let is_playlist_without_expr =
            state.probed_info.as_ref().is_some_and(|i| i.is_playlist) && options.custom_format_expr.trim().is_empty();

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = spacing;
            for row_presets in QualityPreset::ALL.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = spacing;
                    for &preset in row_presets {
                        let playlist_disabled =
                            !presets_disabled && preset == QualityPreset::CustomFormat && is_playlist_without_expr;
                        let disabled = presets_disabled || playlist_disabled;
                        let selected = !disabled && options.quality_preset == preset;
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, card_h), egui::Sense::empty());
                        let hovered = !disabled && ui.rect_contains_pointer(rect);
                        let border = if disabled {
                            Stroke::new(1.0_f32, palette.border.gamma_multiply(0.45))
                        } else if selected {
                            Stroke::new(1.5_f32, palette.accent)
                        } else if hovered {
                            Stroke::new(1.2_f32, palette.accent.gamma_multiply(0.6))
                        } else {
                            Stroke::new(1.0_f32, palette.border)
                        };
                        let fill = if disabled {
                            palette.bg_canvas
                        } else if selected {
                            palette.accent_soft
                        } else if hovered {
                            palette.bg_card_elevated.gamma_multiply(1.05)
                        } else {
                            palette.bg_card_elevated
                        };

                        let painter = ui.painter_at(rect);
                        painter.rect_filled(rect, CornerRadius::same(10), fill);
                        painter.rect_stroke(rect, CornerRadius::same(10), border, egui::StrokeKind::Inside);

                        let inner_rect = rect.shrink2(Vec2::new(12.0, 9.0));
                        let mut child_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(inner_rect)
                                .layout(egui::Layout::top_down(egui::Align::LEFT)),
                        );
                        child_ui.spacing_mut().item_spacing.y = 4.0;
                        child_ui.add(
                            egui::Label::new(RichText::new(preset.label(lang)).strong().size(13.5).color(if disabled {
                                palette.text_muted.gamma_multiply(0.65)
                            } else if selected {
                                palette.accent
                            } else {
                                palette.text_primary
                            }))
                            .selectable(false),
                        );
                        let subtitle_label = egui::Label::new(
                            RichText::new(if playlist_disabled {
                                tr(
                                    lang,
                                    "播放列表请在进阶配置填写 -f 表达式",
                                    "播放清單請在進階設定填寫 -f 運算式",
                                    "For playlists, enter a -f expr in Settings",
                                    "リストは詳細設定で -f 式を入力",
                                    "재생목록은 고급 설정에서 -f 식을 입력하세요",
                                )
                            } else {
                                preset.subtitle(lang)
                            })
                            .size(11.0)
                            .color(if disabled {
                                palette.text_muted.gamma_multiply(0.65)
                            } else {
                                palette.text_muted
                            }),
                        )
                        .selectable(false);
                        child_ui.add(if playlist_disabled {
                            subtitle_label.truncate()
                        } else {
                            subtitle_label.wrap()
                        });

                        let mut resp = ui.interact(
                            rect,
                            ui.id().with(("quality_preset_card", preset as usize)),
                            if disabled {
                                egui::Sense::hover()
                            } else {
                                egui::Sense::click()
                            },
                        );
                        if !disabled {
                            resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        } else {
                            let hover = if presets_disabled {
                                tr(
                                    lang,
                                    "直链或未安装 yt-dlp 内核模式下仅支持原样下载，暂不支持画质或格式预设",
                                    "直連或未安裝 yt-dlp 核心模式下僅支援原樣下載，暫不支援畫質或格式預設",
                                    "Presets are unavailable for direct URLs or without yt-dlp.",
                                    "直リンクまたは yt-dlp 未導入時はプリセットを使用できません。",
                                    "직접 링크 또는 yt-dlp 미설치 시에는 프리셋을 사용할 수 없습니다.",
                                )
                            } else {
                                tr(
                                    lang,
                                    "播放列表不支持单视频流选择器；如需自定义，请在进阶配置填写 -f 表达式",
                                    "播放清單不支援單一影片串流選擇器；如需自訂，請在進階設定填寫 -f 運算式",
                                    "Playlists do not support single-video stream picking; use -f in Settings instead.",
                                    "プレイリストでは単一動画のストリーム選択はできません。詳細設定で -f 式を指定してください。",
                                    "재생목록에서는 단일 동영상 스트림 선택이 불가합니다. 고급 설정에서 -f 식을 입력하세요.",
                                )
                            };
                            resp = resp.on_hover_cursor(egui::CursorIcon::NotAllowed).on_hover_text(hover);
                        }

                        if !disabled && resp.clicked() {
                            options.apply_preset(preset);
                            if preset == QualityPreset::CustomFormat {
                                state.show_stream_selector = true;
                            }
                        }
                    }
                });
            }
        });
    });

    ui.add_space(10.0);

    // 3. Probing Status / Error / Result Area
    if state.probing {
        card_frame(palette).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(tr(
                        lang,
                        "正在深度解析视频元数据、音视频编码流与字幕列表，请稍候...",
                        "正在深度解析影片中繼資料、影音編碼串流與字幕清單，請稍候...",
                        "Probing video metadata, media streams, and subtitles...",
                        "動画メタデータ・ストリーム・字幕一覧を解析中です...",
                        "동영상 메타데이터, 스트림 및 자막 목록을 분석하는 중...",
                    ))
                    .size(14.0)
                    .color(palette.text_primary),
                );
            });
        });
        return actions;
    }

    if let Some(err) = &state.probe_error {
        if render_error_banner(
            ui,
            palette,
            tr(lang, "解析失败", "解析失敗", "Probe Failed", "解析失敗", "분석 실패"),
            err,
            "probe_err",
        ) {
            actions.push(ProbeAction::CopyError(err.clone()));
        }
        if !state.probe_history.is_empty() {
            ui.add_space(6.0);
            if secondary_button(
                ui,
                palette,
                tr(lang, "← 返回上一级", "← 返回上一層", "← Back", "← 戻る", "← 뒤로"),
            )
            .clicked()
            {
                actions.push(ProbeAction::GoBack);
            }
        }
        ui.add_space(10.0);
    } else if let Some(info) = &mut state.probed_info {
        let can_reprobe = !state.probing && state.pending_validations == 0;
        let can_go_back = !state.probe_history.is_empty();
        render_probed_info(
            ui,
            palette,
            info,
            ProbedViewControls {
                url_input: &mut state.url_input,
                stream_filter: &mut state.stream_filter,
                show_stream_selector: &mut state.show_stream_selector,
                pending_batch_confirm: &mut state.pending_batch_confirm,
                can_reprobe,
                can_go_back,
            },
            options,
            &mut actions,
        );
    } else {
        elevated_card_frame(palette).show(ui, |ui| {
            let card_w = ui.available_width();
            ui.set_width(card_w);
            ui.set_max_width(card_w);
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                let (empty_title, empty_subtitle) = if ytdlp_ready {
                    (
                        tr(
                            lang,
                            "粘贴任意视频或播放列表链接，点击「解析媒体」查看全部可用流",
                            "貼上任意影片或播放清單連結，點擊「解析媒體」查看全部可用串流",
                            "Paste any video or playlist URL and click Probe Media to inspect available streams",
                            "動画またはプレイリストの URL を貼り付け、「メディア解析」をクリックしてください",
                            "동영상 또는 재생목록 URL을 붙여넣고 '미디어 분석'을 클릭하여 스트림을 확인하세요",
                        ),
                        tr(
                            lang,
                            "支持主流视频站与直链解析，支持单视频自定义音视频流、播放列表分集勾选",
                            "支援主流影音網站與直連解析，支援單一影片自訂影音串流、播放清單分集勾選",
                            "Supports major video platforms & direct links, custom stream selection, and playlist picking",
                            "主要動画サイトや直リンク、個別ストリーム選択、プレイリスト選択に対応しています",
                            "주요 동영상 사이트 및 직접 링크, 개별 스트림 선택, 재생목록 항목 선택을 지원합니다",
                        ),
                    )
                } else {
                    (
                        tr(
                            lang,
                            "未安装 yt-dlp.exe 内核，当前仅支持直链媒体直接下载",
                            "未安裝 yt-dlp.exe 核心，目前僅支援直連媒體直接下載",
                            "yt-dlp.exe not installed; only direct media URLs are currently supported",
                            "yt-dlp.exe が未導入のため、現在は直リンクの直接ダウンロードのみ対応しています",
                            "yt-dlp.exe가 설치되지 않아 현재 직접 링크 다운로드만 지원됩니다",
                        ),
                        tr(
                            lang,
                            "粘贴 .mp4 / .mp3 / .mkv 等直链后按回车或点击「直接下载」；如需解析视频站点请先安装内核",
                            "貼上 .mp4 / .mp3 / .mkv 等直連後按 Enter 或點擊「直接下載」；如需解析影音網站請先安裝核心",
                            "Paste a direct .mp4 / .mp3 / .mkv link and press Enter or Direct Download; install yt-dlp for site probing",
                            ".mp4 / .mp3 / .mkv などの直リンクを貼り付けて Enter または「直接ダウンロード」を押してください",
                            ".mp4 / .mp3 / .mkv 등의 직접 링크를 붙여넣고 Enter 또는 '직접 다운로드'를 누르세요",
                        ),
                    )
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(empty_title)
                            .size(16.5)
                            .strong()
                            .color(palette.text_secondary),
                    )
                    .wrap(),
                );
                ui.add(egui::Label::new(RichText::new(empty_subtitle).size(12.5).color(palette.text_muted)).wrap());
                ui.add_space(12.0);
            });
        });
    }

    if state.pending_batch_confirm.is_some() {
        let count = match state.pending_batch_confirm.as_ref() {
            Some(PendingBatchConfirm::Playlist { selected_count, .. }) => *selected_count,
            Some(PendingBatchConfirm::BatchUrls { urls, .. }) => urls.len(),
            None => 0,
        };
        let ctx = ui.ctx().clone();
        let screen_rect = ctx.content_rect();

        egui::Area::new(egui::Id::new("probe_batch_confirm_backdrop"))
            .fixed_pos(screen_rect.min)
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                let resp = ui.allocate_rect(screen_rect, egui::Sense::click());
                ui.painter()
                    .rect_filled(screen_rect, CornerRadius::ZERO, egui::Color32::from_black_alpha(110));
                if resp.clicked() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                    state.pending_batch_confirm = None;
                }
            });

        egui::Area::new(egui::Id::new("probe_batch_confirm_modal"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .order(egui::Order::Tooltip)
            .show(&ctx, |ui| {
                egui::Frame::NONE
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.2_f32, palette.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::ZERO)
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(70),
                    })
                    .show(ui, |ui| {
                        const MODAL_W: f32 = 440.0;
                        ui.set_width(MODAL_W);
                        ui.spacing_mut().item_spacing.y = 0.0;

                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(20, 18))
                            .show(ui, |ui| {
                                ui.set_width(MODAL_W - 40.0);
                                ui.label(
                                    RichText::new(tr(
                                        lang,
                                        "批量入队确认",
                                        "批次加入確認",
                                        "Confirm Batch Enqueue",
                                        "一括追加の確認",
                                        "일괄 추가 확인",
                                    ))
                                    .size(16.5)
                                    .strong()
                                    .color(palette.text_primary),
                                );
                                ui.add_space(10.0);
                                let confirm_msg = match lang {
                                    AppLanguage::ZhCn => format!("当前共选中 {count} 个任务，是否全部加入下载队列？"),
                                    AppLanguage::ZhTw => format!("目前共選取 {count} 個任務，確定全部加入下載佇列嗎？"),
                                    AppLanguage::En => format!("Add all {count} selected items to the download queue?"),
                                    AppLanguage::Ja => {
                                        format!("選択した {count} 件をすべてダウンロードキューに追加しますか？")
                                    }
                                    AppLanguage::Ko => {
                                        format!("선택한 {count}개 항목을 모두 다운로드 대기열에 추가할까요?")
                                    }
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(confirm_msg).size(14.0).color(palette.text_secondary),
                                    )
                                    .wrap(),
                                );
                            });

                        let (sep_rect, _) = ui.allocate_exact_size(egui::vec2(MODAL_W, 1.0), egui::Sense::hover());
                        ui.painter().hline(
                            sep_rect.x_range(),
                            sep_rect.center().y,
                            Stroke::new(1.0_f32, palette.border),
                        );

                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(20, 12))
                            .show(ui, |ui| {
                                ui.set_width(MODAL_W - 40.0);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.spacing_mut().interact_size.y = 32.0;
                                    let confirm_btn_lbl = match lang {
                                        AppLanguage::ZhCn => format!("确认加入 ({count} 项)"),
                                        AppLanguage::ZhTw => format!("確認加入 ({count} 項)"),
                                        AppLanguage::En => format!("Add All ({count})"),
                                        AppLanguage::Ja => format!("追加する ({count} 件)"),
                                        AppLanguage::Ko => format!("모두 추가 ({count}개)"),
                                    };
                                    if primary_button(ui, palette, &confirm_btn_lbl).clicked()
                                        && let Some(pending) = state.pending_batch_confirm.take()
                                    {
                                        match pending {
                                            PendingBatchConfirm::Playlist { info, options, .. } => {
                                                actions.push(ProbeAction::EnqueuePlaylistSelected { info, options });
                                            }
                                            PendingBatchConfirm::BatchUrls {
                                                urls,
                                                options,
                                                skipped_note,
                                            } => {
                                                actions.push(ProbeAction::EnqueueBatchUrls {
                                                    urls,
                                                    options,
                                                    skipped_note,
                                                });
                                                state.batch_urls_input.clear();
                                                state.show_batch_box = false;
                                            }
                                        }
                                    }

                                    if secondary_button(
                                        ui,
                                        palette,
                                        tr(lang, "取消", "取消", "Cancel", "キャンセル", "취소"),
                                    )
                                    .clicked()
                                    {
                                        state.pending_batch_confirm = None;
                                    }
                                });
                            });
                    });
            });
    }

    actions
}

struct ProbedViewControls<'a> {
    url_input: &'a mut String,
    stream_filter: &'a mut StreamFilter,
    show_stream_selector: &'a mut bool,
    pending_batch_confirm: &'a mut Option<PendingBatchConfirm>,
    can_reprobe: bool,
    can_go_back: bool,
}

fn render_probed_info(
    ui: &mut egui::Ui,
    palette: Palette,
    info: &mut VideoInfo,
    controls: ProbedViewControls<'_>,
    options: &mut DownloadOptions,
    actions: &mut Vec<ProbeAction>,
) {
    let lang = ui_language(ui.ctx());
    let ProbedViewControls {
        url_input,
        stream_filter,
        show_stream_selector,
        pending_batch_confirm,
        can_reprobe,
        can_go_back,
    } = controls;
    let has_audio_streams = info.formats.iter().any(|f| f.is_audio_only());
    let video_only_without_audio: Option<String> = if options.quality_preset == QualityPreset::CustomFormat
        && has_audio_streams
        && options.custom_format_expr.trim().is_empty()
        && options.selected_audio_format_id.is_none()
    {
        options.selected_video_format_id.as_ref().and_then(|vid| {
            info.formats
                .iter()
                .find(|f| f.format_id == *vid && f.is_video_only())
                .map(|_| vid.clone())
        })
    } else {
        None
    };

    // Metadata card (fixed 748px outer width, capped to available width on narrow windows)
    const METADATA_CARD_WIDTH: f32 = 748.0;
    let card_outer_w = ui.available_width().min(METADATA_CARD_WIDTH);
    ui.vertical(|ui| {
        ui.set_width(card_outer_w);
        ui.set_max_width(card_outer_w);
        card_frame(palette).show(ui, |ui| {
            let inner_w = ui.available_width();
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.horizontal(|ui| {
                // Thumbnail block
                let max_thumb_size = Vec2::new(276.0, 155.0);
                let thumb_size = info
                    .thumbnail
                    .as_deref()
                    .map(|thumb| adaptive_thumb_size(ui.ctx(), thumb, max_thumb_size, 88.0))
                    .unwrap_or(max_thumb_size);
                let right_h_id = egui::Id::new(("probe_card_right_h", &info.webpage_url));
                let prev_right_h = ui
                    .ctx()
                    .data_mut(|d| d.get_temp::<f32>(right_h_id))
                    .unwrap_or(thumb_size.y);
                let thumb_top_pad = ((prev_right_h - thumb_size.y) * 0.5).max(0.0);
                let thumb_resp = ui.vertical(|ui| {
                    ui.set_width(thumb_size.x);
                    if thumb_top_pad > 0.0 {
                        ui.add_space(thumb_top_pad);
                    }
                    egui::Frame::NONE
                        .fill(palette.bg_card_elevated)
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .corner_radius(CornerRadius::same(10))
                        .show(ui, |ui| {
                            ui.set_min_size(thumb_size);
                            ui.set_max_size(thumb_size);
                            if let Some(thumb) = &info.thumbnail {
                                ui.add(
                                    egui::Image::from_uri(thumb)
                                        .fit_to_exact_size(thumb_size)
                                        .corner_radius(CornerRadius::same(9)),
                                );
                            } else {
                                ui.centered_and_justified(|ui| {
                                    ui.label(
                                        RichText::new(
                                            info.extractor_key
                                                .as_deref()
                                                .unwrap_or("MEDIA"),
                                        )
                                        .size(16.0)
                                        .strong()
                                        .color(palette.text_muted),
                                    );
                                });
                            }
                        })
                });
                let thumb_bottom = thumb_resp.inner.response.rect.bottom();

                ui.add_space(12.0);

                let right_w =
                    (inner_w - thumb_size.x - 12.0 - ui.spacing().item_spacing.x * 2.0).max(160.0);
                let right_resp = ui.vertical(|ui| {
                    ui.set_width(right_w);
                    ui.set_max_width(right_w);
                    ui.set_min_height(thumb_size.y);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.add(
                        egui::Label::new(
                            RichText::new(&info.title)
                                .size(17.0)
                                .strong()
                                .color(palette.text_primary),
                        )
                        .wrap(),
                    );

                ui.horizontal_wrapped(|ui| {
                    if let Some(ext) = info.extractor_key.as_deref().or(info.extractor.as_deref()) {
                        badge(ui, display_extractor_name(ext), palette.accent, palette.accent_soft);
                    }
                    if info.engine_hint != EngineKind::YtDlp {
                        let eng_lbl = tr(lang, "引擎", "引擎", "Engine", "エンジン", "엔진");
                        badge(
                            ui,
                            &format!("{eng_lbl}: {}", info.engine_hint.label()),
                            palette.indigo,
                            palette.indigo.gamma_multiply(0.16),
                        );
                    }
                    if !info.is_playlist {
                        let max_lbl = tr(lang, "最高", "最高", "Best", "最高", "최고");
                        badge(
                            ui,
                            &format!("{max_lbl} {}", info.best_resolution_label(lang)),
                            palette.success,
                            palette.success.gamma_multiply(0.15),
                        );
                        let dur_lbl = tr(lang, "时长", "時長", "Duration", "長さ", "길이");
                        badge(
                            ui,
                            &format!("{dur_lbl} {}", info.formatted_duration()),
                            palette.text_secondary,
                            palette.bg_card_elevated,
                        );
                    } else {
                        let is_rd = is_rd_playlist_url(url_input)
                            || is_rd_playlist_url(&info.webpage_url);
                        let n = info.entries.len();
                        let list_label = if is_rd {
                            match lang {
                                AppLanguage::ZhCn => format!("自动推荐播放列表 (共 {n} 项)"),
                                AppLanguage::ZhTw => format!("自動推薦播放清單 (共 {n} 項)"),
                                AppLanguage::En => format!("Auto Mix Playlist ({n} items)"),
                                AppLanguage::Ja => format!("自動ミックスリスト (全 {n} 件)"),
                                AppLanguage::Ko => format!("자동 추천 재생목록 ({n}개)"),
                            }
                        } else {
                            match lang {
                                AppLanguage::ZhCn => format!("播放列表 (共 {n} 项)"),
                                AppLanguage::ZhTw => format!("播放清單 (共 {n} 項)"),
                                AppLanguage::En => format!("Playlist ({n} items)"),
                                AppLanguage::Ja => format!("プレイリスト (全 {n} 件)"),
                                AppLanguage::Ko => format!("재생목록 ({n}개)"),
                            }
                        };
                        badge(
                            ui,
                            &list_label,
                            palette.warning,
                            palette.warning.gamma_multiply(0.16),
                        );
                        if has_list_param(url_input)
                            && extract_current_video_id(url_input).is_some()
                            && secondary_button_enabled(
                                ui,
                                palette,
                                tr(lang, "仅解析当前视频", "僅解析目前影片", "Probe Single Video", "この動画のみ解析", "현재 동영상만 분석"),
                                can_reprobe,
                            )
                            .clicked()
                        {
                            let single_url = strip_playlist_params(url_input);
                            *url_input = single_url.clone();
                            actions.push(ProbeAction::StartProbe(single_url));
                        }
                    }
                    if info.is_live {
                        badge(
                            ui,
                            tr(lang, "LIVE 直播流", "LIVE 直播串流", "LIVE Stream", "LIVE 配信", "LIVE 스트림"),
                            palette.danger,
                            palette.danger.gamma_multiply(0.16),
                        );
                    }
                });

                let has_meta_line = info.uploader.as_deref().or(info.channel.as_deref()).is_some()
                    || info.view_count.is_some()
                    || !info.subtitle_languages().is_empty();
                if has_meta_line {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().interact_size.y = 18.0;
                        if let Some(up) = info.uploader.as_deref().or(info.channel.as_deref()) {
                            let up_lbl = tr(lang, "作者", "作者", "Uploader", "投稿者", "업로더");
                            ui.label(
                                RichText::new(format!("{up_lbl}: {up}"))
                                    .size(12.5)
                                    .color(palette.text_secondary),
                            );
                        }
                        if let Some(views) = info.view_count {
                            let views_lbl = tr(lang, "播放量", "觀看次數", "Views", "再生数", "조회수");
                            ui.label(
                                RichText::new(format!("• {views_lbl}: {}", format_view_count(views, lang)))
                                    .size(12.5)
                                    .color(palette.text_muted),
                            );
                        }
                        let sub_langs = info.subtitle_languages();
                        if !sub_langs.is_empty() {
                            let summary = format_subtitle_summary(&sub_langs, lang);
                            let sub_lbl = tr(lang, "可用字幕", "可用字幕", "Subtitles", "字幕", "자막");
                            ui.label(
                                RichText::new(format!("• {sub_lbl}: {summary}"))
                                    .size(12.5)
                                    .color(palette.text_muted),
                            );
                        }
                    });
                }

                let bottom_block_h = if video_only_without_audio.is_some() {
                    82.0
                } else {
                    32.0
                };
                let bottom_gap = (thumb_bottom - ui.cursor().top() - bottom_block_h).max(0.0);
                if bottom_gap > 0.0 {
                    ui.add_space(bottom_gap);
                }

                ui.horizontal_wrapped(|ui| {
                    let plan_summary = if options.quality_preset == QualityPreset::CustomFormat {
                        custom_download_plan_summary(info, options, lang)
                    } else {
                        options.format_summary(lang)
                    };
                    if !info.is_playlist {
                        let mut effective_opts = options.clone();
                        if info.id == info.title
                            && effective_opts.output_template.trim() == "%(title)s [%(id)s].%(ext)s"
                        {
                            effective_opts.output_template = "%(title)s.%(ext)s".to_string();
                        }
                        let btn_label = if info.engine_hint == EngineKind::NativeHttp {
                            tr(lang, "立即下载直链文件", "立即下載直連檔案", "Download Direct File", "直リンクをダウンロード", "직접 링크 다운로드").to_string()
                        } else {
                            let dl_lbl = tr(lang, "立即下载", "立即下載", "Download Now", "今すぐダウンロード", "지금 다운로드");
                            format!("{dl_lbl} · {plan_summary}")
                        };
                        if primary_button(ui, palette, &btn_label).clicked()
                        {
                            actions.push(ProbeAction::EnqueueSingle {
                                url: info.webpage_url.clone(),
                                title: info.title.clone(),
                                extractor: info.extractor_key.clone().or(info.extractor.clone()),
                                thumbnail: info.thumbnail.clone(),
                                is_live: info.is_live,
                                options: Box::new(effective_opts),
                            });
                        }
                    } else {
                        let selected_count =
                            info.entries.iter().filter(|e| e.selected).count();
                        let dl_sel_lbl = match lang {
                            AppLanguage::ZhCn => format!("下载已选 {selected_count} 项 · {plan_summary}"),
                            AppLanguage::ZhTw => format!("下載已選 {selected_count} 項 · {plan_summary}"),
                            AppLanguage::En => format!("Download {selected_count} Selected · {plan_summary}"),
                            AppLanguage::Ja => format!("選択した {selected_count} 件を取得 · {plan_summary}"),
                            AppLanguage::Ko => format!("선택한 {selected_count}개 다운로드 · {plan_summary}"),
                        };
                        if primary_button_enabled(
                            ui,
                            palette,
                            &dl_sel_lbl,
                            selected_count > 0,
                        )
                        .clicked()
                        {
                            if selected_count >= BATCH_ENQUEUE_CONFIRM_THRESHOLD {
                                *pending_batch_confirm = Some(PendingBatchConfirm::Playlist {
                                    selected_count,
                                    info: Box::new(info.clone()),
                                    options: Box::new(options.clone()),
                                });
                            } else {
                                actions.push(ProbeAction::EnqueuePlaylistSelected {
                                    info: Box::new(info.clone()),
                                    options: Box::new(options.clone()),
                                });
                            }
                        }
                    }
                });

                if let Some(vid) = &video_only_without_audio {
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(palette.warning.gamma_multiply(0.12))
                        .stroke(Stroke::new(1.0_f32, palette.warning.gamma_multiply(0.45)))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            let warn_txt = match lang {
                                AppLanguage::ZhCn => format!(
                                    "⚠ 当前仅选择了纯视频流 (#{vid})，未选择音频流，下载出的视频将没有声音。如需声音请在下方再选一条「纯音频流」，或切回上方画质预设。"
                                ),
                                AppLanguage::ZhTw => format!(
                                    "⚠ 目前僅選取了純視訊串流 (#{vid})，未選取音訊串流，下載的影片將沒有聲音。如需聲音請在下方再選一條「純音訊串流」，或切回上方畫質預設。"
                                ),
                                AppLanguage::En => format!(
                                    "⚠ Video-only stream (#{vid}) selected with no audio stream. The downloaded video will be silent. Select an Audio-Only stream below or switch back to a preset above."
                                ),
                                AppLanguage::Ja => format!(
                                    "⚠ 映像のみストリーム (#{vid}) が選択されており、音声がありません。音声が必要な場合は下の「音声のみ」を選択するか、上のプリセットへ戻してください。"
                                ),
                                AppLanguage::Ko => format!(
                                    "⚠ 비디오 전용 스트림(#{vid})만 선택되어 소리가 없습니다. 소리가 필요하면 아래에서 '오디오만' 스트림을 선택하거나 위 프리셋으로 돌아가세요."
                                ),
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(warn_txt)
                                        .size(12.0)
                                        .color(palette.warning),
                                )
                                .wrap(),
                            );
                        });
                }
            });
                let actual_right_h = right_resp.response.rect.height();
                if (actual_right_h - prev_right_h).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(right_h_id, actual_right_h));
                    ui.ctx().request_repaint();
                }
        });
    });
    });

    ui.add_space(10.0);

    // Playlist entries picker
    if info.is_playlist && !info.entries.is_empty() {
        card_frame(palette).show(ui, |ui| {
            ui.horizontal(|ui| {
                let n = info.entries.len();
                let list_hdr = match lang {
                    AppLanguage::ZhCn => format!("播放列表 (共 {n} 项)"),
                    AppLanguage::ZhTw => format!("播放清單 (共 {n} 項)"),
                    AppLanguage::En => format!("Playlist ({n} items)"),
                    AppLanguage::Ja => format!("プレイリスト (全 {n} 件)"),
                    AppLanguage::Ko => format!("재생목록 ({n}개)"),
                };
                ui.label(RichText::new(list_hdr).size(15.0).strong().color(palette.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(
                        ui,
                        palette,
                        tr(lang, "全不选", "全不選", "Select None", "すべて解除", "모두 해제"),
                    )
                    .clicked()
                    {
                        for e in &mut info.entries {
                            e.selected = false;
                        }
                    }
                    if secondary_button(ui, palette, tr(lang, "反选", "反選", "Invert", "選択反転", "선택 반전"))
                        .clicked()
                    {
                        for e in &mut info.entries {
                            e.selected = !e.selected;
                        }
                    }
                    if secondary_button(
                        ui,
                        palette,
                        tr(lang, "全选", "全選", "Select All", "すべて選択", "모두 선택"),
                    )
                    .clicked()
                    {
                        for e in &mut info.entries {
                            e.selected = true;
                        }
                    }
                    if can_go_back
                        && secondary_button(
                            ui,
                            palette,
                            tr(lang, "← 返回上一级", "← 返回上一層", "← Back", "← 戻る", "← 뒤로"),
                        )
                        .clicked()
                    {
                        actions.push(ProbeAction::GoBack);
                    }
                });
            });
            ui.add_space(6.0);

            let list_h = (ui.available_height() - 18.0).max(260.0);
            let row_h = 26.0;
            egui::ScrollArea::vertical()
                .max_height(list_h)
                .auto_shrink([false, true])
                .id_salt("playlist_scroll")
                .show_rows(ui, row_h, info.entries.len(), |ui, row_range| {
                    for (slot_idx, entry) in info.entries[row_range].iter_mut().enumerate() {
                        ui.push_id(slot_idx, |ui| {
                            let can_expand = entry.is_playlist
                                && (entry.url.starts_with("http://") || entry.url.starts_with("https://"));
                            let row_resp = ui.horizontal(|ui| {
                                ui.set_height(row_h);
                                let cb_resp = square_checkbox(ui, &mut entry.selected, "");
                                badge(ui, &format!("#{:02}", entry.index), palette.accent, palette.accent_soft);
                                if entry.is_playlist {
                                    let warn_bg = egui::Color32::from_rgba_unmultiplied(
                                        palette.warning.r(),
                                        palette.warning.g(),
                                        palette.warning.b(),
                                        32,
                                    );
                                    badge(
                                        ui,
                                        tr(lang, "合集", "合輯", "Collection", "リスト", "모음"),
                                        palette.warning,
                                        warn_bg,
                                    );
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(localize_runtime_text(&entry.title, lang).as_ref())
                                            .size(13.0)
                                            .color(palette.text_primary),
                                    )
                                    .selectable(false),
                                );
                                let mut expand_rect: Option<egui::Rect> = None;
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if can_expand {
                                        let btn = egui::Button::new(
                                            RichText::new(tr(lang, "展开", "展開", "Open", "開く", "열기"))
                                                .size(11.5)
                                                .color(palette.accent),
                                        )
                                        .fill(palette.accent_soft)
                                        .stroke(egui::Stroke::new(1.0_f32, palette.accent.gamma_multiply(0.35)))
                                        .corner_radius(egui::CornerRadius::same(6))
                                        .min_size(egui::vec2(44.0, 20.0));
                                        let resp = ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand);
                                        expand_rect = Some(resp.rect);
                                        if resp.clicked() {
                                            actions.push(ProbeAction::DrillDown(entry.url.clone()));
                                        }
                                    }
                                    if let Some(d) = entry.duration {
                                        ui.label(
                                            RichText::new(format_duration(d)).size(12.0).color(palette.text_muted),
                                        );
                                    }
                                });
                                (cb_resp.rect, expand_rect)
                            });
                            let (cb_rect, expand_rect) = row_resp.inner;
                            let row_rect = row_resp.response.rect;
                            let max_x = expand_rect.map(|r| r.left() - 4.0).unwrap_or(row_rect.right());
                            if max_x > cb_rect.right() {
                                let rest_rect = egui::Rect::from_min_max(
                                    egui::pos2(cb_rect.right(), row_rect.top()),
                                    egui::pos2(max_x, row_rect.bottom()),
                                );
                                let click_resp = ui
                                    .interact(rest_rect, ui.id().with(("pl_row", slot_idx)), egui::Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if click_resp.clicked() {
                                    entry.selected = !entry.selected;
                                }
                            }
                        });
                    }
                });
        });
        if !info.formats.is_empty() {
            ui.add_space(10.0);
        }
    }

    // Stream format selector table (hidden for NativeHttp single-file direct links)
    if !info.formats.is_empty() && info.engine_hint != EngineKind::NativeHttp {
        card_frame(palette).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let arrow = if *show_stream_selector { "▾" } else { "▸" };
                let header_txt = match lang {
                    AppLanguage::ZhCn => format!("{arrow} 高级：音视频流选择器 (共 {} 条)", info.formats.len()),
                    AppLanguage::ZhTw => format!("{arrow} 進階：影音串流選擇器 (共 {} 條)", info.formats.len()),
                    AppLanguage::En => format!("{arrow} Advanced: Stream Selector ({} streams)", info.formats.len()),
                    AppLanguage::Ja => format!("{arrow} 詳細：ストリーム選択 (全 {} 件)", info.formats.len()),
                    AppLanguage::Ko => format!("{arrow} 고급: 스트림 선택기 ({}개)", info.formats.len()),
                };
                let header_resp = ui
                    .add(
                        egui::Label::new(
                            RichText::new(header_txt)
                                .size(15.0)
                                .strong()
                                .color(palette.text_primary),
                        )
                        .sense(egui::Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if header_resp.clicked() {
                    *show_stream_selector = !*show_stream_selector;
                }

                if *show_stream_selector {
                    ui.add_space(8.0);
                    for flt in StreamFilter::ALL {
                        let active = *stream_filter == flt;
                        let btn = egui::Button::new(RichText::new(flt.label(lang)).size(12.0).color(if active {
                            palette.accent_fg
                        } else {
                            palette.text_secondary
                        }))
                        .fill(if active {
                            palette.accent
                        } else {
                            palette.bg_card_elevated
                        })
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            *stream_filter = flt;
                        }
                    }
                } else {
                    ui.label(
                        RichText::new(tr(
                            lang,
                            "默认已按上方预设自动匹配最佳音画，通常无需手动挑选",
                            "預設已依上方預設自動匹配最佳影音，通常無需手動挑選",
                            "Best audio/video is matched automatically; manual selection is optional",
                            "上のプリセットで自動選択されるため、通常は手動選択不要です",
                            "위 프리셋에 따라 최적의 스트림이 자동 선택되므로 보통 수동 선택이 필요 없습니다",
                        ))
                        .size(12.0)
                        .color(palette.text_muted),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(
                        ui,
                        palette,
                        if *show_stream_selector {
                            tr(lang, "收起", "收合", "Collapse", "閉じる", "접기")
                        } else {
                            tr(
                                lang,
                                "展开流列表",
                                "展開串流清單",
                                "Show Streams",
                                "ストリーム一覧",
                                "스트림 보기",
                            )
                        },
                    )
                    .clicked()
                    {
                        *show_stream_selector = !*show_stream_selector;
                    }
                    if (options.selected_video_format_id.is_some() || options.selected_audio_format_id.is_some())
                        && secondary_button(
                            ui,
                            palette,
                            tr(
                                lang,
                                "清除自选流",
                                "清除自選串流",
                                "Clear Selection",
                                "選択を解除",
                                "선택 해제",
                            ),
                        )
                        .clicked()
                    {
                        options.clear_selected_streams();
                    }
                });
            });

            if !*show_stream_selector {
                return;
            }

            if let Some(vid) = &video_only_without_audio {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let badge_txt = match lang {
                        AppLanguage::ZhCn => format!("提示: 已选纯视频流 #{vid}（无声音）"),
                        AppLanguage::ZhTw => format!("提示: 已選純視訊串流 #{vid}（無聲音）"),
                        AppLanguage::En => format!("Note: Video-only #{vid} selected (no audio)"),
                        AppLanguage::Ja => format!("注意: 映像のみ #{vid} を選択中（音声なし）"),
                        AppLanguage::Ko => format!("알림: 비디오 전용 #{vid} 선택됨 (소리 없음)"),
                    };
                    badge(ui, &badge_txt, palette.warning, palette.warning.gamma_multiply(0.15));
                    ui.label(
                        RichText::new(tr(
                            lang,
                            "如需合并音轨，请再选择一条纯音频流：",
                            "如需合併音軌，請再選取一條純音訊串流：",
                            "Select an audio-only stream to mux audio:",
                            "音声を結合するには音声のみストリームも選択してください：",
                            "오디오를 병합하려면 오디오 전용 스트림도 선택하세요:",
                        ))
                        .size(12.0)
                        .color(palette.text_secondary),
                    );
                    if *stream_filter != StreamFilter::AudioOnly
                        && secondary_button(
                            ui,
                            palette,
                            tr(
                                lang,
                                "筛选纯音频流",
                                "篩選純音訊串流",
                                "Filter Audio Only",
                                "音声のみ表示",
                                "오디오만 보기",
                            ),
                        )
                        .clicked()
                    {
                        *stream_filter = StreamFilter::AudioOnly;
                    }
                });
            }

            ui.add_space(6.0);

            let filtered: Vec<_> = info
                .formats
                .iter()
                .filter(|f| match stream_filter {
                    StreamFilter::All => true,
                    StreamFilter::Combined => f.is_combined() || (f.has_video() && !f.has_confirmed_no_audio()),
                    StreamFilter::VideoOnly => f.is_video_only(),
                    StreamFilter::AudioOnly => f.is_audio_only(),
                })
                .collect();

            let table_h = (ui.available_height() - 42.0).max(260.0);
            egui::ScrollArea::horizontal()
                .id_salt("streams_hscroll")
                .show(ui, |ui| {
                    TableBuilder::new(ui)
                        .striped(true)
                        .resizable(true)
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .min_scrolled_height(table_h)
                        .max_scroll_height(table_h)
                        .column(Column::initial(92.0).at_least(86.0))
                        .column(Column::initial(72.0).at_least(56.0))
                        .column(Column::initial(92.0).at_least(80.0))
                        .column(Column::initial(58.0).at_least(48.0))
                        .column(Column::initial(110.0).at_least(90.0))
                        .column(Column::initial(175.0).at_least(120.0))
                        .column(Column::initial(85.0).at_least(70.0))
                        .column(Column::initial(90.0).at_least(75.0))
                        .column(Column::remainder().at_least(110.0))
                        .header(26.0, |mut header| {
                            for h in [
                                tr(lang, "操作", "操作", "Action", "操作", "작업"),
                                "Format ID",
                                tr(lang, "流类型", "串流類型", "Type", "種別", "유형"),
                                tr(lang, "封装", "封裝", "Ext", "形式", "형식"),
                                tr(
                                    lang,
                                    "分辨率 / FPS",
                                    "解析度 / FPS",
                                    "Resolution / FPS",
                                    "解像度 / FPS",
                                    "해상도 / FPS",
                                ),
                                tr(lang, "音视频编码", "影音編碼", "Codecs", "コーデック", "코덱"),
                                tr(lang, "码率", "位元率", "Bitrate", "ビットレート", "비트레이트"),
                                tr(lang, "大小", "大小", "Size", "サイズ", "크기"),
                                tr(lang, "备注", "備註", "Note", "備考", "비고"),
                            ] {
                                header.col(|ui| {
                                    ui.label(RichText::new(h).size(12.0).strong().color(palette.text_secondary));
                                });
                            }
                        })
                        .body(|mut body| {
                            for fmt in filtered {
                                let is_sel_v =
                                    options.selected_video_format_id.as_deref() == Some(fmt.format_id.as_str());
                                let is_sel_a =
                                    options.selected_audio_format_id.as_deref() == Some(fmt.format_id.as_str());
                                let selected_any = is_sel_v || is_sel_a;

                                body.row(28.0, |mut row| {
                                    row.col(|ui| {
                                        let is_unknown_audio_video =
                                            fmt.has_video() && !fmt.has_audio() && !fmt.has_confirmed_no_audio();
                                        let select_lbl = tr(lang, "选择", "選取", "Select", "選択", "선택");
                                        let label = if fmt.is_combined() {
                                            if is_sel_v {
                                                tr(
                                                    lang,
                                                    "✓ 已选组合",
                                                    "✓ 已選組合",
                                                    "✓ Combined",
                                                    "✓ 選択済",
                                                    "✓ 선택됨",
                                                )
                                            } else {
                                                select_lbl
                                            }
                                        } else if fmt.is_video_only() {
                                            if is_sel_v {
                                                tr(lang, "✓ 视频流", "✓ 視訊串流", "✓ Video", "✓ 映像", "✓ 비디오")
                                            } else {
                                                tr(
                                                    lang,
                                                    "设为视频",
                                                    "設為視訊",
                                                    "Set Video",
                                                    "映像に設定",
                                                    "비디오 설정",
                                                )
                                            }
                                        } else if fmt.is_audio_only() {
                                            if is_sel_a {
                                                tr(lang, "✓ 音频流", "✓ 音訊串流", "✓ Audio", "✓ 音声", "✓ 오디오")
                                            } else {
                                                tr(
                                                    lang,
                                                    "设为音频",
                                                    "設為音訊",
                                                    "Set Audio",
                                                    "音声に設定",
                                                    "오디오 설정",
                                                )
                                            }
                                        } else if is_unknown_audio_video {
                                            if is_sel_v {
                                                tr(lang, "✓ 已选", "✓ 已選", "✓ Selected", "✓ 選択済", "✓ 선택됨")
                                            } else {
                                                select_lbl
                                            }
                                        } else {
                                            select_lbl
                                        };
                                        let btn =
                                            egui::Button::new(RichText::new(label).size(11.5).color(if selected_any {
                                                palette.accent_fg
                                            } else {
                                                palette.text_primary
                                            }))
                                            .fill(if selected_any {
                                                palette.accent
                                            } else {
                                                palette.bg_card_elevated
                                            })
                                            .corner_radius(CornerRadius::same(6));
                                        if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            apply_stream_selection(info, options, fmt);
                                        }
                                    });

                                    row.col(|ui| {
                                        ui.monospace(&fmt.format_id);
                                    });

                                    row.col(|ui| {
                                        let color = if fmt.is_combined() {
                                            palette.success
                                        } else if fmt.is_video_only() || (fmt.has_video() && !fmt.has_audio()) {
                                            palette.accent
                                        } else if fmt.is_audio_only() {
                                            palette.indigo
                                        } else {
                                            palette.text_muted
                                        };
                                        ui.label(RichText::new(fmt.kind_label(lang)).size(11.5).color(color));
                                    });

                                    row.col(|ui| {
                                        ui.label(&fmt.ext);
                                    });

                                    row.col(|ui| {
                                        let fps_txt = fmt.fps.map(|f| format!(" @ {f:.0}fps")).unwrap_or_default();
                                        let hdr_txt = fmt
                                            .dynamic_range
                                            .as_deref()
                                            .filter(|d| *d != "SDR")
                                            .map(|d| format!(" [{d}]"))
                                            .unwrap_or_default();
                                        ui.label(format!("{}{}{}", fmt.resolution_display(lang), fps_txt, hdr_txt));
                                    });

                                    row.col(|ui| {
                                        ui.label(
                                            RichText::new(fmt.codec_display())
                                                .size(11.5)
                                                .color(palette.text_secondary),
                                        );
                                    });

                                    row.col(|ui| {
                                        ui.label(fmt.bitrate_display());
                                    });

                                    row.col(|ui| {
                                        let sz = fmt.effective_size().map(format_bytes).unwrap_or_else(|| {
                                            tr(lang, "未知", "未知", "Unknown", "不明", "알 수 없음").to_string()
                                        });
                                        ui.label(sz);
                                    });

                                    row.col(|ui| {
                                        let note = fmt.format_note.as_deref().unwrap_or("-");
                                        ui.label(RichText::new(note).size(11.5).color(Color32::from_gray(165)));
                                    });
                                });
                            }
                        });
                });
        });
    }
}

fn custom_download_plan_summary(info: &VideoInfo, options: &DownloadOptions, lang: AppLanguage) -> String {
    let custom_expr = options.custom_format_expr.trim();
    let custom_lbl = tr(lang, "自定义流", "自訂串流", "Custom", "カスタム", "사용자 지정");
    let (prefix, id_part) = if !custom_expr.is_empty() {
        (custom_lbl, custom_expr.to_string())
    } else {
        match (
            options.selected_video_format_id.as_deref(),
            options.selected_audio_format_id.as_deref(),
        ) {
            (Some(v), Some(a)) => (custom_lbl, format!("{v}+{a}")),
            (Some(v), None) => {
                let is_combined = info
                    .formats
                    .iter()
                    .find(|f| f.format_id == v)
                    .map(|f| f.is_combined() || (f.has_video() && !f.has_audio() && !f.has_confirmed_no_audio()))
                    .or(options.selected_video_is_combined)
                    .unwrap_or(false);
                let label = if is_combined {
                    tr(lang, "音视频封装", "影音封裝", "Combined", "映像+音声", "영상+음성")
                } else {
                    tr(lang, "视频流", "視訊串流", "Video", "映像ストリーム", "비디오 스트림")
                };
                (label, v.to_string())
            }
            (None, Some(a)) => (
                tr(lang, "音频流", "音訊串流", "Audio", "音声ストリーム", "오디오 스트림"),
                a.to_string(),
            ),
            (None, None) => return options.format_summary(lang),
        }
    };

    let ext_for_id = |id: &str| -> Option<&str> {
        info.formats
            .iter()
            .find(|f| f.format_id == id)
            .map(|f| f.ext.as_str())
            .filter(|e| !e.is_empty() && *e != "unknown")
    };

    let out_ext: Option<String> = if options.audio_extract {
        let af = options.audio_format.trim();
        (!af.is_empty() && !af.eq_ignore_ascii_case("best")).then(|| af.to_string())
    } else if !custom_expr.is_empty() {
        let mf = options.merge_output_format.trim();
        (!mf.is_empty() && !mf.eq_ignore_ascii_case("auto")).then(|| mf.to_string())
    } else {
        match (
            options.selected_video_format_id.as_deref(),
            options.selected_audio_format_id.as_deref(),
        ) {
            (Some(v), Some(a)) => {
                let mf = options.merge_output_format.trim();
                if !mf.is_empty() && !mf.eq_ignore_ascii_case("auto") {
                    Some(mf.to_string())
                } else {
                    match (ext_for_id(v), ext_for_id(a)) {
                        (Some(ve), Some(ae)) if ve.eq_ignore_ascii_case(ae) => Some(ve.to_string()),
                        (Some(ve), Some(ae))
                            if (ve.eq_ignore_ascii_case("mp4") && ae.eq_ignore_ascii_case("m4a"))
                                || (ve.eq_ignore_ascii_case("m4a") && ae.eq_ignore_ascii_case("mp4")) =>
                        {
                            Some("mp4".to_string())
                        }
                        (Some(_), Some(_)) => Some("mkv".to_string()),
                        _ => None,
                    }
                }
            }
            (Some(v), None) => ext_for_id(v).map(str::to_string),
            (None, Some(a)) => ext_for_id(a).map(str::to_string),
            (None, None) => None,
        }
    };

    match out_ext {
        Some(ext) => format!("{prefix} {id_part} {ext}"),
        None => format!("{prefix} {id_part}"),
    }
}

fn apply_stream_selection(info: &VideoInfo, options: &mut DownloadOptions, fmt: &crate::models::FormatInfo) {
    options.apply_preset(QualityPreset::CustomFormat);
    options.custom_format_expr.clear();
    let is_unknown_audio_video = fmt.has_video() && !fmt.has_audio() && !fmt.has_confirmed_no_audio();
    if fmt.is_combined() || is_unknown_audio_video {
        options.selected_video_format_id = Some(fmt.format_id.clone());
        options.selected_video_is_combined = Some(true);
        options.selected_audio_format_id = None;
    } else if fmt.is_video_only() {
        options.selected_video_format_id = Some(fmt.format_id.clone());
        options.selected_video_is_combined = Some(false);
    } else if fmt.is_audio_only() {
        let keep_video = options.selected_video_format_id.as_deref().is_some_and(|vid| {
            info.formats
                .iter()
                .find(|f| f.format_id == vid)
                .is_some_and(|f| f.is_video_only())
        });
        if !keep_video {
            options.selected_video_format_id = None;
            options.selected_video_is_combined = None;
        }
        options.selected_audio_format_id = Some(fmt.format_id.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_error_card_wraps_long_unbroken_url_within_panel() {
        let ctx = egui::Context::default();
        let palette = Palette::from_dark(false);
        let mut state = ProbeTabState {
            probe_error: Some(
                "ERROR: [generic] ?t=10&trackid=web_pegasus_0.router-web-pegasus-2479516-f6fct.1795595895418.846&spm_id_from=333.1007.0.0&vd_source=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa: Unable to download webpage"
                    .to_string(),
            ),
            ..Default::default()
        };
        let defaults = DownloadOptions::default();

        let panel_w = 720.0_f32;
        let mut max_content_w = 0.0_f32;
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(panel_w, 800.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show_inside(ctx, |ui| {
                    let resp = ui.vertical(|ui| {
                        let _ = render_probe_tab(ui, palette, &mut state, &defaults, &[], true);
                    });
                    max_content_w = resp.response.rect.width();
                });
            },
        );

        assert!(
            max_content_w <= panel_w + 1.0,
            "probe tab overflowed panel width: {max_content_w} > {panel_w}"
        );
    }

    #[test]
    fn probe_error_banner_splits_and_wraps_multiline_error_in_both_themes() {
        for dark in [false, true] {
            let ctx = egui::Context::default();
            let palette = Palette::from_dark(dark);
            let mut state = ProbeTabState {
                probe_error: Some(
                    "请先用 Firefox 登录 vimeo.com 后再试\nERROR: [vimeo] 1237618682: The web client only works when logged-in. https://example.com/?token=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                        .to_string(),
                ),
                ..Default::default()
            };
            let defaults = DownloadOptions::default();

            let panel_w = 720.0_f32;
            let mut max_content_w = 0.0_f32;
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(panel_w, 800.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show_inside(ctx, |ui| {
                        let resp = ui.vertical(|ui| {
                            let _ = render_probe_tab(ui, palette, &mut state, &defaults, &[], true);
                        });
                        max_content_w = resp.response.rect.width();
                    });
                },
            );

            assert!(
                max_content_w <= panel_w + 1.0,
                "multiline error banner overflowed panel width (dark={dark}): {max_content_w} > {panel_w}"
            );
        }
    }

    #[test]
    fn formats_custom_download_plan_summary_with_resolved_extension() {
        use crate::models::{EngineKind, FormatInfo};
        let make_fmt = |id: &str, ext: &str| FormatInfo {
            format_id: id.to_string(),
            ext: ext.to_string(),
            resolution: None,
            width: None,
            height: None,
            fps: None,
            vcodec: None,
            acodec: None,
            vbr: None,
            abr: None,
            tbr: None,
            filesize: None,
            filesize_approx: None,
            format_note: None,
            protocol: None,
            dynamic_range: None,
            language: None,
            url: None,
        };
        let info = VideoInfo {
            id: "v1".to_string(),
            title: "t".to_string(),
            uploader: None,
            channel: None,
            duration: None,
            duration_string: None,
            view_count: None,
            like_count: None,
            upload_date: None,
            webpage_url: "https://example.com".to_string(),
            extractor: None,
            extractor_key: None,
            thumbnail: None,
            description: None,
            is_live: false,
            formats: vec![
                make_fmt("248", "webm"),
                make_fmt("251", "webm"),
                make_fmt("137", "mp4"),
                make_fmt("140", "m4a"),
                make_fmt("ultra_high_res-0", "flv"),
            ],
            subtitles: Default::default(),
            automatic_captions: Default::default(),
            entries: vec![],
            is_playlist: false,
            playlist_title: None,
            playlist_count: None,
            engine_hint: EngineKind::YtDlp,
        };

        let mut opts = DownloadOptions::default();
        opts.apply_preset(QualityPreset::CustomFormat);

        opts.selected_video_format_id = Some("248".to_string());
        opts.selected_audio_format_id = Some("251".to_string());
        assert_eq!(
            custom_download_plan_summary(&info, &opts, AppLanguage::ZhCn),
            "自定义流 248+251 webm"
        );

        opts.selected_video_format_id = Some("137".to_string());
        opts.selected_audio_format_id = Some("140".to_string());
        assert_eq!(
            custom_download_plan_summary(&info, &opts, AppLanguage::ZhCn),
            "自定义流 137+140 mp4"
        );

        opts.selected_video_format_id = Some("137".to_string());
        opts.selected_audio_format_id = Some("251".to_string());
        assert_eq!(
            custom_download_plan_summary(&info, &opts, AppLanguage::ZhCn),
            "自定义流 137+251 mkv"
        );

        opts.selected_video_format_id = Some("ultra_high_res-0".to_string());
        opts.selected_audio_format_id = None;
        assert_eq!(
            custom_download_plan_summary(&info, &opts, AppLanguage::ZhCn),
            "视频流 ultra_high_res-0 flv"
        );
    }

    #[test]
    fn stream_selection_keeps_only_video_only_paired_with_audio_only() {
        let info = VideoInfo::from_ytdlp_json(
            &serde_json::json!({
                "id": "v1",
                "title": "Demo",
                "formats": [
                    {"format_id": "480p", "ext": "mp4", "vcodec": "h264", "acodec": "aac"},
                    {"format_id": "137", "ext": "mp4", "vcodec": "avc1", "acodec": "none"},
                    {"format_id": "audio", "ext": "mp3", "vcodec": "none", "acodec": "mp3"}
                ]
            }),
            "https://example.com/v1",
        )
        .unwrap();
        let combined = info.formats.iter().find(|f| f.format_id == "480p").unwrap();
        let video_only = info.formats.iter().find(|f| f.format_id == "137").unwrap();
        let audio_only = info.formats.iter().find(|f| f.format_id == "audio").unwrap();

        let mut opts = DownloadOptions::default();
        apply_stream_selection(&info, &mut opts, combined);
        assert_eq!(opts.selected_video_format_id.as_deref(), Some("480p"));
        assert_eq!(opts.selected_audio_format_id, None);
        assert_eq!(opts.format_summary(AppLanguage::ZhCn), "音视频封装 480p");
        assert_eq!(
            custom_download_plan_summary(&info, &opts, AppLanguage::ZhCn),
            "音视频封装 480p mp4"
        );

        // Selecting audio-only after a combined stream clears the combined stream.
        apply_stream_selection(&info, &mut opts, audio_only);
        assert_eq!(opts.selected_video_format_id, None);
        assert_eq!(opts.selected_audio_format_id.as_deref(), Some("audio"));
        assert_eq!(opts.format_summary(AppLanguage::ZhCn), "音频流 audio");
        assert_eq!(
            custom_download_plan_summary(&info, &opts, AppLanguage::ZhCn),
            "音频流 audio mp3"
        );

        // Selecting video-only pairs with the selected audio-only stream.
        apply_stream_selection(&info, &mut opts, video_only);
        assert_eq!(opts.selected_video_format_id.as_deref(), Some("137"));
        assert_eq!(opts.selected_audio_format_id.as_deref(), Some("audio"));
        assert_eq!(opts.format_summary(AppLanguage::ZhCn), "自定义流 137+audio");

        // Selecting combined again clears audio-only.
        apply_stream_selection(&info, &mut opts, combined);
        assert_eq!(opts.selected_video_format_id.as_deref(), Some("480p"));
        assert_eq!(opts.selected_audio_format_id, None);
        assert_eq!(opts.format_summary(AppLanguage::ZhCn), "音视频封装 480p");
    }

    fn make_playlist_info(prefix: &str, count: usize, with_collection: bool) -> VideoInfo {
        use crate::models::{EngineKind, FormatInfo, PlaylistEntry};
        let entries = (1..=count)
            .map(|i| PlaylistEntry {
                index: i,
                id: format!("v{i}"),
                uploader: None,
                thumbnail: None,
                title: format!("{prefix} Entry {i}"),
                url: format!("https://example.com/{prefix}/v{i}"),
                duration: Some(125.0 + i as f64),
                is_playlist: with_collection && (i % 2 == 1),
                selected: true,
            })
            .collect();
        VideoInfo {
            id: format!("pl_{prefix}"),
            title: format!("Playlist {prefix}"),
            uploader: Some("Author".to_string()),
            channel: None,
            duration: None,
            duration_string: None,
            view_count: Some(1000),
            like_count: None,
            upload_date: None,
            webpage_url: format!("https://example.com/{prefix}"),
            extractor: Some("YoutubeTab".to_string()),
            extractor_key: Some("YoutubeTab".to_string()),
            thumbnail: None,
            description: None,
            is_live: false,
            formats: vec![FormatInfo {
                format_id: "22".to_string(),
                ext: "mp4".to_string(),
                resolution: Some("1280x720".to_string()),
                width: Some(1280),
                height: Some(720),
                fps: Some(30.0),
                vcodec: Some("avc1".to_string()),
                acodec: Some("mp4a".to_string()),
                vbr: None,
                abr: None,
                tbr: None,
                filesize: None,
                filesize_approx: None,
                format_note: None,
                protocol: None,
                dynamic_range: None,
                language: None,
                url: None,
            }],
            subtitles: Default::default(),
            automatic_captions: Default::default(),
            entries,
            is_playlist: true,
            playlist_title: Some(format!("Playlist {prefix}")),
            playlist_count: Some(count),
            engine_hint: EngineKind::YtDlp,
        }
    }

    #[test]
    fn playlist_scrolling_switching_and_batch_toggle_emit_no_egui_id_warnings() {
        let warnings = crate::ui::theme::capture_egui_warnings(|| {
            let ctx = egui::Context::default();
            let palette = Palette::from_dark(false);
            crate::ui::theme::apply_theme(&ctx, palette);
            let defaults = DownloadOptions::default();
            let mut state = ProbeTabState {
                url_input: "https://example.com/a".to_string(),
                probed_info: Some(make_playlist_info("a", 40, true)),
                ..Default::default()
            };

            let render = |ctx: &egui::Context, state: &mut ProbeTabState, scroll_delta_y: f32| {
                let mut events = Vec::new();
                if scroll_delta_y != 0.0 {
                    events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, scroll_delta_y),
                        modifiers: egui::Modifiers::NONE,
                        phase: egui::TouchPhase::Move,
                    });
                    events.push(egui::Event::PointerMoved(egui::pos2(600.0, 620.0)));
                }
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1240.0, 820.0))),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show_inside(ctx, |ui| {
                            let _ = render_probe_tab(ui, palette, state, &defaults, &[], true);
                        });
                    },
                );
            };

            // 1. Initial frames with playlist A
            render(&ctx, &mut state, 0.0);
            render(&ctx, &mut state, 0.0);

            // 2. Scroll playlist by exact row step & another step
            render(&ctx, &mut state, -40.0);
            render(&ctx, &mut state, -40.0);

            // 3. Toggle batch box open & closed
            state.show_batch_box = true;
            render(&ctx, &mut state, 0.0);
            state.show_batch_box = false;
            render(&ctx, &mut state, 0.0);

            // 4. Switch to playlist B (simulating DrillDown / new probe)
            state.url_input = "https://example.com/b".to_string();
            state.probed_info = Some(make_playlist_info("b", 40, false));
            render(&ctx, &mut state, 0.0);
            render(&ctx, &mut state, 0.0);

            // 5. Switch back to playlist A (simulating GoBack, both heights cached)
            state.url_input = "https://example.com/a".to_string();
            state.probed_info = Some(make_playlist_info("a", 40, true));
            render(&ctx, &mut state, 0.0);
            render(&ctx, &mut state, 0.0);

            // 6. Switch back to cached playlist B (exact same metadata height)
            state.url_input = "https://example.com/b".to_string();
            state.probed_info = Some(make_playlist_info("b", 40, false));
            render(&ctx, &mut state, 0.0);
        });

        let id_warnings: Vec<String> = warnings
            .into_iter()
            .filter(|w| w.contains("changed id between passes"))
            .collect();
        assert!(
            id_warnings.is_empty(),
            "unexpected egui widget id warnings in probe tab: {id_warnings:#?}"
        );
    }

    #[test]
    fn ytdlp_missing_enter_enqueues_direct_without_id_warnings() {
        let mut emitted_actions = Vec::new();
        let warnings = crate::ui::theme::capture_egui_warnings(|| {
            let ctx = egui::Context::default();
            let palette = Palette::from_dark(false);
            crate::ui::theme::apply_theme(&ctx, palette);
            let defaults = DownloadOptions::default();
            let mut state = ProbeTabState {
                url_input: "https://example.com/video.mp4".to_string(),
                ..Default::default()
            };

            let run_frame =
                |ctx: &egui::Context, state: &mut ProbeTabState, events: Vec<egui::Event>| -> Vec<ProbeAction> {
                    let mut frame_actions = Vec::new();
                    let _ = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1240.0, 820.0))),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show_inside(ctx, |ui| {
                                frame_actions = render_probe_tab(ui, palette, state, &defaults, &[], false);
                            });
                        },
                    );
                    frame_actions
                };

            // First frame to lay out the TextEdit, then click inside it to grant focus.
            let _ = run_frame(&ctx, &mut state, Vec::new());
            let _ = run_frame(
                &ctx,
                &mut state,
                vec![
                    egui::Event::PointerMoved(egui::pos2(260.0, 86.0)),
                    egui::Event::PointerButton {
                        pos: egui::pos2(260.0, 86.0),
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: egui::pos2(260.0, 86.0),
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            emitted_actions = run_frame(
                &ctx,
                &mut state,
                vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        });

        let id_warnings: Vec<String> = warnings
            .into_iter()
            .filter(|w| w.contains("changed id between passes"))
            .collect();
        assert!(id_warnings.is_empty(), "unexpected egui id warnings: {id_warnings:#?}");
        assert!(
            matches!(
                emitted_actions.as_slice(),
                [ProbeAction::EnqueueSingle { url, .. }] if url == "https://example.com/video.mp4"
            ),
            "expected Enter without yt-dlp to emit EnqueueSingle, got {} actions",
            emitted_actions.len()
        );
    }
}
