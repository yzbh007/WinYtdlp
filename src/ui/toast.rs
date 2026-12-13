use eframe::egui;
use egui::{Color32, CornerRadius, FontId, Margin, Pos2, Rect, Sense, Stroke, Vec2};
use std::f32::consts::PI;
use std::time::{Duration, Instant};

/// Semantic level of a toast notification, styled after React-Toastify.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warn,
    Error,
}

impl ToastKind {
    /// Default display duration for each level.
    pub fn default_duration(self) -> Duration {
        match self {
            Self::Error => Duration::from_millis(5500),
            Self::Info | Self::Success | Self::Warn => Duration::from_millis(2000),
        }
    }

    /// Infer a reasonable toast kind from localized status text.
    pub fn infer(msg: &str) -> Self {
        let lower = msg.to_ascii_lowercase();
        if msg.contains("失败")
            || msg.contains("失敗")
            || msg.contains("错误")
            || msg.contains("錯誤")
            || msg.contains("无效")
            || msg.contains("無效")
            || msg.contains("不能为空")
            || msg.contains("不能為空")
            || msg.contains("已存在")
            || msg.contains("保留名称")
            || msg.contains("保留名稱")
            || lower.contains("failed")
            || lower.contains("error")
            || lower.contains("invalid")
            || lower.contains("cannot be empty")
            || lower.contains("already exists")
            || lower.contains("reserved name")
            || msg.contains("エラー")
            || msg.contains("無効")
            || msg.contains("空にできません")
            || msg.contains("既に存在")
            || msg.contains("予約名")
            || msg.contains("실패")
            || msg.contains("오류")
            || msg.contains("유효하지")
            || msg.contains("비워둘 수 없")
            || msg.contains("이미 존재")
            || msg.contains("예약된 이름")
        {
            Self::Error
        } else if msg.contains("未检测到")
            || msg.contains("未偵測到")
            || msg.contains("不存在")
            || msg.contains("未找到")
            || msg.contains("暂无")
            || msg.contains("暫無")
            || msg.contains("跳过")
            || msg.contains("略過")
            || msg.contains("请先")
            || msg.contains("請先")
            || msg.contains("请输入")
            || msg.contains("請輸入")
            || msg.contains("请稍候")
            || msg.contains("請稍候")
            || lower.contains("not detected")
            || lower.contains("does not exist")
            || lower.contains("not found")
            || lower.contains("no ")
            || lower.contains("skipped")
            || lower.contains("please ")
            || msg.contains("未検出")
            || msg.contains("存在しません")
            || msg.contains("見つかりません")
            || msg.contains("ありません")
            || msg.contains("スキップ")
            || msg.contains("先に")
            || msg.contains("入力してください")
            || msg.contains("お待ちください")
            || msg.contains("감지되지")
            || msg.contains("존재하지 않")
            || msg.contains("찾을 수 없")
            || msg.contains("건너뜀")
            || msg.contains("먼저")
            || msg.contains("입력하세요")
            || msg.contains("잠시만")
        {
            Self::Warn
        } else if msg.contains("正在")
            || msg.contains("已捕获")
            || msg.contains("已擷取")
            || msg.contains("已自动填入")
            || msg.contains("已取消")
            || msg.contains("已清空")
            || msg.contains("已删除")
            || msg.contains("已刪除")
            || lower.contains("capturing")
            || lower.contains("captured")
            || lower.contains("auto-filled")
            || lower.contains("cancelled")
            || lower.contains("cleared")
            || lower.contains("deleted")
            || msg.contains("中...")
            || msg.contains("取得しました")
            || msg.contains("自動入力")
            || msg.contains("キャンセル")
            || msg.contains("クリア")
            || msg.contains("削除しました")
            || msg.contains("중...")
            || msg.contains("캡처")
            || msg.contains("취소")
            || msg.contains("지웠습니다")
            || msg.contains("삭제했습니다")
        {
            Self::Info
        } else {
            Self::Success
        }
    }

    /// Signature React-Toastify accent color for each notification level.
    pub fn accent_color(self) -> Color32 {
        match self {
            Self::Info => Color32::from_rgb(52, 152, 219),  // #3498DB
            Self::Success => Color32::from_rgb(7, 188, 12), // #07BC0C
            Self::Warn => Color32::from_rgb(241, 196, 15),  // #F1C40F
            Self::Error => Color32::from_rgb(231, 76, 60),  // #E74C3C
        }
    }
}

/// Visual theme for [`ToastHost`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTheme {
    Light,
    Dark,
}

impl ToastTheme {
    pub fn from_dark(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Light }
    }
}

/// Reusable, React-Toastify-inspired toast notification host for `egui`.
pub struct ToastHost {
    anchor: egui::Align2,
    margin: Vec2,
    spacing: f32,
    min_width: f32,
    max_width: f32,
    max_visible: usize,
    pause_on_hover: bool,
    close_on_click: bool,
    next_id: u64,
    items: Vec<ToastItem>,
}

impl Default for ToastHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ToastHost {
    pub fn new() -> Self {
        Self {
            anchor: egui::Align2::RIGHT_BOTTOM,
            margin: Vec2::new(24.0, 24.0),
            spacing: 12.0,
            min_width: 320.0,
            max_width: 420.0,
            max_visible: 1,
            pause_on_hover: true,
            close_on_click: true,
            next_id: 1,
            items: Vec::new(),
        }
    }

    #[allow(dead_code)]
    pub fn with_anchor(mut self, anchor: egui::Align2, margin: Vec2) -> Self {
        self.anchor = anchor;
        self.margin = margin;
        self
    }

    pub fn with_max_visible(mut self, max_visible: usize) -> Self {
        self.max_visible = max_visible.max(1);
        self
    }

    #[allow(dead_code)]
    pub fn with_pause_on_hover(mut self, pause: bool) -> Self {
        self.pause_on_hover = pause;
        self
    }

    #[allow(dead_code)]
    pub fn with_close_on_click(mut self, close_on_click: bool) -> Self {
        self.close_on_click = close_on_click;
        self
    }

    pub fn push(&mut self, kind: ToastKind, message: impl Into<String>) {
        self.push_with_duration(kind, message, kind.default_duration());
    }

    pub fn push_with_duration(&mut self, kind: ToastKind, message: impl Into<String>, duration: Duration) {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let item = ToastItem::new(id, kind, message.into(), duration);

        if self.max_visible == 1 {
            self.items.clear();
            self.items.push(item);
            return;
        }

        self.items.push(item);
        while self.items.len() > self.max_visible {
            self.items.remove(0);
        }
    }

    pub fn push_inferred(&mut self, message: impl Into<String>) {
        let msg = message.into();
        let kind = ToastKind::infer(&msg);
        self.push(kind, msg);
    }

    #[allow(dead_code)]
    pub fn info(&mut self, message: impl Into<String>) {
        self.push(ToastKind::Info, message);
    }

    #[allow(dead_code)]
    pub fn success(&mut self, message: impl Into<String>) {
        self.push(ToastKind::Success, message);
    }

    #[allow(dead_code)]
    pub fn warn(&mut self, message: impl Into<String>) {
        self.push(ToastKind::Warn, message);
    }

    #[allow(dead_code)]
    pub fn error(&mut self, message: impl Into<String>) {
        self.push(ToastKind::Error, message);
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Render all active toasts onto `ctx`. Returns the rendered card rects (useful for layout tests).
    pub fn show(&mut self, ctx: &egui::Context, theme: ToastTheme) -> Vec<Rect> {
        if self.items.is_empty() {
            return Vec::new();
        }

        let now = Instant::now();
        let mut rendered_rects = Vec::with_capacity(self.items.len());
        let viewport_w = ctx.content_rect().width();
        let max_card_w = (viewport_w - self.margin.x * 2.0).clamp(240.0, self.max_width);
        let min_card_w = max_card_w.min(self.min_width);

        // Render newest closest to the anchor corner, stacking older ones away from the corner.
        let mut stack_offset_y = 0.0_f32;
        let is_bottom = matches!(
            self.anchor,
            egui::Align2::LEFT_BOTTOM | egui::Align2::CENTER_BOTTOM | egui::Align2::RIGHT_BOTTOM
        );
        let is_right = matches!(
            self.anchor,
            egui::Align2::RIGHT_TOP | egui::Align2::RIGHT_CENTER | egui::Align2::RIGHT_BOTTOM
        );

        let mut to_remove = Vec::new();
        for (idx, item) in self.items.iter_mut().enumerate().rev() {
            let area_id = egui::Id::new(("react_toastify_card", item.id));
            let close_id = egui::Id::new(("react_toastify_close", item.id));
            let hovered = ctx.read_response(area_id).is_some_and(|r| r.hovered())
                || ctx.read_response(close_id).is_some_and(|r| r.hovered());

            if !item.tick(now, self.pause_on_hover && hovered) {
                to_remove.push(idx);
                continue;
            }

            let alpha = item.opacity(now);
            let slide_x = item.slide_offset_x(now) * if is_right { 1.0 } else { -1.0 };
            let anchor_offset = Vec2::new(
                if is_right {
                    -self.margin.x + slide_x
                } else {
                    self.margin.x + slide_x
                },
                if is_bottom {
                    -self.margin.y - stack_offset_y
                } else {
                    self.margin.y + stack_offset_y
                },
            );

            let (card_rect, dismiss_clicked) = render_toast_card(
                ctx,
                area_id,
                close_id,
                self.anchor,
                anchor_offset,
                min_card_w,
                max_card_w,
                theme,
                item,
                alpha,
                self.close_on_click,
            );

            if dismiss_clicked {
                item.begin_dismiss(now);
            }

            stack_offset_y += card_rect.height() + self.spacing;
            rendered_rects.push(card_rect);
        }

        // Remove expired items in descending index order so indices stay valid.
        to_remove.sort_unstable();
        for idx in to_remove.into_iter().rev() {
            self.items.remove(idx);
        }

        let next_delay = self
            .items
            .iter()
            .map(|item| {
                let in_enter = now.saturating_duration_since(item.created_at).as_secs_f32() < ENTER_ANIM_SECS;
                if item.dismissing_at.is_some() || in_enter {
                    Duration::from_millis(16)
                } else {
                    item.duration
                        .saturating_sub(item.active_elapsed)
                        .max(Duration::from_millis(20))
                }
            })
            .min();

        if let Some(delay) = next_delay {
            ctx.request_repaint_after(delay);
        }

        rendered_rects
    }
}

struct ToastItem {
    id: u64,
    kind: ToastKind,
    message: String,
    created_at: Instant,
    active_elapsed: Duration,
    last_tick: Instant,
    duration: Duration,
    dismissing_at: Option<Instant>,
}

const ENTER_ANIM_SECS: f32 = 0.22;
const EXIT_ANIM_SECS: f32 = 0.16;

impl ToastItem {
    fn new(id: u64, kind: ToastKind, message: String, duration: Duration) -> Self {
        let now = Instant::now();
        Self {
            id,
            kind,
            message,
            created_at: now,
            active_elapsed: Duration::ZERO,
            last_tick: now,
            duration,
            dismissing_at: None,
        }
    }

    fn begin_dismiss(&mut self, now: Instant) {
        if self.dismissing_at.is_none() {
            self.dismissing_at = Some(now);
        }
    }

    fn tick(&mut self, now: Instant, paused: bool) -> bool {
        if let Some(started) = self.dismissing_at {
            return now.saturating_duration_since(started).as_secs_f32() < EXIT_ANIM_SECS;
        }
        if !paused {
            self.active_elapsed += now.saturating_duration_since(self.last_tick);
        }
        self.last_tick = now;
        if self.active_elapsed >= self.duration {
            self.dismissing_at = Some(now);
        }
        true
    }

    #[cfg(test)]
    fn remaining_fraction(&self) -> f32 {
        let total = self.duration.as_secs_f32().max(0.001);
        (1.0 - self.active_elapsed.as_secs_f32() / total).clamp(0.0, 1.0)
    }

    fn opacity(&self, now: Instant) -> f32 {
        if let Some(started) = self.dismissing_at {
            let t = (now.saturating_duration_since(started).as_secs_f32() / EXIT_ANIM_SECS).clamp(0.0, 1.0);
            return 1.0 - t;
        }
        let t = (now.saturating_duration_since(self.created_at).as_secs_f32() / ENTER_ANIM_SECS).clamp(0.0, 1.0);
        ease_out_cubic(t)
    }

    fn slide_offset_x(&self, now: Instant) -> f32 {
        if let Some(started) = self.dismissing_at {
            let t = (now.saturating_duration_since(started).as_secs_f32() / EXIT_ANIM_SECS).clamp(0.0, 1.0);
            return 28.0 * (t * t);
        }
        let t = (now.saturating_duration_since(self.created_at).as_secs_f32() / ENTER_ANIM_SECS).clamp(0.0, 1.0);
        26.0 * (1.0 - ease_out_cubic(t))
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

fn with_opacity(color: Color32, alpha: f32) -> Color32 {
    let a = ((color.a() as f32) * alpha.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
}

#[allow(clippy::too_many_arguments)]
fn render_toast_card(
    ctx: &egui::Context,
    area_id: egui::Id,
    close_id: egui::Id,
    anchor: egui::Align2,
    anchor_offset: Vec2,
    min_card_w: f32,
    max_card_w: f32,
    theme: ToastTheme,
    item: &ToastItem,
    alpha: f32,
    close_on_click: bool,
) -> (Rect, bool) {
    let accent = item.kind.accent_color();
    let is_dark = theme == ToastTheme::Dark;

    let card_bg = if is_dark {
        Color32::from_rgb(18, 18, 18) // #121212
    } else {
        Color32::WHITE
    };
    let card_border = if is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 20)
    } else {
        Color32::from_rgba_unmultiplied(15, 23, 42, 16)
    };
    let text_color = if is_dark {
        Color32::from_rgb(245, 245, 245)
    } else {
        Color32::from_rgb(75, 85, 99) // Crisp readable slate gray matching React-Toastify
    };
    let icon_glyph_color = if is_dark { card_bg } else { Color32::WHITE };
    let close_idle_color = if is_dark {
        Color32::from_rgb(156, 163, 175)
    } else {
        Color32::from_rgb(163, 163, 163)
    };
    let close_hover_color = if is_dark {
        Color32::WHITE
    } else {
        Color32::from_rgb(55, 65, 81)
    };
    let shadow_alpha = if is_dark { 115.0_f32 } else { 36.0_f32 };

    let pad_left: i8 = 16;
    let pad_right: i8 = 36; // Keeps text clear of top-right close '×'
    let pad_top: i8 = 18;
    let pad_bottom: i8 = 18;
    let horiz_pad = (pad_left as f32) + (pad_right as f32);
    let min_inner_w = (min_card_w - horiz_pad).max(160.0);
    let max_inner_w = (max_card_w - horiz_pad).max(min_inner_w);

    let icon_size = 22.0_f32;
    let icon_gap = 12.0_f32;
    let min_text_w = (min_inner_w - icon_size - icon_gap).max(100.0);
    let max_text_w = (max_inner_w - icon_size - icon_gap).max(min_text_w);
    let radius: u8 = 6;

    let mut card_rect = Rect::NOTHING;
    let mut dismiss_clicked = false;

    egui::Area::new(area_id)
        .anchor(anchor, anchor_offset)
        .order(egui::Order::Tooltip)
        .interactable(true)
        .show(ctx, |ui| {
            let frame_resp = egui::Frame::NONE
                .fill(with_opacity(card_bg, alpha))
                .stroke(Stroke::new(1.0_f32, with_opacity(card_border, alpha)))
                .corner_radius(CornerRadius::same(radius))
                .inner_margin(Margin {
                    left: pad_left,
                    right: pad_right,
                    top: pad_top,
                    bottom: pad_bottom,
                })
                .shadow(egui::Shadow {
                    offset: [0, 4],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha((shadow_alpha * alpha).round() as u8),
                })
                .show(ui, |ui| {
                    ui.set_min_width(min_inner_w);
                    ui.set_max_width(max_inner_w);

                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = icon_gap;

                        // Vector status icon (solid shape + crisp geometric glyph)
                        let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(icon_size), Sense::hover());
                        paint_toast_icon(
                            ui.painter(),
                            icon_rect,
                            item.kind,
                            with_opacity(accent, alpha),
                            with_opacity(icon_glyph_color, alpha),
                        );

                        // Main text
                        ui.vertical(|ui| {
                            ui.set_min_width(min_text_w);
                            ui.set_max_width(max_text_w);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&item.message)
                                        .font(FontId::proportional(14.5))
                                        .color(with_opacity(text_color, alpha)),
                                )
                                .wrap()
                                .selectable(false),
                            );
                        });
                    });
                });

            card_rect = frame_resp.response.rect;
            let painter = ui.painter_at(card_rect);

            // Dedicated top-right close button ('×') matching React-Toastify placement.
            let close_hit_rect = Rect::from_min_size(
                Pos2::new(card_rect.right() - 28.0, card_rect.top() + 5.0),
                Vec2::splat(22.0),
            );
            let close_resp = ui
                .interact(close_hit_rect, close_id, Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(crate::i18n::tr(
                    crate::ui::theme::ui_language(ui.ctx()),
                    "关闭",
                    "關閉",
                    "Close",
                    "閉じる",
                    "닫기",
                ));

            let close_col = if close_resp.hovered() {
                close_hover_color
            } else {
                close_idle_color
            };
            paint_close_cross(&painter, close_hit_rect.center(), 4.5, with_opacity(close_col, alpha));

            let card_sense = if close_on_click { Sense::click() } else { Sense::hover() };
            let card_resp = ui.interact(card_rect, area_id, card_sense);

            if close_resp.clicked() || (close_on_click && card_resp.clicked()) {
                dismiss_clicked = true;
            }
        });

    (card_rect, dismiss_clicked)
}

fn paint_toast_icon(painter: &egui::Painter, rect: Rect, kind: ToastKind, fill: Color32, glyph: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;

    match kind {
        ToastKind::Info => {
            painter.circle_filled(c, r, fill);
            // Dot of 'i'
            painter.circle_filled(Pos2::new(c.x, c.y - r * 0.42), r * 0.135, glyph);
            // Stem of 'i'
            paint_round_segment(
                painter,
                Pos2::new(c.x, c.y - r * 0.10),
                Pos2::new(c.x, c.y + r * 0.46),
                r * 0.22,
                glyph,
            );
        }
        ToastKind::Success => {
            painter.circle_filled(c, r, fill);
            let p1 = Pos2::new(c.x - r * 0.42, c.y + r * 0.04);
            let p2 = Pos2::new(c.x - r * 0.10, c.y + r * 0.36);
            let p3 = Pos2::new(c.x + r * 0.46, c.y - r * 0.30);
            let w = r * 0.21;
            paint_round_segment(painter, p1, p2, w, glyph);
            paint_round_segment(painter, p2, p3, w, glyph);
        }
        ToastKind::Warn => {
            paint_rounded_triangle(painter, c, r, fill);
            // Exclamation stem (shifted slightly down to match triangle visual center)
            paint_round_segment(
                painter,
                Pos2::new(c.x, c.y - r * 0.28),
                Pos2::new(c.x, c.y + r * 0.18),
                r * 0.20,
                glyph,
            );
            // Exclamation dot
            painter.circle_filled(Pos2::new(c.x, c.y + r * 0.48), r * 0.125, glyph);
        }
        ToastKind::Error => {
            painter.circle_filled(c, r, fill);
            paint_round_segment(
                painter,
                Pos2::new(c.x, c.y - r * 0.44),
                Pos2::new(c.x, c.y + r * 0.10),
                r * 0.22,
                glyph,
            );
            painter.circle_filled(Pos2::new(c.x, c.y + r * 0.43), r * 0.135, glyph);
        }
    }
}

fn paint_round_segment(painter: &egui::Painter, a: Pos2, b: Pos2, width: f32, color: Color32) {
    painter.line_segment([a, b], Stroke::new(width, color));
    let cap_r = width * 0.5;
    painter.circle_filled(a, cap_r, color);
    painter.circle_filled(b, cap_r, color);
}

fn paint_close_cross(painter: &egui::Painter, center: Pos2, half: f32, color: Color32) {
    let w = 1.8_f32;
    paint_round_segment(
        painter,
        Pos2::new(center.x - half, center.y - half),
        Pos2::new(center.x + half, center.y + half),
        w,
        color,
    );
    paint_round_segment(
        painter,
        Pos2::new(center.x + half, center.y - half),
        Pos2::new(center.x - half, center.y + half),
        w,
        color,
    );
}

fn paint_rounded_triangle(painter: &egui::Painter, center: Pos2, radius: f32, fill: Color32) {
    // Three inner centers for the rounded corners of an upward warning triangle.
    let corner_r = radius * 0.22;
    let corners = [
        (
            Pos2::new(center.x, center.y - radius * 0.68),
            -5.0 * PI / 6.0,
            -PI / 6.0,
        ),
        (
            Pos2::new(center.x + radius * 0.72, center.y + radius * 0.60),
            -PI / 6.0,
            PI / 2.0,
        ),
        (
            Pos2::new(center.x - radius * 0.72, center.y + radius * 0.60),
            PI / 2.0,
            7.0 * PI / 6.0,
        ),
    ];

    let steps = 5_usize;
    let mut pts = Vec::with_capacity(corners.len() * (steps + 1));
    for (arc_center, start_a, end_a) in corners {
        for s in 0..=steps {
            let t = (s as f32) / (steps as f32);
            let angle = start_a + (end_a - start_a) * t;
            pts.push(Pos2::new(
                arc_center.x + corner_r * angle.cos(),
                arc_center.y + corner_r * angle.sin(),
            ));
        }
    }
    painter.add(egui::Shape::convex_polygon(pts, fill, Stroke::NONE));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_kind_infers_severity_and_durations() {
        assert_eq!(ToastKind::infer("已加入下载队列"), ToastKind::Success);
        assert_eq!(
            ToastKind::infer("无效的媒体链接，未加入队列: HTTP 404"),
            ToastKind::Error
        );
        assert_eq!(ToastKind::infer("模板名称不能为空"), ToastKind::Error);
        assert_eq!(
            ToastKind::infer("未检测到 yt-dlp.exe，请前往「内核与环境」一键安装"),
            ToastKind::Warn
        );
        assert_eq!(ToastKind::infer("已捕获剪贴板链接并开始解析"), ToastKind::Info);

        assert_eq!(ToastKind::Info.default_duration(), Duration::from_secs(2));
        assert_eq!(ToastKind::Success.default_duration(), Duration::from_secs(2));
        assert_eq!(ToastKind::Warn.default_duration(), Duration::from_secs(2));
        assert_eq!(ToastKind::Error.default_duration(), Duration::from_millis(5500));
    }

    #[test]
    fn toast_host_keeps_latest_one_and_pauses_when_hovered() {
        let mut host = ToastHost::new().with_max_visible(1);
        host.info("first");
        host.success("second");
        assert_eq!(host.len(), 1);
        assert_eq!(host.items[0].message, "second");
        assert_eq!(host.items[0].kind, ToastKind::Success);

        let now = Instant::now();
        host.items[0].active_elapsed = Duration::from_secs(1);
        host.items[0].last_tick = now;
        assert!((host.items[0].remaining_fraction() - 0.5).abs() < 0.01);
        // Paused tick should keep remaining fraction intact.
        assert!(host.items[0].tick(now + Duration::from_secs(1), true));
        assert!((host.items[0].remaining_fraction() - 0.5).abs() < 0.01);
    }

    #[test]
    fn toast_renders_clean_react_toastify_card_and_wraps_long_text() {
        let ctx = egui::Context::default();

        let mut short_host = ToastHost::new().with_max_visible(1);
        short_host.info("Wow so easy !");
        let mut short_rects = Vec::new();
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1240.0, 820.0))),
                ..Default::default()
            },
            |ctx| {
                short_rects = short_host.show(ctx, ToastTheme::Light);
            },
        );
        assert_eq!(short_rects.len(), 1);
        let short_rect = short_rects[0];
        assert!(
            short_rect.width() >= 318.0 && short_rect.width() <= 340.0,
            "unexpected short toast width: {}",
            short_rect.width()
        );
        assert!(
            short_rect.height() >= 58.0 && short_rect.height() <= 76.0,
            "unexpected short toast height: {}",
            short_rect.height()
        );

        let mut long_host = ToastHost::new().with_max_visible(1);
        long_host.error(
            "无效的媒体链接，未加入队列: https://example.com/very/long/unbroken/path/aaaaaaaaaaabbbbbbbbbbbbcccccccccccdddddddddddeeeeeeeeeee",
        );
        let mut long_rects = Vec::new();
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1240.0, 820.0))),
                ..Default::default()
            },
            |ctx| {
                long_rects = long_host.show(ctx, ToastTheme::Dark);
            },
        );
        assert_eq!(long_rects.len(), 1);
        let long_rect = long_rects[0];
        assert!(
            long_rect.width() <= 425.0,
            "long toast overflowed max card width: {}",
            long_rect.width()
        );
        assert!(
            long_rect.height() > short_rect.height() + 12.0,
            "expected wrapped long toast height ({}) > short toast height ({})",
            long_rect.height(),
            short_rect.height()
        );
    }
}
