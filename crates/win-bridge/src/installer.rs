use crate::BridgeError;
use std::path::{Path, PathBuf};

#[cfg(windows)]
const UNINSTALL_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Pylaios";
const SHORTCUT_FILE_NAME: &str = "Pylaios.lnk";

/// 已安装实例的元数据快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledInfo {
    pub install_dir: PathBuf,
    pub exe_path: PathBuf,
    pub version: Option<String>,
}

/// 判断当前进程文件名是否为独立分发安装器命名（例如 `Pylaios-Setup.exe`、`pylaios-v0.1.0-x64-setup.exe`）。
pub fn is_setup_binary_name(exe_path: &Path) -> bool {
    exe_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| {
            let lower = s.to_ascii_lowercase();
            lower.starts_with("pylaios-setup")
                || lower.starts_with("pylaios_setup")
                || (lower.starts_with("pylaios")
                    && (lower.ends_with("-setup") || lower.ends_with("_setup")))
        })
        .unwrap_or(false)
}

/// 计算默认零 UAC 安装目录：`%LOCALAPPDATA%\Programs\Pylaios`。
pub fn default_install_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA")
        && !local.trim().is_empty()
    {
        return PathBuf::from(local).join("Programs").join("Pylaios");
    }
    if let Ok(profile) = std::env::var("USERPROFILE")
        && !profile.trim().is_empty()
    {
        return PathBuf::from(profile)
            .join("AppData")
            .join("Local")
            .join("Programs")
            .join("Pylaios");
    }
    PathBuf::from(r"C:\Users\Public\Pylaios")
}

/// 计算开始菜单快捷方式路径：`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Pylaios.lnk`。
pub fn start_menu_shortcut_path() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    if appdata.trim().is_empty() {
        return None;
    }
    Some(
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join(SHORTCUT_FILE_NAME),
    )
}

/// 检测当前用户是否已安装 Pylaios（优先读取 HKCU Uninstall 项，其次回退默认安装目录）。
#[cfg(windows)]
pub fn detect_existing_installation() -> Option<InstalledInfo> {
    if let Some(install_loc) = read_uninstall_sz("InstallLocation") {
        let dir = PathBuf::from(install_loc.trim());
        let exe = dir.join("pylaios.exe");
        if exe.is_file() {
            let version = read_uninstall_sz("DisplayVersion");
            return Some(InstalledInfo {
                install_dir: dir,
                exe_path: exe,
                version,
            });
        }
    }
    let fallback_dir = default_install_dir();
    let fallback_exe = fallback_dir.join("pylaios.exe");
    if fallback_exe.is_file() {
        return Some(InstalledInfo {
            install_dir: fallback_dir,
            exe_path: fallback_exe,
            version: read_uninstall_sz("DisplayVersion"),
        });
    }
    None
}

#[cfg(not(windows))]
pub fn detect_existing_installation() -> Option<InstalledInfo> {
    None
}

/// 终止位于目标安装目录下的所有 `pylaios.exe` 进程（跳过当前安装/卸载进程本身）。
#[cfg(windows)]
pub fn terminate_pylaios_in_dir(target_dir: &Path) -> Result<usize, BridgeError> {
    terminate_matching_instances(&target_dir.join("pylaios.exe"))
}

/// 仅匹配同一个可执行文件，不能波及相邻目录或另一份安装。
#[cfg(windows)]
pub(crate) fn terminate_matching_instances(target_exe: &Path) -> Result<usize, BridgeError> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
        WaitForSingleObject,
    };
    use windows::core::PWSTR;

    let norm_exe = normalize_compare_path(target_exe);
    let target_name = target_exe
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(BridgeError::InvalidExePath)?;
    let self_pid = unsafe { GetCurrentProcessId() };

    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(|err| {
        BridgeError::Win32 {
            op: "CreateToolhelp32Snapshot",
            detail: err.to_string(),
        }
    })?;

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    let mut killed = 0usize;
    let mut ok = unsafe { Process32FirstW(snap, &mut entry).is_ok() };
    while ok {
        let pid = entry.th32ProcessID;
        if pid != 0 && pid != self_pid {
            let exe_name = utf16_null_to_string(&entry.szExeFile);
            if exe_name.eq_ignore_ascii_case(target_name)
                && let Ok(handle) = unsafe {
                    OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                        false,
                        pid,
                    )
                }
            {
                let mut buf = vec![0u16; 1024];
                let mut len = buf.len() as u32;
                let query_ok = unsafe {
                    QueryFullProcessImageNameW(
                        handle,
                        PROCESS_NAME_WIN32,
                        PWSTR(buf.as_mut_ptr()),
                        &mut len,
                    )
                    .is_ok()
                };
                if query_ok {
                    let img_path = String::from_utf16_lossy(&buf[..len as usize]);
                    let img_norm = normalize_compare_path(Path::new(&img_path));
                    if img_norm == norm_exe && unsafe { TerminateProcess(handle, 0).is_ok() } {
                        let _ = unsafe { WaitForSingleObject(handle, 2500) };
                        killed += 1;
                    }
                }
                let _ = unsafe { CloseHandle(handle) };
            }
        }
        ok = unsafe { Process32NextW(snap, &mut entry).is_ok() };
    }
    let _ = unsafe { CloseHandle(snap) };
    Ok(killed)
}

#[cfg(not(windows))]
pub fn terminate_pylaios_in_dir(_target_dir: &Path) -> Result<usize, BridgeError> {
    Ok(0)
}

/// 将源可执行文件原子复制到目标路径（写 `.tmp` 后 `MoveFileExW` 覆盖，带短重试避免刚退出进程的文件锁）。
#[cfg(windows)]
pub fn copy_exe_atomically(source_exe: &Path, target_exe: &Path) -> Result<(), BridgeError> {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
    use windows::core::PCWSTR;

    if normalize_compare_path(source_exe) == normalize_compare_path(target_exe) {
        return Ok(());
    }
    if let Some(parent) = target_exe.parent() {
        std::fs::create_dir_all(parent).map_err(|err| BridgeError::Win32 {
            op: "create_dir_all",
            detail: err.to_string(),
        })?;
    }

    let tmp_path = target_exe.with_extension("exe.tmp");
    std::fs::copy(source_exe, &tmp_path).map_err(|err| BridgeError::Win32 {
        op: "copy_exe_tmp",
        detail: err.to_string(),
    })?;

    let src_w = crate::to_wide_null(
        tmp_path
            .to_str()
            .ok_or(BridgeError::InvalidExePath)?,
    );
    let dst_w = crate::to_wide_null(
        target_exe
            .to_str()
            .ok_or(BridgeError::InvalidExePath)?,
    );

    let mut last_err = None;
    for _ in 0..8 {
        match unsafe {
            MoveFileExW(
                PCWSTR(src_w.as_ptr()),
                PCWSTR(dst_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING,
            )
        } {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = Some(err);
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    }
    let _ = std::fs::remove_file(&tmp_path);
    Err(BridgeError::Win32 {
        op: "MoveFileExW",
        detail: last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "无法覆盖目标可执行文件".to_string()),
    })
}

#[cfg(not(windows))]
pub fn copy_exe_atomically(_source_exe: &Path, _target_exe: &Path) -> Result<(), BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

/// 通过 Win32 COM `IShellLinkW` 创建开始菜单快捷方式，无需调用 PowerShell。
#[cfg(windows)]
pub fn create_start_menu_shortcut(target_exe: &Path) -> Result<PathBuf, BridgeError> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};

    let lnk_path = start_menu_shortcut_path().ok_or(BridgeError::Win32 {
        op: "start_menu_shortcut_path",
        detail: "无法定位当前用户开始菜单目录".to_string(),
    })?;
    if let Some(parent) = lnk_path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| BridgeError::Win32 {
            op: "create_start_menu_dir",
            detail: err.to_string(),
        })?;
    }

    let exe_str = target_exe.to_str().ok_or(BridgeError::InvalidExePath)?;
    let work_dir = target_exe
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or_default();
    let lnk_str = lnk_path.to_str().ok_or(BridgeError::InvalidExePath)?;

    let exe_w = crate::to_wide_null(exe_str);
    let work_w = crate::to_wide_null(work_dir);
    let desc_w = crate::to_wide_null("Pylaios — Windows 11 现代应用选择器与本地意图路由器");
    let lnk_w = crate::to_wide_null(lnk_str);

    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let need_uninit = com_hr.is_ok();

    let result = (|| -> Result<(), BridgeError> {
        let link: IShellLinkW = unsafe {
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
        }
        .map_err(|err| BridgeError::Win32 {
            op: "CoCreateInstance(ShellLink)",
            detail: err.to_string(),
        })?;

        unsafe {
            link.SetPath(PCWSTR(exe_w.as_ptr()))
                .map_err(|err| BridgeError::Win32 {
                    op: "IShellLinkW::SetPath",
                    detail: err.to_string(),
                })?;
            link.SetWorkingDirectory(PCWSTR(work_w.as_ptr()))
                .map_err(|err| BridgeError::Win32 {
                    op: "IShellLinkW::SetWorkingDirectory",
                    detail: err.to_string(),
                })?;
            link.SetDescription(PCWSTR(desc_w.as_ptr()))
                .map_err(|err| BridgeError::Win32 {
                    op: "IShellLinkW::SetDescription",
                    detail: err.to_string(),
                })?;
            link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0)
                .map_err(|err| BridgeError::Win32 {
                    op: "IShellLinkW::SetIconLocation",
                    detail: err.to_string(),
                })?;

            let persist: IPersistFile = link.cast().map_err(|err| BridgeError::Win32 {
                op: "QueryInterface(IPersistFile)",
                detail: err.to_string(),
            })?;
            persist
                .Save(PCWSTR(lnk_w.as_ptr()), true)
                .map_err(|err| BridgeError::Win32 {
                    op: "IPersistFile::Save",
                    detail: err.to_string(),
                })?;
        }
        Ok(())
    })();

    if need_uninit {
        unsafe { CoUninitialize() };
    }
    result.map(|()| lnk_path)
}

#[cfg(not(windows))]
pub fn create_start_menu_shortcut(_target_exe: &Path) -> Result<PathBuf, BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

/// 删除当前用户开始菜单中的 Pylaios 快捷方式。
pub fn remove_start_menu_shortcut() -> Result<(), BridgeError> {
    let Some(lnk_path) = start_menu_shortcut_path() else {
        return Ok(());
    };
    if lnk_path.exists() {
        std::fs::remove_file(&lnk_path).map_err(|err| BridgeError::Win32 {
            op: "remove_start_menu_shortcut",
            detail: err.to_string(),
        })?;
    }
    Ok(())
}

/// 注册当前用户（HKCU）Windows「已安装的应用」卸载项。
#[cfg(windows)]
pub fn register_uninstall_entry(
    install_dir: &Path,
    target_exe: &Path,
    version: &str,
) -> Result<(), BridgeError> {
    let dir_str = install_dir.to_str().ok_or(BridgeError::InvalidExePath)?;
    let exe_str = target_exe.to_str().ok_or(BridgeError::InvalidExePath)?;
    if dir_str.is_empty()
        || exe_str.is_empty()
        || exe_str.contains('"')
        || exe_str.contains('\0')
    {
        return Err(BridgeError::InvalidExePath);
    }

    let size_kb = std::fs::metadata(target_exe)
        .map(|m| (m.len() / 1024).max(1) as u32)
        .unwrap_or(14_000);

    write_hkcu_sz(UNINSTALL_SUBKEY, "DisplayName", "Pylaios")?;
    write_hkcu_sz(UNINSTALL_SUBKEY, "DisplayVersion", version)?;
    write_hkcu_sz(UNINSTALL_SUBKEY, "Publisher", "Pylaios")?;
    write_hkcu_sz(UNINSTALL_SUBKEY, "DisplayIcon", &format!("\"{exe_str}\",0"))?;
    write_hkcu_sz(UNINSTALL_SUBKEY, "InstallLocation", dir_str)?;
    write_hkcu_sz(
        UNINSTALL_SUBKEY,
        "UninstallString",
        &format!("\"{exe_str}\" uninstall"),
    )?;
    write_hkcu_sz(
        UNINSTALL_SUBKEY,
        "QuietUninstallString",
        &format!("\"{exe_str}\" uninstall --silent"),
    )?;
    write_hkcu_sz(
        UNINSTALL_SUBKEY,
        "ModifyPath",
        &format!("\"{exe_str}\" setup"),
    )?;
    write_hkcu_dword(UNINSTALL_SUBKEY, "EstimatedSize", size_kb)?;
    write_hkcu_dword(UNINSTALL_SUBKEY, "NoModify", 0)?;
    write_hkcu_dword(UNINSTALL_SUBKEY, "NoRepair", 0)?;
    Ok(())
}

#[cfg(not(windows))]
pub fn register_uninstall_entry(
    _install_dir: &Path,
    _target_exe: &Path,
    _version: &str,
) -> Result<(), BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

/// 移除 HKCU 卸载注册表项。
#[cfg(windows)]
pub fn unregister_uninstall_entry() -> Result<(), BridgeError> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    use windows::core::PCWSTR;

    let subkey_w = crate::to_wide_null(UNINSTALL_SUBKEY);
    let err = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(subkey_w.as_ptr())) };
    if err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND {
        Ok(())
    } else {
        Err(BridgeError::Registry {
            key: UNINSTALL_SUBKEY.to_string(),
            code: err.0,
        })
    }
}

#[cfg(not(windows))]
pub fn unregister_uninstall_entry() -> Result<(), BridgeError> {
    Ok(())
}

/// 卸载后延迟清理安装目录本身（避免当前卸载进程正占用 `pylaios.exe` 导致目录删不掉）。
#[cfg(windows)]
pub fn schedule_self_delete_dir(install_dir: &Path) -> Result<(), BridgeError> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;

    let dir_str = install_dir.to_str().ok_or(BridgeError::InvalidExePath)?;
    if dir_str.trim().is_empty() || dir_str.contains('"') || dir_str.contains('&') {
        return Err(BridgeError::InvalidExePath);
    }

    let script = format!("ping 127.0.0.1 -n 3 >NUL & rmdir /S /Q \"{dir_str}\"");
    Command::new("cmd.exe")
        .args(["/C", &script])
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| BridgeError::Win32 {
            op: "schedule_self_delete_dir",
            detail: err.to_string(),
        })?;
    Ok(())
}

#[cfg(not(windows))]
pub fn schedule_self_delete_dir(_install_dir: &Path) -> Result<(), BridgeError> {
    Ok(())
}

#[cfg(windows)]
fn read_uninstall_sz(value_name: &str) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::PCWSTR;

    let subkey_w = crate::to_wide_null(UNINSTALL_SUBKEY);
    let name_w = crate::to_wide_null(value_name);
    let mut size: u32 = 0;
    let first = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(name_w.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if first.is_err() || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let second = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(name_w.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            Some(&mut size),
        )
    };
    if second.is_err() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

#[cfg(windows)]
fn write_hkcu_sz(subkey: &str, value_name: &str, data: &str) -> Result<(), BridgeError> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    let subkey_w = crate::to_wide_null(subkey);
    let name_w = crate::to_wide_null(value_name);
    let data_w = crate::to_wide_null(data);
    let bytes = unsafe {
        std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2)
    };

    let mut hkey = HKEY::default();
    let open_err = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if open_err != ERROR_SUCCESS {
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: open_err.0,
        });
    }
    let set_err = unsafe { RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_SZ, Some(bytes)) };
    let _ = unsafe { RegCloseKey(hkey) };
    if set_err != ERROR_SUCCESS {
        return Err(BridgeError::Registry {
            key: format!("{subkey}\\{value_name}"),
            code: set_err.0,
        });
    }
    Ok(())
}

#[cfg(windows)]
fn write_hkcu_dword(subkey: &str, value_name: &str, value: u32) -> Result<(), BridgeError> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    let subkey_w = crate::to_wide_null(subkey);
    let name_w = crate::to_wide_null(value_name);
    let bytes = value.to_le_bytes();

    let mut hkey = HKEY::default();
    let open_err = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if open_err != ERROR_SUCCESS {
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: open_err.0,
        });
    }
    let set_err =
        unsafe { RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_DWORD, Some(&bytes)) };
    let _ = unsafe { RegCloseKey(hkey) };
    if set_err != ERROR_SUCCESS {
        return Err(BridgeError::Registry {
            key: format!("{subkey}\\{value_name}"),
            code: set_err.0,
        });
    }
    Ok(())
}

#[cfg(windows)]
fn normalize_compare_path(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = resolved.to_string_lossy().replace('/', "\\");
    s.strip_prefix(r"\\?\")
        .unwrap_or(&s)
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

#[cfg(windows)]
fn utf16_null_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_setup_binary_names() {
        assert!(is_setup_binary_name(Path::new(r"D:\dist\Pylaios-Setup.exe")));
        assert!(is_setup_binary_name(Path::new(r"C:\Temp\pylaios_setup_v0.1.0.exe")));
        assert!(is_setup_binary_name(Path::new(r"C:\Downloads\pylaios-v0.1.0-x64-setup.exe")));
        assert!(is_setup_binary_name(Path::new(r"C:\Downloads\pylaios-v0.1.0-arm64-setup.exe")));
        assert!(!is_setup_binary_name(Path::new(r"D:\Project\OpenFlow\target\release\pylaios.exe")));
        assert!(!is_setup_binary_name(Path::new(r"C:\Downloads\pylaios-v0.1.0-x64.exe")));
    }

    #[test]
    fn default_install_dir_ends_with_pylaios() {
        let dir = default_install_dir();
        assert_eq!(dir.file_name().and_then(|s| s.to_str()), Some("Pylaios"));
    }
}
