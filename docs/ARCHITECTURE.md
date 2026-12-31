# 架构设计

本文描述 Pylaios 当前代码实现的进程模型、模块划分、核心数据流与系统集成方式，是 [`DESIGN.md`](../DESIGN.md) 的规范版本。配置字段与命令行参数分别见 [`CONFIGURATION.md`](CONFIGURATION.md) 和 [`CLI.md`](CLI.md)。

## 1. 设计目标

1. **一个入口处理「打开什么、用什么打开」**：应用发现、搜索、选择器与路由规则共享同一套本地索引和配置。
2. **规则可预测、可解释**：文件路由按配置顺序首条命中；每条规则的条件是合取关系，未满足即跳过；管理后台会对失效目标、遮蔽规则、坏阈值给出诊断。
3. **系统集成可逆**：所有集成项只写入当前用户（HKCU）注册表，写入前记录快照，失败逆序回滚，并提供一键还原入口。
4. **不对抗系统安全边界**：不修改 `HKLM`、`System32`；未关联文件的接管在检测到第三方注册时主动拒绝覆盖。
5. **本地优先**：没有网络依赖、遥测或远程服务，配置与索引均保存在本机。

## 2. 技术栈

| 领域 | 选型 |
| --- | --- |
| 语言与构建 | Rust 2024 Edition，Cargo Workspace |
| GUI | Rust + GPUI 原生窗口与控件，内嵌 Phosphor SVG 图标 |
| Win32 / COM / WinRT 交互 | `windows` / `windows-core` 0.58 |
| 配置与无损编辑 | `serde` + `toml` + `toml_edit` |
| 本地存储 | `rusqlite`（bundled SQLite） |
| 模糊搜索与拼音 | `nucleo-matcher` + `pinyin` |
| 内容嗅探与匹配 | `infer` + `regex` + `url` |
| 目录监听 | `notify` |
| 托盘与全局快捷键 | `tray-icon` + `global-hotkey` |
| IPC | 当前用户 SID 隔离的 Windows Named Pipe + 长度前缀 JSON 帧 |
| 命令行 | `clap`（derive） |

## 3. Workspace 模块划分

```text
OpenFlow/
├── crates/
│   ├── core/          # 领域模型、默认配置、TOML 无损编辑/校验、模板占位符、快捷键与体积阈值解析、分类
│   ├── discovery/     # 应用来源扫描、去重合并、模糊搜索、图标提取与缓存、SQLite 状态库、目录监听
│   ├── router/        # 请求上下文富化、文件/网址规则求值、目录级 .openwith.toml 读取与校验、规则诊断
│   ├── executor/      # 参数模板渲染、多文件启动策略、普通/提权进程创建、临时 M3U8 播放列表
│   ├── ipc/           # IPC 请求/响应协议、Named Pipe 客户端与服务端
│   ├── win-bridge/    # 资源管理器选区抓取、HKCU 注册表集成（右键/自启/ProgID/COM 打开方式）、单实例
│   └── ui/            # Picker 浮层（含预热宿主模式）、管理后台（应用库/规则/历史/设置）
├── bins/
│   └── daemon/        # 单一可执行入口 pylaios.exe：CLI、托盘守护进程、路由调度、管理后台与 Picker 宿主
├── extensions/
│   └── shell-ext/     # Windows 11 IExplorerCommand 右键扩展 DLL 与 Sparse MSIX 清单
├── scripts/           # 现代右键扩展的打包/签名/注册与卸载脚本
└── assets/            # 应用图标等静态资源
```

依赖方向保持单向：`daemon` → `ui` / `router` / `discovery` / `executor` / `win-bridge` / `ipc` / `core`；`ui` → `core` / `discovery` / `router` / `executor`；其余 crate 仅依赖 `core`。`win-bridge` 与 `shell-ext` 不依赖 UI，便于独立测试与复用。

## 4. 进程模型与入口

`pylaios.exe` 根据参数进入以下运行形态：

| 形态 | 触发方式 | 职责 |
| --- | --- | --- |
| 管理后台（Console） | 无参数或 `console` | 打开独立图形窗口，管理应用库、规则、历史与系统集成 |
| 守护进程（Daemon） | `daemon` 或开机自启项 `"pylaios.exe" daemon` | 单实例常驻：托盘图标、全局热键、Named Pipe 服务、目录监听、预热选择器宿主 |
| 选择器（Picker） | `pick` / `route` 回退 | 独立 GPUI 浮层进程；由 `pick` 直接唤起或由守护进程/宿主通过管道唤醒 |
| 预热宿主（PickerHost） | `picker-host`（隐藏子命令，由守护进程拉起） | 预先初始化 GPUI 窗口，监听 `\\.\pipe\pylaios-picker-<sid>`，收到 `ShowPicker` 后原位复用浮层 |
| COM 服务端 | 系统向进程追加 `-Embedding` / `/Embedding` | 注册 `IClassFactory`，实现 `IExecuteCommand`、`IObjectWithSelection` 等接口，将系统传入文件转发给守护进程 |
| 命令行客户端 | `route` / `scan` / `search` / `open` / `trust` 等 | 短生命周期进程，直接读写本地文件或与守护进程通过 Named Pipe 通信 |

### 4.1 桌面窗口与数据

管理后台、选择器及安装向导由 GPUI 在本地绘制。三种窗口共用颜色、输入框、图标和窗口控件，界面代码位于 crates/ui/src/window/。后台线程串行执行配置与数据库操作，使用内存通道将结果送回 GPUI。应用库通过 Arc 共享，列表与网格只布局可见行和少量缓冲行，图标按需异步读取。预热宿主收到请求才加载应用库；隐藏时释放本次预览、应用列表及图标，会话编号隔离迟到的回复。

动效由 crates/ui/src/window/motion.rs 在 GPUI 窗口内计算。弹簧换向时保留当前位置和速度，布局切换从实际绘制边界计算位移。应用库与选择器按固定行高只布局可见项，详情栏改变宽度时不重新测量全表。鼠标滚轮按帧减速，触控板和滚动条仍直接跟手。动画到达终点就停止请求帧；安装和下载的进度提示只在任务运行时循环。界面动画默认开启，只有选择「跟随系统」时才读取 Windows 的客户区动画偏好。

管理后台的规则试走使用路由引擎和表单里的模拟元数据，不读取示例路径，也不启动应用。

### 4.2 Named Pipe 协议

- 守护进程管道：`\\.\pipe\pylaios-ipc-<当前用户 SID>`
- 选择器宿主管道：`\\.\pipe\pylaios-picker-<当前用户 SID>`

消息体为 JSON，按长度前缀分帧（见 `crates/ipc`）。请求类型：

| 请求 | 说明 |
| --- | --- |
| `Ping` | 返回守护进程 PID 与版本 |
| `OpenTargets { files, force_picker, elevate }` | 请求守护进程执行一次完整路由 |
| `ShowPicker { files, elevate, rule_banner, filter_candidates, pin_candidates }` | 发送到选择器宿主管道；`files` 可为空（无目标预览/快速启动） |
| `ShowConsole` | 通知守护进程打开管理后台 |
| `Shutdown` | 优雅停止服务 |

## 5. 请求处理流程

以双击一个由 Pylaios 接管的文件为例：

1. **入口捕获**：资源管理器右键扩展、传统右键菜单、注册表默认程序（ProgId/COM）或 `pylaios route -- <file>` 收集目标路径与修饰键状态。
2. **转发或本地路由**：薄客户端优先经 `OpenTargets` 发给守护进程；`route` 子命令与无守护进程时的 COM/扩展回退直接在本进程执行 `evaluate_and_dispatch`。
3. **目录级配置合并**：从目标路径所在目录向上（最多 32 层）查找最近的 `.openwith.toml`，校验路径链无符号链接/重解析点、文件大小不超过 64 KiB、SHA-256 与信任记录一致后，将其规则前置合并到全局规则之前。
4. **上下文富化**：按需采集主目标（多选中的第一个目标）的大小、扩展名、目录、MIME 前缀、NTFS `Zone.Identifier`、祖先项目标记与系统活跃进程表。
5. **规则求值**：
   - 网址输入走网址规则：解析并校验 `http`/`https` URL，只按主机名匹配 `host_glob`（忽略凭据、路径与查询串），命中后按 `strip_query_params` 保留原始编码地剥离追踪参数；
   - 文件输入按 `rules` 配置顺序匹配首条规则；
   - 无规则命中时返回 `FallbackPicker`；执行时若未按强制选择器修饰键，会先尝试通过 `AssocQueryStringW` 查询系统已记住的默认程序/默认浏览器并用 `ShellExecuteW` 直接打开（若默认命令仍指向 Pylaios 自身则跳过以防递归）；无可用默认程序或唤起失败时才进入 Pylaios 选择器。
6. **分支执行**：
   - `open`：解析目标（应用 ID、应用名称/别名或启动方案 `profile:<key>`），构造启动计划并创建进程，随后按配置记录打开历史（无痕模式跳过）；
   - `FallbackPicker`：非强制选择器时优先使用系统默认程序打开；否则或强制选择器时进入选择器流程；
   - `filter_picker` / `pin_picker` / `block_warn` 及回退后的选择器：优先唤醒预热选择器宿主（`ShowPicker`），不可用时回退启动独立 `pick` 进程。
7. **用户选定**：选择器回调执行目标应用/启动方案并写入历史；若无目标启动（预览/快速启动），执行器会过滤含目标路径占位符的参数。

### 5.1 修饰键与行为

| 配置项 | 默认值 | 作用 |
| --- | --- | --- |
| `modifiers.force_picker` | `Shift` | 按下时跳过静默 `open`，强制弹出选择器（原静默目标置顶并提示） |
| `modifiers.elevate_uac` | `Ctrl+Shift` | 按下时以管理员身份（`ShellExecuteW` 的 `runas`）启动 |

两者均在 `route`、COM 服务端转发等入口按当前按键状态组合判断；显式命令行参数（`--force-picker` / `--elevate`）与按键状态为逻辑或关系。

## 6. 应用发现与索引（`crates/discovery`）

### 6.1 来源

| 来源（`AppSourceKind`） | 实现 | 说明 |
| --- | --- | --- |
| `StartMenu` | `StartMenuSource` | 扫描当前用户与公共开始菜单的 `.lnk`，通过 `IShellLinkW` 读取目标、参数、工作目录与图标位置 |
| `Registry` | `RegistryAppPathsSource` | 扫描 `HKCU`/`HKLM` 下的 `App Paths` |
| `Scoop` | `ScoopSource` | 解析 Scoop `shims/*.shim`，还原真实目标路径与参数 |
| `PathEnv` | `PathEnvSource` | 按需扫描 `PATH` 环境变量中的可执行文件 |
| `CustomDir` | `CustomDirSource` | 按 `discovery.custom_dirs` 与 `max_depth` 递归扫描可执行文件 |
| `Manual` | 管理后台手动添加/编辑 | 不受自动清理影响，仅允许手动删除 |
| `Builtin` | 分类/命名规范化辅助 | 内置应用名称与分类字典 |

所有来源受 `discovery.ignore_patterns` 正则黑名单约束，并对控制台程序、安装器、卸载器、更新器等噪音文件做内置过滤。条目 ID 由规范化可执行路径与默认参数计算 SHA-256 得到。

### 6.2 去重与失败语义

- 同一可执行文件的多来源条目按来源优先级与有无独立参数合并；嵌套主程序只在文件名和清洗后参数均相同的组内比较，手动条目不参与嵌套合并。
- 每个来源返回 `complete: true/false` 或 `Err`：
  - **部分失败**（如某个子目录/快捷方式读取失败）：仅将来源标记为 `partial`，保留已发现条目；
  - **来源失败**：该来源标记为 `failed`，合并阶段不清除其旧记录；
  - 只有完整成功的来源才会清理本轮已不存在的旧条目，避免一次临时 I/O 错误误删应用库。
- 手动添加的应用不参与自动清理。

### 6.3 搜索、图标与监听

- 入库时预生成拼音全拼与首字母（`pinyin_full` / `pinyin_abbr`），命令行使用 `nucleo-matcher`。桌面搜索使用 `pinyin-pro`，按查询拆分关键词并复用字段索引。大应用库的列表与网格只渲染可见行和相邻缓冲行。
- 启动时按应用 ID 查询 SQLite 主键。按名称或别名匹配时仍检查完整候选集，以识别歧义；规则限定候选时，启动前重新读取完整可见库并验证范围。
- 图标按 `(source_key, icon_index, mtime)` 缓存在 `icon_cache` 表，以 32 位 RGBA 像素块保存；文件时间戳不变时直接读缓存。
- 守护进程启动目录监听器（`AppDirWatcher`），监听开始菜单、Scoop `shims` 与自定义目录，防抖后增量同步 SQLite。

## 7. 路由引擎（`crates/router`）

### 7.1 文件规则匹配条件

单条 `[[rules]]` 规则中**所有非空条件同时成立**才算命中：

| 字段 | 含义 |
| --- | --- |
| `when_profile` | 当前活跃场景（`general.active_profile`）在列表中（不区分大小写） |
| `ext` | 主目标扩展名在列表中（忽略前导点与大小写） |
| `dir_paths` + `dir_recursive` | 主目标位于指定目录前缀下；`dir_recursive=true` 时包含子目录 |
| `has_ancestor` | 沿主目标父目录向上能找到任一指定标记文件/目录（如 `.git`、`Cargo.toml`） |
| `file_count` | 目标数量等于指定值 |
| `min_size` | 主目标体积不小于阈值，支持 `B`/`KB`/`MB`/`GB`/`TB`（1024 进制）；格式非法时该规则视为不匹配并跳过，不阻断后续规则 |
| `mime_prefix` | 文件嗅探出的 MIME 类型以指定前缀开头；无魔数但无 NUL 且为有效 UTF-8 的内容按 `text/plain` 处理 |
| `zone_id_min` | NTFS `Zone.Identifier` 的 `ZoneId` 不小于指定值（如 `3` 表示来自互联网） |
| `when_process_running` | 系统进程列表中存在指定进程名（不区分大小写） |

> `.openwith.toml` 中直接书写同样的规则表结构，只解析 `rules` 数组。

### 7.2 动作类型

| `action` | 说明 |
| --- | --- |
| `open`（默认） | 静默直开 `target`；目标不能是 `category:`，且必须解析成功 |
| `filter_picker`（别名 `filter`） | 弹出选择器，仅展示 `candidates` 展开后的候选 |
| `pin_picker`（别名 `pin`） | 弹出选择器，将 `candidates` 置顶 |
| `block_warn` | 弹出带安全提示横幅的选择器，提示命中拦截规则及 `ZoneId` |

候选列表支持应用 ID/名称、启动方案 `profile:<key>` 与分类 `category:<名称>`（分类会在运行时展开为其下未隐藏的应用）。

### 7.3 诊断

`crates/router/src/diagnostics.rs` 提供 `diagnose_file_rules` 与 `diagnose_url_rules`，用于管理后台提示：无效或缺失目标、候选为空、隐藏目标、无效体积阈值、规则被更靠前规则遮蔽、无兜底/重复匹配等。

## 8. 执行器（`crates/executor`）

- **参数占位符**：`{paths}`（展开为多个独立参数）、`{path}`、`{path[n]}`、`{dir}`、`{name}`、`{stem}`、`{ext}`、`{git_root}`、`{wsl_path}`、`{posix_path}`。替换为单遍扫描，不对替换结果二次展开。
- **多文件策略**（`LaunchProfile.multi_file`）：
  - `merge`（默认）：所有目标传给同一个进程；
  - `separate`：每个目标构造一个启动计划，分别启动；
  - `m3u8`：将多个目标写入临时 `.m3u8` 播放列表后作为一个参数传给播放器。
- **提权**：普通启动使用 `CreateProcess` 语义并通过 `Command` 注入环境变量；提权使用 `ShellExecuteW(..., "runas", ...)`。提权模式不支持注入自定义环境变量，遇到该项会返回错误。
- **无目标启动**：当目标列表为空时，自动过滤包含路径类占位符的参数，避免把 `{path}` 字面量传给进程。

## 9. UI 层（`crates/ui`）

### 9.1 选择器（Picker）

- 三种布局：`grid`、`list`（默认）、`pie`；三种主题：`light`、`dark`、`system`；两种出现位置：`screen_center`（默认）、`cursor_near`。
- 键盘操作：`↑`/`↓` 移动选中项，`Enter` 启动当前应用，`Esc` 关闭（在启动方案子视图内返回上一级），`→` 进入所选应用的启动方案子视图，`←` 返回，`Alt+1`～`Alt+9` 直接启动筛选结果中前 9 个候选，`Page Up`/`Page Down` 翻页，空搜索时 `Home`/`End` 跳到首尾；搜索框回车等同 `Enter`。
- 推荐排序依据规则置顶/筛选、Windows 推荐、历史频率与分类偏置等分层权重计算。
- 预热宿主（`picker-host`）收到 `ShowPicker` 后原位刷新数据与图标；后台图标/文件速览事件带代次标识，旧请求的迟到事件会被丢弃。

### 9.2 管理后台（Console）

四个导航页：

1. **应用库**：搜索筛选、添加/编辑/隐藏/删除手动应用、维护启动方案与分类；
2. **路由规则**：文件规则与网址规则的增删改查、排序/复制/启停、命中目标选择与规则诊断；
3. **打开记录**：按扩展名与目录指纹匿名记录的历史，可据此启动应用或转为规则；
4. **集成与设置**：系统接管与信任目录、主题/布局/出现位置、快捷预览、开机自启、无痕模式、全局快捷键、修饰键、扫描来源与自定义目录。

## 10. 系统集成（`crates/win-bridge` 与 `bins/daemon`）

所有注册表操作限定在 `HKCU`。

| 集成项 | 写入位置（HKCU 相对路径） | 说明 |
| --- | --- | --- |
| 传统右键菜单 | `Software\Classes\*\shell\Pylaios`、`Directory\shell\Pylaios`、`Directory\Background\shell\Pylaios` | 命令分别为 `route "%1"` / `route "%V"`；旧版 `pick` 命令会自动升级 |
| 开机自启 | `Software\Microsoft\Windows\CurrentVersion\Run\Pylaios` | 值为 `"<exe>" daemon`；写入前保存原始值快照用于回滚；守护进程启动时与配置中的 `general.autostart` 同步 |
| 未关联文件「打开方式」接管 | `Software\Classes\Unknown\shell\openas\command`、`Unknown\shell\Open\command` 以及 `CLSID\{e44e9428-bdbc-4987-a099-40dc8fd255e7}\LocalServer32` | 检测到非 Pylaios 的第三方写入时拒绝覆盖；`repair --restore-com` 清理 |
| 路由扩展名自动接管 | `Software\Classes\Pylaios.Router`、按扩展名生成的 `Software\Classes\Pylaios.Router.<ext>`、`Applications\pylaios.exe`（含 `SupportedTypes`）、`Pylaios\Capabilities`、`RegisteredApplications`、`.ext\OpenWithProgids`、`.ext` 默认值、`FileExts\.ext\OpenWithList\MRUList` | 仅启用、无附加条件且动作参数完整的规则会触发（支持 `open` / `filter_picker` / `pin_picker` / `block_warn`）；原始默认值与 MRU 快照记录在 `Software\Pylaios\RouterTakeover` / `RouterTakeoverMru`，规则移除或变更时恢复；每个扩展名使用独立 ProgID 并把原默认程序的 `DefaultIcon` 复制到该 ProgID（共享 `Pylaios.Router` 不设应用图标），使文件保持原文件类型图标；若扩展名已被 Windows `UserChoice` 锁定给其他程序则只登记打开方式，不改默认值、MRU 与图标；旧版遗留的无跟踪接管项通过 `Capabilities\FileAssociations` 反向清理；任一步失败按写入前快照回滚 |
| 便携应用 ProgId | `Software\Classes\Applications\<name>.exe` / `Pylaios.App.<id>` 等 | 由便携应用关联接口按需登记与反注册 |
| Windows 11 现代右键 | Sparse MSIX 包 `Pylaios.ShellExtension` + `pylaios_shell_ext.dll` | 由 `scripts/register-shell-ext.ps1` 打包签名并注册，`unregister-shell-ext.ps1` 卸载 |

## 11. 数据存储

### 11.1 SQLite（`state.db`）

| 表 | 用途 |
| --- | --- |
| `apps` | 应用条目：ID、名称、拼音索引、可执行路径、来源、默认参数、工作目录、图标位置、别名、隐藏状态、分类及是否手动指定 |
| `icon_cache` | 图标像素缓存，键为 `(source_key, icon_index, mtime)` |
| `open_history` | 打开历史：扩展名、目录哈希、应用/方案 ID、时间戳 |
| `trusted_dir_configs` | 已信任的 `.openwith.toml`：规范目录路径、SHA-256、信任时间 |

数据库通过 `PRAGMA user_version` 做版本迁移，当前版本为 4（旧版数据库打开时自动迁移）。

### 11.2 TOML（`config.toml`）

- 修改通过同目录临时文件 + `sync_all` + 原子替换写入，并使用跨进程文件锁避免并发写损坏。
- 管理后台的规则与设置更新尽量使用 `toml_edit` 原位修改，保留用户手写注释、空白与未识别字段。
- 详细字段见 [`CONFIGURATION.md`](CONFIGURATION.md)。

## 12. 安全边界与已知取舍

- **目录级配置信任**：`.openwith.toml` 只在最近目录命中且哈希与信任库一致时生效；路径链上任何符号链接、junction 或重解析点都会被拒绝，文件大小上限 64 KiB。
- **注册表回滚**：自启、ProgID 与路由扩展名接管在写入过程中维护撤销记录；任一写入失败逆序恢复。
- **第三方保护**：COM 打开方式接管与移除均检查当前值归属，不覆盖/删除非 Pylaios 注册。
- **多选语义**：目录路由与祖先标记条件仅按第一个目标（主目标）判断；`file_count` 面向全部目标。
- **富化失败**：当命中规则所需的上下文（大小、MIME、ZoneId、进程表、祖先目录）读取失败时，路由返回错误而不是静默误判。
- **历史隐私**：历史仅记录扩展名与目录哈希，不保存完整路径；`general.incognito = true` 时不写入历史。
- **提权与环境变量**：UAC 提权通过 `ShellExecuteW` 完成，无法同时注入自定义环境变量。
