use serde::{Deserialize, Serialize};

/// 通过当前用户 Named Pipe 发送的 IPC 请求（JSON 长度前缀帧）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcRequest {
    /// 探测服务是否存活，返回 [`IpcResponse::Pong`]。
    Ping,
    /// 请守护进程按当前规则路由并打开目标文件列表。
    OpenTargets {
        /// 目标文件路径或 `http(s)` 网址。
        files: Vec<String>,
        /// 是否强制弹出选择器（跳过静默直开）。
        #[serde(default)]
        force_picker: bool,
        /// 是否以管理员身份（UAC）启动。
        #[serde(default)]
        elevate: bool,
    },
    /// 发送到选择器宿主管道：弹出（或原位刷新）选择器。
    ShowPicker {
        /// 目标文件路径；为空表示无目标预览/快速启动模式。
        files: Vec<String>,
        /// 是否默认提权启动。
        #[serde(default)]
        elevate: bool,
        /// 选择器顶部展示的规则/安全提示文案。
        #[serde(default)]
        rule_banner: Option<String>,
        /// 仅展示这些候选（应用 ID/名称、`profile:`、`category:`）。
        #[serde(default)]
        filter_candidates: Vec<String>,
        /// 置顶展示这些候选。
        #[serde(default)]
        pin_candidates: Vec<String>,
    },
    /// 请守护进程打开管理后台窗口。
    ShowConsole,
    /// 请服务优雅退出。
    Shutdown,
}

/// 对 [`IpcRequest`] 的响应。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcResponse {
    /// 对 `Ping` 的响应。
    Pong {
        /// 服务进程 PID。
        pid: u32,
        /// 服务版本号。
        version: String,
    },
    /// 请求已接受/已提交后台处理。
    Accepted {
        /// 面向调用方的结果说明。
        message: String,
    },
    /// 请求失败及中文错误原因。
    Error {
        /// 面向调用方的错误说明。
        message: String,
    },
}
