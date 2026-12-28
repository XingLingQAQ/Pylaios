<div align="center">

[English](README.md) | **简体中文**

<br>

<img src="assets/pylaios-icon.svg" alt="Pylaios 图标" width="76" height="76">

# Pylaios

**基于 Rust 与 GPUI 构建的 Windows 11 现代应用选择器与本地意图路由器 —— 零 UAC、纯 HKCU 集成、预热浮层瞬间弹出。**

[![Release](https://img.shields.io/github/v/release/XingLingQAQ/Pylaios?style=flat-square&color=111827)](https://github.com/XingLingQAQ/Pylaios/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%26%20ARM64)-0078D4?style=flat-square)](https://github.com/XingLingQAQ/Pylaios/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-2024%20%2B%20GPUI-DEA584?style=flat-square)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-MIT-16A34A?style=flat-square)](LICENSE)

[下载最新版](https://github.com/XingLingQAQ/Pylaios/releases/latest) · [核心特性](#核心特性) · [界面实机截图](#界面实机截图) · [下载与安装](#下载与安装) · [命令行速查](#命令行速查) · [项目架构](#项目架构) · [从源码构建](#从源码构建)

</div>

## 简介

Pylaios 使用纯 Rust（Edition 2024）与 **GPUI + gpui-kit** 编写，以单个 `pylaios.exe` 整合后台守护进程、常驻预热选择器弹窗、图形化管理后台、原生安装/卸载向导与完整 CLI。它用统一的 GPU 加速浮层与声明式本地路由引擎替代 Windows 零散的「打开方式」；全部系统集成均严格限定在当前用户（`HKCU`）范围，无需管理员权限，随时可无痕回滚。

## 核心特性

- **常驻预热、毫秒级弹出选择器**：通过独立隐藏 `picker-host` 与命名管道 IPC 唤醒，原生 Win11 圆角（`DWMWCP_ROUND`）、无任务栏占位（`WS_EX_TOOLWINDOW`）、失焦自动收起，支持 **列表 / 网格 / 8 扇区圆形轮盘** 三种布局及浅色/深色/跟随系统主题。
- **全机应用发现与拼音检索**：自动索引开始菜单快捷方式、注册表 `App Paths`、Scoop `shims`、`PATH` 与自定义绿色软件目录；生成拼音全拼/首字母索引，图标缓存在 SQLite，目录监听增量同步。
- **声明式文件与网址意图路由**：支持按扩展名、目录前缀、祖先项目标记、文件数量、体积阈值、MIME 类型、NTFS 下载区域、运行中进程与当前场景匹配规则；支持 **静默直开、候选筛选、候选置顶、安全拦截** 四种动作，以及按域名通配符分流并剥离追踪参数的网址规则。
- **项目级 `.openwith.toml`**：在项目目录放置配置文件即可覆盖全局规则；强制要求显式 SHA-256 哈希信任绑定，并拒绝经过符号链接或重解析点的路径。
- **零 UAC 纯 HKCU 系统集成**：
  - 当前用户级 COM 覆盖（`{e44e9428-bdbc-4987-a099-40dc8fd255e7}`）接管系统「打开方式」与未知后缀，内置原生 `OpenWith.exe` 兜底；
  - 传统右键菜单（文件、文件夹、目录空白处）与可选 Windows 11 一级现代右键菜单扩展（`IExplorerCommand` + Sparse MSIX）；
  - 无附加条件文件规则自动接管对应扩展名，同时保留原文件类型图标并在规则变更/删除时自动恢复原默认程序与 MRU；
  - 托盘常驻、可配置全局快捷键（默认 `Alt+O`）与开机自启。
- **原生 GPUI 安装器、SHA-256 校验自动更新与便携模式**：单文件自托管安装向导（`pylaios-vX.Y.Z-<arch>-setup.exe`）集安装、原地升级、静默 `/S` 部署、开始菜单快捷方式与完整卸载还原于一体；内置更新中心支持启动自动检查 GitHub Releases 并在严格校验 `SHA256SUMS.txt` 后一键自动升级；在 `pylaios.exe` 同目录放置 `.portable` 文件即自动切换便携模式。

## 界面实机截图

以下截图均采集自 Windows 11 上真实运行的 **Pylaios v0.1.1**，使用真实索引的应用库、真实路由规则与预热选择器。

<p align="center">
  <img src="docs/screenshots/picker-list.png" alt="Pylaios 选择器 — 列表布局浅色主题" width="608">
</p>
<p align="center"><sub><b>选择器 · 列表布局（浅色主题）</b> — 真实应用图标、拼音检索、应用内 Alt+数字直达，以及管理员提权 / 系统默认方式。</sub></p>

### 选择器布局与主题

<table>
  <tr>
    <td align="center" width="33%"><img src="docs/screenshots/picker-grid.png" alt="Pylaios 选择器 — 卡片网格布局" width="260"><br><sub>卡片网格布局 — 大图标与方向键导航</sub></td>
    <td align="center" width="33%"><img src="docs/screenshots/picker-pie.png" alt="Pylaios 选择器 — 轮盘布局" width="260"><br><sub>8 扇区轮盘布局 — 悬停预览，单击直开</sub></td>
    <td align="center" width="33%"><img src="docs/screenshots/picker-dark.png" alt="Pylaios 选择器 — 深色主题" width="260"><br><sub>深色主题 — 低眩光观感</sub></td>
  </tr>
</table>

### 管理后台

<p align="center">
  <img src="docs/screenshots/console-apps.png" alt="Pylaios 管理后台 — 应用库" width="860">
</p>
<p align="center"><sub><b>应用库</b> — 一键启动、编辑应用参数与多启动方案、分类筛选，以及实时查看接管状态。</sub></p>

<table>
  <tr>
    <td align="center" width="50%"><img src="docs/screenshots/console-rules.png" alt="Pylaios 管理后台 — 路由规则" width="420"><br><sub>路由规则 — 带优先级的声明式文件与网址规则</sub></td>
    <td align="center" width="50%"><img src="docs/screenshots/console-history.png" alt="Pylaios 管理后台 — 打开记录" width="420"><br><sub>打开记录 — 再次启动或直接将记录转为规则</sub></td>
  </tr>
  <tr>
    <td align="center" width="50%"><img src="docs/screenshots/console-settings.png" alt="Pylaios 管理后台 — 集成与设置" width="420"><br><sub>集成与设置 — HKCU 接管、信任目录、主题与选择器布局</sub></td>
    <td align="center" width="50%"><img src="docs/screenshots/console-update.png" alt="Pylaios 管理后台 — 软件更新" width="420"><br><sub>软件更新 — 支持代理的校验更新检查</sub></td>
  </tr>
</table>

## 体积与资源占用

| 指标 | Pylaios（Release + LTO） |
| :--- | :---: |
| 单一可执行文件体积（`pylaios.exe` 全功能合一） | **约 13.8 MB** |
| 后台守护进程空闲工作集 | **约 1.1 MB** |
| 预热选择器宿主（`picker-host`）空闲工作集 | **约 12.7 MB** |
| 空闲 CPU 占用 | **0%** |

## 下载与安装

前往 [GitHub Releases](https://github.com/XingLingQAQ/Pylaios/releases/latest) 获取最新版本：

| 安装包 / 便携版 | 架构 | 说明 |
| :--- | :---: | :--- |
| `pylaios-vX.Y.Z-x64-setup.exe` | Windows x64 | 原生零 UAC GPUI 安装程序（安装 / 升级 / 卸载、开始菜单与系统卸载项） |
| `pylaios-vX.Y.Z-arm64-setup.exe` | Windows ARM64 | 适用于 ARM64 Windows 的原生安装程序 |
| `pylaios-vX.Y.Z-x64.exe` | Windows x64 | 单文件便携版（同目录放置 `.portable` 即本地存储数据） |
| `pylaios-vX.Y.Z-arm64.exe` | Windows ARM64 | 单文件 ARM64 便携版 |
| `pylaios-vX.Y.Z-x64-shell-ext.zip` | Windows x64 | Windows 11 一级现代右键菜单扩展包（可选） |
| `pylaios-vX.Y.Z-arm64-shell-ext.zip` | Windows ARM64 | Windows 11 一级现代右键菜单扩展包（ARM64，可选） |
| `SHA256SUMS.txt` | 全部 | 官方发布文件 SHA-256 校验清单 |

> **系统要求**：Windows 10（2004 / Build 19041+）或 Windows 11，支持 x64 与 ARM64，无需 WebView2、.NET 或其他外部运行库。

### 静默安装与卸载

```powershell
# 静默安装到默认目录（%LOCALAPPDATA%\Programs\Pylaios）
.\pylaios-v0.1.1-x64-setup.exe /S

# 自定义安装目录且关闭开机自启
.\pylaios-v0.1.1-x64-setup.exe --silent --dir "D:\Tools\Pylaios" --no-autostart

# 静默卸载（默认保留 %APPDATA%\Pylaios 配置，追加 --purge-data 一并清理）
pylaios uninstall --silent
```

## 命令行速查

所有子命令均已内置于 `pylaios.exe`，完整参数说明见 [`docs/CLI.md`](docs/CLI.md)。

| 命令 | 作用 |
| :--- | :--- |
| `pylaios [console]` | 打开图形化管理后台（默认子命令） |
| `pylaios daemon` | 启动单实例常驻守护进程、托盘、全局快捷键与预热选择器宿主 |
| `pylaios route [--force-picker] [--elevate] -- <files...>` | 按当前规则路由并打开目标文件（未命中时回退系统默认或弹出选择器） |
| `pylaios pick [--elevate] [--filter <id>] [--pin <id>] [-- <files...>]` | 直接弹出应用选择器（省略文件时用于预览/快速启动） |
| `pylaios scan` | 扫描全机应用来源并刷新 SQLite 索引 |
| `pylaios search <query> [-l <limit>]` | 使用中英文或拼音首字母模糊搜索已索引应用 |
| `pylaios open -a <app> [--elevate] -- <files...>` | 使用首个匹配的应用直接打开目标文件 |
| `pylaios theme <light\|dark\|system>` | 切换界面主题并无损写回 `config.toml` |
| `pylaios trust [dir]` / `untrust [dir]` / `trusted` | 信任、撤销或列出项目级 `.openwith.toml` |
| `pylaios setup [--silent] [--dir <path>]` | 启动原生安装/更新向导（或静默安装） |
| `pylaios uninstall [--silent] [--purge-data]` | 启动原生卸载向导（或静默卸载） |
| `pylaios update [--check]` | 检查 GitHub Releases 更新并执行 SHA-256 校验自动更新 |
| `pylaios ping` / `stop-daemon` | 探测或优雅停止后台守护进程 |
| `pylaios repair --restore-com` | 立即移除 HKCU「打开方式」接管并还原系统原生行为 |
| `pylaios register-menu` / `unregister-menu` | 注册或移除传统资源管理器右键菜单 |
| `pylaios sha256 <file>` | 计算文件 SHA-256 摘要 |

## 配置与安全回滚

| 模式 | 配置文件 | 状态数据库 |
| :--- | :--- | :--- |
| 标准模式 | `%APPDATA%\Pylaios\config.toml` | `%LOCALAPPDATA%\Pylaios\state.db` |
| 便携模式（程序目录存在 `.portable`） | `<程序目录>\data\config.toml` | `<程序目录>\data\state.db` |

- **仅写入 `HKCU`**：绝不修改 `HKLM`、`System32` 或系统受保护注册表键。
- **快照与事务回滚**：注册表写入前先保存快照，失败自动逆序还原；检测到第三方接管项时拒绝静默覆盖。
- **项目规则防篡改**：`.openwith.toml` 必须显式信任且 SHA-256 摘要一致才生效，文件改动后自动失效。

## 项目架构

Pylaios 采用模块化 Cargo 工作区设计：

```text
crates/
├── core         # 配置（toml_edit 保留注释）、数据模型、自定义分类与存储路径解析
├── discovery    # 全机应用发现、拼音索引、SQLite 状态库、图标缓存与目录监听
├── router       # 文件与网址规则引擎、内容/MIME 嗅探、NTFS 下载区域与项目规则校验
├── executor     # 启动计划构造、提权启动、多文件策略与 SHA-256 计算
├── ipc          # 守护进程与预热 picker-host 之间的 Named Pipe 通信协议
├── win-bridge   # HKCU COM 打开方式接管、ProgId/MRU、自启、资源管理器选中与安装器原语
└── ui           # GPUI + gpui-kit 管理后台、三布局预热选择器与原生安装/卸载向导
bins/
└── daemon       # 全功能单一入口（console、daemon、picker-host、setup、CLI）
extensions/
└── shell-ext    # Windows 11 一级现代右键菜单扩展（IExplorerCommand + Sparse MSIX，可选）
```

## 从源码构建

需要在 Windows 环境中安装 Rust 工具链（Edition 2024）与 MSVC Build Tools。

```powershell
git clone https://github.com/XingLingQAQ/Pylaios.git
cd Pylaios

# 静态检查与测试
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 编译 Release 并生成原生安装器（dist\Pylaios-Setup.exe）
.\scripts\build-installer.ps1
```

安装 Windows 11 一级现代右键菜单（可选，需 Windows SDK `MakeAppx.exe` 与 `SignTool.exe`）：

```powershell
.\scripts\register-shell-ext.ps1
# 卸载
.\scripts\unregister-shell-ext.ps1
```

## 文档

- [系统架构](docs/ARCHITECTURE.md) — 进程模型、工作区模块边界、数据流与安全模型
- [配置参考](docs/CONFIGURATION.md) — `config.toml` 字段、路由/网址规则、启动方案与 `.openwith.toml`
- [命令行手册](docs/CLI.md) — 全部子命令与参数详解
- [使用指南](docs/USAGE.md) — 选择器与管理后台用法、系统集成开关与排查指南
- [开发指南](docs/DEVELOPMENT.md) — 开发环境、构建测试与代码规范

## 友情链接

- [Linux.do](https://linux.do) — 一个真诚、友善的计算机技术交流社区。

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。
