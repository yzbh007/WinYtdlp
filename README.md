<p align="center">
  <img src="assets/window_icon.png" alt="WinYtdlp Logo" width="96" height="96" />
</p>

<h1 align="center">WinYtdlp</h1>

---

<p align="center">
  <strong>基于 Rust (Edition 2024) 打造的现代化 Windows 桌面端与全功能命令行 <code>yt-dlp</code> 客户端</strong>
</p>

<p align="center">
  <a href="https://github.com/yzbh007/WinYtdlp/releases"><img src="https://img.shields.io/badge/version-v0.1.0-0ea5e9?style=flat-square" alt="version" /></a>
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

## 功能特性

- **双渲染后端桌面界面**
  - 基于 `eframe 0.34` + `egui 0.34` 构建，默认使用 GPU 硬件加速，并在无 3D 加速的虚拟机或旧驱动环境下自动降级为 `egui_software_backend` 纯 CPU 软件渲染（也支持 `--cpu-render` 强制指定）。
  - 自动按需加载 Windows 系统 CJK 字体，内置深色/浅色双主题、Toast 提示、实时 60 秒总带宽波形图、交互式音视频流选择表格及预览命令面板。
- **双擎异步下载与智能调度**
  - **Managed `yt-dlp.exe` + `FFmpeg`**：支持在「内核与环境」内一键从官方源下载/更新，并自动执行 `SHA2-256SUMS` / `checksums.sha256` 完整性校验；完整支持元数据与播放列表嗅探、音视频混流、直播流分段归档与无损合并、音频提取转码、字幕/封面/章节/元数据内嵌、SponsorBlock 片段标记与剪除、时间段裁剪、`--cookies-from-browser`（含登录受限站点自动回退）、分片并发 `-N` 等能力。
  - **Rust Native HTTP 直链引擎**：基于 `reqwest`（`rustls`）+ `futures-util` 的纯 Rust 直链探测与下载引擎，支持 `If-Range` / HTTP 416 自愈的断点续传。
- **高可靠队列与进程治理**
  - `tokio` 异步任务调度，支持 `1..8` 路动态并发控制、等待任务插队优先、基于 `CancellationToken` 的平滑暂停/取消与断点续传。
  - Windows 下使用 `CREATE_NO_WINDOW` 静默拉起子进程并托管至 Job Object 进程树，避免黑框闪烁及异常退出残留子进程。
  - 下载队列与任务日志通过 `sqlx 0.8`（SQLite WAL 模式）持久化存储；全局配置与自定义预设保存于 `%LOCALAPPDATA%\WinYtdlp`，损坏时自动 `.bak` 备份恢复。
- **Windows 原生体验与无缝升级**
  - 集成单实例互斥锁（重复打开自动聚焦已有窗口）、剪贴板媒体链接监听、原生文件/目录选择器与 `explorer.exe /select` 一键定位文件。
  - 支持标准 Windows 安装程序覆盖升级（升级自动检测运行中实例，完整保留配置、队列历史与托管内核），并在「内核与环境」内置版本检测与 GitHub Releases 更新检查。

---

## 安装与使用

### 1. 直接下载使用（推荐）

前往 [Releases](https://github.com/yzbh007/WinYtdlp/releases/latest) 下载适合你的版本（无需额外安装 VC++ 运行库，`+crt-static` 静态链接）：

- **安装程序版**：`WinYtdlp-Setup-<version>-windows-x64.exe`
  - 支持简体中文 / 英文双语安装向导、无需管理员权限当前用户安装、可选将安装目录加入 `PATH`、覆盖升级保留数据。
- **绿色便携版**：`WinYtdlp-<version>-windows-x64-portable.zip`
  - 解压后直接运行 `win-ytdlp.exe`。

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
cargo clippy --all-targets

# 运行全部单元测试
cargo test --locked

# 安全漏洞审计（与 GitHub Actions audit.yml 一致，会自动读取 .cargo/audit.toml）
cargo install --locked cargo-audit   # 首次运行安装一次即可
cargo audit

# 启动桌面 GUI（Release 模式）
cargo run --release
```

<details>
<summary>展开查看项目目录结构</summary>

```text
WinYtdlp/
├── .cargo/
│   ├── audit.toml                  # cargo-audit 漏洞忽略策略（与 CI 共用）
│   └── config.toml                 # Windows MSVC 静态链接 CRT (+crt-static) 配置
├── .github/workflows/              # GitHub Actions (ci.yml / audit.yml / release.yml)
├── assets/                         # 窗口、侧边栏图标及 PE 内嵌多分辨率 app.ico
├── installer/                      # Inno Setup 安装脚本 (WinYtdlp.iss) 与简体中文语言包
├── scripts/build-release.ps1       # 本地一键打包脚本（生成 .exe 安装包、便携 .zip 与校验）
├── build.rs                        # 通过 winresource 向 exe 注入图标与版本元数据
├── Cargo.toml / Cargo.lock         # 依赖清单与精确锁定版本
├── rustfmt.toml / rust-toolchain.toml
└── src/
    ├── main.rs                     # 入口、单实例互斥锁、渲染后端选择与崩溃日志
    ├── cli.rs                      # clap 命令行参数解析与 CLI 执行模式
    ├── config.rs                   # 全局配置、下载参数、预设模板与配置备份恢复
    ├── command_builder.rs          # yt-dlp 参数拼装、命令预览与站点兼容策略
    ├── models.rs                   # 音视频流、播放列表、任务状态与进度数据模型
    ├── progress_parser.rs          # yt-dlp / FFmpeg 输出解析与进度提取
    ├── storage.rs                  # SQLx (SQLite WAL) 队列与日志持久化
    ├── engine/                     # 异步调度引擎（内核管理、探测、下载、Windows Job Object）
    └── ui/                         # egui 桌面界面（新建与解析/下载队列/进阶配置/内核与环境标签页、主题与 Toast）
```

</details>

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
