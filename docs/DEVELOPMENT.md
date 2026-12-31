# 开发指南

本文说明 Pylaios 的开发环境、构建与测试命令、目录约定，以及代码与文档规范。

## 1. 环境准备

- **操作系统**：Windows 10 2004（19041）+ / Windows 11 x64（`win-bridge`、`shell-ext` 与大部分行为依赖 Win32 API）
- **Rust**：稳定版工具链（Workspace 使用 Edition 2024）
- **桌面界面**：GPUI 及其组件由 Cargo 管理，原生窗口使用 Direct3D 11。
- **C/C++ 构建工具**：MSVC Build Tools（`rusqlite` 使用 bundled SQLite 需要可用的链接器）
- **可选工具**：Windows SDK（仅 `scripts/register-shell-ext.ps1` 打包/签名 Sparse MSIX 时需要 `MakeAppx.exe` 与 `SignTool.exe`）

验证工具链：

```powershell
rustc --version
cargo --version
```

## 2. 常用命令

```powershell
# 全工作区编译检查（含所有 target 与测试）
cargo check --workspace --all-targets

# 运行全部单元测试
cargo test --workspace

# 构建 Release 产物（target\release\pylaios.exe 与 pylaios_shell_ext.dll）
cargo build --release --workspace

# 仅检查单个 crate
cargo check -p pylaios-core
cargo test -p pylaios-router
```

> 提交前请确认 `cargo check --workspace --all-targets` 无警告、`cargo test --workspace` 全部通过。

### 打包与注册现代右键扩展

```powershell
# 构建、打包、签名并注册到当前用户
.\scripts\register-shell-ext.ps1
# 跳过构建使用已有 Release 产物
.\scripts\register-shell-ext.ps1 -SkipBuild
# 卸载
.\scripts\unregister-shell-ext.ps1
```

## 3. 目录与 crate 职责

| 路径 | 职责 | 修改注意 |
| --- | --- | --- |
| `crates/core` | 领域模型、默认配置、TOML 校验与无损编辑、模板渲染、分类与快捷键解析 | 不依赖 UI 与 Win32；所有平台共用逻辑优先放这里 |
| `crates/discovery` | 应用来源扫描、去重、模糊搜索、图标提取、SQLite 存储与迁移、目录监听 | 修改表结构需同步升级 `PRAGMA user_version` 与迁移代码 |
| `crates/router` | 上下文富化、文件/网址规则求值、`.openwith.toml` 解析校验、规则诊断 | 匹配语义变化需同步更新测试与 `docs/CONFIGURATION.md` |
| `crates/executor` | 启动计划、占位符渲染、多文件策略、普通/提权启动 | 提权走 `ShellExecuteW`，不得静默忽略环境变量限制 |
| `crates/ipc` | Named Pipe 协议与帧编解码 | 协议字段变更保持向后兼容（`#[serde(default)]`） |
| `crates/win-bridge` | HKCU 注册表集成、COM 打开方式、资源管理器选区、单实例 | 所有注册表写入必须可回滚，禁止写 `HKLM` |
| `crates/ui` | 窗口宿主、内嵌界面资源与安装进度桥接 | 业务逻辑尽量下沉到 crate/daemon，UI 只负责展示与转发动作 |
| `bins/daemon` | CLI 入口、守护进程、路由调度、管理后台/Picker 宿主动作实现 | `pylaios.exe` 单一入口的装配层 |
| `extensions/shell-ext` | Windows 11 `IExplorerCommand` 右键扩展 | 通过 Named Pipe 转发，失败时回退启动 `pylaios.exe route` |

依赖方向：`daemon` → 各 crate；`ui` → `core` / `discovery`；其他依赖以各 crate 的 `Cargo.toml` 为准。不要在底层 crate 中反向引用 UI 或 daemon。

## 4. 代码规范

### 4.1 通用

- 使用 `rustfmt` 默认排版（不提交未格式化的代码）。
- 错误类型使用 `thiserror`，面向用户的错误信息使用清晰的中文，并尽量携带上下文（路径、字段名、规则名、Win32 错误码）。
- 不静默吞掉错误：涉及文件读写、注册表、进程枚举的失败，要么返回错误，要么明确降级并向日志/标准错误输出警告。
- 不引入网络依赖或在运行时下载资源；所有功能应可离线工作。
- 不在 `unwrap()` / `expect()` 中处理可预期的外部输入（配置文件、注册表值、路径、用户输入）；仅在测试或逻辑不变量处使用。

### 4.2 耦合与分层

- **单一职责**：一个函数只做一件事；超过约 60 行或嵌套层级过深时应拆分。
- **避免重复基础设施**：同一解析/校验/写盘逻辑不要在多处复制。例如：
  - 快捷键校验统一使用 `pylaios_core::validate_hotkey`；
  - 体积阈值解析统一使用 `pylaios_core::parse_size_threshold`；
  - 配置修改统一走 `pylaios_core::config` 的加锁原语与 `toml_edit` 辅助函数；
  - 扫描器/注册表错误处理遵循“根失败报错、子项失败降级并标记 incomplete”的策略。
- **UI 不做业务**：管理后台与选择器通过 `Desktop` 接口调用 Rust 后端，界面层不直接写注册表或数据库。
- **配置写回保留注释**：对 `config.toml` 的修改优先使用 `toml_edit` 原位编辑；新增字段时保持与默认值兼容（`#[serde(default)]`）。

### 4.3 注释规范

- 源码注释以**中文**为主，标识符、API 名称、命令与错误码保持英文原样。
- **公共 API**（`pub fn` / `pub struct` / `pub enum` / 配置字段）应使用 `///` 文档注释说明用途、关键约束与失败条件。
- **解释“为什么”而不是复述代码**：记录不明显的约束、Win32/Windows 行为坑、并发/回滚顺序、安全边界；不要写 `// 设置变量 x` 这类无信息注释。
- **注释必须与实现同步**：修改行为时同步更新注释；禁止保留与当前实现相反或已过时的描述（例如旧框架名、已删除字段、旧路径）。
- **TODO/FIXME** 需说明触发条件或后续动作，避免无主 TODO。
- 面向用户的提示文案统一使用中文标点；路径和命令示例使用代码格式。

### 4.4 测试规范

- 新增/修复逻辑时优先补充可离线运行的单元测试，覆盖正常路径与边界/失败路径（非法输入、权限/IO 错误、空目标、配置缺失等）。
- 涉及 Win32 的测试放在对应 crate 的 `#[cfg(windows)]` 下，避免依赖真实用户环境或修改真实注册表（优先测试纯函数与命令行构造逻辑）。
- 涉及临时文件/目录的测试需使用唯一名称并在结束时清理。
- 路由规则、诊断、配置无损编辑、模板渲染、数据库迁移与回滚逻辑属于高风险区域，修改时必须补测试。

### 4.5 注册表与安全约束

- 仅允许写 `HKCU`；禁止修改 `HKLM`、`System32` 或系统保护键。
- 新增注册表写入时必须：
  1. 写入前记录原值/存在性快照；
  2. 失败时按逆序回滚；
  3. 检测并尊重第三方已有配置；
  4. 提供对应的卸载或恢复路径。
- 读取不受信任路径（项目级 `.openwith.toml` 等）时校验重解析点/符号链接与大小上限。
- 不得通过 `unwrap` 或忽略错误让安全校验失效。

## 5. 文档规范

### 5.1 文档结构

| 文件 | 职责 |
| --- | --- |
| `README.md` | 项目概览、特性、快速开始、命令速查、数据位置、文档导航、许可证 |
| `docs/ARCHITECTURE.md` | 架构、进程模型、模块职责、数据流、安全边界 |
| `docs/CONFIGURATION.md` | `config.toml` 与 `.openwith.toml` 字段参考及示例 |
| `docs/CLI.md` | 全部命令行子命令、参数与示例 |
| `docs/USAGE.md` | 日常使用、管理后台、系统集成与故障排查 |
| `docs/DEVELOPMENT.md` | 开发、测试、代码与文档规范 |
| `DESIGN.md` | 历史设计文档，已归档并指向 `docs/ARCHITECTURE.md` |

### 5.2 编写约定

- 全部面向用户文档使用简体中文；命令、配置键、路径与错误码使用反引号包裹。
- 标题层级清晰：每篇文档一个 `#` 标题，主要章节使用 `##`，子章节使用 `###`；不要跳级。
- 表格用于字段/命令/开关对照，列表用于并列要点或步骤；避免大段重复叙述。
- 新增配置字段、子命令或系统集成行为时，必须同步更新对应文档（`CONFIGURATION.md`、`CLI.md`、`USAGE.md`、`ARCHITECTURE.md` 中受影响的部分）以及 `README.md` 的特性/命令表（如适用）。
- 文档中的示例配置应保持为有效 TOML，示例路径使用易懂的占位名。
- 禁止在文档中保留已不存在的框架、二进制名、脚本产物或未实现的功能描述。

### 5.3 审查报告命名

根目录的历史审查报告按 `CODE_REVIEW_<YYYY-MM-DD>.md`、`BUG_REVIEW_<YYYY-MM-DD>.md` 命名归档，不作为用户文档入口；新的使用/架构说明应放入 `docs/`。