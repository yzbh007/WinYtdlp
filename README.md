<p align="center">
  <img src="assets/window_icon.png" alt="WinYtdlp Logo" width="96" height="96" />
</p>

<h1 align="center">WinYtdlp</h1>

---

<p align="center">
  <strong>轻量高效的 Windows 桌面端 <code>yt-dlp</code> 客户端 — 告别繁琐命令行，可视化解析、选流与批量下载音视频（同时兼容 CLI）</strong>
</p>

<p align="center">
  <a href="https://github.com/yzbh007/WinYtdlp/releases"><img src="https://img.shields.io/badge/version-v0.3.0-0ea5e9?style=flat-square" alt="version" /></a>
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
  <strong>简体中文</strong> | <a href="README.zh-TW.md">繁體中文</a> | <a href="README.en.md">English</a> | <a href="README.ja.md">日本語</a> | <a href="README.ko.md">한국어</a>
</p>

## 功能特性

- **告别繁琐命令行，高频选项全可视化**
  - 无需死记 `-f`、`-o` 模板、`--merge-output-format`、`--embed-subs`、`--sponsorblock-remove`、`--download-sections` 等复杂参数；内置画质/音频快捷预设、文件名变量一键插入与图形化进阶配置。
  - 同时保留**实时预览等价命令行**与自定义 `-f` 表达式输入，兼具图形界面的直观与命令行的灵活；需要脚本自动化时仍支持 `win-ytdlp <URL>` 命令行模式。
- **交互式解析与选流，取代 `yt-dlp -F` 肉眼对表**
  - 粘贴链接即可可视化浏览所有音视频流的封装格式、分辨率/FPS、编码、码率与文件大小，点选即可自动混流；遇到播放列表时支持自由勾选或反选指定条目批量入队。
  - 同样支持普通 HTTP/HTTPS 直链高速探测与断点续传，以及直播流分段归档与无损合并。
- **免配环境变量，`yt-dlp` + `FFmpeg` 一键托管**
  - 无需手动下载或配置系统 `PATH`；在「内核与环境」内即可一键从官方源下载/更新 `yt-dlp.exe` 与 `FFmpeg`，自动完成 `SHA-256` 完整性校验，也支持直接指定本机已有路径。
- **多任务并行队列、实时监控与安全落盘**
  - 支持 `1..8` 路并发下载、等待任务插队优先、随时暂停/取消/断点续传，并提供实时 60 秒总带宽波形图、逐任务日志查看与一键打开文件/定位文件夹。
  - 当目标文件被播放器占用时，不会报错丢失进度，可在任务卡片上直接选择「自动另存为」「另存为...」或「重试覆盖」。
- **省心的自动化、Cookie 回退与五语原生体验**
  - 支持剪贴板媒体链接自动监听捕获与批量多链接导入；遇到 YouTube / Vimeo / Instagram 登录或人机验证时，可自动检测本机 Firefox 配置并回退附加 `--cookies-from-browser firefox` 重试。
  - 原生支持 **简体中文 / 繁體中文 / English / 日本語 / 한국어** 五种语言（随系统或安装向导自动匹配）、深浅双主题，并在无 GPU 加速环境下自动降级为纯 CPU 渲染；覆盖升级完整保留配置、队列历史与托管内核。

---

## 界面截图

![WinYtdlp 简体中文界面](assets/screenshots/ui-zh-cn.png)

---

## 安装与使用

### 1. 直接下载使用（推荐）

前往 [Releases](https://github.com/yzbh007/WinYtdlp/releases/latest) 下载适合你的版本（无需额外安装 VC++ 运行库，`+crt-static` 静态链接）：

- **安装程序版**：`WinYtdlp-Setup-<version>-windows-x64.exe`
  - 支持简体中文 / 繁體中文 / English / 日本語 / 한국어 五语安装向导，并将安装所选语言同步为软件首次启动语言；支持无需管理员权限当前用户安装、可选加入 `PATH`、覆盖升级保留数据。
- **绿色便携版**：`WinYtdlp-<version>-windows-x64-portable.zip`
  - 解压后直接运行 `win-ytdlp.exe`（首次启动自动匹配 Windows 系统语言）。

首次打开客户端后，可在 **内核与环境** 中一键下载官方 `yt-dlp` 与 `ffmpeg` 内核（或手动指定本机已有路径）。

---

## 技术栈总览

| 模块 | 核心技术 / Crate | 用途说明 |
| :--- | :--- | :--- |
| 桌面 GUI | `eframe 0.34`, `egui 0.34`, `egui_extras`, `egui_software_backend` | 硬件加速界面、流表格、CPU 软件渲染自动回退 |
| 异步运行时 | `tokio 1.40`, `tokio-util`, `futures-util` | 多并发门控、取消/暂停令牌、异步文件与流处理 |
| 网络与校验 | `reqwest 0.12` (`rustls-tls`), `sha2`, `zip` | 直链断点续传、GitHub Releases 更新检查、内核 SHA-256 校验解压 |
| 持久化 | `sqlx 0.8` (`sqlite`), `serde`, `serde_json` | SQLite WAL 队列与日志存储、JSON 配置与预设模板 |
| 命令行解析 | `clap 4.5` | 启动参数解析与 `yt-dlp` 风格 CLI 兼容模式 |
| 系统集成 | `rfd`, `arboard`, `open`, `dirs`, `winresource` | 原生对话框、剪贴板监听、资源管理器定位、PE 图标与版本信息 |

---

## 命令行模式（CLI，可选）

> 安装时勾选 **“将安装目录添加到 PATH”** 后，可在任意终端直接调用 `win-ytdlp`。日常使用桌面端可忽略本节。

<details>
<summary>展开查看常用 CLI 与启动参数示例</summary>

```powershell
# 强制以纯 CPU 软件渲染启动桌面界面（适用于无 GPU 加速的虚拟机）
win-ytdlp --cpu-render

# 一键下载或更新官方 yt-dlp.exe / ffmpeg 套件到本机托管目录
win-ytdlp --install-ytdlp
win-ytdlp --install-ffmpeg

# 仅打印生成的 yt-dlp 命令而不执行下载
win-ytdlp "https://www.youtube.com/watch?v=dQw4w9WgXcQ" --print-command -f "bv*+ba/b" --merge-output-format mp4 --embed-subs --sponsorblock-remove sponsor,intro --cookies-from-browser edge

# 命令行直接下载
win-ytdlp "https://www.youtube.com/watch?v=dQw4w9WgXcQ" -f "bv*[height<=1080]+ba/b" --merge-output-format mp4 -P "D:\Videos"
```

</details>

---

## 从源码构建与发布

### 本地开发与测试

```powershell
# 代码格式化（遵循 rustfmt.toml 中的 max_width = 120）
cargo fmt
cargo fmt --check

# 静态代码检查（Clippy）
cargo clippy --all-targets -- -D warnings

# 运行全部单元测试
cargo test --locked

# 安全漏洞审计（与 GitHub Actions audit.yml 一致，会自动读取 .cargo/audit.toml）
cargo install --locked cargo-audit   # 首次运行安装一次即可
cargo audit

# 启动桌面 GUI（Release 模式）
cargo run --release
```

### 自动化发布（GitHub Actions）

推送以 `v` 开头的版本标签（如 `v0.1.0`）时，[.github/workflows/release.yml](.github/workflows/release.yml) 会自动在 `windows-latest` 上完成以下流程：
1. 运行 `cargo test --locked` 与 `cargo build --release --locked`；
2. 校验 Git Tag 与 `Cargo.toml` 的 `version` 一致；
3. 编译 [installer/WinYtdlp.iss](installer/WinYtdlp.iss) 生成 `.exe` 安装程序，同时打出便携版 `.zip` 与 `SHA256SUMS.txt`；
4. 自动发布到 **GitHub Releases**。

### 本地手动打包

```powershell
# 生成便携版 .zip；若本机已安装 Inno Setup 6.6+，将同步生成安装程序 .exe
.\scripts\build-release.ps1
```

如需随安装包内置离线 `yt-dlp.exe` / `ffmpeg.exe`，可将文件放入 `bundle\` 目录后执行：

```powershell
ISCC.exe /DAppVersion=0.1.0 /DBundleDir=..\bundle installer\WinYtdlp.iss
```

---

## 常见问题（FAQ）

<details>
<summary>1. 如何切换界面语言？为什么选完语言没有立刻变化？</summary>

前往 **进阶配置 → 常规与输出 → 界面语言** 选择目标语言后，需点击右上角 **「保存配置」** 才会立即生效并写入本地配置。

</details>

<details>
<summary>2. 为什么默认没有自带 <code>yt-dlp.exe</code> 和 <code>ffmpeg.exe</code>？如何使用本机已有版本？</summary>

为保持安装包轻量化并确保随时获取最新站点解析规则，软件默认不捆绑第三方内核。打开 **内核与环境** 页面即可一键从官方源下载并校验 `SHA-256`；如果本机已有对应可执行文件，也可点击 **「指定路径...」** 直接复用。

</details>

<details>
<summary>3. 在无 GPU 加速的虚拟机或老旧显卡上打不开 / 黑屏怎么办？</summary>

程序在 GPU 硬件加速不可用时会自动降级为纯 CPU 软件渲染；若特定驱动下出现异常，也可在命令行使用 `win-ytdlp --cpu-render` 强制以 CPU 软件渲染启动。

</details>

<details>
<summary>4. YouTube、Vimeo、Instagram 等站点提示需要登录或人机验证怎么办？（推荐使用 Firefox）</summary>

1. **为什么推荐使用 Firefox，而不是 Chrome / Edge？**
   - Windows 上的最新版 **Chrome / Edge（Chromium 127+）** 启用了 **App-Bound Encryption（应用绑定加密）**，且浏览器运行时会占用锁定 Cookie 数据库，导致 `yt-dlp` 使用 `--cookies-from-browser chrome` / `edge` 时经常出现无法复制数据库或解密失败（DPAPI / App-Bound Encryption 错误）。
   - **Firefox** 将 Cookie 保存在常规 `cookies.sqlite` 中，不使用应用绑定加密，也不独占锁死文件，即使在浏览器打开状态下也能被 `yt-dlp` 稳定读取。
2. **自动追加 Firefox Cookie 机制**：
   - 当未手动指定浏览器 Cookie 或 `cookies.txt` 时，只要本机存在已登录的 Firefox 配置（`%APPDATA%\Mozilla\Firefox\Profiles\*\cookies.sqlite`），在 **YouTube**（人机验证/登录限制）、**Vimeo**（需登录）或 **Instagram**（需登录）解析、校验或下载失败时，程序会**自动检测并追加 `--cookies-from-browser firefox` 重试**；若解析阶段触发了 Firefox 回退，后续发起的下载任务也会自动继承该设置。
3. **手动配置方式**：
   - 你也可以在 **进阶配置 → 网络与鉴权 → 浏览器 Cookie** 中直接选择 **Mozilla Firefox**，或使用浏览器插件导出 `cookies.txt` 后在 **Cookie 文件 (`--cookies`)** 中导入。

</details>

<details>
<summary>5. 下载完成时提示「目标文件被占用」怎么办？</summary>

通常是因为目标文件正在被播放器或其他程序打开。此时新文件已下载至临时文件，无需重新下载：在任务卡片上直接点击 **「自动另存为 (1)」** 或 **「另存为...」** 即可完成保存，也可关闭占用程序后点击 **「重试覆盖」**。

</details>

<details>
<summary>6. 配置文件、下载队列和日志保存在哪里？覆盖升级会丢失吗？</summary>

所有用户数据均保存在 `%LOCALAPPDATA%\WinYtdlp`（包含 `config.json`、`history.db` 及托管内核）。使用安装程序覆盖升级时不会清理该目录；卸载时会弹窗询问是否保留或一并删除。

</details>

<details>
<summary>7. 开启了「剪贴板链接自动监听」，为什么复制某些媒体链接后没有自动粘贴并解析？</summary>

为避免在日常浏览时把普通网页、技术文档或新闻文章误判为媒体链接并触发后台解析，剪贴板监听采用了**白名单过滤机制**，并非所有 HTTP/HTTPS 链接都会自动触发：

1. **当前支持自动监听的链接类型**：
   - **常见媒体/清单直链**：URL 路径以 `.mp4`、`.mkv`、`.webm`、`.mov`、`.m4v`、`.avi`、`.flv`、`.ts`、`.mp3`、`.m4a`、`.flac`、`.wav`、`.ogg`、`.opus`、`.aac`、`.m3u8`、`.mpd` 等后缀结尾的链接。
   - **主流音视频及社交平台域名**：如 YouTube、Bilibili、X / Twitter、TikTok / 抖音、Twitch、Vimeo、Niconico、SoundCloud、Bandcamp、网易云音乐、QQ 音乐、酷狗、微博、小红书、西瓜视频、优酷、爱奇艺、腾讯视频、AcFun、Reddit、Instagram、Facebook、Threads、Dailymotion、Rumble、Odysee、Kick、Iwara 等。
   - **特定媒体子路径**：如 TED（`/talks/`、`/playlists/`）、Pinterest（`/pin/`、`pin.it`）、BBC（`iplayer/`、`sounds/play/`、`programmes/`、`videos` 等）、Fox News（`video/`、`media/`）、Arte.tv（`player/`、`videos`）。
2. **不在监听范围内的链接如何处理？**
   - 只要 `yt-dlp` 支持该站点或直链可下载，你仍可直接在 **新建与解析** 输入框中手动粘贴并点击 **「解析媒体」** / **「直接下载」**（或使用 **「批量多链接导入」**）。
3. **注意事项**：
   - 在 **进阶配置 → 常规与输出** 中勾选 **「剪贴板链接自动监听」** 后，请记得点击右上角 **「保存配置」** 使其生效。

</details>
