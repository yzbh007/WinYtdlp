use egui::{Color32, CornerRadius, RichText, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};

use crate::config::{DownloadOptions, QualityPreset, SavedPreset};
use crate::engine::prober::is_valid_http_url;
use crate::models::{
    EngineKind, VideoInfo, extract_current_video_id, format_bytes, format_duration, format_subtitle_summary,
    format_view_count, has_list_param, is_rd_playlist_url, strip_playlist_params,
};
use crate::ui::theme::{
    Palette, adaptive_thumb_size, attach_text_edit_context_menu, badge, card_frame, display_extractor_name,
    elevated_card_frame, primary_button, primary_button_enabled, render_error_banner, secondary_button,
    secondary_button_enabled, square_checkbox,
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

    fn label(self) -> &'static str {
        match self {
            StreamFilter::All => "全部流",
            StreamFilter::Combined => "音视频封装",
            StreamFilter::VideoOnly => "纯视频流",
            StreamFilter::AudioOnly => "纯音频流",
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

    // 1. Hero URL input card
    card_frame(palette).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = 32.0;
            ui.label(
                RichText::new("新建任务与媒体解析")
                    .size(19.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(
                    ui,
                    palette,
                    if state.show_batch_box {
                        "收起批量导入"
                    } else {
                        "批量多链接导入"
                    },
                )
                .clicked()
                {
                    state.show_batch_box = !state.show_batch_box;
                }

                if !saved_presets.is_empty() {
                    ui.add_space(6.0);
                    let selected_label = state.selected_preset_name.as_deref().unwrap_or("通用默认配置");
                    egui::ComboBox::from_id_salt("probe_preset_combo")
                        .height(360.0)
                        .selected_text(format!("模板: {selected_label}"))
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(state.selected_preset_name.is_none(), "通用默认配置")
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
                    .hint_text("输入或粘贴视频、音频或播放列表URL..."),
            );
            attach_text_edit_context_menu(&resp, url_input, false);
            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
        };

        let push_direct_enqueue = |state: &ProbeTabState, actions: &mut Vec<ProbeAction>| {
            let url = state.url_input.trim().to_string();
            if !is_valid_http_url(&url) {
                actions.push(ProbeAction::ShowToast(
                    "请输入有效的 http:// 或 https:// 链接".to_string(),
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
            let clear_label = if is_busy { "取消" } else { "清空" };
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
                format!("校验中 (剩余 {} 条)...", state.pending_validations)
            } else if state.pending_validations == 1 {
                "校验中...".to_string()
            } else {
                "直接下载".to_string()
            };
            if secondary_button_enabled(ui, palette, &direct_label, can_direct)
                .on_hover_text("跳过元数据解析，按当前预设直接入队")
                .clicked()
            {
                push_direct_enqueue(state, actions);
            }

            let can_probe =
                ytdlp_ready && !state.probing && state.pending_validations == 0 && !state.url_input.trim().is_empty();
            let mut probe_resp = primary_button_enabled(ui, palette, "解析媒体", can_probe);
            if !ytdlp_ready {
                probe_resp = probe_resp.on_hover_text(
                    "未检测到 yt-dlp.exe 内核，暂不可解析媒体；直链媒体可直接点击「直接下载」或按回车",
                );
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
                RichText::new("批量链接（每行一条 URL，将按当前预设直接加入下载队列）：")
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
                if primary_button_enabled(ui, palette, "全部加入下载队列", can_batch_enqueue).clicked() {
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
                            "未检测到有效的 http:// 或 https:// 链接".to_string(),
                        ));
                    } else {
                        let mut notes = Vec::new();
                        if invalid_count > 0 {
                            notes.push(format!("{invalid_count} 条无效链接"));
                        }
                        if dup_count > 0 {
                            notes.push(format!("{dup_count} 条重复链接"));
                        }
                        let skipped_note = (!notes.is_empty()).then(|| notes.join("、"));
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
                    "提示: 未检测到 yt-dlp.exe",
                    palette.warning,
                    palette.warning.gamma_multiply(0.15),
                );
                ui.label(
                    RichText::new("直链媒体可直接下载；如需解析 YouTube/B站 等网页请一键安装内核：")
                        .size(12.5)
                        .color(palette.text_secondary),
                );
                if secondary_button(ui, palette, "前往内核与环境安装").clicked() {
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
                RichText::new("快捷画质与格式预设")
                    .size(16.5)
                    .strong()
                    .color(palette.text_primary),
            );
            let preset_hint = if !ytdlp_ready {
                "未检测到 yt-dlp 内核，直链将原样下载（暂不支持画质或格式转换预设）"
            } else if is_native_probe {
                "当前为直链资源，将原样下载原文件（不支持切换清晰度或格式转换）"
            } else {
                "默认自动匹配最佳音画，选中后即可直接下载，无需手动挑流"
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
                            egui::Label::new(RichText::new(preset.label()).strong().size(13.5).color(if disabled {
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
                                "播放列表请在进阶配置填写 -f 表达式"
                            } else {
                                preset.subtitle()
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
                                "直链或未安装 yt-dlp 内核模式下仅支持原样下载，暂不支持画质或格式预设"
                            } else {
                                "播放列表不支持单视频流选择器；如需自定义，请在进阶配置填写 -f 表达式"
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
                    RichText::new("正在深度解析视频元数据、音视频编码流与字幕列表，请稍候...")
                        .size(14.0)
                        .color(palette.text_primary),
                );
            });
        });
        return actions;
    }

    if let Some(err) = &state.probe_error {
        if render_error_banner(ui, palette, "解析失败", err, "probe_err") {
            actions.push(ProbeAction::CopyError(err.clone()));
        }
        if !state.probe_history.is_empty() {
            ui.add_space(6.0);
            if secondary_button(ui, palette, "← 返回上一级").clicked() {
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
                        "粘贴任意视频或播放列表链接，点击「解析媒体」查看全部可用流",
                        "支持主流视频站与直链解析，支持单视频自定义音视频流、播放列表分集勾选",
                    )
                } else {
                    (
                        "未安装 yt-dlp.exe 内核，当前仅支持直链媒体直接下载",
                        "粘贴 .mp4 / .mp3 / .mkv 等直链后按回车或点击「直接下载」；如需解析视频站点请先安装内核",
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
                                    RichText::new("批量入队确认")
                                        .size(16.5)
                                        .strong()
                                        .color(palette.text_primary),
                                );
                                ui.add_space(10.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("当前共选中 {count} 个任务，是否全部加入下载队列？"))
                                            .size(14.0)
                                            .color(palette.text_secondary),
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
                                    if primary_button(ui, palette, &format!("确认加入 ({count} 项)")).clicked()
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

                                    if secondary_button(ui, palette, "取消").clicked() {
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
                        badge(
                            ui,
                            &format!("引擎: {}", info.engine_hint.label()),
                            palette.indigo,
                            palette.indigo.gamma_multiply(0.16),
                        );
                    }
                    if !info.is_playlist {
                        badge(
                            ui,
                            &format!("最高 {}", info.best_resolution_label()),
                            palette.success,
                            palette.success.gamma_multiply(0.15),
                        );
                        badge(
                            ui,
                            &format!("时长 {}", info.formatted_duration()),
                            palette.text_secondary,
                            palette.bg_card_elevated,
                        );
                    } else {
                        let is_rd = is_rd_playlist_url(url_input)
                            || is_rd_playlist_url(&info.webpage_url);
                        let list_label = if is_rd {
                            format!("自动推荐播放列表 (共 {} 项)", info.entries.len())
                        } else {
                            format!("播放列表 (共 {} 项)", info.entries.len())
                        };
                        badge(
                            ui,
                            &list_label,
                            palette.warning,
                            palette.warning.gamma_multiply(0.16),
                        );
                        if has_list_param(url_input)
                            && extract_current_video_id(url_input).is_some()
                            && secondary_button_enabled(ui, palette, "仅解析当前视频", can_reprobe).clicked()
                        {
                            let single_url = strip_playlist_params(url_input);
                            *url_input = single_url.clone();
                            actions.push(ProbeAction::StartProbe(single_url));
                        }
                    }
                    if info.is_live {
                        badge(
                            ui,
                            "LIVE 直播流",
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
                            ui.label(
                                RichText::new(format!("作者: {up}"))
                                    .size(12.5)
                                    .color(palette.text_secondary),
                            );
                        }
                        if let Some(views) = info.view_count {
                            ui.label(
                                RichText::new(format!("• 播放量: {}", format_view_count(views)))
                                    .size(12.5)
                                    .color(palette.text_muted),
                            );
                        }
                        let sub_langs = info.subtitle_languages();
                        if !sub_langs.is_empty() {
                            let summary = format_subtitle_summary(&sub_langs);
                            ui.label(
                                RichText::new(format!("• 可用字幕: {summary}"))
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
                        custom_download_plan_summary(info, options)
                    } else {
                        options.format_summary()
                    };
                    if !info.is_playlist {
                        let mut effective_opts = options.clone();
                        if info.id == info.title
                            && effective_opts.output_template.trim() == "%(title)s [%(id)s].%(ext)s"
                        {
                            effective_opts.output_template = "%(title)s.%(ext)s".to_string();
                        }
                        let btn_label = if info.engine_hint == EngineKind::NativeHttp {
                            "立即下载直链文件".to_string()
                        } else {
                            format!("立即下载 · {plan_summary}")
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
                        if primary_button_enabled(
                            ui,
                            palette,
                            &format!("下载已选 {selected_count} 项 · {plan_summary}"),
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
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "⚠ 当前仅选择了纯视频流 (#{vid})，未选择音频流，下载出的视频将没有声音。如需声音请在下方再选一条「纯音频流」，或切回上方画质预设。"
                                    ))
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
                ui.label(
                    RichText::new(format!("播放列表 (共 {} 项)", info.entries.len()))
                        .size(15.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, palette, "全不选").clicked() {
                        for e in &mut info.entries {
                            e.selected = false;
                        }
                    }
                    if secondary_button(ui, palette, "反选").clicked() {
                        for e in &mut info.entries {
                            e.selected = !e.selected;
                        }
                    }
                    if secondary_button(ui, palette, "全选").clicked() {
                        for e in &mut info.entries {
                            e.selected = true;
                        }
                    }
                    if can_go_back && secondary_button(ui, palette, "← 返回上一级").clicked() {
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
                                    badge(ui, "合集", palette.warning, warn_bg);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&entry.title).size(13.0).color(palette.text_primary),
                                    )
                                    .selectable(false),
                                );
                                let mut expand_rect: Option<egui::Rect> = None;
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if can_expand {
                                        let btn =
                                            egui::Button::new(RichText::new("展开").size(11.5).color(palette.accent))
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
                let header_resp = ui
                    .add(
                        egui::Label::new(
                            RichText::new(format!("{arrow} 高级：音视频流选择器 (共 {} 条)", info.formats.len()))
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
                        let btn = egui::Button::new(RichText::new(flt.label()).size(12.0).color(if active {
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
                        RichText::new("默认已按上方预设自动匹配最佳音画，通常无需手动挑选")
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(
                        ui,
                        palette,
                        if *show_stream_selector {
                            "收起"
                        } else {
                            "展开流列表"
                        },
                    )
                    .clicked()
                    {
                        *show_stream_selector = !*show_stream_selector;
                    }
                    if (options.selected_video_format_id.is_some() || options.selected_audio_format_id.is_some())
                        && secondary_button(ui, palette, "清除自选流").clicked()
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
                    badge(
                        ui,
                        &format!("提示: 已选纯视频流 #{vid}（无声音）"),
                        palette.warning,
                        palette.warning.gamma_multiply(0.15),
                    );
                    ui.label(
                        RichText::new("如需合并音轨，请再选择一条纯音频流：")
                            .size(12.0)
                            .color(palette.text_secondary),
                    );
                    if *stream_filter != StreamFilter::AudioOnly
                        && secondary_button(ui, palette, "筛选纯音频流").clicked()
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
                                "操作",
                                "Format ID",
                                "流类型",
                                "封装",
                                "分辨率 / FPS",
                                "音视频编码",
                                "码率",
                                "大小",
                                "备注",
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
                                        let label = if fmt.is_combined() {
                                            if is_sel_v { "✓ 已选组合" } else { "选择" }
                                        } else if fmt.is_video_only() {
                                            if is_sel_v { "✓ 视频流" } else { "设为视频" }
                                        } else if fmt.is_audio_only() {
                                            if is_sel_a { "✓ 音频流" } else { "设为音频" }
                                        } else if is_unknown_audio_video {
                                            if is_sel_v { "✓ 已选" } else { "选择" }
                                        } else {
                                            "选择"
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
                                        ui.label(RichText::new(fmt.kind_label()).size(11.5).color(color));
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
                                        ui.label(format!("{}{}{}", fmt.resolution_display(), fps_txt, hdr_txt));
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
                                        let sz = fmt
                                            .effective_size()
                                            .map(format_bytes)
                                            .unwrap_or_else(|| "未知".to_string());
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

fn custom_download_plan_summary(info: &VideoInfo, options: &DownloadOptions) -> String {
    let custom_expr = options.custom_format_expr.trim();
    let (prefix, id_part) = if !custom_expr.is_empty() {
        ("自定义流", custom_expr.to_string())
    } else {
        match (
            options.selected_video_format_id.as_deref(),
            options.selected_audio_format_id.as_deref(),
        ) {
            (Some(v), Some(a)) => ("自定义流", format!("{v}+{a}")),
            (Some(v), None) => {
                let is_combined = info
                    .formats
                    .iter()
                    .find(|f| f.format_id == v)
                    .map(|f| f.is_combined() || (f.has_video() && !f.has_audio() && !f.has_confirmed_no_audio()))
                    .or(options.selected_video_is_combined)
                    .unwrap_or(false);
                let label = if is_combined { "音视频封装" } else { "视频流" };
                (label, v.to_string())
            }
            (None, Some(a)) => ("音频流", a.to_string()),
            (None, None) => return options.format_summary(),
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
        assert_eq!(custom_download_plan_summary(&info, &opts), "自定义流 248+251 webm");

        opts.selected_video_format_id = Some("137".to_string());
        opts.selected_audio_format_id = Some("140".to_string());
        assert_eq!(custom_download_plan_summary(&info, &opts), "自定义流 137+140 mp4");

        opts.selected_video_format_id = Some("137".to_string());
        opts.selected_audio_format_id = Some("251".to_string());
        assert_eq!(custom_download_plan_summary(&info, &opts), "自定义流 137+251 mkv");

        opts.selected_video_format_id = Some("ultra_high_res-0".to_string());
        opts.selected_audio_format_id = None;
        assert_eq!(
            custom_download_plan_summary(&info, &opts),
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
        assert_eq!(opts.format_summary(), "音视频封装 480p");
        assert_eq!(custom_download_plan_summary(&info, &opts), "音视频封装 480p mp4");

        // Selecting audio-only after a combined stream clears the combined stream.
        apply_stream_selection(&info, &mut opts, audio_only);
        assert_eq!(opts.selected_video_format_id, None);
        assert_eq!(opts.selected_audio_format_id.as_deref(), Some("audio"));
        assert_eq!(opts.format_summary(), "音频流 audio");
        assert_eq!(custom_download_plan_summary(&info, &opts), "音频流 audio mp3");

        // Selecting video-only pairs with the selected audio-only stream.
        apply_stream_selection(&info, &mut opts, video_only);
        assert_eq!(opts.selected_video_format_id.as_deref(), Some("137"));
        assert_eq!(opts.selected_audio_format_id.as_deref(), Some("audio"));
        assert_eq!(opts.format_summary(), "自定义流 137+audio");

        // Selecting combined again clears audio-only.
        apply_stream_selection(&info, &mut opts, combined);
        assert_eq!(opts.selected_video_format_id.as_deref(), Some("480p"));
        assert_eq!(opts.selected_audio_format_id, None);
        assert_eq!(opts.format_summary(), "音视频封装 480p");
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
