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

#[cfg(windows)]
struct SingleInstanceGuard {
    handle: isize,
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe extern "system" {
                fn CloseHandle(h_object: isize) -> i32;
            }
            // SAFETY: `self.handle` is a valid Windows mutex handle owned by this guard.
            unsafe {
                let _ = CloseHandle(self.handle);
            }
            self.handle = 0;
        }
    }
}

#[cfg(windows)]
fn focus_existing_winytdlp_window() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> isize;
        fn IsIconic(h_wnd: isize) -> i32;
        fn ShowWindow(h_wnd: isize, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(h_wnd: isize) -> i32;
    }
    const SW_RESTORE: i32 = 9;
    let title: Vec<u16> = "WinYtdlp\0".encode_utf16().collect();
    // SAFETY: `title` is a valid null-terminated UTF-16 string.
    let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
    if hwnd != 0 {
        // SAFETY: `hwnd` is a non-zero window handle returned by `FindWindowW`.
        unsafe {
            if IsIconic(hwnd) != 0 {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(windows)]
fn acquire_gui_single_instance_or_focus() -> Option<SingleInstanceGuard> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(lp_mutex_attributes: *mut std::ffi::c_void, b_initial_owner: i32, lp_name: *const u16)
        -> isize;
        fn GetLastError() -> u32;
        fn CloseHandle(h_object: isize) -> i32;
    }
    const ERROR_ALREADY_EXISTS: u32 = 183;
    let name: Vec<u16> = "WinYtdlp_SingleInstance_Mutex_v1\0".encode_utf16().collect();
    // SAFETY: `name` is a valid null-terminated UTF-16 string and security attributes are null.
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()) };
    if handle == 0 {
        return Some(SingleInstanceGuard { handle: 0 });
    }
    // SAFETY: `GetLastError` reads the calling thread's last-error code set by `CreateMutexW`.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: `handle` is valid and must be closed before exiting the duplicate instance.
        unsafe {
            let _ = CloseHandle(handle);
        }
        focus_existing_winytdlp_window();
        return None;
    }
    Some(SingleInstanceGuard { handle })
}

#[cfg(not(windows))]
struct SingleInstanceGuard;

#[cfg(not(windows))]
fn acquire_gui_single_instance_or_focus() -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard)
}

fn sanitize_crash_log(msg: &str) -> String {
    use std::sync::OnceLock;
    static CRED_RE: OnceLock<regex::Regex> = OnceLock::new();
    static QUERY_RE: OnceLock<regex::Regex> = OnceLock::new();

    let cred_re = CRED_RE.get_or_init(|| regex::Regex::new(r"://[^/\s:@]+:[^/\s@]+@").unwrap());
    let query_re = QUERY_RE.get_or_init(|| {
        regex::Regex::new(r"(?i)([?&](?:token|key|auth|sig|signature|password|pass)=)[^&\s]+").unwrap()
    });

    let step1 = cred_re.replace_all(msg, "://***:***@");
    query_re.replace_all(&step1, "${1}***").into_owned()
}

fn write_crash_log(msg: &str) {
    let dir = AppConfig::app_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let log_path = dir.join("crash.log");
    let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let sanitized = sanitize_crash_log(msg);
    let entry = format!("[{timestamp}] {sanitized}\n");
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

fn show_fatal_startup_error(msg: &str) {
    write_crash_log(msg);
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("WinYtdlp 启动失败")
        .set_description(format!(
            "{msg}\n\n详情已写入: {}\\crash.log",
            AppConfig::app_data_dir().display()
        ))
        .show();
}

fn launch_cpu_software_gui(
    config: AppConfig,
    config_warning: Option<String>,
    engine: engine::EngineHandle,
    event_rx: tokio::sync::mpsc::UnboundedReceiver<engine::EngineEvent>,
) -> anyhow::Result<()> {
    let settings =
        egui_software_backend::SoftwareBackendAppConfiguration::new().viewport_builder(build_viewport_builder());

    let mut init_args = Some((config, config_warning, engine, event_rx));
    egui_software_backend::run_app_with_software_backend(settings, move |ctx| {
        let (cfg, warn, eng, rx) = init_args.take().expect("app factory invoked once");
        WinYtdlpApp::init_with_ctx(&ctx, "CPU 软件渲染", cfg, warn, eng, rx)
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
            let Some(_instance_guard) = acquire_gui_single_instance_or_focus() else {
                return Ok(());
            };
            let (config, config_warning) = AppConfig::load_checked();
            let (engine, event_rx) = match engine::EngineHandle::new(config.max_concurrent_downloads) {
                Ok(pair) => pair,
                Err(err) => {
                    let msg = format!("初始化异步下载引擎失败: {err}");
                    show_fatal_startup_error(&msg);
                    anyhow::bail!("{msg}");
                }
            };
            if let Err(err) = launch_cpu_software_gui(config, config_warning, engine, event_rx) {
                let msg = format!("启动桌面 GUI 失败: {err}");
                show_fatal_startup_error(&msg);
                anyhow::bail!("{msg}");
            }
            Ok(())
        }
        CliDecision::LaunchGui => {
            let Some(instance_guard) = acquire_gui_single_instance_or_focus() else {
                return Ok(());
            };
            let (config, config_warning) = AppConfig::load_checked();
            let (engine, event_rx) = match engine::EngineHandle::new(config.max_concurrent_downloads) {
                Ok(pair) => pair,
                Err(err) => {
                    let msg = format!("初始化异步下载引擎失败: {err}");
                    show_fatal_startup_error(&msg);
                    anyhow::bail!("{msg}");
                }
            };

            let native_options = eframe::NativeOptions {
                viewport: build_viewport_builder(),
                ..Default::default()
            };

            match eframe::run_native(
                "WinYtdlp",
                native_options,
                Box::new(move |cc| {
                    Ok(Box::new(WinYtdlpApp::init_with_ctx(
                        &cc.egui_ctx,
                        "GPU 硬件加速",
                        config,
                        config_warning,
                        engine,
                        event_rx,
                    )))
                }),
            ) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    write_crash_log(&format!("硬件加速渲染不可用，自动切换为 CPU 软件渲染: {err}"));
                }
            }

            // Release the mutex before spawning the `--cpu-render` child so it does not
            // mistake this exiting process for an active GUI instance.
            drop(instance_guard);

            // `winit` allows only one `EventLoop` per process, so re-launch a fresh
            // process with `--cpu-render` when `eframe` already consumed the process EventLoop.
            match std::env::current_exe().and_then(|exe| {
                let mut cmd = std::process::Command::new(exe);
                for arg in std::env::args_os().skip(1) {
                    if arg != "--cpu-render" {
                        cmd.arg(arg);
                    }
                }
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
