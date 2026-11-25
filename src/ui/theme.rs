use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Margin, Pos2, Rect, Sense,
    Stroke, Vec2, Visuals,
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

    ctx.set_visuals(visuals);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = Vec2::new(10.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 7.0);
    style.spacing.interact_size.y = 30.0;
    ctx.set_global_style(style);
}

/// Load Windows system CJK fonts (Microsoft YaHei / DengXian / SimHei) so Chinese UI renders crisply.
pub fn install_windows_cjk_fonts(ctx: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\Deng.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\seguisym.ttf",
    ];

    let mut fonts = FontDefinitions::default();
    let mut loaded_names = Vec::new();

    for (idx, path) in candidates.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            let name = format!("win_font_{idx}");
            fonts
                .font_data
                .insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
            loaded_names.push(name);
        }
    }

    if !loaded_names.is_empty() {
        if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
            for (pos, name) in loaded_names.iter().enumerate() {
                prop.insert(pos.min(prop.len()), name.clone());
            }
        }
        if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
            for name in &loaded_names {
                mono.push(name.clone());
            }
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

pub fn primary_button_enabled(
    ui: &mut egui::Ui,
    palette: Palette,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).strong().color(palette.accent_fg))
        .fill(palette.accent)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 32.0));
    ui.add_enabled(enabled, btn)
}

pub fn secondary_button(ui: &mut egui::Ui, palette: Palette, label: &str) -> egui::Response {
    secondary_button_enabled(ui, palette, label, true)
}

pub fn secondary_button_enabled(
    ui: &mut egui::Ui,
    palette: Palette,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).color(palette.text_primary))
        .fill(palette.bg_card_elevated)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 32.0));
    ui.add_enabled(enabled, btn)
}

pub fn danger_button(ui: &mut egui::Ui, palette: Palette, label: &str) -> egui::Response {
    danger_button_enabled(ui, palette, label, true)
}

pub fn danger_button_enabled(
    ui: &mut egui::Ui,
    palette: Palette,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).color(palette.danger))
        .fill(palette.danger.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0_f32, palette.danger.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 32.0));
    ui.add_enabled(enabled, btn)
}

pub fn custom_progress_bar(
    ui: &mut egui::Ui,
    palette: Palette,
    percent: f32,
    bar_color: Color32,
    overlay_text: &str,
) {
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
            [
                Pos2::new(rect.left() + 4.0, y),
                Pos2::new(rect.right() - 4.0, y),
            ],
            Stroke::new(0.6_f32, palette.border.gamma_multiply(0.5)),
        );
    }

    if samples.len() < 2 {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "等待下载带宽数据...",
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
        "下行带宽 (60s)",
        egui::FontId::proportional(10.5),
        palette.text_muted,
    );

    let peak_text = format!("峰值 {}", crate::models::format_speed(raw_peak));
    painter.text(
        Pos2::new(rect.right() - 8.0, rect.top() + 6.0),
        egui::Align2::RIGHT_TOP,
        peak_text,
        egui::FontId::proportional(10.5),
        palette.text_muted,
    );
}
