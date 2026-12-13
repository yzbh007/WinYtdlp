use egui::{CornerRadius, Margin, RichText, Stroke};

use crate::config::{
    AppConfig, CookieBrowser, DownloadOptions, OUTPUT_TEMPLATE_PRESETS, OverwriteMode, PlaylistMode, QualityPreset,
    SUBTITLE_LANGUAGE_OPTIONS, SponsorBlockMode, TEMPLATE_VARIABLES, output_template_label,
    sponsorblock_category_label, subtitle_language_label, template_variable_label,
};
use crate::i18n::{AppLanguage, tr};
use crate::ui::theme::{
    Palette, attach_text_edit_context_menu, badge, card_frame, connected_sub_tab, connected_tab_panel_frame,
    danger_button, danger_button_enabled, paint_connected_tab_bridge, primary_button, primary_button_enabled,
    secondary_button, secondary_button_enabled, square_checkbox, styled_slider,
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

    pub const fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::General => tr(
                lang,
                "常规与输出",
                "一般與輸出",
                "General & Output",
                "一般・出力",
                "일반 및 출력",
            ),
            Self::Media => tr(
                lang,
                "画质与媒体",
                "畫質與媒體",
                "Quality & Media",
                "画質・メディア",
                "화질 및 미디어",
            ),
            Self::Network => tr(
                lang,
                "网络与鉴权",
                "網路與驗證",
                "Network & Auth",
                "ネットワーク・認証",
                "네트워크 및 인증",
            ),
            Self::PlaylistAndAdvanced => tr(
                lang,
                "列表与高级",
                "清單與進階",
                "Playlist & Advanced",
                "リスト・詳細",
                "재생목록 및 고급",
            ),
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
    let lang = config.language;
    actions.push(SettingsAction::ShowToast(match lang {
        AppLanguage::ZhCn => format!("已删除模板: {}", removed.name),
        AppLanguage::ZhTw => format!("已刪除範本: {}", removed.name),
        AppLanguage::En => format!("Deleted preset: {}", removed.name),
        AppLanguage::Ja => format!("プリセットを削除しました: {}", removed.name),
        AppLanguage::Ko => format!("프리셋을 삭제했습니다: {}", removed.name),
    }));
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
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (bar_rect, _) = ui.allocate_exact_size(egui::vec2(3.5, 16.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(2), palette.accent);
        ui.label(RichText::new(title).size(16.5).strong().color(palette.text_primary));
    });
    ui.add_space(8.0);
}

fn section_divider(ui: &mut egui::Ui) {
    ui.add_space(16.0);
    ui.separator();
    ui.add_space(14.0);
}

fn render_header_actions(
    ui: &mut egui::Ui,
    palette: Palette,
    lang: AppLanguage,
    state: &mut SettingsTabState,
    is_dirty: bool,
    actions: &mut Vec<SettingsAction>,
    right_to_left: bool,
) {
    let can_act = !state.busy;
    let reset_lbl = tr(
        lang,
        "恢复默认设置",
        "還原預設設定",
        "Reset Defaults",
        "既定に戻す",
        "기본값 복원",
    );
    let cancel_lbl = tr(lang, "取消", "取消", "Cancel", "キャンセル", "취소");
    let save_lbl = tr(lang, "保存配置", "儲存設定", "Save Config", "設定を保存", "설정 저장");
    if right_to_left {
        if state.editing_preset_name.is_none() && danger_button_enabled(ui, palette, reset_lbl, can_act).clicked() {
            state.busy = true;
            actions.push(SettingsAction::ResetDefaults);
        }
        if secondary_button_enabled(ui, palette, cancel_lbl, is_dirty && can_act).clicked() {
            state.busy = true;
            actions.push(SettingsAction::DiscardChanges);
        }
        if primary_button_enabled(ui, palette, save_lbl, is_dirty && can_act).clicked() {
            state.busy = true;
            actions.push(SettingsAction::SaveGlobalConfig);
        }
    } else {
        if primary_button_enabled(ui, palette, save_lbl, is_dirty && can_act).clicked() {
            state.busy = true;
            actions.push(SettingsAction::SaveGlobalConfig);
        }
        if secondary_button_enabled(ui, palette, cancel_lbl, is_dirty && can_act).clicked() {
            state.busy = true;
            actions.push(SettingsAction::DiscardChanges);
        }
        if state.editing_preset_name.is_none() && danger_button_enabled(ui, palette, reset_lbl, can_act).clicked() {
            state.busy = true;
            actions.push(SettingsAction::ResetDefaults);
        }
    }
}

fn render_preset_selector(ui: &mut egui::Ui, state: &mut SettingsTabState, config: &AppConfig, is_dirty: bool) {
    if config.saved_presets.is_empty() {
        return;
    }
    let lang = crate::ui::theme::ui_language(ui.ctx());
    let default_lbl = tr(
        lang,
        "通用默认配置",
        "通用預設設定",
        "Global Default",
        "共通既定設定",
        "공통 기본 설정",
    );
    let editing_label = state.editing_preset_name.as_deref().unwrap_or(default_lbl);
    let selected_text = match lang {
        AppLanguage::ZhCn => format!("当前模板: {editing_label}"),
        AppLanguage::ZhTw => format!("目前範本: {editing_label}"),
        AppLanguage::En => format!("Preset: {editing_label}"),
        AppLanguage::Ja => format!("現在のプリセット: {editing_label}"),
        AppLanguage::Ko => format!("현재 프리셋: {editing_label}"),
    };
    egui::ComboBox::from_id_salt("settings_editing_preset_combo")
        .height(360.0)
        .selected_text(selected_text)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(state.editing_preset_name.is_none(), default_lbl)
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

    let lang = crate::ui::theme::ui_language(ui.ctx());
    // Fixed top global header (stays pinned while scrolling)
    card_frame(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let header_w = ui.available_width();
        if header_w >= 640.0 {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                ui.label(
                    RichText::new(tr(
                        lang,
                        "进阶配置",
                        "進階設定",
                        "Advanced Settings",
                        "詳細設定",
                        "고급 설정",
                    ))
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
                    render_header_actions(ui, palette, lang, state, is_dirty, &mut actions, true);
                });
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                ui.label(
                    RichText::new(tr(
                        lang,
                        "进阶配置",
                        "進階設定",
                        "Advanced Settings",
                        "詳細設定",
                        "고급 설정",
                    ))
                    .size(19.0)
                    .strong()
                    .color(palette.text_primary),
                );
                render_preset_selector(ui, state, config, is_dirty);
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                render_header_actions(ui, palette, lang, state, is_dirty, &mut actions, false);
            });
        }
    });

    ui.add_space(10.0);

    // Connected folder-style sub-tabs + unified scrollable settings panel
    let mut selected_tab_rect = egui::Rect::NOTHING;
    let orig_item_spacing_y = ui.spacing().item_spacing.y;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for tab in SettingsSubTab::ALL {
                let is_selected = state.sub_tab == tab;
                let (clicked, rect) = connected_sub_tab(ui, palette, tab.label(lang), is_selected, 100.0);
                if clicked {
                    state.sub_tab = tab;
                }
                if is_selected {
                    selected_tab_rect = rect;
                }
            }
        });

        let panel_resp = connected_tab_panel_frame(palette).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = orig_item_spacing_y;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(ui.available_width());
                match state.sub_tab {
                    SettingsSubTab::General => {
                        let mut pending_lang = config.language;
                        let (options, clipboard_monitor) =
                            split_active_options(config, state.editing_preset_name.as_deref());
                        render_general_tab(
                            ui,
                            palette,
                            lang,
                            &mut pending_lang,
                            options,
                            clipboard_monitor,
                            &mut actions,
                        );
                        config.language = pending_lang;
                    }
                    SettingsSubTab::Media => {
                        let (options, _) = split_active_options(config, state.editing_preset_name.as_deref());
                        render_media_tab(ui, palette, lang, options);
                    }
                    SettingsSubTab::Network => {
                        let (options, _) = split_active_options(config, state.editing_preset_name.as_deref());
                        render_network_tab(ui, palette, lang, options);
                    }
                    SettingsSubTab::PlaylistAndAdvanced => {
                        render_playlist_and_advanced_tab(ui, palette, state, config, is_dirty, &mut actions);
                    }
                }
            });
        });

        paint_connected_tab_bridge(ui, palette, selected_tab_rect, panel_resp.response.rect);
    });

    if let Some(target) = state.pending_switch_preset.clone() {
        let default_lbl = tr(
            lang,
            "通用默认配置",
            "通用預設設定",
            "Global Default",
            "共通既定設定",
            "공통 기본 설정",
        );
        let current_label = state.editing_preset_name.as_deref().unwrap_or(default_lbl);
        let target_label = target.as_deref().unwrap_or(default_lbl);
        let prompt_text = match lang {
            AppLanguage::ZhCn => format!("当前「{current_label}」有未保存的修改，切换到「{target_label}」前请先处理："),
            AppLanguage::ZhTw => format!("目前「{current_label}」有未儲存的變更，切換到「{target_label}」前請先處理："),
            AppLanguage::En => format!(
                "Unsaved changes in \"{current_label}\". Choose an action before switching to \"{target_label}\":"
            ),
            AppLanguage::Ja => format!(
                "「{current_label}」に未保存の変更があります。「{target_label}」へ切り替える前に操作を選択してください："
            ),
            AppLanguage::Ko => format!(
                "\"{current_label}\"에 저장되지 않은 변경 사항이 있습니다. \"{target_label}\"로 전환하기 전에 작업을 선택하세요:"
            ),
        };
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
                            RichText::new(tr(
                                lang,
                                "切换模板确认",
                                "切換範本確認",
                                "Confirm Preset Switch",
                                "プリセット切替の確認",
                                "프리셋 전환 확인",
                            ))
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
                            if primary_button(
                                ui,
                                palette,
                                tr(
                                    lang,
                                    "保存并切换",
                                    "儲存並切換",
                                    "Save & Switch",
                                    "保存して切替",
                                    "저장 후 전환",
                                ),
                            )
                            .clicked()
                            {
                                let saved_toast = match (state.editing_preset_name.as_deref(), lang) {
                                    (Some(name), AppLanguage::ZhCn) => format!("模板「{name}」配置已保存到本地"),
                                    (Some(name), AppLanguage::ZhTw) => format!("範本「{name}」設定已儲存到本機"),
                                    (Some(name), AppLanguage::En) => format!("Preset \"{name}\" saved."),
                                    (Some(name), AppLanguage::Ja) => format!("プリセット「{name}」を保存しました"),
                                    (Some(name), AppLanguage::Ko) => format!("프리셋 \"{name}\"을(를) 저장했습니다."),
                                    (None, AppLanguage::ZhCn) => "「通用默认配置」已保存到本地".to_string(),
                                    (None, AppLanguage::ZhTw) => "「通用預設設定」已儲存到本機".to_string(),
                                    (None, AppLanguage::En) => "Global Default saved.".to_string(),
                                    (None, AppLanguage::Ja) => "「共通既定設定」を保存しました".to_string(),
                                    (None, AppLanguage::Ko) => "\"공통 기본 설정\"을 저장했습니다.".to_string(),
                                };
                                state.busy = true;
                                actions.push(SettingsAction::SaveGlobalConfig);
                                actions.push(SettingsAction::ShowToast(saved_toast));
                                state.editing_preset_name = target.clone();
                                state.pending_switch_preset = None;
                            }
                            if danger_button(
                                ui,
                                palette,
                                tr(
                                    lang,
                                    "放弃修改并切换",
                                    "放棄變更並切換",
                                    "Discard & Switch",
                                    "破棄して切替",
                                    "변경 취소 후 전환",
                                ),
                            )
                            .clicked()
                            {
                                state.busy = true;
                                actions.push(SettingsAction::DiscardChanges);
                                state.editing_preset_name = target.clone();
                                state.pending_switch_preset = None;
                            }
                            if secondary_button(ui, palette, tr(lang, "取消", "取消", "Cancel", "キャンセル", "취소"))
                                .clicked()
                            {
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
            let prompt_text = match (is_editing, lang) {
                (true, AppLanguage::ZhCn) => format!(
                    "确认删除当前正在编辑的模板「{preset_name}」吗？删除后将无法恢复，并自动切回「通用默认配置」。"
                ),
                (true, AppLanguage::ZhTw) => format!(
                    "確定刪除目前正在編輯的範本「{preset_name}」嗎？刪除後將無法復原，並自動切回「通用預設設定」。"
                ),
                (true, AppLanguage::En) => format!(
                    "Delete preset \"{preset_name}\" currently being edited? This cannot be undone and will switch back to Global Default."
                ),
                (true, AppLanguage::Ja) => format!(
                    "現在編集中のプリセット「{preset_name}」を削除しますか？元に戻せず、「共通既定設定」に戻ります。"
                ),
                (true, AppLanguage::Ko) => format!(
                    "현재 편집 중인 프리셋 \"{preset_name}\"을(를) 삭제하시겠습니까? 되돌릴 수 없으며 공통 기본 설정으로 돌아갑니다."
                ),
                (false, AppLanguage::ZhCn) => format!("确认删除模板「{preset_name}」吗？删除后将无法恢复。"),
                (false, AppLanguage::ZhTw) => format!("確定刪除範本「{preset_name}」嗎？刪除後將無法復原。"),
                (false, AppLanguage::En) => format!("Delete preset \"{preset_name}\"? This cannot be undone."),
                (false, AppLanguage::Ja) => {
                    format!("プリセット「{preset_name}」を削除しますか？この操作は元に戻せません。")
                }
                (false, AppLanguage::Ko) => {
                    format!("프리셋 \"{preset_name}\"을(를) 삭제하시겠습니까? 이 작업은 되돌릴 수 없습니다.")
                }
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
                                        RichText::new(tr(
                                            lang,
                                            "删除模板确认",
                                            "刪除範本確認",
                                            "Confirm Preset Deletion",
                                            "プリセット削除の確認",
                                            "프리셋 삭제 확인",
                                        ))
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
                                            RichText::new(tr(
                                                lang,
                                                "确认删除",
                                                "確認刪除",
                                                "Delete",
                                                "削除する",
                                                "삭제",
                                            ))
                                            .strong()
                                            .color(egui::Color32::WHITE),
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

                                        if secondary_button(
                                            ui,
                                            palette,
                                            tr(lang, "取消", "取消", "Cancel", "キャンセル", "취소"),
                                        )
                                        .clicked()
                                        {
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
    lang: AppLanguage,
    selected_lang: &mut AppLanguage,
    options: &mut DownloadOptions,
    clipboard_monitor: &mut bool,
    actions: &mut Vec<SettingsAction>,
) {
    // Section 0: 界面语言 (全局)
    card_heading(
        ui,
        palette,
        tr(
            lang,
            "界面语言",
            "介面語言",
            "Interface Language",
            "表示言語",
            "표시 언어",
        ),
    );
    egui::ComboBox::from_id_salt("app_language_combo")
        .selected_text(selected_lang.native_label())
        .show_ui(ui, |ui| {
            for candidate in AppLanguage::ALL {
                ui.selectable_value(selected_lang, candidate, candidate.native_label());
            }
        });
    section_divider(ui);

    // Section 1: 文件保存与命名模板 (-P / -o)
    card_heading(
        ui,
        palette,
        tr(
            lang,
            "文件保存与命名模板",
            "檔案儲存與命名範本",
            "Output Directory & Filename Template",
            "保存先とファイル名テンプレート",
            "저장 위치 및 파일 이름 템플릿",
        ),
    );

    field_label(
        ui,
        palette,
        tr(
            lang,
            "保存目录(-P)",
            "儲存目錄 (-P)",
            "Save Directory (-P)",
            "保存先フォルダ (-P)",
            "저장 폴더 (-P)",
        ),
    );
    let avail_w = ui.available_width();
    if avail_w >= 380.0 {
        ui.allocate_ui_with_layout(
            egui::vec2(avail_w, ROW_HEIGHT),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                if secondary_button(ui, palette, tr(lang, "打开", "開啟", "Open", "開く", "열기")).clicked() {
                    actions.push(SettingsAction::OpenDirectory(options.save_dir.clone()));
                }
                if secondary_button(
                    ui,
                    palette,
                    tr(lang, "浏览...", "瀏覽...", "Browse...", "参照...", "찾아보기..."),
                )
                .clicked()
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
            if secondary_button(
                ui,
                palette,
                tr(lang, "浏览...", "瀏覽...", "Browse...", "参照...", "찾아보기..."),
            )
            .clicked()
                && let Some(picked) = rfd::FileDialog::new().pick_folder()
            {
                options.save_dir = picked;
            }
            if secondary_button(ui, palette, tr(lang, "打开", "開啟", "Open", "開く", "열기")).clicked() {
                actions.push(SettingsAction::OpenDirectory(options.save_dir.clone()));
            }
        });
    }

    ui.add_space(8.0);
    field_label(
        ui,
        palette,
        tr(
            lang,
            "文件名模板 (-o)",
            "檔名範本 (-o)",
            "Filename Template (-o)",
            "ファイル名テンプレート (-o)",
            "파일 이름 템플릿 (-o)",
        ),
    );
    let tpl_w = ui.available_width();
    styled_text_edit(ui, &mut options.output_template, tpl_w, "");

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (idx, (_zh_label, tpl)) in OUTPUT_TEMPLATE_PRESETS.iter().enumerate() {
            let label = output_template_label(idx, lang);
            let is_active = options.output_template == *tpl;
            let btn = if is_active {
                egui::Button::new(RichText::new(label).size(11.0).strong().color(palette.accent))
                    .fill(palette.accent_soft)
                    .stroke(Stroke::new(1.0_f32, palette.accent))
                    .corner_radius(CornerRadius::same(6))
            } else {
                egui::Button::new(RichText::new(label).size(11.0)).corner_radius(CornerRadius::same(6))
            };
            if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                options.output_template = (*tpl).to_string();
            }
        }
    });

    ui.add_space(6.0);
    ui.label(
        RichText::new(tr(
            lang,
            "插入变量",
            "插入變數",
            "Insert Variable",
            "変数を挿入",
            "변수 삽입",
        ))
        .size(11.5)
        .color(palette.text_muted),
    );
    ui.horizontal_wrapped(|ui| {
        for (var, _zh_desc) in TEMPLATE_VARIABLES {
            let desc = template_variable_label(var, lang);
            if ui
                .add(
                    egui::Button::new(RichText::new(desc).size(11.0).color(palette.accent))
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
    section_divider(ui);

    // Section 2: 文件冲突与自动化行为
    card_heading(
        ui,
        palette,
        tr(
            lang,
            "文件冲突与自动化行为",
            "檔案衝突與自動化行為",
            "File Conflicts & Automation",
            "ファイル重複と自動化",
            "파일 충돌 및 자동화",
        ),
    );

    field_label(
        ui,
        palette,
        tr(
            lang,
            "同名覆盖策略",
            "同名覆寫原則",
            "Overwrite Policy",
            "上書きポリシー",
            "덮어쓰기 정책",
        ),
    );
    egui::ComboBox::from_id_salt("overwrite_mode_combo")
        .selected_text(options.overwrite_mode.label(lang))
        .show_ui(ui, |ui| {
            for mode in OverwriteMode::ALL {
                ui.selectable_value(&mut options.overwrite_mode, mode, mode.label(lang));
            }
        });

    ui.add_space(8.0);
    square_checkbox(
        ui,
        &mut options.windows_filenames,
        tr(
            lang,
            "强制兼容 Windows 安全文件名 (--windows-filenames)",
            "強制相容 Windows 安全檔名 (--windows-filenames)",
            "Enforce Windows-safe filenames (--windows-filenames)",
            "Windows 互換の安全なファイル名を強制 (--windows-filenames)",
            "Windows 호환 안전 파일명 강제 (--windows-filenames)",
        ),
    );
    square_checkbox(
        ui,
        clipboard_monitor,
        tr(
            lang,
            "剪贴板链接自动监听（自动捕获媒体链接并解析）",
            "剪貼簿連結自動監聽（自動擷取媒體連結並解析）",
            "Auto-monitor clipboard for media URLs",
            "クリップボードのメディア URL を自動監視・解析",
            "클립보드 미디어 URL 자동 감지 및 분석",
        ),
    );
}

fn render_sub_langs_combo(ui: &mut egui::Ui, lang: AppLanguage, options: &mut DownloadOptions, width: f32) {
    let any_sub_enabled = options.write_subs || options.write_auto_subs || options.embed_subs;
    ui.add_enabled_ui(any_sub_enabled, |ui| {
        let summary = format_sub_langs_summary(&options.sub_langs, lang);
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
                for (codes_csv, _zh_label) in SUBTITLE_LANGUAGE_OPTIONS {
                    let label = subtitle_language_label(codes_csv, lang);
                    let codes: Vec<&str> = codes_csv.split(',').collect();
                    let mut checked = codes.iter().any(|c| tokens.iter().any(|t| t == c));
                    if square_checkbox(ui, &mut checked, label).changed() {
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

fn render_sponsorblock_mode_field(
    ui: &mut egui::Ui,
    palette: Palette,
    lang: AppLanguage,
    options: &mut DownloadOptions,
    col_w: f32,
) {
    field_label(
        ui,
        palette,
        tr(
            lang,
            "SponsorBlock 模式",
            "SponsorBlock 模式",
            "SponsorBlock Mode",
            "SponsorBlock モード",
            "SponsorBlock 모드",
        ),
    );
    egui::ComboBox::from_id_salt("sb_mode_combo")
        .selected_text(options.sponsorblock_mode.label(lang))
        .width(col_w.min(260.0))
        .show_ui(ui, |ui| {
            for mode in SponsorBlockMode::ALL {
                ui.selectable_value(&mut options.sponsorblock_mode, mode, mode.label(lang));
            }
        });
}

fn render_download_sections_field(
    ui: &mut egui::Ui,
    palette: Palette,
    lang: AppLanguage,
    options: &mut DownloadOptions,
    col_w: f32,
) {
    field_label(
        ui,
        palette,
        tr(
            lang,
            "时间段裁剪 (--download-sections)",
            "時間區段裁剪 (--download-sections)",
            "Time Range (--download-sections)",
            "区間切り出し (--download-sections)",
            "구간 자르기 (--download-sections)",
        ),
    );
    styled_text_edit(
        ui,
        &mut options.download_sections,
        col_w,
        tr(
            lang,
            "如 00:01:15-00:03:40",
            "如 00:01:15-00:03:40",
            "e.g. 00:01:15-00:03:40",
            "例: 00:01:15-00:03:40",
            "예: 00:01:15-00:03:40",
        ),
    );
}

fn render_media_tab(ui: &mut egui::Ui, palette: Palette, lang: AppLanguage, options: &mut DownloadOptions) {
    // Section 1: 默认画质与流选择 (-f)
    card_heading(
        ui,
        palette,
        tr(
            lang,
            "默认画质与流选择",
            "預設畫質與串流選擇",
            "Default Quality & Stream (-f)",
            "既定画質とストリーム選択",
            "기본 화질 및 스트림 선택",
        ),
    );

    field_label(
        ui,
        palette,
        tr(
            lang,
            "默认画质与格式(-f)",
            "預設畫質與格式 (-f)",
            "Default Quality & Format (-f)",
            "既定の画質・形式 (-f)",
            "기본 화질 및 형식 (-f)",
        ),
    );
    egui::ComboBox::from_id_salt("settings_quality_preset_combo")
        .selected_text(options.quality_preset.label(lang))
        .show_ui(ui, |ui| {
            for preset in QualityPreset::ALL {
                let selected = options.quality_preset == preset;
                if ui.selectable_label(selected, preset.label(lang)).clicked() {
                    options.apply_preset(preset);
                }
            }
        });

    ui.add_space(8.0);
    field_label(
        ui,
        palette,
        tr(
            lang,
            "自定义 -f 表达式",
            "自訂 -f 運算式",
            "Custom -f Expression",
            "カスタム -f 式",
            "사용자 지정 -f 식",
        ),
    );
    let expr_w = ui.available_width();
    if styled_text_edit(
        ui,
        &mut options.custom_format_expr,
        expr_w,
        tr(
            lang,
            "留空则使用上方预设，如 bv*[height<=1440]+ba",
            "留空則使用上方預設，如 bv*[height<=1440]+ba",
            "Leave empty to use preset above, e.g. bv*[height<=1440]+ba",
            "空欄時は上のプリセットを使用 (例: bv*[height<=1440]+ba)",
            "비워 두면 위 프리셋 사용 (예: bv*[height<=1440]+ba)",
        ),
    )
    .changed()
        && !options.custom_format_expr.trim().is_empty()
    {
        options.quality_preset = QualityPreset::CustomFormat;
    }
    section_divider(ui);

    // Section 2: 字幕、封面、元数据与时间切片
    card_heading(
        ui,
        palette,
        tr(
            lang,
            "字幕、封面、元数据与时间切片",
            "字幕、封面、中繼資料與時間切片",
            "Subtitles, Thumbnails, Metadata & Clips",
            "字幕・サムネイル・メタデータ・区間",
            "자막, 썸네일, 메타데이터 및 구간",
        ),
    );

    ui.horizontal_wrapped(|ui| {
        square_checkbox(
            ui,
            &mut options.write_subs,
            tr(lang, "下载人工字幕 (--write-subs)", "下載人工字幕 (--write-subs)", "Download Subtitles (--write-subs)", "手動字幕を保存 (--write-subs)", "수동 자막 저장 (--write-subs)"),
        );
        square_checkbox(
            ui,
            &mut options.write_auto_subs,
            tr(lang, "下载自动字幕 (--write-auto-subs)", "下載自動字幕 (--write-auto-subs)", "Download Auto-Subs (--write-auto-subs)", "自動字幕を保存 (--write-auto-subs)", "자동 자막 저장 (--write-auto-subs)"),
        );
        square_checkbox(
            ui,
            &mut options.embed_subs,
            tr(lang, "内嵌字幕到容器 (--embed-subs)", "內嵌字幕到容器 (--embed-subs)", "Embed Subtitles (--embed-subs)", "字幕を埋め込む (--embed-subs)", "자막 삽입 (--embed-subs)"),
        )
        .on_hover_text(tr(
            lang,
            "单独勾选时仅内嵌人工字幕并在完成后删除临时字幕文件；若视频只有自动字幕，需同时勾选「下载自动字幕」。",
            "單獨勾選時僅內嵌人工字幕並在完成後刪除暫存字幕檔；若影片僅有自動字幕，需同時勾選「下載自動字幕」。",
            "Embeds manual subtitles and cleans up temp files; if only auto-captions exist, also enable Download Auto-Subs.",
            "単独では手動字幕のみを埋め込み一時ファイルを削除します。自動字幕のみの場合は「自動字幕を保存」も有効にしてください。",
            "단독 선택 시 수동 자막만 삽입 후 임시 파일을 삭제합니다. 자동 자막만 있는 경우 '자동 자막 저장'도 함께 선택하세요.",
        ));
    });

    ui.add_space(6.0);
    let avail_w = ui.available_width();
    let sub_langs_lbl = tr(lang, "字幕语言", "字幕語言", "Subtitle Langs", "字幕言語", "자막 언어");
    let sub_fmt_lbl = tr(lang, "字幕格式", "字幕格式", "Format", "字幕形式", "자막 형식");
    if avail_w >= 460.0 {
        let langs_w = (avail_w * 0.48).clamp(180.0, 280.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = ROW_HEIGHT;
            field_label(ui, palette, sub_langs_lbl);
            render_sub_langs_combo(ui, lang, options, langs_w);
            ui.add_space(8.0);
            field_label(ui, palette, sub_fmt_lbl);
            render_sub_format_combo(ui, options, 90.0);
        });
    } else {
        field_label(ui, palette, sub_langs_lbl);
        render_sub_langs_combo(ui, lang, options, avail_w);
        ui.add_space(6.0);
        field_label(ui, palette, sub_fmt_lbl);
        render_sub_format_combo(ui, options, 120.0);
    }

    ui.add_space(8.0);
    let embed_hint = tr(
        lang,
        "开启后下载完成时将调用 ffmpeg 写入文件，超大视频会增加后处理耗时",
        "開啟後下載完成時將呼叫 ffmpeg 寫入檔案，超大影片會增加後處理耗時",
        "Uses ffmpeg after download; large videos may take longer to post-process.",
        "有効にすると完了時に ffmpeg で書き込みます（大容量動画は後処理に時間がかかります）。",
        "활성화하면 다운로드 완료 시 ffmpeg로 파일에 기록합니다 (대용량 동영상은 시간이 더 걸릴 수 있음).",
    );
    ui.horizontal_wrapped(|ui| {
        square_checkbox(
            ui,
            &mut options.embed_thumbnail,
            tr(
                lang,
                "内嵌封面 (--embed-thumbnail)",
                "內嵌封面 (--embed-thumbnail)",
                "Embed Thumbnail (--embed-thumbnail)",
                "サムネイル埋め込み (--embed-thumbnail)",
                "썸네일 삽입 (--embed-thumbnail)",
            ),
        )
        .on_hover_text(embed_hint);
        square_checkbox(
            ui,
            &mut options.write_thumbnail,
            tr(
                lang,
                "另存封面图 (--write-thumbnail)",
                "另存封面圖 (--write-thumbnail)",
                "Save Thumbnail (--write-thumbnail)",
                "サムネイルを別保存 (--write-thumbnail)",
                "썸네일 별도 저장 (--write-thumbnail)",
            ),
        );
        square_checkbox(
            ui,
            &mut options.embed_metadata,
            tr(
                lang,
                "写入元数据 (--embed-metadata)",
                "寫入中繼資料 (--embed-metadata)",
                "Embed Metadata (--embed-metadata)",
                "メタデータ埋め込み (--embed-metadata)",
                "메타데이터 삽입 (--embed-metadata)",
            ),
        )
        .on_hover_text(embed_hint);
        square_checkbox(
            ui,
            &mut options.embed_chapters,
            tr(
                lang,
                "写入章节信息 (--embed-chapters)",
                "寫入章節資訊 (--embed-chapters)",
                "Embed Chapters (--embed-chapters)",
                "チャプター埋め込み (--embed-chapters)",
                "챕터 정보 삽입 (--embed-chapters)",
            ),
        )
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
                render_sponsorblock_mode_field(ui, palette, lang, options, col_w);
            });

            ui.add_space(COL_GAP);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = orig_spacing_x;
                ui.set_width(col_w);
                render_download_sections_field(ui, palette, lang, options, col_w);
            });
        });
    } else {
        render_sponsorblock_mode_field(ui, palette, lang, options, section_w);
        ui.add_space(8.0);
        render_download_sections_field(ui, palette, lang, options, section_w);
    }

    if options.sponsorblock_mode != SponsorBlockMode::Off {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for key in [
                "sponsor",
                "selfpromo",
                "interaction",
                "intro",
                "outro",
                "preview",
                "music_offtopic",
                "filler",
            ] {
                let label = sponsorblock_category_label(key, lang);
                let mut enabled = options.sponsorblock_categories.iter().any(|c| c == key);
                if square_checkbox(ui, &mut enabled, label).changed() {
                    if enabled {
                        if !options.sponsorblock_categories.iter().any(|c| c == key) {
                            options.sponsorblock_categories.push(key.to_string());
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
            tr(
                lang,
                "按章节拆分为独立文件 (--split-chapters)",
                "依章節拆分為獨立檔案 (--split-chapters)",
                "Split by Chapters (--split-chapters)",
                "チャプターごとに分割 (--split-chapters)",
                "챕터별로 분할 저장 (--split-chapters)",
            ),
        );
        square_checkbox(
            ui,
            &mut options.force_keyframes_at_cuts,
            tr(
                lang,
                "裁剪点强制关键帧 (--force-keyframes-at-cuts)",
                "裁剪點強制關鍵影格 (--force-keyframes-at-cuts)",
                "Force Keyframes at Cuts (--force-keyframes-at-cuts)",
                "カット点にキーフレーム強制 (--force-keyframes-at-cuts)",
                "자르기 지점에 키프레임 강제 (--force-keyframes-at-cuts)",
            ),
        );
    });
}

fn render_network_tab(ui: &mut egui::Ui, palette: Palette, lang: AppLanguage, options: &mut DownloadOptions) {
    // Section 1: 账号与登录态鉴权
    card_heading(
        ui,
        palette,
        tr(
            lang,
            "账号与登录态鉴权",
            "帳號與登入驗證",
            "Account & Authentication",
            "アカウント・認証",
            "계정 및 인증",
        ),
    );

    field_label(
        ui,
        palette,
        tr(
            lang,
            "浏览器 Cookie (--cookies-from-browser)",
            "瀏覽器 Cookie (--cookies-from-browser)",
            "Browser Cookies (--cookies-from-browser)",
            "ブラウザ Cookie (--cookies-from-browser)",
            "브라우저 쿠키 (--cookies-from-browser)",
        ),
    );
    egui::ComboBox::from_id_salt("cookie_browser_combo")
        .selected_text(options.cookie_browser.label(lang))
        .show_ui(ui, |ui| {
            for b in CookieBrowser::ALL {
                ui.selectable_value(&mut options.cookie_browser, b, b.label(lang));
            }
        });

    ui.add_space(8.0);
    field_label(
        ui,
        palette,
        tr(
            lang,
            "Cookie 文件 (--cookies)",
            "Cookie 檔案 (--cookies)",
            "Cookies File (--cookies)",
            "Cookie ファイル (--cookies)",
            "쿠키 파일 (--cookies)",
        ),
    );
    let cookie_hint = tr(
        lang,
        "可选 cookies.txt 路径",
        "可選 cookies.txt 路徑",
        "Optional cookies.txt path",
        "任意の cookies.txt パス",
        "선택 사항: cookies.txt 경로",
    );
    let choose_file_lbl = tr(
        lang,
        "选择文件...",
        "選擇檔案...",
        "Select File...",
        "ファイル選択...",
        "파일 선택...",
    );
    let avail_w = ui.available_width();
    if avail_w >= 360.0 {
        ui.allocate_ui_with_layout(
            egui::vec2(avail_w, ROW_HEIGHT),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                if secondary_button(ui, palette, choose_file_lbl).clicked()
                    && let Some(file) = rfd::FileDialog::new().add_filter("Cookies", &["txt"]).pick_file()
                {
                    options.cookies_file = file.to_string_lossy().to_string();
                }
                let input_w = ui.available_width().max(120.0);
                styled_text_edit(ui, &mut options.cookies_file, input_w, cookie_hint);
            },
        );
    } else {
        styled_text_edit(ui, &mut options.cookies_file, avail_w, cookie_hint);
        ui.add_space(4.0);
        if secondary_button(ui, palette, choose_file_lbl).clicked()
            && let Some(file) = rfd::FileDialog::new().add_filter("Cookies", &["txt"]).pick_file()
        {
            options.cookies_file = file.to_string_lossy().to_string();
        }
    }

    ui.add_space(6.0);
    ui.add(
        egui::Label::new(
            RichText::new(tr(
                lang,
                "若同时设置，优先使用指定的 Cookie 文件",
                "若同時設定，優先使用指定的 Cookie 檔案",
                "If both are set, the specified cookies file takes priority.",
                "両方指定した場合、Cookie ファイルが優先されます。",
                "둘 다 설정된 경우 지정한 쿠키 파일이 우선 적용됩니다.",
            ))
            .size(11.5)
            .color(palette.text_muted),
        )
        .wrap(),
    );
    section_divider(ui);

    // Section 2: 代理与传输控制
    card_heading(
        ui,
        palette,
        tr(
            lang,
            "代理与传输控制",
            "代理與傳輸控制",
            "Proxy & Transfer Control",
            "プロキシと転送制御",
            "프록시 및 전송 제어",
        ),
    );

    field_label(
        ui,
        palette,
        tr(
            lang,
            "网络代理 (--proxy)",
            "網路代理 (--proxy)",
            "Network Proxy (--proxy)",
            "プロキシ (--proxy)",
            "네트워크 프록시 (--proxy)",
        ),
    );
    let proxy_w = ui.available_width();
    styled_text_edit(
        ui,
        &mut options.proxy,
        proxy_w,
        tr(
            lang,
            "http://127.0.0.1:7890 或 socks5://...",
            "http://127.0.0.1:7890 或 socks5://...",
            "http://127.0.0.1:7890 or socks5://...",
            "http://127.0.0.1:7890 または socks5://...",
            "http://127.0.0.1:7890 또는 socks5://...",
        ),
    );

    let frag_lbl = tr(
        lang,
        "分片并发线程 (-N)",
        "分片並行執行緒 (-N)",
        "Concurrent Fragments (-N)",
        "同時フラグメント数 (-N)",
        "동시 조각 수 (-N)",
    );
    let rate_lbl = tr(
        lang,
        "下载限速 (-r)",
        "下載限速 (-r)",
        "Rate Limit (-r)",
        "速度制限 (-r)",
        "속도 제한 (-r)",
    );
    let rate_hint = tr(
        lang,
        "如 10M，留空不限速",
        "如 10M，留空不限速",
        "e.g. 10M, empty = unlimited",
        "例: 10M（空欄で無制限）",
        "예: 10M (비우면 무제한)",
    );
    let retry_lbl = tr(
        lang,
        "失败重试次数 (-R)",
        "失敗重試次數 (-R)",
        "Retries (-R)",
        "リトライ回数 (-R)",
        "재시도 횟수 (-R)",
    );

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
                field_label(ui, palette, frag_lbl);
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                    styled_slider(ui, palette, &mut options.concurrent_fragments, 1..=16);
                });
            });

            ui.add_space(COL_GAP);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = orig_spacing_x;
                ui.set_width(col_w);
                field_label(ui, palette, rate_lbl);
                styled_text_edit(ui, &mut options.rate_limit, col_w, rate_hint);
            });

            ui.add_space(COL_GAP);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = orig_spacing_x;
                ui.set_width(col_w);
                field_label(ui, palette, retry_lbl);
                styled_text_edit(ui, &mut options.retries, col_w, "10");
            });
        });
    } else {
        field_label(ui, palette, frag_lbl);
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
                    field_label(ui, palette, rate_lbl);
                    styled_text_edit(ui, &mut options.rate_limit, col_w, rate_hint);
                });

                ui.add_space(COL_GAP);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = orig_spacing_x;
                    ui.set_width(col_w);
                    field_label(ui, palette, retry_lbl);
                    styled_text_edit(ui, &mut options.retries, col_w, "10");
                });
            });
        } else {
            field_label(ui, palette, rate_lbl);
            styled_text_edit(ui, &mut options.rate_limit, row_w, rate_hint);
            ui.add_space(8.0);
            field_label(ui, palette, retry_lbl);
            styled_text_edit(ui, &mut options.retries, row_w, "10");
        }
    }
}

fn render_playlist_mode_field(
    ui: &mut egui::Ui,
    palette: Palette,
    lang: AppLanguage,
    options: &mut DownloadOptions,
    col_w: f32,
) {
    field_label(
        ui,
        palette,
        tr(
            lang,
            "播放列表模式",
            "播放清單模式",
            "Playlist Mode",
            "プレイリスト動作",
            "재생목록 모드",
        ),
    );
    egui::ComboBox::from_id_salt("playlist_mode_combo")
        .selected_text(options.playlist_mode.label(lang))
        .width(col_w)
        .show_ui(ui, |ui| {
            for pm in PlaylistMode::ALL {
                ui.selectable_value(&mut options.playlist_mode, pm, pm.label(lang));
            }
        });
}

fn render_playlist_end_field(
    ui: &mut egui::Ui,
    palette: Palette,
    lang: AppLanguage,
    options: &mut DownloadOptions,
    col_w: f32,
) {
    field_label(
        ui,
        palette,
        tr(
            lang,
            "最大下载条目 (--playlist-end)",
            "最大下載項目 (--playlist-end)",
            "Max Items (--playlist-end)",
            "最大件数 (--playlist-end)",
            "최대 항목 수 (--playlist-end)",
        ),
    );
    styled_text_edit(ui, &mut options.playlist_end, col_w, "25");
}

fn render_playlist_items_field(
    ui: &mut egui::Ui,
    palette: Palette,
    lang: AppLanguage,
    options: &mut DownloadOptions,
    col_w: f32,
) {
    field_label(
        ui,
        palette,
        tr(
            lang,
            "指定条目范围 (--playlist-items)",
            "指定項目範圍 (--playlist-items)",
            "Item Range (--playlist-items)",
            "対象範囲 (--playlist-items)",
            "항목 범위 (--playlist-items)",
        ),
    );
    styled_text_edit(
        ui,
        &mut options.playlist_items,
        col_w,
        tr(
            lang,
            "如 1-5,8,10",
            "如 1-5,8,10",
            "e.g. 1-5,8,10",
            "例: 1-5,8,10",
            "예: 1-5,8,10",
        ),
    );
}

fn render_playlist_and_advanced_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut SettingsTabState,
    config: &mut AppConfig,
    is_dirty: bool,
    actions: &mut Vec<SettingsAction>,
) {
    let lang = crate::ui::theme::ui_language(ui.ctx());
    // Section 1: 播放列表控制
    card_heading(
        ui,
        palette,
        tr(
            lang,
            "播放列表控制",
            "播放清單控制",
            "Playlist Control",
            "プレイリスト制御",
            "재생목록 제어",
        ),
    );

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
                render_playlist_mode_field(ui, palette, lang, options, col_w);
            });

            ui.add_space(COL_GAP);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = orig_spacing_x;
                ui.set_width(col_w);
                render_playlist_end_field(ui, palette, lang, options, col_w);
            });

            ui.add_space(COL_GAP);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = orig_spacing_x;
                ui.set_width(col_w);
                render_playlist_items_field(ui, palette, lang, options, col_w);
            });
        });
    } else {
        render_playlist_mode_field(ui, palette, lang, options, row_w.min(300.0));
        ui.add_space(8.0);
        render_playlist_end_field(ui, palette, lang, options, row_w);
        ui.add_space(8.0);
        render_playlist_items_field(ui, palette, lang, options, row_w);
    }
    section_divider(ui);

    // Section 2: 原生命令行参数与场景模板
    card_heading(
        ui,
        palette,
        tr(
            lang,
            "原生命令行参数与场景模板",
            "原生命令列參數與場景範本",
            "Extra CLI Args & Presets",
            "追加 CLI 引数とプリセット",
            "추가 CLI 인수 및 프리셋",
        ),
    );

    {
        let (options, _) = split_active_options(config, state.editing_preset_name.as_deref());
        field_label(
            ui,
            palette,
            tr(
                lang,
                "附加原生参数",
                "附加原生參數",
                "Extra Native Arguments",
                "追加オプション引数",
                "추가 기본 인수",
            ),
        );
        let extra_w = ui.available_width();
        styled_text_edit(
            ui,
            &mut options.extra_args,
            extra_w,
            tr(
                lang,
                "例如 --live-from-start --sleep-interval 2",
                "例如 --live-from-start --sleep-interval 2",
                "e.g. --live-from-start --sleep-interval 2",
                "例: --live-from-start --sleep-interval 2",
                "예: --live-from-start --sleep-interval 2",
            ),
        );
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(tr(
                    lang,
                    "附加参数追加在命令行末尾，请勿与已有配置项冲突。高危命令执行与路径重定向参数会被自动过滤。",
                    "附加參數將附加於命令列尾端，請勿與現有設定衝突。高風險命令執行與路徑重新導向參數會自動過濾。",
                    "Appended to the command line; avoid conflicts with options above. Unsafe exec/path redirection flags are filtered automatically.",
                    "コマンド末尾に追加されます（既存設定との競合にご注意ください）。危険な実行・パスリダイレクト引数は自動除外されます。",
                    "명령줄 끝에 추가됩니다. 기존 설정과 충돌하지 않게 주의하세요. 위험한 실행 및 경로 리다이렉션 인수는 자동 필터링됩니다.",
                ))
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
    let lang = crate::ui::theme::ui_language(ui.ctx());
    field_label(
        ui,
        palette,
        tr(
            lang,
            "场景模板库",
            "場景範本庫",
            "Preset Library",
            "プリセット一覧",
            "프리셋 라이브러리",
        ),
    );
    ui.add_space(4.0);

    let can_act = !state.busy;
    let avail_w = ui.available_width();
    let mut trigger_save_preset = false;
    let save_preset_lbl = tr(
        lang,
        "保存当前为模板",
        "儲存為新範本",
        "Save as Preset",
        "プリセットとして保存",
        "프리셋으로 저장",
    );
    let preset_hint = tr(
        lang,
        "输入模板名称（如：B站番剧）",
        "輸入範本名稱（如：動畫）",
        "Enter preset name (e.g. Anime)",
        "プリセット名を入力（例：アニメ）",
        "프리셋 이름 입력 (예: 애니메이션)",
    );
    if avail_w >= 380.0 {
        ui.allocate_ui_with_layout(
            egui::vec2(avail_w, ROW_HEIGHT),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                let can_save_new = can_act && !state.new_preset_name.trim().is_empty();
                if primary_button_enabled(ui, palette, save_preset_lbl, can_save_new).clicked() {
                    trigger_save_preset = true;
                }
                let input_w = ui.available_width().max(140.0);
                styled_text_edit(ui, &mut state.new_preset_name, input_w, preset_hint);
            },
        );
    } else {
        styled_text_edit(ui, &mut state.new_preset_name, avail_w, preset_hint);
        ui.add_space(4.0);
        let can_save_new = can_act && !state.new_preset_name.trim().is_empty();
        if primary_button_enabled(ui, palette, save_preset_lbl, can_save_new).clicked() {
            trigger_save_preset = true;
        }
    }

    let is_reserved_name = |name: &str| {
        matches!(
            name,
            "通用默认配置" | "通用預設設定" | "Global Default" | "共通既定設定" | "공통 기본 설정"
        )
    };
    let reserved_toast = tr(
        lang,
        "「通用默认配置」为系统保留名称，请使用其他模板名",
        "「通用預設設定」為系統保留名稱，請使用其他範本名稱",
        "\"Global Default\" is a reserved name. Please choose another name.",
        "「共通既定設定」は予約名です。別の名前を指定してください。",
        "\"공통 기본 설정\"은 예약된 이름입니다. 다른 이름을 사용하세요.",
    );

    if trigger_save_preset {
        let name = state.new_preset_name.trim().to_string();
        if is_reserved_name(&name) {
            actions.push(SettingsAction::ShowToast(reserved_toast.to_string()));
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

    let default_lbl = tr(
        lang,
        "通用默认配置",
        "通用預設設定",
        "Global Default",
        "共通既定設定",
        "공통 기본 설정",
    );
    let editing_lbl = tr(lang, "编辑中", "編輯中", "Editing", "編集中", "편집 중");
    let edit_lbl = tr(lang, "编辑", "編輯", "Edit", "編集", "편집");

    if !config.saved_presets.is_empty() {
        ui.add_space(8.0);
        preset_row_frame(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                badge(ui, default_lbl, palette.accent, palette.accent_soft);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                    if state.editing_preset_name.is_none() {
                        badge(ui, editing_lbl, palette.success, palette.success.gamma_multiply(0.16));
                    } else if secondary_button_enabled(ui, palette, edit_lbl, can_act).clicked() {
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
                    let resp = styled_text_edit(
                        ui,
                        &mut state.rename_preset_buf,
                        input_w,
                        tr(
                            lang,
                            "输入新模板名",
                            "輸入新範本名稱",
                            "Enter new name",
                            "新しい名前を入力",
                            "새 이름 입력",
                        ),
                    );
                    let enter_pressed = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                        if secondary_button_enabled(
                            ui,
                            palette,
                            tr(lang, "取消", "取消", "Cancel", "キャンセル", "취소"),
                            can_act,
                        )
                        .clicked()
                        {
                            to_cancel_rename = true;
                        }
                        if primary_button_enabled(ui, palette, tr(lang, "确定", "確定", "OK", "確定", "확인"), can_act)
                            .clicked()
                            || (can_act && enter_pressed)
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
                        if danger_button_enabled(
                            ui,
                            palette,
                            tr(lang, "删除", "刪除", "Delete", "削除", "삭제"),
                            can_act,
                        )
                        .clicked()
                        {
                            to_confirm_delete = Some(preset.name.clone());
                        }
                        if secondary_button_enabled(
                            ui,
                            palette,
                            tr(lang, "重命名", "重新命名", "Rename", "名前変更", "이름 변경"),
                            can_act,
                        )
                        .clicked()
                        {
                            to_start_rename = Some((idx, preset.name.clone()));
                        }
                        if is_editing {
                            badge(ui, editing_lbl, palette.success, palette.success.gamma_multiply(0.16));
                        } else if secondary_button_enabled(ui, palette, edit_lbl, can_act).clicked() {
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
            actions.push(SettingsAction::ShowToast(
                tr(
                    lang,
                    "模板名称不能为空",
                    "範本名稱不能為空",
                    "Preset name cannot be empty",
                    "プリセット名は空にできません",
                    "프리셋 이름은 비워 둘 수 없습니다",
                )
                .to_string(),
            ));
        } else if is_reserved_name(&new_name) {
            actions.push(SettingsAction::ShowToast(reserved_toast.to_string()));
        } else if config
            .saved_presets
            .iter()
            .enumerate()
            .any(|(i, p)| i != idx && p.name == new_name)
        {
            actions.push(SettingsAction::ShowToast(match lang {
                AppLanguage::ZhCn => format!("模板「{new_name}」已存在"),
                AppLanguage::ZhTw => format!("範本「{new_name}」已存在"),
                AppLanguage::En => format!("Preset \"{new_name}\" already exists"),
                AppLanguage::Ja => format!("プリセット「{new_name}」は既に存在します"),
                AppLanguage::Ko => format!("프리셋 \"{new_name}\"이(가) 이미 존재합니다"),
            }));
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
            actions.push(SettingsAction::ShowToast(match lang {
                AppLanguage::ZhCn => format!("已重命名模板为: {new_name}"),
                AppLanguage::ZhTw => format!("已重新命名範本為: {new_name}"),
                AppLanguage::En => format!("Renamed preset to: {new_name}"),
                AppLanguage::Ja => format!("プリセット名を変更しました: {new_name}"),
                AppLanguage::Ko => format!("프리셋 이름을 변경했습니다: {new_name}"),
            }));
        }
    }
    if let Some(name) = to_edit {
        request_preset_switch(state, Some(name), is_dirty);
    }
    if let Some(name) = to_confirm_delete {
        request_preset_delete(state, name);
    }
}

fn format_sub_langs_summary(raw: &str, lang: AppLanguage) -> String {
    let tokens: Vec<&str> = raw.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    if tokens.is_empty() {
        return tr(lang, "未选择", "未選擇", "None", "未選択", "선택 안 됨").to_string();
    }

    let mut labels = Vec::new();
    for (codes_csv, _zh_label) in SUBTITLE_LANGUAGE_OPTIONS {
        let codes: Vec<&str> = codes_csv.split(',').collect();
        if codes.iter().any(|c| tokens.contains(c)) {
            labels.push(subtitle_language_label(codes_csv, lang));
        }
    }

    if labels.is_empty() {
        return tr(lang, "未选择", "未選擇", "None", "未選択", "선택 안 됨").to_string();
    }
    let sep = tr(lang, "、", "、", ", ", "・", ", ");
    if labels.len() <= 3 {
        labels.join(sep)
    } else {
        match lang {
            AppLanguage::ZhCn => format!("已选 {} 项 ({}、{}…)", labels.len(), labels[0], labels[1]),
            AppLanguage::ZhTw => format!("已選 {} 項 ({}、{}…)", labels.len(), labels[0], labels[1]),
            AppLanguage::En => format!("{} selected ({}, {}…)", labels.len(), labels[0], labels[1]),
            AppLanguage::Ja => format!("{} 件選択 ({}・{}…)", labels.len(), labels[0], labels[1]),
            AppLanguage::Ko => format!("{}개 선택됨 ({}, {}…)", labels.len(), labels[0], labels[1]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SavedPreset;

    #[test]
    fn formats_subtitle_language_summary_readably() {
        assert_eq!(format_sub_langs_summary("", AppLanguage::ZhCn), "未选择");
        assert_eq!(
            format_sub_langs_summary(
                "zh-Hans(-[A-Za-z0-9_-]{11})?,en(-[A-Za-z0-9_-]{11})?,ja(-[A-Za-z0-9_-]{11})?",
                AppLanguage::ZhCn
            ),
            "简体中文、英文、日文"
        );
        assert_eq!(
            format_sub_langs_summary(
                "zh-Hans(-[A-Za-z0-9_-]{11})?,zh-Hant(-[A-Za-z0-9_-]{11})?,zh-TW(-[A-Za-z0-9_-]{11})?,en(-[A-Za-z0-9_-]{11})?,ja(-[A-Za-z0-9_-]{11})?",
                AppLanguage::ZhCn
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
            language: AppLanguage::ZhCn,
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
            language: AppLanguage::ZhCn,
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
