<#
.SYNOPSIS
    构建 Pylaios Release 产物并打包、签名、注册 Windows 11 一级现代右键扩展（Sparse MSIX）。
.DESCRIPTION
    1. 编译 pylaios.exe 与 pylaios_shell_ext.dll（Release）。
    2. 定位 Windows SDK 的 MakeAppx.exe 与 SignTool.exe。
    3. 基于 extensions\shell-ext\AppxManifest.xml 打包 Sparse MSIX 并使用开发自签名证书签名。
    4. 通过 Add-AppxPackage -ExternalLocation 注册到当前用户。
    使用发布版扩展 ZIP 时，将它解压到 pylaios.exe 所在目录再运行本脚本，无需 Cargo。
.PARAMETER SkipBuild
    跳过 cargo build --release，直接使用已有 target\release 产物。
.PARAMETER CertThumbprint
    可选：指定已安装在 CurrentUser\My 的代码签名证书指纹；留空时自动复用或创建本地开发证书（CN=Pylaios）。
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [string]$CertThumbprint = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$Bundle = Test-Path -LiteralPath (Join-Path $PSScriptRoot "AppxManifest.xml") -PathType Leaf
if ($Bundle) {
    $ReleaseDir = $PSScriptRoot
    $ShellExtDir = $PSScriptRoot
    $WorkDir = Join-Path $PSScriptRoot "target"
    $SkipBuild = $true
} else {
    $RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
    $WorkDir = Join-Path $RepoRoot "target"
    $ReleaseDir = Join-Path $WorkDir "release"
    $ShellExtDir = Join-Path $RepoRoot "extensions\shell-ext"
}
$ManifestSrc = Join-Path $ShellExtDir "AppxManifest.xml"
$StagingDir = Join-Path $WorkDir "sparse-msix-staging"
$MsixPath = Join-Path $WorkDir "Pylaios.ShellExt.msix"
$CerPath = Join-Path $WorkDir "Pylaios.ShellExt.cer"

function Find-WindowsSdkTool {
    param([Parameter(Mandatory)][string]$ToolName)
    $kitsRoot = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
    if (-not (Test-Path $kitsRoot)) {
        throw "未找到 Windows 10/11 SDK 目录：$kitsRoot（请安装 Windows SDK）"
    }
    $found = Get-ChildItem -Path $kitsRoot -Filter $ToolName -Recurse -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match '\\x64\\' } |
        Sort-Object FullName -Descending |
        Select-Object -First 1
    if (-not $found) {
        throw "未在 Windows SDK 中找到 $ToolName（x64）"
    }
    return $found.FullName
}

if (-not $SkipBuild) {
    Write-Host "[1/4] 编译 Pylaios Release 产物..." -ForegroundColor Cyan
    Push-Location $RepoRoot
    try {
        cargo build --release --workspace
        if ($LASTEXITCODE -ne 0) { throw "cargo build --release 失败（退出码 $LASTEXITCODE）" }
    } finally {
        Pop-Location
    }
}

foreach ($bin in @("pylaios.exe", "pylaios_shell_ext.dll")) {
    $p = Join-Path $ReleaseDir $bin
    if (-not (Test-Path $p)) {
        throw "缺少编译产物：$p"
    }
}

$MakeAppx = Find-WindowsSdkTool -ToolName "makeappx.exe"
$SignTool = Find-WindowsSdkTool -ToolName "signtool.exe"

Write-Host "[2/4] 校验并准备 Sparse MSIX 清单与图标资源，开始打包..." -ForegroundColor Cyan
if (-not (Test-Path $ManifestSrc)) {
    throw "缺少 Sparse MSIX 清单文件：$ManifestSrc"
}

[xml]$manifestXml = Get-Content -Raw -Encoding UTF8 $ManifestSrc
$ns = New-Object System.Xml.XmlNamespaceManager($manifestXml.NameTable)
$ns.AddNamespace("m", "http://schemas.microsoft.com/appx/manifest/foundation/windows10")
$ns.AddNamespace("uap", "http://schemas.microsoft.com/appx/manifest/uap/windows10")

$assetRelPaths = @()
$logoNode = $manifestXml.SelectSingleNode("//m:Properties/m:Logo", $ns)
if ($logoNode -and -not [string]::IsNullOrWhiteSpace($logoNode.InnerText)) {
    $assetRelPaths += $logoNode.InnerText.Trim()
}
$visualNode = $manifestXml.SelectSingleNode("//uap:VisualElements", $ns)
if ($visualNode) {
    foreach ($attr in @("Square150x150Logo", "Square44x44Logo")) {
        $val = $visualNode.GetAttribute($attr)
        if (-not [string]::IsNullOrWhiteSpace($val)) {
            $assetRelPaths += $val.Trim()
        }
    }
}
$assetRelPaths = $assetRelPaths | Select-Object -Unique
if ($assetRelPaths.Count -eq 0) {
    throw "AppxManifest.xml 未声明任何 Logo/VisualElements 资源路径"
}

if (Test-Path $StagingDir) { Remove-Item -Recurse -Force $StagingDir }
New-Item -ItemType Directory -Path $StagingDir | Out-Null
Copy-Item -Path $ManifestSrc -Destination (Join-Path $StagingDir "AppxManifest.xml")

foreach ($rel in $assetRelPaths) {
    $srcAsset = Join-Path $ShellExtDir $rel
    if (-not (Test-Path $srcAsset -PathType Leaf)) {
        throw "AppxManifest.xml 引用的资源文件缺失：$srcAsset"
    }
    foreach ($destRoot in @($StagingDir, $ReleaseDir)) {
        if ($destRoot -eq $ShellExtDir) { continue }
        $dstAsset = Join-Path $destRoot $rel
        $dstDir = Split-Path -Parent $dstAsset
        if (-not (Test-Path $dstDir)) {
            New-Item -ItemType Directory -Path $dstDir -Force | Out-Null
        }
        Copy-Item -Path $srcAsset -Destination $dstAsset -Force
    }
}

if (Test-Path $MsixPath) { Remove-Item -Force $MsixPath }
& $MakeAppx pack /d $StagingDir /p $MsixPath /nv
if ($LASTEXITCODE -ne 0) { throw "MakeAppx 打包失败（退出码 $LASTEXITCODE）" }

Write-Host "[3/4] 签名 Sparse MSIX 包并校验信任链..." -ForegroundColor Cyan
$cert = $null
if ([string]::IsNullOrWhiteSpace($CertThumbprint)) {
    $cert = Get-ChildItem Cert:\CurrentUser\My |
        Where-Object { $_.Subject -eq "CN=Pylaios" -and $_.HasPrivateKey } |
        Sort-Object NotAfter -Descending |
        Select-Object -First 1
    if (-not $cert) {
        Write-Host "未找到现有 CN=Pylaios 开发证书，正在当前用户存储区创建..." -ForegroundColor Yellow
        $cert = New-SelfSignedCertificate -Type Custom -Subject "CN=Pylaios" `
            -KeyUsage DigitalSignature -FriendlyName "Pylaios Dev Sparse MSIX" `
            -CertStoreLocation "Cert:\CurrentUser\My" `
            -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
    }
    $CertThumbprint = $cert.Thumbprint
} else {
    $cert = Get-Item "Cert:\CurrentUser\My\$CertThumbprint" -ErrorAction SilentlyContinue
    if (-not $cert) {
        throw "未在 Cert:\CurrentUser\My 中找到指纹为 $CertThumbprint 的签名证书"
    }
}

& $SignTool sign /fd SHA256 /sha1 $CertThumbprint $MsixPath
if ($LASTEXITCODE -ne 0) { throw "SignTool 签名失败（退出码 $LASTEXITCODE）" }

Export-Certificate -Cert $cert -FilePath $CerPath -Force | Out-Null

$isTrustedInMachine = (Test-Path "Cert:\LocalMachine\TrustedPeople\$CertThumbprint") -or
    (Test-Path "Cert:\LocalMachine\Root\$CertThumbprint")
$sig = Get-AuthenticodeSignature -FilePath $MsixPath
if ($sig.Status -ne "Valid" -and -not $isTrustedInMachine) {
    $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator
    )
    if ($isAdmin) {
        Write-Host "检测到管理员权限，正在将开发证书导入 LocalMachine\TrustedPeople..." -ForegroundColor Yellow
        Import-Certificate -FilePath $CerPath -CertStoreLocation "Cert:\LocalMachine\TrustedPeople" | Out-Null
        $isTrustedInMachine = Test-Path "Cert:\LocalMachine\TrustedPeople\$CertThumbprint"
    }
    if (-not $isTrustedInMachine) {
        throw ("签名证书 ($CertThumbprint) 尚未被本机信任，已中止 Add-AppxPackage。" +
            "`n请以管理员身份运行以下命令导入证书后重试（加 -SkipBuild）：" +
            "`n  Import-Certificate -FilePath `"$CerPath`" -CertStoreLocation Cert:\LocalMachine\TrustedPeople" +
            "`n或直接以管理员身份重新运行本脚本。")
    }
}

Write-Host "[4/4] 注册 Sparse MSIX（ExternalLocation = $ReleaseDir）..." -ForegroundColor Cyan
Add-AppxPackage -Path $MsixPath -ExternalLocation $ReleaseDir
Write-Host "注册完成！现在右键任意文件或文件夹即可在 Win11 一级菜单看到「使用 Pylaios 打开」。" -ForegroundColor Green
