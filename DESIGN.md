# Windows 现代应用选择器与本地意图路由器 — 完整架构与功能设计文档

> **项目名称**：`Pylaios`（古希腊语 *Πυλαῖος*，赫尔墨斯「门户守望者」神格称号）
> **目标平台**：Windows 10 (1903+) / Windows 11 (22H2–24H2+)
> **核心语言**：Rust（Edition 2024）
> **核心定位**：替代割裂的 Windows 原生“打开方式”，融合**全机应用自动发现**、**毫秒级现代弹窗交互**与**声明式本地意图路由引擎**，彻底告别手动浏览 `.exe` 路径与静态单一默认关联。

---

## 1. 设计目标与性能指标

- **彻底消灭手动找路径**：聚合扫描系统与绿色软件目录，开箱即搜即用，支持中英文及拼音首字母瞬时模糊匹配。
- **零侵入与深度接管并存**：默认零风险运行（现代一级右键 + 托管后缀）；进阶模式通过 `HKCU` 级 COM 覆盖无侵入接管原生“打开方式”，不碰 `System32`、不触发 SFC、不禁用 `UCPD.sys`。
- **双层“始终打开”**：用内部毫秒级静默转发绕开 Windows 11 `UCPD.sys` / `UserChoiceLatest` 限制，同时保留 `ProgId` 自动补全 + 系统官方设置接力能力。
- **严格的性能预算**：
  - 静默路由转发延迟：**小于 10ms**（从触发到 `CreateProcess` 完成）。
  - 弹窗冷/热唤起延迟：极速预热模式 **小于 30ms**，按需渲染模式 **小于 80ms**。
  - 后台守护常驻内存：省内存模式 **小于 12MB**，预热模式 **小于 35MB**。
  - 分发形态：无外部运行时依赖，支持单目录绿色便携版与标准安装包。

---

## 2. 总体系统架构

采用 **“多入口薄客户端 + 单实例守护进程 + 按需 UI 进程/窗口”** 的分层架构，确保高频触发与低资源占用互不干扰。

### 2.1 进程与组件职责划分

| 模块层级 | 运行形态 | 核心职责 |
| --- | --- | --- |
| **入口适配层（Thin Clients）** | 短生命周期进程 / DLL | 包含 Win11 `IExplorerCommand` 右键 DLL、CLI 入口、URL/后缀拉起进程、以及 `-Embedding` COM 服务端代理；仅负责收集目标文件列表与修饰键状态，通过 Named Pipe 秒传给守护进程后立即退出。 |
| **核心守护层（Daemon）** | 常驻系统托盘（无窗口） | 维护内存态应用索引与图标缓存、运行文件监听（Watcher）、托管全局快捷键、执行路由规则引擎、管理静默转发与弹窗唤起。 |
| **选择器层（Picker UI）** | 独立无边框浮窗 | 接收守护进程派发的上下文与候选列表，承担模糊搜索、网格/列表/轮盘展示、轻量速览与键盘流操作；选定后通知守护进程执行并立即隐藏或销毁渲染上下文。 |
| **管理后台层（Console UI）** | 按需拉起的独立窗口 | 采用极简白底侧边栏布局（支持深色切换），负责应用库维护、可视化规则编排与测试器、打开历史审计、系统集成诊断与配置导入导出；关闭窗口即彻底释放内存。 |

### 2.2 一次完整打开请求的数据流

1. **捕获输入**：用户双击托管文件、点击现代右键菜单、触发原生 `OpenWith` COM 激活、或按全局快捷键。
2. **采集瞬时上下文**：薄客户端记录目标路径数组（或 URL）及当下修饰键状态（`Shift` / `Alt` / `Ctrl`），经 Named Pipe（`\\.\pipe\pylaios-ipc-<sid>`）发送至守护进程。
3. **上下文富化（Enrichment）**：守护进程并行获取文件元数据（大小、扩展名、向上查找项目标记文件、读取 NTFS `Zone.Identifier`、按需读取前 8KB 进行 Magic Bytes 与文本/压缩特征嗅探、查询活跃进程表）。
4. **规则求值（Rule Evaluation）**：按“修饰键覆盖 → 目录级受信任 `.openwith.toml` → 全局用户规则（按优先级）→ 历史学习权重”顺序匹配。
5. **分支执行**：
   - 命中**静默打开**（`action = "open"`）且未按强弹键：直接渲染启动模板并拉起目标进程，全程无 UI 渲染。
   - 命中**弹窗**（`picker` / `filter_picker` / `pin_picker`）或未命中静默规则：将富化上下文与排序后的候选集推送至 Picker UI。
6. **执行与记录**：用户选定目标或预设后，执行前置钩子、路径转换、环境变量注入与进程创建，异步写入历史统计并更新智能推荐权重。

---

## 3. Rust 技术栈与 Cargo Workspace 规划

### 3.1 核心技术栈选型

| 能力域 | 推荐方案 / Crate | 选型理由 |
| --- | --- | --- |
| **GUI 框架** | **`slint`**（主推）或 **`gpui`** | 无 WebView2 内存膨胀，单二进制分发，高 DPI 与无边框圆角/Mica 支持成熟；Slint 声明式布局易于同时构建轻量弹窗与清爽侧边栏后台，且支持销毁窗口释放 GPU 内存。 |
| **Win32 / COM / WinRT** | `windows`（官方 `windows-rs`） | 完整覆盖 `IExecuteCommand`、`IOpenWithLauncher`、`IExplorerCommand`、`IShellWindows`、`PackageManager` 与 Named Pipe。 |
| **模糊匹配与拼音** | `nucleo-matcher` + `pinyin` | Helix 编辑器同款高性能模糊算法；入库时预生成中文全拼与首字母索引字符串，搜索零额外开销。 |
| **存储与配置** | `rusqlite`（bundled）+ `toml` + `toml_edit` + `serde` | SQLite 存应用索引、图标缩略图和打开历史；`toml_edit` 确保可视化后台修改规则时**完整保留用户手写的注释与排版**。 |
| **文件嗅探与匹配** | `infer` + `content_inspector` + `globset` + `regex` | 轻量识别无后缀文件的 Magic Bytes、二进制/文本属性及路径通配符。 |
| **异步与监听** | `tokio`（精简特性）+ `notify` + `notify-debouncer-mini` | 处理 Named Pipe IPC、并发扫描与目录增量监听。 |
| **系统托盘与快捷键** | `tray-icon` + `global-hotkey` | 轻量原生托盘菜单与全局热键绑定。 |
| **可选插件扩展** | `rhai`（Feature Gate 可选编译） | 零外部依赖的嵌入式沙盒脚本引擎，供高阶用户编写动态路由脚本。 |

### 3.2 Cargo Workspace 目录结构

```text
pylaios/
├── Cargo.toml                  # Workspace 根目录
├── crates/
│   ├── core/                   # 共享领域模型、TOML 配置解析、路径/WSL 转换模板
│   ├── discovery/              # 多源应用扫描器、噪音过滤、高清图标提取与 SQLite 缓存
│   ├── router/                 # 上下文富化（Magic/ADS/进程/祖先标记）与多维规则求值引擎
│   ├── executor/               # 进程启动器、UAC 提权、多选批处理、Pre/Post Hooks、URL 清洗
│   ├── win-bridge/             # HKCU COM 劫持服务端、IShellWindows 选区抓取、ProgId 生成、原生兜底
│   ├── ipc/                    # Named Pipe 协议定义与轻量客户端/服务端通信
│   └── ui/                     # Picker 浮窗（网格/列表/轮盘 + 速览）与侧边栏管理后台
├── bins/
│   ├── daemon/                 # 主守护进程 + 薄客户端入口（pylaios.exe）
│   └── cli/                    # 独立命令行工具（pyl.exe，便于终端与启动器集成）
└── extensions/
    └── shell-ext/              # cdylib DLL：Windows 11 现代一级右键 IExplorerCommand + Sparse MSIX 清单
```

---

## 4. 核心模块详细设计

### 4.1 全机应用自动发现与图标缓存引擎（`crates/discovery`）

#### 4.1.1 多源扫描管线

每个发现源实现统一的 `AppSource` trait，输出标准化 `AppEntry`，最终按**规范化可执行路径 + 启动参数哈希**去重合并：

1. **开始菜单与桌面快捷方式**：递归扫描 `ProgramData\Microsoft\Windows\Start Menu` 与 `AppData\Roaming\Microsoft\Windows\Start Menu`，通过 `IShellLinkW` 解析 `.lnk` 的真实目标路径、参数、工作目录与自定义图标位置。
2. **系统注册表**：聚合扫描 `HKCU`/`HKLM` 下的 `App Paths`、`Uninstall`（过滤无主程序条目）、`Applications` 以及后缀关联键 `OpenWithList` / `OpenWithProgids`。
3. **商店应用（UWP / MSIX）**：调用 WinRT `PackageManager::FindPackagesForUser` 获取包含应用入口的现代包，记录其 `AUMID`（通过 `IApplicationActivationManager` 激活启动）及清单图标资源。
4. **包管理器与环境变量**：扫描 `Scoop`（解析 `shims/*.shim` 还原真实 `.exe` 路径与参数）、`Winget` 链接目录、`Chocolatey` 以及用户勾选的 `PATH` 目录。
5. **自定义绿色软件目录**：按用户配置的目录列表与最大扫描深度遍历 `.exe` / `.bat` / `.cmd` / `.ps1`，内置正则黑名单自动剔除卸载程序（`unins*.exe`）、更新器（`update*.exe`）、崩溃上报器（`crashpad*`）、辅助守护进程等噪音文件。

#### 4.1.2 高清图标提取与增量缓存

- 图标提取优先级：`.lnk` 指定图标 → MSIX 清单高分辨率 PNG（区分暗/亮主题资产）→ Win32 `SHGetImageList(SHIL_JUMBO)` 256×256 图标 → PE 资源段直接提取。
- 统一缩放至 64×64（或按高 DPI 需求缓存 128×128）以 PNG/WebP 存入 SQLite `icon_cache` 表，主键为 `(source_path, icon_index, mtime)`，仅在文件时间戳变动时重提。
- 启动 `notify` 监听开始菜单、Scoop 与自定义绿色目录，防抖（Debounce 2 秒）后后台增量更新索引。

---

### 4.2 系统入口集成（`crates/win-bridge` & `extensions/shell-ext`）

#### 4.2.1 基础模式（默认开启，零风险）

- **Windows 11 一级现代右键菜单**：编译轻量 `pylaios_shell_ext.dll`（`cdylib`），实现 `IExplorerCommand`。通过 Sparse MSIX 包声明外部位置注册，使“使用 Pylaios 打开”直接出现在 Win11 顶层右键菜单，支持单文件、多文件与文件夹上下文。
- **传统右键菜单兼容**：写入 `HKCU\Software\Classes\*\shell\Pylaios` 与 `Directory\shell\Pylaios`，兼容 Windows 10 及第三方文件管理器。
- **全局快捷键抓取**：按下热键（如 `Alt + O`）时，通过 `IShellWindows` 定位当前活动资源管理器窗口，经 `IFolderView` 读取选中项绝对路径并唤起 Picker。
- **托盘拖拽与 CLI**：支持文件拖放至托盘/悬浮区，及终端执行 `pyl open <files...>`。

#### 4.2.2 深度接管模式（HKCU COM 劫持，一键开关与回退）

- **注册原理**：利用 `HKCR` 视图中 `HKCU` 高于 `HKLM` 的机制，在当前用户下覆盖原生“打开方式”的 COM 类注册（无需管理员权限，不触碰 `System32` 与受 `UCPD.sys` 保护的 `Unknown\shell\openas`）：

```text
HKCU\Software\Classes\CLSID\{e44e9428-bdbc-4987-a099-40dc8fd255e7}\LocalServer32
  (Default) = "C:\Path\To\pylaios.exe" -Embedding
```

- **COM 服务端实现**：检测到 `-Embedding` 启动参数时，调用 `CoRegisterClassObject` 注册类工厂，实现 `IExecuteCommand`、`IObjectWithSelection` 与 `IOpenWithLauncher`，从系统传入的 `IShellItemArray` 提取路径并转发给守护进程。
- **安全兜底与原生回退**：
  - Picker 弹窗底部常驻 **“使用 Windows 原生打开方式”** 按钮：点击后临时以系统路径调用原生 `OpenWith.exe` 或临时绕开激活，确保特殊 UWP 协议与系统场景 100% 可兜底。
  - 设置面板提供 **“一键还原”** 与命令行急救指令 `pyl repair --restore-com`，直接删除上述 HKCU 覆盖键即可毫秒级恢复原生状态。

---

### 4.3 意图路由与双层“始终打开”引擎（`crates/router`）

#### 4.3.1 上下文富化模型（`TargetContext`）

每次请求组装统一上下文结构供规则引擎求值：

- **基础属性**：路径列表、文件数量、扩展名集合、目录路径、文件名、文件体积、是否为文件夹、是否位于 UNC/SMB 网络路径。
- **环境与安全属性**：向上递归查找的项目标记（`.git`、`Cargo.toml`、`package.json`、`pyproject.toml` 等）及对应 `git_root`；NTFS `Zone.Identifier` 来源级别（本地 vs 互联网下载 `ZoneId=3`）；当前系统正在运行的进程名集合；当前激活的场景 Profile（日常/开发/演示）。
- **按需内容嗅探**（仅在规则引用相关条件或文件无后缀时惰性执行）：Magic Bytes 推断 MIME、纯文本 vs 二进制判断、单行超长压缩代码检测（如单行大于 4KB）。
- **交互状态**：触发瞬间按下的修饰键集合（`Shift` / `Alt` / `Ctrl`）。

#### 4.3.2 规则动作类型与修饰键矩阵

- **四种规则动作**：
  1. `open`：静默直接启动指定应用或预设。
  2. `filter_picker`：弹出选择器，但**仅展示规则指定的候选应用子集**（屏蔽无关软件）。
  3. `pin_picker`：弹出完整选择器，并将规则指定的候选应用置顶。
  4. `block_warn`：高危拦截提示（例如下载目录的陌生 `.bat`/`.ps1` 弹出风险确认，默认推荐用纯文本编辑器审查）。
- **修饰键矩阵（可完全自定义）**：
  - 无修饰键：按规则执行（默认“始终打开”直开）。
  - `Shift`：强制跳过静默规则并弹出完整选择器。
  - `Alt`：路由至该类型的次级编辑预设（例如默认看图 → 按 `Alt` 直接进修图软件）。
  - `Ctrl + Shift`：提权（UAC）或终端模式打开。

#### 4.3.3 多选文件与 URL 路由

- **双文件 Diff 自动识别**：选中数量等于 2 且均为文本或图片时，动态置顶“Diff 对比”启动预设（`{path[0]}` 与 `{path[1]}`）。
- **多音视频播放列表**：多选同类媒体文件时，支持自动生成临时 `.m3u8` 传给单个播放器实例。
- **混合后缀处理**：支持在配置中选择 **交集模式**（仅展示通用软件）或 **拆分分流模式**（按后缀各自独立触发路由）。
- **URL 与自定义协议接管**：注册为可选浏览器/协议处理器，支持按域名/路径正则分发到不同浏览器 Profile 或直推 `mpv`，并在转发前执行正则参数清洗（剔除 `utm_*`、`spm_id_from`、`vd_source` 等追踪参数）。

#### 4.3.4 双层“始终打开”机制

- **第一层（核心推荐）：工具内托管式始终打开**
  - 用户将某后缀默认程序指向 Pylaios 一次，后续在弹窗勾选“始终”或按 `Ctrl + Enter` 即可写入本地托管规则，完全免疫 `UCPD.sys` 与哈希算法更新，支持目录分流与绿色软件。
- **第二层（兼容原生）：绿色软件 `ProgId` 自动补全 + 官方接力**
  - 当用户明确选择“设为 Windows 系统默认”时，自动在 `HKCU\Software\Classes` 生成规范的 `Applications\<name>.exe` 与 `Pylaios.App.<id>` `ProgId`（含图标与命令行），挂载至该后缀的 `OpenWithProgids`，随后调起 `ms-settings:defaultapps` 引导用户点击一次确认，由系统合法签发 `UserChoiceLatest` 哈希。

---

## 5. 数据存储与声明式配置规范

采用 **“可读 TOML 存配置 + SQLite 存缓存与状态”** 的双存储架构。程序根目录若存在 `.portable` 标记文件，则所有配置与缓存自动收敛至程序同级 `data/` 目录；否则落盘至 `%APPDATA%\Pylaios\` 与 `%LOCALAPPDATA%\Pylaios\`。

## 6. 分阶段开发里程碑（Roadmap）

| 阶段 | 核心目标 | 验收标准与交付物 |
| --- | --- | --- |
| **v0.1 MVP** | 打通核心检索与打开闭环 | 完成 `core` / `discovery`（开始菜单 + 注册表 + 自定义目录 + 图标缓存） / `executor`；Slint 网格/列表弹窗（带拼音模糊搜索与数字直达）；传统右键菜单与 CLI 入口。 |
| **v0.2 深度接管与提速** | 攻克 Win11 入口与托管始终打开 | 常驻守护 + Named Pipe IPC 落地；Win11 现代一级右键 DLL + Sparse MSIX 打包；HKCU COM 劫持原生 `OpenWith`（含原生兜底与一键还原）；第一层托管式“始终打开”与 `Shift` 强弹。 |
| **v0.3 智能意图路由** | 打造超越系统原生的生产力能力 | 多维规则引擎全量上线（祖先标记、进程感知、Magic Bytes、`Zone.Identifier`、大小阈值、双文件 Diff、WSL 路径转换）；UWP/Scoop 补全；极简白底侧边栏管理后台 + 实时规则测试器。 |
| **v0.4 扩展与进阶体验** | 完善生态与高频细节 | URL 协议分流与参数清洗；目录级 `.openwith.toml`（含 SHA256 信任确认）；轻量文件速览侧栏；光标轮盘视图；全局快捷键抓选区。 |
| **v1.0 稳定与分发** | 面向社区公开发布 | 第二层绿色软件 `ProgId` 自动补全与官方设置接力；便携模式与配置导入导出；可选 `Rhai` 插件接口；CI 自动构建绿色版、MSI 安装包及 Winget / Scoop 清单。 |
