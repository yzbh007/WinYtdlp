use crate::i18n::{AppLanguage, tr};
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Margin, Pos2, Rect, Sense, Stroke, Vec2, Visuals,
};
use std::collections::VecDeque;
use std::sync::Arc;

/// Color palette supporting both dark ("Cyber Slate") and light ("Mica Day") themes.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg_canvas: Color32,
    pub bg_sidebar: Color32,
    pub bg_card: Color32,
    pub bg_card_elevated: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_fg: Color32,
    pub indigo: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
}

impl Palette {
    pub fn from_dark(dark: bool) -> Self {
        if dark {
            Self {
                dark: true,
                bg_canvas: Color32::from_rgb(13, 17, 25),
                bg_sidebar: Color32::from_rgb(17, 23, 34),
                bg_card: Color32::from_rgb(23, 30, 44),
                bg_card_elevated: Color32::from_rgb(30, 39, 57),
                border: Color32::from_rgb(45, 57, 81),
                accent: Color32::from_rgb(34, 211, 238),
                accent_soft: Color32::from_rgba_unmultiplied(34, 211, 238, 28),
                accent_fg: Color32::from_rgb(8, 17, 26),
                indigo: Color32::from_rgb(129, 140, 248),
                success: Color32::from_rgb(52, 211, 153),
                warning: Color32::from_rgb(251, 191, 36),
                danger: Color32::from_rgb(248, 113, 113),
                text_primary: Color32::from_rgb(238, 244, 252),
                text_secondary: Color32::from_rgb(168, 182, 204),
                text_muted: Color32::from_rgb(113, 128, 153),
            }
        } else {
            Self {
                dark: false,
                bg_canvas: Color32::from_rgb(243, 246, 251),
                bg_sidebar: Color32::from_rgb(234, 239, 247),
                bg_card: Color32::from_rgb(255, 255, 255),
                bg_card_elevated: Color32::from_rgb(246, 249, 253),
                border: Color32::from_rgb(212, 221, 235),
                accent: Color32::from_rgb(2, 132, 199),
                accent_soft: Color32::from_rgba_unmultiplied(2, 132, 199, 24),
                accent_fg: Color32::WHITE,
                indigo: Color32::from_rgb(79, 70, 229),
                success: Color32::from_rgb(5, 150, 105),
                warning: Color32::from_rgb(217, 119, 6),
                danger: Color32::from_rgb(220, 38, 38),
                text_primary: Color32::from_rgb(19, 28, 46),
                text_secondary: Color32::from_rgb(71, 85, 105),
                text_muted: Color32::from_rgb(120, 135, 156),
            }
        }
    }
}

/// Apply theme visuals, spacing, and rounded corners globally.
pub fn apply_theme(ctx: &egui::Context, palette: Palette) {
    ctx.set_theme(if palette.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });

    let mut visuals = if palette.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = palette.bg_canvas;
    visuals.window_fill = palette.bg_card;
    visuals.faint_bg_color = palette.bg_card_elevated;
    visuals.extreme_bg_color = if palette.dark {
        Color32::from_rgb(10, 14, 21)
    } else {
        Color32::from_rgb(237, 242, 249)
    };
    visuals.selection.bg_fill = palette.accent_soft;
    visuals.selection.stroke = Stroke::new(1.2_f32, palette.accent);

    visuals.widgets.noninteractive.bg_fill = palette.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);
    visuals.widgets.noninteractive.expansion = 0.0;

    visuals.widgets.inactive.bg_fill = palette.bg_card_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    visuals.widgets.inactive.expansion = 0.0;

    visuals.widgets.hovered.bg_fill = if palette.dark {
        Color32::from_rgb(39, 50, 72)
    } else {
        Color32::from_rgb(228, 236, 248)
    };
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = palette.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.expansion = 0.0;

    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.slider_trailing_fill = true;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = Vec2::new(10.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 7.0);
    style.spacing.interact_size.y = 30.0;
    ctx.set_global_style(style);
}

const UI_LANGUAGE_KEY: &str = "winytdlp_ui_language";

pub fn set_ui_language(ctx: &egui::Context, lang: AppLanguage) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(UI_LANGUAGE_KEY), lang));
}

pub fn ui_language(ctx: &egui::Context) -> AppLanguage {
    ctx.data(|d| d.get_temp::<AppLanguage>(egui::Id::new(UI_LANGUAGE_KEY)))
        .unwrap_or_default()
}

/// Load Windows system CJK fonts according to the active UI language, plus a cross-CJK fallback
/// and Segoe UI Symbol so mixed Chinese/Japanese/English titles never render missing-glyph boxes.
pub fn install_windows_cjk_fonts(ctx: &egui::Context, lang: AppLanguage) {
    let fonts_dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
        .join("Fonts");

    let mut fonts = FontDefinitions::default();
    let mut loaded_cjk: Vec<String> = Vec::new();
    let mut symbol_font: Option<String> = None;

    let zh_sc_candidates = ["msyh.ttc", "Deng.ttf", "simhei.ttf"];
    let zh_tc_candidates = ["msjh.ttc", "msjhbd.ttc", "mingliu.ttc", "msyh.ttc"];
    let ja_candidates = ["meiryo.ttc", "YuGothM.ttc", "YuGothR.ttc", "msgothic.ttc"];
    let ko_candidates = ["malgun.ttf", "gulim.ttc"];
    let groups: [&[&str]; 3] = match lang {
        AppLanguage::ZhCn => [&zh_sc_candidates, &ja_candidates, &ko_candidates],
        AppLanguage::ZhTw => [&zh_tc_candidates, &ja_candidates, &ko_candidates],
        AppLanguage::Ja => [&ja_candidates, &zh_sc_candidates, &ko_candidates],
        AppLanguage::Ko => [&ko_candidates, &zh_sc_candidates, &ja_candidates],
        AppLanguage::En => [&zh_sc_candidates, &ja_candidates, &ko_candidates],
    };

    for (idx, group) in groups.iter().enumerate() {
        for file in *group {
            if let Ok(bytes) = std::fs::read(fonts_dir.join(file)) {
                let name = format!("win_cjk_{idx}");
                fonts
                    .font_data
                    .insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
                loaded_cjk.push(name);
                break;
            }
        }
    }

    if let Ok(bytes) = std::fs::read(fonts_dir.join("seguisym.ttf")) {
        let name = "win_symbols".to_string();
        fonts
            .font_data
            .insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
        symbol_font = Some(name);
    }

    if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
        if matches!(lang, AppLanguage::ZhCn | AppLanguage::ZhTw) {
            for (pos, cjk) in loaded_cjk.iter().enumerate() {
                prop.insert(pos, cjk.clone());
            }
        } else {
            // Keep egui's default Latin font first for En, Ja, and Ko so ASCII/numbers/backslashes (`\`)
            // render cleanly instead of being mapped to `¥` / `₩` or thin CJK Latin glyphs.
            for cjk in &loaded_cjk {
                prop.push(cjk.clone());
            }
        }
        if let Some(ref sym) = symbol_font {
            prop.push(sym.clone());
        }
    }

    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        for cjk in &loaded_cjk {
            mono.push(cjk.clone());
        }
        if let Some(ref sym) = symbol_font {
            mono.push(sym.clone());
        }
    }

    ctx.set_fonts(fonts);
}

pub fn card_frame(palette: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(16))
}

pub fn elevated_card_frame(palette: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(palette.bg_card_elevated)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
}

/// Folder-style tab button that visually connects to a `connected_tab_panel_frame` below it.
pub fn connected_sub_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    label: &str,
    selected: bool,
    min_width: f32,
) -> (bool, Rect) {
    let corners = CornerRadius {
        nw: 9,
        ne: 9,
        sw: 0,
        se: 0,
    };
    let text_col = if selected {
        palette.accent
    } else {
        palette.text_secondary
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), egui::FontId::proportional(13.5), text_col);
    let desired_size = egui::vec2((galley.size().x + 28.0).max(min_width), 34.0);
    let (rect, resp) = ui.allocate_exact_size(desired_size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    let fill = if selected {
        palette.bg_card
    } else if resp.hovered() {
        palette.bg_card_elevated
    } else {
        palette.bg_sidebar
    };
    let stroke = if selected || resp.hovered() {
        Stroke::new(1.0_f32, palette.border)
    } else {
        Stroke::new(1.0_f32, palette.border.gamma_multiply(0.7))
    };

    let painter = ui.painter();
    painter.rect(rect, corners, fill, stroke, egui::StrokeKind::Inside);

    if selected {
        let bar_rect = Rect::from_min_max(
            egui::pos2(rect.left() + 8.0, rect.top() + 1.0),
            egui::pos2(rect.right() - 8.0, rect.top() + 3.5),
        );
        painter.rect_filled(bar_rect, CornerRadius::same(2), palette.accent);
    }

    let label_col = if selected {
        palette.accent
    } else if resp.hovered() {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    let galley = painter.layout_no_wrap(label.to_string(), egui::FontId::proportional(13.5), label_col);
    let text_pos = egui::pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5 + if selected { 1.0 } else { 0.0 },
    );
    painter.galley(text_pos, galley, label_col);

    (resp.clicked(), rect)
}

/// Unified panel frame paired with `connected_sub_tab` (square top-left corner to align with the tab strip).
pub fn connected_tab_panel_frame(palette: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius {
            nw: 0,
            ne: 12,
            sw: 12,
            se: 12,
        })
        .inner_margin(Margin::same(16))
}

/// Paint over the seam between the selected `connected_sub_tab` and `connected_tab_panel_frame`.
pub fn paint_connected_tab_bridge(ui: &egui::Ui, palette: Palette, selected_tab_rect: Rect, panel_rect: Rect) {
    if !selected_tab_rect.is_positive() {
        return;
    }
    let panel_top = panel_rect.top();
    let bridge = Rect::from_min_max(
        egui::pos2(selected_tab_rect.left() + 1.0, panel_top - 1.5),
        egui::pos2(selected_tab_rect.right() - 1.0, panel_top + 1.5),
    );
    ui.painter().rect_filled(bridge, CornerRadius::ZERO, palette.bg_card);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavIcon {
    Probe,
    Queue,
    Settings,
    Toolbox,
    Moon,
    Sun,
    SidebarCollapse,
    SidebarExpand,
}

/// Paint a crisp 18x18 linear vector icon for sidebar navigation items.
pub fn paint_nav_icon(ui: &mut egui::Ui, icon: NavIcon, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let ppp = ui.ctx().pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let c = egui::pos2(snap(rect.center().x), snap(rect.center().y));
    let stroke = Stroke::new(1.6_f32, color);

    match icon {
        NavIcon::Probe => {
            painter.circle_stroke(c, 7.0, stroke);
            painter.line_segment([egui::pos2(c.x - 3.5, c.y), egui::pos2(c.x + 3.5, c.y)], stroke);
            painter.line_segment([egui::pos2(c.x, c.y - 3.5), egui::pos2(c.x, c.y + 3.5)], stroke);
        }
        NavIcon::Queue => {
            painter.line_segment([egui::pos2(c.x, c.y - 6.5), egui::pos2(c.x, c.y + 2.0)], stroke);
            painter.add(egui::epaint::PathShape::line(
                vec![
                    egui::pos2(c.x - 3.6, c.y - 1.4),
                    egui::pos2(c.x, c.y + 2.2),
                    egui::pos2(c.x + 3.6, c.y - 1.4),
                ],
                stroke,
            ));
            painter.add(egui::epaint::PathShape::line(
                vec![
                    egui::pos2(c.x - 6.0, c.y + 2.5),
                    egui::pos2(c.x - 6.0, c.y + 6.0),
                    egui::pos2(c.x + 6.0, c.y + 6.0),
                    egui::pos2(c.x + 6.0, c.y + 2.5),
                ],
                stroke,
            ));
        }
        NavIcon::Settings => {
            let y1 = snap(c.y - 3.5);
            let y2 = snap(c.y + 3.5);
            let k1x = snap(c.x - 2.5);
            let k2x = snap(c.x + 2.5);
            let kr = 2.2;

            // Top slider: split line around hollow knob
            painter.line_segment([egui::pos2(c.x - 6.5, y1), egui::pos2(k1x - kr, y1)], stroke);
            painter.circle_stroke(egui::pos2(k1x, y1), kr, stroke);
            painter.line_segment([egui::pos2(k1x + kr, y1), egui::pos2(c.x + 6.5, y1)], stroke);

            // Bottom slider: split line around hollow knob
            painter.line_segment([egui::pos2(c.x - 6.5, y2), egui::pos2(k2x - kr, y2)], stroke);
            painter.circle_stroke(egui::pos2(k2x, y2), kr, stroke);
            painter.line_segment([egui::pos2(k2x + kr, y2), egui::pos2(c.x + 6.5, y2)], stroke);
        }
        NavIcon::Toolbox => {
            // Symmetric 8-tooth gear contour + inner circle
            const TEETH: usize = 8;
            let r_outer = 7.2_f32;
            let r_inner = 5.2_f32;
            let half_tooth = 0.17_f32;
            let mut pts = Vec::with_capacity(TEETH * 4);
            for i in 0..TEETH {
                let base = (i as f32) * std::f32::consts::TAU / (TEETH as f32);
                let step = std::f32::consts::TAU / (TEETH as f32);
                let angles_radii = [
                    (base - half_tooth, r_outer),
                    (base + half_tooth, r_outer),
                    (base + step * 0.5 - half_tooth, r_inner),
                    (base + step * 0.5 + half_tooth, r_inner),
                ];
                for (a, r) in angles_radii {
                    pts.push(c + egui::vec2(a.cos() * r, a.sin() * r));
                }
            }
            painter.add(egui::epaint::PathShape::closed_line(pts, stroke));
            painter.circle_stroke(c, 2.3, stroke);
        }
        NavIcon::Moon => {
            // Exact analytical intersection of outer circle (c, r1) and cutout circle (c2, r2)
            let r1 = 6.6_f32;
            let r2 = 5.4_f32;
            let offset = egui::vec2(2.8, -2.8);
            let c2 = c + offset;
            let d = offset.length();
            let dir_angle = offset.y.atan2(offset.x); // -PI/4 (top-right)
            let alpha = ((r1 * r1 + d * d - r2 * r2) / (2.0 * r1 * d)).clamp(-1.0, 1.0).acos();

            let outer_start = dir_angle + alpha;
            let outer_end = dir_angle - alpha + std::f32::consts::TAU;
            let mut pts = Vec::with_capacity(32);
            for i in 0..=18 {
                let t = (i as f32) / 18.0;
                let a = outer_start + (outer_end - outer_start) * t;
                pts.push(c + egui::vec2(a.cos() * r1, a.sin() * r1));
            }

            let p_top = c + egui::vec2(outer_end.cos() * r1, outer_end.sin() * r1);
            let p_right = c + egui::vec2(outer_start.cos() * r1, outer_start.sin() * r1);
            let mut inner_start = (p_top.y - c2.y).atan2(p_top.x - c2.x);
            let mut inner_end = (p_right.y - c2.y).atan2(p_right.x - c2.x);
            // Sweep counter-clockwise (decreasing angle) along the bottom-left of c2
            if inner_start < inner_end {
                inner_start += std::f32::consts::TAU;
            }
            if inner_start - inner_end > std::f32::consts::PI {
                inner_end += std::f32::consts::TAU;
            }
            for i in 1..12 {
                let t = (i as f32) / 12.0;
                let a = inner_start + (inner_end - inner_start) * t;
                pts.push(c2 + egui::vec2(a.cos() * r2, a.sin() * r2));
            }
            painter.add(egui::epaint::PathShape::closed_line(pts, stroke));
        }
        NavIcon::Sun => {
            painter.circle_stroke(c, 3.2, stroke);
            let ray_stroke = Stroke::new(1.5_f32, color);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let dir = egui::vec2(a.cos(), a.sin());
                painter.line_segment([c + dir * 5.2, c + dir * 7.2], ray_stroke);
            }
        }
        NavIcon::SidebarCollapse | NavIcon::SidebarExpand => {
            let box_rect = Rect::from_center_size(c, egui::vec2(14.0, 14.0));
            painter.rect_stroke(box_rect, CornerRadius::same(3), stroke, egui::StrokeKind::Inside);
            let div_x = snap(c.x - 2.0);
            painter.line_segment(
                [
                    egui::pos2(div_x, box_rect.top() + 1.0),
                    egui::pos2(div_x, box_rect.bottom() - 1.0),
                ],
                stroke,
            );
            let mid_x = snap(c.x + 2.4);
            let tip_offset = if matches!(icon, NavIcon::SidebarCollapse) {
                -2.0
            } else {
                2.0
            };
            let base_x = mid_x - tip_offset * 0.5;
            let tip_x = mid_x + tip_offset * 0.5;
            painter.add(egui::epaint::PathShape::line(
                vec![
                    egui::pos2(base_x, c.y - 2.3),
                    egui::pos2(tip_x, c.y),
                    egui::pos2(base_x, c.y + 2.3),
                ],
                stroke,
            ));
        }
    }
}

pub fn badge(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(0.8_f32, fg.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(text).size(11.5).strong().color(fg))
                    .extend()
                    .selectable(false),
            );
        });
}

pub fn primary_button(ui: &mut egui::Ui, palette: Palette, label: &str) -> egui::Response {
    primary_button_enabled(ui, palette, label, true)
}

pub fn primary_button_enabled(ui: &mut egui::Ui, palette: Palette, label: &str, enabled: bool) -> egui::Response {
    let (fill, text_color, stroke) = if enabled {
        (palette.accent, palette.accent_fg, Stroke::NONE)
    } else {
        let disabled_fill = if palette.dark {
            Color32::from_rgb(38, 48, 66)
        } else {
            Color32::from_rgb(226, 232, 240)
        };
        (disabled_fill, palette.text_muted, Stroke::new(1.0_f32, palette.border))
    };
    let btn = egui::Button::new(egui::RichText::new(label).strong().color(text_color))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 32.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Slider with high-contrast rail and trailing fill in both light and dark themes.
pub fn styled_slider<Num: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    palette: Palette,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
) -> egui::Response {
    ui.scope(|ui| {
        let v = ui.visuals_mut();
        v.slider_trailing_fill = true;
        v.selection.bg_fill = palette.accent;
        v.widgets.inactive.bg_fill = if palette.dark {
            Color32::from_rgb(56, 70, 96)
        } else {
            Color32::from_rgb(203, 213, 225)
        };
        v.widgets.inactive.fg_stroke = Stroke::new(1.2_f32, palette.text_primary);
        let hover_track = if palette.dark {
            Color32::from_rgb(71, 88, 120)
        } else {
            Color32::from_rgb(184, 198, 216)
        };
        v.widgets.hovered.bg_fill = hover_track;
        v.widgets.active.bg_fill = hover_track;
        ui.add(egui::Slider::new(value, range))
    })
    .inner
}

/// Normalize extractor display names for UI badges.
pub fn display_extractor_name(raw: &str) -> &str {
    match raw {
        "Youtube" | "youtube" => "YouTube",
        "YoutubeTab" => "YouTubeTab",
        "YoutubePlaylist" => "YouTubePlaylist",
        other => other,
    }
}

pub fn secondary_button(ui: &mut egui::Ui, palette: Palette, label: &str) -> egui::Response {
    secondary_button_enabled(ui, palette, label, true)
}

pub fn secondary_button_enabled(ui: &mut egui::Ui, palette: Palette, label: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).color(palette.text_primary))
        .fill(palette.bg_card_elevated)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 32.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn danger_button(ui: &mut egui::Ui, palette: Palette, label: &str) -> egui::Response {
    danger_button_enabled(ui, palette, label, true)
}

pub fn danger_button_enabled(ui: &mut egui::Ui, palette: Palette, label: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).color(palette.danger))
        .fill(palette.danger.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0_f32, palette.danger.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 32.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Convert a character-index range (`CCursor` indices) into a UTF-8 byte range in `text`.
fn char_range_to_byte_range(text: &str, start_char: usize, end_char: usize) -> std::ops::Range<usize> {
    let char_to_byte =
        |target: usize| -> usize { text.char_indices().nth(target).map(|(b, _)| b).unwrap_or(text.len()) };
    let s = char_to_byte(start_char.min(end_char));
    let e = char_to_byte(start_char.max(end_char));
    s..e
}

fn write_system_clipboard(ctx: &egui::Context, value: &str) {
    ctx.copy_text(value.to_string());
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = cb.set_text(value.to_string());
    }
}

fn read_system_clipboard() -> Option<String> {
    arboard::Clipboard::new()
        .ok()
        .and_then(|mut cb| cb.get_text().ok())
        .filter(|s| !s.is_empty())
}

/// Attach a Windows-style right-click context menu (Cut, Copy, Paste, Delete, Select All, Clear)
/// to any `egui::TextEdit` response.
pub fn attach_text_edit_context_menu(resp: &egui::Response, text: &mut String, multiline: bool) {
    let ctx = resp.ctx.clone();
    let sel_cache_id = resp.id.with("winytdlp_last_sel");
    let char_count = text.chars().count();
    let secondary_down_or_menu =
        ctx.input(|i| i.pointer.secondary_pressed() || i.pointer.secondary_down()) || resp.context_menu_opened();

    let current_state = egui::TextEdit::load_state(&ctx, resp.id);
    let current_sel = current_state.as_ref().and_then(|s| s.cursor.char_range()).map(|r| {
        let a = r.primary.index.min(r.secondary.index).min(char_count);
        let b = r.primary.index.max(r.secondary.index).min(char_count);
        (a, b)
    });

    if let Some((a, b)) = current_sel
        && a < b
    {
        ctx.data_mut(|d| d.insert_temp(sel_cache_id, (a, b, char_count)));
    } else if !secondary_down_or_menu {
        ctx.data_mut(|d| d.remove::<(usize, usize, usize)>(sel_cache_id));
    } else if let Some((ca, cb, cached_len)) = ctx.data(|d| d.get_temp::<(usize, usize, usize)>(sel_cache_id))
        && cached_len == char_count
        && ca < cb
        && cb <= char_count
        && let Some(mut st) = current_state
    {
        // Restore selection that egui's TextEdit collapsed on right-click (`pointer.any_pressed()`).
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(ca),
            egui::text::CCursor::new(cb),
        )));
        st.store(&ctx, resp.id);
    }

    resp.context_menu(|ui| {
        let ctx = ui.ctx().clone();
        let mut state = egui::TextEdit::load_state(&ctx, resp.id).unwrap_or_default();
        let char_count = text.chars().count();
        let sel_range = state.cursor.char_range().map(|r| {
            let a = r.primary.index.min(r.secondary.index).min(char_count);
            let b = r.primary.index.max(r.secondary.index).min(char_count);
            (a, b)
        });
        let has_selection = sel_range.is_some_and(|(a, b)| a < b);

        let lang = ui_language(&ctx);
        if ui
            .add_enabled(
                has_selection,
                egui::Button::new(tr(
                    lang,
                    "剪切  (Ctrl+X)",
                    "剪下  (Ctrl+X)",
                    "Cut  (Ctrl+X)",
                    "切り取り  (Ctrl+X)",
                    "잘라내기  (Ctrl+X)",
                )),
            )
            .clicked()
            && let Some((a, b)) = sel_range
        {
            let byte_range = char_range_to_byte_range(text, a, b);
            write_system_clipboard(&ctx, &text[byte_range.clone()]);
            text.replace_range(byte_range, "");
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(a))));
            state.clone().store(&ctx, resp.id);
            resp.request_focus();
            ui.close();
        }

        if ui
            .add_enabled(
                has_selection,
                egui::Button::new(tr(
                    lang,
                    "复制  (Ctrl+C)",
                    "複製  (Ctrl+C)",
                    "Copy  (Ctrl+C)",
                    "コピー  (Ctrl+C)",
                    "복사  (Ctrl+C)",
                )),
            )
            .clicked()
            && let Some((a, b)) = sel_range
        {
            let byte_range = char_range_to_byte_range(text, a, b);
            write_system_clipboard(&ctx, &text[byte_range]);
            resp.request_focus();
            ui.close();
        }

        if ui
            .button(tr(
                lang,
                "粘贴  (Ctrl+V)",
                "貼上  (Ctrl+V)",
                "Paste  (Ctrl+V)",
                "貼り付け  (Ctrl+V)",
                "붙여넣기  (Ctrl+V)",
            ))
            .clicked()
        {
            if let Some(raw_clip) = read_system_clipboard() {
                let clip = if multiline {
                    raw_clip
                } else {
                    raw_clip.replace(['\r', '\n'], " ")
                };
                let (a, b) = sel_range.unwrap_or((char_count, char_count));
                let byte_range = char_range_to_byte_range(text, a, b);
                let inserted_chars = clip.chars().count();
                text.replace_range(byte_range, &clip);
                let new_pos = a + inserted_chars;
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(new_pos))));
                state.clone().store(&ctx, resp.id);
            }
            resp.request_focus();
            ui.close();
        }

        if ui
            .add_enabled(
                has_selection,
                egui::Button::new(tr(lang, "删除", "刪除", "Delete", "削除", "삭제")),
            )
            .clicked()
            && let Some((a, b)) = sel_range
        {
            let byte_range = char_range_to_byte_range(text, a, b);
            text.replace_range(byte_range, "");
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(a))));
            state.clone().store(&ctx, resp.id);
            resp.request_focus();
            ui.close();
        }

        ui.separator();

        if ui
            .add_enabled(
                !text.is_empty(),
                egui::Button::new(tr(
                    lang,
                    "全选  (Ctrl+A)",
                    "全選  (Ctrl+A)",
                    "Select All  (Ctrl+A)",
                    "すべて選択  (Ctrl+A)",
                    "모두 선택  (Ctrl+A)",
                )),
            )
            .clicked()
        {
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(char_count),
            )));
            state.clone().store(&ctx, resp.id);
            resp.request_focus();
            ui.close();
        }

        if ui
            .add_enabled(
                !text.is_empty(),
                egui::Button::new(tr(lang, "清空", "清空", "Clear", "クリア", "지우기")),
            )
            .clicked()
        {
            text.clear();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(0))));
            state.clone().store(&ctx, resp.id);
            resp.request_focus();
            ui.close();
        }
    });
}

/// Render a standard square-ish checkbox (`corner_radius = 3`) instead of inheriting
/// the global `CornerRadius::same(8)` which turns 14x14 checkboxes into circles.
pub fn square_checkbox(ui: &mut egui::Ui, checked: &mut bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    // Mutate and restore corner_radius directly on `ui` (without `ui.scope`) so
    // `horizontal_wrapped` measures the checkbox's full width instead of squeezing
    // its label into remaining line space.
    let widgets = &mut ui.visuals_mut().widgets;
    let prev = (
        widgets.noninteractive.corner_radius,
        widgets.inactive.corner_radius,
        widgets.hovered.corner_radius,
        widgets.active.corner_radius,
    );
    let radius = CornerRadius::same(3);
    widgets.noninteractive.corner_radius = radius;
    widgets.inactive.corner_radius = radius;
    widgets.hovered.corner_radius = radius;
    widgets.active.corner_radius = radius;

    let resp = ui.checkbox(checked, text);

    let widgets = &mut ui.visuals_mut().widgets;
    widgets.noninteractive.corner_radius = prev.0;
    widgets.inactive.corner_radius = prev.1;
    widgets.hovered.corner_radius = prev.2;
    widgets.active.corner_radius = prev.3;
    resp
}

/// Compute a thumbnail frame size that hugs the loaded image's aspect ratio within `max_size`.
pub fn adaptive_thumb_size(ctx: &egui::Context, uri: &str, max_size: Vec2, min_width: f32) -> Vec2 {
    if let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::from_uri(uri).load_for_size(ctx, max_size)
        && texture.size.x > 0.0
        && texture.size.y > 0.0
    {
        let aspect = texture.size.x / texture.size.y;
        let mut w = max_size.y * aspect;
        let mut h = max_size.y;
        if w > max_size.x {
            w = max_size.x;
            h = (w / aspect).max(48.0);
        } else if w < min_width {
            w = min_width;
        }
        return Vec2::new(w, h);
    }
    max_size
}

fn copy_icon_button(
    ui: &mut egui::Ui,
    palette: Palette,
    id_salt: impl std::hash::Hash,
    hover_text: &str,
    tooltip_on_left: bool,
) -> bool {
    let id = egui::Id::new(("copy_icon_btn", id_salt));
    let now = ui.ctx().input(|i| i.time);
    let copied_until = ui.ctx().data_mut(|d| d.get_temp::<f64>(id));
    let is_copied = copied_until.is_some_and(|until| until > now);

    if let Some(until) = copied_until {
        if until > now {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.02)));
        } else {
            ui.ctx().data_mut(|d| d.remove_temp::<f64>(id));
        }
    }

    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let resp = if is_copied {
        resp
    } else {
        resp.on_hover_text(hover_text)
    };

    let painter = ui.painter();
    if is_copied {
        let stroke = Stroke::new(1.8_f32, palette.success);
        let c = rect.center();
        painter.line_segment(
            [Pos2::new(c.x - 4.0, c.y + 0.5), Pos2::new(c.x - 1.2, c.y + 3.5)],
            stroke,
        );
        painter.line_segment(
            [Pos2::new(c.x - 1.2, c.y + 3.5), Pos2::new(c.x + 4.5, c.y - 3.0)],
            stroke,
        );

        let mut area = egui::Area::new(id.with("copied_tooltip"))
            .order(egui::Order::Tooltip)
            .interactable(false);
        if tooltip_on_left {
            area = area
                .pivot(egui::Align2::RIGHT_CENTER)
                .fixed_pos(Pos2::new(rect.left() - 6.0, rect.center().y));
        } else {
            area = area.fixed_pos(Pos2::new(rect.right() + 6.0, rect.center().y - 11.0));
        }
        area.show(ui.ctx(), |ui| {
            egui::Frame::NONE
                .fill(palette.bg_card_elevated)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(7, 3))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(tr(
                            ui_language(ui.ctx()),
                            "已复制",
                            "已複製",
                            "Copied",
                            "コピー済み",
                            "복사됨",
                        ))
                        .size(11.5)
                        .color(palette.success),
                    );
                });
        });
    } else {
        let color = if resp.hovered() {
            palette.accent
        } else {
            palette.text_muted
        };
        if resp.hovered() {
            painter.rect_filled(rect, CornerRadius::same(4), palette.accent_soft);
        }
        let stroke = Stroke::new(1.25_f32, color);
        let front = egui::Rect::from_min_max(
            Pos2::new(rect.left() + 5.0, rect.top() + 5.0),
            Pos2::new(rect.right() - 2.5, rect.bottom() - 2.0),
        );
        painter.rect_stroke(front, CornerRadius::same(1), stroke, egui::StrokeKind::Middle);
        let back_tl = Pos2::new(rect.left() + 2.5, rect.top() + 2.5);
        let back_tr = Pos2::new(rect.right() - 5.0, rect.top() + 2.5);
        let back_bl = Pos2::new(rect.left() + 2.5, rect.bottom() - 4.5);
        painter.line_segment([back_bl, back_tl], stroke);
        painter.line_segment([back_tl, back_tr], stroke);
    }

    if resp.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(id, now + 1.0));
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        true
    } else {
        false
    }
}

/// Compact copy-to-clipboard icon button placed beside URLs; switches to a checkmark for 1 second after click.
pub fn url_copy_icon_button(ui: &mut egui::Ui, palette: Palette, id_salt: impl std::hash::Hash) -> bool {
    let lang = ui_language(ui.ctx());
    copy_icon_button(
        ui,
        palette,
        ("url", id_salt),
        tr(lang, "复制链接", "複製連結", "Copy URL", "URL をコピー", "URL 복사"),
        false,
    )
}

/// Render a structured Fluent-style error banner separating a user-friendly headline
/// from optional raw technical details, with a compact copy button. Returns `true` when copied.
pub fn render_error_banner(
    ui: &mut egui::Ui,
    palette: Palette,
    badge_label: &str,
    message: &str,
    id_salt: impl std::hash::Hash,
) -> bool {
    let trimmed = message.trim();
    let (headline, detail) = match trimmed.split_once('\n') {
        Some((first, rest)) => {
            let first = first.trim();
            let rest = rest.trim();
            if first.is_empty() {
                (rest, None)
            } else if rest.is_empty() {
                (first, None)
            } else {
                (first, Some(rest))
            }
        }
        None => (trimmed, None),
    };

    let (bg, border, detail_bg, detail_border, badge_bg) = if palette.dark {
        (
            Color32::from_rgb(42, 24, 29),
            Color32::from_rgb(112, 48, 56),
            Color32::from_rgb(24, 20, 27),
            Color32::from_rgb(76, 40, 48),
            palette.danger.gamma_multiply(0.20),
        )
    } else {
        (
            Color32::from_rgb(254, 246, 246),
            Color32::from_rgb(242, 198, 198),
            Color32::from_rgb(255, 255, 255),
            Color32::from_rgb(236, 212, 212),
            palette.danger.gamma_multiply(0.14),
        )
    };

    let mut copied = false;
    let frame_resp = egui::Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin {
            left: 18,
            right: 12,
            top: 10,
            bottom: 10,
        })
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(120.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);

            ui.horizontal_top(|ui| {
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);

                badge(ui, badge_label, palette.danger, badge_bg);

                let reserve_right = 18.0 + ui.spacing().item_spacing.x;
                let text_w = (ui.available_width() - reserve_right).max(60.0);
                ui.vertical(|ui| {
                    ui.set_width(text_w);
                    ui.set_max_width(text_w);
                    let headline_text = if detail.is_some() {
                        egui::RichText::new(headline)
                            .size(13.5)
                            .strong()
                            .color(palette.text_primary)
                    } else if headline.starts_with("ERROR:") {
                        egui::RichText::new(headline).size(12.5).color(palette.text_primary)
                    } else {
                        egui::RichText::new(headline)
                            .size(13.5)
                            .strong()
                            .color(palette.text_primary)
                    };
                    ui.add(egui::Label::new(headline_text).wrap());
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                    let lang = ui_language(ui.ctx());
                    if copy_icon_button(
                        ui,
                        palette,
                        ("error", id_salt),
                        tr(
                            lang,
                            "复制错误信息",
                            "複製錯誤訊息",
                            "Copy error",
                            "エラーをコピー",
                            "오류 복사",
                        ),
                        true,
                    ) {
                        copied = true;
                    }
                });
            });

            if let Some(detail_text) = detail {
                ui.add_space(6.0);
                egui::Frame::NONE
                    .fill(detail_bg)
                    .stroke(Stroke::new(1.0_f32, detail_border))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        let detail_w = ui.available_width().max(60.0);
                        ui.set_width(detail_w);
                        ui.set_max_width(detail_w);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(detail_text)
                                    .monospace()
                                    .size(11.5)
                                    .color(palette.text_secondary),
                            )
                            .wrap(),
                        );
                    });
            }
        });

    let rect = frame_resp.response.rect;
    let stripe_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 7.0, rect.top() + 8.0),
        Pos2::new(rect.left() + 10.5, rect.bottom() - 8.0),
    );
    ui.painter()
        .rect_filled(stripe_rect, CornerRadius::same(2), palette.danger);

    copied
}

pub fn custom_progress_bar(ui: &mut egui::Ui, palette: Palette, percent: f32, bar_color: Color32, overlay_text: &str) {
    let desired = Vec2::new(ui.available_width(), 20.0);
    let (rect, _resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(8), palette.bg_card_elevated);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, palette.border),
        egui::StrokeKind::Inside,
    );

    let frac = (percent / 100.0).clamp(0.0, 1.0);
    if frac > 0.002 {
        let fill_w = (rect.width() * frac).max(8.0).min(rect.width());
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        painter.rect_filled(fill_rect, CornerRadius::same(8), bar_color);
    }

    let text_color = if frac > 0.52 {
        palette.accent_fg
    } else {
        palette.text_primary
    };
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        overlay_text,
        egui::FontId::proportional(11.5),
        text_color,
    );
}

pub fn speed_sparkline(ui: &mut egui::Ui, palette: Palette, samples: &VecDeque<f64>) {
    let desired = Vec2::new(ui.available_width(), 44.0);
    let (rect, _resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(8), palette.bg_card_elevated);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, palette.border),
        egui::StrokeKind::Inside,
    );

    // Subtle horizontal reference lines
    for frac in [0.25_f32, 0.5, 0.75] {
        let y = rect.bottom() - rect.height() * frac;
        painter.line_segment(
            [Pos2::new(rect.left() + 4.0, y), Pos2::new(rect.right() - 4.0, y)],
            Stroke::new(0.6_f32, palette.border.gamma_multiply(0.5)),
        );
    }

    let lang = ui_language(ui.ctx());
    if samples.len() < 2 {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            tr(
                lang,
                "等待下载带宽数据...",
                "等待下載頻寬資料...",
                "Waiting for bandwidth data...",
                "帯域幅データを待機中...",
                "대역폭 데이터 대기 중...",
            ),
            egui::FontId::proportional(11.5),
            palette.text_muted,
        );
        return;
    }

    let raw_peak = samples.iter().copied().fold(0.0_f64, |acc, v| acc.max(v));
    let scale_max = raw_peak.max(1024.0);

    let inner = rect.shrink2(Vec2::new(6.0, 6.0));
    let n = samples.len();
    let mut points = Vec::with_capacity(n);
    for (i, &val) in samples.iter().enumerate() {
        let x = inner.left() + (i as f32 / (n - 1) as f32) * inner.width();
        let norm = (val / scale_max).clamp(0.0, 1.0) as f32;
        let y = inner.bottom() - norm * inner.height();
        points.push(Pos2::new(x, y));
    }

    if points.len() >= 2 {
        let fill_color = palette.accent.gamma_multiply(0.16);
        let mut mesh = egui::epaint::Mesh::default();
        for &pt in &points {
            mesh.colored_vertex(pt, fill_color);
            mesh.colored_vertex(Pos2::new(pt.x, inner.bottom()), fill_color);
        }
        for i in 0..(points.len() - 1) {
            let base = (i * 2) as u32;
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base + 1, base + 3, base + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
        painter.add(egui::Shape::line(points, Stroke::new(2.0_f32, palette.accent)));
    }

    painter.text(
        Pos2::new(rect.left() + 8.0, rect.top() + 6.0),
        egui::Align2::LEFT_TOP,
        tr(
            lang,
            "下行带宽 (60s)",
            "下行頻寬 (60s)",
            "Download Bandwidth (60s)",
            "下り帯域幅 (60s)",
            "다운로드 대역폭 (60s)",
        ),
        egui::FontId::proportional(10.5),
        palette.text_muted,
    );

    let peak_label = tr(lang, "峰值", "峰值", "Peak", "ピーク", "최고");
    let peak_text = format!("{peak_label} {}", crate::models::format_speed(raw_peak));
    painter.text(
        Pos2::new(rect.right() - 8.0, rect.top() + 6.0),
        egui::Align2::RIGHT_TOP,
        peak_text,
        egui::FontId::proportional(10.5),
        palette.text_muted,
    );
}

#[cfg(test)]
pub(crate) fn capture_egui_warnings(f: impl FnOnce()) -> Vec<String> {
    use std::io;
    use std::sync::{Mutex, OnceLock};
    use tracing_subscriber::fmt::MakeWriter;

    static TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    static LOG_BUF: OnceLock<Mutex<Vec<u8>>> = OnceLock::new();
    static INIT: std::sync::Once = std::sync::Once::new();

    #[derive(Clone, Copy)]
    struct BufMakeWriter;

    struct BufWriter;

    impl io::Write for BufWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            LOG_BUF
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .unwrap()
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for BufMakeWriter {
        type Writer = BufWriter;

        fn make_writer(&'a self) -> Self::Writer {
            BufWriter
        }
    }

    let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
    INIT.call_once(|| {
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_ansi(false)
            .with_writer(BufMakeWriter)
            .try_init();
    });

    LOG_BUF.get_or_init(|| Mutex::new(Vec::new())).lock().unwrap().clear();
    f();
    let bytes = LOG_BUF.get_or_init(|| Mutex::new(Vec::new())).lock().unwrap().clone();
    String::from_utf8_lossy(&bytes).lines().map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::attach_text_edit_context_menu;

    #[test]
    fn text_edit_context_menu_preserves_selection_on_right_click() {
        let ctx = egui::Context::default();
        let mut text = "https://www.youtube.com/watch?v=123".to_string();

        let run_frame = |ctx: &egui::Context, text: &mut String, events: Vec<egui::Event>| {
            let mut out = (egui::Id::NULL, egui::Rect::NOTHING, false);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 200.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let resp = ui.add_sized([400.0, 32.0], egui::TextEdit::singleline(text));
                    attach_text_edit_context_menu(&resp, text, false);
                    out = (resp.id, resp.rect, resp.context_menu_opened());
                });
            });
            out
        };

        // Frame 1: lay out and select all text in TextEdit state.
        let (id, _, _) = run_frame(&ctx, &mut text, Vec::new());
        let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(text.chars().count()),
        )));
        st.store(&ctx, id);

        // Frame 2: cache selection while no pointer press occurs.
        let (_, edit_rect, _) = run_frame(&ctx, &mut text, Vec::new());

        // Frame 3: right-click (press + release) inside the TextEdit.
        let center = edit_rect.center();
        run_frame(
            &ctx,
            &mut text,
            vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );

        // Frame 4: menu is open and selection must still be intact.
        let (_, _, menu_open) = run_frame(&ctx, &mut text, Vec::new());
        assert!(menu_open, "right-click should open TextEdit context menu");
        let after = egui::TextEdit::load_state(&ctx, id).unwrap();
        let range = after.cursor.char_range().unwrap();
        let a = range.primary.index.min(range.secondary.index);
        let b = range.primary.index.max(range.secondary.index);
        assert_eq!((a, b), (0, text.chars().count()));
    }
}
