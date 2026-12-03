#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod command_builder;
mod config;
mod engine;
mod models;
mod progress_parser;
mod storage;
mod ui;

use crate::cli::{CliDecision, parse_cli_or_gui, run_cli_mode};
use crate::config::AppConfig;
use crate::ui::WinYtdlpApp;

struct LocalChronoTimer;

impl tracing_subscriber::fmt::time::FormatTime for LocalChronoTimer {
    fn format_time(&self, w: &mut tracing_subscriber::fmt::format::Writer<'_>) -> std::fmt::Result {
        write!(w, "{}", chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f%:z"))
    }
}

#[cfg(windows)]
fn attach_parent_console_if_cli() {
    if std::env::args_os().len() > 1 {
        unsafe extern "system" {
            fn AttachConsole(dw_process_id: u32) -> i32;
        }
        const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn write_crash_log(msg: &str) {
    let dir = AppConfig::app_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let log_path = dir.join("crash.log");
    let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let entry = format!("[{timestamp}] {msg}\n");
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .and_then(|mut f| std::io::Write::write_all(&mut f, entry.as_bytes()));
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = format!("PANIC: {info}");
        write_crash_log(&msg);
        default_hook(info);
    }));
}

fn load_window_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/window_icon.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn build_viewport_builder() -> egui::ViewportBuilder {
    let mut builder = egui::ViewportBuilder::default()
        .with_title("WinYtdlp")
        .with_inner_size([1240.0, 820.0])
        .with_min_inner_size([997.0, 640.0]);
    if let Some(icon) = load_window_icon() {
        builder = builder.with_icon(std::sync::Arc::new(icon));
    }
    builder
}

fn launch_cpu_software_gui() -> anyhow::Result<()> {
    let settings =
        egui_software_backend::SoftwareBackendAppConfiguration::new().viewport_builder(build_viewport_builder());

    egui_software_backend::run_app_with_software_backend(settings, |ctx| {
        WinYtdlpApp::init_with_ctx(&ctx, "CPU 软件渲染")
    })
    .map_err(|e| anyhow::anyhow!("CPU 软件渲染启动失败: {e}"))
}

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    attach_parent_console_if_cli();

    install_panic_hook();

    tracing_subscriber::fmt()
        .with_timer(LocalChronoTimer)
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    match parse_cli_or_gui() {
        CliDecision::RunCli(args) => run_cli_mode(*args),
        CliDecision::LaunchCpuGui => {
            if let Err(err) = launch_cpu_software_gui() {
                let msg = format!("启动桌面 GUI 失败: {err}");
                write_crash_log(&msg);
                rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title("WinYtdlp 启动失败")
                    .set_description(format!(
                        "{msg}\n\n详情已写入: {}\\crash.log",
                        AppConfig::app_data_dir().display()
                    ))
                    .show();
                anyhow::bail!("{msg}");
            }
            Ok(())
        }
        CliDecision::LaunchGui => {
            let native_options = eframe::NativeOptions {
                viewport: build_viewport_builder(),
                ..Default::default()
            };

            match eframe::run_native(
                "WinYtdlp",
                native_options,
                Box::new(|cc| Ok(Box::new(WinYtdlpApp::init_with_ctx(&cc.egui_ctx, "GPU 硬件加速")))),
            ) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    write_crash_log(&format!("硬件加速渲染不可用，自动切换为 CPU 软件渲染: {err}"));
                }
            }

            // `winit` allows only one `EventLoop` per process, so re-launch a fresh
            // process with `--cpu-render` when `eframe` already consumed the process EventLoop.
            match std::env::current_exe().and_then(|exe| {
                let mut cmd = std::process::Command::new(exe);
                cmd.arg("--cpu-render");
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0800_0000);
                }
                cmd.spawn()
            }) {
                Ok(_child) => Ok(()),
                Err(err) => {
                    let msg = format!("启动 CPU 软件渲染子进程失败: {err}");
                    write_crash_log(&msg);
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Error)
                        .set_title("WinYtdlp 启动失败")
                        .set_description(format!(
                            "{msg}\n\n详情已写入: {}\\crash.log",
                            AppConfig::app_data_dir().display()
                        ))
                        .show();
                    anyhow::bail!("{msg}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LocalChronoTimer;
    use tracing_subscriber::fmt::format::Writer;
    use tracing_subscriber::fmt::time::FormatTime;

    #[test]
    fn local_chrono_timer_formats_local_offset_timestamp() {
        let mut buf = String::new();
        let mut writer = Writer::new(&mut buf);
        LocalChronoTimer.format_time(&mut writer).unwrap();

        let expected_offset = chrono::Local::now().format("%:z").to_string();
        assert!(
            buf.ends_with(&expected_offset),
            "expected local offset {expected_offset} in timestamp {buf}"
        );
        assert!(!buf.ends_with('Z'));
    }
}
