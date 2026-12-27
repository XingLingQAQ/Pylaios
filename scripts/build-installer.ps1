param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
Push-Location $RepoRoot

try {
    if (-not $SkipBuild) {
        Write-Host "[Pylaios] Building release workspace..." -ForegroundColor Cyan
        cargo build --release --workspace
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release --workspace failed with exit code $LASTEXITCODE"
        }
    }

    $SourceExe = Join-Path $RepoRoot "target\release\pylaios.exe"
    if (-not (Test-Path $SourceExe)) {
        throw "Release binary not found: $SourceExe"
    }

    $DistDir = Join-Path $RepoRoot "dist"
    New-Item -ItemType Directory -Force -Path $DistDir | Out-Null

    $SetupExe = Join-Path $DistDir "Pylaios-Setup.exe"
    Copy-Item -Force $SourceExe $SetupExe

    $Hash = (Get-FileHash -Algorithm SHA256 $SetupExe).Hash.ToLowerInvariant()
    $HashFile = "$SetupExe.sha256"
    "$Hash  Pylaios-Setup.exe" | Set-Content -Encoding UTF8 $HashFile

    $SizeMb = [Math]::Round((Get-Item $SetupExe).Length / 1MB, 2)
    Write-Host "[Pylaios] Installer ready: $SetupExe ($SizeMb MB)" -ForegroundColor Green
    Write-Host "[Pylaios] SHA256: $Hash" -ForegroundColor DarkGray
}
finally {
    Pop-Location
}
