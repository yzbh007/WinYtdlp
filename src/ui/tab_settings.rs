use egui::{CornerRadius, RichText};

use crate::config::{
    AppConfig, CookieBrowser, OUTPUT_TEMPLATE_PRESETS, OverwriteMode, PlaylistMode,
    QualityPreset, SPONSORBLOCK_CATEGORIES, SavedPreset, SponsorBlockMode, TEMPLATE_VARIABLES,
};
use crate::ui::theme::{
    Palette, badge, card_frame, danger_button, primary_button, secondary_button,
};

pub enum SettingsAction {
    SaveGlobalConfig,
    ResetDefaults,
    OpenDirectory(std::path::PathBuf),
    ShowToast(String),
}

#[derive(Default)]
pub struct SettingsTabState {
    pub new_preset_name: String,
}

pub fn render_settings_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut SettingsTabState,
    config: &mut AppConfig,
) -> Vec<SettingsAction> {
    let mut actions = Vec::new();

    // Top save bar
    card_frame(palette).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("进阶下载参数与自动化配置")
                    .size(17.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if danger_button(ui, palette, "恢复出厂默认").clicked() {
                    actions.push(SettingsAction::ResetDefaults);
                }
                if primary_button(ui, palette, "保存为默认配置").clicked() {
                    actions.push(SettingsAction::SaveGlobalConfig);
                }
            });
        });
    });

    ui.add_space(10.0);

    ui.columns(2, |cols| {
        // LEFT COLUMN
        cols[0].vertical(|ui| {
            // 1. Output & File Naming
            card_frame(palette).show(ui, |ui| {
                ui.label(
                    RichText::new("输出目录与文件命名模板 (-P / -o)")
                        .size(15.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.add_space(6.0);

                ui.label(
                    RichText::new("保存文件夹:")
                        .size(12.5)
                        .color(palette.text_secondary),
                );
                ui.horizontal(|ui| {
                    let mut dir_str = config.default_options.save_dir.to_string_lossy().to_string();
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut dir_str)
                                .desired_width((ui.available_width() - 180.0).max(150.0)),
                        )
                        .changed()
                    {
                        config.default_options.save_dir = std::path::PathBuf::from(dir_str);
                    }
                    if secondary_button(ui, palette, "浏览...").clicked()
                        && let Some(picked) = rfd::FileDialog::new().pick_folder()
                    {
                        config.default_options.save_dir = picked;
                    }
                    if secondary_button(ui, palette, "打开").clicked() {
                        actions.push(SettingsAction::OpenDirectory(
                            config.default_options.save_dir.clone(),
                        ));
                    }
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new("文件名模板 (-o):")
                        .size(12.5)
                        .color(palette.text_secondary),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut config.default_options.output_template)
                        .desired_width(f32::INFINITY),
                );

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
                                    RichText::new(*desc)
                                        .size(11.0)
                                        .color(palette.accent),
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

                ui.horizontal(|ui| {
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

            ui.add_space(10.0);

            // 2. Subtitles, Metadata & Thumbnails
            card_frame(palette).show(ui, |ui| {
                ui.label(
                    RichText::new("字幕、封面与元数据内嵌")
                        .size(15.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut config.default_options.write_subs, "下载人工字幕 (--write-subs)");
                    ui.checkbox(
                        &mut config.default_options.write_auto_subs,
                        "下载自动字幕 (--write-auto-subs)",
                    );
                    ui.checkbox(&mut config.default_options.embed_subs, "内嵌字幕到容器 (--embed-subs)");
                });

                ui.horizontal(|ui| {
                    ui.label("字幕语言:");
                    ui.add(
                        egui::TextEdit::singleline(&mut config.default_options.sub_langs)
                            .desired_width(180.0)
                            .hint_text("zh-Hans,zh-Hant,en.*"),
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

            ui.add_space(10.0);

            // 3. Custom Format & Audio Tuning
            card_frame(palette).show(ui, |ui| {
                ui.label(
                    RichText::new("自定义流表达式与音视频后处理 (-f / -x)")
                        .size(15.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label("手动 -f 表达式:");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut config.default_options.custom_format_expr)
                                .desired_width((ui.available_width() - 120.0).max(160.0))
                                .hint_text("留空则使用所选预设或流选择器组合 (如 bv*[height<=1440]+ba)"),
                        )
                        .changed()
                        && !config.default_options.custom_format_expr.trim().is_empty()
                    {
                        config.default_options.quality_preset = QualityPreset::CustomFormat;
                    }
                });

                ui.horizontal(|ui| {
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
        });

        // RIGHT COLUMN
        cols[1].vertical(|ui| {
            // 4. SponsorBlock & Time Sections
            card_frame(palette).show(ui, |ui| {
                ui.label(
                    RichText::new("SponsorBlock 去广告与时间切片")
                        .size(15.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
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
                ui.horizontal(|ui| {
                    ui.label("时间段裁剪 (--download-sections):");
                    ui.add(
                        egui::TextEdit::singleline(&mut config.default_options.download_sections)
                            .desired_width(180.0)
                            .hint_text("如 00:01:15-00:03:40"),
                    );
                });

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

            ui.add_space(10.0);

            // 5. Auth, Proxy, Network & Playlist
            card_frame(palette).show(ui, |ui| {
                ui.label(
                    RichText::new("Cookie 鉴权、代理与分片加速")
                        .size(15.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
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

                ui.horizontal(|ui| {
                    ui.label("Cookies 文件:");
                    ui.add(
                        egui::TextEdit::singleline(&mut config.default_options.cookies_file)
                            .desired_width((ui.available_width() - 180.0).max(130.0))
                            .hint_text("可选 cookies.txt 路径"),
                    );
                    if secondary_button(ui, palette, "选择文件...").clicked()
                        && let Some(file) = rfd::FileDialog::new()
                            .add_filter("Cookies", &["txt"])
                            .pick_file()
                    {
                        config.default_options.cookies_file = file.to_string_lossy().to_string();
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("网络代理 (--proxy):");
                    ui.add(
                        egui::TextEdit::singleline(&mut config.default_options.proxy)
                            .desired_width(210.0)
                            .hint_text("http://127.0.0.1:7890 或 socks5://..."),
                    );
                });

                ui.horizontal(|ui| {
                    ui.label("分片并发线程 (-N):");
                    ui.add(egui::Slider::new(
                        &mut config.default_options.concurrent_fragments,
                        1..=16,
                    ));
                });

                ui.horizontal(|ui| {
                    ui.label("下载限速 (-r):");
                    ui.add(
                        egui::TextEdit::singleline(&mut config.default_options.rate_limit)
                            .desired_width(90.0)
                            .hint_text("如 10M"),
                    );
                    ui.label("重试次数 (-R):");
                    ui.add(
                        egui::TextEdit::singleline(&mut config.default_options.retries)
                            .desired_width(60.0),
                    );
                });

                ui.horizontal(|ui| {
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
                });

                ui.horizontal(|ui| {
                    ui.label("指定条目 (--playlist-items):");
                    ui.add(
                        egui::TextEdit::singleline(&mut config.default_options.playlist_items)
                            .desired_width(130.0)
                            .hint_text("如 1-5,8,10"),
                    );
                });

                ui.horizontal(|ui| {
                    ui.label("追加原生参数:");
                    ui.add(
                        egui::TextEdit::singleline(&mut config.default_options.extra_args)
                            .desired_width(f32::INFINITY)
                            .hint_text("例如 --live-from-start --sleep-interval 2"),
                    );
                });
            });

            ui.add_space(10.0);

            // 6. Named Presets Manager
            card_frame(palette).show(ui, |ui| {
                ui.label(
                    RichText::new("自定义场景模板库")
                        .size(15.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_preset_name)
                            .desired_width(190.0)
                            .hint_text("输入模板名称（如：B站4K收藏）"),
                    );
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
                });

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
                            badge(ui, &preset.name, palette.accent, palette.accent_soft);
                            ui.label(
                                RichText::new(preset.options.format_summary())
                                    .size(12.0)
                                    .color(palette.text_secondary),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if danger_button(ui, palette, "删除").clicked() {
                                        to_delete = Some(idx);
                                    }
                                    if secondary_button(ui, palette, "应用").clicked() {
                                        to_apply = Some(idx);
                                    }
                                },
                            );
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
        });
    });

    actions
}
