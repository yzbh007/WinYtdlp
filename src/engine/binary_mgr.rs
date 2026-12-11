use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::config::AppConfig;
use crate::engine::http_client::{HttpClientProfile, shared_http_client};
use crate::models::BinaryStatus;

pub const APP_REPO_URL: &str = "https://github.com/yzbh007/WinYtdlp";
const APP_LATEST_RELEASE_API: &str = "https://api.github.com/repos/yzbh007/WinYtdlp/releases/latest";
const YTDLP_RELEASES_BASE: &str = "https://github.com/yt-dlp/yt-dlp/releases";
const FFMPEG_RELEASES_BASE: &str = "https://github.com/yt-dlp/FFmpeg-Builds/releases";

fn extract_release_tag_from_location(location: &str) -> Option<&str> {
    let no_query = location.split(['?', '#']).next().unwrap_or(location);
    let (_, after) = no_query.rsplit_once("/releases/tag/")?;
    let tag = after.trim_matches('/');
    (!tag.is_empty()).then_some(tag)
}

async fn resolve_pinned_release_download_base(releases_base: &str, proxy: Option<&str>) -> String {
    let fallback = format!("{releases_base}/latest/download");
    let Ok(client) = shared_http_client(proxy, HttpClientProfile::NoRedirect) else {
        return fallback;
    };
    let latest_url = format!("{releases_base}/latest");
    let Ok(Ok(resp)) = tokio::time::timeout(Duration::from_secs(10), client.head(&latest_url).send()).await else {
        return fallback;
    };
    if let Some(loc) = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        && let Some(tag) = extract_release_tag_from_location(loc)
    {
        return format!("{releases_base}/download/{tag}");
    }
    fallback
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_url: String,
    pub installer_url: Option<String>,
    pub release_notes: String,
}

fn parse_semver_parts(raw: &str) -> Option<([u64; 3], bool)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let (core, has_prerelease) = match trimmed.split_once('-') {
        Some((c, pre)) if !pre.is_empty() => (c, true),
        _ => (trimmed, false),
    };
    let core = core.split('+').next().unwrap_or(core);
    let mut nums = [0_u64; 3];
    let mut count = 0;
    for part in core.split('.') {
        if count >= 3 {
            return None;
        }
        nums[count] = part.parse::<u64>().ok()?;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    Some((nums, has_prerelease))
}

pub fn is_newer_semver(current: &str, latest: &str) -> bool {
    let Some((cur_nums, cur_pre)) = parse_semver_parts(current) else {
        return false;
    };
    let Some((lat_nums, lat_pre)) = parse_semver_parts(latest) else {
        return false;
    };
    if lat_nums != cur_nums {
        return lat_nums > cur_nums;
    }
    cur_pre && !lat_pre
}

pub fn parse_app_update_release_json(current_version: &str, json: &serde_json::Value) -> anyhow::Result<AppUpdateInfo> {
    let tag_name = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("GitHub Release 响应缺少 tag_name 字段"))?;

    let latest_version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let release_url = json
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(APP_REPO_URL)
        .to_string();

    let installer_url = json.get("assets").and_then(|v| v.as_array()).and_then(|assets| {
        assets.iter().find_map(|asset| {
            let name = asset.get("name").and_then(|v| v.as_str())?;
            if name.to_ascii_lowercase().ends_with(".exe") {
                asset
                    .get("browser_download_url")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
            } else {
                None
            }
        })
    });

    let release_notes = json
        .get("body")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();

    Ok(AppUpdateInfo {
        current_version: current_version.trim_start_matches(['v', 'V']).to_string(),
        has_update: is_newer_semver(current_version, &latest_version),
        latest_version,
        release_url,
        installer_url,
        release_notes,
    })
}

pub async fn check_app_update(proxy: Option<&str>) -> anyhow::Result<AppUpdateInfo> {
    let client = build_download_client(proxy)?;
    let resp = tokio::time::timeout(
        Duration::from_secs(15),
        client
            .get(APP_LATEST_RELEASE_API)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send(),
    )
    .await
    .map_err(|_| anyhow::anyhow!("检查更新超时（超过 15 秒未响应）"))??;

    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        anyhow::bail!("GitHub 仓库暂未发布任何 Release 版本");
    }
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        anyhow::bail!("GitHub API 请求受限，请稍后再试或配置代理");
    }

    let json: serde_json::Value = resp.error_for_status()?.json().await?;
    parse_app_update_release_json(env!("CARGO_PKG_VERSION"), &json)
}

pub async fn download_app_installer<F>(
    installer_url: &str,
    proxy: Option<&str>,
    mut on_progress: F,
) -> anyhow::Result<PathBuf>
where
    F: FnMut(u64, Option<u64>) + Send,
{
    let updates_dir = AppConfig::app_data_dir().join("updates");
    tokio::fs::create_dir_all(&updates_dir).await?;

    let raw_name = installer_url
        .split(['?', '#'])
        .next()
        .and_then(|s| s.rsplit('/').next())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.to_ascii_lowercase().ends_with(".exe"))
        .unwrap_or("WinYtdlp-Setup.exe");
    let safe_name: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let target_path = updates_dir.join(&safe_name);
    let part_path = updates_dir.join(format!("{safe_name}.part"));

    let client = build_download_client(proxy)?;
    let resp = tokio::time::timeout(Duration::from_secs(30), client.get(installer_url).send())
        .await
        .map_err(|_| anyhow::anyhow!("连接 WinYtdlp 安装包下载地址超时"))??
        .error_for_status()?;
    let total = resp.content_length();
    let mut downloaded: u64 = 0;

    let mut file = tokio::fs::File::create(&part_path).await?;
    let mut stream = resp.bytes_stream();

    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(30), stream.next())
        .await
        .map_err(|_| anyhow::anyhow!("下载 WinYtdlp 安装包超时（超过 30 秒无数据）"))?
    {
        let bytes = chunk?;
        file.write_all(&bytes).await?;
        downloaded += bytes.len() as u64;
        on_progress(downloaded, total);
    }

    file.flush().await?;
    drop(file);

    if tokio::fs::try_exists(&target_path).await.unwrap_or(false) {
        let _ = tokio::fs::remove_file(&target_path).await;
    }
    tokio::fs::rename(&part_path, &target_path).await?;
    Ok(target_path)
}

fn build_download_client(proxy: Option<&str>) -> anyhow::Result<reqwest::Client> {
    shared_http_client(proxy, HttpClientProfile::StreamingDownload)
}

fn parse_sha256_sums(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if let (Some(hash), Some(name)) = (it.next(), it.next())
            && name.trim_start_matches('*') == filename
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

async fn fetch_expected_sha256(client: &reqwest::Client, sums_url: &str, filename: &str) -> anyhow::Result<String> {
    let text = tokio::time::timeout(Duration::from_secs(15), client.get(sums_url).send())
        .await
        .map_err(|_| anyhow::anyhow!("获取官方 SHA-256 校验清单超时"))??
        .error_for_status()?
        .text()
        .await?;

    parse_sha256_sums(&text, filename).ok_or_else(|| anyhow::anyhow!("官方校验清单中未找到 {filename} 的 SHA-256 记录"))
}

fn format_sha256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Windows process creation flag preventing console window flashes.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Configure a `tokio::process::Command` so Windows never spawns a visible CMD window,
/// child processes are killed automatically if their handle/future is dropped,
/// and subprocesses (like `ffmpeg.exe`) can never hang waiting for interactive `stdin`.
pub fn configure_subprocess(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.kill_on_drop(true);
    cmd.stdin(Stdio::null());
    cmd.env("PYTHONIOENCODING", "utf-8");
    cmd.env("PYTHONUTF8", "1");
}

pub fn managed_bin_dir() -> PathBuf {
    AppConfig::app_data_dir().join("bin")
}

pub fn managed_ytdlp_path() -> PathBuf {
    #[cfg(windows)]
    {
        managed_bin_dir().join("yt-dlp.exe")
    }
    #[cfg(not(windows))]
    {
        managed_bin_dir().join("yt-dlp")
    }
}

pub fn cleanup_stale_binary_backups(bin_dir: &Path) {
    let old_internal = bin_dir.join("_internal.old");
    if old_internal.exists() {
        let _ = std::fs::remove_dir_all(&old_internal);
    }
    let old_exe = bin_dir.join("yt-dlp.exe.old");
    if old_exe.exists() {
        let _ = std::fs::remove_file(&old_exe);
    }
}

/// Detect available `yt-dlp` and `ffmpeg` binaries and query their versions.
pub async fn detect_binaries(custom_ytdlp: Option<&Path>, custom_ffmpeg: Option<&Path>) -> BinaryStatus {
    cleanup_stale_binary_backups(&managed_bin_dir());

    let mut status = BinaryStatus {
        ytdlp_source: "未检测到".to_string(),
        ffmpeg_source: "未检测到".to_string(),
        ..Default::default()
    };

    if let Some((path, source)) = locate_binary(custom_ytdlp, &["yt-dlp.exe", "yt-dlp"], Some(&managed_ytdlp_path())) {
        status.ytdlp_version = read_version_output(&path, &["--version"]).await;
        status.ytdlp_path = Some(path);
        status.ytdlp_source = source;
    }

    if let Some((path, source)) = locate_binary(
        custom_ffmpeg,
        &["ffmpeg.exe", "ffmpeg"],
        Some(&managed_bin_dir().join("ffmpeg.exe")),
    ) {
        status.ffmpeg_version = read_version_output(&path, &["-version"])
            .await
            .map(|first| first.split(" Copyright").next().unwrap_or(&first).trim().to_string());
        status.ffmpeg_path = Some(path);
        status.ffmpeg_source = source;
    }

    if let Some((name, path, version)) = detect_js_runtime_status().await {
        status.js_runtime_name = Some(name);
        status.js_runtime_path = Some(path);
        status.js_runtime_version = version;
    }

    status
}

async fn detect_js_runtime_status() -> Option<(String, PathBuf, Option<String>)> {
    let candidates: &[(&str, &[&str])] = &[
        ("Deno", &["deno.exe", "deno"]),
        ("Node.js", &["node.exe", "node"]),
        ("Bun", &["bun.exe", "bun"]),
    ];
    for &(display_name, bins) in candidates {
        if let Some(path) = find_in_path(bins) {
            let raw = read_version_output(&path, &["--version"]).await;
            let version = raw.map(|v| normalize_js_runtime_version(display_name, &v));
            return Some((display_name.to_string(), path, version));
        }
    }
    None
}

fn normalize_js_runtime_version(display_name: &str, raw: &str) -> String {
    let trimmed = raw.trim();
    if display_name == "Deno" {
        // e.g. "deno 2.1.4 (stable, release, x86_64-pc-windows-msvc)"
        if let Some(ver) = trimmed
            .strip_prefix("deno ")
            .and_then(|rest| rest.split_whitespace().next())
        {
            return ver.trim_start_matches(['v', 'V']).to_string();
        }
    }
    trimmed.trim_start_matches(['v', 'V']).to_string()
}

fn locate_binary(custom: Option<&Path>, names: &[&str], managed_candidate: Option<&Path>) -> Option<(PathBuf, String)> {
    if let Some(p) = custom
        && p.is_file()
    {
        return Some((p.to_path_buf(), "自定义路径".to_string()));
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some((candidate, "程序同级目录".to_string()));
            }
        }
    }

    if let Some(managed) = managed_candidate
        && managed.is_file()
    {
        return Some((managed.to_path_buf(), "WinYtdlp 托管内核".to_string()));
    }

    if let Some(found) = find_in_path(names) {
        return Some((found, "系统 PATH".to_string()));
    }

    None
}

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let full = dir.join(name);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

async fn read_version_output(bin: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(bin);
    configure_subprocess(&mut cmd);
    cmd.args(args);
    let out = tokio::time::timeout(Duration::from_secs(5), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .next()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Download and SHA-256 verify the official Windows `--onedir` `yt-dlp_win.zip` archive
/// into a temporary `.part` file without touching the active binary directory yet.
pub async fn download_ytdlp_update_zip<F>(proxy: Option<&str>, mut on_progress: F) -> anyhow::Result<PathBuf>
where
    F: FnMut(u64, Option<u64>) + Send,
{
    let bin_dir = managed_bin_dir();
    tokio::fs::create_dir_all(&bin_dir).await?;

    let zip_part = bin_dir.join("yt-dlp_win.zip.part");

    let client = build_download_client(proxy)?;
    let download_base = resolve_pinned_release_download_base(YTDLP_RELEASES_BASE, proxy).await;
    let sums_url = format!("{download_base}/SHA2-256SUMS");
    let zip_url = format!("{download_base}/yt-dlp_win.zip");
    let expected_sha256 = fetch_expected_sha256(&client, &sums_url, "yt-dlp_win.zip").await?;

    let resp = tokio::time::timeout(Duration::from_secs(30), client.get(&zip_url).send())
        .await
        .map_err(|_| anyhow::anyhow!("连接 yt-dlp 下载地址超时"))??
        .error_for_status()?;
    let total = resp.content_length();
    let mut downloaded: u64 = 0;

    let mut file = tokio::fs::File::create(&zip_part).await?;
    let mut stream = resp.bytes_stream();
    let mut hasher = Sha256::new();

    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(30), stream.next())
        .await
        .map_err(|_| anyhow::anyhow!("下载 yt-dlp 超时（超过 30 秒无数据）"))?
    {
        let bytes = chunk?;
        hasher.update(&bytes);
        file.write_all(&bytes).await?;
        downloaded += bytes.len() as u64;
        on_progress(downloaded, total);
    }

    file.flush().await?;
    drop(file);

    let actual_sha256 = format_sha256_hex(&hasher.finalize());
    if actual_sha256 != expected_sha256 {
        let _ = tokio::fs::remove_file(&zip_part).await;
        anyhow::bail!("yt-dlp_win.zip SHA-256 校验失败（预期 {expected_sha256}，实际 {actual_sha256}），已中止安装");
    }

    Ok(zip_part)
}

/// Extract and atomically swap a verified `yt-dlp_win.zip` archive into `%LOCALAPPDATA%\WinYtdlp\bin`.
pub async fn finalize_ytdlp_update_zip(zip_part: PathBuf) -> anyhow::Result<(PathBuf, String)> {
    let bin_dir = managed_bin_dir();
    let target_path = managed_ytdlp_path();

    let zip_clone = zip_part.clone();
    let bin_clone = bin_dir.clone();
    let extract_res = tokio::task::spawn_blocking(move || extract_ytdlp_from_zip(&zip_clone, &bin_clone)).await?;
    let _ = tokio::fs::remove_file(&zip_part).await;
    extract_res?;

    let version = read_version_output(&target_path, &["--version"])
        .await
        .unwrap_or_else(|| "已安装".to_string());

    Ok((target_path, version))
}

/// Download and extract the official Windows `--onedir` `yt-dlp_win.zip` release into
/// `%LOCALAPPDATA%\WinYtdlp\bin` (`yt-dlp.exe` + `_internal/`), avoiding `--onefile`
/// PyInstaller `_MEI*` temp extraction failures.
pub async fn install_or_update_ytdlp<F>(proxy: Option<&str>, on_progress: F) -> anyhow::Result<(PathBuf, String)>
where
    F: FnMut(u64, Option<u64>) + Send,
{
    let zip_part = download_ytdlp_update_zip(proxy, on_progress).await?;
    finalize_ytdlp_update_zip(zip_part).await
}

fn extract_ytdlp_from_zip(zip_path: &Path, bin_dir: &Path) -> anyhow::Result<()> {
    let staging = bin_dir.join(".ytdlp_staging");
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    std::fs::create_dir_all(&staging)?;

    let extract_res = (|| -> anyhow::Result<()> {
        let reader = std::fs::File::open(zip_path)?;
        let mut archive = zip::ZipArchive::new(reader)?;

        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                continue;
            };
            let out_path = staging.join(&rel_path);
            if entry.is_dir() {
                std::fs::create_dir_all(&out_path)?;
                continue;
            }
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out_file = std::fs::File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out_file)?;
            out_file.flush()?;
        }

        let staged_exe = staging.join("yt-dlp.exe");
        if !staged_exe.is_file() {
            anyhow::bail!("yt-dlp_win.zip 中未包含 yt-dlp.exe");
        }
        let staged_internal = staging.join("_internal");

        let live_internal = bin_dir.join("_internal");
        let old_internal = bin_dir.join("_internal.old");
        let live_exe = bin_dir.join("yt-dlp.exe");
        let old_exe = bin_dir.join("yt-dlp.exe.old");

        cleanup_stale_binary_backups(bin_dir);
        if old_internal.exists() || old_exe.exists() {
            anyhow::bail!("旧版本 yt-dlp 备份仍被占用，请先等待或停止正在运行的任务后重试");
        }

        // Step 1: Back up existing `_internal` via atomic rename (fails immediately without partial
        // deletion if a running `yt-dlp.exe` holds any DLL/pyd handle).
        let mut backed_up_internal = false;
        if live_internal.exists() {
            std::fs::rename(&live_internal, &old_internal)
                .map_err(|e| anyhow::anyhow!("无法备份正在使用的 _internal 目录（可能有 yt-dlp 仍在运行）: {e}"))?;
            backed_up_internal = true;
        }

        // Step 2: Move new `_internal` into place; roll back Step 1 on error.
        let mut installed_new_internal = false;
        if staged_internal.is_dir() {
            if let Err(e) = std::fs::rename(&staged_internal, &live_internal) {
                if backed_up_internal {
                    let _ = std::fs::rename(&old_internal, &live_internal);
                }
                anyhow::bail!("替换 _internal 目录失败，已自动回滚旧版本: {e}");
            }
            installed_new_internal = true;
        }

        // Step 3: Back up existing `yt-dlp.exe`; roll back Steps 1-2 on error.
        let mut backed_up_exe = false;
        if live_exe.exists() {
            if let Err(e) = std::fs::rename(&live_exe, &old_exe) {
                if installed_new_internal {
                    let _ = std::fs::remove_dir_all(&live_internal);
                }
                if backed_up_internal {
                    let _ = std::fs::rename(&old_internal, &live_internal);
                }
                anyhow::bail!("无法替换正在运行的 yt-dlp.exe，已自动回滚旧版本: {e}");
            }
            backed_up_exe = true;
        }

        // Step 4: Move new `yt-dlp.exe` into place; roll back Steps 1-3 on error.
        if let Err(e) = std::fs::rename(&staged_exe, &live_exe) {
            if backed_up_exe {
                let _ = std::fs::rename(&old_exe, &live_exe);
            }
            if installed_new_internal {
                let _ = std::fs::remove_dir_all(&live_internal);
            }
            if backed_up_internal {
                let _ = std::fs::rename(&old_internal, &live_internal);
            }
            anyhow::bail!("写入新版本 yt-dlp.exe 失败，已自动回滚旧版本: {e}");
        }

        // Step 5: Best-effort removal of `.old` backups (any locked leftover will be cleaned on next launch).
        if backed_up_internal {
            let _ = std::fs::remove_dir_all(&old_internal);
        }
        if backed_up_exe {
            let _ = std::fs::remove_file(&old_exe);
        }
        Ok(())
    })();

    let _ = std::fs::remove_dir_all(&staging);
    extract_res
}

/// Download and extract official `ffmpeg.exe` + `ffprobe.exe` from yt-dlp/FFmpeg-Builds
/// into `%LOCALAPPDATA%\WinYtdlp\bin`.
pub async fn install_or_update_ffmpeg<F>(proxy: Option<&str>, mut on_progress: F) -> anyhow::Result<(PathBuf, String)>
where
    F: FnMut(u64, Option<u64>, &'static str) + Send,
{
    let bin_dir = managed_bin_dir();
    tokio::fs::create_dir_all(&bin_dir).await?;

    let zip_part = bin_dir.join("ffmpeg-win64.zip.part");
    let client = build_download_client(proxy)?;
    on_progress(0, None, "正在获取官方 SHA-256 校验清单");
    let download_base = resolve_pinned_release_download_base(FFMPEG_RELEASES_BASE, proxy).await;
    let sums_url = format!("{download_base}/checksums.sha256");
    let zip_url = format!("{download_base}/ffmpeg-master-latest-win64-gpl.zip");
    let expected_sha256 = fetch_expected_sha256(&client, &sums_url, "ffmpeg-master-latest-win64-gpl.zip").await?;

    let resp = tokio::time::timeout(Duration::from_secs(30), client.get(&zip_url).send())
        .await
        .map_err(|_| anyhow::anyhow!("连接 ffmpeg 下载地址超时"))??
        .error_for_status()?;
    let total = resp.content_length();
    let mut downloaded: u64 = 0;

    let mut file = tokio::fs::File::create(&zip_part).await?;
    let mut stream = resp.bytes_stream();
    let mut hasher = Sha256::new();

    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(30), stream.next())
        .await
        .map_err(|_| anyhow::anyhow!("下载 ffmpeg 超时（超过 30 秒无数据）"))?
    {
        let bytes = chunk?;
        hasher.update(&bytes);
        file.write_all(&bytes).await?;
        downloaded += bytes.len() as u64;
        on_progress(downloaded, total, "正在下载 ffmpeg 套件");
    }

    file.flush().await?;
    drop(file);

    let actual_sha256 = format_sha256_hex(&hasher.finalize());
    if actual_sha256 != expected_sha256 {
        let _ = tokio::fs::remove_file(&zip_part).await;
        anyhow::bail!(
            "ffmpeg-master-latest-win64-gpl.zip SHA-256 校验失败（预期 {expected_sha256}，实际 {actual_sha256}），已中止安装"
        );
    }

    on_progress(downloaded, total, "正在解压 ffmpeg.exe 与 ffprobe.exe");

    let zip_path_clone = zip_part.clone();
    let bin_dir_clone = bin_dir.clone();
    tokio::task::spawn_blocking(move || extract_ffmpeg_from_zip(&zip_path_clone, &bin_dir_clone)).await??;

    let _ = tokio::fs::remove_file(&zip_part).await;

    let target_ffmpeg = bin_dir.join("ffmpeg.exe");
    if !target_ffmpeg.is_file() {
        anyhow::bail!("解压完成后未找到 ffmpeg.exe");
    }

    let version = read_version_output(&target_ffmpeg, &["-version"])
        .await
        .map(|first| first.split(" Copyright").next().unwrap_or(&first).trim().to_string())
        .unwrap_or_else(|| "已安装".to_string());

    Ok((target_ffmpeg, version))
}

fn extract_ffmpeg_from_zip(zip_path: &Path, bin_dir: &Path) -> anyhow::Result<()> {
    let reader = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(reader)?;

    let mut extracted_ffmpeg = false;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name()?.replace('\\', "/");
        let target_name = if name.ends_with("/bin/ffmpeg.exe") || name == "ffmpeg.exe" {
            extracted_ffmpeg = true;
            Some("ffmpeg.exe")
        } else if name.ends_with("/bin/ffprobe.exe") || name == "ffprobe.exe" {
            Some("ffprobe.exe")
        } else {
            None
        };

        if let Some(out_name) = target_name {
            let part_out = bin_dir.join(format!("{out_name}.part"));
            let final_out = bin_dir.join(out_name);
            let mut out_file = std::fs::File::create(&part_out)?;
            std::io::copy(&mut entry, &mut out_file)?;
            out_file.flush()?;
            drop(out_file);
            if final_out.exists() {
                let _ = std::fs::remove_file(&final_out);
            }
            std::fs::rename(&part_out, &final_out)?;
        }
    }

    if !extracted_ffmpeg {
        anyhow::bail!("压缩包中未包含 ffmpeg.exe");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    #[test]
    fn semver_comparison_handles_v_prefix_numeric_order_and_prerelease() {
        assert!(is_newer_semver("0.1.0", "0.2.0"));
        assert!(is_newer_semver("0.1.2", "v0.1.10"));
        assert!(is_newer_semver("0.2.0-beta.1", "0.2.0"));
        assert!(!is_newer_semver("0.2.0", "0.2.0-beta.1"));
        assert!(!is_newer_semver("0.2.0", "v0.2.0"));
        assert!(!is_newer_semver("1.0.0", "0.9.9"));
    }

    #[test]
    fn parses_github_release_json_and_picks_installer_asset() {
        let sample = serde_json::json!({
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/yzbh007/WinYtdlp/releases/tag/v0.2.0",
            "body": "## 更新内容\n- 支持应用内版本检查",
            "assets": [
                {
                    "name": "WinYtdlp-0.2.0-windows-x64-portable.zip",
                    "browser_download_url": "https://github.com/yzbh007/WinYtdlp/releases/download/v0.2.0/WinYtdlp-0.2.0-windows-x64-portable.zip"
                },
                {
                    "name": "WinYtdlp-Setup-0.2.0-windows-x64.exe",
                    "browser_download_url": "https://github.com/yzbh007/WinYtdlp/releases/download/v0.2.0/WinYtdlp-Setup-0.2.0-windows-x64.exe"
                }
            ]
        });

        let info = parse_app_update_release_json("0.1.0", &sample).unwrap();
        assert_eq!(info.current_version, "0.1.0");
        assert_eq!(info.latest_version, "0.2.0");
        assert!(info.has_update);
        assert_eq!(
            info.installer_url.as_deref(),
            Some("https://github.com/yzbh007/WinYtdlp/releases/download/v0.2.0/WinYtdlp-Setup-0.2.0-windows-x64.exe")
        );
        assert!(info.release_notes.contains("支持应用内版本检查"));
    }

    #[test]
    fn parses_official_sha256_sums_lines() {
        let sample = "\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  yt-dlp.exe\n\
ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789 *yt-dlp_win.zip\n";
        assert_eq!(
            parse_sha256_sums(sample, "yt-dlp_win.zip").as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert_eq!(parse_sha256_sums(sample, "missing.zip"), None);
    }

    #[test]
    fn extract_ytdlp_from_zip_replaces_old_internal_and_cleans_staging() {
        let root = std::env::temp_dir().join(format!("winytdlp_zip_test_{}", uuid::Uuid::new_v4().simple()));
        let bin_dir = root.join("bin");
        let old_internal = bin_dir.join("_internal");
        std::fs::create_dir_all(&old_internal).unwrap();
        std::fs::write(old_internal.join("stale.dll"), b"old").unwrap();
        std::fs::write(bin_dir.join("yt-dlp.exe"), b"old-exe").unwrap();

        let zip_path = root.join("yt-dlp_win.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zw.start_file("yt-dlp.exe", opts).unwrap();
            zw.write_all(b"new-exe").unwrap();
            zw.start_file("_internal/python314.dll", opts).unwrap();
            zw.write_all(b"py314").unwrap();
            zw.finish().unwrap();
        }

        extract_ytdlp_from_zip(&zip_path, &bin_dir).unwrap();

        assert_eq!(std::fs::read(bin_dir.join("yt-dlp.exe")).unwrap(), b"new-exe");
        assert_eq!(
            std::fs::read(bin_dir.join("_internal/python314.dll")).unwrap(),
            b"py314"
        );
        assert!(!bin_dir.join("_internal/stale.dll").exists());
        assert!(!bin_dir.join("_internal.old").exists());
        assert!(!bin_dir.join("yt-dlp.exe.old").exists());
        assert!(!bin_dir.join(".ytdlp_staging").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn extract_ytdlp_from_zip_preserves_existing_installation_on_invalid_archive() {
        let root = std::env::temp_dir().join(format!("winytdlp_zip_rollback_{}", uuid::Uuid::new_v4().simple()));
        let bin_dir = root.join("bin");
        let existing_internal = bin_dir.join("_internal");
        std::fs::create_dir_all(&existing_internal).unwrap();
        std::fs::write(existing_internal.join("python314.dll"), b"keep-dll").unwrap();
        std::fs::write(bin_dir.join("yt-dlp.exe"), b"keep-exe").unwrap();

        let bad_zip = root.join("bad_yt-dlp_win.zip");
        {
            let file = std::fs::File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zw.start_file("_internal/partial.dll", opts).unwrap();
            zw.write_all(b"broken").unwrap();
            zw.finish().unwrap();
        }

        assert!(extract_ytdlp_from_zip(&bad_zip, &bin_dir).is_err());
        assert_eq!(std::fs::read(bin_dir.join("yt-dlp.exe")).unwrap(), b"keep-exe");
        assert_eq!(
            std::fs::read(bin_dir.join("_internal/python314.dll")).unwrap(),
            b"keep-dll"
        );
        assert!(!bin_dir.join("_internal/partial.dll").exists());
        assert!(!bin_dir.join(".ytdlp_staging").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn extracts_release_tag_from_github_redirect_location() {
        assert_eq!(
            extract_release_tag_from_location("https://github.com/yt-dlp/yt-dlp/releases/tag/2026.03.17"),
            Some("2026.03.17")
        );
        assert_eq!(
            extract_release_tag_from_location(
                "https://github.com/yt-dlp/FFmpeg-Builds/releases/tag/autobuild-2026-12-10-12-55/"
            ),
            Some("autobuild-2026-12-10-12-55")
        );
        assert_eq!(
            extract_release_tag_from_location("https://github.com/yt-dlp/yt-dlp/releases/latest"),
            None
        );
    }
}
