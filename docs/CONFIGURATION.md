# 配置参考

Pylaios 的配置全部保存在 `config.toml`。标准模式下位于 `%APPDATA%\Pylaios\config.toml`；当 `pylaios.exe` 同目录存在 `.portable` 文件时，配置与数据库统一改存到 `<程序目录>\data\`。

- 首次运行任何子命令时会自动生成默认配置。
- 通过管理后台、CLI 修改配置时，使用带跨进程文件锁的原子写入，并在可能的情况下通过 `toml_edit` 原位修改，**保留你手写的注释、空白与未知字段**。
- 手工编辑出错时会导致配置解析失败，请保持 TOML 语法有效。

## 1. 完整示例

```toml
# 自定义分类（内置分类见下文）
custom_categories = ["工作", "影音/直播"]

[general]
theme = "system"                  # light | dark | system
active_profile = "dev"            # 当前场景名，对应 [rules] 的 when_profile
memory_mode = "fast"              # fast | low_mem
motion = "on"                     # on | off | system
picker_layout = "list"            # grid | list | pie
window_position = "screen_center" # screen_center | cursor_near
hotkey = "Alt+Shift+O"            # 至少一个修饰键 + 唯一末尾主键
enable_quick_preview = true       # 选择器内异步加载前 8 KiB 文件速览
autostart = true                  # 守护进程启动时同步到 HKCU Run
incognito = false                 # 开启后不写入打开历史
history_days = 30                 # 历史保留天数（0～3650）

[modifiers]
force_picker = "Shift"            # 强制弹出选择器（跳过静默直开）
elevate_uac = "Ctrl+Shift"        # 以管理员身份启动

[discovery]
scan_start_menu = true
scan_registry = true
scan_scoop = true
scan_path = false
ignore_patterns = [
  '(?i)^unins.*\.exe$',
  '(?i)^uninstall.*\.exe$',
  '(?i)update.*\.exe$',
  '(?i)crashpad.*\.exe$',
  '(?i)crashreporter.*\.exe$',
  '(?i)^elevate.*\.exe$',
]

[[discovery.custom_dirs]]
path = 'D:\PortableApps'
max_depth = 2

# 启动方案：key 为方案名，通过 target = "profile:<key>" 在规则中引用
[profiles.vscode-dev]
app_id = "app:..."                # 必填：对应应用库中的应用 ID（如 app:xxxx）
label = "VS Code（开发）"
args = ["--new-window", "{paths}"]
cwd = "{git_root}"
env = { RUST_LOG = "debug" }
elevate = false
multi_file = "merge"              # merge | separate | m3u8

# 文件路由规则：从上到下首条命中生效
[[rules]]
name = "Rust 源码用 VS Code 开发方案打开"
enabled = true
when_profile = []
ext = ["rs"]
action = "open"
target = "profile:vscode-dev"

[[rules]]
name = "大型日志用文本编辑器筛选打开"
enabled = true
ext = ["log"]
min_size = "20MB"
action = "filter_picker"
candidates = ["category:代码与文本", "profile:vscode-dev"]

[[rules]]
name = "下载目录脚本先拦截提示"
enabled = true
ext = ["bat", "cmd", "ps1"]
dir_paths = ['C:\Users\你的用户名\Downloads']
dir_recursive = true
zone_id_min = 3
action = "block_warn"
candidates = ["category:代码与文本"]

# 网址规则：按主机名通配符匹配
[[url_rules]]
name = "示例站点剥离追踪参数"
enabled = true
host_glob = ["*.example.org", "example.org"]
strip_query_params = ["utm_*", "spm", "from"]
action = "pin_picker"
candidates = ["category:浏览器", "profile:vscode-dev"]

[[url_rules]]
name = "工作域名默认进浏览器选择器"
enabled = true
host_glob = ["*.internal.example"]
action = "filter_picker"
candidates = ["category:浏览器"]
```

## 2. 顶层字段

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `custom_categories` | `string[]` | `[]` | 用户自定义分类路径，例如 `"工作/文档"`；内置分类固定为：`代码与文本`、`浏览器`、`办公与文档`、`影音媒体`、`图像与设计`、`压缩与工具`、`其他` |
| `general` | table | 见 2.1 | 全局行为与界面设置 |
| `modifiers` | table | 见 2.2 | 修饰键组合 |
| `discovery` | table | 见 2.3 | 应用扫描来源与过滤 |
| `profiles` | map | `{}` | 启动方案，键为方案名 |
| `rules` | array | `[]` | 文件路由规则 |
| `url_rules` | array | `[]` | 网址路由规则 |

### 2.1 `[general]`

| 字段 | 取值 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `theme` | `light` / `dark` / `system` | `light` | 兼容旧值 `swiss_white`、`liquid_glass`（均映射为 `light`） |
| `active_profile` | string | `dev` | 当前活跃场景；规则的 `when_profile` 为空的表示不限制场景 |
| `memory_mode` | `fast` / `low_mem` | `fast` | `low_mem` 时守护进程跳过预热选择器宿主，改为按需启动 |
| `motion` | `on` / `off` / `system` | `on` | 后台、选择器和安装向导的动画。未设置时开启；已有值继续生效，可在「设置 → 外观 → 界面动画」更改 |
| `picker_layout` | `grid` / `list` / `pie` | `list` | 选择器默认布局 |
| `window_position` | `screen_center` / `cursor_near` | `screen_center` | 选择器出现在光标所在显示器的居中或光标附近位置 |
| `hotkey` | 组合键字符串 | `Alt+Shift+O` | 全局热键；格式为修饰键（`Ctrl`/`Alt`/`Shift`/`Super` 等）+ 唯一主键，主键在末尾。守护进程会周期性检查配置并在线重新注册 |
| `enable_quick_preview` | bool | `true` | 是否在选择器后台读取文件前 8 KiB 生成速览 |
| `autostart` | bool | `true` | 守护进程启动（`pylaios daemon`）时按该值同步 `HKCU\...\Run\Pylaios`；管理后台开关会同时立即更新注册表与配置 |
| `incognito` | bool | `false` | 无痕模式：不记录打开历史与频率排序 |
| `history_days` | `0..=3650` | `30` | 历史保留天数；0 表示不清理已有记录 |

### 2.2 `[modifiers]`

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `force_picker` | `Shift` | 触发时按下的修饰键组合；用 `+` 连接多个修饰键（如 `Ctrl+Alt`）。命中时跳过静默直开并弹出完整选择器 |
| `elevate_uac` | `Ctrl+Shift` | 触发时按下的修饰键组合；命中时以管理员权限启动目标 |

> 支持的修饰键名称：`Ctrl`（`Control`）、`Alt`（`Option`）、`Shift`。`run_com_embedding` 与 `route` 入口都会读取这两项。

### 2.3 `[discovery]`

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `scan_start_menu` | `true` | 扫描当前用户与公共开始菜单的 `.lnk` 快捷方式 |
| `scan_registry` | `true` | 扫描 `HKCU`/`HKLM` 的 `App Paths` |
| `scan_scoop` | `true` | 解析 Scoop `shims/*.shim` |
| `scan_path` | `false` | 扫描 `PATH` 环境变量指向的目录 |
| `custom_dirs` | `[]` | 自定义扫描目录列表，每项包含 `path` 与 `max_depth`（默认 2） |
| `ignore_patterns` | 内置 6 条正则 | 忽略匹配文件名的可执行文件，语法为 Rust `regex` |

`ignore_patterns` 默认值：

```toml
ignore_patterns = [
  '(?i)^unins.*\.exe$',
  '(?i)^uninstall.*\.exe$',
  '(?i)update.*\.exe$',
  '(?i)crashpad.*\.exe$',
  '(?i)crashreporter.*\.exe$',
  '(?i)^elevate.*\.exe$',
]
```

## 3. 启动方案 `[profiles.<key>]`

启动方案把「某个应用 + 一组固定参数/工作目录/环境变量/多文件策略」保存为可复用的目标，可用于规则目标、选择器候选，也作为独立条目出现在选择器中。

| 字段 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `app_id` | 是 | — | 关联的应用 ID（与 `pylaios search` 或应用库中显示的一致，通常形如 `app:<sha256>`） |
| `label` | 是 | — | 选择器中展示的方案名称 |
| `args` | 否 | `[]` | 参数模板列表；为空时沿用应用默认参数/`{paths}` |
| `cwd` | 否 | 应用工作目录 | 工作目录模板，支持占位符 |
| `env` | 否 | `{}` | 附加环境变量；提权启动时不支持注入自定义环境变量 |
| `elevate` | 否 | `false` | 使用该方案时始终提权 |
| `multi_file` | 否 | `merge` | `merge` 合并传入、`separate` 每个文件启动一次、`m3u8` 先写临时播放列表再传入 |

### 3.1 参数占位符

适用于 `profiles.<key>.args` 与 `profiles.<key>.cwd`：

| 占位符 | 展开结果 |
| --- | --- |
| `{paths}` | **仅当整个参数模板等于 `{paths}` 时**展开为全部目标路径的多个独立参数；嵌入到其它参数中时不会展开，请改用 `{path}` 或 `{path[n]}` |
| `{path}` | 主目标（第一个目标）完整路径 |
| `{path[0]}`、`{path[1]}` … | 指定下标的完整路径 |
| `{dir}` | 主目标所在目录（目标本身是目录时为该目录） |
| `{name}` | 文件名（含扩展名） |
| `{stem}` | 不含扩展名的文件名 |
| `{ext}` | 扩展名（不含点） |
| `{git_root}` | 从主目标向上找到的最近 `.git` 所在目录；未找到则回退到其父目录 |
| `{wsl_path}` | 盘符路径转为 `/mnt/<drive>/...`，`\\?\UNC\...` 转为 `//server/share/...` |
| `{posix_path}` | 反斜杠替换为 `/` |

占位符替换为单遍扫描，替换后的文本不会再次展开；路径包含非法 UTF-8 时返回明确错误而不是有损替换。无目标启动（例如在管理后台点击「立即启动」）会自动忽略包含路径类占位符的参数。

## 4. 文件路由规则 `[[rules]]`

规则按配置文件顺序从上到下匹配，**首条所有非空条件都成立的规则生效**。所有字段：

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `name` | string | 必填 | 规则名称（不能为空） |
| `enabled` | bool | `true` | 是否启用 |
| `when_profile` | string[] | `[]` | 限定场景；为空表示所有场景 |
| `ext` | string[] | `[]` | 扩展名列表，可带或不带点，不区分大小写。多选按主目标判断。省略或 `[]` 表示不限后缀，`[""]` 只匹配无后缀文件，`["folder"]` 匹配文件夹 |
| `dir_paths` | string[] | `[]` | 目录前缀列表；多选时仅按主目标父目录判断 |
| `dir_recursive` | bool | `true` | 是否包含子目录 |
| `has_ancestor` | string[] | `[]` | 祖先目录标记文件/目录列表，命中任意一个即可（如 `.git`、`Cargo.toml`、`package.json`） |
| `when_process_running` | string | 无 | 指定进程名正在运行（如 `obs64.exe`，不区分大小写） |
| `zone_id_min` | integer | 无 | NTFS `Zone.Identifier` 的 `ZoneId` 下限，`3` 表示来自互联网 |
| `min_size` | string | 无 | 主目标最小体积，如 `512B`、`10KB`、`20MB`、`2GiB`（1024 进制）；管理后台保存时会校验格式，手工写入非法值会使该规则始终不匹配并被跳过 |
| `file_count` | integer | 无 | 要求目标数量精确等于该值（例如 `2` 用于双文件场景） |
| `mime_prefix` | string | 无 | MIME 类型前缀（如 `text/`、`image/`、`video/`）；对无魔数但无 NUL 且是有效 UTF-8 的文件按 `text/plain` 匹配 |
| `action` | string | `open` | `open` / `filter_picker`（别名 `filter`）/ `pin_picker`（别名 `pin`）/ `block_warn` |
| `target` | string | 无 | `action = "open"` 时必填：应用 ID/名称/别名，或启动方案 `profile:<key>`；不能使用 `category:` |
| `candidates` | string[] | `[]` | `filter_picker`/`pin_picker`/`block_warn` 使用的候选列表，支持应用 ID/名称/别名、`profile:<key>`、`category:<分类路径>` |

说明：

- `category:<名称>` 在运行时展开为该分类（含子分类）下所有未隐藏应用；分类下没有应用时不会产生候选。
- 静默直开目标解析时优先精确匹配应用 ID；若通过名称/别名匹配到多个应用会明确报「存在歧义」，不会随意取第一个。
- `open` 规则若命中但解析不到目标，会以错误形式反馈，不会悄悄换用其它规则。
- 仅**启用、无任何附加条件**（`when_profile`、`dir_paths`、`has_ancestor`、`when_process_running`、`zone_id_min`、`min_size`、`file_count`、`mime_prefix` 均为空/无）且**动作参数完整**（`open` 需目标，`filter_picker` / `pin_picker` 需至少一个非空候选，`block_warn` 无需目标）的文件规则，才会把扩展名自动接管为系统默认程序；规则变化后自动解绑并恢复原默认程序、旧 `OpenWithList` MRU 顺序与扩展名图标。带条件的规则不自动接管，这样未命中条件的文件仍回落到系统默认程序。接管期间扩展名会保留原文件类型图标，不会变成 Pylaios 应用图标。

## 5. 网址规则 `[[url_rules]]`

当第一个目标是 `http://` 或 `https://` 网址时，跳过文件上下文采集与目录级配置，直接按网址规则匹配。

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `name` | string | 必填 | 规则名称 |
| `enabled` | bool | `true` | 是否启用 |
| `host_glob` | string[] | `[]` | 主机名通配列表，支持 `*`、`?`，不区分大小写；仅匹配解析后的主机名，不匹配凭据、路径、查询串 |
| `strip_query_params` | string[] | `[]` | 需要从查询串移除的参数名通配符（如 `utm_*`、`spm`）；保留其余参数的原始编码与片段 `#...` |
| `action` | string | `open` | 同文件规则：`open` / `filter_picker` / `pin_picker` / `block_warn` |
| `target` | string | 无 | `action = "open"` 时的目标应用或启动方案 |
| `candidates` | string[] | `[]` | 选择器动作的候选列表 |

未命中任何网址规则时：若未触发强制选择器，会先尝试用系统默认浏览器打开 `http`/`https` 链接（默认命令指向 Pylaios 自身时跳过以防递归）；没有可用默认浏览器或唤起失败时才进入普通选择器（仍会进入兜底推荐）。

## 6. 项目级 `.openwith.toml`

在项目目录放置 `.openwith.toml`，可以为本项目覆盖全局规则，适合团队内共享“某种文件用哪种工具打开”的约定。

```toml
# 仅支持 rules 数组，字段与全局配置的 [[rules]] 完全一致
[[rules]]
name = "本项目 Rust 源码直开 VS Code"
ext = ["rs"]
action = "open"
target = "app:..."

[[rules]]
name = "本项目 Markdown 置顶编辑器"
ext = ["md"]
action = "pin_picker"
candidates = ["category:代码与文本"]
```

### 6.1 生效条件与安全约束

1. **查找方式**：从目标文件（或目录）所在位置逐级向上查找最近的 `.openwith.toml`，最多 32 层；只使用找到的第一份文件。
2. **显式信任**：必须执行 `pylaios trust <目录>` 或在管理后台「集成与设置 → 信任项目目录」登记，信任记录保存规范化目录路径与文件内容的 SHA-256。文件内容一旦变化，哈希不再匹配，配置会被忽略，需要重新信任。
3. **路径安全**：目录路径链或配置文件本身若为符号链接、junction 或其他 Windows 重解析点，会拒绝加载。
4. **体积限制**：配置文件最大 64 KiB。
5. **优先级**：受信任的目录级规则合并到全局 `rules` 最前面，因此优先于所有全局规则；未受信任或已变更时打印提示并继续使用全局规则。
6. **作用范围**：多选目标时目录级配置按主目标（第一个目标）查找。

## 7. 修改与验证

- 命令行修改：`pylaios theme <light|dark|system>`、`pylaios trust/untrust <dir>` 等。
- 管理后台修改：应用库、规则、启动方案与设置都会直接写回 `config.toml` 或 `state.db`，无需重启守护进程（主题/设置在下一次打开界面时读取，快捷键会被守护进程在线检测并重注册）。
- 规则是否有效可在管理后台「路由规则」页查看诊断结果（缺失目标、候选为空、被前置规则遮蔽、阈值格式错误等）。
- 修改配置后遇到启动异常，可先检查 `%APPDATA%\Pylaios\config.toml` 是否为合法 TOML，或查看命令行输出中的 `解析配置失败` 提示。
