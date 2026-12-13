use egui::{RichText, Vec2};
use std::path::PathBuf;

use crate::config::AppConfig;
use crate::engine::binary_mgr::{APP_REPO_URL, AppUpdateInfo};
use crate::i18n::{AppLanguage, localize_runtime_text, tr};
use crate::models::{BinaryStatus, format_bytes};
use crate::ui::theme::{
    Palette, badge, card_frame, custom_progress_bar, primary_button, primary_button_enabled, secondary_button,
    secondary_button_enabled,
};

pub enum ToolboxAction {
    RedetectBinaries,
    InstallOrUpdateYtdlp,
    InstallOrUpdateFfmpeg,
    UpdateCustomYtdlp(Option<PathBuf>),
    UpdateCustomFfmpeg(Option<PathBuf>),
    CheckAppUpdate,
    DownloadAndInstallAppUpdate(String),
    OpenUrl(String),
    OpenPath(PathBuf),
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
    pub checking_app_update: bool,
    pub app_update_info: Option<AppUpdateInfo>,
    pub app_update_error: Option<String>,
    pub downloading_app_update: bool,
    pub app_update_downloaded: u64,
    pub app_update_total: Option<u64>,
    pub app_update_message: Option<String>,
}

pub struct ToolboxContext<'a> {
    pub binaries: &'a BinaryStatus,
    pub config: &'a AppConfig,
    pub render_mode: &'a str,
    pub ytdlp_in_use: bool,
    pub ffmpeg_in_use: bool,
}

pub fn render_toolbox_tab(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &mut ToolboxTabState,
    ctx: ToolboxContext<'_>,
) -> Vec<ToolboxAction> {
    let ToolboxContext {
        binaries,
        config,
        render_mode,
        ytdlp_in_use,
        ffmpeg_in_use,
    } = ctx;
    let mut actions = Vec::new();

    let lang = crate::ui::theme::ui_language(ui.ctx());

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        // 顶部页头：左侧标题，右侧「重新检测」
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr(
                    lang,
                    "内核与环境",
                    "核心與環境",
                    "Core & Environment",
                    "コアと環境",
                    "코어 및 환경",
                ))
                .size(20.0)
                .strong()
                .color(palette.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(
                    ui,
                    palette,
                    tr(lang, "重新检测", "重新偵測", "Re-detect", "再検出", "다시 감지"),
                )
                .clicked()
                {
                    actions.push(ToolboxAction::RedetectBinaries);
                }
            });
        });
        ui.add_space(8.0);

        // 分组一：应用与核心组件
        card_frame(palette)
            .inner_margin(egui::Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(tr(
                        lang,
                        "应用与核心组件",
                        "應用程式與核心元件",
                        "App & Core Components",
                        "アプリと主要コンポーネント",
                        "앱 및 핵심 구성 요소",
                    ))
                    .size(16.5)
                    .strong()
                    .color(palette.text_primary),
                );
                ui.add_space(6.0);

                // 1. WinYtdlp
                render_app_row(ui, palette, lang, state, &mut actions);
                row_divider(ui, palette);

                // 2. yt-dlp
                render_ytdlp_row(ui, palette, state, binaries, config, ytdlp_in_use, &mut actions);
                row_divider(ui, palette);

                // 3. FFmpeg
                render_ffmpeg_row(ui, palette, state, binaries, config, ffmpeg_in_use, &mut actions);
                row_divider(ui, palette);

                // 4. JS 运行时（只读检测 Node / Deno / Bun）
                render_js_runtime_row(ui, palette, lang, binaries, &mut actions);
            });

        ui.add_space(8.0);

        // 分组二：运行环境与本地数据
        card_frame(palette)
            .inner_margin(egui::Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(tr(
                        lang,
                        "运行环境与本地数据",
                        "執行環境與本機資料",
                        "Runtime & Local Data",
                        "実行環境とローカルデータ",
                        "런타임 및 로컬 데이터",
                    ))
                    .size(16.5)
                    .strong()
                    .color(palette.text_primary),
                );
                ui.add_space(6.0);

                // 图形渲染
                let is_gpu = render_mode.contains("GPU");
                let render_text = if is_gpu {
                    tr(
                        lang,
                        "● GPU 硬件加速",
                        "● GPU 硬體加速",
                        "● GPU Hardware Accelerated",
                        "● GPU ハードウェア支援",
                        "● GPU 하드웨어 가속",
                    )
                } else {
                    tr(
                        lang,
                        "● CPU 软件渲染",
                        "● CPU 軟體算繪",
                        "● CPU Software Rendering",
                        "● CPU ソフトウェア描画",
                        "● CPU 소프트웨어 렌더링",
                    )
                };
                let render_color = if is_gpu {
                    palette.success
                } else {
                    palette.text_secondary
                };
                render_env_row(
                    ui,
                    palette,
                    tr(lang, "图形渲染", "圖形算繪", "Graphics", "グラフィックス", "그래픽"),
                    |ui| {
                        ui.label(RichText::new(render_text).size(12.5).color(render_color));
                    },
                    None::<&str>,
                    || {},
                );

                row_divider(ui, palette);

                // 配置与数据目录
                let data_dir = AppConfig::app_data_dir();
                let data_dir_str = data_dir.display().to_string();
                render_env_row(
                    ui,
                    palette,
                    tr(
                        lang,
                        "配置与数据目录",
                        "設定與資料目錄",
                        "Config & Data Dir",
                        "設定・データフォルダ",
                        "설정 및 데이터 폴더",
                    ),
                    |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&data_dir_str).size(12.5).color(palette.text_primary))
                                .wrap_mode(egui::TextWrapMode::Truncate),
                        )
                        .on_hover_text(&data_dir_str);
                    },
                    Some(tr(
                        lang,
                        "打开目录",
                        "開啟目錄",
                        "Open Folder",
                        "フォルダを開く",
                        "폴더 열기",
                    )),
                    || {
                        actions.push(ToolboxAction::OpenPath(data_dir.clone()));
                    },
                );
            });
    });

    actions
}

fn render_app_row(
    ui: &mut egui::Ui,
    palette: Palette,
    lang: AppLanguage,
    state: &mut ToolboxTabState,
    actions: &mut Vec<ToolboxAction>,
) {
    let has_new_version = state.app_update_info.as_ref().is_some_and(|i| i.has_update);
    let action_width = if state.downloading_app_update {
        0.0
    } else if has_new_version {
        160.0
    } else {
        110.0
    };

    render_split_row(
        ui,
        action_width,
        actions,
        |ui, actions| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("WinYtdlp")
                        .size(16.0)
                        .strong()
                        .color(palette.text_primary),
                );
                badge(
                    ui,
                    concat!("v", env!("CARGO_PKG_VERSION")),
                    palette.text_secondary,
                    palette.bg_card_elevated,
                );
                if let Some(info) = &state.app_update_info {
                    if info.has_update {
                        let new_ver = match lang {
                            AppLanguage::ZhCn => format!("发现新版本 v{}", info.latest_version),
                            AppLanguage::ZhTw => format!("發現新版本 v{}", info.latest_version),
                            AppLanguage::En => format!("New version v{}", info.latest_version),
                            AppLanguage::Ja => format!("新バージョン v{}", info.latest_version),
                            AppLanguage::Ko => format!("새 버전 v{}", info.latest_version),
                        };
                        badge(ui, &new_ver, palette.warning, palette.warning.gamma_multiply(0.16));
                    } else {
                        badge(
                            ui,
                            tr(lang, "已是最新", "已是最新", "Up to date", "最新です", "최신 버전"),
                            palette.success,
                            palette.success.gamma_multiply(0.16),
                        );
                    }
                }
            });

            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Windows x64 · 覆盖安装保留配置与队列历史 ·",
                        "Windows x64 · 覆蓋安裝保留設定與佇列歷史 ·",
                        "Windows x64 · In-place update preserves config & queue ·",
                        "Windows x64 · 上書き更新で設定と履歴を保持 ·",
                        "Windows x64 · 덮어쓰기 업데이트 시 설정 및 기록 유지 ·",
                    ))
                    .size(12.0)
                    .color(palette.text_muted),
                );
                if text_link(ui, palette, "GitHub").clicked() {
                    actions.push(ToolboxAction::OpenUrl(APP_REPO_URL.to_string()));
                }
                ui.label(RichText::new("·").size(12.0).color(palette.text_muted));
                if text_link(ui, palette, "Releases").clicked() {
                    actions.push(ToolboxAction::OpenUrl(format!("{APP_REPO_URL}/releases")));
                }
            });

            if let Some(err) = &state.app_update_error {
                ui.add_space(2.0);
                let err_txt = match lang {
                    AppLanguage::ZhCn => format!("检查更新提示: {err}"),
                    AppLanguage::ZhTw => format!("檢查更新提示: {err}"),
                    AppLanguage::En => format!("Update check: {err}"),
                    AppLanguage::Ja => format!("更新確認: {err}"),
                    AppLanguage::Ko => format!("업데이트 확인: {err}"),
                };
                ui.label(RichText::new(err_txt).size(12.0).color(palette.warning));
            } else if let Some(msg) = &state.app_update_message {
                ui.add_space(2.0);
                ui.label(RichText::new(msg).size(12.0).color(palette.accent));
            } else if let Some(info) = &state.app_update_info
                && info.has_update
                && !info.release_notes.is_empty()
            {
                let summary: String = info.release_notes.lines().take(3).collect::<Vec<_>>().join("\n");
                ui.add_space(2.0);
                ui.label(RichText::new(summary).size(11.5).color(palette.text_muted));
            }
        },
        |ui, actions| {
            if state.downloading_app_update {
                return;
            }
            if let Some(info) = &state.app_update_info
                && info.has_update
            {
                if let Some(installer) = &info.installer_url {
                    let label = match lang {
                        AppLanguage::ZhCn => format!("一键更新 v{}", info.latest_version),
                        AppLanguage::ZhTw => format!("一鍵更新 v{}", info.latest_version),
                        AppLanguage::En => format!("Update v{}", info.latest_version),
                        AppLanguage::Ja => format!("更新 v{}", info.latest_version),
                        AppLanguage::Ko => format!("업데이트 v{}", info.latest_version),
                    };
                    if primary_button(ui, palette, &label).clicked() {
                        actions.push(ToolboxAction::DownloadAndInstallAppUpdate(installer.clone()));
                    }
                } else {
                    let label = match lang {
                        AppLanguage::ZhCn => format!("前往下载 v{}", info.latest_version),
                        AppLanguage::ZhTw => format!("前往下載 v{}", info.latest_version),
                        AppLanguage::En => format!("Download v{}", info.latest_version),
                        AppLanguage::Ja => format!("ダウンロード v{}", info.latest_version),
                        AppLanguage::Ko => format!("다운로드 v{}", info.latest_version),
                    };
                    if primary_button(ui, palette, &label).clicked() {
                        actions.push(ToolboxAction::OpenUrl(info.release_url.clone()));
                    }
                }
            } else {
                let check_label = if state.checking_app_update {
                    tr(
                        lang,
                        "正在检查...",
                        "正在檢查...",
                        "Checking...",
                        "確認中...",
                        "확인 중...",
                    )
                } else {
                    tr(
                        lang,
                        "检查更新",
                        "檢查更新",
                        "Check Updates",
                        "更新を確認",
                        "업데이트 확인",
                    )
                };
                if secondary_button_enabled(ui, palette, check_label, !state.checking_app_update).clicked() {
                    actions.push(ToolboxAction::CheckAppUpdate);
                }
            }
        },
    );

    if state.downloading_app_update {
        ui.add_space(8.0);
        let pct = state
            .app_update_total
            .map(|t| ((state.app_update_downloaded as f64 / t.max(1) as f64) * 100.0) as f32)
            .unwrap_or(0.0);
        let prefix = tr(
            lang,
            "正在下载安装程序",
            "正在下載安裝程式",
            "Downloading installer",
            "インストーラーをダウンロード中",
            "설치 프로그램 다운로드 중",
        );
        let txt = match state.app_update_total {
            Some(t) => format!(
                "{prefix}: {pct:.1}% ({} / {})",
                format_bytes(state.app_update_downloaded),
                format_bytes(t)
            ),
            None => format!("{prefix}: {}", format_bytes(state.app_update_downloaded)),
        };
        custom_progress_bar(ui, palette, pct, palette.accent, &txt);
    }
}

fn render_ytdlp_row(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &ToolboxTabState,
    binaries: &BinaryStatus,
    config: &AppConfig,
    ytdlp_in_use: bool,
    actions: &mut Vec<ToolboxAction>,
) {
    let lang = crate::ui::theme::ui_language(ui.ctx());
    let has_custom = config.custom_ytdlp_path.is_some();
    let action_width = if state.installing_ytdlp {
        0.0
    } else if has_custom {
        280.0
    } else {
        195.0
    };

    render_split_row(
        ui,
        action_width,
        actions,
        |ui, actions| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("yt-dlp").size(16.0).strong().color(palette.text_primary));
                if binaries.ytdlp_path.is_some() {
                    badge(
                        ui,
                        tr(lang, "已就绪", "已就緒", "Ready", "準備完了", "준비됨"),
                        palette.success,
                        palette.success.gamma_multiply(0.16),
                    );
                } else {
                    badge(
                        ui,
                        tr(lang, "未安装", "未安裝", "Not Installed", "未インストール", "미설치"),
                        palette.warning,
                        palette.warning.gamma_multiply(0.16),
                    );
                }
                if let Some(ver) = &binaries.ytdlp_version {
                    let label = format!("v{}", ver.trim_start_matches(['v', 'V']));
                    badge(ui, &label, palette.text_secondary, palette.bg_card_elevated);
                }
            });

            ui.add_space(2.0);
            if let Some(path) = &binaries.ytdlp_path {
                let path_str = path.display().to_string();
                let src = localize_runtime_text(&binaries.ytdlp_source, lang);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(
                        RichText::new(format!("{src} · {path_str}"))
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                    if let Some(parent) = path.parent()
                        && text_link(
                            ui,
                            palette,
                            tr(
                                lang,
                                "打开目录",
                                "開啟目錄",
                                "Open Folder",
                                "フォルダを開く",
                                "폴더 열기",
                            ),
                        )
                        .clicked()
                    {
                        actions.push(ToolboxAction::OpenPath(parent.to_path_buf()));
                    }
                });
            } else {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "未安装 · 用于解析 YouTube、Bilibili 等站点媒体信息与音视频流",
                        "未安裝 · 用於解析 YouTube、Bilibili 等網站媒體資訊與影音串流",
                        "Not installed · Required for probing YouTube, Bilibili, and media streams",
                        "未インストール · YouTube や Bilibili などの動画解析・取得に必要です",
                        "미설치 · YouTube, Bilibili 등의 미디어 정보 및 스트림 분석에 필요합니다",
                    ))
                    .size(12.0)
                    .color(palette.text_muted),
                );
            }

            if let Some(msg) = &state.install_message {
                ui.add_space(2.0);
                ui.label(RichText::new(msg).size(12.0).color(palette.accent));
            }
        },
        |ui, actions| {
            if state.installing_ytdlp {
                return;
            }
            if has_custom
                && secondary_button(
                    ui,
                    palette,
                    tr(
                        lang,
                        "恢复托管",
                        "還原託管",
                        "Use Managed",
                        "管理版に戻す",
                        "관리 버전 사용",
                    ),
                )
                .clicked()
            {
                actions.push(ToolboxAction::UpdateCustomYtdlp(None));
            }
            if secondary_button(
                ui,
                palette,
                tr(
                    lang,
                    "指定路径...",
                    "指定路徑...",
                    "Custom Path...",
                    "パス指定...",
                    "경로 지정...",
                ),
            )
            .clicked()
                && let Some(file) = rfd::FileDialog::new().add_filter("Executable", &["exe"]).pick_file()
            {
                actions.push(ToolboxAction::UpdateCustomYtdlp(Some(file)));
            }
            let btn_text = if binaries.ytdlp_path.is_some() {
                tr(lang, "更新", "更新", "Update", "更新", "업데이트")
            } else {
                tr(lang, "一键安装", "一鍵安裝", "Install", "インストール", "설치")
            };
            if primary_button_enabled(ui, palette, btn_text, !ytdlp_in_use)
                .on_disabled_hover_text(tr(
                    lang,
                    "解析或下载任务运行中，请等待完成后再更新",
                    "解析或下載任務執行中，請等待完成後再更新",
                    "Probe or download in progress; wait for completion before updating.",
                    "解析・ダウンロード実行中です。完了後に更新してください。",
                    "분석 또는 다운로드 작업이 진행 중입니다. 완료 후 업데이트하세요.",
                ))
                .clicked()
            {
                actions.push(ToolboxAction::InstallOrUpdateYtdlp);
            }
        },
    );

    if state.installing_ytdlp {
        ui.add_space(8.0);
        let pct = state
            .install_total
            .map(|t| ((state.install_downloaded as f64 / t.max(1) as f64) * 100.0) as f32)
            .unwrap_or(0.0);
        let prefix = tr(
            lang,
            "正在下载 yt-dlp.exe",
            "正在下載 yt-dlp.exe",
            "Downloading yt-dlp.exe",
            "yt-dlp.exe をダウンロード中",
            "yt-dlp.exe 다운로드 중",
        );
        let txt = match state.install_total {
            Some(t) => format!(
                "{prefix}: {pct:.1}% ({} / {})",
                format_bytes(state.install_downloaded),
                format_bytes(t)
            ),
            None => format!("{prefix}: {}", format_bytes(state.install_downloaded)),
        };
        custom_progress_bar(ui, palette, pct, palette.accent, &txt);
    }
}

fn render_ffmpeg_row(
    ui: &mut egui::Ui,
    palette: Palette,
    state: &ToolboxTabState,
    binaries: &BinaryStatus,
    config: &AppConfig,
    ffmpeg_in_use: bool,
    actions: &mut Vec<ToolboxAction>,
) {
    let lang = crate::ui::theme::ui_language(ui.ctx());
    let has_custom = config.custom_ffmpeg_path.is_some();
    let action_width = if state.installing_ffmpeg {
        0.0
    } else if has_custom {
        280.0
    } else {
        195.0
    };

    render_split_row(
        ui,
        action_width,
        actions,
        |ui, actions| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("FFmpeg").size(16.0).strong().color(palette.text_primary));
                if binaries.ffmpeg_path.is_some() {
                    badge(
                        ui,
                        tr(lang, "已就绪", "已就緒", "Ready", "準備完了", "준비됨"),
                        palette.success,
                        palette.success.gamma_multiply(0.16),
                    );
                } else {
                    badge(
                        ui,
                        tr(lang, "未安装", "未安裝", "Not Installed", "未インストール", "미설치"),
                        palette.warning,
                        palette.warning.gamma_multiply(0.16),
                    );
                }
                if let Some(ver) = &binaries.ffmpeg_version {
                    let clean_ver = ver.strip_prefix("ffmpeg version ").unwrap_or(ver);
                    badge(ui, clean_ver, palette.text_secondary, palette.bg_card_elevated);
                }
            });

            ui.add_space(2.0);
            if let Some(path) = &binaries.ffmpeg_path {
                let path_str = path.display().to_string();
                let src = localize_runtime_text(&binaries.ffmpeg_source, lang);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(
                        RichText::new(format!("{src} · {path_str}"))
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                    if let Some(parent) = path.parent()
                        && text_link(
                            ui,
                            palette,
                            tr(
                                lang,
                                "打开目录",
                                "開啟目錄",
                                "Open Folder",
                                "フォルダを開く",
                                "폴더 열기",
                            ),
                        )
                        .clicked()
                    {
                        actions.push(ToolboxAction::OpenPath(parent.to_path_buf()));
                    }
                });
            } else {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "未安装 · 用于 1080p/4K 音视频合并、转码与字幕封面内嵌",
                        "未安裝 · 用於 1080p/4K 影音合併、轉碼與字幕封面內嵌",
                        "Not installed · Required for 1080p/4K muxing, transcoding, and embedding",
                        "未インストール · 1080p/4K 結合・変換・字幕やサムネイル埋め込みに必要です",
                        "미설치 · 1080p/4K 영상·음성 병합, 변환 및 자막·썸네일 삽입에 필요합니다",
                    ))
                    .size(12.0)
                    .color(palette.text_muted),
                );
            }

            if let Some(msg) = &state.ffmpeg_install_message {
                ui.add_space(2.0);
                ui.label(RichText::new(msg).size(12.0).color(palette.accent));
            }
        },
        |ui, actions| {
            if state.installing_ffmpeg {
                return;
            }
            if has_custom
                && secondary_button(
                    ui,
                    palette,
                    tr(
                        lang,
                        "恢复托管",
                        "還原託管",
                        "Use Managed",
                        "管理版に戻す",
                        "관리 버전 사용",
                    ),
                )
                .clicked()
            {
                actions.push(ToolboxAction::UpdateCustomFfmpeg(None));
            }
            if secondary_button(
                ui,
                palette,
                tr(
                    lang,
                    "指定路径...",
                    "指定路徑...",
                    "Custom Path...",
                    "パス指定...",
                    "경로 지정...",
                ),
            )
            .clicked()
                && let Some(file) = rfd::FileDialog::new().add_filter("Executable", &["exe"]).pick_file()
            {
                actions.push(ToolboxAction::UpdateCustomFfmpeg(Some(file)));
            }
            let btn_text = if binaries.ffmpeg_path.is_some() {
                tr(lang, "更新", "更新", "Update", "更新", "업데이트")
            } else {
                tr(lang, "一键安装", "一鍵安裝", "Install", "インストール", "설치")
            };
            if primary_button_enabled(ui, palette, btn_text, !ffmpeg_in_use)
                .on_disabled_hover_text(tr(
                    lang,
                    "下载或后处理任务运行中，请等待完成后再更新",
                    "下載或後處理任務執行中，請等待完成後再更新",
                    "Download or post-processing in progress; wait for completion before updating.",
                    "ダウンロードまたは後処理が実行中です。完了後に更新してください。",
                    "다운로드 또는 후처리 작업이 진행 중입니다. 완료 후 업데이트하세요.",
                ))
                .clicked()
            {
                actions.push(ToolboxAction::InstallOrUpdateFfmpeg);
            }
        },
    );

    if state.installing_ffmpeg {
        ui.add_space(8.0);
        let pct = state
            .ffmpeg_install_total
            .map(|t| ((state.ffmpeg_install_downloaded as f64 / t.max(1) as f64) * 100.0) as f32)
            .unwrap_or(0.0);
        let stage = if state.ffmpeg_install_stage.is_empty() {
            std::borrow::Cow::Borrowed(tr(
                lang,
                "正在下载 ffmpeg",
                "正在下載 ffmpeg",
                "Downloading ffmpeg",
                "ffmpeg をダウンロード中",
                "ffmpeg 다운로드 중",
            ))
        } else {
            localize_runtime_text(&state.ffmpeg_install_stage, lang)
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
    }
}

fn render_js_runtime_row(
    ui: &mut egui::Ui,
    palette: Palette,
    lang: AppLanguage,
    binaries: &BinaryStatus,
    actions: &mut Vec<ToolboxAction>,
) {
    let title = binaries.js_runtime_name.as_deref().unwrap_or_else(|| {
        tr(
            lang,
            "JS 运行时",
            "JS 執行環境",
            "JS Runtime",
            "JS ランタイム",
            "JS 런타임",
        )
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(title).size(16.0).strong().color(palette.text_primary));
        if binaries.js_runtime_path.is_some() {
            badge(
                ui,
                tr(lang, "已就绪", "已就緒", "Ready", "準備完了", "준비됨"),
                palette.success,
                palette.success.gamma_multiply(0.16),
            );
        } else {
            badge(
                ui,
                tr(lang, "未检测到", "未偵測到", "Not Detected", "未検出", "감지되지 않음"),
                palette.warning,
                palette.warning.gamma_multiply(0.16),
            );
        }
        if let Some(ver) = &binaries.js_runtime_version {
            badge(
                ui,
                &format!("v{}", ver.trim_start_matches(['v', 'V'])),
                palette.text_secondary,
                palette.bg_card_elevated,
            );
        }
    });

    ui.add_space(2.0);
    if let Some(path) = &binaries.js_runtime_path {
        let path_str = path.display().to_string();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let info_text = match lang {
                AppLanguage::ZhCn => format!("系统环境 · {path_str} · 用于解析 YouTube 等站点的 JS 加密挑战"),
                AppLanguage::ZhTw => format!("系統環境 · {path_str} · 用於解析 YouTube 等站台的 JS 加密挑戰"),
                AppLanguage::En => format!("System PATH · {path_str} · Solves JS challenges on YouTube, etc."),
                AppLanguage::Ja => format!("システム環境 · {path_str} · YouTube などの JS 暗号化チャレンジ解析に使用"),
                AppLanguage::Ko => format!("시스템 환경 · {path_str} · YouTube 등의 JS 암호화 챌린지 해결에 사용"),
            };
            ui.label(RichText::new(info_text).size(12.0).color(palette.text_muted));
            if let Some(parent) = path.parent()
                && text_link(
                    ui,
                    palette,
                    tr(
                        lang,
                        "打开目录",
                        "開啟目錄",
                        "Open Folder",
                        "フォルダを開く",
                        "폴더 열기",
                    ),
                )
                .clicked()
            {
                actions.push(ToolboxAction::OpenPath(parent.to_path_buf()));
            }
        });
    } else {
        ui.label(
            RichText::new(tr(
                lang,
                "未在系统 PATH 中检测到 Deno / Node.js / Bun，YouTube 等站点的 JS 加密挑战解析可能受限",
                "未在系統 PATH 中偵測到 Deno / Node.js / Bun，YouTube 等站台的 JS 加密挑戰解析可能受限",
                "Deno / Node.js / Bun not found in PATH; JS challenge extraction on YouTube may be limited.",
                "PATH に Deno / Node.js / Bun が見つかりません。YouTube などの解析が制限される場合があります。",
                "PATH에서 Deno / Node.js / Bun을 찾을 수 없어 YouTube 등의 분석이 제한될 수 있습니다.",
            ))
            .size(12.0)
            .color(palette.text_muted),
        );
    }
}

/// 宽屏左右对齐、窄屏上下堆叠的自适应组件行。
/// `render_right` 内部按 `right_to_left` 布局渲染，调用方需按「从右到左」的顺序添加按钮。
fn render_split_row(
    ui: &mut egui::Ui,
    right_reserve_width: f32,
    actions: &mut Vec<ToolboxAction>,
    render_left: impl FnOnce(&mut egui::Ui, &mut Vec<ToolboxAction>),
    render_right: impl FnOnce(&mut egui::Ui, &mut Vec<ToolboxAction>),
) {
    let avail_w = ui.available_width();
    if avail_w >= 620.0 || right_reserve_width <= 0.0 {
        ui.horizontal(|ui| {
            let left_w = if right_reserve_width > 0.0 {
                (avail_w - right_reserve_width - 16.0).max(200.0)
            } else {
                avail_w
            };
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(left_w);
                    render_left(ui, actions);
                },
            );
            if right_reserve_width > 0.0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    render_right(ui, actions);
                });
            }
        });
    } else {
        render_left(ui, actions);
        if right_reserve_width > 0.0 {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                render_right(ui, actions);
            });
        }
    }
}

fn render_env_row(
    ui: &mut egui::Ui,
    palette: Palette,
    label: &str,
    render_value: impl FnOnce(&mut egui::Ui),
    action_label: Option<&str>,
    on_action: impl FnOnce(),
) {
    let avail_w = ui.available_width();
    if avail_w >= 540.0 {
        let label_w = 148.0;
        let btn_w = if action_label.is_some() { 116.0 } else { 0.0 };
        let val_w = (avail_w - label_w - btn_w - 16.0).max(120.0);

        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(label_w, 0.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(RichText::new(label).size(12.5).color(palette.text_secondary));
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(val_w, 0.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(val_w);
                    render_value(ui);
                },
            );
            if let Some(btn_lbl) = action_label {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, palette, btn_lbl).clicked() {
                        on_action();
                    }
                });
            }
        });
    } else {
        ui.label(RichText::new(label).size(12.5).color(palette.text_secondary));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let btn_w = if action_label.is_some() { 96.0 } else { 0.0 };
            let val_w = (avail_w - btn_w - 8.0).max(120.0);
            ui.allocate_ui_with_layout(
                Vec2::new(val_w, 0.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(val_w);
                    render_value(ui);
                },
            );
            if let Some(btn_lbl) = action_label {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, palette, btn_lbl).clicked() {
                        on_action();
                    }
                });
            }
        });
    }
}

fn row_divider(ui: &mut egui::Ui, palette: Palette) {
    ui.add_space(3.0);
    let rect = ui.allocate_space(Vec2::new(ui.available_width(), 1.0)).1;
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        egui::Stroke::new(1.0_f32, palette.border.gamma_multiply(0.6)),
    );
    ui.add_space(3.0);
}

fn text_link(ui: &mut egui::Ui, palette: Palette, label: &str) -> egui::Response {
    let resp = ui
        .add(
            egui::Label::new(RichText::new(label).size(12.0).color(palette.accent))
                .wrap_mode(egui::TextWrapMode::Extend)
                .sense(egui::Sense::click()),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        let rect = resp.rect;
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            egui::Stroke::new(1.0_f32, palette.accent),
        );
    }
    resp
}
