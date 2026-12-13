<p align="center">
  <img src="assets/window_icon.png" alt="WinYtdlp Logo" width="96" height="96" />
</p>

<h1 align="center">WinYtdlp</h1>

---

<p align="center">
  <strong>輕量高效的 Windows 桌面端 <code>yt-dlp</code> 用戶端 — 告別繁瑣命令列，視覺化解析、選流與批次下載影音（同時相容 CLI）</strong>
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
  <a href="README.md">简体中文</a> | <strong>繁體中文</strong> | <a href="README.en.md">English</a> | <a href="README.ja.md">日本語</a> | <a href="README.ko.md">한국어</a>
</p>

## 功能特性

- **告別繁瑣命令列，高頻選項全視覺化**
  - 無需死記 `-f`、`-o` 範本、`--merge-output-format`、`--embed-subs`、`--sponsorblock-remove`、`--download-sections` 等複雜參數；內建畫質/音訊快捷預設、檔名變數一鍵插入與圖形化進階設定。
  - 同時保留**即時預覽等價命令列**與自訂 `-f` 運算式輸入，兼顧圖形介面的直覺與命令列的彈性；需要腳本自動化時仍支援 `win-ytdlp <URL>` 命令列模式。
- **互動式解析與選流，取代 `yt-dlp -F` 肉眼對表**
  - 貼上連結即可視覺化瀏覽所有影音串流的封裝格式、解析度/FPS、編碼、位元率與檔案大小，點選即可自動混流；遇到播放清單時支援自由勾選或反選指定項目批次加入佇列。
  - 同樣支援一般 HTTP/HTTPS 直鏈高速探測與斷點續傳，以及直播串流分段歸檔與無損合併。
- **免設定環境變數，`yt-dlp` + `FFmpeg` 一鍵託管**
  - 無需手動下載或設定系統 `PATH`；在「核心與環境」內即可一鍵從官方來源下載/更新 `yt-dlp.exe` 與 `FFmpeg`，自動完成 `SHA-256` 完整性校驗，亦支援直接指定本機既有路徑。
- **多任務並行佇列、即時監控與安全落盤**
  - 支援 `1..8` 路並行下載、等待任務插隊優先、隨時暫停/取消/斷點續傳，並提供即時 60 秒總頻寬波形圖、逐任務日誌檢視與一鍵開啟檔案/定位資料夾。
  - 當目標檔案被播放器佔用時，不會報錯遺失進度，可在任務卡片上直接選擇「自動另存為」「另存為...」或「重試覆寫」。
- **省心的自動化、Cookie 回退與五語原生體驗**
  - 支援剪貼簿媒體連結自動監聽擷取與批次多連結匯入；遇到 YouTube / Vimeo / Instagram 登入或人機驗證時，可自動偵測本機 Firefox 設定檔並回退附加 `--cookies-from-browser firefox` 重試。
  - 原生支援 **简体中文 / 繁體中文 / English / 日本語 / 한국어** 五種語言（依系統或安裝精靈自動匹配）、深淺雙主題，並在無 GPU 加速環境下自動降級為純 CPU 算繪；覆蓋升級完整保留設定、佇列歷史與託管核心。

---

## 介面截圖

![WinYtdlp 繁體中文介面](assets/screenshots/ui-zh-tw.png)

---

## 安裝與使用

### 1. 直接下載使用（建議）

前往 [Releases](https://github.com/yzbh007/WinYtdlp/releases/latest) 下載適合您的版本（無需額外安裝 VC++ 執行階段程式庫，`+crt-static` 靜態連結）：

- **安裝程式版**：`WinYtdlp-Setup-<version>-windows-x64.exe`
  - 支援简体中文 / 繁體中文 / English / 日本語 / 한국어 五語安裝精靈，並將安裝所選語言同步為軟體首次啟動語言；支援免系統管理員權限目前使用者安裝、可選加入 `PATH`、覆蓋升級保留資料。
- **綠色可攜版**：`WinYtdlp-<version>-windows-x64-portable.zip`
  - 解壓縮後直接執行 `win-ytdlp.exe`（首次啟動自動匹配 Windows 系統語言）。

首次開啟用戶端後，可在 **核心與環境** 中一鍵下載官方 `yt-dlp` 與 `ffmpeg` 核心（或手動指定本機既有路徑）。

---

## 技術棧總覽

| 模組 | 核心技術 / Crate | 用途說明 |
| :--- | :--- | :--- |
| 桌面 GUI | `eframe 0.34`, `egui 0.34`, `egui_extras`, `egui_software_backend` | 硬體加速介面、串流表格、CPU 軟體算繪自動回退 |
| 非同步執行環境 | `tokio 1.40`, `tokio-util`, `futures-util` | 多並行門控、取消/暫停權杖、非同步檔案與串流處理 |
| 網路與校驗 | `reqwest 0.12` (`rustls-tls`), `sha2`, `zip` | 直連斷點續傳、GitHub Releases 更新檢查、核心 SHA-256 校驗解壓 |
| 持久化 | `sqlx 0.8` (`sqlite`), `serde`, `serde_json` | SQLite WAL 佇列與日誌儲存、JSON 設定與範本 |
| 命令列解析 | `clap 4.5` | 啟動參數解析與 `yt-dlp` 風格 CLI 相容模式 |
| 系統整合 | `rfd`, `arboard`, `open`, `dirs`, `winresource` | 原生對話方塊、剪貼簿監聽、檔案總管定位、PE 圖示與版本資訊 |

---

## 命令列模式（CLI，可選）

> 安裝時勾選 **「將安裝目錄新增至 PATH」** 後，可在任意終端機直接呼叫 `win-ytdlp`。日常使用桌面端可略過本節。

<details>
<summary>展開查看常用 CLI 與啟動參數範例</summary>

```powershell
# 強制以純 CPU 軟體算繪啟動桌面介面（適用於無 GPU 加速的虛擬機）
win-ytdlp --cpu-render

# 一鍵下載或更新官方 yt-dlp.exe / ffmpeg 套件到本機託管目錄
win-ytdlp --install-ytdlp
win-ytdlp --install-ffmpeg

# 僅列印產生的 yt-dlp 命令而不執行下載
win-ytdlp "https://www.youtube.com/watch?v=dQw4w9WgXcQ" --print-command -f "bv*+ba/b" --merge-output-format mp4 --embed-subs --sponsorblock-remove sponsor,intro --cookies-from-browser edge

# 命令列直接下載
win-ytdlp "https://www.youtube.com/watch?v=dQw4w9WgXcQ" -f "bv*[height<=1080]+ba/b" --merge-output-format mp4 -P "D:\Videos"
```

</details>

---

## 從原始碼建置與發布

### 本機開發與測試

```powershell
# 程式碼格式化（遵循 rustfmt.toml 中的 max_width = 120）
cargo fmt
cargo fmt --check

# 靜態程式碼檢查（Clippy）
cargo clippy --all-targets -- -D warnings

# 執行全部單元測試
cargo test --locked

# 安全性漏洞稽核（與 GitHub Actions audit.yml 一致，會自動讀取 .cargo/audit.toml）
cargo install --locked cargo-audit   # 首次執行安裝一次即可
cargo audit

# 啟動桌面 GUI（Release 模式）
cargo run --release
```

### 自動化發布（GitHub Actions）

推送以 `v` 開頭的版本標籤（如 `v0.1.0`）時，[.github/workflows/release.yml](.github/workflows/release.yml) 會自動在 `windows-latest` 上完成以下流程：
1. 執行 `cargo test --locked` 與 `cargo build --release --locked`；
2. 校驗 Git Tag 與 `Cargo.toml` 的 `version` 一致；
3. 編譯 [installer/WinYtdlp.iss](installer/WinYtdlp.iss) 產生 `.exe` 安裝程式，同時打包可攜版 `.zip` 與 `SHA256SUMS.txt`；
4. 自動發布至 **GitHub Releases**。

### 本機手動打包

```powershell
# 產生可攜版 .zip；若本機已安裝 Inno Setup 6.6+，將同步產生安裝程式 .exe
.\scripts\build-release.ps1
```

如需隨安裝包內建離線 `yt-dlp.exe` / `ffmpeg.exe`，可將檔案放入 `bundle\` 目錄後執行：

```powershell
ISCC.exe /DAppVersion=0.1.0 /DBundleDir=..\bundle installer\WinYtdlp.iss
```

---

## 常見問題（FAQ）

<details>
<summary>1. 如何切換介面語言？為什麼選完語言沒有立刻變化？</summary>

前往 **進階設定 → 一般與輸出 → 介面語言** 選擇目標語言後，需點擊右上角 **「儲存設定」** 才會立即生效並寫入本機設定。

</details>

<details>
<summary>2. 為什麼預設沒有內建 <code>yt-dlp.exe</code> 與 <code>ffmpeg.exe</code>？如何使用本機既有版本？</summary>

為保持安裝包輕量化並確保隨時取得最新站台解析規則，軟體預設不捆綁第三方核心。開啟 **核心與環境** 頁面即可一鍵從官方來源下載並校驗 `SHA-256`；若本機已有對應執行檔，亦可點擊 **「指定路徑...」** 直接沿用。

</details>

<details>
<summary>3. 在無 GPU 加速的虛擬機或舊版顯示卡上打不開 / 黑畫面怎麼辦？</summary>

程式在 GPU 硬體加速不可用時會自動降級為純 CPU 軟體算繪；若特定驅動下出現異常，亦可在命令列使用 `win-ytdlp --cpu-render` 強制以 CPU 軟體算繪啟動。

</details>

<details>
<summary>4. YouTube、Vimeo、Instagram 等站台提示需要登入或人機驗證怎麼辦？（建議使用 Firefox）</summary>

1. **為什麼建議使用 Firefox，而不是 Chrome / Edge？**
   - Windows 上的新版 **Chrome / Edge（Chromium 127+）** 啟用了 **App-Bound Encryption（應用程式綁定加密）**，且瀏覽器執行時會鎖定 Cookie 資料庫，導致 `yt-dlp` 使用 `--cookies-from-browser chrome` / `edge` 時經常出現無法複製資料庫或解密失敗（DPAPI / App-Bound Encryption 錯誤）。
   - **Firefox** 將 Cookie 儲存在一般 `cookies.sqlite` 中，不使用應用程式綁定加密，也不獨佔鎖死檔案，即使在瀏覽器開啟狀態下也能被 `yt-dlp` 穩定讀取。
2. **自動附加 Firefox Cookie 機制**：
   - 當未手動指定瀏覽器 Cookie 或 `cookies.txt` 時，只要本機存在已登入的 Firefox 設定檔（`%APPDATA%\Mozilla\Firefox\Profiles\*\cookies.sqlite`），在 **YouTube**（人機驗證/登入限制）、**Vimeo**（需登入）或 **Instagram**（需登入）解析、驗證或下載失敗時，程式會**自動偵測並附加 `--cookies-from-browser firefox` 重試**；若解析階段觸發了 Firefox 回退，後續發起的下載任務也會自動繼承該設定。
3. **手動設定方式**：
   - 您亦可在 **進階設定 → 網路與驗證 → 瀏覽器 Cookie** 中直接選擇 **Mozilla Firefox**，或使用瀏覽器外掛匯出 `cookies.txt` 後在 **Cookie 檔案 (`--cookies`)** 中匯入。

</details>

<details>
<summary>5. 下載完成時提示「目標檔案被佔用」怎麼辦？</summary>

通常是因為目標檔案正在被播放器或其他程式開啟。此時新檔案已下載至暫存檔，無需重新下載：在任務卡片上直接點擊 **「自動另存為 (1)」** 或 **「另存為...」** 即可完成儲存，也可關閉佔用程式後點擊 **「重試覆寫」**。

</details>

<details>
<summary>6. 設定檔、下載佇列與日誌儲存在哪裡？覆蓋升級會遺失嗎？</summary>

所有使用者資料皆儲存於 `%LOCALAPPDATA%\WinYtdlp`（包含 `config.json`、`history.db` 及託管核心）。使用安裝程式覆蓋升級時不會清理該目錄；解除安裝時會彈窗詢問是否保留或一併刪除。

</details>

<details>
<summary>7. 開啟了「剪貼簿連結自動監聽」，為什麼複製某些媒體連結後沒有自動貼上並解析？</summary>

為避免在日常瀏覽時將一般網頁、技術文件或新聞文章誤判為媒體連結並觸發背景解析，剪貼簿監聽採用了**白名單過濾機制**，並非所有 HTTP/HTTPS 連結都會自動觸發：

1. **目前支援自動監聽的連結類型**：
   - **常見媒體/清單直鏈**：URL 路徑以 `.mp4`、`.mkv`、`.webm`、`.mov`、`.m4v`、`.avi`、`.flv`、`.ts`、`.mp3`、`.m4a`、`.flac`、`.wav`、`.ogg`、`.opus`、`.aac`、`.m3u8`、`.mpd` 等副檔名結尾的連結。
   - **主流影音及社群平台網域**：如 YouTube、Bilibili、X / Twitter、TikTok / 抖音、Twitch、Vimeo、Niconico、SoundCloud、Bandcamp、網易雲音樂、QQ 音樂、酷狗、微博、小紅書、西瓜影片、優酷、愛奇藝、騰訊影片、AcFun、Reddit、Instagram、Facebook、Threads、Dailymotion、Rumble、Odysee、Kick、Iwara 等。
   - **特定媒體子路徑**：如 TED（`/talks/`、`/playlists/`）、Pinterest（`/pin/`、`pin.it`）、BBC（`iplayer/`、`sounds/play/`、`programmes/`、`videos` 等）、Fox News（`video/`、`media/`）、Arte.tv（`player/`、`videos`）。
2. **不在監聽範圍內的連結如何處理？**
   - 只要 `yt-dlp` 支援該站台或直鏈可下載，您仍可直接在 **新增與解析** 輸入框中手動貼上並點擊 **「解析媒體」** / **「直接下載」**（或使用 **「批次多連結匯入」**）。
3. **注意事項**：
   - 在 **進階設定 → 一般與輸出** 中勾選 **「剪貼簿連結自動監聽」** 後，請記得點擊右上角 **「儲存設定」** 使其生效。

</details>
