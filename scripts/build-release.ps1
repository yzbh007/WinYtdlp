param(
    [switch]$SkipTests,
    [switch]$PortableOnly
)

$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    $cargoToml = Get-Content -Raw 'Cargo.toml'
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        throw 'Cannot parse version from Cargo.toml'
    }

    Write-Host "=== WinYtdlp Release Build v$Version ===" -ForegroundColor Cyan

    if (-not $SkipTests) {
        Write-Host '[1/4] Running cargo test --locked...' -ForegroundColor Yellow
        cargo test --locked
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host '[2/4] Building release binary...' -ForegroundColor Yellow
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $distDir = Join-Path $Root 'dist'
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null

    Write-Host '[3/4] Packaging portable zip...' -ForegroundColor Yellow
    $portableStage = Join-Path $distDir "WinYtdlp-$Version-windows-x64-portable"
    if (Test-Path $portableStage) { Remove-Item $portableStage -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $portableStage | Out-Null
    Copy-Item 'target\release\win-ytdlp.exe' -Destination $portableStage
    Copy-Item 'LICENSE' -Destination $portableStage
    Copy-Item 'README.md' -Destination $portableStage

    $zipPath = Join-Path $distDir "WinYtdlp-$Version-windows-x64-portable.zip"
    if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
    Compress-Archive -Path "$portableStage\*" -DestinationPath $zipPath
    Remove-Item $portableStage -Recurse -Force

    if (-not $PortableOnly) {
        Write-Host '[4/4] Building Inno Setup installer...' -ForegroundColor Yellow
        $iscc = Get-Command ISCC.exe -ErrorAction SilentlyContinue
        if (-not $iscc) {
            $candidates = @(
                'C:\Program Files (x86)\Inno Setup 6\ISCC.exe',
                'C:\Program Files\Inno Setup 6\ISCC.exe',
                (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
            )
            $found = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
            if ($found) { $iscc = Get-Command $found }
        }
        if ($iscc) {
            # Compile to a fresh temp folder first so Windows Explorer / AV watching `dist\`
            # cannot lock the output .exe during Inno Setup's EndUpdateResource step.
            $isccStage = Join-Path $env:TEMP ("winytdlp_iscc_" + [guid]::NewGuid().ToString('N'))
            New-Item -ItemType Directory -Force -Path $isccStage | Out-Null
            try {
                & $iscc.Source "/DAppVersion=$Version" "/O$isccStage" 'installer\WinYtdlp.iss'
                if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
                Get-ChildItem -Path $isccStage -Filter '*.exe' | ForEach-Object {
                    Move-Item -Path $_.FullName -Destination (Join-Path $distDir $_.Name) -Force
                }
            }
            finally {
                if (Test-Path $isccStage) {
                    Remove-Item -Path $isccStage -Recurse -Force -ErrorAction SilentlyContinue
                }
            }
        } else {
            Write-Warning 'ISCC.exe (Inno Setup 6) not found locally; skipped .exe installer generation.'
            Write-Host 'Install Inno Setup 6 (winget install JRSoftware.InnoSetup) or push a v* tag for GitHub Actions.' -ForegroundColor DarkGray
        }
    }

    Get-ChildItem -Path $distDir -File | Where-Object { $_.Name -ne 'SHA256SUMS.txt' } | Sort-Object Name | ForEach-Object {
        $hash = (Get-FileHash -Path $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $($_.Name)"
    } | Out-File -FilePath (Join-Path $distDir 'SHA256SUMS.txt') -Encoding utf8

    Write-Host "`nArtifacts in ${distDir}:" -ForegroundColor Green
    Get-ChildItem -Path $distDir -File | Format-Table Name, Length
}
finally {
    Pop-Location
}
