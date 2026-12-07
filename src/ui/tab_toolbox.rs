use egui::RichText;
use std::path::PathBuf;

use crate::config::AppConfig;
use crate::models::{BinaryStatus, format_bytes};
use crate::ui::theme::{
    Palette, badge, card_frame, custom_progress_bar, elevated_card_frame, primary_button_enabled, secondary_button,
};

pub enum ToolboxAction {
    RedetectBinaries,
    InstallOrUpdateYtdlp,
    InstallOrUpdateFfmpeg,
    UpdateCustomYtdlp(Option<PathBuf>),
    UpdateCustomFfmpeg(Option<PathBuf>),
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
}

pub fn render_toolbox_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut ToolboxTabState,
    binaries: &BinaryStatus,
    config: &AppConfig,
    ytdlp_in_use: bool,
    ffmpeg_in_use: bool,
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
        let (cached_w, cached_h): (f32, f32) = ui.data(|d| d.get_temp(height_cache_id)).unwrap_or((0.0, 0.0));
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
                            badge(ui, "已就绪", palette.success, palette.success.gamma_multiply(0.16));
                        } else {
                            badge(ui, "未安装", palette.warning, palette.warning.gamma_multiply(0.16));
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
                            None => format!("正在下载 yt-dlp.exe: {}", format_bytes(state.install_downloaded)),
                        };
                        custom_progress_bar(ui, palette, pct, palette.accent, &txt);
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            let btn_text = if binaries.ytdlp_path.is_some() {
                                "一键更新 yt-dlp"
                            } else {
                                "一键下载安装 yt-dlp"
                            };
                            let can_update_ytdlp = !ytdlp_in_use;
                            if primary_button_enabled(ui, palette, btn_text, can_update_ytdlp)
                                .on_disabled_hover_text("解析或下载任务运行中，请等待完成后再更新")
                                .clicked()
                            {
                                actions.push(ToolboxAction::InstallOrUpdateYtdlp);
                            }
                            if secondary_button(ui, palette, "手动指定路径...").clicked()
                                && let Some(file) =
                                    rfd::FileDialog::new().add_filter("Executable", &["exe"]).pick_file()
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
                        RichText::new(
                            "用于解析 YouTube、Bilibili 等千余个站点媒体信息、音视频流、播放列表、字幕及高速分片下载。",
                        )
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
                            badge(ui, "已就绪", palette.success, palette.success.gamma_multiply(0.16));
                        } else {
                            badge(ui, "未安装", palette.warning, palette.warning.gamma_multiply(0.16));
                        }
                    });

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "版本: {}",
                            binaries.ffmpeg_version.as_deref().unwrap_or("未安装")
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
                            .map(|t| ((state.ffmpeg_install_downloaded as f64 / t.max(1) as f64) * 100.0) as f32)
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
                            None => format!("{stage}: {}", format_bytes(state.ffmpeg_install_downloaded)),
                        };
                        custom_progress_bar(ui, palette, pct, palette.accent, &txt);
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            let btn_text = if binaries.ffmpeg_path.is_some() {
                                "一键更新 ffmpeg"
                            } else {
                                "一键下载安装 ffmpeg"
                            };
                            let can_update_ffmpeg = !ffmpeg_in_use;
                            if primary_button_enabled(ui, palette, btn_text, can_update_ffmpeg)
                                .on_disabled_hover_text("下载或后处理任务运行中，请等待完成后再更新")
                                .clicked()
                            {
                                actions.push(ToolboxAction::InstallOrUpdateFfmpeg);
                            }
                            if secondary_button(ui, palette, "手动指定路径...").clicked()
                                && let Some(file) =
                                    rfd::FileDialog::new().add_filter("Executable", &["exe"]).pick_file()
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

    actions
}
