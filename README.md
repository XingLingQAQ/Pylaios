<p align="center">
  <img src="assets/pylaios-icon.svg" width="112" height="112" alt="Pylaios" />
</p>

<h1 align="center">Pylaios</h1>

<p align="center">
  给 Windows 用的现代「打开方式」与本地意图路由器。<br />
  用 Rust + Slint 写成，启动快、不折腾注册表脏数据、随时可无损退回系统默认。
</p>

## 为什么叫 Pylaios

**Pylaios**（古希腊语 *Πυλαῖος*）是希腊神话中赫尔墨斯作为「门户守望者」的神格称号——既管门，也管引路。

这个工具干的就是同一件事：拦在文件和程序之间，把 Windows 那个十几年没怎么变过、连绿色软件都经常扫不到的原生「打开方式」，换成一个好找、好用、还能按规则自动分流的新入口。

## 它能解决什么问题

* **全机应用自动发现**：除了开始菜单和注册表，也会扫 UWP/MSIX、Scoop、Winget、Chocolatey 以及你自定义的便携软件目录，新增或删掉的绿色软件会自动热更新。
* **毫秒级弹窗与三种视图**：支持 **Swiss White（瑞士白）** 和 **Liquid Glass（液态玻璃）** 两套主题，提供网格、列表、径向轮盘三种挑法；按 `Tab` 可以直接做 8 KiB 轻量速览（自动区分文本编码、二进制与目录内容），不用为了确认文件内容先把重型软件打开。
* **声明式本地意图路由**：按扩展名、MIME、路径前缀、文件大小、Git 仓库等 8 个维度写规则，直接把文件送到对应程序；按住 `Shift` 打开时会临时跳过自动路由，强制弹窗让你手选。
* **项目级 `.openwith.toml`**：在代码仓库或工作目录放一份 `.openwith.toml` 就能覆盖全局规则。文件必须先经 `pyl trust` 登记 SHA-256 哈希白名单才生效，同时拒绝符号链接与重解析点，避免克隆陌生仓库时被夹带私货。
* **零侵入式 Windows 集成**：
  * Win11 一级现代右键菜单（`IExplorerCommand` + Sparse MSIX 稀疏包，带一键签名注册与卸载脚本）
  * HKCU 级原生「打开方式」COM 接管与传统右键无损快照，全部留在当前用户空间，不碰 `HKLM`；弹窗底部常驻「原生打开方式」按钮，随时兜底。
  * 全局托盘与 `Alt+Shift+O` 热键，可直接抓取当前资源管理器活动标签页里选中的文件。

## 环境要求

* Windows 10（1903+）或 Windows 11（22H2–24H2+）
* 从源码构建需要 Rust 工具链（Edition 2024）与 MSVC 构建工具

## 从源码构建

```powershell
cargo build --release --workspace
```

编译完成后会在 `target\release\` 下生成三个主要产物：

| 文件 | 作用 |
| --- | --- |
| `pylaios.exe` | 后台常驻守护进程、托盘图标、Picker 弹窗与 6 页管理面板 |
| `pyl.exe` | 命令行入口（触发弹窗、管理规则、信任目录、系统急救） |
| `pylaios_shell_ext.dll` | Windows 11 一级现代右键菜单扩展 |

## 日常怎么用

```powershell
# 首次使用扫描全机应用并建立索引
pyl scan

# 用中英文或拼音首字母搜索应用
pyl search vscode

# 用指定应用打开文件（支持 --elevate 提权启动）
pyl open --app vscode .\README.md

# 切换界面主题（极简纯白 / 液态玻璃）
pyl theme

# 信任 / 取消信任当前目录的 .openwith.toml
pyl trust .
pyl untrust .
pyl trusted

# 遇到异常时一键恢复系统原生「打开方式」COM 关联
pyl repair --restore-com
```

后台管理面板（从托盘图标打开）里可以直接切换主题、增删改查路由规则、管理自定义绿色软件扫描目录，以及开关右键菜单与 HKCU COM 接管。

### 安装 / 卸载 Win11 现代右键菜单

仓库提供了 `scripts/register-shell-ext.ps1` 与 `scripts/unregister-shell-ext.ps1`，负责 Sparse MSIX 打包、本地自签证书注册与完整卸载，按需在 PowerShell 中执行即可；如果不想启用现代右键，只用传统右键、热键 `Alt+Shift+O` 或命令行 `pyl` 也完全不影响核心功能。

## 目录结构

```text
assets/
  pylaios-icon.svg       主应用矢量图标（瑞士极简风）
  pylaios-icon-mono.svg  单色托盘与右键菜单矢量图标
crates/
  core/                  核心数据模型、配置与安全校验
  discovery/             多源应用发现、图标提取与目录监听
  router/                上下文富化、8 维规则引擎与 .openwith.toml 加载
  executor/              进程启动与参数模板展开
  ipc/                   Per-User SID 命名管道通信
  win-bridge/            资源管理器选区抓取、HKCU ProgId / COM 接管与快照回滚
  ui/                    Slint 双主题 Picker、Quick Peek 与管理面板
extensions/
  shell-ext/             Win11 IExplorerCommand 现代右键 DLL 与 Sparse MSIX 清单
bins/
  daemon/                pylaios.exe（托盘、热键、COM LocalServer32、UI 宿主）
  cli/                   pyl.exe（命令行工具）
scripts/
  register-shell-ext.ps1    一键打包、签名并注册 Win11 现代右键
  unregister-shell-ext.ps1  一键卸载 Win11 现代右键
```

## 安全与回滚

* 所有系统集成（右键、自启、绿色软件 `ProgId`、原生 `OpenWith` 接管）均写入 `HKCU`，操作前自动做无损快照，关闭开关或卸载时按原样恢复，不会误删第三方已有配置。
* 如需手动兜底恢复，直接执行 `pyl repair --restore-com`。

## 更多文档

* 架构设计与模块说明见 [`DESIGN.md`](DESIGN.md)。
