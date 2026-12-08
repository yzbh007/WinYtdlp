# WinYtdlp

基于现代 Rust（Edition 2024）打造的 Windows 版 `yt-dlp` 桌面客户端与全功能命令行工具。

## 核心技术栈

- **GUI 桌面界面**: `eframe 0.34` + `egui 0.34` + `egui_extras 0.34`（GPU 硬件加速 + `egui_software_backend` CPU 软件渲染双后端自动降级、Windows 系统 CJK 字体按需回退加载、深浅色双主题、实时 60s 带宽波形图、`TableBuilder` 交互式音视频流表格）
- **异步与并发引擎**: `tokio` + `tokio-util`（`CancellationToken` 任务暂停/取消、动态信号门控 1..8 并发、任务插队优先下载、Windows `CREATE_NO_WINDOW` 无黑框子进程 + Job Object 进程树托管）
- **双擎下载内核**:
  - **Managed `yt-dlp.exe` + `FFmpeg`**: 支持官方 `SHA2-256SUMS` / `checksums.sha256` 完整性校验的一键安装与更新；完整支持 `--dump-single-json` 嗅探、播放列表勾选取舍、音视频混流、直播流分段归档与无损合并、音频转码、字幕/封面/元数据/章节内嵌、SponsorBlock 去广告、时间段裁剪、`--cookies-from-browser`、`--proxy`、分片并发 `-N`
  - **Rust Native HTTP**: 基于 `reqwest` + `futures-util` 的纯 Rust 异步直链探测与带 `If-Range` / HTTP 416 自愈的断点续传引擎
- **持久化存储**: `sqlx 0.8`（SQLite WAL 模式持久化下载队列状态与任务日志）+ JSON 本地配置持久化与坏配置自动备份（`%LOCALAPPDATA%\WinYtdlp`）
- **Windows 系统集成**: `rfd` 原生文件/目录选择器、`arboard` 剪贴板监听与复制、`open` + `explorer.exe /select` 定位文件、`clap 4` 兼容 `yt-dlp` 用法的 CLI 模式

## 快速开始

### 启动桌面 GUI

```powershell
cargo run --release
```

### CLI 用法（参照 yt-dlp）

```powershell
# 一键在线下载安装/更新官方 yt-dlp.exe 内核
cargo run -- --install-ytdlp

# 仅打印生成的 yt-dlp 命令而不执行
cargo run -- "https://www.youtube.com/watch?v=dQw4w9WgXcQ" --print-command -f "bv*+ba/b" --merge-output-format mp4 --embed-subs --sponsorblock-remove sponsor,intro --cookies-from-browser edge

# 直接命令行下载
cargo run -- "https://www.youtube.com/watch?v=dQw4w9WgXcQ" -f "bv*[height<=1080]+ba/b" --merge-output-format mp4 -P "D:\Videos"
```

### 运行测试

```powershell
cargo test
```
