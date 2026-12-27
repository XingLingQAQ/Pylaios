use std::path::Path;
use thiserror::Error;

const FILE_SHELL_KEY: &str = r"Software\Classes\*\shell\Pylaios";
const DIR_SHELL_KEY: &str = r"Software\Classes\Directory\shell\Pylaios";
const DIR_BG_SHELL_KEY: &str = r"Software\Classes\Directory\Background\shell\Pylaios";
const MENU_LABEL: &str = "使用 Pylaios 打开";
const MULTI_SELECT_MODEL_SINGLE: &str = "Single";

#[derive(Debug, Error)]
pub enum MenuError {
    #[cfg(not(windows))]
    #[error("仅支持在 Windows 平台操作资源管理器右键菜单")]
    UnsupportedPlatform,
    #[error("读写或删除 HKCU 注册表键 `{key}` 失败 (Win32 错误码 {code})")]
    Registry { key: String, code: u32 },
    #[error("可执行文件路径包含非有效 UTF-8 字符，无法写入右键命令")]
    NonUtf8ExePath,
    #[error("可执行文件路径包含非法字符（引号或空字节），无法安全构造右键命令")]
    InvalidExePath,
    #[error("注册右键菜单失败（{operation}），且恢复写入前状态也失败（{rollback}），请手动执行移除或重新注册以修复")]
    RollbackFailed {
        operation: Box<MenuError>,
        rollback: Box<MenuError>,
    },
}

#[cfg(windows)]
#[derive(Debug, Clone)]
struct RawRegValue {
    value_type: u32,
    data: Vec<u8>,
}

#[cfg(windows)]
#[derive(Debug, Clone)]
struct MenuKeySnapshot {
    existed: bool,
    label: Option<RawRegValue>,
    icon: Option<RawRegValue>,
    multi_select: Option<RawRegValue>,
    command_existed: bool,
    command: Option<RawRegValue>,
}

fn build_menu_command_with_arg(exe_path: &Path, arg: &str) -> Result<(String, String), MenuError> {
    let exe_str = exe_path.to_str().ok_or(MenuError::NonUtf8ExePath)?;
    if exe_str.is_empty() || exe_str.contains('"') || exe_str.contains('\0') {
        return Err(MenuError::InvalidExePath);
    }
    let command = format!("\"{exe_str}\" route \"{arg}\"");
    let icon = format!("\"{exe_str}\",0");
    Ok((command, icon))
}

/// 若当前用户 HKCU 已安装旧版右键菜单（命令仍为 `pick "%1"`），自动无感升级为 `route "%1"` / `route "%V"`。
#[cfg(windows)]
pub fn upgrade_legacy_classic_menu(exe_path: &Path) -> Result<bool, MenuError> {
    let Some(exe_str) = exe_path.to_str() else {
        return Ok(false);
    };
    let legacy_cmd = format!("\"{exe_str}\" pick \"%1\"");
    let file_cmd_key = format!(r"{FILE_SHELL_KEY}\command");
    let Some(current) = read_reg_sz(&file_cmd_key, None) else {
        return Ok(false);
    };
    if !current.eq_ignore_ascii_case(&legacy_cmd) {
        return Ok(false);
    }
    register_classic_menu(exe_path)?;
    Ok(true)
}

#[cfg(not(windows))]
pub fn upgrade_legacy_classic_menu(_exe_path: &Path) -> Result<bool, MenuError> {
    Ok(false)
}

fn build_menu_command(exe_path: &Path) -> Result<(String, String), MenuError> {
    build_menu_command_with_arg(exe_path, "%1")
}

fn build_dir_bg_menu_command(exe_path: &Path) -> Result<(String, String), MenuError> {
    build_menu_command_with_arg(exe_path, "%V")
}

/// 完整验证当前用户 HKCU 下的文件、目录与目录空白处三个右键键及其值是否均与当前 exe 一致。
#[cfg(windows)]
pub fn is_classic_menu_installed(exe_path: &Path) -> bool {
    let Ok((expected_cmd, expected_icon)) = build_menu_command(exe_path) else {
        return false;
    };
    let Ok((expected_bg_cmd, _)) = build_dir_bg_menu_command(exe_path) else {
        return false;
    };
    let targets = [
        (FILE_SHELL_KEY, expected_cmd.as_str(), true),
        (DIR_SHELL_KEY, expected_cmd.as_str(), true),
        (DIR_BG_SHELL_KEY, expected_bg_cmd.as_str(), false),
    ];
    for (base, cmd, check_multi_select) in targets {
        if read_reg_sz(base, None).as_deref() != Some(MENU_LABEL) {
            return false;
        }
        if read_reg_sz(base, Some("Icon")).as_deref() != Some(expected_icon.as_str()) {
            return false;
        }
        if check_multi_select
            && read_reg_sz(base, Some("MultiSelectModel")).as_deref()
                != Some(MULTI_SELECT_MODEL_SINGLE)
        {
            return false;
        }
        let cmd_key = format!(r"{base}\command");
        if read_reg_sz(&cmd_key, None).as_deref() != Some(cmd) {
            return false;
        }
    }
    true
}

#[cfg(not(windows))]
pub fn is_classic_menu_installed(_exe_path: &Path) -> bool {
    false
}

/// 仅向当前用户 HKCU 注册“使用 Pylaios 打开”文件、文件夹及目录空白处静态右键菜单，
/// 不修改系统目录或 HKLM；已与当前 exe 一致时幂等返回；写入前按原始类型+字节无损捕获快照，
/// 若快照读取失败直接中止，若写入失败则精确恢复原始注册表状态。
#[cfg(windows)]
pub fn register_classic_menu(exe_path: &Path) -> Result<(), MenuError> {
    let (command, icon) = build_menu_command(exe_path)?;
    let (bg_command, _) = build_dir_bg_menu_command(exe_path)?;
    if is_classic_menu_installed(exe_path) {
        return Ok(());
    }

    let snap_file = capture_key_snapshot(FILE_SHELL_KEY)?;
    let snap_dir = capture_key_snapshot(DIR_SHELL_KEY)?;
    let snap_dir_bg = capture_key_snapshot(DIR_BG_SHELL_KEY)?;

    let write_all = || -> Result<(), MenuError> {
        let targets = [
            (FILE_SHELL_KEY, command.as_str(), true),
            (DIR_SHELL_KEY, command.as_str(), true),
            (DIR_BG_SHELL_KEY, bg_command.as_str(), false),
        ];
        for (base, cmd, set_multi_select) in targets {
            write_reg_sz(base, None, MENU_LABEL)?;
            write_reg_sz(base, Some("Icon"), &icon)?;
            if set_multi_select {
                write_reg_sz(base, Some("MultiSelectModel"), MULTI_SELECT_MODEL_SINGLE)?;
            }
            let cmd_key = format!(r"{base}\command");
            write_reg_sz(&cmd_key, None, cmd)?;
        }
        Ok(())
    };

    if let Err(err) = write_all() {
        let rb_file = restore_key_snapshot(FILE_SHELL_KEY, &snap_file);
        let rb_dir = restore_key_snapshot(DIR_SHELL_KEY, &snap_dir);
        let rb_dir_bg = restore_key_snapshot(DIR_BG_SHELL_KEY, &snap_dir_bg);
        if let Err(rb_err) = rb_file.and(rb_dir).and(rb_dir_bg) {
            return Err(MenuError::RollbackFailed {
                operation: Box::new(err),
                rollback: Box::new(rb_err),
            });
        }
        return Err(err);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn register_classic_menu(_exe_path: &Path) -> Result<(), MenuError> {
    Err(MenuError::UnsupportedPlatform)
}

/// 从当前用户 HKCU 完整移除 Pylaios 右键菜单。
#[cfg(windows)]
pub fn unregister_classic_menu() -> Result<(), MenuError> {
    for base in [FILE_SHELL_KEY, DIR_SHELL_KEY, DIR_BG_SHELL_KEY] {
        delete_reg_tree(base)?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn unregister_classic_menu() -> Result<(), MenuError> {
    Err(MenuError::UnsupportedPlatform)
}

#[cfg(windows)]
fn capture_key_snapshot(base: &str) -> Result<MenuKeySnapshot, MenuError> {
    let existed = reg_key_exists(base)?;
    if !existed {
        return Ok(MenuKeySnapshot {
            existed: false,
            label: None,
            icon: None,
            multi_select: None,
            command_existed: false,
            command: None,
        });
    }
    let cmd_key = format!(r"{base}\command");
    let command_existed = reg_key_exists(&cmd_key)?;
    Ok(MenuKeySnapshot {
        existed: true,
        label: read_reg_raw(base, None)?,
        icon: read_reg_raw(base, Some("Icon"))?,
        multi_select: read_reg_raw(base, Some("MultiSelectModel"))?,
        command_existed,
        command: if command_existed {
            read_reg_raw(&cmd_key, None)?
        } else {
            None
        },
    })
}

#[cfg(windows)]
fn restore_key_snapshot(base: &str, snap: &MenuKeySnapshot) -> Result<(), MenuError> {
    if !snap.existed {
        return delete_reg_tree(base);
    }
    restore_reg_value(base, None, snap.label.as_ref())?;
    restore_reg_value(base, Some("Icon"), snap.icon.as_ref())?;
    restore_reg_value(base, Some("MultiSelectModel"), snap.multi_select.as_ref())?;
    let cmd_key = format!(r"{base}\command");
    if !snap.command_existed {
        delete_reg_tree(&cmd_key)?;
    } else {
        restore_reg_value(&cmd_key, None, snap.command.as_ref())?;
    }
    Ok(())
}

#[cfg(windows)]
fn restore_reg_value(
    subkey: &str,
    value_name: Option<&str>,
    value: Option<&RawRegValue>,
) -> Result<(), MenuError> {
    match value {
        Some(raw) => write_reg_raw(subkey, value_name, raw.value_type, &raw.data),
        None => delete_reg_value(subkey, value_name),
    }
}

#[cfg(windows)]
fn reg_key_exists(subkey: &str) -> Result<bool, MenuError> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    use windows::core::HSTRING;

    let subkey_h = HSTRING::from(subkey);
    let mut hkey = HKEY::default();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &subkey_h, 0, KEY_READ, &mut hkey) };
    if status == ERROR_SUCCESS {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        Ok(true)
    } else if status == ERROR_FILE_NOT_FOUND {
        Ok(false)
    } else {
        Err(MenuError::Registry {
            key: subkey.to_string(),
            code: status.0,
        })
    }
}

#[cfg(windows)]
fn delete_reg_tree(subkey: &str) -> Result<(), MenuError> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    use windows::core::HSTRING;

    let subkey_h = HSTRING::from(subkey);
    let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &subkey_h) };
    if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
        return Err(MenuError::Registry {
            key: subkey.to_string(),
            code: status.0,
        });
    }
    Ok(())
}

#[cfg(windows)]
fn delete_reg_value(subkey: &str, value_name: Option<&str>) -> Result<(), MenuError> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    };
    use windows::core::{HSTRING, PCWSTR};

    let subkey_h = HSTRING::from(subkey);
    let mut hkey = HKEY::default();
    let open_status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &subkey_h, 0, KEY_SET_VALUE, &mut hkey) };
    if open_status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if open_status != ERROR_SUCCESS {
        return Err(MenuError::Registry {
            key: subkey.to_string(),
            code: open_status.0,
        });
    }

    let name_h = value_name.map(HSTRING::from);
    let name_pcw = match &name_h {
        Some(h) => PCWSTR(h.as_ptr()),
        None => PCWSTR::null(),
    };
    let del_status = unsafe { RegDeleteValueW(hkey, name_pcw) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if del_status != ERROR_SUCCESS && del_status != ERROR_FILE_NOT_FOUND {
        return Err(MenuError::Registry {
            key: subkey.to_string(),
            code: del_status.0,
        });
    }
    Ok(())
}

#[cfg(windows)]
fn read_reg_raw(subkey: &str, value_name: Option<&str>) -> Result<Option<RawRegValue>, MenuError> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW,
        RegQueryValueExW,
    };
    use windows::core::{HSTRING, PCWSTR};

    let subkey_h = HSTRING::from(subkey);
    let mut hkey = HKEY::default();
    let open_status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &subkey_h, 0, KEY_READ, &mut hkey) };
    if open_status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if open_status != ERROR_SUCCESS {
        return Err(MenuError::Registry {
            key: subkey.to_string(),
            code: open_status.0,
        });
    }

    let name_h = value_name.map(HSTRING::from);
    let name_pcw = match &name_h {
        Some(h) => PCWSTR(h.as_ptr()),
        None => PCWSTR::null(),
    };

    let mut value_type = REG_VALUE_TYPE::default();
    let mut byte_len: u32 = 0;
    let size_status = unsafe {
        RegQueryValueExW(
            hkey,
            name_pcw,
            None,
            Some(&mut value_type),
            None,
            Some(&mut byte_len),
        )
    };
    if size_status == ERROR_FILE_NOT_FOUND {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return Ok(None);
    }
    if size_status != ERROR_SUCCESS {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return Err(MenuError::Registry {
            key: subkey.to_string(),
            code: size_status.0,
        });
    }

    let mut data = vec![0u8; byte_len as usize];
    let mut actual_bytes = byte_len;
    let read_status = unsafe {
        RegQueryValueExW(
            hkey,
            name_pcw,
            None,
            Some(&mut value_type),
            if data.is_empty() {
                None
            } else {
                Some(data.as_mut_ptr())
            },
            Some(&mut actual_bytes),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if read_status != ERROR_SUCCESS {
        return Err(MenuError::Registry {
            key: subkey.to_string(),
            code: read_status.0,
        });
    }
    data.truncate(actual_bytes as usize);
    Ok(Some(RawRegValue {
        value_type: value_type.0,
        data,
    }))
}

#[cfg(windows)]
fn read_reg_sz(subkey: &str, value_name: Option<&str>) -> Option<String> {
    use windows::Win32::System::Registry::REG_SZ;

    let raw = read_reg_raw(subkey, value_name).ok()??;
    if raw.value_type != REG_SZ.0 || raw.data.is_empty() || !raw.data.len().is_multiple_of(2) {
        return None;
    }
    let (chunks, remainder) = raw.data.as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let u16s: Vec<u16> = chunks
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect();
    let trimmed = match u16s.iter().position(|&c| c == 0) {
        Some(pos) => &u16s[..pos],
        None => &u16s,
    };
    String::from_utf16(trimmed).ok()
}

#[cfg(windows)]
fn write_reg_sz(subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), MenuError> {
    use windows::Win32::System::Registry::REG_SZ;

    let mut bytes = Vec::with_capacity((data.len() + 1) * 2);
    for unit in data.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes.extend_from_slice(&0u16.to_le_bytes());
    write_reg_raw(subkey, value_name, REG_SZ.0, &bytes)
}

#[cfg(windows)]
fn write_reg_raw(
    subkey: &str,
    value_name: Option<&str>,
    value_type: u32,
    data: &[u8],
) -> Result<(), MenuError> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_VALUE_TYPE, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::core::{HSTRING, PCWSTR};

    let subkey_h = HSTRING::from(subkey);
    let mut hkey = HKEY::default();
    let create_status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &subkey_h,
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if create_status != ERROR_SUCCESS {
        return Err(MenuError::Registry {
            key: subkey.to_string(),
            code: create_status.0,
        });
    }

    let name_h = value_name.map(HSTRING::from);
    let name_pcw = match &name_h {
        Some(h) => PCWSTR(h.as_ptr()),
        None => PCWSTR::null(),
    };

    let set_status =
        unsafe { RegSetValueExW(hkey, name_pcw, 0, REG_VALUE_TYPE(value_type), Some(data)) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    if set_status != ERROR_SUCCESS {
        return Err(MenuError::Registry {
            key: subkey.to_string(),
            code: set_status.0,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_quoted_command_with_spaces() {
        let (cmd, icon) =
            build_menu_command(Path::new(r"C:\Program Files\Pylaios\pylaios.exe")).unwrap();
        assert_eq!(
            cmd,
            r#""C:\Program Files\Pylaios\pylaios.exe" route "%1""#
        );
        assert_eq!(icon, r#""C:\Program Files\Pylaios\pylaios.exe",0"#);
    }

    #[test]
    fn builds_dir_background_command_with_percent_v() {
        let (cmd, icon) =
            build_dir_bg_menu_command(Path::new(r"C:\Program Files\Pylaios\pylaios.exe")).unwrap();
        assert_eq!(
            cmd,
            r#""C:\Program Files\Pylaios\pylaios.exe" route "%V""#
        );
        assert_eq!(icon, r#""C:\Program Files\Pylaios\pylaios.exe",0"#);
    }

    #[test]
    fn rejects_invalid_quote_or_nul_in_exe_path() {
        assert!(matches!(
            build_menu_command(Path::new(r#"C:\bad"path\pylaios.exe"#)),
            Err(MenuError::InvalidExePath)
        ));
        assert!(matches!(
            build_menu_command(Path::new("")),
            Err(MenuError::InvalidExePath)
        ));
    }
}
