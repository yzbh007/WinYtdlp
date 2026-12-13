<p align="center">
  <img src="assets/window_icon.png" alt="WinYtdlp Logo" width="96" height="96" />
</p>

<h1 align="center">WinYtdlp</h1>

---

<p align="center">
  <strong>軽量・高速な Windows デスクトップ向け <code>yt-dlp</code> クライアント — 煩雑なコマンド入力不要で、解析・ストリーム選択・一括ダウンロードを直感的に（CLI 互換あり）</strong>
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
  <a href="README.md">简体中文</a> | <a href="README.zh-TW.md">繁體中文</a> | <a href="README.en.md">English</a> | <strong>日本語</strong> | <a href="README.ko.md">한국어</a>
</p>

## 主な機能

- **複雑なコマンド入力を不要にし、よく使うオプションを完全 GUI 化**
  - `-f`、`-o` テンプレート、`--merge-output-format`、`--embed-subs`、`--sponsorblock-remove`、`--download-sections` などの難解な引数を覚える必要はありません。画質/音声プリセット、ファイル名変数のワンクリック挿入、直感的な詳細設定を備えています。
  - **等価コマンドのリアルタイムプレビュー**やカスタム `-f` 式入力も備え、スクリプト用途向けの `win-ytdlp <URL>` CLI 互換モードも維持しています。
- **インタラクティブな解析とストリーム選択（`yt-dlp -F` の目視確認から卒業）**
  - URL を貼り付けるだけで、全ストリームのコンテナ・解像度/FPS・コーデック・ビットレート・サイズを表形式で比較でき、クリックするだけで自動結合。プレイリストも必要な項目だけをチェックして一括追加できます。
  - 通常の HTTP/HTTPS 直リンクのレジューム対応ダウンロードや、ライブ配信のセグメント録画・無劣化マージにも対応しています。
- **環境変数設定不要、`yt-dlp` と `FFmpeg` をワンクリック管理**
  - 手動でのバイナリ配置やシステム `PATH` 設定は不要です。**コアと環境** から公式版 `yt-dlp.exe` / `FFmpeg` を `SHA-256` 検証付きでワンクリック導入・更新でき、既存のローカルファイルもそのまま指定可能です。
- **並列ダウンロードキュー、帯域グラフと安全なファイル保存**
  - `1..8` の同時ダウンロード数制御、待機タスクの優先実行、一時停止/再開、60 秒間のリアルタイム帯域グラフ、タスク別ログ確認、ワンクリックでのファイル/フォルダ表示に対応。
  - 保存先ファイルが別アプリで使用中でも進行状況を失わず、カード上から **「自動別名保存」**・**「名前を付けて保存...」**・**「上書き再試行」** を選べます。
- **便利な自動化、Cookie フォールバックと 5 言語ネイティブ UI**
  - クリップボードのメディア URL 自動監視や複数 URL の一括入力に対応。YouTube / Vimeo / Instagram でログインやボット確認を求められた際は、ローカルの Firefox プロファイルを自動検出して `--cookies-from-browser firefox` で再試行します。
  - **简体中文 / 繁體中文 / English / 日本語 / 한국어** の 5 言語（OS やインストーラー言語に自動連動）、ダーク/ライトテーマ、GPU 非対応 VM 向けの CPU 描画自動フォールバック、設定・履歴を保持したままの上書き更新に対応しています。

---

## スクリーンショット

![WinYtdlp 日本語 UI](assets/screenshots/ui-ja.png)

---

## インストールと使い方

### 1. バイナリのダウンロード（推奨）

[Releases](https://github.com/yzbh007/WinYtdlp/releases/latest) からダウンロードしてください（`+crt-static` 静的リンクのため追加の VC++ ランタイム不要）：

- **インストーラー版**：`WinYtdlp-Setup-<version>-windows-x64.exe`
  - 5言語ウィザード対応（選択言語を初回起動時のアプリ言語へ同期）。管理者権限不要のユーザー単位インストール、`PATH` 追加オプション、データ保持の上書き更新に対応。
- **ポータブル版**：`WinYtdlp-<version>-windows-x64-portable.zip`
  - 展開して `win-ytdlp.exe` を実行するだけ（初回起動時に Windows の表示言語を自動検出）。

初回起動後、**コアと環境** から公式の `yt-dlp` と `ffmpeg` をワンクリックで導入できます（既存のローカルバイナリ指定も可能）。

---

## 技術スタック

| レイヤー | 主なクレート / 技術 | 用途 |
| :--- | :--- | :--- |
| デスクトップ GUI | `eframe 0.34`, `egui 0.34`, `egui_extras`, `egui_software_backend` | GPU 描画 UI、ストリーム表、CPU ソフトウェア描画フォールバック |
| 非同期ランタイム | `tokio 1.40`, `tokio-util`, `futures-util` | 並列ゲート制御、キャンセル/一時停止トークン、非同期 I/O |
| 通信・検証 | `reqwest 0.12` (`rustls-tls`), `sha2`, `zip` | レジューム HTTP、GitHub Releases 更新確認、SHA-256 検証・展開 |
| 永続化 | `sqlx 0.8` (`sqlite`), `serde`, `serde_json` | SQLite WAL キュー・ログ保存、JSON 設定・プリセット |
| CLI 解析 | `clap 4.5` | 起動オプションおよび `yt-dlp` 互換 CLI モード |
| OS 連携 | `rfd`, `arboard`, `open`, `dirs`, `winresource` | ネイティブダイアログ、クリップボード監視、Explorer 表示、PE メタデータ |

---

## CLI モード（任意）

> インストール時に **「インストール先フォルダを PATH 環境変数に追加する」** を選択すると、任意のターミナルから `win-ytdlp` を実行できます。

<details>
<summary>よく使う CLI・起動オプションの例を表示</summary>

```powershell
# 純粋な CPU ソフトウェア描画を強制（GPU 支援のない仮想環境向け）
win-ytdlp --cpu-render

# 公式 yt-dlp.exe / ffmpeg を管理フォルダへ導入・更新
win-ytdlp --install-ytdlp
win-ytdlp --install-ffmpeg

# ダウンロードせずに生成される yt-dlp コマンドのみを表示
win-ytdlp "https://www.youtube.com/watch?v=dQw4w9WgXcQ" --print-command -f "bv*+ba/b" --merge-output-format mp4 --embed-subs --sponsorblock-remove sponsor,intro --cookies-from-browser edge

# CLI から直接ダウンロード
win-ytdlp "https://www.youtube.com/watch?v=dQw4w9WgXcQ" -f "bv*[height<=1080]+ba/b" --merge-output-format mp4 -P "D:\Videos"
```

</details>

---

## ソースからのビルドとリリース

### ローカル開発・テスト

```powershell
# フォーマット（rustfmt.toml の max_width = 120 に準拠）
cargo fmt
cargo fmt --check

# Clippy 静的解析
cargo clippy --all-targets -- -D warnings

# ユニットテスト実行
cargo test --locked

# 脆弱性監査（CI の audit.yml と同等、.cargo/audit.toml を参照）
cargo install --locked cargo-audit
cargo audit

# デスクトップ GUI 起動（Release）
cargo run --release
```

### 自動リリース（GitHub Actions）

`v` で始まるタグ（例：`v0.1.0`）をプッシュすると、[.github/workflows/release.yml](.github/workflows/release.yml) が `windows-latest` 上で自動実行されます：
1. `cargo test --locked` と `cargo build --release --locked` を実行；
2. Git タグと `Cargo.toml` の `version` 一致を検証；
3. [installer/WinYtdlp.iss](installer/WinYtdlp.iss) から `.exe` インストーラー、ポータブル `.zip`、`SHA256SUMS.txt` を生成；
4. **GitHub Releases** へ自動公開。

### ローカル手動パッケージング

```powershell
# ポータブル .zip を生成（Inno Setup 6.6+ 導入時は .exe インストーラーも同時に生成）
.\scripts\build-release.ps1
```

オフライン用の `yt-dlp.exe` / `ffmpeg.exe` をインストーラーへ同梱する場合は、`bundle\` に配置して次を実行します：

```powershell
ISCC.exe /DAppVersion=0.1.0 /DBundleDir=..\bundle installer\WinYtdlp.iss
```

---

## よくある質問（FAQ）

<details>
<summary>1. 表示言語の切り替え方法は？選択してもすぐ切り替わらないのはなぜですか？</summary>

**詳細設定 → 一般・出力 → 表示言語** から言語を選択したあと、右上の **「設定を保存」** をクリックすると即座に反映・保存されます。

</details>

<details>
<summary>2. なぜ <code>yt-dlp.exe</code> と <code>ffmpeg.exe</code> が初期同梱されていないのですか？既存のものを使えますか？</summary>

インストーラーを軽量に保ち、常に最新のサイト解析対応を取得できるようにするためです。**コアと環境** からワンクリックで公式版を SHA-256 検証付きで導入でき、**「パス指定...」** から既存のローカル実行ファイルを指定することも可能です。

</details>

<details>
<summary>3. GPU 支援のない仮想マシンや古い環境で起動しない・画面が真っ黒になる場合は？</summary>

GPU 支援が利用できない場合は自動で CPU ソフトウェア描画へフォールバックします。ドライバ環境によって問題が出る場合は、`win-ytdlp --cpu-render` で強制指定してください。

</details>

<details>
<summary>4. YouTube、Vimeo、Instagram などでログインやボット認証を求められた場合は？（Firefox 推奨）</summary>

1. **Chrome / Edge ではなく Firefox を推奨する理由**
   - Windows 版の最新 **Chrome / Edge（Chromium 127+）** では **App-Bound Encryption（アプリバインド暗号化）** が導入されており、起動中は Cookie DB もロックされるため、`yt-dlp` の `--cookies-from-browser chrome` / `edge` が DB コピー失敗や復号エラー（DPAPI エラー）になりやすくなっています。
   - 一方 **Firefox** は `cookies.sqlite` にアプリバインド暗号化や排他ロックを使わないため、ブラウザを起動したままでも `yt-dlp` から安定して読み取ることができます。
2. **Firefox Cookie の自動フォールバック**
   - ブラウザ Cookie や `cookies.txt` が未設定の状態で、ローカルに Firefox プロファイル（`%APPDATA%\Mozilla\Firefox\Profiles\*\cookies.sqlite`）が存在する場合、**YouTube**（ボット確認/ログイン要求）・**Vimeo**（ログイン必須）・**Instagram**（ログイン必須）の解析・検証・ダウンロードが失敗すると、WinYtdlp が**自動的に `--cookies-from-browser firefox` を付与して再試行**します（解析時にフォールバックした場合は後続のダウンロードにも引き継がれます）。
3. **手動での設定方法**
   - **詳細設定 → ネットワーク・認証 → ブラウザ Cookie** で **Mozilla Firefox** を直接選択するか、拡張機能で書き出した `cookies.txt` を **Cookie ファイル (`--cookies`)** に指定してください。

</details>

<details>
<summary>5. ダウンロード完了時に「ファイルロック中」と表示された場合は？</summary>

保存先ファイルが別のプレイヤー等で開かれている状態です。新しいファイルは一時保存済みのため再ダウンロードは不要で、タスクカードの **「自動別名保存 (1)」** または **「名前を付けて保存...」** でそのまま保存するか、使用中のアプリを閉じて **「上書き再試行」** を押してください。

</details>

<details>
<summary>6. 設定・ダウンロード履歴・ログはどこに保存されますか？上書き更新で消えますか？</summary>

すべて `%LOCALAPPDATA%\WinYtdlp`（`config.json`、`history.db`、管理バイナリ）に保存されます。インストーラーでの上書き更新では保持され、アンインストール時のみ削除するか確認ダイアログが表示されます。

</details>

<details>
<summary>7. 「クリップボードのメディア URL を自動監視・解析」を有効にしたのに、一部のリンクをコピーしても自動貼り付け・解析されないのはなぜですか？</summary>

通常の Web ページやドキュメント、ニュース記事の URL をコピーした際に誤って自動解析が走るのを防ぐため、クリップボード監視には**ホワイトリスト形式のフィルタ**が適用されており、すべての URL が監視対象になるわけではありません：

1. **現在自動監視の対象となる URL**：
   - **メディア／ストリーム直リンク**：URL パスが `.mp4`、`.mkv`、`.webm`、`.mov`、`.m4v`、`.avi`、`.flv`、`.ts`、`.mp3`、`.m4a`、`.flac`、`.wav`、`.ogg`、`.opus`、`.aac`、`.m3u8`、`.mpd` などの拡張子で終わるもの。
   - **主要な動画・音声・SNS ドメイン**：YouTube、Bilibili、X / Twitter、TikTok / Douyin、Twitch、Vimeo、ニコニコ動画、SoundCloud、Bandcamp、NetEase Cloud Music、QQ Music、Kugou、Weibo、小紅書、Ixigua、Youku、iQIYI、Tencent Video、AcFun、Reddit、Instagram、Facebook、Threads、Dailymotion、Rumble、Odysee、Kick、Iwara など。
   - **特定のメディアサブパス**：TED（`/talks/`、`/playlists/`）、Pinterest（`/pin/`、`pin.it`）、BBC（`iplayer/`、`sounds/play/`、`programmes/`、`videos` 等）、Fox News（`video/`、`media/`）、Arte.tv（`player/`、`videos`）。
2. **監視対象外のリンクを扱うには？**
   - `yt-dlp` が対応しているサイトやダウンロード可能な直リンクであれば、**解析と取得** の入力欄に手動で貼り付けて **「メディア解析」** または **「直接ダウンロード」**（あるいは **「複数 URL 一括入力」**）から通常どおり利用できます。
3. **補足**：
   - **詳細設定 → 一般・出力** でクリップボード監視を有効にしたあとは、右上の **「設定を保存」** をクリックして設定を反映してください。

</details>
