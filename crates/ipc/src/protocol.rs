use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
    OpenTargets {
        files: Vec<String>,
        #[serde(default)]
        force_picker: bool,
        #[serde(default)]
        elevate: bool,
    },
    ShowConsole,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcResponse {
    Pong { pid: u32, version: String },
    Accepted { message: String },
    Error { message: String },
}
