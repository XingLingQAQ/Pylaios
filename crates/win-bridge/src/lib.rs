pub mod assoc;
pub mod autostart;
pub mod com_openwith;
pub mod installer;
pub mod progid;
pub mod selection;
pub mod single_instance;
pub mod system_open;
pub mod updater;

use thiserror::Error;

/// 将字符串编码为以 NUL 结尾的 UTF-16 缓冲区（供 Win32 / COM 宽字符 API 使用）。
#[cfg(windows)]
pub(crate) fn to_wide_null(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[derive(Debug, Error)]
pub enum BridgeError {
    #[cfg(not(windows))]
    #[error("Win32 桥接功能仅支持 Windows 平台")]
    UnsupportedPlatform,
    #[error("当前前台窗口不是资源管理器或未选中任何本地文件/文件夹")]
    NoExplorerSelection,
    #[error("无法唯一确定当前前台资源管理器的活动标签页（匹配到 {0} 个候选视图）")]
    AmbiguousExplorerTab(usize),
    #[error("无效的可执行文件路径（非有效 UTF-8 或包含引号/空字节）")]
    InvalidExePath,
    #[error("无效的 ProgId 标识或扩展名: {0}")]
    InvalidIdentifier(String),
    #[error("HKCU 注册表操作 `{key}` 失败 (Win32 错误码 {code})")]
    Registry { key: String, code: u32 },
    #[error("注册表操作失败（{operation}），且回滚快照失败（{rollback}）")]
    RollbackFailed { operation: String, rollback: String },
    #[error("注册表清理仅部分完成: {0}")]
    PartialCleanup(String),
    #[error("Win32/COM 调用 `{op}` 失败: {detail}")]
    Win32 { op: &'static str, detail: String },
}

pub use assoc::{
    WindowsExtRecommendations, normalize_windows_path_str, query_windows_ext_recommendations,
};
pub use autostart::{
    AutostartSnapshot, capture_autostart_snapshot, is_autostart_enabled,
    restore_autostart_snapshot, set_autostart_enabled,
};
pub use com_openwith::{
    COM_OPENWITH_CLSID_STR, build_com_local_server_command, disable_com_openwith_takeover,
    enable_com_openwith_takeover, is_com_openwith_enabled, launch_native_openwith,
    resolve_native_openwith_exe, run_com_embedding_server, upgrade_legacy_com_openwith_takeover,
};
pub use installer::{
    InstalledInfo, copy_exe_atomically, create_start_menu_shortcut, default_install_dir,
    detect_existing_installation, is_setup_binary_name, register_uninstall_entry,
    remove_start_menu_shortcut, schedule_self_delete_dir, start_menu_shortcut_path,
    terminate_pylaios_in_dir, unregister_uninstall_entry,
};
pub use progid::{
    ROUTER_PROGID, RouterExtSyncReport, build_progid_name, open_windows_default_apps_settings,
    register_portable_progid, sync_router_ext_associations, unregister_portable_progid,
};
pub use selection::capture_foreground_explorer_selection;
pub use single_instance::{SingleInstanceGuard, acquire_single_instance};
pub use system_open::{
    has_system_default_handler, has_system_default_url_handler, open_with_system_default,
};
pub use updater::{
    GITHUB_LATEST_RELEASE_API, UpdateApplyResult, UpdateInfo, check_latest_release,
    current_arch_tag, download_and_apply_update, is_newer_version, parse_semver, parse_sha256sums,
};
