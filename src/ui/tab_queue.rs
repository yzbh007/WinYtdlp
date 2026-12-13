use egui::{Color32, CornerRadius, RichText, Stroke};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use uuid::Uuid;

use crate::i18n::{AppLanguage, localize_runtime_text, tr};
use crate::models::{
    CompletionOutcome, DownloadTask, EngineKind, TaskStatus, format_bytes, format_duration, format_eta, format_speed,
};
use crate::ui::theme::{
    Palette, adaptive_thumb_size, attach_text_edit_context_menu, badge, card_frame, connected_sub_tab,
    connected_tab_panel_frame, custom_progress_bar, danger_button, danger_button_enabled, display_extractor_name,
    elevated_card_frame, paint_connected_tab_bridge, primary_button, render_error_banner, secondary_button,
    secondary_button_enabled, speed_sparkline, styled_slider, ui_language, url_copy_icon_button,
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
    let lang = ui_language(ctx);
    if !task.status.is_active() {
        cache.remove(&task.id);
        return localize_runtime_text(&task.progress.stage_label, lang).into_owned();
    }
    let Some(total_secs) = parse_site_sleep_seconds(&task.progress.stage_label) else {
        cache.remove(&task.id);
        return localize_runtime_text(&task.progress.stage_label, lang).into_owned();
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
        let secs = remaining.ceil() as u64;
        match lang {
            AppLanguage::ZhCn => format!("站点要求等待 {secs} 秒..."),
            AppLanguage::ZhTw => format!("站台要求等待 {secs} 秒..."),
            AppLanguage::En => format!("Site requested waiting {secs}s..."),
            AppLanguage::Ja => format!("サイト側の待機要求: {secs} 秒..."),
            AppLanguage::Ko => format!("사이트 대기 요청: {secs}초..."),
        }
    } else {
        tr(
            lang,
            "站点等待结束，即将继续...",
            "站台等待結束，即將繼續...",
            "Site wait finished, resuming...",
            "待機が終了しました。続行します...",
            "대기가 끝났습니다. 곧 재개합니다...",
        )
        .to_string()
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

    let lang = ui_language(ui.ctx());
    // 1. Fixed Top Telemetry + Bandwidth Chart Card (stays pinned while scrolling)
    card_frame(palette).show(ui, |ui| {
        let chip_items: [(&str, String, Color32); 4] = [
            (
                tr(lang, "进行中", "進行中", "Active", "実行中", "진행 중"),
                active_count.to_string(),
                palette.accent,
            ),
            (
                tr(lang, "排队中", "排隊中", "Queued", "待機中", "대기 중"),
                queued_count.to_string(),
                palette.warning,
            ),
            (
                tr(lang, "已暂停", "已暫停", "Paused", "一時停止", "일시 중지"),
                paused_count.to_string(),
                palette.warning,
            ),
            (
                tr(lang, "失败", "失敗", "Failed", "失敗", "실패"),
                failed_count.to_string(),
                palette.danger,
            ),
        ];

        let conc_label = tr(
            lang,
            "最大并发:",
            "最大並行:",
            "Max Concurrent:",
            "最大同時数:",
            "최대 동시:",
        );
        let row_w = ui.available_width();
        let chip_spacing = 6.0;
        let kpi_key = (lang, active_count, queued_count, paused_count, failed_count);
        let kpi_cache_id = ui.id().with("queue_kpi_widths_cache");
        let (chips_w, conc_label_w) = if let Some((cached_key, cw, lw)) = ui
            .ctx()
            .data(|d| d.get_temp::<((AppLanguage, usize, usize, usize, usize), f32, f32)>(kpi_cache_id))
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
                    conc_label.to_string(),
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
            ui.label(RichText::new(conc_label).size(12.0).color(palette.text_secondary));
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
            child_ui.label(
                RichText::new(tr(
                    lang,
                    "实时总速率",
                    "即時總速率",
                    "Total Speed",
                    "合計速度",
                    "실시간 총 속도",
                ))
                .size(11.0)
                .color(palette.text_muted),
            );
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
            let dl_tab_lbl = match lang {
                AppLanguage::ZhCn => format!("下载中 ({downloading_tab_count})"),
                AppLanguage::ZhTw => format!("下載中 ({downloading_tab_count})"),
                AppLanguage::En => format!("Active ({downloading_tab_count})"),
                AppLanguage::Ja => format!("ダウンロード中 ({downloading_tab_count})"),
                AppLanguage::Ko => format!("다운로드 중 ({downloading_tab_count})"),
            };
            let (dl_clicked, dl_rect) = connected_sub_tab(
                ui,
                palette,
                &dl_tab_lbl,
                state.sub_tab == QueueSubTab::Downloading,
                118.0,
            );
            if dl_clicked {
                state.sub_tab = QueueSubTab::Downloading;
            }
            if state.sub_tab == QueueSubTab::Downloading {
                selected_tab_rect = dl_rect;
            }

            let done_tab_lbl = match lang {
                AppLanguage::ZhCn => format!("已完成 ({done_count})"),
                AppLanguage::ZhTw => format!("已完成 ({done_count})"),
                AppLanguage::En => format!("Completed ({done_count})"),
                AppLanguage::Ja => format!("完了 ({done_count})"),
                AppLanguage::Ko => format!("완료됨 ({done_count})"),
            };
            let (done_clicked, done_rect) = connected_sub_tab(
                ui,
                palette,
                &done_tab_lbl,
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
                let search_hint = tr(
                    lang,
                    "按标题或 URL 搜索...",
                    "依標題或 URL 搜尋...",
                    "Search by title or URL...",
                    "タイトルまたは URL で検索...",
                    "제목 또는 URL로 검색...",
                );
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
                                    .hint_text(search_hint),
                            );
                            attach_text_edit_context_menu(&resp, search, false);
                        };
                        let render_actions_rtl = |ui: &mut egui::Ui, actions: &mut Vec<QueueAction>| {
                            if secondary_button_enabled(ui, palette, tr(lang, "全部重试", "全部重試", "Retry All", "すべて再試行", "모두 재시도"), can_retry_failed).clicked() {
                                actions.push(QueueAction::RetryAllFailed);
                            }
                            if secondary_button_enabled(ui, palette, tr(lang, "全部继续", "全部繼續", "Resume All", "すべて再開", "모두 재개"), can_resume_paused).clicked() {
                                actions.push(QueueAction::ResumeAllPaused);
                            }
                            if secondary_button_enabled(ui, palette, tr(lang, "全部暂停", "全部暫停", "Pause All", "すべて一時停止", "모두 일시 중지"), can_pause_all).clicked() {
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
                                    .hint_text(search_hint),
                            );
                            attach_text_edit_context_menu(&resp, search, false);
                        };
                        let render_actions_rtl =
                            |ui: &mut egui::Ui, actions: &mut Vec<QueueAction>, pending_confirm: &mut bool| {
                                if danger_button_enabled(ui, palette, tr(lang, "清空已完成", "清空已完成", "Clear Completed", "完了済みを消去", "완료 항목 지우기"), has_completed).clicked() {
                                    *pending_confirm = true;
                                }
                                if secondary_button(ui, palette, tr(lang, "刷新", "重新整理", "Refresh", "更新", "새로 고침")).clicked() {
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
                                    (
                                        tr(lang, "暂无匹配的下载记录", "無符合的下載紀錄", "No matching downloads", "一致する項目がありません", "일치하는 다운로드 기록이 없습니다"),
                                        tr(lang, "请尝试修改或清空上方检索关键字", "請嘗試修改或清空上方搜尋關鍵字", "Try adjusting or clearing the search filter above.", "検索キーワードを変更またはクリアしてください。", "검색어를 수정하거나 지워 보세요."),
                                    )
                                } else if state.sub_tab == QueueSubTab::Downloading {
                                    (
                                        tr(lang, "当前没有下载中的任务", "目前沒有下載中的任務", "No active downloads", "ダウンロード中のタスクはありません", "진행 중인 다운로드 작업이 없습니다"),
                                        tr(lang, "请在「新建与解析」页粘贴视频链接并加入下载队列", "請在「新增與解析」頁貼上影片連結並加入下載佇列", "Paste a video URL in Probe & Download to enqueue a task.", "「解析と取得」タブで URL を貼り付けてキューに追加してください。", "「새 작업 및 분석」 탭에서 URL을 붙여넣어 대기열에 추가하세요."),
                                    )
                                } else {
                                    (
                                        tr(lang, "暂无已完成的下载记录", "暫無已完成的下載紀錄", "No completed downloads", "完了済みのダウンロードはありません", "완료된 다운로드 기록이 없습니다"),
                                        tr(lang, "任务下载完成后会自动移动到此处", "任務下載完成後會自動移動到此處", "Completed tasks will automatically appear here.", "完了したタスクは自動的にこちらへ移動します。", "다운로드가 완료되면 자동으로 여기에 표시됩니다."),
                                    )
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
                                tr(lang, "已存在/跳过", "已存在/略過", "Skipped (Exists)", "スキップ(既存)", "건너뜀(기존)").to_string()
                            } else if is_preserved_master {
                                tr(lang, "已保留原片", "已保留原片", "Master Preserved", "元ファイル保持", "원본 유지").to_string()
                            } else {
                                task.status.display_label(lang)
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
                                tr(lang, "直链原文件", "直連原檔案", "Direct File", "直リンク元ファイル", "직접 링크 원본").to_string()
                            } else {
                                task.options.format_summary(lang)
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
                        .unwrap_or_else(|| tr(lang, "未知", "未知", "Unknown", "不明", "알 수 없음").to_string());
                    let size_lbl = tr(lang, "大小", "大小", "Size", "サイズ", "크기");
                    telemetry_parts.push(format!("{size_lbl}: {downloaded} / {total}"));
                }

                if let Some(spd) = display_speed {
                    let spd_lbl = tr(lang, "速度", "速度", "Speed", "速度", "속도");
                    telemetry_parts.push(format!("{spd_lbl}: {}", format_speed(spd)));
                }
                if matches!(task.status, TaskStatus::Completed) {
                    if let Some(done_at) = task.completed_at {
                        let elapsed = (done_at - task.created_at).num_seconds().max(0) as f64;
                        let local_done = done_at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S");
                        let dur = format_duration(elapsed);
                        telemetry_parts.push(match lang {
                            AppLanguage::ZhCn => format!("完成于 {local_done} (耗时 {dur})"),
                            AppLanguage::ZhTw => format!("完成於 {local_done} (耗時 {dur})"),
                            AppLanguage::En => format!("Done at {local_done} ({dur})"),
                            AppLanguage::Ja => format!("{local_done} に完了 (所要 {dur})"),
                            AppLanguage::Ko => format!("{local_done} 완료 (소요 {dur})"),
                        });
                    }
                } else if let Some(eta) = display_eta {
                    let eta_lbl = tr(lang, "剩余", "剩餘", "ETA", "残り", "남은 시간");
                    telemetry_parts.push(format!("{eta_lbl}: {}", format_eta(eta)));
                }
                if let (Some(fi), Some(fc)) =
                    (task.progress.fragment_index, task.progress.fragment_count)
                {
                    let frag_lbl = tr(lang, "分片", "分片", "Frag", "断片", "조각");
                    telemetry_parts.push(format!("{frag_lbl}: {fi}/{fc}"));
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
                        match lang {
                            AppLanguage::ZhCn => format!("收起日志 ({}行)", task.logs.len()),
                            AppLanguage::ZhTw => format!("收合日誌 ({}行)", task.logs.len()),
                            AppLanguage::En => format!("Hide Logs ({})", task.logs.len()),
                            AppLanguage::Ja => format!("ログを閉じる ({}行)", task.logs.len()),
                            AppLanguage::Ko => format!("로그 숨기기 ({}줄)", task.logs.len()),
                        }
                    } else {
                        match lang {
                            AppLanguage::ZhCn => format!("日志 ({}行)", task.logs.len()),
                            AppLanguage::ZhTw => format!("日誌 ({}行)", task.logs.len()),
                            AppLanguage::En => format!("Logs ({})", task.logs.len()),
                            AppLanguage::Ja => format!("ログ ({}行)", task.logs.len()),
                            AppLanguage::Ko => format!("로그 ({}줄)", task.logs.len()),
                        }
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
                            if danger_button(ui, palette, tr(lang, "取消", "取消", "Cancel", "キャンセル", "취소")).clicked() {
                                actions.push(QueueAction::Cancel(task.id));
                            }
                            if secondary_button(ui, palette, tr(lang, "暂停", "暫停", "Pause", "一時停止", "일시 중지")).clicked() {
                                actions.push(QueueAction::Pause(task.id));
                            }
                            if queued_count > 1
                                && first_queued_id != Some(task.id)
                                && secondary_button(ui, palette, tr(lang, "优先下载", "優先下載", "Prioritize", "優先", "우선"))
                                    .on_hover_text(tr(
                                        lang,
                                        "移至排队最前方，不中断正在下载的任务",
                                        "移至排隊最前方，不中斷正在下載的任務",
                                        "Move to front of queue without interrupting active downloads.",
                                        "実行中のタスクを中断せずキューの先頭へ移動します。",
                                        "진행 중인 다운로드를 중단하지 않고 대기열 맨 앞으로 이동합니다.",
                                    ))
                                    .clicked()
                            {
                                actions.push(QueueAction::Prioritize(task.id));
                            }
                        }
                        TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::PostProcessing(_) => {
                            if danger_button(ui, palette, tr(lang, "取消", "取消", "Cancel", "キャンセル", "취소")).clicked() {
                                actions.push(QueueAction::Cancel(task.id));
                            }
                            if secondary_button(ui, palette, tr(lang, "暂停", "暫停", "Pause", "一時停止", "일시 중지")).clicked() {
                                actions.push(QueueAction::Pause(task.id));
                            }
                        }
                        TaskStatus::Paused | TaskStatus::Failed(_) => {
                            if danger_button(ui, palette, tr(lang, "移除", "移除", "Remove", "削除", "제거")).clicked() {
                                actions.push(QueueAction::Remove(task.id));
                            }
                            let resume_label = if matches!(task.status, TaskStatus::Paused) {
                                tr(lang, "继续", "繼續", "Resume", "再開", "계속")
                            } else {
                                tr(lang, "重试", "重試", "Retry", "再試行", "재시도")
                            };
                            if primary_button(ui, palette, resume_label).clicked() {
                                actions.push(QueueAction::ResumeOrRetry(task.id));
                            }
                            if queued_count > 0
                                && secondary_button(ui, palette, tr(lang, "优先下载", "優先下載", "Prioritize", "優先", "우선"))
                                    .on_hover_text(tr(
                                        lang,
                                        "优先恢复并移至排队最前方，不中断正在下载的任务",
                                        "優先恢復並移至排隊最前方，不中斷正在下載的任務",
                                        "Resume and move to front of queue without interrupting active downloads.",
                                        "実行中のタスクを中断せず優先的に先頭へ移動して再開します。",
                                        "진행 중인 작업을 중단하지 않고 대기열 맨 앞으로 이동하여 재개합니다.",
                                    ))
                                    .clicked()
                            {
                                actions.push(QueueAction::Prioritize(task.id));
                            }
                        }
                        TaskStatus::FileLocked { temp_path, .. } => {
                            if danger_button(ui, palette, tr(lang, "移除", "移除", "Remove", "削除", "제거")).clicked() {
                                actions.push(QueueAction::Remove(task.id));
                            }
                            if secondary_button(ui, palette, tr(lang, "重试覆盖", "重試覆寫", "Retry Overwrite", "上書き再試行", "덮어쓰기 재시도")).clicked() {
                                actions.push(QueueAction::RetryOverwriteLocked(task.id));
                            }
                            if temp_path.as_ref().is_some_and(|p| p.exists()) {
                                if secondary_button(ui, palette, tr(lang, "另存为...", "另存為...", "Save As...", "名前を付けて保存...", "다른 이름으로 저장...")).clicked() {
                                    actions.push(QueueAction::SaveTempAs(task.id));
                                }
                                if primary_button(ui, palette, tr(lang, "自动另存为 (1)", "自動另存為 (1)", "Auto Save (1)", "自動別名保存 (1)", "자동 별도 저장 (1)")).clicked() {
                                    actions.push(QueueAction::SaveTempAutoRename(task.id));
                                }
                            }
                        }
                        TaskStatus::Completed => {
                            if danger_button(ui, palette, tr(lang, "移除", "移除", "Remove", "削除", "제거")).clicked() {
                                actions.push(QueueAction::Remove(task.id));
                            }
                            if let Some(path) = &task.output_path {
                                let file_exists = *state
                                    .completed_file_exists
                                    .entry(task.id)
                                    .or_insert_with(|| path.exists());
                                if file_exists {
                                    if secondary_button(ui, palette, tr(lang, "打开目录", "開啟目錄", "Open Folder", "フォルダを開く", "폴더 열기")).clicked() {
                                        actions.push(QueueAction::RevealInExplorer(path.clone()));
                                    }
                                    if primary_button(ui, palette, tr(lang, "打开文件", "開啟檔案", "Open File", "ファイルを開く", "파일 열기")).clicked() {
                                        actions.push(QueueAction::OpenFile(path.clone()));
                                    }
                                } else {
                                    badge(ui, tr(lang, "文件不存在", "檔案不存在", "File Missing", "ファイルなし", "파일 없음"), palette.text_muted, palette.bg_card_elevated);
                                }
                            } else if secondary_button(ui, palette, tr(lang, "打开输出文件夹", "開啟輸出資料夾", "Open Output Folder", "保存先を開く", "출력 폴더 열기")).clicked() {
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
                            let path_lbl = tr(lang, "输出路径", "輸出路徑", "Output", "出力先", "저장 경로");
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("{path_lbl}: {path_str}"))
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
                                    match lang {
                                        AppLanguage::ZhCn => format!(
                                            "目标文件正被其他程序占用（可能正在播放中），无法覆盖：{}\n新视频已下载至临时文件，可直接点击「自动另存为 (1)」或「另存为...」保存，无需重新下载。",
                                            target_path.display()
                                        ),
                                        AppLanguage::ZhTw => format!(
                                            "目標檔案正被其他程式佔用（可能正在播放中），無法覆寫：{}\n新影片已下載至暫存檔，可直接點擊「自動另存為 (1)」或「另存為...」儲存，無需重新下載。",
                                            target_path.display()
                                        ),
                                        AppLanguage::En => format!(
                                            "Target file is locked by another program and cannot be overwritten: {}\nThe new file is saved in a temp location. Click \"Auto Save (1)\" or \"Save As...\" without re-downloading.",
                                            target_path.display()
                                        ),
                                        AppLanguage::Ja => format!(
                                            "保存先ファイルが他のプログラムで使用中のため上書きできません：{}\n新しいファイルは一時保存済みです。再ダウンロード不要で「自動別名保存 (1)」または「名前を付けて保存...」で保存できます。",
                                            target_path.display()
                                        ),
                                        AppLanguage::Ko => format!(
                                            "대상 파일이 다른 프로그램에서 사용 중이어서 덮어쓸 수 없습니다: {}\n새 파일은 임시 위치에 저장되었습니다. 다시 다운로드하지 않고 '자동 별도 저장 (1)' 또는 '다른 이름으로 저장...'을 누르세요.",
                                            target_path.display()
                                        ),
                                    }
                                } else {
                                    match lang {
                                        AppLanguage::ZhCn => format!(
                                            "目标文件正被其他程序占用，无法写入：{}。请先关闭占用程序后点击「重试覆盖」。",
                                            target_path.display()
                                        ),
                                        AppLanguage::ZhTw => format!(
                                            "目標檔案正被其他程式佔用，無法寫入：{}。請先關閉佔用程式後點擊「重試覆寫」。",
                                            target_path.display()
                                        ),
                                        AppLanguage::En => format!(
                                            "Target file is locked by another program: {}. Close the locking app and click \"Retry Overwrite\".",
                                            target_path.display()
                                        ),
                                        AppLanguage::Ja => format!(
                                            "保存先ファイルが他のプログラムで使用中です：{}。使用中のアプリを閉じて「上書き再試行」をクリックしてください。",
                                            target_path.display()
                                        ),
                                        AppLanguage::Ko => format!(
                                            "대상 파일이 다른 프로그램에서 사용 중입니다: {}. 사용 중인 앱을 닫고 '덮어쓰기 재시도'를 누르세요.",
                                            target_path.display()
                                        ),
                                    }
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
                        if render_error_banner(
                            ui,
                            palette,
                            tr(lang, "失败原因", "失敗原因", "Failure Reason", "失敗理由", "실패 원인"),
                            err,
                            ("queue_err", task.id),
                        ) {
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
                                            RichText::new(tr(
                                                lang,
                                                "等待进程日志输出...",
                                                "等待行程日誌輸出...",
                                                "Waiting for process output...",
                                                "プロセスログの出力を待機中...",
                                                "프로세스 로그 출력 대기 중...",
                                            ))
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
                            if secondary_button(ui, palette, tr(lang, "复制日志", "複製日誌", "Copy Logs", "ログをコピー", "로그 복사")).clicked() {
                                let logs_text = task
                                    .logs
                                    .iter()
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                actions.push(QueueAction::CopyLogs(logs_text));
                            }
                            if secondary_button(ui, palette, tr(lang, "复制命令", "複製命令", "Copy Command", "コマンドをコピー", "명령어 복사")).clicked() {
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
                                        RichText::new(tr(
                                            lang,
                                            "清空已完成确认",
                                            "清空已完成確認",
                                            "Clear Completed Tasks",
                                            "完了済みタスクの消去確認",
                                            "완료 항목 지우기 확인",
                                        ))
                                        .size(16.5)
                                        .strong()
                                        .color(palette.text_primary),
                                    );
                                    ui.add_space(10.0);
                                    let confirm_desc = match lang {
                                        AppLanguage::ZhCn => format!("当前共有 {done_count} 条已完成记录，确认全部清空吗？（仅移除列表记录，不会删除本地已下载文件）"),
                                        AppLanguage::ZhTw => format!("目前共有 {done_count} 筆已完成紀錄，確定全部清空嗎？（僅移除清單紀錄，不會刪除本機已下載檔案）"),
                                        AppLanguage::En => format!("Clear all {done_count} completed entries? (Only removes list history; downloaded files on disk will not be deleted.)"),
                                        AppLanguage::Ja => format!("完了済みの記録が {done_count} 件あります。すべて消去しますか？（一覧からのみ削除され、保存済みファイルは削除されません）"),
                                        AppLanguage::Ko => format!("완료된 기록 {done_count}개를 모두 지우시겠습니까? (목록 기록만 제거되며 저장된 파일은 삭제되지 않습니다.)"),
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(confirm_desc)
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
                                        let confirm_lbl = match lang {
                                            AppLanguage::ZhCn => format!("确认清空 ({done_count} 项)"),
                                            AppLanguage::ZhTw => format!("確認清空 ({done_count} 項)"),
                                            AppLanguage::En => format!("Clear All ({done_count})"),
                                            AppLanguage::Ja => format!("すべて消去 ({done_count} 件)"),
                                            AppLanguage::Ko => format!("모두 지우기 ({done_count}개)"),
                                        };
                                        let confirm_btn = egui::Button::new(
                                            RichText::new(confirm_lbl)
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

                                        if secondary_button(ui, palette, tr(lang, "取消", "取消", "Cancel", "キャンセル", "취소")).clicked() {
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
