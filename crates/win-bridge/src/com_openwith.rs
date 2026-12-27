use crate::BridgeError;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Windows 原生“打开方式” COM 类标识（`CLSID_OpenWithLauncher` / `OpenWith`）。
/// 仅在 `HKCU\Software\Classes\CLSID` 下覆盖，不触碰 `HKLM`、`System32` 或受 `UCPD.sys` 保护的键。
pub const COM_OPENWITH_CLSID_STR: &str = "{e44e9428-bdbc-4987-a099-40dc8fd255e7}";

#[cfg(windows)]
const HKCU_COM_OPENWITH_KEY: &str =
    r"Software\Classes\CLSID\{e44e9428-bdbc-4987-a099-40dc8fd255e7}";
#[cfg(windows)]
const HKCU_COM_LOCALSERVER32_KEY: &str =
    r"Software\Classes\CLSID\{e44e9428-bdbc-4987-a099-40dc8fd255e7}\LocalServer32";
#[cfg(windows)]
const HKCU_UNKNOWN_ROOT_KEY: &str = r"Software\Classes\Unknown";
#[cfg(windows)]
const HKCU_UNKNOWN_SHELL_KEY: &str = r"Software\Classes\Unknown\shell";
#[cfg(windows)]
const HKCU_UNKNOWN_OPENAS_KEY: &str = r"Software\Classes\Unknown\shell\openas";
#[cfg(windows)]
const HKCU_UNKNOWN_OPENAS_CMD_KEY: &str = r"Software\Classes\Unknown\shell\openas\command";
#[cfg(windows)]
const HKCU_UNKNOWN_OPEN_KEY: &str = r"Software\Classes\Unknown\shell\Open";
#[cfg(windows)]
const HKCU_UNKNOWN_OPEN_CMD_KEY: &str = r"Software\Classes\Unknown\shell\Open\command";
#[cfg(windows)]
const HKCU_UNKNOWN_SET_DEFAULT_KEY: &str = r"Software\Classes\Unknown\shell\OpenWithSetDefaultOn";
#[cfg(windows)]
const HKCU_UNKNOWN_SET_DEFAULT_CMD_KEY: &str =
    r"Software\Classes\Unknown\shell\OpenWithSetDefaultOn\command";
#[cfg(windows)]
const HKCU_UNKNOWN_INVOKE_DEFAULT_KEY: &str =
    r"Software\Classes\Unknown\shell\InvokeDefaultVerbInOtherProcess";
#[cfg(windows)]
const HKCU_UNKNOWN_INVOKE_DEFAULT_CMD_KEY: &str =
    r"Software\Classes\Unknown\shell\InvokeDefaultVerbInOtherProcess\command";
#[cfg(windows)]
const HKCU_UNKNOWN_VERB_CMD_KEYS: [&str; 4] = [
    HKCU_UNKNOWN_OPENAS_CMD_KEY,
    HKCU_UNKNOWN_OPEN_CMD_KEY,
    HKCU_UNKNOWN_SET_DEFAULT_CMD_KEY,
    HKCU_UNKNOWN_INVOKE_DEFAULT_CMD_KEY,
];

/// 构造 `HKCU\Software\Classes\Unknown\shell\<verb>\command` 默认命令行：`"<exe>" route "%1"`。
/// 在 Windows 11 24H2 上，系统 CLSID `{e44e9428-...}` 绑定了 HKLM AppID (`RunAs = Interactive User`)，
/// `DcomLaunch` 会忽略 HKCU CLSID 覆盖；通过在 HKCU 覆盖 `Unknown\shell\openas\command` 与 `Open\command`
/// 并将 `DelegateExecute` 置空以遮蔽 HKLM 的 `DelegateExecute`，可无需管理员权限直接接管未关联文件，
/// 并经过意图路由引擎（`route`）评估所有文件路由规则。
pub fn build_unknown_shell_command(exe_path: &Path) -> Result<String, BridgeError> {
    if !exe_path.is_absolute() {
        return Err(BridgeError::InvalidExePath);
    }
    let raw = exe_path.to_str().ok_or(BridgeError::InvalidExePath)?;
    if raw.is_empty() || raw.contains('"') || raw.contains('\0') {
        return Err(BridgeError::InvalidExePath);
    }
    Ok(format!("\"{raw}\" route \"%1\""))
}

/// 严格解析 `Unknown\shell\<verb>\command` 默认命令行：
/// 支持当前标准格式 `"<绝对路径>" route "%1"` 与旧版 `"<绝对路径>" pick "%1"`，
/// 返回 `(exe_path, is_current_route)` 以便检测升级与安全清理。
fn parse_unknown_shell_command_detailed(raw: &str) -> Option<(PathBuf, bool)> {
    let trimmed = raw.trim();
    let rest = trimmed.strip_prefix('"')?;
    let end_quote = rest.find('"')?;
    let exe_str = &rest[..end_quote];
    let after_quote = rest[end_quote + 1..].trim();
    let is_route = match after_quote {
        "route \"%1\"" => true,
        "pick \"%1\"" => false,
        _ => return None,
    };
    if exe_str.is_empty() {
        return None;
    }
    let exe = PathBuf::from(exe_str);
    if !exe.is_absolute() {
        return None;
    }
    Some((exe, is_route))
}

/// 严格解析 `Unknown\shell\<verb>\command` 默认命令行：`"<绝对路径>" route "%1"`（兼容旧版 `pick "%1"`）。
pub fn parse_unknown_shell_command(raw: &str) -> Option<PathBuf> {
    parse_unknown_shell_command_detailed(raw).map(|(exe, _)| exe)
}

fn is_pylaios_unknown_shell_command_mode(
    raw: &str,
    expected_exe: Option<&Path>,
    require_route: bool,
) -> bool {
    let Some((parsed_exe, is_route)) = parse_unknown_shell_command_detailed(raw) else {
        return false;
    };
    if require_route && !is_route {
        return false;
    }
    let is_pylaios_name = parsed_exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("pylaios.exe"));
    if !is_pylaios_name {
        return false;
    }
    if let Some(expected) = expected_exe {
        let lhs = std::fs::canonicalize(&parsed_exe).unwrap_or(parsed_exe);
        let rhs = std::fs::canonicalize(expected).unwrap_or_else(|_| expected.to_path_buf());
        return lhs
            .to_string_lossy()
            .eq_ignore_ascii_case(&rhs.to_string_lossy());
    }
    true
}

#[cfg(test)]
fn is_pylaios_unknown_shell_command(raw: &str, expected_exe: Option<&Path>) -> bool {
    is_pylaios_unknown_shell_command_mode(raw, expected_exe, false)
}

/// 严格解析 `LocalServer32` 命令行：
/// 允许标准格式 `"<绝对路径>"`（Windows COM 启动时会自动追加 `-Embedding`），
/// 同时兼容旧版本写入的 `"<绝对路径>" -Embedding` / `/Embedding`，拒绝任意多余参数或子串伪装。
pub fn parse_com_local_server_command(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    let rest = trimmed.strip_prefix('"')?;
    let end_quote = rest.find('"')?;
    let exe_str = &rest[..end_quote];
    let after_quote = rest[end_quote + 1..].trim();
    let valid_tail = after_quote.is_empty()
        || after_quote.eq_ignore_ascii_case("-Embedding")
        || after_quote.eq_ignore_ascii_case("/Embedding");
    if exe_str.is_empty() || !valid_tail {
        return None;
    }
    let exe = PathBuf::from(exe_str);
    if !exe.is_absolute() {
        return None;
    }
    Some(exe)
}

fn is_pylaios_local_server_command(raw: &str, expected_exe: Option<&Path>) -> bool {
    let Some(parsed_exe) = parse_com_local_server_command(raw) else {
        return false;
    };
    let is_pylaios_name = parsed_exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("pylaios.exe"));
    if !is_pylaios_name {
        return false;
    }
    if let Some(expected) = expected_exe {
        let lhs = std::fs::canonicalize(&parsed_exe).unwrap_or(parsed_exe);
        let rhs = std::fs::canonicalize(expected).unwrap_or_else(|_| expected.to_path_buf());
        return lhs
            .to_string_lossy()
            .eq_ignore_ascii_case(&rhs.to_string_lossy());
    }
    true
}

/// 构造 `LocalServer32` 注册表默认值：`"C:\Path\To\pylaios.exe"`。
/// 注意：Windows COM 激活 LocalServer32 时会自动追加 `-Embedding`，此处绝不能手动拼接，
/// 否则进程会收到重复的 `-Embedding -Embedding`。
pub fn build_com_local_server_command(exe_path: &Path) -> Result<String, BridgeError> {
    if !exe_path.is_absolute() {
        return Err(BridgeError::InvalidExePath);
    }
    let raw = exe_path.to_str().ok_or(BridgeError::InvalidExePath)?;
    if raw.is_empty() || raw.contains('"') || raw.contains('\0') {
        return Err(BridgeError::InvalidExePath);
    }
    Ok(format!("\"{raw}\""))
}

/// 定位系统自带的原生 `OpenWith.exe`（通过 Win32 `GetSystemDirectoryW` 获取真实 System32 目录，
/// 不依赖可被篡改的 `SystemRoot` 环境变量，用于绕开 COM 激活直接拉起系统原生对话框）。
pub fn resolve_native_openwith_exe() -> Result<PathBuf, BridgeError> {
    #[cfg(not(windows))]
    {
        Err(BridgeError::UnsupportedPlatform)
    }
    #[cfg(windows)]
    {
        win_impl::resolve_native_openwith_exe_win()
    }
}

/// 绕开 COM 接管，直接调用 Windows 原生 `OpenWith.exe` 打开单个目标文件。
pub fn launch_native_openwith(target: &Path) -> Result<(), BridgeError> {
    #[cfg(not(windows))]
    {
        let _ = target;
        Err(BridgeError::UnsupportedPlatform)
    }
    #[cfg(windows)]
    {
        let openwith = resolve_native_openwith_exe()?;
        std::process::Command::new(&openwith)
            .arg(target)
            .spawn()
            .map_err(|err| BridgeError::Win32 {
                op: "launch_native_openwith",
                detail: format!("启动 {} 失败: {err}", openwith.display()),
            })?;
        Ok(())
    }
}

/// 查询当前用户（HKCU）是否已开启 COM 级原生“打开方式”接管。
pub fn is_com_openwith_enabled() -> Result<bool, BridgeError> {
    #[cfg(not(windows))]
    {
        Err(BridgeError::UnsupportedPlatform)
    }
    #[cfg(windows)]
    {
        win_impl::is_com_openwith_enabled_win()
    }
}

/// 在当前用户（HKCU）注册 COM `LocalServer32` 覆盖以接管原生“打开方式”（无需管理员权限）。
/// 若检测到已有第三方程序写入的非 Pylaios `LocalServer32` 值，则拒绝覆盖以保护用户原有配置。
pub fn enable_com_openwith_takeover(exe_path: &Path) -> Result<(), BridgeError> {
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        Err(BridgeError::UnsupportedPlatform)
    }
    #[cfg(windows)]
    {
        let com_cmd = build_com_local_server_command(exe_path)?;
        let shell_cmd = build_unknown_shell_command(exe_path)?;
        win_impl::enable_com_openwith_takeover_win(&com_cmd, &shell_cmd)
    }
}

/// 若当前用户 HKCU 已注册旧版 Pylaios 未关联文件接管（使用 `pick "%1"`），自动无感升级为 `route "%1"`。
/// 未启用或属于第三方配置时不做任何修改并返回 `Ok(false)`。
pub fn upgrade_legacy_com_openwith_takeover(exe_path: &Path) -> Result<bool, BridgeError> {
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        Ok(false)
    }
    #[cfg(windows)]
    {
        let com_cmd = build_com_local_server_command(exe_path)?;
        let shell_cmd = build_unknown_shell_command(exe_path)?;
        win_impl::upgrade_legacy_com_openwith_takeover_win(&com_cmd, &shell_cmd)
    }
}

/// 一键移除 Pylaios 在 HKCU 下写入的 COM `LocalServer32` 覆盖，还原 Windows 原生“打开方式”（幂等）。
/// 若发现当前注册属于第三方程序，则拒绝删除；若 CLSID 键下存在其他无关子键或值，将保留该根键不破坏。
pub fn disable_com_openwith_takeover() -> Result<(), BridgeError> {
    #[cfg(not(windows))]
    {
        Err(BridgeError::UnsupportedPlatform)
    }
    #[cfg(windows)]
    {
        win_impl::disable_com_openwith_takeover_win()
    }
}

/// 以 `-Embedding` COM 本地服务端模式运行，接收系统通过 `IObjectWithSelection` + `IExecuteCommand`
/// 传递的文件列表，通过有界异步队列立即返回 Explorer COM RPC 并由独立线程转发给守护进程。
pub fn run_com_embedding_server<F>(idle_timeout: Duration, on_files: F) -> Result<usize, BridgeError>
where
    F: Fn(Vec<PathBuf>) + Send + Sync + 'static,
{
    #[cfg(not(windows))]
    {
        let _ = (idle_timeout, on_files);
        Err(BridgeError::UnsupportedPlatform)
    }
    #[cfg(windows)]
    {
        win_impl::run_com_embedding_server_win(idle_timeout, on_files)
    }
}

#[cfg(windows)]
mod win_impl {
    use super::{
        HKCU_COM_LOCALSERVER32_KEY, HKCU_COM_OPENWITH_KEY, HKCU_UNKNOWN_INVOKE_DEFAULT_CMD_KEY,
        HKCU_UNKNOWN_INVOKE_DEFAULT_KEY, HKCU_UNKNOWN_OPEN_CMD_KEY, HKCU_UNKNOWN_OPEN_KEY,
        HKCU_UNKNOWN_OPENAS_CMD_KEY, HKCU_UNKNOWN_OPENAS_KEY, HKCU_UNKNOWN_ROOT_KEY,
        HKCU_UNKNOWN_SET_DEFAULT_CMD_KEY, HKCU_UNKNOWN_SET_DEFAULT_KEY, HKCU_UNKNOWN_SHELL_KEY,
        HKCU_UNKNOWN_VERB_CMD_KEYS,
    };
    use crate::BridgeError;
    use crate::to_wide_null;
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{self, SyncSender, TrySendError};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{
        BOOL, CLASS_E_NOAGGREGATION, CloseHandle, E_FAIL, E_POINTER, ERROR_FILE_NOT_FOUND,
        ERROR_SUCCESS, HANDLE, POINT, S_OK, WAIT_OBJECT_0,
    };
    use windows::Win32::System::Com::{
        CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoInitializeEx, CoRegisterClassObject,
        CoRevokeClassObject, CoTaskMemFree, CoUninitialize, IClassFactory, IClassFactory_Impl,
        REGCLS_MULTIPLEUSE,
    };
    use windows::Win32::System::Ole::{IObjectWithSite, IObjectWithSite_Impl};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteValueW,
        RegOpenKeyExW, RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FLAGS};
    use windows::Win32::System::Threading::{CreateEventW, SetEvent};
    use windows::Win32::UI::Shell::{
        IExecuteCommand, IExecuteCommand_Impl, IObjectWithSelection, IObjectWithSelection_Impl,
        IShellItemArray, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
        TranslateMessage,
    };
    use windows::core::{GUID, Interface, PCWSTR, PWSTR, Result as WinResult, implement};

    const COM_OPENWITH_CLSID: GUID = GUID::from_u128(0xe44e9428_bdbc_4987_a099_40dc8fd255e7);
    const DISPATCH_QUEUE_CAPACITY: usize = 8;

    struct HkeyGuard(HKEY);
    impl Drop for HkeyGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    struct ComInitGuard;
    impl Drop for ComInitGuard {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }

    struct ClassObjectGuard(u32);
    impl Drop for ClassObjectGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CoRevokeClassObject(self.0);
            }
        }
    }

    struct EventHandleGuard(HANDLE);
    impl Drop for EventHandleGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    struct CoTaskMemGuard(PWSTR);
    impl Drop for CoTaskMemGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CoTaskMemFree(Some(self.0.0 as *const c_void));
                }
            }
        }
    }

    #[derive(Clone, Copy)]
    struct WakeEvent(isize);
    impl WakeEvent {
        fn signal(self) {
            unsafe {
                let _ = SetEvent(HANDLE(self.0 as *mut c_void));
            }
        }
    }

    pub(super) fn resolve_native_openwith_exe_win() -> Result<PathBuf, BridgeError> {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

        let required = unsafe { GetSystemDirectoryW(None) } as usize;
        if required == 0 {
            return Err(BridgeError::Win32 {
                op: "GetSystemDirectoryW",
                detail: "查询系统目录长度失败".to_string(),
            });
        }
        let mut buf = vec![0u16; required + 1];
        let written = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
        if written == 0 || written >= buf.len() {
            return Err(BridgeError::Win32 {
                op: "GetSystemDirectoryW",
                detail: format!("读取系统目录路径失败 (written={written})"),
            });
        }
        let sys_dir = PathBuf::from(OsString::from_wide(&buf[..written]));
        let candidate = sys_dir.join("OpenWith.exe");
        let meta = std::fs::symlink_metadata(&candidate).map_err(|err| BridgeError::Win32 {
            op: "resolve_native_openwith_exe",
            detail: format!("读取 {} 元数据失败: {err}", candidate.display()),
        })?;
        if !meta.is_file()
            || meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        {
            return Err(BridgeError::Win32 {
                op: "resolve_native_openwith_exe",
                detail: format!("目标不是有效常规系统文件或为重解析点: {}", candidate.display()),
            });
        }
        let real_sys = std::fs::canonicalize(&sys_dir).map_err(|err| BridgeError::Win32 {
            op: "resolve_native_openwith_exe",
            detail: format!("规范化系统目录失败: {err}"),
        })?;
        let real_candidate = std::fs::canonicalize(&candidate).map_err(|err| BridgeError::Win32 {
            op: "resolve_native_openwith_exe",
            detail: format!("规范化 OpenWith.exe 路径失败: {err}"),
        })?;
        if real_candidate.parent() != Some(real_sys.as_path()) {
            return Err(BridgeError::Win32 {
                op: "resolve_native_openwith_exe",
                detail: format!(
                    "OpenWith.exe 实体路径超出系统目录边界: {}",
                    real_candidate.display()
                ),
            });
        }
        Ok(real_candidate)
    }

    enum ExistingLocalServer {
        Absent,
        Pylaios,
        ThirdParty(String),
    }

    fn inspect_existing_local_server() -> Result<ExistingLocalServer, BridgeError> {
        let subkey_w = to_wide_null(HKCU_COM_LOCALSERVER32_KEY);
        let mut hkey = HKEY::default();
        let open_err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(ExistingLocalServer::Absent);
        }
        if open_err != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: HKCU_COM_LOCALSERVER32_KEY.to_string(),
                code: open_err.0,
            });
        }
        let _guard = HkeyGuard(hkey);

        let mut value_type = REG_VALUE_TYPE::default();
        let mut byte_len: u32 = 0;
        let q1 = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR::null(),
                None,
                Some(&mut value_type),
                None,
                Some(&mut byte_len),
            )
        };
        if q1 == ERROR_FILE_NOT_FOUND || byte_len == 0 {
            return Ok(ExistingLocalServer::Absent);
        }
        if q1 != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: HKCU_COM_LOCALSERVER32_KEY.to_string(),
                code: q1.0,
            });
        }

        let mut buf = vec![0u8; byte_len as usize];
        let q2 = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR::null(),
                None,
                Some(&mut value_type),
                Some(buf.as_mut_ptr()),
                Some(&mut byte_len),
            )
        };
        if q2 != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: HKCU_COM_LOCALSERVER32_KEY.to_string(),
                code: q2.0,
            });
        }

        if value_type != REG_SZ {
            return Ok(ExistingLocalServer::ThirdParty(format!(
                "<非 REG_SZ 类型: {}>",
                value_type.0
            )));
        }

        let u16_slice: Vec<u16> = buf[..(byte_len as usize)]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&ch| ch != 0)
            .collect();
        let raw_val = OsString::from_wide(&u16_slice)
            .to_string_lossy()
            .into_owned();
        if super::is_pylaios_local_server_command(&raw_val, None) {
            Ok(ExistingLocalServer::Pylaios)
        } else {
            Ok(ExistingLocalServer::ThirdParty(raw_val))
        }
    }

    fn notify_assoc_changed() {
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }

    fn read_reg_sz_value(key: &str, value_name: Option<&str>) -> Result<Option<Result<String, u32>>, BridgeError> {
        let subkey_w = to_wide_null(key);
        let mut hkey = HKEY::default();
        let open_err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if open_err != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: key.to_string(),
                code: open_err.0,
            });
        }
        let _guard = HkeyGuard(hkey);

        let val_name_w = value_name.map(to_wide_null);
        let val_name_ptr = match &val_name_w {
            Some(v) => PCWSTR(v.as_ptr()),
            None => PCWSTR::null(),
        };

        let mut value_type = REG_VALUE_TYPE::default();
        let mut byte_len: u32 = 0;
        let q1 = unsafe {
            RegQueryValueExW(
                hkey,
                val_name_ptr,
                None,
                Some(&mut value_type),
                None,
                Some(&mut byte_len),
            )
        };
        if q1 == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if q1 != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: key.to_string(),
                code: q1.0,
            });
        }
        if value_type != REG_SZ {
            return Ok(Some(Err(value_type.0)));
        }
        if byte_len == 0 {
            return Ok(Some(Ok(String::new())));
        }

        let mut buf = vec![0u8; byte_len as usize];
        let q2 = unsafe {
            RegQueryValueExW(
                hkey,
                val_name_ptr,
                None,
                Some(&mut value_type),
                Some(buf.as_mut_ptr()),
                Some(&mut byte_len),
            )
        };
        if q2 != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: key.to_string(),
                code: q2.0,
            });
        }
        let u16_slice: Vec<u16> = buf[..(byte_len as usize)]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&ch| ch != 0)
            .collect();
        Ok(Some(Ok(
            OsString::from_wide(&u16_slice).to_string_lossy().into_owned(),
        )))
    }

    fn write_reg_sz_value(key: &str, value_name: Option<&str>, val: &str) -> Result<(), BridgeError> {
        let subkey_w = to_wide_null(key);
        let mut hkey = HKEY::default();
        let create_err = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };
        if create_err != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: key.to_string(),
                code: create_err.0,
            });
        }
        let _guard = HkeyGuard(hkey);

        let val_name_w = value_name.map(to_wide_null);
        let val_name_ptr = match &val_name_w {
            Some(v) => PCWSTR(v.as_ptr()),
            None => PCWSTR::null(),
        };
        let val_w = to_wide_null(val);
        let bytes = unsafe {
            std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2)
        };
        let set_err = unsafe { RegSetValueExW(hkey, val_name_ptr, 0, REG_SZ, Some(bytes)) };
        if set_err != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: key.to_string(),
                code: set_err.0,
            });
        }
        Ok(())
    }

    fn delete_reg_value(key: &str, value_name: Option<&str>) -> Result<(), BridgeError> {
        let subkey_w = to_wide_null(key);
        let mut hkey = HKEY::default();
        let open_err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_err != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: key.to_string(),
                code: open_err.0,
            });
        }
        let _guard = HkeyGuard(hkey);

        let val_name_w = value_name.map(to_wide_null);
        let val_name_ptr = match &val_name_w {
            Some(v) => PCWSTR(v.as_ptr()),
            None => PCWSTR::null(),
        };
        let del_err = unsafe { RegDeleteValueW(hkey, val_name_ptr) };
        if del_err != ERROR_SUCCESS && del_err != ERROR_FILE_NOT_FOUND {
            return Err(BridgeError::Registry {
                key: key.to_string(),
                code: del_err.0,
            });
        }
        Ok(())
    }

    enum ExistingUnknownVerb {
        Absent,
        PylaiosFull,
        PylaiosPartial,
        ThirdParty(String),
    }

    fn inspect_existing_unknown_verb(cmd_key: &str) -> Result<ExistingUnknownVerb, BridgeError> {
        let def_val = read_reg_sz_value(cmd_key, None)?;
        let del_val = read_reg_sz_value(cmd_key, Some("DelegateExecute"))?;

        let (def_is_current, def_is_any_pylaios) = match &def_val {
            None => (false, false),
            Some(Ok(s)) if s.is_empty() => (false, false),
            Some(Ok(s)) if super::is_pylaios_unknown_shell_command_mode(s, None, true) => {
                (true, true)
            }
            Some(Ok(s)) if super::is_pylaios_unknown_shell_command_mode(s, None, false) => {
                (false, true)
            }
            Some(Ok(other)) => return Ok(ExistingUnknownVerb::ThirdParty(other.clone())),
            Some(Err(ty)) => {
                return Ok(ExistingUnknownVerb::ThirdParty(format!(
                    "<非 REG_SZ 类型: {ty}>"
                )));
            }
        };

        let del_is_empty_shadow = match &del_val {
            None => false,
            Some(Ok(s)) if s.is_empty() => true,
            Some(Ok(other)) => {
                return Ok(ExistingUnknownVerb::ThirdParty(format!(
                    "DelegateExecute={other}"
                )));
            }
            Some(Err(ty)) => {
                return Ok(ExistingUnknownVerb::ThirdParty(format!(
                    "DelegateExecute <非 REG_SZ 类型: {ty}>"
                )));
            }
        };

        match (def_is_current, def_is_any_pylaios, del_is_empty_shadow) {
            (true, _, true) => Ok(ExistingUnknownVerb::PylaiosFull),
            (false, false, false) => Ok(ExistingUnknownVerb::Absent),
            _ => Ok(ExistingUnknownVerb::PylaiosPartial),
        }
    }

    pub(super) fn upgrade_legacy_com_openwith_takeover_win(
        com_cmd: &str,
        shell_cmd: &str,
    ) -> Result<bool, BridgeError> {
        let mut any_pylaios = false;
        let mut any_legacy_partial = false;
        for key in HKCU_UNKNOWN_VERB_CMD_KEYS {
            match inspect_existing_unknown_verb(key)? {
                ExistingUnknownVerb::PylaiosFull => any_pylaios = true,
                ExistingUnknownVerb::PylaiosPartial => {
                    any_pylaios = true;
                    any_legacy_partial = true;
                }
                // 部分旧版可能只写入部分动词键：只要已有 Pylaios 接管迹且无第三方冲突，
                // 就补齐其余动词键；完全没有 Pylaios 痕迹时绝不自动开启接管。
                ExistingUnknownVerb::Absent => {}
                ExistingUnknownVerb::ThirdParty(_) => return Ok(false),
            }
        }
        if !any_pylaios || !any_legacy_partial {
            return Ok(false);
        }
        enable_com_openwith_takeover_win(com_cmd, shell_cmd)?;
        Ok(true)
    }

    pub(super) fn is_com_openwith_enabled_win() -> Result<bool, BridgeError> {
        // Windows 11 24H2 实际由 HKCU\Software\Classes\Unknown\shell\openas\command
        // （及 Open\command）+ 空 DelegateExecute 遮蔽生效；必须同时满足才视为已就绪。
        for key in HKCU_UNKNOWN_VERB_CMD_KEYS {
            if !matches!(
                inspect_existing_unknown_verb(key)?,
                ExistingUnknownVerb::PylaiosFull
            ) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn enable_com_openwith_takeover_win(
        com_cmd: &str,
        shell_cmd: &str,
    ) -> Result<(), BridgeError> {
        if let ExistingLocalServer::ThirdParty(other) = inspect_existing_local_server()? {
            return Err(BridgeError::Win32 {
                op: "enable_com_openwith_takeover",
                detail: format!(
                    "检测到当前用户已存在第三方 LocalServer32 注册 ({other})，为保护原有配置已拒绝覆盖"
                ),
            });
        }
        for key in HKCU_UNKNOWN_VERB_CMD_KEYS {
            if let ExistingUnknownVerb::ThirdParty(other) = inspect_existing_unknown_verb(key)? {
                return Err(BridgeError::Win32 {
                    op: "enable_com_openwith_takeover",
                    detail: format!(
                        "检测到当前用户已存在第三方 Unknown 接管注册 ({key}: {other})，为保护原有配置已拒绝覆盖"
                    ),
                });
            }
        }

        // 1. 写入 Unknown\shell\openas\command 和 Unknown\shell\Open\command，
        //    并将 DelegateExecute 置空以遮蔽 HKLM 的系统 DelegateExecute，在 Win11 24H2 直接生效。
        for key in HKCU_UNKNOWN_VERB_CMD_KEYS {
            write_reg_sz_value(key, None, shell_cmd)?;
            write_reg_sz_value(key, Some("DelegateExecute"), "")?;
        }

        // 2. 同步保留 HKCU CLSID LocalServer32 覆盖以兼容非 AppID 激活路径。
        write_reg_sz_value(HKCU_COM_LOCALSERVER32_KEY, None, com_cmd)?;

        notify_assoc_changed();
        Ok(())
    }

    /// 仅当注册表键同时满足“0 个子键且 0 个值”时才删除该键；
    /// 避免 Win32 `RegDeleteKeyW` 在存在残留默认值/其他值时把原键值一并抹除。
    fn delete_key_only_if_completely_empty(key: &str) -> Result<(), BridgeError> {
        let key_w = to_wide_null(key);
        let mut hkey = HKEY::default();
        let open_err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(key_w.as_ptr()),
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_err != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: key.to_string(),
                code: open_err.0,
            });
        }
        let mut subkey_count: u32 = 0;
        let mut value_count: u32 = 0;
        let info_err = unsafe {
            RegQueryInfoKeyW(
                hkey,
                PWSTR::null(),
                None,
                None,
                Some(&mut subkey_count),
                None,
                None,
                Some(&mut value_count),
                None,
                None,
                None,
                None,
            )
        };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if info_err != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: key.to_string(),
                code: info_err.0,
            });
        }
        if subkey_count > 0 || value_count > 0 {
            return Ok(());
        }
        let del_err = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(key_w.as_ptr())) };
        if del_err != ERROR_SUCCESS && del_err != ERROR_FILE_NOT_FOUND {
            return Err(BridgeError::Registry {
                key: key.to_string(),
                code: del_err.0,
            });
        }
        Ok(())
    }

    pub(super) fn disable_com_openwith_takeover_win() -> Result<(), BridgeError> {
        // 先检查所有目标键，确保绝不误删第三方配置
        let com_state = inspect_existing_local_server()?;
        if let ExistingLocalServer::ThirdParty(other) = com_state {
            return Err(BridgeError::Win32 {
                op: "disable_com_openwith_takeover",
                detail: format!(
                    "当前 HKCU LocalServer32 属于第三方程序 ({other})，拒绝删除非 Pylaios 注册"
                ),
            });
        }
        let mut verb_states = Vec::with_capacity(HKCU_UNKNOWN_VERB_CMD_KEYS.len());
        for key in HKCU_UNKNOWN_VERB_CMD_KEYS {
            let st = inspect_existing_unknown_verb(key)?;
            if let ExistingUnknownVerb::ThirdParty(other) = st {
                return Err(BridgeError::Win32 {
                    op: "disable_com_openwith_takeover",
                    detail: format!(
                        "当前 HKCU Unknown 接管键 ({key}) 属于第三方程序 ({other})，拒绝删除非 Pylaios 注册"
                    ),
                });
            }
            verb_states.push((key, st));
        }

        // 1. 清理 Unknown\shell\openas\command 与 Open\command 中 Pylaios 写入的值，再按叶到根清理空键
        for (key, st) in verb_states {
            if !matches!(st, ExistingUnknownVerb::Absent) {
                delete_reg_value(key, None)?;
                delete_reg_value(key, Some("DelegateExecute"))?;
            }
        }
        delete_key_only_if_completely_empty(HKCU_UNKNOWN_OPENAS_CMD_KEY)?;
        delete_key_only_if_completely_empty(HKCU_UNKNOWN_OPENAS_KEY)?;
        delete_key_only_if_completely_empty(HKCU_UNKNOWN_OPEN_CMD_KEY)?;
        delete_key_only_if_completely_empty(HKCU_UNKNOWN_OPEN_KEY)?;
        delete_key_only_if_completely_empty(HKCU_UNKNOWN_SET_DEFAULT_CMD_KEY)?;
        delete_key_only_if_completely_empty(HKCU_UNKNOWN_SET_DEFAULT_KEY)?;
        delete_key_only_if_completely_empty(HKCU_UNKNOWN_INVOKE_DEFAULT_CMD_KEY)?;
        delete_key_only_if_completely_empty(HKCU_UNKNOWN_INVOKE_DEFAULT_KEY)?;
        delete_key_only_if_completely_empty(HKCU_UNKNOWN_SHELL_KEY)?;
        delete_key_only_if_completely_empty(HKCU_UNKNOWN_ROOT_KEY)?;

        // 2. 清理 HKCU CLSID LocalServer32
        if matches!(com_state, ExistingLocalServer::Pylaios) {
            delete_reg_value(HKCU_COM_LOCALSERVER32_KEY, None)?;
            delete_key_only_if_completely_empty(HKCU_COM_LOCALSERVER32_KEY)?;
            delete_key_only_if_completely_empty(HKCU_COM_OPENWITH_KEY)?;
        }

        notify_assoc_changed();
        Ok(())
    }

    #[implement(IExecuteCommand, IObjectWithSelection, IObjectWithSite)]
    struct OpenWithComHandler {
        selection: Mutex<Vec<PathBuf>>,
        raw_selection: Mutex<Option<IShellItemArray>>,
        site: Mutex<Option<windows::core::IUnknown>>,
        dispatch_tx: SyncSender<Vec<PathBuf>>,
        dispatched_count: Arc<AtomicUsize>,
        wake: WakeEvent,
    }

    impl IObjectWithSite_Impl for OpenWithComHandler_Impl {
        fn SetSite(&self, punksite: Option<&windows::core::IUnknown>) -> WinResult<()> {
            let mut guard = self.site.lock().map_err(|_| E_FAIL)?;
            *guard = punksite.cloned();
            Ok(())
        }

        fn GetSite(&self, riid: *const GUID, ppvsite: *mut *mut c_void) -> WinResult<()> {
            if ppvsite.is_null() || riid.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe {
                *ppvsite = std::ptr::null_mut();
            }
            let guard = self.site.lock().map_err(|_| E_FAIL)?;
            let Some(site) = guard.as_ref() else {
                return Err(E_FAIL.into());
            };
            let hr = unsafe { site.query(riid, ppvsite) };
            if hr == S_OK { Ok(()) } else { Err(hr.into()) }
        }
    }

    impl IObjectWithSelection_Impl for OpenWithComHandler_Impl {
        fn SetSelection(&self, psia: Option<&IShellItemArray>) -> WinResult<()> {
            let mut paths = Vec::new();
            if let Some(arr) = psia {
                let count = unsafe { arr.GetCount()? };
                for idx in 0..count {
                    let item = unsafe { arr.GetItemAt(idx)? };
                    // 仅跳过纯虚拟 Shell 项；所有真实文件系统项（SFGAO_FILESYSTEM）必须无损解析成功
                    let attrs = unsafe { item.GetAttributes(SFGAO_FILESYSTEM)? };
                    if (attrs & SFGAO_FILESYSTEM) == SFGAO_FLAGS(0) {
                        continue;
                    }
                    let raw_pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH)? };
                    let _pwstr_guard = CoTaskMemGuard(raw_pwstr);
                    if raw_pwstr.is_null() {
                        return Err(E_FAIL.into());
                    }
                    let wide = unsafe { raw_pwstr.as_wide() };
                    if wide.is_empty() {
                        return Err(E_FAIL.into());
                    }
                    paths.push(PathBuf::from(OsString::from_wide(wide)));
                }
            }
            {
                let mut raw_guard = self.raw_selection.lock().map_err(|_| E_FAIL)?;
                *raw_guard = psia.cloned();
            }
            let mut guard = self.selection.lock().map_err(|_| E_FAIL)?;
            *guard = paths;
            Ok(())
        }

        fn GetSelection(&self, riid: *const GUID, ppv: *mut *mut c_void) -> WinResult<()> {
            if ppv.is_null() || riid.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe {
                *ppv = std::ptr::null_mut();
            }
            let guard = self.raw_selection.lock().map_err(|_| E_FAIL)?;
            let Some(arr) = guard.as_ref() else {
                return Err(E_FAIL.into());
            };
            let hr = unsafe { arr.query(riid, ppv) };
            if hr == S_OK { Ok(()) } else { Err(hr.into()) }
        }
    }

    impl IExecuteCommand_Impl for OpenWithComHandler_Impl {
        fn SetKeyState(&self, _grfkeystate: u32) -> WinResult<()> {
            Ok(())
        }
        fn SetParameters(&self, _pszparameters: &PCWSTR) -> WinResult<()> {
            Ok(())
        }
        fn SetPosition(&self, _pt: &POINT) -> WinResult<()> {
            Ok(())
        }
        fn SetShowWindow(&self, _nshow: i32) -> WinResult<()> {
            Ok(())
        }
        fn SetNoShowUI(&self, _fnoshowui: BOOL) -> WinResult<()> {
            Ok(())
        }
        fn SetDirectory(&self, _pszdirectory: &PCWSTR) -> WinResult<()> {
            Ok(())
        }
        fn Execute(&self) -> WinResult<()> {
            let files = {
                let mut guard = self.selection.lock().map_err(|_| E_FAIL)?;
                std::mem::take(&mut *guard)
            };
            if files.is_empty() {
                return Err(E_FAIL.into());
            }
            // 非阻塞入队，确保 Explorer COM RPC 毫秒级返回 S_OK，由独立工作线程完成 IPC/子进程派发
            match self.dispatch_tx.try_send(files) {
                Ok(()) => {
                    self.dispatched_count.fetch_add(1, Ordering::AcqRel);
                    self.wake.signal();
                    Ok(())
                }
                Err(TrySendError::Full(_)) => Err(E_FAIL.into()),
                Err(TrySendError::Disconnected(_)) => Err(E_FAIL.into()),
            }
        }
    }

    #[implement(IClassFactory)]
    struct OpenWithClassFactory {
        dispatch_tx: SyncSender<Vec<PathBuf>>,
        dispatched_count: Arc<AtomicUsize>,
        server_lock_count: Arc<AtomicUsize>,
        wake: WakeEvent,
    }

    impl IClassFactory_Impl for OpenWithClassFactory_Impl {
        fn CreateInstance(
            &self,
            punkouter: Option<&windows::core::IUnknown>,
            riid: *const GUID,
            ppvobject: *mut *mut c_void,
        ) -> WinResult<()> {
            if ppvobject.is_null() || riid.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe {
                *ppvobject = std::ptr::null_mut();
            }
            if punkouter.is_some() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }

            let handler = OpenWithComHandler {
                selection: Mutex::new(Vec::new()),
                raw_selection: Mutex::new(None),
                site: Mutex::new(None),
                dispatch_tx: self.dispatch_tx.clone(),
                dispatched_count: Arc::clone(&self.dispatched_count),
                wake: self.wake,
            };
            let unknown: windows::core::IUnknown = handler.into();
            let hr = unsafe { unknown.query(riid, ppvobject) };
            if hr == S_OK { Ok(()) } else { Err(hr.into()) }
        }

        fn LockServer(&self, flock: BOOL) -> WinResult<()> {
            if flock.as_bool() {
                self.server_lock_count.fetch_add(1, Ordering::AcqRel);
            } else {
                let mut cur = self.server_lock_count.load(Ordering::Acquire);
                while cur > 0 {
                    match self.server_lock_count.compare_exchange_weak(
                        cur,
                        cur - 1,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    ) {
                        Ok(_) => break,
                        Err(actual) => cur = actual,
                    }
                }
                self.wake.signal();
            }
            Ok(())
        }
    }

    pub(super) fn run_com_embedding_server_win<F>(
        idle_timeout: Duration,
        on_files: F,
    ) -> Result<usize, BridgeError>
    where
        F: Fn(Vec<PathBuf>) + Send + Sync + 'static,
    {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(|e| BridgeError::Win32 {
                    op: "CoInitializeEx",
                    detail: e.to_string(),
                })?;
        }
        let _com_guard = ComInitGuard;

        let event_handle = unsafe {
            CreateEventW(None, true, false, PCWSTR::null()).map_err(|e| BridgeError::Win32 {
                op: "CreateEventW",
                detail: e.to_string(),
            })?
        };
        let _event_guard = EventHandleGuard(event_handle);
        let wake = WakeEvent(event_handle.0 as isize);

        // 独立工作线程异步执行 IPC 转发或回退拉起，绝不阻塞 STA COM 消息循环与 Explorer 调用
        let (dispatch_tx, dispatch_rx) = mpsc::sync_channel::<Vec<PathBuf>>(DISPATCH_QUEUE_CAPACITY);
        let worker_stop = Arc::new(AtomicBool::new(false));
        let worker_stop_thread = Arc::clone(&worker_stop);
        let worker = std::thread::spawn(move || {
            loop {
                if worker_stop_thread.load(Ordering::Acquire) {
                    // 停止后先排空已入队任务再退出，不依赖所有 sender 被释放。
                    while let Ok(files) = dispatch_rx.try_recv() {
                        on_files(files);
                    }
                    break;
                }
                match dispatch_rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(files) => on_files(files),
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        let dispatched_count = Arc::new(AtomicUsize::new(0));
        let server_lock_count = Arc::new(AtomicUsize::new(0));
        let factory = OpenWithClassFactory {
            dispatch_tx,
            dispatched_count: Arc::clone(&dispatched_count),
            server_lock_count: Arc::clone(&server_lock_count),
            wake,
        };
        let factory_unk: windows::core::IUnknown = factory.into();

        let cookie = unsafe {
            CoRegisterClassObject(
                &COM_OPENWITH_CLSID,
                &factory_unk,
                CLSCTX_LOCAL_SERVER,
                REGCLS_MULTIPLEUSE,
            )
            .map_err(|e| BridgeError::Win32 {
                op: "CoRegisterClassObject",
                detail: e.to_string(),
            })?
        };
        let reg_guard = ClassObjectGuard(cookie);

        let timeout = idle_timeout.max(Duration::from_secs(1));
        let mut deadline = Instant::now() + timeout;
        let handles = [event_handle];
        let mut msg = MSG::default();

        loop {
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() } {
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            let locks = server_lock_count.load(Ordering::Acquire);
            if dispatched_count.load(Ordering::Acquire) > 0 && locks == 0 {
                // 短暂排空剩余 COM RPC 应答消息，确保调用方（Explorer）收到 S_OK 后再退出
                let drain_until = Instant::now() + Duration::from_millis(200);
                while Instant::now() < drain_until {
                    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() } {
                        unsafe {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                break;
            }

            if locks > 0 {
                // 客户端仍持有 LockServer(TRUE) 时顺延空闲超时，不提前退出
                deadline = Instant::now() + timeout;
            }

            let now = Instant::now();
            if now >= deadline && locks == 0 {
                break;
            }
            let remaining_ms = deadline
                .saturating_duration_since(now)
                .as_millis()
                .clamp(50, 500) as u32;
            let wait_res = unsafe {
                MsgWaitForMultipleObjects(Some(&handles), false, remaining_ms, QS_ALLINPUT)
            };
            if wait_res == WAIT_OBJECT_0 {
                continue;
            }
        }

        // 先注销类工厂并释放其持有的 dispatch_tx，再通知工作线程排空队列后退出
        drop(reg_guard);
        drop(factory_unk);
        worker_stop.store(true, Ordering::Release);
        if let Err(payload) = worker.join() {
            eprintln!("[Pylaios COM] 派发工作线程异常 panic: {payload:?}");
        }

        Ok(dispatched_count.load(Ordering::Acquire))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_com_local_server_command_and_rejects_bad_paths() {
        let cmd =
            build_com_local_server_command(Path::new(r"C:\Program Files\Pylaios\pylaios.exe"))
                .unwrap();
        assert_eq!(cmd, r#""C:\Program Files\Pylaios\pylaios.exe""#);

        assert!(build_com_local_server_command(Path::new("relative\\pylaios.exe")).is_err());
        assert!(build_com_local_server_command(Path::new("C:\\bad\"path\\pylaios.exe")).is_err());

        assert!(is_pylaios_local_server_command(&cmd, None));
        assert!(is_pylaios_local_server_command(
            r#""C:\Program Files\Pylaios\pylaios.exe" -Embedding"#,
            None
        ));
        assert!(!is_pylaios_local_server_command(
            r#""C:\OtherApp\launcher.exe" "pylaios.exe" -Embedding"#,
            None
        ));
        assert!(!is_pylaios_local_server_command(
            r#""C:\Program Files\Pylaios\pylaios.exe" -Embedding --extra"#,
            None
        ));
    }

    #[test]
    fn builds_valid_unknown_shell_command_and_rejects_bad_inputs() {
        let cmd =
            build_unknown_shell_command(Path::new(r"C:\Program Files\Pylaios\pylaios.exe"))
                .unwrap();
        assert_eq!(cmd, r#""C:\Program Files\Pylaios\pylaios.exe" route "%1""#);
        assert!(is_pylaios_unknown_shell_command(&cmd, None));
        assert!(is_pylaios_unknown_shell_command_mode(&cmd, None, true));
        // 兼容识别旧版 pick 命令以便无感升级与卸载，但 require_route 严格返回 false
        let legacy = r#""C:\Program Files\Pylaios\pylaios.exe" pick "%1""#;
        assert!(is_pylaios_unknown_shell_command(legacy, None));
        assert!(!is_pylaios_unknown_shell_command_mode(legacy, None, true));
        assert!(!is_pylaios_unknown_shell_command(
            r#""C:\OtherApp\tool.exe" route "%1""#,
            None
        ));
        assert!(!is_pylaios_unknown_shell_command(
            r#""C:\Program Files\Pylaios\pylaios.exe" route "%1" --extra"#,
            None
        ));
        assert!(build_unknown_shell_command(Path::new("relative\\pylaios.exe")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn resolves_windows_native_openwith_binary() {
        let exe = resolve_native_openwith_exe().unwrap();
        assert!(exe.is_file());
        assert!(
            exe.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("OpenWith.exe"))
        );
    }
}
