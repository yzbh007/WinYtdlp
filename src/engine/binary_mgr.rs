use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::config::AppConfig;
use crate::models::BinaryStatus;

const YTDLP_RELEASE_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_win.zip";
const YTDLP_SUMS_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";
const FFMPEG_RELEASE_URL: &str =
    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-win64-gpl.zip";
const FFMPEG_SUMS_URL: &str = "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download/checksums.sha256";

fn build_download_client(proxy: Option<&str>) -> anyhow::Result<reqwest::Client> {
    let mut b = reqwest::Client::builder()
        .user_agent("WinYtdlp/0.1 (Windows; Rust)")
        .connect_timeout(Duration::from_secs(15));
    if let Some(p) = proxy.map(str::trim).filter(|s| !s.is_empty()) {
        b = b.proxy(reqwest::Proxy::all(p)?);
    }
    Ok(b.build()?)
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

    parse_sha256_sums(&text, filename)
        .ok_or_else(|| anyhow::anyhow!("官方校验清单中未找到 {filename} 的 SHA-256 记录"))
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

/// Configure a `tokio::process::Command` so Windows never spawns a visible CMD window
/// and subprocesses (like `ffmpeg.exe`) can never hang waiting for interactive `stdin`.
pub fn configure_subprocess(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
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

/// Detect available `yt-dlp` and `ffmpeg` binaries and query their versions.
pub async fn detect_binaries(custom_ytdlp: Option<&Path>, custom_ffmpeg: Option<&Path>) -> BinaryStatus {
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

    status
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
    let out = cmd.output().await.ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .next()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Download and extract the official Windows `--onedir` `yt-dlp_win.zip` release into
/// `%LOCALAPPDATA%\WinYtdlp\bin` (`yt-dlp.exe` + `_internal/`), avoiding `--onefile`
/// PyInstaller `_MEI*` temp extraction failures.
pub async fn install_or_update_ytdlp<F>(proxy: Option<&str>, mut on_progress: F) -> anyhow::Result<(PathBuf, String)>
where
    F: FnMut(u64, Option<u64>) + Send,
{
    let bin_dir = managed_bin_dir();
    tokio::fs::create_dir_all(&bin_dir).await?;

    let target_path = managed_ytdlp_path();
    let zip_part = bin_dir.join("yt-dlp_win.zip.part");

    let client = build_download_client(proxy)?;
    let expected_sha256 = fetch_expected_sha256(&client, YTDLP_SUMS_URL, "yt-dlp_win.zip").await?;

    let resp = tokio::time::timeout(Duration::from_secs(30), client.get(YTDLP_RELEASE_URL).send())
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
        anyhow::bail!(
            "yt-dlp_win.zip SHA-256 校验失败（预期 {expected_sha256}，实际 {actual_sha256}），已中止安装"
        );
    }

    let zip_clone = zip_part.clone();
    let bin_clone = bin_dir.clone();
    tokio::task::spawn_blocking(move || extract_ytdlp_from_zip(&zip_clone, &bin_clone)).await??;

    let _ = tokio::fs::remove_file(&zip_part).await;

    let version = read_version_output(&target_path, &["--version"])
        .await
        .unwrap_or_else(|| "已安装".to_string());

    Ok((target_path, version))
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

        let live_internal = bin_dir.join("_internal");
        if live_internal.exists() {
            std::fs::remove_dir_all(&live_internal)?;
        }
        let staged_internal = staging.join("_internal");
        if staged_internal.is_dir() {
            std::fs::rename(&staged_internal, &live_internal)?;
        }

        let live_exe = bin_dir.join("yt-dlp.exe");
        if live_exe.exists() {
            std::fs::remove_file(&live_exe)?;
        }
        std::fs::rename(&staged_exe, &live_exe)?;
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
    let expected_sha256 =
        fetch_expected_sha256(&client, FFMPEG_SUMS_URL, "ffmpeg-master-latest-win64-gpl.zip").await?;

    let resp = tokio::time::timeout(Duration::from_secs(30), client.get(FFMPEG_RELEASE_URL).send())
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
        let name = entry.name().replace('\\', "/");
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
        assert!(!bin_dir.join(".ytdlp_staging").exists());

        let _ = std::fs::remove_dir_all(&root);
    }
}
