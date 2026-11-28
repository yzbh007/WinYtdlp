use egui::RichText;
use std::path::PathBuf;

use crate::config::AppConfig;
use crate::models::{BinaryStatus, HistoryRecord, format_bytes, format_timestamp_local};
use crate::ui::theme::{
    Palette, badge, card_frame, custom_progress_bar, danger_button, elevated_card_frame,
    primary_button, secondary_button, url_copy_icon_button,
};

pub enum ToolboxAction {
    RedetectBinaries,
    InstallOrUpdateYtdlp,
    InstallOrUpdateFfmpeg,
    UpdateCustomYtdlp(Option<PathBuf>),
    UpdateCustomFfmpeg(Option<PathBuf>),
    RefreshHistory,
    CopyUrl(String),
    RequeueFromHistory(HistoryRecord),
    RevealHistoryFile(PathBuf),
    DeleteHistoryItem(String),
    ClearHistory,
}

#[derive(Default)]
pub struct ToolboxTabState {
    pub installing_ytdlp: bool,
    pub install_downloaded: u64,
    pub install_total: Option<u64>,
    pub install_message: Option<String>,
    pub installing_ffmpeg: bool,
    pub ffmpeg_install_downloaded: u64,
    pub ffmpeg_install_total: Option<u64>,
    pub ffmpeg_install_stage: String,
    pub ffmpeg_install_message: Option<String>,
    pub history_search: String,
}

pub fn render_toolbox_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut ToolboxTabState,
    binaries: &BinaryStatus,
    config: &AppConfig,
    history: &[HistoryRecord],
) -> Vec<ToolboxAction> {
    let mut actions = Vec::new();

    // 1. Binaries & Kernel Manager Card
    card_frame(palette).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("内核环境与组件管理")
                    .size(17.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, palette, "重新检测内核").clicked() {
                    actions.push(ToolboxAction::RedetectBinaries);
                }
            });
        });
        ui.add_space(8.0);

        let avail_w = ui.available_width();
        let height_cache_id = ui.id().with("kernel_cards_height_cache");
        let (cached_w, cached_h): (f32, f32) =
            ui.data(|d| d.get_temp(height_cache_id)).unwrap_or((0.0, 0.0));
        let target_min_h = if (cached_w - avail_w).abs() < 1.0 {
            cached_h
        } else {
            0.0
        };
        let mut left_h = 0.0_f32;
        let mut right_h = 0.0_f32;

        ui.columns(2, |cols| {
            // yt-dlp card
            let resp_l = elevated_card_frame(palette).show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(target_min_h);
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("yt-dlp 核心引擎")
                            .size(15.0)
                            .strong()
                            .color(palette.text_primary),
                    );
                    if binaries.ytdlp_path.is_some() {
                        badge(
                            ui,
                            "已就绪",
                            palette.success,
                            palette.success.gamma_multiply(0.16),
                        );
                    } else {
                        badge(
                            ui,
                            "未安装",
                            palette.warning,
                            palette.warning.gamma_multiply(0.16),
                        );
                    }
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "版本: {}",
                        binaries
                            .ytdlp_version
                            .as_deref()
                            .map(|v| format!("v{v}"))
                            .unwrap_or_else(|| "未安装".to_string())
                    ))
                    .size(12.0)
                    .color(palette.text_secondary),
                );
                ui.label(
                    RichText::new(format!(
                        "来源: {}",
                        if binaries.ytdlp_path.is_some() {
                            binaries.ytdlp_source.as_str()
                        } else {
                            "未安装"
                        }
                    ))
                    .size(12.0)
                    .color(palette.text_secondary),
                );
                let path_display = binaries
                    .ytdlp_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "未安装（可点击下方按钮一键获取）".to_string());
                ui.label(
                    RichText::new(format!("路径: {path_display}"))
                        .size(11.5)
                        .color(palette.text_muted),
                );

                ui.add_space(8.0);
                if state.installing_ytdlp {
                    let pct = state
                        .install_total
                        .map(|t| ((state.install_downloaded as f64 / t.max(1) as f64) * 100.0) as f32)
                        .unwrap_or(0.0);
                    let txt = match state.install_total {
                        Some(t) => format!(
                            "正在下载 yt-dlp.exe: {pct:.1}% ({} / {})",
                            format_bytes(state.install_downloaded),
                            format_bytes(t)
                        ),
                        None => format!(
                            "正在下载 yt-dlp.exe: {}",
                            format_bytes(state.install_downloaded)
                        ),
                    };
                    custom_progress_bar(ui, palette, pct, palette.accent, &txt);
                } else {
                    ui.horizontal_wrapped(|ui| {
                        let btn_text = if binaries.ytdlp_path.is_some() {
                            "一键更新 yt-dlp"
                        } else {
                            "一键下载安装 yt-dlp"
                        };
                        if primary_button(ui, palette, btn_text).clicked() {
                            actions.push(ToolboxAction::InstallOrUpdateYtdlp);
                        }
                        if secondary_button(ui, palette, "手动指定路径...").clicked()
                            && let Some(file) = rfd::FileDialog::new()
                                .add_filter("Executable", &["exe"])
                                .pick_file()
                        {
                            actions.push(ToolboxAction::UpdateCustomYtdlp(Some(file)));
                        }
                        if config.custom_ytdlp_path.is_some()
                            && secondary_button(ui, palette, "清除自定义路径").clicked()
                        {
                            actions.push(ToolboxAction::UpdateCustomYtdlp(None));
                        }
                    });
                }

                if let Some(msg) = &state.install_message {
                    ui.add_space(4.0);
                    ui.label(RichText::new(msg).size(12.0).color(palette.accent));
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("用于解析 YouTube、Bilibili 等千余个站点媒体信息、音视频流、播放列表、字幕及高速分片下载。")
                        .size(11.5)
                        .color(palette.text_muted),
                );
                });
                ui.min_rect().height()
            });
            left_h = resp_l.inner;

            // ffmpeg card
            let resp_r = elevated_card_frame(palette).show(&mut cols[1], |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(target_min_h);
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("ffmpeg 混流套件")
                            .size(15.0)
                            .strong()
                            .color(palette.text_primary),
                    );
                    if binaries.ffmpeg_path.is_some() {
                        badge(
                            ui,
                            "已就绪",
                            palette.success,
                            palette.success.gamma_multiply(0.16),
                        );
                    } else {
                        badge(
                            ui,
                            "未安装",
                            palette.warning,
                            palette.warning.gamma_multiply(0.16),
                        );
                    }
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "版本: {}",
                        binaries
                            .ffmpeg_version
                            .as_deref()
                            .unwrap_or("未安装")
                    ))
                    .size(12.0)
                    .color(palette.text_secondary),
                );
                ui.label(
                    RichText::new(format!(
                        "来源: {}",
                        if binaries.ffmpeg_path.is_some() {
                            binaries.ffmpeg_source.as_str()
                        } else {
                            "未安装"
                        }
                    ))
                    .size(12.0)
                    .color(palette.text_secondary),
                );
                let ff_path = binaries
                    .ffmpeg_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "未安装（可点击下方按钮一键获取）".to_string());
                ui.label(
                    RichText::new(format!("路径: {ff_path}"))
                        .size(11.5)
                        .color(palette.text_muted),
                );

                ui.add_space(8.0);
                if state.installing_ffmpeg {
                    let pct = state
                        .ffmpeg_install_total
                        .map(|t| {
                            ((state.ffmpeg_install_downloaded as f64 / t.max(1) as f64) * 100.0)
                                as f32
                        })
                        .unwrap_or(0.0);
                    let stage = if state.ffmpeg_install_stage.is_empty() {
                        "正在下载 ffmpeg"
                    } else {
                        &state.ffmpeg_install_stage
                    };
                    let txt = match state.ffmpeg_install_total {
                        Some(t) => format!(
                            "{stage}: {pct:.1}% ({} / {})",
                            format_bytes(state.ffmpeg_install_downloaded),
                            format_bytes(t)
                        ),
                        None => format!(
                            "{stage}: {}",
                            format_bytes(state.ffmpeg_install_downloaded)
                        ),
                    };
                    custom_progress_bar(ui, palette, pct, palette.accent, &txt);
                } else {
                    ui.horizontal_wrapped(|ui| {
                        let btn_text = if binaries.ffmpeg_path.is_some() {
                            "一键更新 ffmpeg"
                        } else {
                            "一键下载安装 ffmpeg"
                        };
                        if primary_button(ui, palette, btn_text).clicked() {
                            actions.push(ToolboxAction::InstallOrUpdateFfmpeg);
                        }
                        if secondary_button(ui, palette, "手动指定路径...").clicked()
                            && let Some(file) = rfd::FileDialog::new()
                                .add_filter("Executable", &["exe"])
                                .pick_file()
                        {
                            actions.push(ToolboxAction::UpdateCustomFfmpeg(Some(file)));
                        }
                        if config.custom_ffmpeg_path.is_some()
                            && secondary_button(ui, palette, "清除自定义路径").clicked()
                        {
                            actions.push(ToolboxAction::UpdateCustomFfmpeg(None));
                        }
                    });
                }

                if let Some(msg) = &state.ffmpeg_install_message {
                    ui.add_space(4.0);
                    ui.label(RichText::new(msg).size(12.0).color(palette.accent));
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("用于 1080p/4K 音视频合并、MP3/FLAC 转码、字幕封面内嵌及 SponsorBlock 剪辑。")
                        .size(11.5)
                        .color(palette.text_muted),
                );
                });
                ui.min_rect().height()
            });
            right_h = resp_r.inner;
        });

        let measured_max_h = left_h.max(right_h);
        if (cached_w - avail_w).abs() >= 1.0 || (measured_max_h - cached_h).abs() >= 1.0 {
            ui.data_mut(|d| d.insert_temp(height_cache_id, (avail_w, measured_max_h)));
        }
    });

    ui.add_space(10.0);

    // 2. SQLite Download History Archive
    card_frame(palette).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("历史下载归档 (共 {} 条)", history.len()))
                    .size(16.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.add_space(8.0);
            ui.add_sized(
                [220.0, 32.0],
                egui::TextEdit::singleline(&mut state.history_search)
                    .vertical_align(egui::Align::Center)
                    .margin(egui::Margin::symmetric(10, 6))
                    .hint_text("按标题或 URL 搜索..."),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if danger_button(ui, palette, "清空全部历史").clicked() {
                    actions.push(ToolboxAction::ClearHistory);
                }
                if secondary_button(ui, palette, "刷新").clicked() {
                    actions.push(ToolboxAction::RefreshHistory);
                }
            });
        });

        ui.add_space(8.0);

        let query = state.history_search.trim().to_ascii_lowercase();
        let filtered: Vec<&HistoryRecord> = history
            .iter()
            .filter(|rec| {
                query.is_empty()
                    || rec.title.to_ascii_lowercase().contains(&query)
                    || rec.url.to_ascii_lowercase().contains(&query)
            })
            .collect();

        if filtered.is_empty() {
            elevated_card_frame(palette).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(16.0);
                    ui.label(
                        RichText::new("暂无匹配的历史记录")
                            .size(13.5)
                            .color(palette.text_muted),
                    );
                    ui.add_space(16.0);
                });
            });
        } else {
            for rec in filtered {
                elevated_card_frame(palette).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 4.0;

                    let st_color = if rec.status == "已完成" {
                        palette.success
                    } else {
                        palette.danger
                    };

                    let row_w = ui.available_width();
                    let spacing = ui.spacing().item_spacing.x;
                    let title_w = ui
                        .painter()
                        .layout_no_wrap(
                            rec.title.clone(),
                            egui::FontId::proportional(14.0),
                            palette.text_primary,
                        )
                        .size()
                        .x;
                    let measure_badge = |text: &str| -> f32 {
                        ui.painter()
                            .layout_no_wrap(
                                text.to_string(),
                                egui::FontId::proportional(11.5),
                                palette.text_primary,
                            )
                            .size()
                            .x
                            + 18.0
                    };
                    let mut badges_w = measure_badge(&rec.format_summary)
                        + measure_badge(&rec.status)
                        + spacing * 2.0;
                    if rec.engine_kind != "yt-dlp" {
                        badges_w += measure_badge(&rec.engine_kind) + spacing;
                    }

                    let render_badges = |ui: &mut egui::Ui| {
                        badge(ui, &rec.format_summary, palette.accent, palette.accent_soft);
                        if rec.engine_kind != "yt-dlp" {
                            badge(
                                ui,
                                &rec.engine_kind,
                                palette.indigo,
                                palette.indigo.gamma_multiply(0.16),
                            );
                        }
                        badge(ui, &rec.status, st_color, st_color.gamma_multiply(0.15));
                    };

                    if title_w + badges_w <= row_w {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&rec.title)
                                    .size(14.0)
                                    .strong()
                                    .color(palette.text_primary),
                            );
                            render_badges(ui);
                        });
                    } else {
                        ui.label(
                            RichText::new(&rec.title)
                                .size(14.0)
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(render_badges);
                    }

                    let font_meta = egui::FontId::proportional(11.5);
                    let fmt_url = egui::TextFormat::simple(font_meta.clone(), palette.accent);
                    let fmt_muted = egui::TextFormat::simple(font_meta.clone(), palette.text_muted);
                    let fmt_secondary =
                        egui::TextFormat::simple(font_meta.clone(), palette.text_secondary);

                    let mut url_job = egui::text::LayoutJob::default();
                    url_job.append(&rec.url, 0.0, fmt_url);
                    url_job.append(
                        &format!(" • 创建 {}", format_timestamp_local(&rec.created_at)),
                        0.0,
                        fmt_muted.clone(),
                    );
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        if url_copy_icon_button(ui, palette, ("history_url_copy", &rec.id)) {
                            actions.push(ToolboxAction::CopyUrl(rec.url.clone()));
                        }
                        ui.add(egui::Label::new(url_job).wrap());
                    });

                    let reveal_path = rec
                        .output_path
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(PathBuf::from)
                        .filter(|p| p.exists());

                    let mut meta_job = egui::text::LayoutJob::default();
                    let mut has_prev = false;
                    if let Some(path) = rec.output_path.as_deref().filter(|s| !s.trim().is_empty())
                    {
                        meta_job.append(path, 0.0, fmt_muted.clone());
                        has_prev = true;
                    }
                    if let Some(sz) = rec.file_size {
                        if has_prev {
                            meta_job.append(" • ", 0.0, fmt_muted.clone());
                        }
                        meta_job.append(&format_bytes(sz), 0.0, fmt_secondary);
                        has_prev = true;
                    }
                    if rec.status == "已完成"
                        && let Some(done_at) =
                            rec.completed_at.as_deref().filter(|s| !s.trim().is_empty())
                    {
                        if has_prev {
                            meta_job.append(" • ", 0.0, fmt_muted.clone());
                        }
                        meta_job.append(
                            &format!("完成 {}", format_timestamp_local(done_at)),
                            0.0,
                            fmt_muted,
                        );
                    }

                    let has_meta = !meta_job.text.is_empty();
                    let meta_w = if has_meta {
                        ui.painter()
                            .layout_no_wrap(meta_job.text.clone(), font_meta, palette.text_muted)
                            .size()
                            .x
                    } else {
                        0.0
                    };

                    let btn_font = egui::TextStyle::Button.resolve(ui.style());
                    let btn_pad_x = ui.spacing().button_padding.x * 2.0 + 2.0;
                    let measure_btn = |label: &str| -> f32 {
                        ui.painter()
                            .layout_no_wrap(
                                label.to_string(),
                                btn_font.clone(),
                                palette.text_primary,
                            )
                            .size()
                            .x
                            + btn_pad_x
                    };
                    let mut btn_count = 2usize;
                    let mut buttons_w = measure_btn("重新下载") + measure_btn("移除");
                    if reveal_path.is_some() {
                        buttons_w += measure_btn("打开目录");
                        btn_count += 1;
                    }
                    buttons_w += spacing * (btn_count.saturating_sub(1) as f32);

                    #[derive(Clone, Copy)]
                    enum HistoryBtn {
                        Requeue,
                        Reveal,
                        Delete,
                    }
                    let mut render_btn = |ui: &mut egui::Ui, btn: HistoryBtn| match btn {
                        HistoryBtn::Requeue => {
                            if secondary_button(ui, palette, "重新下载").clicked() {
                                actions.push(ToolboxAction::RequeueFromHistory(rec.clone()));
                            }
                        }
                        HistoryBtn::Reveal => {
                            if let Some(p) = &reveal_path
                                && secondary_button(ui, palette, "打开目录").clicked()
                            {
                                actions.push(ToolboxAction::RevealHistoryFile(p.clone()));
                            }
                        }
                        HistoryBtn::Delete => {
                            if danger_button(ui, palette, "移除").clicked() {
                                actions.push(ToolboxAction::DeleteHistoryItem(rec.id.clone()));
                            }
                        }
                    };

                    if meta_w + 16.0 + buttons_w <= row_w {
                        ui.allocate_ui_with_layout(
                            egui::vec2(row_w, 32.0),
                            egui::Layout::left_to_right(egui::Align::TOP),
                            |ui| {
                                if has_meta {
                                    ui.add(egui::Label::new(meta_job).wrap());
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        for btn in [
                                            HistoryBtn::Delete,
                                            HistoryBtn::Reveal,
                                            HistoryBtn::Requeue,
                                        ] {
                                            render_btn(ui, btn);
                                        }
                                    },
                                );
                            },
                        );
                    } else {
                        if has_meta {
                            ui.add(egui::Label::new(meta_job).wrap());
                            ui.add_space(2.0);
                        }
                        if buttons_w <= row_w {
                            ui.allocate_ui_with_layout(
                                egui::vec2(row_w, 32.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    for btn in [
                                        HistoryBtn::Delete,
                                        HistoryBtn::Reveal,
                                        HistoryBtn::Requeue,
                                    ] {
                                        render_btn(ui, btn);
                                    }
                                },
                            );
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                for btn in
                                    [HistoryBtn::Requeue, HistoryBtn::Reveal, HistoryBtn::Delete]
                                {
                                    render_btn(ui, btn);
                                }
                            });
                        }
                    }

                    if let Some(err) = rec.error_message.as_deref().filter(|s| !s.trim().is_empty())
                    {
                        ui.add_space(4.0);
                        egui::Frame::NONE
                            .fill(palette.danger.gamma_multiply(0.10))
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                palette.danger.gamma_multiply(0.40),
                            ))
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(err).size(12.0).color(palette.danger),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                });
                ui.add_space(6.0);
            }
        }
    });

    actions
}
