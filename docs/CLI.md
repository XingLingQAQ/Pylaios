# 命令行参考

`pylaios.exe` 同时是 GUI 入口与命令行工具，所有子命令均通过同一个可执行文件调用。在 PowerShell 中建议使用 `.\pylaios.exe` 或已将所在目录加入 `PATH` 后直接使用 `pylaios`。

```text
pylaios [OPTIONS] [COMMAND]
```

不带子命令时默认执行 `console`，打开图形化管理后台。

## 1. 子命令总览

| 子命令 | 说明 |
| --- | --- |
| `console` | 打开图形化管理后台（默认） |
| `daemon` | 启动单实例常驻守护进程（托盘、热键、Named Pipe IPC、目录监听、预热选择器宿主） |
| `picker-host` | 启动常驻预热的隐藏选择器宿主（隐藏子命令，通常由 `daemon` 自动拉起） |
| `pick` | 弹出应用选择器，可带目标文件与筛选/置顶参数 |
| `route` | 通过意图路由引擎打开目标文件 |
| `scan` | 扫描全机应用并刷新本地 SQLite 索引 |
| `search` | 按中英文、拼音首字母或别名搜索应用 |
| `open` | 使用指定应用打开一个或多个目标文件 |
| `ping` | 探测后台守护进程是否运行 |
| `stop-daemon` | 优雅停止正在运行的后台守护进程 |
| `theme` | 切换主题并写回配置 |
| `trust` / `untrust` / `trusted` | 管理项目级 `.openwith.toml` 的信任记录 |
| `repair` | 系统集成急救（当前提供 `--restore-com`） |
| `register-menu` / `unregister-menu` | 注册或移除当前用户传统右键菜单 |
| `licenses` | 查看 Pylaios、内置字体和图标的许可声明 |
| `sha256` | 计算文件 SHA-256 摘要 |

## 2. 常用命令

### `console`

```powershell
pylaios
pylaios console
```

打开管理后台窗口，可管理应用库、路由规则、打开记录与系统集成设置。

### `daemon`

```powershell
pylaios daemon
```

- 单实例运行；若已有实例占用当前用户管道则无法重复启动。
- 启动时读取 `config.toml` 并注册 `general.hotkey`；之后周期性检测配置变化并在线重新注册快捷键。
- 启动时同步 `general.autostart` 到 `HKCU\...\Run\Pylaios`。
- `general.memory_mode = "low_mem"` 时跳过预热选择器宿主，改用按需启动。
- 同时启动目录监听器并监听当前用户 Named Pipe。

### `pick`

```powershell
pylaios pick [--elevate] [--rule-banner <文本>] [--filter <候选>]... [--pin <候选>]... [-- <目标文件...>]
```

| 参数 | 说明 |
| --- | --- |
| `--elevate` | 默认以管理员身份（UAC）启动所选应用 |
| `--rule-banner <文本>` | 在选择器顶部显示规则/安全提示横幅（通常由路由引擎透传） |
| `--filter <候选>` | 仅展示指定候选；可重复传入应用 ID/名称/别名、`profile:<key>` 或 `category:<分类>` |
| `--pin <候选>` | 将指定候选置顶；可重复传入 |
| `-- <目标文件...>` | 目标文件或文件夹；可省略，此时为无目标预览/快速启动模式 |

### `route`

```powershell
pylaios route [--force-picker] [--elevate] -- <目标文件...>
```

- `--force-picker`：强制弹出选择器（等同于按下 `modifiers.force_picker`，默认 `Shift`）；同时禁用未命中规则时的系统默认程序回退。
- `--elevate`：以管理员身份启动（等同于按下 `modifiers.elevate_uac`，默认 `Ctrl+Shift`）。
- 未命中任何规则时：优先查询系统已记住的默认程序/默认浏览器并直接打开（若默认命令指向 Pylaios 自身则跳过，避免递归）；没有可用默认程序或打开失败时回退到 Pylaios 选择器。
- 与守护进程转发不同，`route` 直接在当前进程内完成规则求值与选择，不经过 IPC。
- 目标文件必填。

### `scan`

```powershell
pylaios scan
```

按配置中的扫描来源重新扫描并去重合并。单个来源失败或部分失败时会输出警告并保留旧记录，不会因一次扫描异常清空应用库。

### `search`

```powershell
pylaios search <关键词> [-l <数量>]
```

- `-l, --limit <N>`：最多显示条数，默认 `12`。
- 搜索范围包括名称、拼音全拼、首字母与搜索别名。

### `open`

```powershell
pylaios open --app <应用名称或关键词> [--elevate] -- <目标文件...>
```

- `-a, --app <关键词>`：按模糊搜索结果的首位应用启动。
- `--elevate`：以管理员身份启动。
- 目标文件必填。

### `theme`

```powershell
pylaios theme <light|dark|system>
```

修改 `general.theme` 并写回配置（无损保留注释）。

### `trust` / `untrust` / `trusted`

```powershell
pylaios trust [目录]
pylaios untrust [目录]
pylaios trusted
```

| 命令 | 说明 |
| --- | --- |
| `trust` | 读取并解析指定目录（默认当前目录）的 `.openwith.toml`，校验通过后记录 SHA-256 信任；文件非法或不存在时报错 |
| `untrust` | 撤销指定目录的信任记录（目录已被删除时也可执行） |
| `trusted` | 列出所有受信任目录及摘要前缀与信任时间 |

### `ping` / `stop-daemon`

```powershell
pylaios ping
pylaios stop-daemon
```

- `ping` 输出守护进程 PID 与版本；未运行时命令失败。
- `stop-daemon` 向守护进程发送 `Shutdown` 请求，使其优雅退出并关闭托盘。

### `repair`

```powershell
pylaios repair --restore-com
```

移除 Pylaios 写入的 HKCU「打开方式」接管（`Unknown\shell\openas\command`、`Unknown\shell\Open\command` 与对应 CLSID `LocalServer32`），立即恢复 Windows 原生行为。若检测到当前注册属于第三方程序则拒绝删除。

### `register-menu` / `unregister-menu`

```powershell
pylaios register-menu
pylaios unregister-menu
```

注册或移除当前用户 HKCU 下的传统资源管理器右键菜单（文件、文件夹、目录空白处）。旧版使用 `pick "%1"` 的菜单项会在启动 `console`/`daemon` 时自动升级为 `route` 命令。

### `sha256`

```powershell
pylaios sha256 <文件>
```

流式计算并输出文件 SHA-256 十六进制摘要（用于核对 `.openwith.toml` 信任哈希等场景）。

## 3. 内部入口

| 入口 | 说明 |
| --- | --- |
| `pylaios -Embedding` / `pylaios /Embedding` | 由 Windows COM 激活本地服务端时自动追加；也可兼容重复的多个 Embedding 标志。普通用户无需手动调用 |
| `pylaios picker-host` | 选择器预热宿主隐藏子命令，由 `daemon` 管理，一般无需手动启动 |

## 4. 退出码与输出

- 成功时返回 `0`，输出结果到标准输出（`windows_subsystem = "windows"` 下，命令行子命令会自动附加父终端以显示输出）。
- 参数错误、配置解析失败、路由失败或系统集成失败时返回非零状态，并在标准错误输出中文错误信息。
- 发生来源部分失败或集成自动升级失败时通常仅打印警告，不中止主流程。
