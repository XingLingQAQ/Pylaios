<#
.SYNOPSIS
    卸载当前用户已注册的 Pylaios Windows 11 一级现代右键扩展（Sparse MSIX）。
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$pkgs = Get-AppxPackage -Name "Pylaios.ShellExtension"
if (-not $pkgs) {
    Write-Host "当前用户未安装 Pylaios.ShellExtension。" -ForegroundColor Yellow
    return
}

foreach ($pkg in $pkgs) {
    Write-Host "正在卸载 $($pkg.PackageFullName) ..." -ForegroundColor Cyan
    Remove-AppxPackage -Package $pkg.PackageFullName
}
Write-Host "已卸载 Pylaios Windows 11 一级现代右键扩展。" -ForegroundColor Green
