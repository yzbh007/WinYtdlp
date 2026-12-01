use futures_util::StreamExt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::config::AppConfig;
use crate::models::BinaryStatus;

const YTDLP_RELEASE_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_win.zip";
const FFMPEG_RELEASE_URL: &str =
    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-win64-gpl.zip";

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
pub async fn detect_binaries(
    custom_ytdlp: Option<&Path>,
    custom_ffmpeg: Option<&Path>,
) -> BinaryStatus {
    let mut status = BinaryStatus {
        ytdlp_source: "未检测到".to_string(),
        ffmpeg_source: "未检测到".to_string(),
        ..Default::default()
    };

    if let Some((path, source)) = locate_binary(
        custom_ytdlp,
        &["yt-dlp.exe", "yt-dlp"],
        Some(&managed_ytdlp_path()),
    ) {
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
            .map(|first| {
                first
                    .split(" Copyright")
                    .next()
                    .unwrap_or(&first)
                    .trim()
                    .to_string()
            });
        status.ffmpeg_path = Some(path);
        status.ffmpeg_source = source;
    }

    status
}

fn locate_binary(
    custom: Option<&Path>,
    names: &[&str],
    managed_candidate: Option<&Path>,
) -> Option<(PathBuf, String)> {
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
pub async fn install_or_update_ytdlp<F>(mut on_progress: F) -> anyhow::Result<(PathBuf, String)>
where
    F: FnMut(u64, Option<u64>) + Send,
{
    let bin_dir = managed_bin_dir();
    tokio::fs::create_dir_all(&bin_dir).await?;

    let target_path = managed_ytdlp_path();
    let zip_part = bin_dir.join("yt-dlp_win.zip.part");

    let client = reqwest::Client::builder()
        .user_agent("WinYtdlp/0.1 (Windows; Rust)")
        .build()?;

    let resp = client.get(YTDLP_RELEASE_URL).send().await?.error_for_status()?;
    let total = resp.content_length();
    let mut downloaded: u64 = 0;

    let mut file = tokio::fs::File::create(&zip_part).await?;
    let mut stream = resp.bytes_stream();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        file.write_all(&bytes).await?;
        downloaded += bytes.len() as u64;
        on_progress(downloaded, total);
    }

    file.flush().await?;
    drop(file);

    let zip_clone = zip_part.clone();
    let bin_clone = bin_dir.clone();
    tokio::task::spawn_blocking(move || extract_ytdlp_from_zip(&zip_clone, &bin_clone))
        .await??;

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
pub async fn install_or_update_ffmpeg<F>(mut on_progress: F) -> anyhow::Result<(PathBuf, String)>
where
    F: FnMut(u64, Option<u64>, &'static str) + Send,
{
    let bin_dir = managed_bin_dir();
    tokio::fs::create_dir_all(&bin_dir).await?;

    let zip_part = bin_dir.join("ffmpeg-win64.zip.part");
    let client = reqwest::Client::builder()
        .user_agent("WinYtdlp/0.1 (Windows; Rust)")
        .build()?;

    let resp = client.get(FFMPEG_RELEASE_URL).send().await?.error_for_status()?;
    let total = resp.content_length();
    let mut downloaded: u64 = 0;

    let mut file = tokio::fs::File::create(&zip_part).await?;
    let mut stream = resp.bytes_stream();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        file.write_all(&bytes).await?;
        downloaded += bytes.len() as u64;
        on_progress(downloaded, total, "正在下载 ffmpeg 套件");
    }

    file.flush().await?;
    drop(file);

    on_progress(downloaded, total, "正在解压 ffmpeg.exe 与 ffprobe.exe");

    let zip_path_clone = zip_part.clone();
    let bin_dir_clone = bin_dir.clone();
    tokio::task::spawn_blocking(move || extract_ffmpeg_from_zip(&zip_path_clone, &bin_dir_clone))
        .await??;

    let _ = tokio::fs::remove_file(&zip_part).await;

    let target_ffmpeg = bin_dir.join("ffmpeg.exe");
    if !target_ffmpeg.is_file() {
        anyhow::bail!("解压完成后未找到 ffmpeg.exe");
    }

    let version = read_version_output(&target_ffmpeg, &["-version"])
        .await
        .map(|first| {
            first
                .split(" Copyright")
                .next()
                .unwrap_or(&first)
                .trim()
                .to_string()
        })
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
    fn extract_ytdlp_from_zip_replaces_old_internal_and_cleans_staging() {
        let root = std::env::temp_dir().join(format!(
            "winytdlp_zip_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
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
