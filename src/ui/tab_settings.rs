use egui::{CornerRadius, Margin, RichText, Stroke};

use crate::config::{
    AppConfig, CookieBrowser, DownloadOptions, OUTPUT_TEMPLATE_PRESETS, OverwriteMode, PlaylistMode, QualityPreset,
    SPONSORBLOCK_CATEGORIES, SUBTITLE_LANGUAGE_OPTIONS, SponsorBlockMode, TEMPLATE_VARIABLES,
};
use crate::ui::theme::{
    Palette, attach_text_edit_context_menu, badge, card_frame, danger_button, danger_button_enabled, primary_button,
    primary_button_enabled, secondary_button, secondary_button_enabled, square_checkbox, styled_slider,
};

const COL_GAP: f32 = 12.0;
const ROW_HEIGHT: f32 = 32.0;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSubTab {
    #[default]
    General,
    Media,
    Network,
    PlaylistAndAdvanced,
}

impl SettingsSubTab {
    pub const ALL: [Self; 4] = [Self::General, Self::Media, Self::Network, Self::PlaylistAndAdvanced];

    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "常规与输出",
            Self::Media => "画质与媒体",
            Self::Network => "网络与鉴权",
            Self::PlaylistAndAdvanced => "列表与高级",
        }
    }
}

pub enum SettingsAction {
    SaveGlobalConfig,
    SaveAsPreset {
        name: String,
        options: Box<DownloadOptions>,
    },
    DiscardChanges,
    ResetDefaults,
    OpenDirectory(std::path::PathBuf),
    ShowToast(String),
}

#[derive(Default)]
pub struct SettingsTabState {
    pub sub_tab: SettingsSubTab,
    pub new_preset_name: String,
    pub editing_preset_name: Option<String>,
    pub pending_switch_preset: Option<Option<String>>,
    pub pending_delete_preset: Option<String>,
    pub renaming_preset_idx: Option<usize>,
    pub rename_preset_buf: String,
    pub busy: bool,
}

fn request_preset_switch(state: &mut SettingsTabState, target: Option<String>, is_dirty: bool) {
    if state.editing_preset_name == target {
        return;
    }
    if is_dirty {
        state.pending_switch_preset = Some(target);
    } else {
        state.editing_preset_name = target;
    }
}

fn request_preset_delete(state: &mut SettingsTabState, name: String) {
    state.pending_delete_preset = Some(name);
}

fn confirm_preset_delete(state: &mut SettingsTabState, config: &mut AppConfig, actions: &mut Vec<SettingsAction>) {
    let Some(preset_name) = state.pending_delete_preset.take() else {
        return;
    };
    let Some(idx) = config.saved_presets.iter().position(|p| p.name == preset_name) else {
        return;
    };
    let removed = config.saved_presets.remove(idx);
    state.renaming_preset_idx = None;
    state.rename_preset_buf.clear();
    if state.editing_preset_name.as_deref() == Some(removed.name.as_str()) {
        state.editing_preset_name = None;
    }
    state.busy = true;
    actions.push(SettingsAction::SaveGlobalConfig);
    actions.push(SettingsAction::ShowToast(format!("已删除模板: {}", removed.name)));
}

fn split_active_options<'a>(
    config: &'a mut AppConfig,
    editing_name: Option<&str>,
) -> (&'a mut DownloadOptions, &'a mut bool) {
    if let Some(name) = editing_name
        && let Some(preset) = config.saved_presets.iter_mut().find(|p| p.name == name)
    {
        return (&mut preset.options, &mut config.clipboard_monitor);
    }
    (&mut config.default_options, &mut config.clipboard_monitor)
}

fn styled_text_edit(ui: &mut egui::Ui, text: &mut String, width: f32, hint: &str) -> egui::Response {
    let resp = ui.add_sized(
        [width, ROW_HEIGHT],
        egui::TextEdit::singleline(text)
            .vertical_align(egui::Align::Center)
            .margin(Margin::symmetric(10, 6))
            .hint_text(hint),
    );
    attach_text_edit_context_menu(&resp, text, false);
    resp
}

fn field_label(ui: &mut egui::Ui, palette: Palette, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(palette.text_secondary));
}

fn card_heading(ui: &mut egui::Ui, palette: Palette, title: &str) {
    ui.label(RichText::new(title).size(16.5).strong().color(palette.text_primary));
    ui.add_space(6.0);
}

fn sub_tab_button(ui: &mut egui::Ui, palette: Palette, label: &str, selected: bool) -> bool {
    let fill = if selected {
        palette.accent_soft
    } else {
        palette.bg_card_elevated
    };
    let stroke = if selected {
        Stroke::new(1.2_f32, palette.accent)
    } else {
        Stroke::new(1.0_f32, palette.border)
    };
    let text_col = if selected { palette.accent } else { palette.text_primary };
    let btn = egui::Button::new(RichText::new(label).size(13.5).strong().color(text_col))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::Vec2::new(104.0, 32.0));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn render_header_actions(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut SettingsTabState,
    is_dirty: bool,
    actions: &mut Vec<SettingsAction>,
    right_to_left: bool,
) {
    let can_act = !state.busy;
    if right_to_left {
        if state.editing_preset_name.is_none() && danger_button_enabled(ui, palette, "恢复默认设置", can_act).clicked()
        {
            state.busy = true;
            actions.push(SettingsAction::ResetDefaults);
        }
        if secondary_button_enabled(ui, palette, "取消", is_dirty && can_act).clicked() {
            state.busy = true;
            actions.push(SettingsAction::DiscardChanges);
        }
        if primary_button_enabled(ui, palette, "保存配置", is_dirty && can_act).clicked() {
            state.busy = true;
            actions.push(SettingsAction::SaveGlobalConfig);
        }
    } else {
        if primary_button_enabled(ui, palette, "保存配置", is_dirty && can_act).clicked() {
            state.busy = true;
            actions.push(SettingsAction::SaveGlobalConfig);
        }
        if secondary_button_enabled(ui, palette, "取消", is_dirty && can_act).clicked() {
            state.busy = true;
            actions.push(SettingsAction::DiscardChanges);
        }
        if state.editing_preset_name.is_none() && danger_button_enabled(ui, palette, "恢复默认设置", can_act).clicked()
        {
            state.busy = true;
            actions.push(SettingsAction::ResetDefaults);
        }
    }
}

fn render_preset_selector(ui: &mut egui::Ui, state: &mut SettingsTabState, config: &AppConfig, is_dirty: bool) {
    if config.saved_presets.is_empty() {
        return;
    }
    let editing_label = state.editing_preset_name.as_deref().unwrap_or("通用默认配置");
    egui::ComboBox::from_id_salt("settings_editing_preset_combo")
        .height(360.0)
        .selected_text(format!("当前模板: {editing_label}"))
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(state.editing_preset_name.is_none(), "通用默认配置")
                .clicked()
            {
                request_preset_switch(state, None, is_dirty);
            }
            for preset in &config.saved_presets {
                let is_sel = state.editing_preset_name.as_deref() == Some(preset.name.as_str());
                if ui.selectable_label(is_sel, &preset.name).clicked() {
                    request_preset_switch(state, Some(preset.name.clone()), is_dirty);
                }
            }
        });
}

pub fn render_settings_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut SettingsTabState,
    config: &mut AppConfig,
    is_dirty: bool,
) -> Vec<SettingsAction> {
    let mut actions = Vec::new();

    if let Some(name) = state.editing_preset_name.as_deref()
        && !config.saved_presets.iter().any(|p| p.name == name)
    {
        state.editing_preset_name = None;
    }

    // Fixed top header + sub-tab bar (stays pinned while scrolling)
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let header_w = ui.available_width();
        if header_w >= 640.0 {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                ui.label(
                    RichText::new("进阶配置")
                        .size(19.0)
                        .strong()
                        .color(palette.text_primary),
                );
                if !config.saved_presets.is_empty() {
                    ui.add_space(8.0);
                    render_preset_selector(ui, state, config, is_dirty);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                    render_header_actions(ui, palette, state, is_dirty, &mut actions, true);
                });
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                ui.label(
                    RichText::new("进阶配置")
                        .size(19.0)
                        .strong()
                        .color(palette.text_primary),
                );
                render_preset_selector(ui, state, config, is_dirty);
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                render_header_actions(ui, palette, state, is_dirty, &mut actions, false);
            });
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for tab in SettingsSubTab::ALL {
                if sub_tab_button(ui, palette, tab.label(), state.sub_tab == tab) {
                    state.sub_tab = tab;
                }
            }
        });
    });

    ui.add_space(10.0);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match state.sub_tab {
            SettingsSubTab::General => {
                let (options, clipboard_monitor) = split_active_options(config, state.editing_preset_name.as_deref());
                render_general_tab(ui, palette, options, clipboard_monitor, &mut actions);
            }
            SettingsSubTab::Media => {
                let (options, _) = split_active_options(config, state.editing_preset_name.as_deref());
                render_media_tab(ui, palette, options);
            }
            SettingsSubTab::Network => {
                let (options, _) = split_active_options(config, state.editing_preset_name.as_deref());
                render_network_tab(ui, palette, options);
            }
            SettingsSubTab::PlaylistAndAdvanced => {
                render_playlist_and_advanced_tab(ui, palette, state, config, is_dirty, &mut actions);
            }
        });

    if let Some(target) = state.pending_switch_preset.clone() {
        let current_label = state.editing_preset_name.as_deref().unwrap_or("通用默认配置");
        let target_label = target.as_deref().unwrap_or("通用默认配置");
        let prompt_text = format!("当前「{current_label}」有未保存的修改，切换到「{target_label}」前请先处理：");
        let ctx = ui.ctx().clone();
        let screen_rect = ctx.input(|i| i.viewport_rect());

        egui::Area::new(egui::Id::new("preset_switch_backdrop"))
            .fixed_pos(screen_rect.min)
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                let resp = ui.allocate_rect(screen_rect, egui::Sense::click());
                ui.painter()
                    .rect_filled(screen_rect, CornerRadius::ZERO, egui::Color32::from_black_alpha(110));
                if resp.clicked() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                    state.pending_switch_preset = None;
                }
            });

        egui::Area::new(egui::Id::new("preset_switch_modal"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .order(egui::Order::Tooltip)
            .show(&ctx, |ui| {
                egui::Frame::NONE
                    .fill(palette.bg_card)
                    .stroke(egui::Stroke::new(1.2_f32, palette.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(20))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(70),
                    })
                    .show(ui, |ui| {
                        ui.set_width(440.0);
                        ui.label(
                            RichText::new("切换模板确认")
                                .size(16.5)
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.add_space(10.0);
                        ui.add(
                            egui::Label::new(RichText::new(&prompt_text).size(14.0).color(palette.text_secondary))
                                .wrap(),
                        );
                        ui.add_space(16.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                            if primary_button(ui, palette, "保存并切换").clicked() {
                                let saved_toast = match state.editing_preset_name.as_deref() {
                                    Some(name) => format!("模板「{name}」配置已保存到本地"),
                                    None => "「通用默认配置」已保存到本地".to_string(),
                                };
                                state.busy = true;
                                actions.push(SettingsAction::SaveGlobalConfig);
                                actions.push(SettingsAction::ShowToast(saved_toast));
                                state.editing_preset_name = target.clone();
                                state.pending_switch_preset = None;
                            }
                            if danger_button(ui, palette, "放弃修改并切换").clicked() {
                                state.busy = true;
                                actions.push(SettingsAction::DiscardChanges);
                                state.editing_preset_name = target.clone();
                                state.pending_switch_preset = None;
                            }
                            if secondary_button(ui, palette, "取消").clicked() {
                                state.pending_switch_preset = None;
                            }
                        });
                    });
            });
    }

    if let Some(preset_name) = state.pending_delete_preset.clone() {
        if !config.saved_presets.iter().any(|p| p.name == preset_name) {
            state.pending_delete_preset = None;
        } else {
            let is_editing = state.editing_preset_name.as_deref() == Some(preset_name.as_str());
            let prompt_text = if is_editing {
                format!("确认删除当前正在编辑的模板「{preset_name}」吗？删除后将无法恢复，并自动切回「通用默认配置」。")
            } else {
                format!("确认删除模板「{preset_name}」吗？删除后将无法恢复。")
            };

            let ctx = ui.ctx().clone();
            let screen_rect = ctx.input(|i| i.viewport_rect());

            egui::Area::new(egui::Id::new("preset_delete_backdrop"))
                .fixed_pos(screen_rect.min)
                .order(egui::Order::Foreground)
                .show(&ctx, |ui| {
                    let resp = ui.allocate_rect(screen_rect, egui::Sense::click());
                    ui.painter()
                        .rect_filled(screen_rect, CornerRadius::ZERO, egui::Color32::from_black_alpha(110));
                    if resp.clicked() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        state.pending_delete_preset = None;
                    }
                });

            egui::Area::new(egui::Id::new("preset_delete_modal"))
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .order(egui::Order::Tooltip)
                .show(&ctx, |ui| {
                    egui::Frame::NONE
                        .fill(palette.bg_card)
                        .stroke(egui::Stroke::new(1.2_f32, palette.border))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::ZERO)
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
                                .inner_margin(Margin::symmetric(20, 18))
                                .show(ui, |ui| {
                                    ui.set_width(MODAL_W - 40.0);
                                    ui.label(
                                        RichText::new("删除模板确认")
                                            .size(16.5)
                                            .strong()
                                            .color(palette.text_primary),
                                    );
                                    ui.add_space(10.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&prompt_text).size(14.0).color(palette.text_secondary),
                                        )
                                        .wrap(),
                                    );
                                });

                            let (sep_rect, _) = ui.allocate_exact_size(egui::vec2(MODAL_W, 1.0), egui::Sense::hover());
                            ui.painter().hline(
                                sep_rect.x_range(),
                                sep_rect.center().y,
                                egui::Stroke::new(1.0_f32, palette.border),
                            );

                            egui::Frame::NONE
                                .inner_margin(Margin::symmetric(20, 12))
                                .show(ui, |ui| {
                                    ui.set_width(MODAL_W - 40.0);
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                                        let can_act = !state.busy;
                                        let confirm_btn = egui::Button::new(
                                            RichText::new("确认删除").strong().color(egui::Color32::WHITE),
                                        )
                                        .fill(palette.danger)
                                        .stroke(egui::Stroke::NONE)
                                        .corner_radius(CornerRadius::same(8))
                                        .min_size(egui::Vec2::new(0.0, ROW_HEIGHT));
                                        let confirm_resp = ui.add_enabled(can_act, confirm_btn);
                                        let confirm_resp = if can_act {
                                            confirm_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                                        } else {
                                            confirm_resp
                                        };
                                        if confirm_resp.clicked() {
                                            confirm_preset_delete(state, config, &mut actions);
                                        }

                                        if secondary_button(ui, palette, "取消").clicked() {
                                            state.pending_delete_preset = None;
                                        }
                                    });
                                });
                        });
                });
        }
    }

    actions
}

fn render_general_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    options: &mut DownloadOptions,
    clipboard_monitor: &mut bool,
    actions: &mut Vec<SettingsAction>,
) {
    // Card 1: 文件保存与命名模板 (-P / -o)
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_heading(ui, palette, "文件保存与命名模板");

        field_label(ui, palette, "保存目录(-P)");
        let avail_w = ui.available_width();
        if avail_w >= 380.0 {
            ui.allocate_ui_with_layout(
                egui::vec2(avail_w, ROW_HEIGHT),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                    if secondary_button(ui, palette, "打开").clicked() {
                        actions.push(SettingsAction::OpenDirectory(options.save_dir.clone()));
                    }
                    if secondary_button(ui, palette, "浏览...").clicked()
                        && let Some(picked) = rfd::FileDialog::new().pick_folder()
                    {
                        options.save_dir = picked;
                    }
                    let mut dir_str = options.save_dir.to_string_lossy().to_string();
                    let input_w = ui.available_width().max(120.0);
                    if styled_text_edit(ui, &mut dir_str, input_w, "").changed() {
                        options.save_dir = std::path::PathBuf::from(dir_str);
                    }
                },
            );
        } else {
            let mut dir_str = options.save_dir.to_string_lossy().to_string();
            if styled_text_edit(ui, &mut dir_str, avail_w, "").changed() {
                options.save_dir = std::path::PathBuf::from(dir_str);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                if secondary_button(ui, palette, "浏览...").clicked()
                    && let Some(picked) = rfd::FileDialog::new().pick_folder()
                {
                    options.save_dir = picked;
                }
                if secondary_button(ui, palette, "打开").clicked() {
                    actions.push(SettingsAction::OpenDirectory(options.save_dir.clone()));
                }
            });
        }

        ui.add_space(8.0);
        field_label(ui, palette, "文件名模板 (-o)");
        let tpl_w = ui.available_width();
        styled_text_edit(ui, &mut options.output_template, tpl_w, "");

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (label, tpl) in OUTPUT_TEMPLATE_PRESETS {
                let is_active = options.output_template == *tpl;
                let btn = if is_active {
                    egui::Button::new(RichText::new(*label).size(11.0).strong().color(palette.accent))
                        .fill(palette.accent_soft)
                        .stroke(Stroke::new(1.0_f32, palette.accent))
                        .corner_radius(CornerRadius::same(6))
                } else {
                    egui::Button::new(RichText::new(*label).size(11.0)).corner_radius(CornerRadius::same(6))
                };
                if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    options.output_template = (*tpl).to_string();
                }
            }
        });

        ui.add_space(6.0);
        ui.label(RichText::new("插入变量").size(11.5).color(palette.text_muted));
        ui.horizontal_wrapped(|ui| {
            for (var, desc) in TEMPLATE_VARIABLES {
                if ui
                    .add(
                        egui::Button::new(RichText::new(*desc).size(11.0).color(palette.accent))
                            .fill(palette.accent_soft)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(*var)
                    .clicked()
                {
                    options.output_template.push_str(var);
                }
            }
        });
    });

    ui.add_space(10.0);

    // Card 2: 文件冲突与自动化行为
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_heading(ui, palette, "文件冲突与自动化行为");

        field_label(ui, palette, "同名覆盖策略");
        egui::ComboBox::from_id_salt("overwrite_mode_combo")
            .selected_text(options.overwrite_mode.label())
            .show_ui(ui, |ui| {
                for mode in OverwriteMode::ALL {
                    ui.selectable_value(&mut options.overwrite_mode, mode, mode.label());
                }
            });

        ui.add_space(8.0);
        square_checkbox(
            ui,
            &mut options.windows_filenames,
            "强制兼容 Windows 安全文件名 (--windows-filenames)",
        );
        square_checkbox(ui, clipboard_monitor, "剪贴板链接自动监听（自动捕获媒体链接并解析）");
    });
}

fn render_sub_langs_combo(ui: &mut egui::Ui, options: &mut DownloadOptions, width: f32) {
    let any_sub_enabled = options.write_subs || options.write_auto_subs || options.embed_subs;
    ui.add_enabled_ui(any_sub_enabled, |ui| {
        let summary = format_sub_langs_summary(&options.sub_langs);
        egui::ComboBox::from_id_salt("sub_langs_combo")
            .selected_text(summary)
            .width(width)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                let mut tokens: Vec<String> = options
                    .sub_langs
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                let mut changed = false;
                for (codes_csv, label) in SUBTITLE_LANGUAGE_OPTIONS {
                    let codes: Vec<&str> = codes_csv.split(',').collect();
                    let mut checked = codes.iter().any(|c| tokens.iter().any(|t| t == c));
                    if square_checkbox(ui, &mut checked, *label).changed() {
                        if checked {
                            for c in codes {
                                if !tokens.iter().any(|t| t == c) {
                                    tokens.push(c.to_string());
                                }
                            }
                        } else {
                            tokens.retain(|t| !codes.contains(&t.as_str()));
                        }
                        changed = true;
                    }
                }
                if changed {
                    options.sub_langs = tokens.join(",");
                }
            });
    });
}

fn render_sub_format_combo(ui: &mut egui::Ui, options: &mut DownloadOptions, width: f32) {
    let write_sub_enabled = options.write_subs || options.write_auto_subs;
    ui.add_enabled_ui(write_sub_enabled, |ui| {
        egui::ComboBox::from_id_salt("sub_fmt_combo")
            .selected_text(&options.sub_format)
            .width(width)
            .show_ui(ui, |ui| {
                for fmt in ["srt", "ass", "vtt", "best"] {
                    ui.selectable_value(&mut options.sub_format, fmt.to_string(), fmt);
                }
            });
    });
}

fn render_sponsorblock_mode_field(ui: &mut egui::Ui, palette: Palette, options: &mut DownloadOptions, col_w: f32) {
    field_label(ui, palette, "SponsorBlock 模式");
    egui::ComboBox::from_id_salt("sb_mode_combo")
        .selected_text(options.sponsorblock_mode.label())
        .width(col_w.min(260.0))
        .show_ui(ui, |ui| {
            for mode in SponsorBlockMode::ALL {
                ui.selectable_value(&mut options.sponsorblock_mode, mode, mode.label());
            }
        });
}

fn render_download_sections_field(ui: &mut egui::Ui, palette: Palette, options: &mut DownloadOptions, col_w: f32) {
    field_label(ui, palette, "时间段裁剪 (--download-sections)");
    styled_text_edit(ui, &mut options.download_sections, col_w, "如 00:01:15-00:03:40");
}

fn render_media_tab(ui: &mut egui::Ui, palette: Palette, options: &mut DownloadOptions) {
    // Card 1: 默认画质与流选择 (-f)
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_heading(ui, palette, "默认画质与流选择");

        field_label(ui, palette, "默认画质与格式(-f)");
        egui::ComboBox::from_id_salt("settings_quality_preset_combo")
            .selected_text(options.quality_preset.label())
            .show_ui(ui, |ui| {
                for preset in QualityPreset::ALL {
                    let selected = options.quality_preset == preset;
                    if ui.selectable_label(selected, preset.label()).clicked() {
                        options.apply_preset(preset);
                    }
                }
            });

        ui.add_space(8.0);
        field_label(ui, palette, "自定义 -f 表达式");
        let expr_w = ui.available_width();
        if styled_text_edit(
            ui,
            &mut options.custom_format_expr,
            expr_w,
            "留空则使用上方预设，如 bv*[height<=1440]+ba",
        )
        .changed()
            && !options.custom_format_expr.trim().is_empty()
        {
            options.quality_preset = QualityPreset::CustomFormat;
        }
    });

    ui.add_space(10.0);

    // Card 2: 字幕、封面、元数据与时间切片
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_heading(ui, palette, "字幕、封面、元数据与时间切片");

        ui.horizontal_wrapped(|ui| {
            square_checkbox(ui, &mut options.write_subs, "下载人工字幕 (--write-subs)");
            square_checkbox(ui, &mut options.write_auto_subs, "下载自动字幕 (--write-auto-subs)");
            square_checkbox(ui, &mut options.embed_subs, "内嵌字幕到容器 (--embed-subs)").on_hover_text(
                "单独勾选时仅内嵌人工字幕并在完成后删除临时字幕文件；若视频只有自动字幕，需同时勾选「下载自动字幕」。",
            );
        });

        ui.add_space(6.0);
        let avail_w = ui.available_width();
        if avail_w >= 460.0 {
            let langs_w = (avail_w * 0.48).clamp(180.0, 280.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                field_label(ui, palette, "字幕语言");
                render_sub_langs_combo(ui, options, langs_w);
                ui.add_space(8.0);
                field_label(ui, palette, "字幕格式");
                render_sub_format_combo(ui, options, 90.0);
            });
        } else {
            field_label(ui, palette, "字幕语言");
            render_sub_langs_combo(ui, options, avail_w);
            ui.add_space(6.0);
            field_label(ui, palette, "字幕格式");
            render_sub_format_combo(ui, options, 120.0);
        }

        ui.add_space(8.0);
        let embed_hint = "开启后下载完成时将调用 ffmpeg 写入文件，超大视频会增加后处理耗时";
        ui.horizontal_wrapped(|ui| {
            square_checkbox(ui, &mut options.embed_thumbnail, "内嵌封面 (--embed-thumbnail)").on_hover_text(embed_hint);
            square_checkbox(ui, &mut options.write_thumbnail, "另存封面图 (--write-thumbnail)");
            square_checkbox(ui, &mut options.embed_metadata, "写入元数据 (--embed-metadata)").on_hover_text(embed_hint);
            square_checkbox(ui, &mut options.embed_chapters, "写入章节信息 (--embed-chapters)")
                .on_hover_text(embed_hint);
        });

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);

        let section_w = ui.available_width();
        if section_w >= 560.0 {
            let col_w = (section_w - COL_GAP) * 0.5;
            ui.horizontal_top(|ui| {
                let orig_spacing_x = ui.spacing().item_spacing.x;
                ui.spacing_mut().item_spacing.x = 0.0;

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = orig_spacing_x;
                    ui.set_width(col_w);
                    render_sponsorblock_mode_field(ui, palette, options, col_w);
                });

                ui.add_space(COL_GAP);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = orig_spacing_x;
                    ui.set_width(col_w);
                    render_download_sections_field(ui, palette, options, col_w);
                });
            });
        } else {
            render_sponsorblock_mode_field(ui, palette, options, section_w);
            ui.add_space(8.0);
            render_download_sections_field(ui, palette, options, section_w);
        }

        if options.sponsorblock_mode != SponsorBlockMode::Off {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (key, label) in SPONSORBLOCK_CATEGORIES {
                    let mut enabled = options.sponsorblock_categories.iter().any(|c| c == key);
                    if square_checkbox(ui, &mut enabled, *label).changed() {
                        if enabled {
                            if !options.sponsorblock_categories.iter().any(|c| c == key) {
                                options.sponsorblock_categories.push((*key).to_string());
                            }
                        } else {
                            options.sponsorblock_categories.retain(|c| c != key);
                        }
                    }
                }
            });
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            square_checkbox(
                ui,
                &mut options.split_chapters,
                "按章节拆分为独立文件 (--split-chapters)",
            );
            square_checkbox(
                ui,
                &mut options.force_keyframes_at_cuts,
                "裁剪点强制关键帧 (--force-keyframes-at-cuts)",
            );
        });
    });
}

fn render_network_tab(ui: &mut egui::Ui, palette: Palette, options: &mut DownloadOptions) {
    // Card 1: 账号与登录态鉴权
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_heading(ui, palette, "账号与登录态鉴权");

        field_label(ui, palette, "浏览器 Cookie (--cookies-from-browser)");
        egui::ComboBox::from_id_salt("cookie_browser_combo")
            .selected_text(options.cookie_browser.label())
            .show_ui(ui, |ui| {
                for b in CookieBrowser::ALL {
                    ui.selectable_value(&mut options.cookie_browser, b, b.label());
                }
            });

        ui.add_space(8.0);
        field_label(ui, palette, "Cookie 文件 (--cookies)");
        let avail_w = ui.available_width();
        if avail_w >= 360.0 {
            ui.allocate_ui_with_layout(
                egui::vec2(avail_w, ROW_HEIGHT),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                    if secondary_button(ui, palette, "选择文件...").clicked()
                        && let Some(file) = rfd::FileDialog::new().add_filter("Cookies", &["txt"]).pick_file()
                    {
                        options.cookies_file = file.to_string_lossy().to_string();
                    }
                    let input_w = ui.available_width().max(120.0);
                    styled_text_edit(ui, &mut options.cookies_file, input_w, "可选 cookies.txt 路径");
                },
            );
        } else {
            styled_text_edit(ui, &mut options.cookies_file, avail_w, "可选 cookies.txt 路径");
            ui.add_space(4.0);
            if secondary_button(ui, palette, "选择文件...").clicked()
                && let Some(file) = rfd::FileDialog::new().add_filter("Cookies", &["txt"]).pick_file()
            {
                options.cookies_file = file.to_string_lossy().to_string();
            }
        }

        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new("若同时设置，优先使用指定的 Cookie 文件")
                    .size(11.5)
                    .color(palette.text_muted),
            )
            .wrap(),
        );
    });

    ui.add_space(10.0);

    // Card 2: 代理与传输控制
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_heading(ui, palette, "代理与传输控制");

        field_label(ui, palette, "网络代理 (--proxy)");
        let proxy_w = ui.available_width();
        styled_text_edit(ui, &mut options.proxy, proxy_w, "http://127.0.0.1:7890 或 socks5://...");

        ui.add_space(8.0);
        let row_w = ui.available_width();
        if row_w >= 620.0 {
            let col_w = (row_w - 2.0 * COL_GAP) / 3.0;
            ui.horizontal_top(|ui| {
                let orig_spacing_x = ui.spacing().item_spacing.x;
                ui.spacing_mut().item_spacing.x = 0.0;

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = orig_spacing_x;
                    ui.set_width(col_w);
                    field_label(ui, palette, "分片并发线程 (-N)");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                        styled_slider(ui, palette, &mut options.concurrent_fragments, 1..=16);
                    });
                });

                ui.add_space(COL_GAP);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = orig_spacing_x;
                    ui.set_width(col_w);
                    field_label(ui, palette, "下载限速 (-r)");
                    styled_text_edit(ui, &mut options.rate_limit, col_w, "如 10M，留空不限速");
                });

                ui.add_space(COL_GAP);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = orig_spacing_x;
                    ui.set_width(col_w);
                    field_label(ui, palette, "失败重试次数 (-R)");
                    styled_text_edit(ui, &mut options.retries, col_w, "10");
                });
            });
        } else {
            field_label(ui, palette, "分片并发线程 (-N)");
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                styled_slider(ui, palette, &mut options.concurrent_fragments, 1..=16);
            });
            ui.add_space(8.0);
            if row_w >= 400.0 {
                let col_w = (row_w - COL_GAP) * 0.5;
                ui.horizontal_top(|ui| {
                    let orig_spacing_x = ui.spacing().item_spacing.x;
                    ui.spacing_mut().item_spacing.x = 0.0;

                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = orig_spacing_x;
                        ui.set_width(col_w);
                        field_label(ui, palette, "下载限速 (-r)");
                        styled_text_edit(ui, &mut options.rate_limit, col_w, "如 10M，留空不限速");
                    });

                    ui.add_space(COL_GAP);

                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = orig_spacing_x;
                        ui.set_width(col_w);
                        field_label(ui, palette, "失败重试次数 (-R)");
                        styled_text_edit(ui, &mut options.retries, col_w, "10");
                    });
                });
            } else {
                field_label(ui, palette, "下载限速 (-r)");
                styled_text_edit(ui, &mut options.rate_limit, row_w, "如 10M，留空不限速");
                ui.add_space(8.0);
                field_label(ui, palette, "失败重试次数 (-R)");
                styled_text_edit(ui, &mut options.retries, row_w, "10");
            }
        }
    });
}

fn render_playlist_mode_field(ui: &mut egui::Ui, palette: Palette, options: &mut DownloadOptions, col_w: f32) {
    field_label(ui, palette, "播放列表模式");
    egui::ComboBox::from_id_salt("playlist_mode_combo")
        .selected_text(options.playlist_mode.label())
        .width(col_w)
        .show_ui(ui, |ui| {
            for pm in PlaylistMode::ALL {
                ui.selectable_value(&mut options.playlist_mode, pm, pm.label());
            }
        });
}

fn render_playlist_end_field(ui: &mut egui::Ui, palette: Palette, options: &mut DownloadOptions, col_w: f32) {
    field_label(ui, palette, "最大下载条目 (--playlist-end)");
    styled_text_edit(ui, &mut options.playlist_end, col_w, "25");
}

fn render_playlist_items_field(ui: &mut egui::Ui, palette: Palette, options: &mut DownloadOptions, col_w: f32) {
    field_label(ui, palette, "指定条目范围 (--playlist-items)");
    styled_text_edit(ui, &mut options.playlist_items, col_w, "如 1-5,8,10");
}

fn render_playlist_and_advanced_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut SettingsTabState,
    config: &mut AppConfig,
    is_dirty: bool,
    actions: &mut Vec<SettingsAction>,
) {
    // Card 1: 播放列表控制
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_heading(ui, palette, "播放列表控制");

        let (options, _) = split_active_options(config, state.editing_preset_name.as_deref());
        let row_w = ui.available_width();
        if row_w >= 600.0 {
            let col_w = (row_w - 2.0 * COL_GAP) / 3.0;
            ui.horizontal_top(|ui| {
                let orig_spacing_x = ui.spacing().item_spacing.x;
                ui.spacing_mut().item_spacing.x = 0.0;

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = orig_spacing_x;
                    ui.set_width(col_w);
                    render_playlist_mode_field(ui, palette, options, col_w);
                });

                ui.add_space(COL_GAP);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = orig_spacing_x;
                    ui.set_width(col_w);
                    render_playlist_end_field(ui, palette, options, col_w);
                });

                ui.add_space(COL_GAP);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = orig_spacing_x;
                    ui.set_width(col_w);
                    render_playlist_items_field(ui, palette, options, col_w);
                });
            });
        } else {
            render_playlist_mode_field(ui, palette, options, row_w.min(300.0));
            ui.add_space(8.0);
            render_playlist_end_field(ui, palette, options, row_w);
            ui.add_space(8.0);
            render_playlist_items_field(ui, palette, options, row_w);
        }
    });

    ui.add_space(10.0);

    // Card 2: 原生命令行参数与场景模板
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_heading(ui, palette, "原生命令行参数与场景模板");

        {
            let (options, _) = split_active_options(config, state.editing_preset_name.as_deref());
            field_label(ui, palette, "附加原生参数");
            let extra_w = ui.available_width();
            styled_text_edit(
                ui,
                &mut options.extra_args,
                extra_w,
                "例如 --live-from-start --sleep-interval 2",
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "附加参数追加在命令行末尾，请勿与已有配置项冲突。高危命令执行与路径重定向参数会被自动过滤。",
                    )
                    .size(11.5)
                    .color(palette.text_muted),
                )
                .wrap(),
            );
        }

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);

        render_presets_section(ui, palette, state, config, is_dirty, actions);
    });
}

fn preset_row_frame(ui: &mut egui::Ui, palette: Palette, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE
        .fill(palette.bg_card_elevated)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn render_presets_section(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut SettingsTabState,
    config: &mut AppConfig,
    is_dirty: bool,
    actions: &mut Vec<SettingsAction>,
) {
    field_label(ui, palette, "场景模板库");
    ui.add_space(4.0);

    let can_act = !state.busy;
    let avail_w = ui.available_width();
    let mut trigger_save_preset = false;
    if avail_w >= 380.0 {
        ui.allocate_ui_with_layout(
            egui::vec2(avail_w, ROW_HEIGHT),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                let can_save_new = can_act && !state.new_preset_name.trim().is_empty();
                if primary_button_enabled(ui, palette, "保存当前为模板", can_save_new).clicked() {
                    trigger_save_preset = true;
                }
                let input_w = ui.available_width().max(140.0);
                styled_text_edit(ui, &mut state.new_preset_name, input_w, "输入模板名称（如：B站番剧）");
            },
        );
    } else {
        styled_text_edit(ui, &mut state.new_preset_name, avail_w, "输入模板名称（如：B站番剧）");
        ui.add_space(4.0);
        let can_save_new = can_act && !state.new_preset_name.trim().is_empty();
        if primary_button_enabled(ui, palette, "保存当前为模板", can_save_new).clicked() {
            trigger_save_preset = true;
        }
    }

    if trigger_save_preset {
        let name = state.new_preset_name.trim().to_string();
        if name == "通用默认配置" {
            actions.push(SettingsAction::ShowToast(
                "「通用默认配置」为系统保留名称，请使用其他模板名".to_string(),
            ));
        } else {
            let source_options = split_active_options(config, state.editing_preset_name.as_deref())
                .0
                .clone();
            state.new_preset_name.clear();
            state.busy = true;
            actions.push(SettingsAction::SaveAsPreset {
                name,
                options: Box::new(source_options),
            });
        }
    }

    if !config.saved_presets.is_empty() {
        ui.add_space(8.0);
        preset_row_frame(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                badge(ui, "通用默认配置", palette.accent, palette.accent_soft);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                    if state.editing_preset_name.is_none() {
                        badge(ui, "编辑中", palette.success, palette.success.gamma_multiply(0.16));
                    } else if secondary_button_enabled(ui, palette, "编辑", can_act).clicked() {
                        request_preset_switch(state, None, is_dirty);
                    }
                });
            });
        });
    }

    let mut to_edit: Option<String> = None;
    let mut to_confirm_delete: Option<String> = None;
    let mut to_start_rename: Option<(usize, String)> = None;
    let mut to_commit_rename: Option<(usize, String)> = None;
    let mut to_cancel_rename = false;
    for (idx, preset) in config.saved_presets.iter().enumerate() {
        ui.add_space(6.0);
        let is_editing = state.editing_preset_name.as_deref() == Some(preset.name.as_str());
        let is_renaming = state.renaming_preset_idx == Some(idx);
        preset_row_frame(ui, palette, |ui| {
            if is_renaming {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                    let input_w = (ui.available_width() - 150.0).max(140.0);
                    let resp = styled_text_edit(ui, &mut state.rename_preset_buf, input_w, "输入新模板名");
                    let enter_pressed = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                        if secondary_button_enabled(ui, palette, "取消", can_act).clicked() {
                            to_cancel_rename = true;
                        }
                        if primary_button_enabled(ui, palette, "确定", can_act).clicked() || (can_act && enter_pressed)
                        {
                            to_commit_rename = Some((idx, state.rename_preset_buf.clone()));
                        }
                    });
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                    badge(ui, &preset.name, palette.accent, palette.accent_soft);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                        if danger_button_enabled(ui, palette, "删除", can_act).clicked() {
                            to_confirm_delete = Some(preset.name.clone());
                        }
                        if secondary_button_enabled(ui, palette, "重命名", can_act).clicked() {
                            to_start_rename = Some((idx, preset.name.clone()));
                        }
                        if is_editing {
                            badge(ui, "编辑中", palette.success, palette.success.gamma_multiply(0.16));
                        } else if secondary_button_enabled(ui, palette, "编辑", can_act).clicked() {
                            to_edit = Some(preset.name.clone());
                        }
                    });
                });
            }
        });
    }

    if let Some((idx, name)) = to_start_rename {
        state.renaming_preset_idx = Some(idx);
        state.rename_preset_buf = name;
    }
    if to_cancel_rename {
        state.renaming_preset_idx = None;
        state.rename_preset_buf.clear();
    }
    if let Some((idx, raw_name)) = to_commit_rename {
        let new_name = raw_name.trim().to_string();
        if new_name.is_empty() {
            actions.push(SettingsAction::ShowToast("模板名称不能为空".to_string()));
        } else if new_name == "通用默认配置" {
            actions.push(SettingsAction::ShowToast(
                "「通用默认配置」为系统保留名称，请使用其他模板名".to_string(),
            ));
        } else if config
            .saved_presets
            .iter()
            .enumerate()
            .any(|(i, p)| i != idx && p.name == new_name)
        {
            actions.push(SettingsAction::ShowToast(format!("模板「{new_name}」已存在")));
        } else {
            let old_name = config.saved_presets[idx].name.clone();
            config.saved_presets[idx].name = new_name.clone();
            if state.editing_preset_name.as_deref() == Some(old_name.as_str()) {
                state.editing_preset_name = Some(new_name.clone());
            }
            state.renaming_preset_idx = None;
            state.rename_preset_buf.clear();
            state.busy = true;
            actions.push(SettingsAction::SaveGlobalConfig);
            actions.push(SettingsAction::ShowToast(format!("已重命名模板为: {new_name}")));
        }
    }
    if let Some(name) = to_edit {
        request_preset_switch(state, Some(name), is_dirty);
    }
    if let Some(name) = to_confirm_delete {
        request_preset_delete(state, name);
    }
}

fn format_sub_langs_summary(raw: &str) -> String {
    let tokens: Vec<&str> = raw.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    if tokens.is_empty() {
        return "未选择".to_string();
    }

    let mut labels = Vec::new();
    for (codes_csv, label) in SUBTITLE_LANGUAGE_OPTIONS {
        let codes: Vec<&str> = codes_csv.split(',').collect();
        if codes.iter().any(|c| tokens.contains(c)) {
            labels.push(*label);
        }
    }

    if labels.is_empty() {
        return "未选择".to_string();
    }
    if labels.len() <= 3 {
        labels.join("、")
    } else {
        format!("已选 {} 项 ({}、{}…)", labels.len(), labels[0], labels[1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SavedPreset;

    #[test]
    fn formats_subtitle_language_summary_readably() {
        assert_eq!(format_sub_langs_summary(""), "未选择");
        assert_eq!(
            format_sub_langs_summary("zh-Hans(-[A-Za-z0-9_-]{11})?,en(-[A-Za-z0-9_-]{11})?,ja(-[A-Za-z0-9_-]{11})?"),
            "简体中文、英文、日文"
        );
        assert_eq!(
            format_sub_langs_summary(
                "zh-Hans(-[A-Za-z0-9_-]{11})?,zh-Hant(-[A-Za-z0-9_-]{11})?,zh-TW(-[A-Za-z0-9_-]{11})?,en(-[A-Za-z0-9_-]{11})?,ja(-[A-Za-z0-9_-]{11})?"
            ),
            "已选 4 项 (简体中文、繁体中文…)"
        );

        let mut legacy = "zh-Hans,zh-Hant,en.*,ja,live_chat".to_string();
        crate::config::migrate_legacy_sub_langs(&mut legacy);
        assert_eq!(
            legacy,
            "zh-Hans(-[A-Za-z0-9_-]{11})?,zh-Hant(-[A-Za-z0-9_-]{11})?,en(-[A-Za-z0-9_-]{11})?,ja(-[A-Za-z0-9_-]{11})?,live_chat"
        );
    }

    #[test]
    fn delete_preset_requires_confirmation_and_resets_editing_state() {
        let mut config = AppConfig {
            saved_presets: vec![
                SavedPreset {
                    name: "B站".to_string(),
                    options: DownloadOptions::default(),
                },
                SavedPreset {
                    name: "油管".to_string(),
                    options: DownloadOptions::default(),
                },
            ],
            ..AppConfig::default()
        };
        let mut state = SettingsTabState {
            editing_preset_name: Some("B站".to_string()),
            renaming_preset_idx: Some(1),
            rename_preset_buf: "旧名字".to_string(),
            ..SettingsTabState::default()
        };
        let mut actions = Vec::new();

        request_preset_delete(&mut state, "B站".to_string());
        assert_eq!(state.pending_delete_preset.as_deref(), Some("B站"));
        assert_eq!(config.saved_presets.len(), 2);

        confirm_preset_delete(&mut state, &mut config, &mut actions);
        assert!(state.pending_delete_preset.is_none());
        assert!(state.editing_preset_name.is_none());
        assert!(state.renaming_preset_idx.is_none());
        assert!(state.rename_preset_buf.is_empty());
        assert!(state.busy);
        assert_eq!(config.saved_presets.len(), 1);
        assert_eq!(config.saved_presets[0].name, "油管");
        assert!(matches!(actions.as_slice(), [
            SettingsAction::SaveGlobalConfig,
            SettingsAction::ShowToast(msg)
        ] if msg == "已删除模板: B站"));
    }

    #[test]
    fn confirm_preset_delete_ignores_missing_preset() {
        let mut config = AppConfig {
            saved_presets: vec![SavedPreset {
                name: "油管".to_string(),
                options: DownloadOptions::default(),
            }],
            ..AppConfig::default()
        };
        let mut state = SettingsTabState {
            editing_preset_name: Some("油管".to_string()),
            pending_delete_preset: Some("不存在".to_string()),
            ..SettingsTabState::default()
        };
        let mut actions = Vec::new();

        confirm_preset_delete(&mut state, &mut config, &mut actions);
        assert!(state.pending_delete_preset.is_none());
        assert_eq!(state.editing_preset_name.as_deref(), Some("油管"));
        assert!(!state.busy);
        assert_eq!(config.saved_presets.len(), 1);
        assert!(actions.is_empty());
    }
}
