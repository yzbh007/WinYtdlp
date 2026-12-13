<p align="center">
  <img src="assets/window_icon.png" alt="WinYtdlp Logo" width="96" height="96" />
</p>

<h1 align="center">WinYtdlp</h1>

---

<p align="center">
  <strong>가볍고 빠른 Windows 데스크톱용 <code>yt-dlp</code> 클라이언트 — 번거로운 명령어 없이 시각적 분석·스트림 선택·일괄 다운로드를 간편하게 (CLI 호환)</strong>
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
  <a href="README.md">简体中文</a> | <a href="README.zh-TW.md">繁體中文</a> | <a href="README.en.md">English</a> | <a href="README.ja.md">日本語</a> | <strong>한국어</strong>
</p>

## 주요 기능

- **복잡한 명령어 대신 직관적인 GUI 제공**
  - `-f`, `-o` 템플릿, `--merge-output-format`, `--embed-subs`, `--sponsorblock-remove`, `--download-sections` 같은 복잡한 옵션을 외울 필요 없이 화질/오디오 프리셋, 파일명 변수 원클릭 삽입, 그래픽 고급 설정을 제공합니다.
  - **실시간 명령어 미리보기**와 사용자 지정 `-f` 식 입력을 지원하며, 스크립트 자동화가 필요할 때는 `win-ytdlp <URL>` CLI 호환 모드도 그대로 사용할 수 있습니다.
- **대화형 스트림·재생목록 선택 (`yt-dlp -F` 수동 대조 불필요)**
  - 링크를 붙여넣으면 모든 영상·음성 스트림의 포맷, 해상도/FPS, 코덱, 비트레이트, 크기를 표로 한눈에 비교하고 클릭만으로 자동 병합합니다. 재생목록도 원하는 항목만 체크해 일괄 대기열에 추가할 수 있습니다.
  - 일반 HTTP/HTTPS 직링크의 이어받기 다운로드와 라이브 스트림 세그먼트 녹화 및 무손실 병합도 지원합니다.
- **환경 변수 설정 없이 `yt-dlp` + `FFmpeg` 원클릭 관리**
  - 직접 바이너리를 찾아 시스템 `PATH`를 설정할 필요가 없습니다. **코어 및 환경**에서 공식 `yt-dlp.exe`와 `FFmpeg`를 `SHA-256` 검증과 함께 원클릭 설치·업데이트하거나 기존 로컬 경로를 지정할 수 있습니다.
- **다중 병렬 대기열, 실시간 대역폭 모니터링 및 안전한 저장**
  - `1..8` 동시 다운로드 제어, 대기 작업 우선 실행, 일시 중지/취소/이어받기, 실시간 60초 대역폭 그래프, 작업별 로그 확인 및 파일/폴더 바로 열기를 지원합니다.
  - 대상 파일이 재생기 등에서 사용 중이어도 진행률을 잃지 않고 작업 카드에서 **「자동 별도 저장」**, **「다른 이름으로 저장...」**, **「덮어쓰기 재시도」**를 바로 선택할 수 있습니다.
- **편리한 자동화, 쿠키 폴백 및 5개 언어 네이티브 UI**
  - 클립보드 미디어 URL 자동 감지 및 여러 URL 일괄 입력을 지원하며, YouTube / Vimeo / Instagram 로그인 또는 봇 확인 발생 시 로컬 Firefox 프로필을 자동 감지해 `--cookies-from-browser firefox`로 재시도합니다.
  - **简体中文 / 繁體中文 / English / 日本語 / 한국어** 5개 언어(OS 및 설치 마법사 언어 자동 연동), 다크/라이트 테마, GPU 미지원 VM용 CPU 렌더링 자동 전환, 설정·기록·코어를 유지하는 덮어쓰기 업그레이드를 지원합니다.

---

## 스크린샷

![WinYtdlp 한국어 UI](assets/screenshots/ui-ko.png)

---

## 설치 및 사용법

### 1. 바로 다운로드하여 사용 (권장)

[Releases](https://github.com/yzbh007/WinYtdlp/releases/latest)에서 버전을 다운로드하세요(`+crt-static` 정적 링크로 별도 VC++ 런타임 불필요):

- **설치 프로그램**: `WinYtdlp-Setup-<version>-windows-x64.exe`
  - 5개 언어 설치 마법사 지원(선택한 언어를 첫 실행 시 앱 언어로 동기화). 관리자 권한 없는 사용자 설치, `PATH` 추가 옵션, 데이터 유지 덮어쓰기 업그레이드 지원.
- **포터블 버전**: `WinYtdlp-<version>-windows-x64-portable.zip`
  - 압축을 풀고 `win-ytdlp.exe`를 바로 실행하세요(첫 실행 시 Windows UI 언어 자동 감지).

처음 실행한 후 **코어 및 환경**에서 공식 `yt-dlp`와 `ffmpeg`을 원클릭으로 설치하거나 기존 로컬 경로를 지정할 수 있습니다.

---

## 기술 스택

| 계층 | 주요 크레이트 / 기술 | 용도 |
| :--- | :--- | :--- |
| 데스크톱 GUI | `eframe 0.34`, `egui 0.34`, `egui_extras`, `egui_software_backend` | 하드웨어 가속 UI, 스트림 테이블, CPU 소프트웨어 렌더링 폴백 |
| 비동기 런타임 | `tokio 1.40`, `tokio-util`, `futures-util` | 동시성 제어, 취소/일시 중지 토큰, 비동기 파일 및 스트림 I/O |
| 네트워크 및 검증 | `reqwest 0.12` (`rustls-tls`), `sha2`, `zip` | 이어받기 HTTP, GitHub Releases 업데이트 확인, SHA-256 검증 |
| 데이터 저장 | `sqlx 0.8` (`sqlite`), `serde`, `serde_json` | SQLite WAL 대기열 및 로그 저장, JSON 설정 및 프리셋 |
| CLI 파싱 | `clap 4.5` | 시작 옵션 및 `yt-dlp` 호환 CLI 모드 |
| OS 통합 | `rfd`, `arboard`, `open`, `dirs`, `winresource` | 네이티브 대화 상자, 클립보드 감시, 탐색기 열기, PE 메타데이터 |

---

## CLI 모드 (선택 사항)

> 설치 시 **“설치 디렉터리를 PATH 환경 변수에 추가”**를 선택하면 어느 터미널에서나 `win-ytdlp`를 실행할 수 있습니다.

<details>
<summary>자주 쓰는 CLI 및 시작 옵션 예시 보기</summary>

```powershell
# 순수 CPU 소프트웨어 렌더링 강제 (GPU 가속이 없는 VM용)
win-ytdlp --cpu-render

# 공식 yt-dlp.exe / ffmpeg를 관리 디렉터리에 설치 또는 업데이트
win-ytdlp --install-ytdlp
win-ytdlp --install-ffmpeg

# 다운로드하지 않고 생성된 yt-dlp 명령어만 출력
win-ytdlp "https://www.youtube.com/watch?v=dQw4w9WgXcQ" --print-command -f "bv*+ba/b" --merge-output-format mp4 --embed-subs --sponsorblock-remove sponsor,intro --cookies-from-browser edge

# CLI에서 직접 다운로드
win-ytdlp "https://www.youtube.com/watch?v=dQw4w9WgXcQ" -f "bv*[height<=1080]+ba/b" --merge-output-format mp4 -P "D:\Videos"
```

</details>

---

## 소스에서 빌드 및 릴리스

### 로컬 개발 및 테스트

```powershell
# 코드 포맷 (rustfmt.toml의 max_width = 120 준수)
cargo fmt
cargo fmt --check

# Clippy 정적 검사
cargo clippy --all-targets -- -D warnings

# 전체 단위 테스트 실행
cargo test --locked

# 보안 취약점 감사 (CI audit.yml과 동일, .cargo/audit.toml 참조)
cargo install --locked cargo-audit
cargo audit

# 데스크톱 GUI 실행 (Release)
cargo run --release
```

### 자동 릴리스 (GitHub Actions)

`v`로 시작하는 태그(예: `v0.1.0`)를 푸시하면 [.github/workflows/release.yml](.github/workflows/release.yml)이 `windows-latest`에서 자동 실행됩니다:
1. `cargo test --locked` 및 `cargo build --release --locked` 실행;
2. Git 태그와 `Cargo.toml`의 `version` 일치 여부 확인;
3. [installer/WinYtdlp.iss](installer/WinYtdlp.iss)로 `.exe` 설치 파일과 포터블 `.zip`, `SHA256SUMS.txt` 생성;
4. **GitHub Releases**에 자동 배포.

### 로컬 수동 패키징

```powershell
# 포터블 .zip 생성 (Inno Setup 6.6+ 설치 시 .exe 설치 파일도 함께 생성)
.\scripts\build-release.ps1
```

오프라인용 `yt-dlp.exe` / `ffmpeg.exe`를 설치 파일에 포함하려면 `bundle\` 폴더에 넣고 다음을 실행하세요:

```powershell
ISCC.exe /DAppVersion=0.1.0 /DBundleDir=..\bundle installer\WinYtdlp.iss
```

---

## 자주 묻는 질문 (FAQ)

<details>
<summary>1. 표시 언어는 어떻게 변경하나요? 선택해도 바로 바뀌지 않는 이유는 무엇인가요?</summary>

**고급 설정 → 일반 및 출력 → 표시 언어**에서 언어를 선택한 뒤 오른쪽 상단의 **「설정 저장」**을 클릭해야 즉시 적용되고 저장됩니다.

</details>

<details>
<summary>2. 왜 <code>yt-dlp.exe</code>와 <code>ffmpeg.exe</code>가 기본 포함되지 않나요? 기존 파일을 쓸 수 있나요?</summary>

설치 파일을 가볍게 유지하고 항상 최신 사이트 추출기를 사용할 수 있도록 기본 번들에는 포함하지 않습니다. **코어 및 환경**에서 공식 바이너리를 SHA-256 검증과 함께 원클릭 설치하거나, **「경로 지정...」**으로 로컬 실행 파일을 직접 지정할 수 있습니다.

</details>

<details>
<summary>3. GPU 가속이 없는 VM이나 구형 그래픽 카드에서 실행되지 않거나 화면이 검게 나올 때는?</summary>

GPU 가속을 사용할 수 없으면 자동으로 CPU 소프트웨어 렌더링으로 전환됩니다. 특정 드라이버에서 문제가 발생하면 `win-ytdlp --cpu-render`로 강제 실행할 수 있습니다.

</details>

<details>
<summary>4. YouTube, Vimeo, Instagram 등에서 로그인이나 봇 확인을 요구할 때는 어떻게 하나요? (Firefox 권장)</summary>

1. **Chrome / Edge 대신 Firefox를 권장하는 이유**
   - Windows용 최신 **Chrome / Edge(Chromium 127+)**는 **App-Bound Encryption(앱 바인딩 암호화)**이 적용되어 있고 실행 중 쿠키 DB가 잠기기 때문에, `yt-dlp`의 `--cookies-from-browser chrome` / `edge` 실행 시 DB 복사 실패나 DPAPI 복호화 오류가 자주 발생합니다.
   - 반면 **Firefox**는 `cookies.sqlite`에 앱 바인딩 암호화나 배타적 잠금을 사용하지 않아 브라우저가 열린 상태에서도 `yt-dlp`가 안정적으로 쿠키를 읽을 수 있습니다.
2. **Firefox 쿠키 자동 추가(폴백) 기능**
   - 브라우저 쿠키나 `cookies.txt`가 지정되지 않은 상태에서 로컬에 로그인된 Firefox 프로필(`%APPDATA%\Mozilla\Firefox\Profiles\*\cookies.sqlite`)이 있으면, **YouTube**(봇 확인/로그인 제한), **Vimeo**(로그인 필요), **Instagram**(로그인 필요)의 분석·검증·다운로드 실패 시 프로그램이 **자동으로 `--cookies-from-browser firefox`를 추가해 재시도**합니다(분석 단계에서 적용된 경우 이후 다운로드에도 자동 상속됩니다).
3. **수동 설정 방법**
   - **고급 설정 → 네트워크 및 인증 → 브라우저 쿠키**에서 **Mozilla Firefox**를 직접 선택하거나, 확장 프로그램으로 내보낸 `cookies.txt`를 **쿠키 파일(`--cookies`)**에 지정할 수도 있습니다.

</details>

<details>
<summary>5. 다운로드 완료 시 "파일 잠금" 경고가 뜨면 어떻게 해야 하나요?</summary>

대상 파일이 미디어 플레이어 등 다른 프로그램에서 열려 있을 때 발생합니다. 새 파일은 이미 임시 파일에 저장되어 있으므로 다시 다운로드할 필요 없이 작업 카드에서 **「자동 별도 저장 (1)」** 또는 **「다른 이름으로 저장...」**을 누르거나, 해당 프로그램을 닫은 뒤 **「덮어쓰기 재시도」**를 클릭하세요.

</details>

<details>
<summary>6. 설정, 대기열 기록, 로그는 어디에 저장되나요? 덮어쓰기 업그레이드 시 사라지나요?</summary>

모든 사용자 데이터는 `%LOCALAPPDATA%\WinYtdlp`에 저장됩니다(`config.json`, `history.db`, 관리 바이너리 포함). 설치 프로그램으로 덮어쓰기 업그레이드해도 이 폴더는 유지되며, 제거 시에만 삭제 여부를 묻습니다.

</details>

<details>
<summary>7. 「클립보드 미디어 URL 자동 감지 및 분석」을 켰는데, 일부 미디어 링크를 복사해도 자동 붙여넣기 및 분석이 되지 않는 이유는 무엇인가요?</summary>

일반 웹페이지, 문서, 뉴스 기사 링크를 복사했을 때 불필요한 백그라운드 분석이 실행되는 것을 방지하기 위해 클립보드 감시에는 **허용 목록(화이트리스트) 필터**가 적용되어 있으며, 모든 URL이 감시 대상에 포함되는 것은 아닙니다:

1. **현재 자동 감시 대상이 되는 URL 유형**:
   - **직접 미디어/스트림 링크**: URL 경로가 `.mp4`, `.mkv`, `.webm`, `.mov`, `.m4v`, `.avi`, `.flv`, `.ts`, `.mp3`, `.m4a`, `.flac`, `.wav`, `.ogg`, `.opus`, `.aac`, `.m3u8`, `.mpd` 등 확장자로 끝나는 링크.
   - **주요 영상·오디오·소셜 플랫폼 도메인**: YouTube, Bilibili, X / Twitter, TikTok / Douyin, Twitch, Vimeo, Niconico, SoundCloud, Bandcamp, NetEase Cloud Music, QQ Music, Kugou, Weibo, Xiaohongshu, Ixigua, Youku, iQIYI, Tencent Video, AcFun, Reddit, Instagram, Facebook, Threads, Dailymotion, Rumble, Odysee, Kick, Iwara 등.
   - **특정 미디어 하위 경로**: TED(`/talks/`, `/playlists/`), Pinterest(`/pin/`, `pin.it`), BBC(`iplayer/`, `sounds/play/`, `programmes/`, `videos` 등), Fox News(`video/`, `media/`), Arte.tv(`player/`, `videos`).
2. **감시 목록에 없는 링크는 어떻게 사용하나요?**
   - `yt-dlp`가 지원하는 사이트이거나 다운로드 가능한 직링크라면 **새 작업 및 분석** 입력창에 직접 붙여넣고 **「미디어 분석」** 또는 **「직접 다운로드」**(또는 **「여러 URL 일괄 입력」**)를 통해 정상적으로 이용할 수 있습니다.
3. **참고**:
   - **고급 설정 → 일반 및 출력**에서 클립보드 자동 감지를 켠 후에는 오른쪽 상단의 **「설정 저장」**을 클릭해야 적용됩니다.

</details>
