use egui::{CornerRadius, Margin, RichText};

use crate::config::{
    AppConfig, CookieBrowser, OUTPUT_TEMPLATE_PRESETS, OverwriteMode, PlaylistMode,
    QualityPreset, SPONSORBLOCK_CATEGORIES, SavedPreset, SponsorBlockMode, TEMPLATE_VARIABLES,
};
use crate::ui::theme::{
    Palette, badge, card_frame, danger_button, danger_button_enabled, primary_button,
    primary_button_enabled, secondary_button, secondary_button_enabled,
};

const PANEL_WIDTH: f32 = 748.0;
const COL_GAP: f32 = 12.0;
const ROW_HEIGHT: f32 = 32.0;

pub enum SettingsAction {
    SaveGlobalConfig,
    DiscardChanges,
    ResetDefaults,
    OpenDirectory(std::path::PathBuf),
    ShowToast(String),
}

#[derive(Default)]
pub struct SettingsTabState {
    pub new_preset_name: String,
    pub busy: bool,
}

fn styled_text_edit(
    ui: &mut egui::Ui,
    text: &mut String,
    width: f32,
    hint: &str,
) -> egui::Response {
    ui.add_sized(
        [width, ROW_HEIGHT],
        egui::TextEdit::singleline(text)
            .vertical_align(egui::Align::Center)
            .margin(Margin::symmetric(10, 6))
            .hint_text(hint),
    )
}

fn field_label(ui: &mut egui::Ui, palette: Palette, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(palette.text_secondary));
}

pub fn render_settings_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut SettingsTabState,
    config: &mut AppConfig,
    is_dirty: bool,
) -> Vec<SettingsAction> {
    let mut actions = Vec::new();

    // Fixed top action bar (stays pinned while scrolling)
    card_frame(palette).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
            ui.label(
                RichText::new("进阶下载参数与自动化配置")
                    .size(17.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                let can_act = !state.busy;
                if danger_button_enabled(ui, palette, "恢复默认设置", can_act).clicked() {
                    state.busy = true;
                    actions.push(SettingsAction::ResetDefaults);
                }
                if secondary_button_enabled(ui, palette, "取消", is_dirty && can_act).clicked() {
                    state.busy = true;
                    actions.push(SettingsAction::DiscardChanges);
                }
                if primary_button_enabled(ui, palette, "保存配置", is_dirty && can_act).clicked()
                {
                    state.busy = true;
                    actions.push(SettingsAction::SaveGlobalConfig);
                }
            });
        });
    });

    ui.add_space(10.0);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            let two_cols = avail_w >= PANEL_WIDTH * 2.0 + COL_GAP;

            if two_cols {
                let col_w = (avail_w - COL_GAP) * 0.5;
                ui.horizontal_top(|ui| {
                    let orig_spacing_x = ui.spacing().item_spacing.x;
                    ui.spacing_mut().item_spacing.x = 0.0;

                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = orig_spacing_x;
                        ui.set_width(col_w);
                        render_output_panel(ui, palette, config, &mut actions);
                        ui.add_space(10.0);
                        render_subtitles_panel(ui, palette, config);
                        ui.add_space(10.0);
                        render_format_panel(ui, palette, config);
                    });

                    ui.add_space(COL_GAP);

                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = orig_spacing_x;
                        ui.set_width(col_w);
                        render_sponsorblock_panel(ui, palette, config);
                        ui.add_space(10.0);
                        render_network_panel(ui, palette, config);
                        ui.add_space(10.0);
                        render_presets_panel(ui, palette, state, config, &mut actions);
                    });
                });
            } else {
                let left_pad = ((avail_w - PANEL_WIDTH) * 0.5).max(0.0);
                ui.horizontal_top(|ui| {
                    if left_pad > 0.0 {
                        ui.add_space(left_pad);
                    }
                    ui.vertical(|ui| {
                        ui.set_width(PANEL_WIDTH);
                        render_output_panel(ui, palette, config, &mut actions);
                        ui.add_space(10.0);
                        render_subtitles_panel(ui, palette, config);
                        ui.add_space(10.0);
                        render_format_panel(ui, palette, config);
                        ui.add_space(10.0);
                        render_sponsorblock_panel(ui, palette, config);
                        ui.add_space(10.0);
                        render_network_panel(ui, palette, config);
                        ui.add_space(10.0);
                        render_presets_panel(ui, palette, state, config, &mut actions);
                    });
                });
            }
        });

    actions
}

fn render_output_panel(
    ui: &mut egui::Ui,
    palette: Palette,
    config: &mut AppConfig,
    actions: &mut Vec<SettingsAction>,
) {
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("输出目录与文件命名模板 (-P / -o)")
                .size(15.0)
                .strong()
                .color(palette.text_primary),
        );
        ui.add_space(6.0);

        field_label(ui, palette, "保存文件夹:");
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ROW_HEIGHT),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                if secondary_button(ui, palette, "打开").clicked() {
                    actions.push(SettingsAction::OpenDirectory(
                        config.default_options.save_dir.clone(),
                    ));
                }
                if secondary_button(ui, palette, "浏览...").clicked()
                    && let Some(picked) = rfd::FileDialog::new().pick_folder()
                {
                    config.default_options.save_dir = picked;
                }
                let mut dir_str = config.default_options.save_dir.to_string_lossy().to_string();
                let input_w = ui.available_width().max(120.0);
                if styled_text_edit(ui, &mut dir_str, input_w, "").changed() {
                    config.default_options.save_dir = std::path::PathBuf::from(dir_str);
                }
            },
        );

        ui.add_space(6.0);
        field_label(ui, palette, "文件名模板 (-o):");
        let tpl_w = ui.available_width();
        styled_text_edit(ui, &mut config.default_options.output_template, tpl_w, "");

        ui.horizontal_wrapped(|ui| {
            for (label, tpl) in OUTPUT_TEMPLATE_PRESETS {
                if ui
                    .add(
                        egui::Button::new(RichText::new(*label).size(11.0))
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    config.default_options.output_template = (*tpl).to_string();
                }
            }
        });

        ui.add_space(4.0);
        ui.label(
            RichText::new("点击插入模板变量:")
                .size(11.5)
                .color(palette.text_muted),
        );
        ui.horizontal_wrapped(|ui| {
            for (var, desc) in TEMPLATE_VARIABLES {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(*desc).size(11.0).color(palette.accent),
                        )
                        .fill(palette.accent_soft)
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_text(*var)
                    .clicked()
                {
                    config.default_options.output_template.push_str(var);
                }
            }
        });

        ui.add_space(6.0);
        ui.checkbox(
            &mut config.default_options.windows_filenames,
            "强制兼容 Windows 安全文件名 (--windows-filenames)",
        );
        ui.checkbox(
            &mut config.clipboard_monitor,
            "剪贴板链接自动监听（自动捕获视频/媒体链接并解析）",
        );

        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
            ui.label("覆盖策略:");
            egui::ComboBox::from_id_salt("overwrite_mode_combo")
                .selected_text(config.default_options.overwrite_mode.label())
                .show_ui(ui, |ui| {
                    for mode in OverwriteMode::ALL {
                        ui.selectable_value(
                            &mut config.default_options.overwrite_mode,
                            mode,
                            mode.label(),
                        );
                    }
                });
        });
    });
}

fn render_subtitles_panel(ui: &mut egui::Ui, palette: Palette, config: &mut AppConfig) {
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("字幕、封面与元数据内嵌")
                .size(15.0)
                .strong()
                .color(palette.text_primary),
        );
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut config.default_options.write_subs,
                "下载人工字幕 (--write-subs)",
            );
            ui.checkbox(
                &mut config.default_options.write_auto_subs,
                "下载自动字幕 (--write-auto-subs)",
            );
            ui.checkbox(
                &mut config.default_options.embed_subs,
                "内嵌字幕到容器 (--embed-subs)",
            );
        });

        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
            ui.label("字幕语言:");
            styled_text_edit(
                ui,
                &mut config.default_options.sub_langs,
                220.0,
                "zh-Hans,zh-Hant,en.*",
            );
            ui.label("格式:");
            egui::ComboBox::from_id_salt("sub_fmt_combo")
                .selected_text(&config.default_options.sub_format)
                .width(80.0)
                .show_ui(ui, |ui| {
                    for fmt in ["srt", "ass", "vtt", "best"] {
                        ui.selectable_value(
                            &mut config.default_options.sub_format,
                            fmt.to_string(),
                            fmt,
                        );
                    }
                });
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut config.default_options.embed_thumbnail,
                "内嵌封面 (--embed-thumbnail)",
            );
            ui.checkbox(
                &mut config.default_options.write_thumbnail,
                "另存封面图 (--write-thumbnail)",
            );
            ui.checkbox(
                &mut config.default_options.embed_metadata,
                "写入元数据 (--embed-metadata)",
            );
            ui.checkbox(
                &mut config.default_options.embed_chapters,
                "写入章节信息 (--embed-chapters)",
            );
        });
    });
}

fn render_format_panel(ui: &mut egui::Ui, palette: Palette, config: &mut AppConfig) {
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("自定义流表达式与音视频后处理 (-f / -x)")
                .size(15.0)
                .strong()
                .color(palette.text_primary),
        );
        ui.add_space(6.0);

        field_label(ui, palette, "手动 -f 表达式:");
        let expr_w = ui.available_width();
        if styled_text_edit(
            ui,
            &mut config.default_options.custom_format_expr,
            expr_w,
            "留空则使用所选预设或流选择器组合 (如 bv*[height<=1440]+ba)",
        )
        .changed()
            && !config.default_options.custom_format_expr.trim().is_empty()
        {
            config.default_options.quality_preset = QualityPreset::CustomFormat;
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
            ui.label("封装容器:");
            egui::ComboBox::from_id_salt("merge_fmt_combo")
                .selected_text(if config.default_options.merge_output_format.is_empty() {
                    "自动"
                } else {
                    &config.default_options.merge_output_format
                })
                .show_ui(ui, |ui| {
                    for fmt in ["mp4", "mkv", "webm", ""] {
                        let lbl = if fmt.is_empty() { "自动" } else { fmt };
                        ui.selectable_value(
                            &mut config.default_options.merge_output_format,
                            fmt.to_string(),
                            lbl,
                        );
                    }
                });

            ui.checkbox(&mut config.default_options.audio_extract, "提取纯音频 (-x)");
            if config.default_options.audio_extract {
                egui::ComboBox::from_id_salt("audio_fmt_combo")
                    .selected_text(&config.default_options.audio_format)
                    .width(75.0)
                    .show_ui(ui, |ui| {
                        for af in ["mp3", "flac", "m4a", "opus", "wav"] {
                            ui.selectable_value(
                                &mut config.default_options.audio_format,
                                af.to_string(),
                                af,
                            );
                        }
                    });
            }
        });
    });
}

fn render_sponsorblock_panel(ui: &mut egui::Ui, palette: Palette, config: &mut AppConfig) {
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("SponsorBlock 去广告与时间切片")
                .size(15.0)
                .strong()
                .color(palette.text_primary),
        );
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
            ui.label("SponsorBlock 模式:");
            egui::ComboBox::from_id_salt("sb_mode_combo")
                .selected_text(config.default_options.sponsorblock_mode.label())
                .show_ui(ui, |ui| {
                    for mode in SponsorBlockMode::ALL {
                        ui.selectable_value(
                            &mut config.default_options.sponsorblock_mode,
                            mode,
                            mode.label(),
                        );
                    }
                });
        });

        if config.default_options.sponsorblock_mode != SponsorBlockMode::Off {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (key, label) in SPONSORBLOCK_CATEGORIES {
                    let mut enabled = config
                        .default_options
                        .sponsorblock_categories
                        .iter()
                        .any(|c| c == key);
                    if ui.checkbox(&mut enabled, *label).changed() {
                        if enabled {
                            if !config
                                .default_options
                                .sponsorblock_categories
                                .iter()
                                .any(|c| c == key)
                            {
                                config
                                    .default_options
                                    .sponsorblock_categories
                                    .push((*key).to_string());
                            }
                        } else {
                            config
                                .default_options
                                .sponsorblock_categories
                                .retain(|c| c != key);
                        }
                    }
                }
            });
        }

        ui.add_space(6.0);
        field_label(ui, palette, "时间段裁剪 (--download-sections):");
        let sec_w = ui.available_width();
        styled_text_edit(
            ui,
            &mut config.default_options.download_sections,
            sec_w,
            "如 00:01:15-00:03:40",
        );

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut config.default_options.split_chapters,
                "按章节拆分为独立文件 (--split-chapters)",
            );
            ui.checkbox(
                &mut config.default_options.force_keyframes_at_cuts,
                "裁剪点强制关键帧 (--force-keyframes-at-cuts)",
            );
        });
    });
}

fn render_network_panel(ui: &mut egui::Ui, palette: Palette, config: &mut AppConfig) {
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("Cookie 鉴权、代理与分片加速")
                .size(15.0)
                .strong()
                .color(palette.text_primary),
        );
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
            ui.label("浏览器 Cookie:");
            egui::ComboBox::from_id_salt("cookie_browser_combo")
                .selected_text(config.default_options.cookie_browser.label())
                .show_ui(ui, |ui| {
                    for b in CookieBrowser::ALL {
                        ui.selectable_value(
                            &mut config.default_options.cookie_browser,
                            b,
                            b.label(),
                        );
                    }
                });
        });

        ui.add_space(6.0);
        field_label(ui, palette, "Cookies 文件:");
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ROW_HEIGHT),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                if secondary_button(ui, palette, "选择文件...").clicked()
                    && let Some(file) = rfd::FileDialog::new()
                        .add_filter("Cookies", &["txt"])
                        .pick_file()
                {
                    config.default_options.cookies_file = file.to_string_lossy().to_string();
                }
                let input_w = ui.available_width().max(120.0);
                styled_text_edit(
                    ui,
                    &mut config.default_options.cookies_file,
                    input_w,
                    "可选 cookies.txt 路径",
                );
            },
        );

        ui.add_space(6.0);
        field_label(ui, palette, "网络代理 (--proxy):");
        let proxy_w = ui.available_width();
        styled_text_edit(
            ui,
            &mut config.default_options.proxy,
            proxy_w,
            "http://127.0.0.1:7890 或 socks5://...",
        );

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
            ui.label("分片并发线程 (-N):");
            ui.add(egui::Slider::new(
                &mut config.default_options.concurrent_fragments,
                1..=16,
            ));
        });

        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
            ui.label("下载限速 (-r):");
            styled_text_edit(
                ui,
                &mut config.default_options.rate_limit,
                110.0,
                "如 10M",
            );
            ui.label("重试次数 (-R):");
            styled_text_edit(ui, &mut config.default_options.retries, 80.0, "");
        });

        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
            ui.label("播放列表模式:");
            egui::ComboBox::from_id_salt("playlist_mode_combo")
                .selected_text(config.default_options.playlist_mode.label())
                .show_ui(ui, |ui| {
                    for pm in PlaylistMode::ALL {
                        ui.selectable_value(
                            &mut config.default_options.playlist_mode,
                            pm,
                            pm.label(),
                        );
                    }
                });
            ui.label("最大条目 (--playlist-end):");
            styled_text_edit(ui, &mut config.default_options.playlist_end, 72.0, "25");
        });

        ui.add_space(6.0);
        field_label(ui, palette, "指定条目 (--playlist-items):");
        let items_w = ui.available_width();
        styled_text_edit(
            ui,
            &mut config.default_options.playlist_items,
            items_w,
            "如 1-5,8,10",
        );

        ui.add_space(6.0);
        field_label(ui, palette, "追加原生参数:");
        let extra_w = ui.available_width();
        styled_text_edit(
            ui,
            &mut config.default_options.extra_args,
            extra_w,
            "例如 --live-from-start --sleep-interval 2",
        );
    });
}

fn render_presets_panel(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut SettingsTabState,
    config: &mut AppConfig,
    actions: &mut Vec<SettingsAction>,
) {
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("自定义场景模板库")
                .size(15.0)
                .strong()
                .color(palette.text_primary),
        );
        ui.add_space(6.0);

        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ROW_HEIGHT),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                if primary_button(ui, palette, "保存当前为模板").clicked()
                    && !state.new_preset_name.trim().is_empty()
                {
                    let name = state.new_preset_name.trim().to_string();
                    config.saved_presets.retain(|p| p.name != name);
                    config.saved_presets.push(SavedPreset {
                        name: name.clone(),
                        options: config.default_options.clone(),
                    });
                    state.new_preset_name.clear();
                    actions.push(SettingsAction::SaveGlobalConfig);
                    actions.push(SettingsAction::ShowToast(format!("已保存模板: {name}")));
                }
                let input_w = ui.available_width().max(140.0);
                styled_text_edit(
                    ui,
                    &mut state.new_preset_name,
                    input_w,
                    "输入模板名称（如：B站4K收藏）",
                );
            },
        );

        ui.add_space(6.0);
        if config.saved_presets.is_empty() {
            ui.label(
                RichText::new("暂无自定义模板，配置好参数后可保存为常用一键模板。")
                    .size(12.0)
                    .color(palette.text_muted),
            );
        } else {
            let mut to_apply = None;
            let mut to_delete = None;
            for (idx, preset) in config.saved_presets.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                    badge(ui, &preset.name, palette.accent, palette.accent_soft);
                    ui.label(
                        RichText::new(preset.options.format_summary())
                            .size(12.0)
                            .color(palette.text_secondary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                        if danger_button(ui, palette, "删除").clicked() {
                            to_delete = Some(idx);
                        }
                        if secondary_button(ui, palette, "应用").clicked() {
                            to_apply = Some(idx);
                        }
                    });
                });
            }
            if let Some(idx) = to_apply {
                let preset = config.saved_presets[idx].clone();
                config.default_options = preset.options;
                actions.push(SettingsAction::ShowToast(format!(
                    "已应用模板: {}",
                    preset.name
                )));
            }
            if let Some(idx) = to_delete {
                config.saved_presets.remove(idx);
                actions.push(SettingsAction::SaveGlobalConfig);
            }
        }
    });
}
