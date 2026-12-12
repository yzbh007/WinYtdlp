use egui::{Color32, CornerRadius, RichText, Stroke};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use uuid::Uuid;

use crate::models::{
    CompletionOutcome, DownloadTask, EngineKind, TaskStatus, format_bytes, format_duration, format_eta, format_speed,
};
use crate::ui::theme::{
    Palette, adaptive_thumb_size, attach_text_edit_context_menu, badge, card_frame, connected_sub_tab,
    connected_tab_panel_frame, custom_progress_bar, danger_button, danger_button_enabled, display_extractor_name,
    elevated_card_frame, paint_connected_tab_bridge, primary_button, render_error_banner, secondary_button,
    secondary_button_enabled, speed_sparkline, styled_slider, url_copy_icon_button,
};

pub enum QueueAction {
    Pause(Uuid),
    ResumeOrRetry(Uuid),
    RetryOverwriteLocked(Uuid),
    Prioritize(Uuid),
    Cancel(Uuid),
    Remove(Uuid),
    SaveTempAutoRename(Uuid),
    SaveTempAs(Uuid),
    PauseAll,
    ResumeAllPaused,
    RetryAllFailed,
    RefreshCompleted,
    ClearAllCompleted,
    CopyUrl(String),
    CopyError(String),
    CopyCommand(String),
    CopyLogs(String),
    OpenFile(PathBuf),
    RevealInExplorer(PathBuf),
    ConcurrencyChanged(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum QueueSubTab {
    #[default]
    Downloading,
    Completed,
}

const TELEMETRY_DISPLAY_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy)]
pub struct TaskTelemetryCache {
    pub speed_bytes_per_sec: Option<f64>,
    pub eta_seconds: Option<u64>,
    pub updated_at: Instant,
}

#[derive(Clone)]
pub struct SiteSleepCountdown {
    pub source_label: String,
    pub total_secs: f64,
    pub started_at: Instant,
}

#[derive(Default)]
pub struct QueueTabState {
    pub sub_tab: QueueSubTab,
    pub last_rendered_sub_tab: QueueSubTab,
    pub downloading_scroll_y: f32,
    pub completed_scroll_y: f32,
    pub downloading_search: String,
    pub completed_search: String,
    pub pending_clear_completed_confirm: bool,
    pub completed_file_exists: HashMap<Uuid, bool>,
    pub total_speed_display: f64,
    pub total_speed_updated_at: Option<Instant>,
    pub task_telemetry: HashMap<Uuid, TaskTelemetryCache>,
    pub site_sleep_countdowns: HashMap<Uuid, SiteSleepCountdown>,
}

fn parse_site_sleep_seconds(stage_label: &str) -> Option<f64> {
    let inner = stage_label.strip_prefix("站点要求等待 ")?.strip_suffix(" 秒...")?;
    let secs = inner.trim().parse::<f64>().ok()?;
    (secs.is_finite() && secs > 0.0).then_some(secs)
}

fn resolve_stage_label_with_countdown(
    ctx: &egui::Context,
    cache: &mut HashMap<Uuid, SiteSleepCountdown>,
    task: &DownloadTask,
) -> String {
    if !task.status.is_active() {
        cache.remove(&task.id);
        return task.progress.stage_label.clone();
    }
    let Some(total_secs) = parse_site_sleep_seconds(&task.progress.stage_label) else {
        cache.remove(&task.id);
        return task.progress.stage_label.clone();
    };

    let now = Instant::now();
    let entry = match cache.get_mut(&task.id) {
        Some(existing) if existing.source_label == task.progress.stage_label => existing,
        _ => {
            cache.insert(
                task.id,
                SiteSleepCountdown {
                    source_label: task.progress.stage_label.clone(),
                    total_secs,
                    started_at: now,
                },
            );
            cache.get_mut(&task.id).expect("inserted countdown entry")
        }
    };

    let remaining = (entry.total_secs - entry.started_at.elapsed().as_secs_f64()).max(0.0);
    if remaining >= 0.5 {
        ctx.request_repaint_after(Duration::from_millis(500));
        format!("站点要求等待 {} 秒...", remaining.ceil() as u64)
    } else {
        "站点等待结束，即将继续...".to_string()
    }
}

fn smooth_speed(prev: Option<f64>, raw: Option<f64>, alpha: f64) -> Option<f64> {
    match (prev, raw) {
        (Some(p), Some(r)) if p > 0.0 && r > 0.0 => Some(alpha * r + (1.0 - alpha) * p),
        (_, Some(r)) => Some(r),
        (Some(p), None) => Some(p),
        (None, None) => None,
    }
}

fn update_total_speed_display(state: &mut QueueTabState, raw_total: f64, active_count: usize) -> f64 {
    if active_count == 0 {
        state.total_speed_display = 0.0;
        state.total_speed_updated_at = None;
        return 0.0;
    }
    let now = Instant::now();
    let should_update = state
        .total_speed_updated_at
        .is_none_or(|t| now.duration_since(t) >= TELEMETRY_DISPLAY_INTERVAL);
    if should_update {
        state.total_speed_display = smooth_speed(
            (state.total_speed_display > 0.0).then_some(state.total_speed_display),
            Some(raw_total),
            0.4,
        )
        .unwrap_or(0.0);
        state.total_speed_updated_at = Some(now);
    }
    state.total_speed_display
}

fn smoothed_task_telemetry(
    cache: &mut HashMap<Uuid, TaskTelemetryCache>,
    task: &DownloadTask,
) -> (Option<f64>, Option<u64>) {
    if !task.status.is_active() {
        cache.remove(&task.id);
        return (task.progress.speed_bytes_per_sec, task.progress.eta_seconds);
    }
    let now = Instant::now();
    let entry = cache.entry(task.id).or_insert_with(|| TaskTelemetryCache {
        speed_bytes_per_sec: task.progress.speed_bytes_per_sec,
        eta_seconds: task.progress.eta_seconds,
        updated_at: now,
    });
    if now.duration_since(entry.updated_at) >= TELEMETRY_DISPLAY_INTERVAL {
        entry.speed_bytes_per_sec = smooth_speed(entry.speed_bytes_per_sec, task.progress.speed_bytes_per_sec, 0.35);
        if task.progress.eta_seconds.is_some() {
            entry.eta_seconds = task.progress.eta_seconds;
        }
        entry.updated_at = now;
    }
    (entry.speed_bytes_per_sec, entry.eta_seconds)
}

pub fn render_queue_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut QueueTabState,
    tasks: &mut [DownloadTask],
    max_concurrent: &mut usize,
    speed_history: &VecDeque<f64>,
) -> Vec<QueueAction> {
    let mut actions = Vec::new();

    let active_count = tasks.iter().filter(|t| t.status.is_active()).count();
    let queued_count = tasks.iter().filter(|t| matches!(t.status, TaskStatus::Queued)).count();
    let paused_count = tasks.iter().filter(|t| matches!(t.status, TaskStatus::Paused)).count();
    let failed_count = tasks
        .iter()
        .filter(|t| matches!(t.status, TaskStatus::Failed(_)))
        .count();
    let done_count = tasks
        .iter()
        .filter(|t| matches!(t.status, TaskStatus::Completed))
        .count();
    let downloading_tab_count = tasks.len().saturating_sub(done_count);
    let raw_total_speed: f64 = tasks
        .iter()
        .filter(|t| t.status.is_active())
        .filter_map(|t| t.progress.speed_bytes_per_sec)
        .sum();
    let total_speed = update_total_speed_display(state, raw_total_speed, active_count);

    // 1. Fixed Top Telemetry + Bandwidth Chart Card (stays pinned while scrolling)
    card_frame(palette).show(ui, |ui| {
        let chip_items: [(&str, String, Color32); 4] = [
            ("进行中", active_count.to_string(), palette.accent),
            ("排队中", queued_count.to_string(), palette.warning),
            ("已暂停", paused_count.to_string(), palette.warning),
            ("失败", failed_count.to_string(), palette.danger),
        ];

        let row_w = ui.available_width();
        let chip_spacing = 6.0;
        let kpi_key = (active_count, queued_count, paused_count, failed_count);
        let kpi_cache_id = ui.id().with("queue_kpi_widths_cache");
        let (chips_w, conc_label_w) = if let Some((cached_key, cw, lw)) = ui
            .ctx()
            .data(|d| d.get_temp::<((usize, usize, usize, usize), f32, f32)>(kpi_cache_id))
            && cached_key == kpi_key
        {
            (cw, lw)
        } else {
            let cw: f32 = chip_items
                .iter()
                .enumerate()
                .map(|(idx, (label, val, _))| {
                    let lw = ui
                        .painter()
                        .layout_no_wrap(
                            (*label).to_string(),
                            egui::FontId::proportional(11.5),
                            palette.text_muted,
                        )
                        .size()
                        .x;
                    let vw = ui
                        .painter()
                        .layout_no_wrap(val.clone(), egui::FontId::proportional(13.0), palette.text_primary)
                        .size()
                        .x;
                    let w = lw + vw + 5.0 + 22.0;
                    if idx > 0 { w + chip_spacing } else { w }
                })
                .sum();
            let lw = ui
                .painter()
                .layout_no_wrap(
                    "最大并发:".to_string(),
                    egui::FontId::proportional(12.0),
                    palette.text_secondary,
                )
                .size()
                .x;
            ui.ctx().data_mut(|d| d.insert_temp(kpi_cache_id, (kpi_key, cw, lw)));
            (cw, lw)
        };
        let conc_w = conc_label_w + 90.0 + ui.spacing().interact_size.x + 28.0;

        let render_chips = |ui: &mut egui::Ui| {
            ui.spacing_mut().item_spacing.x = chip_spacing;
            for (label, val, accent) in &chip_items {
                kpi_chip(ui, palette, label, val, *accent);
            }
        };
        let render_concurrency = |ui: &mut egui::Ui| {
            let mut conc = *max_concurrent;
            ui.spacing_mut().slider_width = 90.0;
            if styled_slider(ui, palette, &mut conc, 1..=8).changed() {
                *max_concurrent = conc;
                actions.push(QueueAction::ConcurrencyChanged(conc));
            }
            ui.label(RichText::new("最大并发:").size(12.0).color(palette.text_secondary));
        };

        if chips_w + 12.0 + conc_w <= row_w {
            ui.horizontal(|ui| {
                ui.horizontal(render_chips);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), render_concurrency);
            });
        } else {
            ui.horizontal_wrapped(render_chips);
            ui.add_space(4.0);
            ui.allocate_ui_with_layout(
                egui::vec2(row_w, 28.0),
                egui::Layout::right_to_left(egui::Align::Center),
                render_concurrency,
            );
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let speed_box_size = egui::vec2(132.0, 44.0);
            let (rect, _) = ui.allocate_exact_size(speed_box_size, egui::Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, egui::CornerRadius::same(8), palette.bg_card_elevated);
            painter.rect_stroke(
                rect,
                egui::CornerRadius::same(8),
                egui::Stroke::new(1.0_f32, palette.border),
                egui::StrokeKind::Inside,
            );
            let mut child_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect.shrink2(egui::vec2(8.0, 4.0)))
                    .layout(egui::Layout::top_down(egui::Align::Center)),
            );
            child_ui.spacing_mut().item_spacing.y = 1.0;
            child_ui.label(RichText::new("实时总速率").size(11.0).color(palette.text_muted));
            child_ui.label(
                RichText::new(format_speed(total_speed))
                    .size(13.5)
                    .strong()
                    .color(palette.indigo),
            );

            speed_sparkline(ui, palette, speed_history);
        });
    });

    ui.add_space(10.0);

    // 2. Seamless Connected Folder-Style Sub-Tab Bar + Unified Search, Actions & Task List Panel
    let mut selected_tab_rect = egui::Rect::NOTHING;
    let mut scroll_y_out = None;
    let orig_item_spacing_y = ui.spacing().item_spacing.y;

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (dl_clicked, dl_rect) = connected_sub_tab(
                ui,
                palette,
                &format!("下载中 ({downloading_tab_count})"),
                state.sub_tab == QueueSubTab::Downloading,
                118.0,
            );
            if dl_clicked {
                state.sub_tab = QueueSubTab::Downloading;
            }
            if state.sub_tab == QueueSubTab::Downloading {
                selected_tab_rect = dl_rect;
            }

            let (done_clicked, done_rect) = connected_sub_tab(
                ui,
                palette,
                &format!("已完成 ({done_count})"),
                state.sub_tab == QueueSubTab::Completed,
                118.0,
            );
            if done_clicked {
                if state.sub_tab != QueueSubTab::Completed {
                    state.completed_file_exists.clear();
                }
                state.sub_tab = QueueSubTab::Completed;
            }
            if state.sub_tab == QueueSubTab::Completed {
                selected_tab_rect = done_rect;
            }
        });

        let panel_resp = connected_tab_panel_frame(palette).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = orig_item_spacing_y;
                let avail_w = ui.available_width();
                let search_w = 240.0_f32.min((avail_w * 0.45).max(160.0));
                match state.sub_tab {
                    QueueSubTab::Downloading => {
                        let can_pause_all = tasks
                            .iter()
                            .any(|t| t.status.is_active() || matches!(t.status, TaskStatus::Queued));
                        let can_resume_paused = tasks.iter().any(|t| matches!(t.status, TaskStatus::Paused));
                        let can_retry_failed = tasks.iter().any(|t| matches!(t.status, TaskStatus::Failed(_)));

                        let render_search = |ui: &mut egui::Ui, search: &mut String, width: f32| {
                            let resp = ui.add_sized(
                                [width, 32.0],
                                egui::TextEdit::singleline(search)
                                    .vertical_align(egui::Align::Center)
                                    .margin(egui::Margin::symmetric(10, 6))
                                    .hint_text("按标题或 URL 搜索..."),
                            );
                            attach_text_edit_context_menu(&resp, search, false);
                        };
                        let render_actions_rtl = |ui: &mut egui::Ui, actions: &mut Vec<QueueAction>| {
                            if secondary_button_enabled(ui, palette, "全部重试", can_retry_failed).clicked() {
                                actions.push(QueueAction::RetryAllFailed);
                            }
                            if secondary_button_enabled(ui, palette, "全部继续", can_resume_paused).clicked() {
                                actions.push(QueueAction::ResumeAllPaused);
                            }
                            if secondary_button_enabled(ui, palette, "全部暂停", can_pause_all).clicked() {
                                actions.push(QueueAction::PauseAll);
                            }
                        };

                        if avail_w >= 540.0 {
                            ui.horizontal(|ui| {
                                render_search(ui, &mut state.downloading_search, search_w);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    render_actions_rtl(ui, &mut actions);
                                });
                            });
                        } else {
                            render_search(ui, &mut state.downloading_search, avail_w);
                            ui.add_space(6.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(avail_w, 32.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    render_actions_rtl(ui, &mut actions);
                                },
                            );
                        }
                    }
                    QueueSubTab::Completed => {
                        let has_completed = done_count > 0;
                        let render_search = |ui: &mut egui::Ui, search: &mut String, width: f32| {
                            let resp = ui.add_sized(
                                [width, 32.0],
                                egui::TextEdit::singleline(search)
                                    .vertical_align(egui::Align::Center)
                                    .margin(egui::Margin::symmetric(10, 6))
                                    .hint_text("按标题或 URL 搜索..."),
                            );
                            attach_text_edit_context_menu(&resp, search, false);
                        };
                        let render_actions_rtl =
                            |ui: &mut egui::Ui, actions: &mut Vec<QueueAction>, pending_confirm: &mut bool| {
                                if danger_button_enabled(ui, palette, "清空已完成", has_completed).clicked() {
                                    *pending_confirm = true;
                                }
                                if secondary_button(ui, palette, "刷新").clicked() {
                                    actions.push(QueueAction::RefreshCompleted);
                                }
                            };

                        if avail_w >= 440.0 {
                            ui.horizontal(|ui| {
                                render_search(ui, &mut state.completed_search, search_w);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    render_actions_rtl(ui, &mut actions, &mut state.pending_clear_completed_confirm);
                                });
                            });
                        } else {
                            render_search(ui, &mut state.completed_search, avail_w);
                            ui.add_space(6.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(avail_w, 32.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    render_actions_rtl(ui, &mut actions, &mut state.pending_clear_completed_confirm);
                                },
                            );
                        }
                    }
                }

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                // Scrollable Tasks List for the active sub-tab
                let active_query = match state.sub_tab {
                    QueueSubTab::Downloading => state.downloading_search.trim().to_ascii_lowercase(),
                    QueueSubTab::Completed => state.completed_search.trim().to_ascii_lowercase(),
                };

                let mut visible_indices: Vec<usize> = tasks
                    .iter()
                    .enumerate()
                    .filter(|(_, task)| {
                        let in_tab = match state.sub_tab {
                            QueueSubTab::Downloading => !matches!(task.status, TaskStatus::Completed),
                            QueueSubTab::Completed => matches!(task.status, TaskStatus::Completed),
                        };
                        if !in_tab {
                            return false;
                        }
                        active_query.is_empty()
                            || task.title.to_ascii_lowercase().contains(&active_query)
                            || task.url.to_ascii_lowercase().contains(&active_query)
                    })
                    .map(|(idx, _)| idx)
                    .collect();

                if state.sub_tab == QueueSubTab::Completed {
                    // Most recently completed at top, earliest completed at bottom.
                    visible_indices.sort_by(|&a, &b| {
                        let ta = tasks[a].completed_at.unwrap_or(tasks[a].created_at);
                        let tb = tasks[b].completed_at.unwrap_or(tasks[b].created_at);
                        tb.cmp(&ta)
                    });
                }

                let first_queued_id = tasks
                    .iter()
                    .find(|t| matches!(t.status, TaskStatus::Queued))
                    .map(|t| t.id);

                let mut scroll_area = egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .id_salt("queue_tasks_scroll");
                if state.last_rendered_sub_tab != state.sub_tab {
                    let target_y = match state.sub_tab {
                        QueueSubTab::Downloading => state.downloading_scroll_y,
                        QueueSubTab::Completed => state.completed_scroll_y,
                    };
                    scroll_area = scroll_area.vertical_scroll_offset(target_y);
                    state.last_rendered_sub_tab = state.sub_tab;
                }

                let scroll_out = scroll_area.show(ui, |ui| {
                    if visible_indices.is_empty() {
                        elevated_card_frame(palette).show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(24.0);
                                let (title, subtitle) = if !active_query.is_empty() {
                                    ("暂无匹配的下载记录", "请尝试修改或清空上方检索关键字")
                                } else if state.sub_tab == QueueSubTab::Downloading {
                                    ("当前没有下载中的任务", "请在「新建与解析」页粘贴视频链接并加入下载队列")
                                } else {
                                    ("暂无已完成的下载记录", "任务下载完成后会自动移动到此处")
                                };
                                ui.label(
                                    RichText::new(title)
                                        .size(16.5)
                                        .strong()
                                        .color(palette.text_secondary),
                                );
                                ui.label(
                                    RichText::new(subtitle)
                                        .size(12.5)
                                        .color(palette.text_muted),
                                );
                                ui.add_space(24.0);
                            });
                        });
                        return;
                    }

                    let clip = ui.clip_rect().expand(240.0);
                    for idx in visible_indices {
                        let task_id = tasks[idx].id;
                        let card_h_id = ui.id().with(("queue_card_h", task_id));
                        let cached_card_h = ui.ctx().data(|d| d.get_temp::<f32>(card_h_id));
                        let cursor_top = ui.cursor().top();
                        if !tasks[idx].show_logs
                            && let Some(h) = cached_card_h
                            && (cursor_top + h < clip.top() || cursor_top > clip.bottom())
                        {
                            let placeholder_rect =
                                egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), h));
                            ui.advance_cursor_after_rect(placeholder_rect);
                            ui.add_space(8.0);
                            continue;
                        }

                        let (display_speed, display_eta) = smoothed_task_telemetry(&mut state.task_telemetry, &tasks[idx]);
                        let stage_txt =
                            resolve_stage_label_with_countdown(ui.ctx(), &mut state.site_sleep_countdowns, &tasks[idx]);
                        let task = &mut tasks[idx];
                        let card_rect = paint_queue_card_frame(ui, palette, |ui| {
                            let card_w = ui.available_width();
                            ui.set_width(card_w);
                            ui.set_max_width(card_w);

                            // Header row: match thumbnail height to the right-side metadata block (title + badges + url)
                            let meta_h_id = ui.id().with(("queue_meta_h", task.id));
                            let prev_meta_h = ui.ctx().data(|d| d.get_temp::<f32>(meta_h_id));
                            let target_thumb_h = prev_meta_h.unwrap_or(66.0).clamp(60.0, 96.0);

                ui.horizontal(|ui| {
                    let mut right_w = card_w;
                    if let Some(thumb) = &task.thumbnail {
                        let max_thumb = egui::Vec2::new((target_thumb_h * 16.0 / 9.0).max(116.0), target_thumb_h);
                        let thumb_sz = adaptive_thumb_size(ui.ctx(), thumb, max_thumb, 36.0);
                        right_w = (card_w - thumb_sz.x - ui.spacing().item_spacing.x - 4.0).max(120.0);
                        egui::Frame::NONE
                            .fill(palette.bg_card_elevated)
                            .stroke(Stroke::new(1.0_f32, palette.border))
                            .corner_radius(CornerRadius::same(6))
                            .show(ui, |ui| {
                                ui.set_min_size(thumb_sz);
                                ui.set_max_size(thumb_sz);
                                ui.add(
                                    egui::Image::from_uri(thumb)
                                        .fit_to_exact_size(thumb_sz)
                                        .corner_radius(CornerRadius::same(5)),
                                );
                            });
                    }

                    let meta_resp = ui.vertical(|ui| {
                        ui.set_width(right_w);
                        ui.set_max_width(right_w);

                        ui.add(
                            egui::Label::new(
                                RichText::new(&task.title)
                                    .size(15.0)
                                    .strong()
                                    .color(palette.text_primary),
                            )
                            .wrap(),
                        );

                        ui.add_space(4.0);

                        ui.horizontal_wrapped(|ui| {
                            if task.engine_kind != EngineKind::YtDlp {
                                badge(
                                    ui,
                                    task.engine_kind.label(),
                                    palette.indigo,
                                    palette.indigo.gamma_multiply(0.16),
                                );
                            }

                            let outcome = if matches!(task.status, TaskStatus::Completed) {
                                task.progress.effective_outcome()
                            } else {
                                CompletionOutcome::Normal
                            };
                            let is_skipped = outcome == CompletionOutcome::SkippedExisting;
                            let is_preserved_master = outcome == CompletionOutcome::PreservedMaster;
                            let (status_fg, status_bg) = if is_skipped || is_preserved_master {
                                (palette.warning, palette.warning.gamma_multiply(0.16))
                            } else {
                                status_colors(&task.status, palette)
                            };
                            let status_text = if is_skipped {
                                "已存在/跳过".to_string()
                            } else if is_preserved_master {
                                "已保留原片".to_string()
                            } else {
                                task.status.display_label()
                            };
                            badge(ui, &status_text, status_fg, status_bg);

                            if let Some(ext) = &task.extractor {
                                badge(
                                    ui,
                                    display_extractor_name(ext),
                                    palette.text_secondary,
                                    palette.bg_card_elevated,
                                );
                            }

                            let format_label = if task.engine_kind == EngineKind::NativeHttp {
                                "直链原文件".to_string()
                            } else {
                                task.options.format_summary()
                            };
                            badge(ui, &format_label, palette.accent, palette.accent_soft);
                        });

                        ui.add_space(4.0);

                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            if url_copy_icon_button(ui, palette, ("queue_url_copy", task.id)) {
                                actions.push(QueueAction::CopyUrl(task.url.clone()));
                            }
                            let font_meta = egui::FontId::proportional(11.5);
                            let mut url_job = egui::text::LayoutJob::default();
                            url_job.append(
                                &task.url,
                                0.0,
                                egui::TextFormat::simple(font_meta, palette.accent),
                            );
                            ui.add(egui::Label::new(url_job).wrap());
                        });
                    });
                    let actual_h = meta_resp.response.rect.height();
                    if actual_h > 0.0 && prev_meta_h.is_none_or(|h| (h - actual_h).abs() > 1.0) {
                        ui.ctx().data_mut(|d| d.insert_temp(meta_h_id, actual_h));
                        ui.ctx().request_repaint();
                    }
                });

                ui.add_space(8.0);

                // Progress bar (hidden for completed tasks; status badge already shows completion)
                if !matches!(task.status, TaskStatus::Completed) {
                    let outcome = CompletionOutcome::Normal;
                    let is_skipped = outcome == CompletionOutcome::SkippedExisting;
                    let is_preserved_master = outcome == CompletionOutcome::PreservedMaster;
                    let bar_color = match &task.status {
                        TaskStatus::Completed if is_skipped || is_preserved_master => palette.warning,
                        TaskStatus::Completed => palette.success,
                        TaskStatus::Failed(_) => palette.danger,
                        TaskStatus::FileLocked { .. } => palette.warning,
                        TaskStatus::Paused => palette.warning,
                        TaskStatus::PostProcessing(_) => palette.indigo,
                        _ => palette.accent,
                    };
                    let pct_display = if matches!(task.status, TaskStatus::FileLocked { .. }) {
                        100.0
                    } else {
                        task.progress.percent
                    };
                    let overlay = if task.is_live && matches!(task.status, TaskStatus::Downloading) {
                        format!("LIVE  •  {stage_txt}")
                    } else {
                        format!("{pct_display:.1}%  •  {stage_txt}")
                    };
                    custom_progress_bar(ui, palette, pct_display, bar_color, &overlay);

                    ui.add_space(6.0);
                }

                // Telemetry + Action buttons row (anchored Sides on wide screens,
                // two-row stacked layout on narrow screens so buttons never overlap text).
                let mut telemetry_parts = Vec::new();
                let hide_unknown_failed_size = matches!(task.status, TaskStatus::Failed(_))
                    && task.progress.downloaded_bytes == 0
                    && task.progress.total_bytes.is_none();
                if !hide_unknown_failed_size {
                    let downloaded = format_bytes(task.progress.downloaded_bytes);
                    let total = task
                        .progress
                        .total_bytes
                        .map(format_bytes)
                        .unwrap_or_else(|| "未知".to_string());
                    telemetry_parts.push(format!("大小: {downloaded} / {total}"));
                }

                if let Some(spd) = display_speed {
                    telemetry_parts.push(format!("速度: {}", format_speed(spd)));
                }
                if matches!(task.status, TaskStatus::Completed) {
                    if let Some(done_at) = task.completed_at {
                        let elapsed = (done_at - task.created_at).num_seconds().max(0) as f64;
                        let local_done = done_at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S");
                        telemetry_parts.push(format!(
                            "完成于 {local_done} (耗时 {})",
                            format_duration(elapsed)
                        ));
                    }
                } else if let Some(eta) = display_eta {
                    telemetry_parts.push(format!("剩余: {}", format_eta(eta)));
                }
                if let (Some(fi), Some(fc)) =
                    (task.progress.fragment_index, task.progress.fragment_count)
                {
                    telemetry_parts.push(format!("分片: {fi}/{fc}"));
                }
                let telemetry_text = telemetry_parts.join("  •  ");

                let render_telemetry = |ui: &mut egui::Ui| {
                    if !telemetry_text.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&telemetry_text)
                                    .size(12.0)
                                    .color(palette.text_secondary),
                            )
                            .wrap(),
                        );
                    }
                };

                let mut render_buttons = |ui: &mut egui::Ui,
                                      task: &mut DownloadTask,
                                      actions: &mut Vec<QueueAction>| {
                    let log_label = if task.show_logs {
                        format!("收起日志 ({}行)", task.logs.len())
                    } else {
                        format!("日志 ({}行)", task.logs.len())
                    };
                    let log_btn = egui::Button::new(
                        RichText::new(&log_label)
                            .size(12.5)
                            .color(palette.text_primary),
                    )
                    .fill(palette.bg_card_elevated)
                    .stroke(Stroke::new(1.0_f32, palette.border))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(egui::Vec2::new(82.0, 32.0));
                    if ui
                        .add(log_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        task.show_logs = !task.show_logs;
                    }

                    match &task.status {
                        TaskStatus::Queued => {
                            if danger_button(ui, palette, "取消").clicked() {
                                actions.push(QueueAction::Cancel(task.id));
                            }
                            if secondary_button(ui, palette, "暂停").clicked() {
                                actions.push(QueueAction::Pause(task.id));
                            }
                            if queued_count > 1
                                && first_queued_id != Some(task.id)
                                && secondary_button(ui, palette, "优先下载")
                                    .on_hover_text("移至排队最前方，不中断正在下载的任务")
                                    .clicked()
                            {
                                actions.push(QueueAction::Prioritize(task.id));
                            }
                        }
                        TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::PostProcessing(_) => {
                            if danger_button(ui, palette, "取消").clicked() {
                                actions.push(QueueAction::Cancel(task.id));
                            }
                            if secondary_button(ui, palette, "暂停").clicked() {
                                actions.push(QueueAction::Pause(task.id));
                            }
                        }
                        TaskStatus::Paused | TaskStatus::Failed(_) => {
                            if danger_button(ui, palette, "移除").clicked() {
                                actions.push(QueueAction::Remove(task.id));
                            }
                            let resume_label = if matches!(task.status, TaskStatus::Paused) {
                                "继续"
                            } else {
                                "重试"
                            };
                            if primary_button(ui, palette, resume_label).clicked() {
                                actions.push(QueueAction::ResumeOrRetry(task.id));
                            }
                            if queued_count > 0
                                && secondary_button(ui, palette, "优先下载")
                                    .on_hover_text("优先恢复并移至排队最前方，不中断正在下载的任务")
                                    .clicked()
                            {
                                actions.push(QueueAction::Prioritize(task.id));
                            }
                        }
                        TaskStatus::FileLocked { temp_path, .. } => {
                            if danger_button(ui, palette, "移除").clicked() {
                                actions.push(QueueAction::Remove(task.id));
                            }
                            if secondary_button(ui, palette, "重试覆盖").clicked() {
                                actions.push(QueueAction::RetryOverwriteLocked(task.id));
                            }
                            if temp_path.as_ref().is_some_and(|p| p.exists()) {
                                if secondary_button(ui, palette, "另存为...").clicked() {
                                    actions.push(QueueAction::SaveTempAs(task.id));
                                }
                                if primary_button(ui, palette, "自动另存为 (1)").clicked() {
                                    actions.push(QueueAction::SaveTempAutoRename(task.id));
                                }
                            }
                        }
                        TaskStatus::Completed => {
                            if danger_button(ui, palette, "移除").clicked() {
                                actions.push(QueueAction::Remove(task.id));
                            }
                            if let Some(path) = &task.output_path {
                                let file_exists = *state
                                    .completed_file_exists
                                    .entry(task.id)
                                    .or_insert_with(|| path.exists());
                                if file_exists {
                                    if secondary_button(ui, palette, "打开目录").clicked() {
                                        actions.push(QueueAction::RevealInExplorer(path.clone()));
                                    }
                                    if primary_button(ui, palette, "打开文件").clicked() {
                                        actions.push(QueueAction::OpenFile(path.clone()));
                                    }
                                } else {
                                    badge(ui, "文件不存在", palette.text_muted, palette.bg_card_elevated);
                                }
                            } else if secondary_button(ui, palette, "打开输出文件夹").clicked() {
                                actions.push(QueueAction::OpenFile(task.options.save_dir.clone()));
                            }
                        }
                    }
                };

                let output_path_display = if matches!(
                    task.status,
                    TaskStatus::Completed | TaskStatus::FileLocked { .. }
                ) {
                    task.output_path
                        .as_ref()
                        .map(|p| p.display().to_string())
                } else {
                    None
                };

                let render_left_meta = |ui: &mut egui::Ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        render_telemetry(ui);
                        if let Some(path_str) = &output_path_display {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("输出路径: {path_str}"))
                                        .size(11.5)
                                        .color(palette.text_muted),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        }
                    });
                };

                let stack_threshold = if matches!(
                    task.status,
                    TaskStatus::FileLocked { .. } | TaskStatus::Queued | TaskStatus::Paused | TaskStatus::Failed(_)
                ) {
                    840.0
                } else {
                    760.0
                };

                if ui.available_width() >= stack_threshold {
                    egui::Sides::new().shrink_left().show(
                        ui,
                        |ui| {
                            render_left_meta(ui);
                        },
                        |ui| {
                            render_buttons(ui, task, &mut actions);
                        },
                    );
                } else {
                    render_left_meta(ui);
                    ui.add_space(6.0);
                    ui.allocate_ui_with_layout(
                        egui::Vec2::new(ui.available_width(), 32.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            render_buttons(ui, task, &mut actions);
                        },
                    );
                }

                match &task.status {
                    TaskStatus::FileLocked {
                        target_path,
                        temp_path,
                    } => {
                        ui.add_space(6.0);
                        egui::Frame::NONE
                            .fill(palette.warning.gamma_multiply(0.12))
                            .stroke(Stroke::new(1.0_f32, palette.warning.gamma_multiply(0.45)))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let hint = if temp_path.as_ref().is_some_and(|p| p.exists()) {
                                    format!(
                                        "目标文件正被其他程序占用（可能正在播放中），无法覆盖：{}\n新视频已下载至临时文件，可直接点击「自动另存为 (1)」或「另存为...」保存，无需重新下载。",
                                        target_path.display()
                                    )
                                } else {
                                    format!(
                                        "目标文件正被其他程序占用，无法写入：{}。请先关闭占用程序后点击「重试覆盖」。",
                                        target_path.display()
                                    )
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(hint).size(12.0).color(palette.warning),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                    TaskStatus::Failed(err) => {
                        ui.add_space(6.0);
                        if render_error_banner(ui, palette, "失败原因", err, ("queue_err", task.id)) {
                            actions.push(QueueAction::CopyError(err.clone()));
                        }
                    }
                    _ => {}
                }

                // Expandable terminal output box
                if task.show_logs {
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(if palette.dark {
                            Color32::from_rgb(9, 12, 18)
                        } else {
                            Color32::from_rgb(240, 244, 250)
                        })
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("PS> {}", task.command_preview))
                                        .monospace()
                                        .size(11.5)
                                        .color(palette.accent),
                                )
                                .wrap(),
                            );
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, true])
                                .max_height(150.0)
                                .stick_to_bottom(true)
                                .id_salt(format!("log_{}", task.id))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    if task.logs.is_empty() {
                                        ui.label(
                                            RichText::new("等待进程日志输出...")
                                                .monospace()
                                                .size(11.0)
                                                .color(palette.text_muted),
                                        );
                                    } else {
                                        for line in &task.logs {
                                            ui.label(
                                                RichText::new(line)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(palette.text_secondary),
                                            );
                                        }
                                    }
                                });
                        });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.set_width(ui.available_width());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, palette, "复制日志").clicked() {
                                let logs_text = task
                                    .logs
                                    .iter()
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                actions.push(QueueAction::CopyLogs(logs_text));
                            }
                            if secondary_button(ui, palette, "复制命令").clicked() {
                                actions.push(QueueAction::CopyCommand(task.command_preview.clone()));
                            }
                        });
                    });
                }
            });
                            ui.ctx()
                                .data_mut(|d| d.insert_temp(card_h_id, card_rect.height()));
                            ui.add_space(8.0);
                        }
                    });
                scroll_y_out = Some(scroll_out.state.offset.y);
            });

        paint_connected_tab_bridge(ui, palette, selected_tab_rect, panel_resp.response.rect);
    });

    if let Some(y) = scroll_y_out {
        match state.sub_tab {
            QueueSubTab::Downloading => state.downloading_scroll_y = y,
            QueueSubTab::Completed => state.completed_scroll_y = y,
        }
    }

    if state.pending_clear_completed_confirm {
        if done_count == 0 {
            state.pending_clear_completed_confirm = false;
        } else {
            let ctx = ui.ctx().clone();
            let screen_rect = ctx.input(|i| i.viewport_rect());

            egui::Area::new(egui::Id::new("queue_clear_completed_backdrop"))
                .fixed_pos(screen_rect.min)
                .order(egui::Order::Foreground)
                .show(&ctx, |ui| {
                    let resp = ui.allocate_rect(screen_rect, egui::Sense::click());
                    ui.painter()
                        .rect_filled(screen_rect, CornerRadius::ZERO, Color32::from_black_alpha(110));
                    if resp.clicked() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        state.pending_clear_completed_confirm = false;
                    }
                });

            egui::Area::new(egui::Id::new("queue_clear_completed_modal"))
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
                            color: Color32::from_black_alpha(70),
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
                                        RichText::new("清空已完成确认")
                                            .size(16.5)
                                            .strong()
                                            .color(palette.text_primary),
                                    );
                                    ui.add_space(10.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "当前共有 {done_count} 条已完成记录，确认全部清空吗？（仅移除列表记录，不会删除本地已下载文件）"
                                            ))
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
                                        let confirm_btn = egui::Button::new(
                                            RichText::new(format!("确认清空 ({done_count} 项)"))
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(palette.danger)
                                        .stroke(Stroke::NONE)
                                        .corner_radius(CornerRadius::same(8))
                                        .min_size(egui::Vec2::new(0.0, 32.0));
                                        if ui
                                            .add(confirm_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            state.pending_clear_completed_confirm = false;
                                            actions.push(QueueAction::ClearAllCompleted);
                                        }

                                        if secondary_button(ui, palette, "取消").clicked() {
                                            state.pending_clear_completed_confirm = false;
                                        }
                                    });
                                });
                        });
                });
        }
    }

    actions
}

/// Paint a card frame without registering an outer `WidgetRect` in egui's ID clash detector,
/// so switching tabs or removing/reordering queue tasks never warns on identical card rects.
fn paint_queue_card_frame(ui: &mut egui::Ui, palette: Palette, add_contents: impl FnOnce(&mut egui::Ui)) -> egui::Rect {
    let bg_idx = ui.painter().add(egui::Shape::Noop);
    let margin = egui::Margin::same(16);
    let avail_w = ui.available_width();
    let start_pos = ui.cursor().min;
    let inner_w = (avail_w - margin.sum().x).max(0.0);
    let inner_rect = egui::Rect::from_min_size(
        start_pos + egui::vec2(margin.left as f32, margin.top as f32),
        egui::vec2(inner_w, ui.available_height()),
    );
    let mut child_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    add_contents(&mut child_ui);
    let used = child_ui.min_rect();
    let outer_rect = egui::Rect::from_min_max(
        start_pos,
        egui::pos2(
            (start_pos.x + avail_w).max(used.right() + margin.right as f32),
            used.bottom() + margin.bottom as f32,
        ),
    );
    ui.painter().set(
        bg_idx,
        egui::epaint::RectShape::new(
            outer_rect,
            CornerRadius::same(10),
            palette.bg_card_elevated,
            Stroke::new(1.0_f32, palette.border),
            egui::StrokeKind::Inside,
        ),
    );
    ui.advance_cursor_after_rect(outer_rect);
    outer_rect
}

fn kpi_chip(ui: &mut egui::Ui, palette: Palette, label: &str, value: &str, accent: Color32) {
    egui::Frame::NONE
        .fill(palette.bg_card_elevated)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(RichText::new(label).size(11.5).color(palette.text_muted));
                ui.label(RichText::new(value).size(13.0).strong().color(accent));
            });
        });
}

fn status_colors(status: &TaskStatus, palette: Palette) -> (Color32, Color32) {
    match status {
        TaskStatus::Queued => (palette.text_secondary, palette.bg_card_elevated),
        TaskStatus::Probing | TaskStatus::Downloading => (palette.accent, palette.accent_soft),
        TaskStatus::PostProcessing(_) => (palette.indigo, palette.indigo.gamma_multiply(0.16)),
        TaskStatus::Paused => (palette.warning, palette.warning.gamma_multiply(0.16)),
        TaskStatus::Completed => (palette.success, palette.success.gamma_multiply(0.16)),
        TaskStatus::FileLocked { .. } => (palette.warning, palette.warning.gamma_multiply(0.16)),
        TaskStatus::Failed(_) => (palette.danger, palette.danger.gamma_multiply(0.16)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DownloadOptions;
    use crate::models::TaskProgress;
    use chrono::Utc;

    fn make_task(title: &str, status: TaskStatus) -> DownloadTask {
        let mut t = DownloadTask::new(
            format!("https://example.com/{title}"),
            title.to_string(),
            None,
            None,
            DownloadOptions::default(),
            "yt-dlp".to_string(),
            EngineKind::YtDlp,
        );
        t.status = status;
        t.completed_at = Some(Utc::now());
        t.progress = TaskProgress::default();
        t
    }

    #[test]
    fn capture_egui_warnings_detects_intentional_id_swap() {
        let warnings = crate::ui::theme::capture_egui_warnings(|| {
            let ctx = egui::Context::default();
            for pass in 0..2 {
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show_inside(ctx, |ui| {
                            ui.push_id(pass, |ui| {
                                let _ = ui.button("same_rect");
                            });
                        });
                    },
                );
            }
        });
        assert!(
            warnings.iter().any(|w| w.contains("changed id between passes")),
            "expected log capture to detect egui ID swap warning, got: {warnings:#?}"
        );
    }

    #[test]
    fn switching_subtabs_and_removing_cards_emits_no_egui_id_warnings() {
        let warnings = crate::ui::theme::capture_egui_warnings(|| {
            let ctx = egui::Context::default();
            let palette = Palette::from_dark(false);
            let mut state = QueueTabState::default();
            let mut tasks = Vec::new();
            for i in 0..15 {
                let mut active = make_task(&format!("active_{i}"), TaskStatus::Queued);
                active.thumbnail = Some("bytes://thumb.png".to_string());
                tasks.push(active);
                let mut done = make_task(&format!("done_{i}"), TaskStatus::Completed);
                done.thumbnail = Some("bytes://thumb.png".to_string());
                done.output_path = Some(PathBuf::from(format!("C:\\Downloads\\done_{i}.mp4")));
                tasks.push(done);
            }
            let mut max_conc = 3usize;
            let speed_history = VecDeque::new();

            let mut render_frame = |ctx: &egui::Context, state: &mut QueueTabState, tasks: &mut Vec<DownloadTask>| {
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show_inside(ctx, |ui| {
                            let _ = render_queue_tab(ui, palette, state, tasks, &mut max_conc, &speed_history);
                        });
                    },
                );
            };

            // Pass 1 & 2 on Downloading (populates cached heights & culled cards)
            render_frame(&ctx, &mut state, &mut tasks);
            render_frame(&ctx, &mut state, &mut tasks);

            // Switch to Completed & render 2 passes
            state.sub_tab = QueueSubTab::Completed;
            render_frame(&ctx, &mut state, &mut tasks);
            render_frame(&ctx, &mut state, &mut tasks);

            // Switch back to Downloading
            state.sub_tab = QueueSubTab::Downloading;
            render_frame(&ctx, &mut state, &mut tasks);

            // Remove second active task (tasks[2]) so active_2 shifts into active_1's exact slot
            tasks.remove(2);
            render_frame(&ctx, &mut state, &mut tasks);

            // Remove first active task (tasks[0]) as well
            tasks.remove(0);
            render_frame(&ctx, &mut state, &mut tasks);
        });

        let id_warnings: Vec<String> = warnings
            .into_iter()
            .filter(|w| w.contains("changed id between passes"))
            .collect();
        assert!(
            id_warnings.is_empty(),
            "unexpected egui widget id warnings: {id_warnings:#?}"
        );
    }

    #[test]
    fn site_sleep_countdown_ticks_down_and_resets_when_stage_changes() {
        let ctx = egui::Context::default();
        let mut cache = HashMap::new();
        let mut task = make_task("sleep-task", TaskStatus::Downloading);
        task.progress.stage_label = "站点要求等待 6 秒...".to_string();

        let first = resolve_stage_label_with_countdown(&ctx, &mut cache, &task);
        assert_eq!(first, "站点要求等待 6 秒...");

        cache.get_mut(&task.id).unwrap().started_at = Instant::now() - Duration::from_millis(2200);
        let mid = resolve_stage_label_with_countdown(&ctx, &mut cache, &task);
        assert_eq!(mid, "站点要求等待 4 秒...");

        cache.get_mut(&task.id).unwrap().started_at = Instant::now() - Duration::from_secs(6);
        let done = resolve_stage_label_with_countdown(&ctx, &mut cache, &task);
        assert_eq!(done, "站点等待结束，即将继续...");

        task.progress.stage_label = "正在下载".to_string();
        assert_eq!(resolve_stage_label_with_countdown(&ctx, &mut cache, &task), "正在下载");
        assert!(!cache.contains_key(&task.id));
    }
}
