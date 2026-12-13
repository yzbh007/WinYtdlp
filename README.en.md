<p align="center">
  <img src="assets/window_icon.png" alt="WinYtdlp Logo" width="96" height="96" />
</p>

<h1 align="center">WinYtdlp</h1>

---

<p align="center">
  <strong>A lightweight, fast Windows desktop client for <code>yt-dlp</code> — ditch cumbersome CLI flags with visual probing, stream selection, and batch downloads (CLI compatible)</strong>
</p>

<p align="center">
  <a href="https://github.com/yzbh007/WinYtdlp/releases"><img src="https://img.shields.io/badge/version-v0.2.0-0ea5e9?style=flat-square" alt="version" /></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/rust-1.100.0%20%7C%202024-f97316?style=flat-square&logo=rust&logoColor=white" alt="rust" /></a>
  <a href="https://github.com/yzbh007/WinYtdlp/releases"><img src="https://img.shields.io/badge/platform-Windows%2010%2F11%20(x64)-2563eb?style=flat-square&logo=windows11&logoColor=white" alt="platform" /></a>
  <a href=".cargo/config.toml"><img src="https://img.shields.io/badge/linking-CRT%20Static-0ea5e9?style=flat-square" alt="crt-static" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-22c55e?style=flat-square" alt="license" /></a>
</p>

<p align="center">
  <a href="https://github.com/emilk/egui"><img src="https://img.shields.io/badge/GUI-eframe%20%2F%20egui%200.34-6366f1?style=flat-square&logo=rust&logoColor=white" alt="egui" /></a>
  <a href="https://tokio.rs/"><img src="https://img.shields.io/badge/Async-Tokio%201.40-0284c7?style=flat-square&logo=rust&logoColor=white" alt="tokio" /></a>
  <a href="https://github.com/launchbadge/sqlx"><img src="https://img.shields.io/badge/Storage-SQLx%20%2B%20SQLite%20WAL-0f766e?style=flat-square&logo=sqlite&logoColor=white" alt="sqlx" /></a>
  <a href="https://github.com/seanmonstar/reqwest"><img src="https://img.shields.io/badge/HTTP-reqwest%20(rustls)-0891b2?style=flat-square" alt="reqwest" /></a>
  <a href="https://github.com/yt-dlp/yt-dlp"><img src="https://img.shields.io/badge/Engine-yt--dlp%20%2B%20FFmpeg-dc2626?style=flat-square&logo=ffmpeg&logoColor=white" alt="yt-dlp" /></a>
  <a href="installer/WinYtdlp.iss"><img src="https://img.shields.io/badge/Installer-Inno%20Setup%206.7.4-475569?style=flat-square" alt="inno-setup" /></a>
</p>

<p align="center">
  <a href="README.md">简体中文</a> | <a href="README.zh-TW.md">繁體中文</a> | <strong>English</strong> | <a href="README.ja.md">日本語</a> | <a href="README.ko.md">한국어</a>
</p>

## Features

- **Replace Complex CLI Flags with Visual Controls**
  - No need to memorize `-f`, `-o` templates, `--merge-output-format`, `--embed-subs`, `--sponsorblock-remove`, or `--download-sections`. Built-in quality/audio presets, one-click filename variable insertion, and clean graphical settings cover everyday and advanced workflows alike.
  - Includes a **live equivalent command preview** and custom `-f` expression input, plus optional `win-ytdlp <URL>` CLI compatibility when scripting.
- **Interactive Stream & Playlist Selection (No More `yt-dlp -F` Tables)**
  - Paste a link to inspect every audio/video stream's container, resolution/FPS, codec, bitrate, and size in a sortable table—click to pair and mux automatically. Playlists support selective item picking before batch queueing.
  - Also supports direct HTTP/HTTPS URL probing with resumable downloads, plus live stream segment archiving and lossless merging.
- **Zero `PATH` Setup with Managed `yt-dlp` & `FFmpeg`**
  - No manual binary hunting or environment variable setup. Download and update official `yt-dlp.exe` and `FFmpeg` in one click inside **Core & Env** with automatic `SHA-256` verification, or point to your existing local executables.
- **Multi-Task Queue, Bandwidth Monitor & Lock-Safe Saving**
  - Run `1..8` concurrent downloads with queue prioritization, smooth pause/cancel/resume, a real-time 60s bandwidth sparkline, per-task logs, and one-click file/folder reveal.
  - If the destination file is locked by a media player, progress is never lost—use **Auto Save (1)**, **Save As...**, or **Retry Overwrite** directly from the task card.
- **Smart Automation, Cookie Fallback & 5-Language Native UI**
  - Supports clipboard media URL auto-monitoring and batch URL import. Automatically detects local Firefox profiles and retries with `--cookies-from-browser firefox` when YouTube, Vimeo, or Instagram requires login or bot verification.
  - Native **简体中文 / 繁體中文 / English / 日本語 / 한국어** UI (auto-matched to OS or installer language), Dark/Light themes, automatic CPU rendering fallback on VMs without GPU acceleration, and in-place upgrades that preserve all settings, history, and managed binaries.

---

## Screenshots

![WinYtdlp English UI](assets/screenshots/ui-en.png)

---

## Installation & Usage

### 1. Prebuilt Binaries (Recommended)

Download from [Releases](https://github.com/yzbh007/WinYtdlp/releases/latest) (no extra VC++ Redistributable required; statically linked with `+crt-static`):

- **Installer**: `WinYtdlp-Setup-<version>-windows-x64.exe`
  - 5-language setup wizard (`简体中文 / 繁體中文 / English / 日本語 / 한국어`) that syncs the chosen language to first launch; per-user install without admin rights, optional `PATH` registration, and data-preserving in-place upgrades.
- **Portable**: `WinYtdlp-<version>-windows-x64-portable.zip`
  - Extract and run `win-ytdlp.exe` directly (auto-detects Windows UI language on first launch).

After launching, open **Core & Env** to download official `yt-dlp` and `ffmpeg` binaries with one click (or point to existing local binaries).

---

## Tech Stack

| Layer | Crates / Tools | Purpose |
| :--- | :--- | :--- |
| Desktop GUI | `eframe 0.34`, `egui 0.34`, `egui_extras`, `egui_software_backend` | Hardware-accelerated UI, stream table, CPU software fallback |
| Async Runtime | `tokio 1.40`, `tokio-util`, `futures-util` | Concurrency gate, cancellation/pause tokens, async I/O |
| Network & Verify | `reqwest 0.12` (`rustls-tls`), `sha2`, `zip` | Resumable HTTP, GitHub Releases updater, SHA-256 verification |
| Persistence | `sqlx 0.8` (`sqlite`), `serde`, `serde_json` | SQLite WAL queue & logs, JSON config & presets |
| CLI Parsing | `clap 4.5` | Startup flags and `yt-dlp`-compatible CLI mode |
| OS Integration | `rfd`, `arboard`, `open`, `dirs`, `winresource` | Native dialogs, clipboard watcher, Explorer reveal, PE metadata |

---

## CLI Mode (Optional)

> If you check **Add install directory to PATH** during setup, you can invoke `win-ytdlp` from any terminal.

<details>
<summary>Show common CLI & startup flag examples</summary>

```powershell
# Force pure CPU software rendering (useful on VMs without GPU acceleration)
win-ytdlp --cpu-render

# Install or update official yt-dlp.exe / ffmpeg into managed directory
win-ytdlp --install-ytdlp
win-ytdlp --install-ffmpeg

# Print the generated yt-dlp command without downloading
win-ytdlp "https://www.youtube.com/watch?v=dQw4w9WgXcQ" --print-command -f "bv*+ba/b" --merge-output-format mp4 --embed-subs --sponsorblock-remove sponsor,intro --cookies-from-browser edge

# Direct CLI download
win-ytdlp "https://www.youtube.com/watch?v=dQw4w9WgXcQ" -f "bv*[height<=1080]+ba/b" --merge-output-format mp4 -P "D:\Videos"
```

</details>

---

## Building & Releasing from Source

### Local Development & Testing

```powershell
# Format code (max_width = 120 in rustfmt.toml)
cargo fmt
cargo fmt --check

# Lint with Clippy
cargo clippy --all-targets -- -D warnings

# Run all unit tests
cargo test --locked

# Security audit (matches CI audit.yml, reads .cargo/audit.toml)
cargo install --locked cargo-audit
cargo audit

# Run desktop GUI (Release)
cargo run --release
```

### Automated Releases (GitHub Actions)

Pushing a `v*` tag (e.g. `v0.1.0`) triggers [.github/workflows/release.yml](.github/workflows/release.yml) on `windows-latest`:
1. Runs `cargo test --locked` and `cargo build --release --locked`;
2. Verifies the Git tag matches `Cargo.toml` `version`;
3. Compiles [installer/WinYtdlp.iss](installer/WinYtdlp.iss) into the `.exe` installer alongside portable `.zip` and `SHA256SUMS.txt`;
4. Publishes assets to **GitHub Releases**.

### Local Packaging

```powershell
# Builds portable .zip; also builds .exe installer if Inno Setup 6.6+ is installed
.\scripts\build-release.ps1
```

To bundle offline `yt-dlp.exe` / `ffmpeg.exe` into the installer, place them in `bundle\` and run:

```powershell
ISCC.exe /DAppVersion=0.1.0 /DBundleDir=..\bundle installer\WinYtdlp.iss
```

---

## FAQ

<details>
<summary>1. How do I switch the UI language? Why didn't it change immediately after selecting?</summary>

Go to **Settings → General & Output → Interface Language**, pick a language, and click **Save Config** in the top-right corner to apply and persist the change.

</details>

<details>
<summary>2. Why aren't <code>yt-dlp.exe</code> and <code>ffmpeg.exe</code> bundled by default? Can I use my own?</summary>

To keep the installer small and ensure you always get the latest site extractors, binaries are not bundled by default. Open **Core & Env** to download and SHA-256 verify them with one click, or click **Custom Path...** to point to your existing executables.

</details>

<details>
<summary>3. What if the app fails to open or shows a black screen on a VM or older GPU?</summary>

WinYtdlp automatically falls back to pure CPU software rendering when GPU acceleration is unavailable. You can also force it via `win-ytdlp --cpu-render`.

</details>

<details>
<summary>4. What if YouTube, Vimeo, or Instagram asks for login or bot verification? (Firefox Recommended)</summary>

1. **Why use Firefox instead of Chrome / Edge?**
   - Modern **Chrome / Edge on Windows (Chromium 127+)** enforces **App-Bound Encryption** and locks its cookie SQLite database while running. As a result, `yt-dlp` with `--cookies-from-browser chrome` / `edge` frequently fails with database copy or DPAPI / decryption errors.
   - **Firefox** stores cookies in `cookies.sqlite` without App-Bound Encryption or exclusive locks, so `yt-dlp` can read them reliably even while Firefox is open.
2. **Automatic Firefox Cookie Fallback**:
   - When no browser cookie or `cookies.txt` is configured, if a local Firefox profile (`%APPDATA%\Mozilla\Firefox\Profiles\*\cookies.sqlite`) exists on your machine, WinYtdlp **automatically appends `--cookies-from-browser firefox` and retries** when **YouTube** (bot/sign-in check), **Vimeo** (login required), or **Instagram** (login required) fails during probing, enqueue validation, or download. Downloads started from a Firefox-probed result also inherit this setting automatically.
3. **Manual Setup**:
   - You can also select **Mozilla Firefox** under **Settings → Network & Auth → Browser Cookies**, or export a `cookies.txt` file and load it in **Cookies File (`--cookies`)**.

</details>

<details>
<summary>5. What should I do if a completed download says "Target file is locked"?</summary>

This usually means the destination file is open in a media player. Your new download is already saved in a temp file—no re-download needed. Click **Auto Save (1)** or **Save As...** on the task card, or close the locking app and click **Retry Overwrite**.

</details>

<details>
<summary>6. Where are config, queue history, and logs stored? Will upgrading overwrite them?</summary>

All user data is stored in `%LOCALAPPDATA%\WinYtdlp` (`config.json`, `history.db`, and managed binaries). In-place installer upgrades preserve this folder; uninstalling prompts whether to keep or remove it.

</details>

<details>
<summary>7. I enabled "Auto-monitor clipboard for media URLs", why didn't copying some media links auto-paste and probe?</summary>

To prevent ordinary web pages, documentation, or news articles in your clipboard from triggering unwanted background probing, the clipboard watcher uses an **allowlist filter**—not every HTTP/HTTPS URL is automatically captured:

1. **URLs currently matched by clipboard monitoring**:
   - **Direct media / manifest links**: URLs whose path ends with `.mp4`, `.mkv`, `.webm`, `.mov`, `.m4v`, `.avi`, `.flv`, `.ts`, `.mp3`, `.m4a`, `.flac`, `.wav`, `.ogg`, `.opus`, `.aac`, `.m3u8`, `.mpd`.
   - **Major video, audio, and social platforms**: e.g., YouTube, Bilibili, X / Twitter, TikTok / Douyin, Twitch, Vimeo, Niconico, SoundCloud, Bandcamp, NetEase Cloud Music, QQ Music, Kugou, Weibo, Xiaohongshu, Ixigua, Youku, iQIYI, Tencent Video, AcFun, Reddit, Instagram, Facebook, Threads, Dailymotion, Rumble, Odysee, Kick, Iwara, etc.
   - **Specific media subpaths**: TED (`/talks/`, `/playlists/`), Pinterest (`/pin/`, `pin.it`), BBC (`iplayer/`, `sounds/play/`, `programmes/`, `videos`, etc.), Fox News (`video/`, `media/`), and Arte.tv (`player/`, `videos`).
2. **What about links from other sites?**
   - If `yt-dlp` supports the site or it is a downloadable direct URL, you can still paste it manually into **Probe & Download** (or **Batch URL Import**) and click **Probe Media** or **Direct Download**.
3. **Reminder**:
   - After enabling **Auto-monitor clipboard for media URLs** under **Settings → General & Output**, make sure to click **Save Config** in the top-right corner for it to take effect.

</details>
