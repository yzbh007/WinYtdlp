# WinYtdlp 代码审查报告（逻辑 / 并发 / 性能 / 安全）

- **审查对象**：`C:\coderust\WinYtdlp`（基线 `HEAD = 0549d74`，Rust 2024 / `eframe + egui 0.34` / `tokio 1.40` / `sqlx 0.8` SQLite WAL）
- **审查范围**：全量静态逐行审查 `src/` 全部 20 个源文件（共 **16,404 行**）、`Cargo.toml`、`README.md`，并执行 `cargo clippy --all-targets` 与 `cargo test`
- **验证状态**：`cargo clippy --all-targets` 0 error / 1 warning；`cargo test` 68 passed / 0 failed
- **报告说明**：本报告仅收录**当前最新代码中真实存在且需要处理的有效问题**（共 **32 项**：`P0` 3 项、`P1` 11 项、`P2` 10 项、`P3` 8 项），每项均给出精确源码位置、根本原因推导与可直接落地的代码级修改方案。

严重度定义：
- `P0`：可导致用户原有文件被误删、下载产物静默损坏或高危并发竞态，**必须优先修复**
- `P1`：功能逻辑错误、界面死锁、进程并发失控或高风险安全缺陷，**建议近期修复**
- `P2`：CPU/内存/IO 性能浪费、临时文件泄漏、跨组件一致性与隐私配置缺陷，**建议排期优化**
- `P3`：工程卫生、边缘容错加固、微优化与文档同步

---

## 一、问题总览

| 编号 | 严重度 | 类别 | 一句话描述 | 位置 |
| --- | --- | --- | --- | --- |
| **P0-01** | P0 | 数据丢失 | 自动重命名前无归属校验删除 `save_dir` 同名 sidecar，可能误删用户原有字幕/封面 | `src/engine/downloader.rs:562, 728` |
| **P0-02** | P0 | 并发损坏 | 原生 HTTP 引擎仅在成品已存在时才占位，并发同名任务共写同一 `.part` 致产物损坏 | `src/engine/downloader.rs:952, 1093` |
| **P0-03** | P0 | 并发失效 | `run_ytdlp_process` 重命名的 `ReservedPathGuard` 在重跑前即提前 `Drop`，且预检重命名未加锁 | `src/engine/downloader.rs:215, 291` |
| **P1-01** | P1 | UI 死锁 | 探测/校验子进程无超时无强杀，且「不解析直接下载」禁用「清空」按钮致挂起时面板永久锁死 | `src/engine/prober.rs:31, 349`、`src/ui/tab_probe.rs:216` |
| **P1-02** | P1 | 并发失控 | 批量导入入队的 `validate_and_prepare_enqueue` 无并发信号量，瞬间拉起 N 个 `yt-dlp` 进程 | `src/engine/mod.rs:629`、`src/ui/tab_probe.rs:681` |
| **P1-03** | P1 | 状态破坏 | 设置页每帧 `render` 原地篡改 `options.sub_langs`，抹除自定义字幕语言并产生幽灵脏状态 | `src/ui/tab_settings.rs:412, 831` |
| **P1-04** | P1 | 逻辑缺陷 | 封面嵌入失败回退 `RetryWithoutEmbedThumbnail` 重头启动 `yt-dlp`，未直接抢救已混流成品 | `src/engine/downloader.rs:324, 891` |
| **P1-05** | P1 | 错误掩盖 | 静默追加 Firefox Cookie 缺授权开关与本地库预检，未装 Firefox 时覆盖真实中文报错 | `src/engine/mod.rs:611, 634`、`src/ui/mod.rs:394` |
| **P1-06** | P1 | 逻辑错误 | `FileLocked` 状态点击「重试覆盖」仍沿用 `--no-overwrites` 不覆盖，也未直接复用现成临时文件 | `src/ui/tab_queue.rs:662`、`src/ui/mod.rs:1003` |
| **P1-07** | P1 | 路径错位 | 自动重命名篡改 `options.save_dir` 为子目录，导致 `.winytdlp_tmp` 与清理路径错位残留 | `src/engine/downloader.rs:216, 293` |
| **P1-08** | P1 | 状态竞态 | 内核异步探测完成前允许入队致引擎误判，且 `EnqueueValidated` 丢弃了已确认的引擎类型 | `src/ui/mod.rs:551, 949`、`src/engine/mod.rs:641` |
| **P1-09** | P1 | 续传正确性 | 原生 HTTP 续传无 `ETag`/`If-Range`/URL 校验，且遇 HTTP 416 直接报错无法自愈 | `src/engine/downloader.rs:1032` |
| **P1-10** | P1 | 安全/网络 | 一键安装 `yt-dlp`/`ffmpeg` 无官方 SHA-256 校验，且忽略用户 `proxy` 代理配置、无超时 | `src/engine/binary_mgr.rs:137, 238` |
| **P1-11** | P1 | 安全注入 | `extra_args` 可注入 `--exec` 任意命令执行，`output_template` 可路径穿越写出 `save_dir` | `src/command_builder.rs:125, 416` |
| **P2-01** | P2 | CPU 性能 | `EngineHandle::emit` 对每条高频进度/日志事件均立即触发整帧重绘 | `src/engine/mod.rs:474` |
| **P2-02** | P2 | CPU 性能 | Toast 存续期间（含动画结束后的数秒静止期）恒定 60fps（16ms）持续重绘 | `src/ui/toast.rs:276` |
| **P2-03** | P2 | 内存/IO | UI 主线程保存队列快照时深拷贝全部任务 400 行日志，且 SQLite 每 2 秒全表 `DELETE+INSERT` | `src/ui/mod.rs:133`、`src/storage.rs:221` |
| **P2-04** | P2 | 内存开销 | 探测参数仅对含 `?list=` 的 URL 传 `--playlist-end`，频道主页/UP 主空间一次拉取数千条 | `src/command_builder.rs:68` |
| **P2-05** | P2 | 渲染性能 | 下载队列卡片列表无可视区虚拟化剔除，累积数百条已完成记录时逐帧全量排版 | `src/ui/tab_queue.rs:378` |
| **P2-06** | P2 | 内存/排版 | 启动一次性加载 4 个字体文件（~37 MB 常驻内存），硬编码路径且将 CJK 插到西文字体之前 | `src/ui/theme.rs:140` |
| **P2-07** | P2 | 资源泄漏 | CLI 模式每次随机 UUID 导致失败/`Ctrl+C` 后 `.winytdlp_tmp/<uuid>` 永久残留；`FileLocked` 另存后未清目录 | `src/cli.rs:353`、`src/ui/mod.rs:1284` |
| **P2-08** | P2 | 状态一致性 | `pause_task` 无句柄仍改文案、原生 HTTP 暂停将 `.part` 当成品污染标题、`Finished` 缺 `run_id` | `src/ui/mod.rs:380, 998`、`src/engine/downloader.rs:1143` |
| **P2-09** | P2 | 组件一致性 | 文件名清洗实现分裂且缺保留设备名（`CON`/`NUL`）与长度限制；可用路径查找函数重复实现 | `src/engine/prober.rs:535`、`src/ui/mod.rs:1530`、`src/models.rs:969` |
| **P2-10** | P2 | 安全/容错 | 代理账号口令明文落盘 `config.json` 与 SQLite；`config.json` 损坏时静默回退默认导致预设丢失 | `src/config.rs:449`、`src/storage.rs:226` |
| **P3-01** | P3 | 配置耦合 | 预设模板编辑器混入全局 `clipboard_monitor` 开关，且 `auto_probe_on_paste` 缺少 UI 控件 | `src/ui/tab_settings.rs:49, 368` |
| **P3-02** | P3 | 进程治理 | GPU 失败拉起 `--cpu-render` 子进程的退出收尾与参数透传；`TerminateJobObject` 返回值校验 | `src/main.rs:130`、`src/engine/process_guard.rs:122` |
| **P3-03** | P3 | 容错/隐私 | `EngineHandle::new().expect(...)` 直接崩溃；`crash.log` 未对 panic 中的敏感 URL/口令脱敏 | `src/ui/mod.rs:80`、`src/main.rs:37` |
| **P3-04** | P3 | 转义加固 | `reveal_in_explorer` 的 `raw_arg` 未校验引号/控制字符；命令预览未转义 `cmd.exe` 的 `%` | `src/ui/mod.rs:1515`、`src/command_builder.rs:582` |
| **P3-05** | P3 | 垃圾清理 | `%TEMP%\winy_thumbs` 抽帧缓存无限增长；SQLite 每次启动仍建/查已废弃的 `download_history` 表 | `src/engine/prober.rs:571`、`src/storage.rs:53` |
| **P3-06** | P3 | 微优化 | 进度前缀每行分配、KPI 文本每帧重复测量、重命名序号循环无上限、`tokio` 开启 `full` 特性 | `src/progress_parser.rs:52`、`src/ui/tab_queue.rs:90`、`Cargo.toml:16` |
| **P3-07** | P3 | 提示/卫生 | 默认开启封面/元数据/章节内嵌缺少耗时说明；`downloader.rs` 测试存在 1 处 Clippy 警告 | `src/config.rs:295`、`src/engine/downloader.rs:1740` |
| **P3-08** | P3 | 文档同步 | `README.md` 仍写 `egui 0.31` 与旧版“下载历史归档”；`prober.rs` 报错仍提示“【内核与历史】” | `README.md:7`、`src/engine/prober.rs:179` |

---

## 二、P0：数据丢失、产物损坏与高危并发竞态

### P0-01 自动重命名前无归属校验删除 `save_dir` 同名 sidecar，可能误删用户原有文件

- **位置**：`src/engine/downloader.rs:562-570`、`728-740`
- **问题原因**：
  1. 下载任务通过 `-P temp:<save_dir>/.winytdlp_tmp/<task_id>` 隔离中间文件。当 `yt-dlp` 下载字幕或封面并输出 `[download] Destination: <temp_dir>\Video.zh-Hans.srt` 时，`563-566` 行因 `is_temp == true`，没有记录临时目录内的真实路径，而是拼出了**目标目录路径 `options.save_dir.join(fname)`** 推入 `downloaded_sidecar_paths`。
  2. 随后主媒体命中 `[download] D:\Videos\Video.mp4 has already been downloaded`（`AutoRename` 首轮携带 `--no-overwrites`），子进程返回 0 且进入 `728-739` 行自动重命名分支。
  3. 代码直接遍历 `downloaded_sidecar_paths` 执行 `std::fs::remove_file(sidecar)`。若 `D:\Videos\Video.zh-Hans.srt` 是用户**原本就存放在目录里的精校字幕/封面**（甚至本次 `yt-dlp` 因 `--no-overwrites` 根本未覆盖它，新字幕仍停留在 `temp_dir`），用户的原有文件会被直接删除且不可恢复。
- **修改方案**：
  记录本次 `run_ytdlp_once` 启动时间戳 `run_started_at = SystemTime::now()`（以及启动前目标文件是否已存在）。对 `temp_dir` 内的临时文件可直接清理；对 `save_dir` 下的文件，**仅当确认该文件在本次运行启动前不存在（或创建时间 `>= run_started_at`）**时才允许删除：

```rust
// src/engine/downloader.rs
#[derive(Clone)]
struct SidecarCandidate {
    actual_path: PathBuf,
    final_target: Option<(PathBuf, bool)>, // (target_path, existed_before_run)
}

// 1) 在 ParsedLine::Destination 分支（约 562 行）收集时检查目标此前是否已存在：
if current_dest_is_sidecar {
    let final_target = if is_temp {
        path.file_name().map(|fname| {
            let dst = options.save_dir.join(fname);
            let existed = dst.exists();
            (dst, existed)
        })
    } else {
        None
    };
    downloaded_sidecars.push(SidecarCandidate {
        actual_path: path.clone(),
        final_target,
    });
    if !is_temp {
        fallback_sidecar_path = Some(path);
    }
}

// 2) 在取消（701 行）与 NeedsAutoRename（736 行）清理时严格校验归属：
for sc in &downloaded_sidecars {
    if sc.actual_path.starts_with(&temp_dir) {
        let _ = std::fs::remove_file(&sc.actual_path);
    } else if let Ok(meta) = std::fs::metadata(&sc.actual_path)
        && meta.created().is_ok_and(|c| c >= run_started_at)
    {
        let _ = std::fs::remove_file(&sc.actual_path);
    }
    if let Some((ref dst, existed_before)) = sc.final_target
        && !existed_before
        && dst.exists()
    {
        let _ = std::fs::remove_file(dst);
    }
}
```

---

### P0-02 原生 HTTP 引擎并发同名任务共写同一个 `.part` 导致产物损坏

- **位置**：`src/engine/downloader.rs:952-1003`、`1093-1114`
- **问题原因**：
  `run_native_http` 仅在 `if final_path.exists()` 为真时才调用 `reserve_available_path(&final_path)`。当目标文件 `x.mp4` 尚未下载完成（磁盘上只有正在写的 `.part` 或两个任务刚同时启动）时，`final_path.exists()` 为 `false`：
  - 同一 URL 被入队两次，或两个末段同名的不同直链（如 `https://a.com/x.mp4` 与 `https://b.com/x.mp4`）同时被 `ConcurrencyGate` 放行；
  - 两个 worker 算出完全相同的 `final_path = save_dir/x.mp4` 与 `part_path = save_dir/x.mp4.part`，并发 `File::create` / `append` 写入同一文件，互相覆盖或交错追加，最终 `rename` 出内容损坏且无任何报错的媒体文件。
- **修改方案**：
  1. **无条件走 `RESERVED_PATHS` 原子占位**：无论 `final_path` 此刻是否已落盘，都在 `RESERVED_PATHS` 互斥锁内一次性判定 `!target.exists() && !set.contains(target)`，否则自动分配 `(1)`、`(2)` 并插入集合占位。
  2. **将原生 HTTP 的 `.part` 迁入任务专属隐藏目录 `task_temp_dir(&job.options.save_dir, job.task_id)`**：与 `yt-dlp` 引擎完全对齐，不同 `task_id` 的 `.part` 物理隔离，暂停后续传仍按自身 `task_id` 精确找回，取消/移除时由现有的 `cleanup_task_temp_dir` 一并清理：

```rust
// src/engine/downloader.rs
enum PathReservation {
    Reserved(ReservedPathGuard),
    SkipExisting(PathBuf),
}

fn acquire_output_path(target: &Path, mode: OverwriteMode) -> PathReservation {
    let lock = RESERVED_PATHS.get_or_init(|| Mutex::new(HashSet::new()));
    let mut set = lock.lock().unwrap_or_else(|e| e.into_inner());

    match mode {
        OverwriteMode::SkipExisting if target.exists() => PathReservation::SkipExisting(target.to_path_buf()),
        OverwriteMode::AutoRename | OverwriteMode::SkipExisting => {
            let chosen = if !target.exists() && !set.contains(target) {
                target.to_path_buf()
            } else {
                find_next_available_path_locked(target, &set)
            };
            set.insert(chosen.clone());
            PathReservation::Reserved(ReservedPathGuard(chosen))
        }
        OverwriteMode::ForceOverwrite => {
            // 若另一活跃 worker 正在写同一目标路径，自动避让防止并发写坏；否则直接锁定原路径覆盖
            let chosen = if !set.contains(target) {
                target.to_path_buf()
            } else {
                find_next_available_path_locked(target, &set)
            };
            set.insert(chosen.clone());
            PathReservation::Reserved(ReservedPathGuard(chosen))
        }
    }
}

// run_native_http 内部：
let raw_target = job.options.save_dir.join(&filename);
let _reserved_guard = match acquire_output_path(&raw_target, job.options.overwrite_mode) {
    PathReservation::SkipExisting(existing) => { /* 发送已跳过事件并返回 */ return; }
    PathReservation::Reserved(g) => g,
};
let final_path = _reserved_guard.0.clone();

let temp_root = job.options.save_dir.join(TEMP_ROOT_NAME);
let temp_dir = task_temp_dir(&job.options.save_dir, job.task_id);
let _ = tokio::fs::create_dir_all(&temp_dir).await;
mark_dir_hidden(&temp_root);
let part_path = temp_dir.join(format!("{filename}.part"));
```

---

### P0-03 `run_ytdlp_process` 重命名的 `ReservedPathGuard` 提前 `Drop` 失效，且入队预检重命名未加锁

- **位置**：`src/engine/downloader.rs:291-323`、`162-230`
- **问题原因**：
  1. 在 `run_ytdlp_process` 的 `YtdlpRunOutcome::NeedsAutoRename` 分支中：
     ```rust
     YtdlpRunOutcome::NeedsAutoRename(existing_path) => {
         allow_auto_rename = false;
         let guard = reserve_available_path(&existing_path); // 申请锁住 `video (1).mp4`
         let next_path = guard.0.clone();
         ...
     } // ← 第 323 行：match 分支作用域结束，`guard` 立即析构并从 RESERVED_PATHS 移除！
     ```
     下一轮 `run_ytdlp_once` 甚至还没 `spawn` 子进程，`video (1).mp4` 的占位就已经释放了！当两个并发任务同时碰到 `video.mp4` 已存在时，都会拿到 `video (1).mp4`，且因重跑时 `overwrite_mode` 被改成了 `SkipExisting`（`--no-overwrites`），后落盘的任务会被误判为“已存在”而跳过。
  2. 同理，探测页点击「立即下载」调用的 `preflight_auto_rename_options`（`215` 行）仅调用了只读的 `find_next_available_path` 而未占位，用户连续点击或同目录已有排队任务时同样会分配出重复序号。
- **修改方案**：
  1. 将 `_reserved_guard: Option<ReservedPathGuard>` 提升至 `run_ytdlp_process` 的 `loop` 外部持有，使其生命周期完整覆盖重命名后的子进程执行全过程；并将 `allow_auto_rename` 放宽为最多允许重试 3 次以应对外部进程在运行中途新建同名文件：
  2. `preflight_auto_rename_options` 若在 UI 侧做预检，应同时检查当前 `self.tasks` 队列中未完成任务的预期输出名，或者直接交由 worker 启动时在 `RESERVED_PATHS` 锁内统一决策。

```rust
// src/engine/downloader.rs:272
async fn run_ytdlp_process(job: &DownloadJob, ytdlp_exe: &Path, tx: &mpsc::UnboundedSender<WorkerEvent>) {
    let mut current_opts = job.options.clone();
    let mut rename_attempts: u8 = 0;
    let mut allow_thumbnail_fallback = true;
    let mut _reserved_guard: Option<ReservedPathGuard> = None; // ← 生命周期覆盖整个下载流程

    loop {
        match run_ytdlp_once(
            job,
            ytdlp_exe,
            &current_opts,
            tx,
            rename_attempts < 3,
            allow_thumbnail_fallback,
        )
        .await
        {
            YtdlpRunOutcome::Finished => break,
            YtdlpRunOutcome::NeedsAutoRename(existing_path) => {
                rename_attempts += 1;
                let guard = reserve_available_path(&existing_path);
                let next_path = guard.0.clone();
                _reserved_guard = Some(guard); // ← 持续持有占位直至 run_ytdlp_process 返回
                ...
```

---

## 三、P1：功能逻辑错误、界面死锁、并发失控与高危安全缺陷

### P1-01 探测/校验子进程无超时无强杀，且「不解析直接下载」挂起时禁用「清空」锁死界面

- **位置**：`src/engine/prober.rs:31, 349, 815, 1286`、`src/ui/tab_probe.rs:216, 232-256`
- **问题原因**：
  1. `probe_media`、`validate_media_url`、`fetch_bilibili_first_part`、`fetch_single_video_thumbnail_via_ytdlp` 全部直接调用 `cmd.output().await`，既无 `tokio::time::timeout`，也未绑定 `CancellationToken` 与 `ProcessJobGuard`（对比同文件中 `ffprobe`/`ffmpeg` 均设了 10s 超时）。
  2. 点击 UI「清空」或「返回上一级」只是将 `probe_seq` 自增以丢弃未来结果，**不会杀死后台挂起的 `yt-dlp.exe` 进程**。
  3. 更严重的是，点击「不解析直接下载」会将 `state.direct_enqueuing` 置为 `true`，而 `src/ui/tab_probe.rs:216` 规定 `let can_clear = has_clear && !state.probing && !state.direct_enqueuing;`——导致探测中与校验中**连「清空」按钮也被禁用**，一旦站点半开连接或代理不通，新建面板所有按钮全部灰死，只能强退进程。
- **修改方案**：
  1. 在 `prober.rs` 中抽取统一的受控子进程执行函数 `run_ytdlp_with_guard(cmd, timeout, cancel_token)`，附加 `ProcessJobGuard`；超时（探测 `45s`、校验 `25s`、补封面 `15s`）或取消时立即 `guard.terminate()` 强杀进程树。
  2. 在 `EngineHandle` 中维护 `active_probe_cancel: Arc<Mutex<Option<CancellationToken>>>`，新发起探测或点击 UI「取消」时自动触发取消。
  3. 在 `tab_probe.rs` 中，当 `state.probing || state.direct_enqueuing` 时，将「清空」按钮切换为**可点击的「取消」按钮**：

```rust
// src/engine/prober.rs
pub async fn run_ytdlp_captured(
    mut cmd: Command,
    timeout_dur: std::time::Duration,
    cancel: Option<&tokio_util::sync::CancellationToken>,
) -> anyhow::Result<std::process::Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = cmd.spawn()?;
    let mut job_guard = crate::engine::process_guard::attach_job_guard(&child);
    let wait_fut = child.wait_with_output();

    let token = cancel.cloned().unwrap_or_default();
    tokio::select! {
        res = tokio::time::timeout(timeout_dur, wait_fut) => {
            if let Some(mut g) = job_guard.take() { g.terminate(); }
            match res {
                Ok(out) => Ok(out?),
                Err(_) => anyhow::bail!("连接或解析超时（超过 {} 秒未响应），请检查网络或代理设置", timeout_dur.as_secs()),
            }
        }
        _ = token.cancelled() => {
            if let Some(mut g) = job_guard.take() { g.terminate(); }
            anyhow::bail!("操作已取消")
        }
    }
}
```

---

### P1-02 批量多链接导入的校验阶段无并发上限，瞬间拉起 N 个 `yt-dlp` 进程

- **位置**：`src/engine/mod.rs:629-658`、`src/ui/tab_probe.rs:351-360, 680-693`
- **问题原因**：
  批量导入虽然在 `>= 10` 条时增加了二次确认弹窗，但用户点击确认后，UI 仍在同一帧内循环发送 N 个 `ProbeAction::EnqueueSingle`，`EngineHandle::validate_and_prepare_enqueue` 对每个 URL 直接 `self.runtime.spawn` 启动 `yt-dlp --simulate` 子进程，完全绕过了下载阶段才生效的 `ConcurrencyGate`。导入 100 条链接即瞬间并发拉起 100 个 Python 进程与 100 路网络请求，极易耗尽系统内存/句柄并触发目标站点 IP 封禁。
- **修改方案**：
  参考 `EngineHandle` 中已有的 `thumbnail_semaphore`（`src/engine/mod.rs:354`），为 `validate_and_prepare_enqueue` 增加专用的 `validate_semaphore: Arc<tokio::sync::Semaphore>`（并发上限设为 `3` 或 `4`），并把 `direct_enqueuing` 从单个 `bool` 改为活跃校验计数 `pending_validations: usize`，以便 UI 准确展示 `"校验入队中 (剩余 X 条)..."`：

```rust
// src/engine/mod.rs：EngineHandle 结构体新增
validate_semaphore: Arc<tokio::sync::Semaphore>, // 初始化为 Semaphore::new(3)

pub fn validate_and_prepare_enqueue(&self, url: String, options: DownloadOptions, ytdlp_path: Option<PathBuf>) {
    let this = self.clone();
    let sem = self.validate_semaphore.clone();
    self.runtime.spawn(async move {
        let Ok(_permit) = sem.acquire_owned().await else {
            return;
        };
        // 在许可内执行 prober::validate_media_url（配合 P1-01 的 25s 超时）
        ...
    });
}
```

---

### P1-03 设置页每帧渲染时原地篡改 `options.sub_langs`，抹除自定义字幕语言并产生幽灵脏状态

- **位置**：`src/ui/tab_settings.rs:412`、`831-864`
- **问题原因**：
  `render_subtitles_panel` 在 UI 每帧绘制时直接调用 `normalize_legacy_sub_langs(&mut options.sub_langs)`：
  1. **静默丢弃用户配置**：匹配逻辑最后写了 `_ => continue`，任何不在内置 11 种语言表内的合法 `yt-dlp` 字幕规则（如 `all`、`live_chat`、`vi`、`th` 或用户经 CLI/配置文件写入的自定义正则），只要切换到「进阶配置」页渲染一帧，就会被原地抹除。
  2. **幽灵未保存状态（Phantom Dirty）**：若本地 `config.json` 存有旧格式（如 `"zh-Hans,en"`）或非内置语言，用户打开「进阶配置」未做任何点击，`self.config` 就在渲染期被改写，导致 `self.config != self.saved_config`（`is_dirty = true`），顶部「保存配置 / 取消」无故亮起；即便点「取消」恢复为 `saved_config`，下一帧渲染又被立即改脏，切换预设模板也会无故弹出未保存拦截框。
- **修改方案**：
  1. **严禁在 UI `render` 函数中修改 `AppConfig`**。将旧版字幕字段迁移逻辑移至 `AppConfig::load()`（加载时一次性迁移 `default_options` 与 `saved_presets`）。
  2. **对未知语言 token 原样保留**，多选下拉框增删内置语言时也不要过滤掉未知自定义 token：

```rust
// src/config.rs：在 AppConfig::load() 反序列化成功后调用一次
pub fn migrate_legacy_sub_langs(sub_langs: &mut String) {
    let mut cleaned: Vec<String> = Vec::new();
    for raw in sub_langs.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let mapped = match raw {
            "zh-Hans" | "zh.*" => "zh-Hans(-[A-Za-z0-9_-]{11})?",
            "zh-Hant" => "zh-Hant(-[A-Za-z0-9_-]{11})?",
            "zh-TW" => "zh-TW(-[A-Za-z0-9_-]{11})?",
            "en" | "en.*" => "en(-[A-Za-z0-9_-]{11})?",
            "ja" => "ja(-[A-Za-z0-9_-]{11})?",
            "ko" => "ko(-[A-Za-z0-9_-]{11})?",
            "fr" => "fr(-[A-Za-z0-9_-]{11})?",
            "de" => "de(-[A-Za-z0-9_-]{11})?",
            "es" => "es(-[A-Za-z0-9_-]{11})?",
            "ru" => "ru(-[A-Za-z0-9_-]{11})?",
            "pt" => "pt(-[A-Za-z0-9_-]{11})?",
            "ar" => "ar(-[A-Za-z0-9_-]{11})?",
            other => other, // ← 保留所有自定义语言代码，绝不丢弃
        };
        if !cleaned.iter().any(|s| s == mapped) {
            cleaned.push(mapped.to_string());
        }
    }
    *sub_langs = cleaned.join(",");
}
```
同时删除 `src/ui/tab_settings.rs:412` 的 `normalize_legacy_sub_langs` 调用以及 `448` 行的 `tokens.retain(|t| all_known.contains(&t.as_str()))`。

---

### P1-04 封面转换失败回退 `RetryWithoutEmbedThumbnail` 重头拉起 `yt-dlp`，未直接抢救已混流成品

- **位置**：`src/engine/downloader.rs:324-343`、`363-377`、`891-897`
- **问题原因**：
  当 AVIF 等特殊封面导致 `[ThumbnailsConvertor]` 报错退出时，音视频主文件实际上已经在 `.winytdlp_tmp/<task_id>/` 中下载并混流完成（记录在 `last_media_dest_path` 中），仅仅是最后一步嵌入封面失败导致 `yt-dlp` 未执行 `[MoveFiles]` 移入 `save_dir`。
  当前代码返回 `YtdlpRunOutcome::RetryWithoutEmbedThumbnail` 重新跑一遍 `run_ytdlp_once`：
  - 由于 `save_dir` 下尚无成品，且 `temp_dir` 内的原始分片已被 `[Merger]` 合并后删除，部分格式组合或带 `--remux-video` 的任务无法命中续传，会导致**整部大视频从 0% 重新下载**；
  - 若 `job.is_live == true`，重入 `run_ytdlp_once` 还会再次触发 `archive_live_segments` 并向可能已关播的直播流重新发起连接。
- **修改方案**：
  直接复用同文件 `848` 行 `rescue_remux_failed_source` 的抢救机制：优先检查 `last_media_dest_path` 是否已在 `temp_dir`（或 `save_dir`）生成非空媒体文件，若存在则直接将其移至 `save_dir` 完成任务（耗时 `<10ms`，零重下风险）；仅在极少数未生成主文件的情况下才回退重跑 `yt-dlp`：

```rust
// src/engine/downloader.rs:891
if saw_thumbnail_convertor
    && options.embed_thumbnail
    && last_error_line.as_deref().is_some_and(is_thumbnail_convert_error)
{
    if let Some(src_path) = last_media_dest_path.as_deref()
        && let Some(rescued) = rescue_remux_failed_source(
            src_path,
            None,
            using_temp_dir.then_some(temp_dir.as_path()),
            options,
        )
        .await
    {
        if using_temp_dir {
            cleanup_task_temp_dir(&options.save_dir, job.task_id);
        }
        let file_size = std::fs::metadata(&rescued).ok().map(|m| m.len());
        let _ = tx.send(WorkerEvent::LogLine {
            task_id: job.task_id,
            line: format!(
                "[WinYtdlp] 封面图格式不兼容，已跳过封面嵌入并直接保存已下载成品: {}",
                rescued.display()
            ),
        });
        let _ = tx.send(WorkerEvent::OutputFile {
            task_id: job.task_id,
            path: rescued.clone(),
        });
        let _ = tx.send(WorkerEvent::Finished {
            task_id: job.task_id,
            final_path: Some(rescued),
            file_size,
            error: None,
            was_paused: false,
            was_cancelled: false,
        });
        return YtdlpRunOutcome::Finished;
    }
    if allow_thumbnail_fallback {
        return YtdlpRunOutcome::RetryWithoutEmbedThumbnail;
    }
}
```

---

### P1-05 静默追加 Firefox Cookie 缺少授权开关与本地库预检，未装 Firefox 时会覆盖真实业务报错

- **位置**：`src/command_builder.rs:254-261`、`src/engine/mod.rs:611-620, 634-639`、`src/ui/mod.rs:394-434`
- **问题原因**：
  1. **真实错误被覆盖**：当 YouTube / Vimeo / Instagram 首次探测或下载报登录/人机校验错误时，代码无条件改设 `CookieBrowser::Firefox` 重跑，并直接用第二次的结果覆盖 `result`。如果用户电脑**未安装 Firefox**，第二次运行会报错 `ERROR: could not find firefox cookies database in ...`，把第一次已整理好的中文提示（如 `请先用 Firefox 登录 www.instagram.com 后再试`）覆盖成生硬的英文找不到数据库错误。
  2. **缺少隐私知情与控制开关**：读取本地浏览器 Cookie 属于敏感操作，当前既无配置开关关闭该自动行为，成功借用 Firefox Cookie 完成探测/校验入队时也未在 UI 上明确告知用户。
- **修改方案**：
  1. 在 `AppConfig` 中新增 `pub auto_firefox_cookie_fallback: bool`（在设置页 Cookie 面板提供显式勾选开关），并在触发回退前先检查 `%APPDATA%\Mozilla\Firefox\Profiles\*\cookies.sqlite` 是否存在——若本机无 Firefox Cookie 库则直接跳过回退。
  2. 若 Firefox 重试仍失败且错误涉及 Cookie 数据库读取失败，保留首次的业务错误 `first_err`。
  3. 回退成功时弹出 `ToastKind::Info` 或在探测卡片显示徽章 `"已使用 Firefox 登录态"`：

```rust
// src/command_builder.rs
pub fn has_firefox_cookie_db() -> bool {
    let Some(roaming) = dirs::data_dir() else {
        return false;
    };
    let profiles = roaming.join("Mozilla").join("Firefox").join("Profiles");
    std::fs::read_dir(profiles)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.path().join("cookies.sqlite").is_file())
}

// src/engine/mod.rs（probe / validate_and_prepare_enqueue）
if let Err(ref first_err) = result
    && auto_firefox_enabled
    && can_auto_retry_with_firefox_cookies(&url, first_err, &options)
    && crate::command_builder::has_firefox_cookie_db()
{
    let mut firefox_opts = options.clone();
    firefox_opts.cookie_browser = CookieBrowser::Firefox;
    match prober::probe_media(&url, &firefox_opts, ytdlp_path.as_deref()).await {
        Ok(info) => {
            used_firefox_fallback = true;
            result = Ok(info);
        }
        Err(retry_err) => {
            let retry_msg = retry_err.to_string();
            if !retry_msg.to_ascii_lowercase().contains("cookies") {
                result = Err(retry_msg);
            }
        }
    }
}
```

---

### P1-06 `FileLocked` 状态下点击「重试覆盖」实际未覆盖，且未优先复用已下载的临时文件

- **位置**：`src/ui/tab_queue.rs:662-664`、`src/ui/mod.rs:1003-1027`
- **问题原因**：
  `FileLocked` 状态下的「重试覆盖」按钮发送的是通用的 `QueueAction::ResumeOrRetry(task.id)`，该动作原封不动沿用任务原有的 `options.overwrite_mode`（默认为 `OverwriteMode::AutoRename`，生成 `--no-overwrites`）。当用户关闭播放器解除文件占用后点击「重试覆盖」：
  1. 不仅需要重新联网跑流程，而且因为 `--no-overwrites` 会触发自动重命名，最终生成的是 `video (1).mp4` 而不是覆盖原 `video.mp4`，与按钮文案完全相悖；
  2. 实际上 `TaskStatus::FileLocked { target_path, temp_path: Some(tmp) }` 中的 `tmp` 已经是完整下载好的新成品，解除占用后只需一次本地文件移动即可瞬间覆盖，根本无需重下。
- **修改方案**：
  新增独立动作 `QueueAction::RetryOverwriteLocked(Uuid)`：若 `temp_path` 仍在磁盘上，直接尝试原子替换/移动 `temp_path -> target_path`（失败则弹 Toast 提示文件仍被占用，保持 `FileLocked` 状态不丢临时成品）；仅当 `temp_path` 已不存在时，将 `task.options.overwrite_mode = OverwriteMode::ForceOverwrite` 后重新入队下载：

```rust
// src/ui/mod.rs
QueueAction::RetryOverwriteLocked(id) => {
    let locked = self.tasks.iter().find(|t| t.id == id).and_then(|t| {
        if let TaskStatus::FileLocked { target_path, temp_path } = &t.status {
            Some((target_path.clone(), temp_path.clone(), t.options.save_dir.clone()))
        } else {
            None
        }
    });
    let Some((target_path, temp_opt, save_dir)) = locked else { continue; };

    if let Some(tmp) = temp_opt.filter(|p| p.exists()) {
        // 先尝试移除旧目标（若仍被播放器锁住，此处 remove_file 会立即返回 PermissionDenied，不会破坏 tmp）
        if target_path.exists() && let Err(e) = std::fs::remove_file(&target_path) {
            self.show_toast_kind(ToastKind::Warn, format!("目标文件仍被其他程序占用，请先关闭占用程序: {e}"));
            continue;
        }
        match move_temp_file(&tmp, &target_path) {
            Ok(sz) => {
                cleanup_task_temp_dir(&save_dir, id);
                if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
                    task.output_path = Some(target_path);
                    task.status = TaskStatus::Completed;
                    task.completed_at = Some(Utc::now());
                    task.progress.percent = 100.0;
                    task.progress.downloaded_bytes = sz;
                    task.progress.total_bytes = Some(sz);
                    task.progress.stage_label = "已覆盖保存".to_string();
                }
                self.persist_queue_now();
                self.show_toast_kind(ToastKind::Success, "已成功覆盖保存目标文件");
            }
            Err(e) => self.show_toast_kind(ToastKind::Error, format!("覆盖保存失败: {e}")),
        }
        continue;
    }

    // temp_path 不存在时，强制设为 ForceOverwrite 重新下载
    if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
        task.options.overwrite_mode = crate::config::OverwriteMode::ForceOverwrite;
    }
    self.handle_queue_actions(vec![QueueAction::ResumeOrRetry(id)]);
}
```

---

### P1-07 自动重命名改写 `options.save_dir` 为子目录，导致临时目录与清理路径错位

- **位置**：`src/engine/downloader.rs:216-225`、`293-302`
- **问题原因**：
  当输出模板包含子目录（例如 `%(uploader)s/%(title)s.%(ext)s`）且命中同名文件触发重命名时，`next_path.parent()` 是 `<save_dir>/<uploader>`。`preflight_auto_rename_options` 与 `run_ytdlp_process` 直接执行了 `options.save_dir = parent.to_path_buf()`：
  - 在 `run_ytdlp_process` 内部改写 `current_opts.save_dir` 后，下一轮 `task_temp_dir` 会在子目录下创建 `<save_dir>/<uploader>/.winytdlp_tmp/<task_id>`；
  - 但 UI 层 `DownloadTask.options.save_dir` 仍是根 `<save_dir>`，一旦任务暂停后取消、失败后移除或重启清理，`cleanup_task_temp_dir(&task.options.save_dir, id)` 去根目录清理，子目录内的隐藏 `.winytdlp_tmp` 永远沦为无法清理的孤儿目录。
- **修改方案**：
  **严禁在重命名时修改 `save_dir`**。计算 `next_path` 相对于原 `options.save_dir` 的相对子目录前缀，拼入 `output_template` 中，保证 `-P <save_dir>` 与 `-P temp:<save_dir>/.winytdlp_tmp/<task_id>` 始终锚定在原根目录：

```rust
// src/engine/downloader.rs：替换 216-224 行及 293-301 行
let rel_dir = next_path
    .parent()
    .and_then(|p| p.strip_prefix(&options.save_dir).ok())
    .filter(|rel| !rel.as_os_str().is_empty());
let escaped_stem = next_path
    .file_stem()
    .and_then(|s| s.to_str())
    .unwrap_or("video")
    .replace('%', "%%");
current_opts.output_template = match rel_dir {
    Some(rel) => {
        let rel_norm = rel.to_string_lossy().replace('\\', "/").replace('%', "%%");
        format!("{rel_norm}/{escaped_stem}.%(ext)s")
    }
    None => format!("{escaped_stem}.%(ext)s"),
};
current_opts.overwrite_mode = OverwriteMode::SkipExisting;
```

---

### P1-08 内核异步探测完成前固定下载引擎，且 `EnqueueValidated` 丢弃已确认的引擎类型

- **位置**：`src/ui/mod.rs:551-559, 949`、`src/engine/mod.rs:41-47, 641`
- **问题原因**：
  1. 启动时 `binaries` 初始为 `None`，异步 `detect_binaries` 完成后才置 `self.binaries_checked = true`。`can_resume_engine` 检查了 `binaries_checked`，但 `enqueue_task` 与 `ProbeAction::EnqueueSingle` 均未检查——启动瞬间通过剪贴板或手工加入的 `.mp4` 直链会被固定为 `EngineKind::NativeHttp`（无 ffmpeg 后处理/元数据内嵌），普通网页链接则会误跳「内核与环境」报错。
  2. `prober::validate_media_url` 已经精确返回了 `(title, extractor, thumbnail, kind)`（例如 `yt-dlp` 不支持某冷门直链回退为 `NativeHttp`），但 `src/engine/mod.rs:641` 写成 `Ok((title, extractor, thumbnail, _kind))` 直接丢弃，随后 `enqueue_task` 又看见 `ytdlp_path.is_some()` 强行指派给 `EngineKind::YtDlp`，导致正式下载必然失败。
- **修改方案**：
  1. `EngineEvent::EnqueueValidated` 增加 `engine_kind: EngineKind` 字段并传递给 `enqueue_task(..., engine_override: Option<EngineKind>)`，优先采用校验结论。
  2. 在 `enqueue_task`、`start_probe_inner` 及 `ProbeAction::EnqueueSingle` 入口统一判断：若 `!self.binaries_checked`，提示 `"正在检测内核环境，请稍候片刻..."` 并阻止过早固化引擎。

---

### P1-09 原生 HTTP 断点续传缺少 `ETag` / `If-Range` 一致性校验与 HTTP 416 自愈

- **位置**：`src/engine/downloader.rs:1032-1091`
- **问题原因**：
  1. `run_native_http` 发现 `.part` 非空即无条件发送 `Range: bytes=<existing_len>-`，未携带 `If-Range` 头，也未校验该 `.part` 是否来自同一 URL。若远端资源已更新且服务端支持 Range，会把新版本的后半段直接 `append` 到旧版本前半段上，产生静默损坏文件。
  2. 若上次暂停瞬间文件其实已收完所有字节（`existing_len == 远端文件总长`）或远端文件变小，发送 `Range: bytes=<existing_len>-` 时标准 HTTP 服务器会返回 `416 Range Not Satisfiable`。当前 `1062` 行 `!resp.status().is_success()` 直接报错失败，且用户点「重试」仍会继续发同样的 `Range` 陷入永久 416 失败死循环。
- **修改方案**：
  1. 配合 **P0-02** 将 `.part` 置于 `.winytdlp_tmp/<task_id>/` 内，首次收到响应时将 `{ url, etag, last_modified, total_bytes }` 写入同目录 `part.meta.json`。
  2. 续传时校验 `meta.url == job.url`，若有 `etag`（非弱验证器 `W/`）或 `last_modified`，随 `Range` 一并发送 `If-Range` 头（远端未变返回 `206` 续传；远端已变自动返回 `200` 全量重传并走 `File::create` 截断重写）。
  3. 若响应状态码为 `StatusCode::RANGE_NOT_SATISFIABLE (416)`：若已知 `meta.total_bytes == Some(existing_len)` 且 `existing_len > 0` 可直接完成落盘，否则删除旧 `.part` 与 `part.meta.json` 自动重发一次不带 `Range` 的全量 `GET` 请求。

---

### P1-10 一键安装 `yt-dlp` / `ffmpeg` 缺少官方 SHA-256 校验，且忽略代理配置、无超时

- **位置**：`src/engine/binary_mgr.rs:11-14, 137-180, 238-286`、`src/engine/mod.rs:576-602`、`src/cli.rs:285-313`
- **问题原因**：
  1. **无哈希完整性校验**：下载 `yt-dlp_win.zip` 与 `ffmpeg-master-latest-win64-gpl.zip` 后未校对官方 Release 同步发布的 `SHA2-256SUMS` / `checksums.sha256` 即解压并运行 `--version`。若链路遭遇恶意中间人根证书或镜像劫持，存在任意代码执行风险。
  2. **忽略用户代理与无超时**：`install_or_update_ytdlp` 与 `install_or_update_ffmpeg` 使用无配置的 `reqwest::Client::builder().build()`，完全忽略用户在设置页填好的 `config.default_options.proxy`，也没有设置 `connect_timeout` 与流分块读取超时——在需经代理访问 GitHub 的网络环境下，一键安装必定直连卡死或失败。
- **修改方案**：
  1. `Cargo.toml` 引入轻量纯 Rust 库 `sha2 = "0.10"`。
  2. 为 `install_or_update_ytdlp` 与 `install_or_update_ffmpeg` 增加 `proxy: Option<&str>` 参数（GUI 与 CLI 传入 `config.default_options.proxy`），统一设置 `connect_timeout(15s)` 与单 chunk 读取 `timeout(30s)`。
  3. 先拉取官方校验文件解析出对应 zip 的预期 SHA-256，在流式写盘的同时计算实际 SHA-256，不一致则删除 `.zip.part` 并报错中止：

```rust
// Cargo.toml: sha2 = "0.10"
// src/engine/binary_mgr.rs
use sha2::{Digest, Sha256};

const YTDLP_SUMS_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";
const FFMPEG_SUMS_URL: &str = "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download/checksums.sha256";

fn build_download_client(proxy: Option<&str>) -> anyhow::Result<reqwest::Client> {
    let mut b = reqwest::Client::builder()
        .user_agent("WinYtdlp/0.1 (Windows; Rust)")
        .connect_timeout(std::time::Duration::from_secs(15));
    if let Some(p) = proxy.map(str::trim).filter(|s| !s.is_empty()) {
        b = b.proxy(reqwest::Proxy::all(p)?);
    }
    Ok(b.build()?)
}

async fn fetch_expected_sha256(client: &reqwest::Client, sums_url: &str, filename: &str) -> anyhow::Result<String> {
    let text = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        client.get(sums_url).send(),
    )
    .await
    .map_err(|_| anyhow::anyhow!("获取官方 SHA-256 校验清单超时"))??
    .error_for_status()?
    .text()
    .await?;

    for line in text.lines() {
        let mut it = line.split_whitespace();
        if let (Some(hash), Some(name)) = (it.next(), it.next())
            && name.trim_start_matches('*') == filename
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Ok(hash.to_ascii_lowercase());
        }
    }
    anyhow::bail!("官方校验清单中未找到 {filename} 的 SHA-256 记录")
}
```

---

### P1-11 `extra_args` 可注入 `--exec` 任意命令执行，`output_template` 可路径穿越逃逸 `save_dir`

- **位置**：`src/command_builder.rs:125-131`、`416-445`
- **问题原因**：
  1. `build_download_args` 将 `split_shell_args(&options.extra_args)` 原样追加到 `yt-dlp` 参数末尾。而 `yt-dlp` 支持 `--exec <CMD>`、`--exec-before-download <CMD>`（直接调用系统 Shell 执行任意本地命令）、`--config-location`、`--load-info-json`、`--batch-file`、`--plugin-dirs` 等高危参数，也可覆盖 `-P`、`-o`、`--progress-template`。由于 `extra_args` 保存在 `config.json` 预设中，复制网上的恶意参数串或共享配置文件即等价于本地 RCE。
  2. `options.output_template` 未拦截 `..` 父目录分量、前导 `/`、`\` 或盘符（如 `D:\...`），可让下载文件写到 `save_dir` 之外的任意用户可写目录。
- **修改方案**：
  1. 在 `command_builder.rs` 中实现 `filter_safe_extra_args`，默认拦截命令执行、外部配置加载、路径重定向与内部遥测模板覆盖参数（CLI 模式如需高级脚本联动可增加显式 CLI 开关 `--allow-unsafe-extra-args` 放行，GUI 模式始终拦截）：
  2. 对 `output_template` 进行路径归一化清洗，剔除盘符前缀、前导路径分隔符，并将独立的 `..` 路径段替换为 `_`：

```rust
// src/command_builder.rs
const DANGEROUS_EXTRA_FLAGS: &[&str] = &[
    "--exec",
    "--exec-before-download",
    "--config-location",
    "--config-locations",
    "--load-info-json",
    "--batch-file",
    "-a",
    "--plugin-dirs",
    "--paths",
    "-P",
    "--output",
    "-o",
    "--progress-template",
];

pub fn sanitize_extra_args(tokens: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut skip_next = false;
    for tok in tokens {
        if skip_next {
            skip_next = false;
            continue;
        }
        let flag = tok.split('=').next().unwrap_or(&tok);
        if DANGEROUS_EXTRA_FLAGS.contains(&flag) {
            tracing::warn!("blocked unsafe extra_arg in yt-dlp invocation: {flag}");
            if !tok.contains('=') {
                skip_next = true;
            }
            continue;
        }
        out.push(tok);
    }
    out
}

pub fn sanitize_relative_output_template(tpl: &str) -> String {
    let trimmed = tpl.trim().trim_start_matches(['/', '\\']);
    // 剥离类似 "C:" 的盘符前缀
    let without_drive = if trimmed.as_bytes().get(1) == Some(&b':')
        && trimmed.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
    {
        trimmed[2..].trim_start_matches(['/', '\\'])
    } else {
        trimmed
    };
    without_drive
        .split(['/', '\\'])
        .filter(|seg| !seg.is_empty())
        .map(|seg| if seg.trim() == ".." { "_" } else { seg })
        .collect::<Vec<_>>()
        .join("/")
}
```

---

## 四、P2：性能瓶颈、资源回收、一致性与隐私加固

### P2-01 每个引擎进度/日志事件均立即触发整帧重绘

- **位置**：`src/engine/mod.rs:474-481`
- **问题原因**：
  `EngineHandle::emit` 每发送一个 `EngineEvent` 都立即调用 `ctx.request_repaint()`。下载期间 `WorkerEvent::Progress` 与 `WorkerEvent::LogLine` 按行高频产生（多任务 + `-N 4` 分片 + ffmpeg 实时刷帧时每秒可达上百次），导致 GUI 被事件流持续推满高帧率重绘。
- **修改方案**：
  对高频遥测类事件改用 `ctx.request_repaint_after(Duration::from_millis(80))`（egui 内部自动将窗口期内的多次定时请求合并为单次唤醒，约 12.5fps 刷新进度条足够顺滑），对状态变更/完成/弹窗类事件保持 `ctx.request_repaint()` 零延迟响应：

```rust
// src/engine/mod.rs:474
fn emit(&self, ev: EngineEvent) {
    let throttle = matches!(
        ev,
        EngineEvent::Worker(WorkerEvent::Progress { .. } | WorkerEvent::LogLine { .. })
            | EngineEvent::YtdlpInstallProgress { .. }
            | EngineEvent::FfmpegInstallProgress { .. }
    );
    let _ = self.event_tx.send(ev);
    if let Ok(guard) = self.repaint_ctx.lock()
        && let Some(ctx) = guard.as_ref()
    {
        if throttle {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        } else {
            ctx.request_repaint();
        }
    }
}
```

---

### P2-02 Toast 显示期间（含静止期）恒定 60fps 空转重绘

- **位置**：`src/ui/toast.rs:276-278`
- **问题原因**：
  `ToastHost::show` 末尾只要 `!self.items.is_empty()` 就固定调用 `ctx.request_repaint_after(Duration::from_millis(16))`。然而 Toast 的入场动画仅 `0.22s`、退场动画仅 `0.16s`，而 Error Toast 存续 `5.5s`——中间超过 `5.1s` 界面完全静止，却在持续以 60fps 消耗 CPU/GPU 重绘整窗（在 `--cpu-render` 软件渲染模式下尤为明显）。
- **修改方案**：
  仅在入场动画或退场动画进行中请求 `16ms` 帧间隔；处于静止展示期时，仅按剩余展示时长 `item.duration.saturating_sub(item.active_elapsed)` 请求一次到期唤醒（鼠标移入移出本身由操作系统输入事件自动触发 egui 帧，不影响悬停暂停计时）：

```rust
// src/ui/toast.rs：替换 276-278 行
let next_delay = self
    .items
    .iter()
    .map(|item| {
        let in_enter = now.saturating_duration_since(item.created_at).as_secs_f32() < ENTER_ANIM_SECS;
        if item.dismissing_at.is_some() || in_enter {
            Duration::from_millis(16)
        } else {
            item.duration
                .saturating_sub(item.active_elapsed)
                .max(Duration::from_millis(20))
        }
    })
    .min();

if let Some(delay) = next_delay {
    ctx.request_repaint_after(delay);
}
```

---

### P2-03 队列持久化快照：主线程深拷贝 400 行日志 + SQLite 全表 `DELETE + INSERT`

- **位置**：`src/ui/mod.rs:133-137`、`src/engine/mod.rs:282, 509-514`、`src/storage.rs:221-266`
- **问题原因**：
  1. `persist_queue_now` 在 UI 主线程执行 `self.tasks.clone()`，将每个 `DownloadTask` 内最多 400 行的 `logs: VecDeque<String>` 一并深拷贝，而后台 `replace_queue_tasks` 完全不使用 `logs` 字段（日志已独立存入 `queue_task_logs` 表）。
  2. `replace_queue_tasks` 每次事务都执行 `DELETE FROM queue_tasks` 再循环全量 `INSERT`。当「已完成」列表累积数百条历史任务后，即使只有 1 个下载中任务每 2 秒更新一次进度，也会在 SQLite 中全表删插数百条记录，放大磁盘写与 WAL 体积。
- **修改方案**：
  1. 新增不含 `logs` 与 `show_logs` 的轻量快照结构体 `QueueTaskSnapshot`（实现 `From<&DownloadTask>`），`persist_queue_now` 仅收集 `Vec<QueueTaskSnapshot>`，彻底消除 UI 线程日志拷贝。
  2. `storage.rs` 将全表删除重写改为 `ON CONFLICT(id) DO UPDATE` + 仅删除已不在列表中的 ID：

```rust
// src/storage.rs
pub async fn sync_queue_tasks(&self, tasks: &[QueueTaskSnapshot]) -> anyhow::Result<()> {
    let mut tx = self.pool.begin().await?;
    if tasks.is_empty() {
        sqlx::query("DELETE FROM queue_tasks").execute(&mut *tx).await?;
        tx.commit().await?;
        return Ok(());
    }
    for (idx, task) in tasks.iter().enumerate() {
        sqlx::query(
            r#"
            INSERT INTO queue_tasks (
                id, sort_order, url, title, extractor, thumbnail,
                options_json, command_preview, engine_kind,
                status_json, progress_json, output_path,
                created_at, completed_at, is_live
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
            ON CONFLICT(id) DO UPDATE SET
                sort_order = excluded.sort_order,
                title = excluded.title,
                thumbnail = excluded.thumbnail,
                options_json = excluded.options_json,
                command_preview = excluded.command_preview,
                status_json = excluded.status_json,
                progress_json = excluded.progress_json,
                output_path = excluded.output_path,
                completed_at = excluded.completed_at
            "#,
        )
        // ... binds ...
        .execute(&mut *tx)
        .await?;
    }
    // 清理已被移除的任务行
    let placeholders = (1..=tasks.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",");
    let sql = format!("DELETE FROM queue_tasks WHERE id NOT IN ({placeholders})");
    let mut del_q = sqlx::query(&sql);
    for t in tasks {
        del_q = del_q.bind(t.id.to_string());
    }
    del_q.execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
```

---

### P2-04 探测参数仅对含 `?list=` 的 URL 应用 `--playlist-end`，频道主页一次拉取数千条目

- **位置**：`src/command_builder.rs:68-76`
- **问题原因**：
  `build_probe_args` 仅当 `extract_url_query_param(&normalized_url, "list").is_some()` 为真时才追加 `--playlist-end <N>`。但绝大多数频道/播单主页 URL（如 `youtube.com/@channel/videos`、`space.bilibili.com/...`、`soundcloud.com/user/tracks`、`vimeo.com/channels/...`、`user.bandcamp.com`）**根本不含 `?list=` 查询参数**！用户在设置中配置的 `最大条目 (--playlist-end): 25` 对这些页面完全失效，`yt-dlp` 会连续翻页拉取数千条视频塞进内存 JSON。
- **修改方案**：
  默认只要 `playlist_mode != SingleVideo && playlist_items.is_empty() && !end.is_empty()` 即传递 `--playlist-end`，仅豁免“带 `?playlist=` 参数且含当前单视频 ID”的场景（如 Dailymotion 单视频附带合集定位当前分集）：

```rust
// src/command_builder.rs:68-76
let is_single_video_with_playlist_ctx = extract_url_query_param(&normalized_url, "playlist").is_some()
    && extract_current_video_id(&normalized_url).is_some();

if options.playlist_mode != PlaylistMode::SingleVideo
    && options.playlist_items.trim().is_empty()
    && !end.is_empty()
    && !is_single_video_with_playlist_ctx
{
    args.push("--playlist-end".to_string());
    args.push(end.to_string());
}
```

---

### P2-05 下载队列卡片列表缺少可视区虚拟化剔除

- **位置**：`src/ui/tab_queue.rs:378-868`
- **问题原因**：
  「下载中」与「已完成」子标签都在 `ScrollArea` 内直接 `for idx in visible_indices` 全量构建每张任务卡片（包含缩略图纹理解码查询、多段 `LayoutJob` 换行排版、进度条 Mesh 绘制与多个交互按钮）。随着「已完成」持久保留数百条下载记录或用户批量入队上百项任务，每帧 UI 构建开销随总任务数线性增长 $O(N)$。
- **修改方案**：
  由于卡片支持展开日志与多行标题导致行高可变，采用**记忆卡片高度 + `ui.clip_rect()` 可视区裁剪**：对上次测量过高度且未展开日志的卡片，若预测矩形完全落在 `clip_rect.expand(240.0)` 之外，直接用 `ui.allocate_exact_size(vec2(card_w, cached_h), Sense::hover())` 占位跳过内部 Widget 构建，使每帧实际渲染卡片数恒定为屏幕可见的 6~10 张：

```rust
// src/ui/tab_queue.rs:378 循环内
let card_h_id = ui.id().with(("queue_card_h", tasks[idx].id));
let cached_card_h = ui.ctx().data(|d| d.get_temp::<f32>(card_h_id));
let clip = ui.clip_rect().expand(240.0);
let cursor_top = ui.cursor().top();

if !tasks[idx].show_logs
    && let Some(h) = cached_card_h
    && (cursor_top + h < clip.top() || cursor_top > clip.bottom())
{
    ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
    ui.add_space(8.0);
    continue;
}

let card_resp = card_frame(palette).show(ui, |ui| {
    // 原有卡片渲染逻辑...
});
ui.ctx().data_mut(|d| d.insert_temp(card_h_id, card_resp.response.rect.height()));
ui.add_space(8.0);
```

---

### P2-06 启动加载 ~37 MB 全量候选字体、硬编码系统路径且覆盖默认西文字体度量

- **位置**：`src/ui/theme.rs:140-175`
- **问题原因**：
  `install_windows_cjk_fonts` 无条件把 `msyh.ttc`（~19 MB）、`Deng.ttf`（~16 MB）、`simhei.ttf`、`seguisym.ttf`（~2.3 MB）**全部读入内存**，且硬编码 `C:\Windows\Fonts`，并将所有字体依次 `insert(0..pos)` 到 `FontFamily::Proportional` 最前面：
  1. 造成约 37 MB 的无谓内存常驻与启动磁盘读取（其实只要加载成功 1 个中文字体，后面的 `Deng.ttf` 与 `simhei.ttf` 几乎永远不会被回退命中）；
  2. 将雅黑插到 `Proportional` 首位会让所有英文/数字 UI 文本不再使用 egui 默认优化的西文字体，且非 C 盘安装的 Windows 系统无法加载字体。
- **修改方案**：
  使用 `%WINDIR%\Fonts` 动态解析字体目录；CJK 候选列表按优先级**命中第一个即停止读取**；将选中的单个 CJK 字体与符号字体通过 `.push(...)` 作为 fallback 追加到 `Proportional` 与 `Monospace` 末尾：

```rust
// src/ui/theme.rs:140
pub fn install_windows_cjk_fonts(ctx: &egui::Context) {
    let fonts_dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
        .join("Fonts");

    let mut fonts = FontDefinitions::default();
    let mut fallback_names = Vec::new();

    for cjk_file in ["msyh.ttc", "Deng.ttf", "simhei.ttf"] {
        if let Ok(bytes) = std::fs::read(fonts_dir.join(cjk_file)) {
            let name = "win_cjk_primary".to_string();
            fonts.font_data.insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
            fallback_names.push(name);
            break; // 命中一个完整 CJK 字体即可，立省 ~20MB 常驻内存
        }
    }

    if let Ok(bytes) = std::fs::read(fonts_dir.join("seguisym.ttf")) {
        let name = "win_symbols".to_string();
        fonts.font_data.insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
        fallback_names.push(name);
    }

    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        if let Some(list) = fonts.families.get_mut(&family) {
            list.extend(fallback_names.iter().cloned());
        }
    }
    ctx.set_fonts(fonts);
}
```

---

### P2-07 CLI 模式失败/中断后临时目录永久泄漏，且 `FileLocked` 另存后未即时清理临时目录

- **位置**：`src/cli.rs:353-413`、`src/ui/mod.rs:1284-1305`
- **问题原因**：
  1. **CLI 临时目录泄漏**：`run_cli_mode` 每次运行都调用 `Uuid::new_v4()` 生成全新随机 `task_id`，使得 `yt-dlp` 在 `<save_dir>/.winytdlp_tmp/<random_uuid>` 下写入分片与 `.part`。一旦网络报错退出或用户按 `Ctrl+C` 中断进程，该隐藏目录既不会被清理，下次重跑同一条 CLI 命令时又生成新的随机 UUID，无法复用上次 `.part` 续传，导致磁盘上隐蔽堆积残缺大文件。
  2. **GUI `FileLocked` 另存遗留空目录**：`resolve_locked_task`（`src/ui/mod.rs:1284`）把 `.winytdlp_tmp/<id>/video.mp4` 移走并标记任务 `Completed` 后，未顺手调用 `cleanup_task_temp_dir(&save_dir, id)`，使 `.winytdlp_tmp/<id>`（及内部可能残留的封面/字幕临时文件）一直留到日后用户清空已完成列表才释放。
- **修改方案**：
  1. **CLI 改用基于 `(normalized_url, save_dir, format_summary)` 的确定性哈希生成 `Uuid`**（无需新增依赖，用 SHA-256 或 `blake3`/标准字节构造 `Uuid::from_bytes`），这样 CLI 失败或 `Ctrl+C` 后重跑同一命令能**直接命中原临时目录断点续传**，成功后自动由 `run_ytdlp_once` 的 `cleanup_task_temp_dir` 清理干净！同时在 CLI 绑定 `tokio::signal::ctrl_c()` 触发 `pause_flag = true; cancel_token.cancel()` 优雅收尾子进程树。
  2. 在 `src/ui/mod.rs:1285` `move_temp_file(&temp_path, &dest)` 成功后立即调用 `cleanup_task_temp_dir(&save_dir, id)`。

---

### P2-08 状态机三处边界不一致（空暂停文案卡滞、HTTP 暂停污染标题、`Finished` 缺 `run_id`）

- **位置**：`src/engine/mod.rs:830-836`、`src/ui/mod.rs:380-383, 997-1001, 1477-1484`、`src/engine/downloader.rs:1143`
- **问题原因**：
  1. **空暂停误改文案**：`QueueAction::Pause(id)` 调用 `self.engine.pause_task(id)` 时，若后台 worker 恰好在上一微秒结束并从 `controls` 移除（Finished 事件尚在 channel 队列中未消费），`pause_task` 静默 no-op，UI 却把 `stage_label` 改成了 `"正在暂停并清理进程..."`。
  2. **原生 HTTP 暂停污染任务标题**：`run_native_http` 在暂停退出时（`1143` 行）发送 `final_path: Some(part_path)`（如 `D:\demo.mp4.part`）。UI 收到后调用 `update_title_from_output_path(task, &p)`（`1479` 行），`Path::new("demo.mp4.part").file_stem()` 得到 `"demo.mp4"`，把直链任务标题改成了带扩展名的文件名，且将 `task.output_path` 覆写成了 `.part` 路径。
  3. **`WorkerEvent` 未携带 `run_id`**：目前完全依赖 `task_lock` + `relay_handle.await` 顺序避免旧运行事件干扰新运行，缺少事件级代数校验。
- **修改方案**：
  1. `EngineHandle::pause_task(&self, id: Uuid) -> bool` 返回是否成功向活跃 worker 发出暂停信号；仅返回 `true` 时 UI 才更新 `stage_label`。
  2. `src/engine/downloader.rs:1143` 暂停分支将 `final_path` 改为 `None`（启动时 `1005` 行已发送过正确的 `OutputFile { path: final_path }`）。
  3. 在 `EngineHandle::enqueue_download_inner` 的 `relay` 转发协程中捕获本次 `run_id`，若 `controls` 中该 `task_id` 已切换到更新的 `run_id` 则自动丢弃旧 `run_id` 的迟到事件。

---

### P2-09 文件名清洗逻辑与可用路径查找逻辑在多模块分裂且不完整

- **位置**：`src/engine/prober.rs:535-545`、`src/ui/mod.rs:1530-1547`、`src/models.rs:969-987`、`src/engine/downloader.rs:120-145`
- **问题原因**：
  1. 代码库中存在两套不一致的文件名清洗函数：`prober::sanitize_windows_filename` 仅替换 `<>:"/\|?*`，**未剔除控制字符、未裁剪末尾句点/空格、未处理 `CON`/`PRN`/`AUX`/`NUL`/`COM1..9`/`LPT1..9` 等 Windows 保留设备名、也无长度限制**；`ui::sanitize_path_segment` 裁剪了控制字符与末尾点/空格，但同样未处理保留设备名与超长文件名。这不仅会让原生 HTTP 落盘出资源管理器难以操作的特殊文件，也会使 `preflight_auto_rename_options` 的预测文件名与 `yt-dlp --windows-filenames` 实际文件名不一致。
  2. 递增序号找可用路径也重复实现了两份：`models::next_available_path`（不查 `.part` 也不查 `RESERVED_PATHS`，上限 999）与 `downloader::find_next_available_path`（查 `.part` 与 `RESERVED_PATHS`，但无循环上限）。
- **修改方案**：
  1. 在 `src/models.rs` 合并为唯一的 `sanitize_windows_filename(raw: &str) -> String`，所有模块统一调用：
```rust
// src/models.rs
pub fn sanitize_windows_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return "download".to_string();
    }
    let stem_upper = trimmed.split('.').next().unwrap_or(trimmed).to_ascii_uppercase();
    let is_reserved = matches!(
        stem_upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    );
    let safe = if is_reserved {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    };
    // 限制单段不超过 180 个字符，防止深层目录突破 Windows MAX_PATH (260)
    if safe.chars().count() > 180 {
        safe.chars().take(180).collect::<String>().trim_end_matches(['.', ' ']).to_string()
    } else {
        safe
    }
}
```
  2. 删除 `models::next_available_path`，统一使用 `downloader::find_next_available_path` 并为其补上 `1..=9999` 的循环上限兜底（超出时回退附加 UUID 短后缀）。

---

### P2-10 代理凭据明文写入配置/数据库，且 `config.json` 损坏时静默回退默认导致用户预设丢失

- **位置**：`src/config.rs:449-469`、`src/storage.rs:226-260`、`src/command_builder.rs:559-562`
- **问题原因**：
  1. **坏配置静默覆盖**：`AppConfig::load()` 在 `config.json` 存在但 JSON 解析失败（如断电损坏或用户手改少个逗号）时，静默返回 `Self::default()`。用户只要在界面上点一次切换深浅色主题或改并发滑块触发 `config.save()`，原有的所有自定义模板就会被默认值彻底覆盖丢失。
  2. **代理口令多处明文暴露**：当 `options.proxy` 形如 `http://user:password@proxy.corp:8080` 时，不仅 `config.json` 明文保存，连每个任务的 `command_preview`（展示在 UI 日志面板顶部、可一键复制，并持久化在 `history.db` 的 `queue_tasks` 表中）都会完整暴露明文密码。
- **修改方案**：
  1. **损坏配置自动备份与启动告警**：`AppConfig::load_with_warning() -> (Self, Option<String>)`，当文件存在但解析失败时，先将其重命名备份为 `config.json.corrupt.<timestamp>.bak`，并在 GUI 启动首帧弹出 `ToastKind::Warn` 提醒用户：
```rust
// src/config.rs
pub fn load_checked() -> (Self, Option<String>) {
    let path = Self::config_file_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return (Self::default(), None);
    };
    match serde_json::from_str::<Self>(&raw) {
        Ok(mut cfg) => {
            migrate_legacy_sub_langs(&mut cfg.default_options.sub_langs);
            for p in &mut cfg.saved_presets {
                migrate_legacy_sub_langs(&mut p.options.sub_langs);
            }
            (cfg, None)
        }
        Err(e) => {
            let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
            let bak = path.with_file_name(format!("config.json.corrupt.{ts}.bak"));
            let _ = std::fs::copy(&path, &bak);
            let warn = format!("配置文件解析失败 ({e})，已备份至 {} 并恢复默认配置", bak.display());
            tracing::warn!("{warn}");
            (Self::default(), Some(warn))
        }
    }
}
```
  2. **命令预览脱敏**：在 `build_download_args(..., for_display = true)` 分支中，通过 `mask_proxy_credentials(&options.proxy)`（用 `reqwest::Url::parse` 检测 `password().is_some()` 并替换为 `***`）生成脱敏预览，子进程实际执行（`for_display = false`）仍传真实凭据；本地落盘若需高安全等级可进一步用 Windows DPAPI (`CryptProtectData`) 加密代理字段。

---

## 五、P3：工程卫生、边缘加固、微优化与文档同步

### P3-01 设置页预设模板编辑器混入全局 `clipboard_monitor` 开关，且遗漏 `auto_probe_on_paste` 控件

- **位置**：`src/ui/tab_settings.rs:49-59, 368-372`、`src/config.rs:415-416`
- **问题原因**：
  1. `split_active_options` 在编辑任意命名模板（如「B站音频模板」）时，仍把全局的 `&mut config.clipboard_monitor` 放进左侧「输出目录与文件命名模板」卡片中一起编辑，让用户误以为剪贴板监听是按模板独立生效的。
  2. `AppConfig` 已定义并实现了 `auto_probe_on_paste: bool`（「捕获剪贴板链接后自动解析」 vs 「仅自动填入输入框不发起网络请求」，见 `src/ui/mod.rs:307`），但设置页漏画了该复选框，用户无法选择“只自动粘贴、不自动外连解析”的隐私友好模式。
- **修改方案**：
  在 `tab_settings.rs` 顶部或独立「全局自动化设置」卡片中放置 `config.clipboard_monitor` 与 `config.auto_probe_on_paste`（当 `clipboard_monitor == true` 时启用第二个复选框），与单模板的 `DownloadOptions` 视觉解耦。

---

### P3-02 GPU 失败回退 `--cpu-render` 子进程的收尾时序与 Job Object 终止返回值校验

- **位置**：`src/main.rs:130-153`、`src/engine/process_guard.rs:122-129`、`src/engine/downloader.rs:925-945`
- **问题原因**：
  1. `main.rs:143` 在 `eframe::run_native` 返回 `Err` 后直接 `cmd.arg("--cpu-render").spawn()`，未透传用户可能附加的 `--gui` 等其他原始命令行参数。
  2. `ProcessJobGuard::terminate(&mut self)` 未返回 `TerminateJobObject` 的布尔执行结果，而 `downloader::terminate_child_tree`（`926-933` 行）只要 `guard.is_assigned()` 为真就设 `used_job = true` 并跳过 `taskkill /F /T` 兜底。若极端权限场景下 `TerminateJobObject` 返回 `0`（失败），将失去 `taskkill` 二次兜底。
- **修改方案**：
  1. `ProcessJobGuard::terminate(&mut self) -> bool` 返回 `unsafe { TerminateJobObject(self.handle, 1) != 0 }`，`terminate_child_tree` 仅在返回 `true` 时才跳过 `taskkill` 兜底。
  2. `main.rs` 派生 `--cpu-render` 子进程时保留 `std::env::args_os().skip(1)` 中除 `--cpu-render` 外的原有参数。

---

### P3-03 `EngineHandle::new` 启动失败直接 `expect` 崩溃，且 `crash.log` 未脱敏敏感 URL

- **位置**：`src/ui/mod.rs:80`、`src/main.rs:37-57`
- **问题原因**：
  1. `WinYtdlpApp::init_with_ctx` 中 `EngineHandle::new(...).expect("init tokio engine")` 是全工程非测试代码里唯一的裸 `expect`；若系统线程/Socket 资源受限导致 Tokio Runtime 初始化失败，不会弹出 `main.rs` 设计的友好错误框。
  2. `install_panic_hook` 将 `format!("PANIC: {info}")` 原样写入 `crash.log`，若 panic 消息中带有含鉴权签名（如 `?token=...`、`?key=...`）或代理口令的 URL，会明文留在日志中。
- **修改方案**：
  1. 将 `EngineHandle::new` 提前到 `main.rs` 启动 GUI 之前构造并传入 `WinYtdlpApp::init_with_ctx`，初始化失败可直接复用 `main.rs` 现成的 `rfd::MessageDialog` 友好报错弹窗。
  2. `write_crash_log` 写入前用正则将 `://[^/\s:@]+:[^/\s@]+@` 替换为 `://***:***@`，并对长查询串参数做截断脱敏。

---

### P3-04 `reveal_in_explorer` 原始参数校验与命令预览的 Windows Shell 转义补全

- **位置**：`src/ui/mod.rs:1515-1517`、`src/command_builder.rs:582-602`
- **问题原因**：
  1. `reveal_in_explorer` 使用 `.raw_arg(format!("/select,\"{normalized}\""))` 绕过了标准库参数转义。虽然真实 NTFS 文件名不含 `"`，但 `output_path` 可从本地 `history.db` 反序列化加载，做一次防御性校验更稳妥。
  2. `format_command_preview` 的 `quote_arg` 只按类 Unix 方式处理了 `"`（转义为 `\"`），未处理 `%`。用户在 Windows `cmd.exe` 中粘贴预览命令时，`-o "%(title)s [%(id)s].%(ext)s"` 里的 `%` 会被 `cmd.exe` 当作环境变量语法解析错乱。
- **修改方案**：
  1. `reveal_in_explorer` 在调用 `raw_arg` 前校验 `!normalized.contains('"') && !normalized.chars().any(char::is_control)`。
  2. 命令预览默认改为 PowerShell 安全单引号格式（对含空格/`%`/`&` 的参数用 `'...'` 包裹并将内部 `'` 转义为 `''`），在 Windows 现代终端（PowerShell / Windows Terminal）中可直接零修改粘贴运行。

---

### P3-05 `%TEMP%\winy_thumbs` 抽帧缩略图缓存无限增长与 SQLite 废弃表清理

- **位置**：`src/engine/prober.rs:571-574`、`src/storage.rs:53-86`
- **问题原因**：
  1. 直链视频抽帧生成的 `%TEMP%\winy_thumbs\v3_<hash>.jpg` 从不清理，长期使用后持续占用临时目录空间。
  2. 下载历史功能下线后，生产代码已不再读写 `download_history` 表，但 `HistoryStore::migrate()` 每次启动仍执行 `CREATE TABLE IF NOT EXISTS download_history` 与 `PRAGMA table_info(download_history)`。
- **修改方案**：
  1. `EngineHandle::new` 启动后在后台低优先级任务中扫描一次 `%TEMP%\winy_thumbs`，删除修改时间超过 7 天的旧缓存图片。
  2. 将 `download_history` 建表逻辑用 `#[cfg(test)]` 隔离（或在生产 `migrate()` 中保留轻量兼容、不再做多余 `PRAGMA` 检查）。

---

### P3-06 热点路径微优化与 `tokio` 依赖特性按需裁剪

- **位置**：`src/progress_parser.rs:52`、`src/models.rs:883`、`src/ui/tab_queue.rs:90-122`、`Cargo.toml:16`
- **问题原因与修改方案**：
  1. `src/progress_parser.rs:52`：每行日志都执行 `line.strip_prefix(&format!("{PROGRESS_MARKER}|"))` 触发一次堆分配；改为编译期常量 `const PROGRESS_PREFIX: &str = "__WINYTDLP__|";` 后直接 `line.strip_prefix(PROGRESS_PREFIX)`。
  2. `src/models.rs:883`：`format_subtitle_summary` 在闭包循环内反复 `format!("{prefix}-")` / `format!("{prefix}_")`；改为在 `pick_best` 入口预构造一次 `dash_prefix` 与 `under_prefix`。
  3. `src/ui/tab_queue.rs:90-122`：顶部 5 个 KPI 徽章每帧调用 11 次 `painter().layout_no_wrap` 计算换行阈值；可按 `(active, queued, paused, failed, done)` 计数元组缓存总宽度 `chips_w`，仅计数变化时重算一次。
  4. `Cargo.toml:16`：`tokio = { version = "1.40", features = ["full"] }` 改为按需开启 `["rt-multi-thread", "fs", "process", "time", "sync", "io-util", "macros", "signal"]`，减少编译耗时与二进制冗余符号。

---

### P3-07 默认后处理选项耗时提示与 Clippy 零警告收尾

- **位置**：`src/config.rs:295-298`、`src/ui/tab_settings.rs:468-471`、`src/engine/downloader.rs:1740-1741`
- **问题原因与修改方案**：
  1. `DownloadOptions::default()` 默认开启 `embed_thumbnail = true`、`embed_metadata = true`、`embed_chapters = true`，导致每次下载完成后都会额外拉起一次 `ffmpeg` 整文件重封装（数 GB 4K 视频在机械盘上耗时较明显）。建议在 `tab_settings.rs:468` 为这三个复选框补上 `.on_hover_text("开启后下载完成时将调用 ffmpeg 写入文件，超大视频会增加后处理耗时")`。
  2. `src/engine/downloader.rs:1740-1741` 触发了全工程唯一一处 Clippy 警告（`field_reassign_with_default`）：
```rust
// 将：
let mut opts = DownloadOptions::default();
opts.save_dir = root.clone();
// 改为：
let opts = DownloadOptions {
    save_dir: root.clone(),
    ..Default::default()
};
```
即可实现 `cargo clippy --all-targets` **0 error / 0 warning**。

---

### P3-08 `README.md` 与界面报错文案同步更新

- **位置**：`README.md:7-13`、`src/engine/prober.rs:179`
- **问题原因与修改方案**：
  1. `README.md` 仍写着 `eframe 0.31 + egui 0.31 + egui_extras 0.31` 以及“SQLite WAL 模式保存下载历史归档”。应更新为 `0.34`、GPU 硬件加速 + CPU 软件渲染双后端自动降级、队列状态与任务日志 SQLite 持久化、直播流分段归档与无损合并、任务插队优先下载等当前真实架构。
  2. `src/engine/prober.rs:179` 未安装内核报错仍写着 `"请前往【内核与历史】标签页一键下载官方 yt-dlp.exe"`，应修正为当前真实标签名 `"请前往【内核与环境】标签页一键下载官方 yt-dlp.exe"`。

---

## 六、推荐修复批次

1. **第一批（P0 数据安全，立即修复）**：
   - **P0-03 + P0-02**：延长 `run_ytdlp_process` 中 `ReservedPathGuard` 生命周期覆盖整个子进程执行；`run_native_http` 无条件走 `acquire_output_path` 占位并将 `.part` 迁入 `.winytdlp_tmp/<task_id>/`。
   - **P0-01**：sidecar 清理增加运行前存在性与创建时间校验，严禁误删用户原有文件。
2. **第二批（P1 核心稳定性与安全加固）**：
   - **P1-03**：将 `sub_langs` 迁移移入 `AppConfig::load_checked()` 并保留自定义语言，消除设置页幽灵脏状态。
   - **P1-01 + P1-02**：探测/校验统一接入 `timeout + CancellationToken + ProcessJobGuard`，开放「取消」按钮，并给 `validate_and_prepare_enqueue` 加 `Semaphore::new(3)` 限流。
   - **P1-04 + P1-06 + P1-07 + P1-08**：封面失败直接抢救 `temp_dir` 成品；`FileLocked`「重试覆盖」优先本地移动 `temp_path` 覆盖，否则设 `ForceOverwrite`；自动重命名只改相对 `output_template` 不改 `save_dir`；入队检查 `binaries_checked` 并采用校验返回的 `EngineKind`。
   - **P1-05 + P1-09 + P1-10 + P1-11**：Firefox Cookie 回退预检本地库并保留原始错误；HTTP 续传补 `If-Range` 与 416 自愈；内核安装透传 `proxy` + 超时 + `SHA2-256SUMS` 校验；过滤 `extra_args` 高危参数与 `output_template` 路径穿越。
3. **第三批（P2 + P3 性能打磨与工程收口）**：
   - **P2-01 ~ P2-06**：高频事件 80ms 合并重绘、Toast 静止期按剩余寿命单次唤醒、队列快照剥离 `logs` 克隆与增量 Upsert、补齐非 `?list=` 频道的 `--playlist-end`、队列卡片可视区剔除、单 CJK 字体 fallback 加载。
   - **P2-07 ~ P2-10 + P3-01 ~ P3-08**：CLI 确定性任务目录与 `Ctrl+C` 收尾、统一文件名清洗、坏配置自动备份与代理预览脱敏、Clippy 清零与 `README.md` 同步。
