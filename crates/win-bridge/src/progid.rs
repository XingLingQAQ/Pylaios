use crate::BridgeError;
use std::collections::HashSet;
use std::path::Path;

#[cfg(windows)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawRegValue {
    pub value_type: u32,
    pub data: Vec<u8>,
}

/// 规范化并校验绿色软件的 HKCU `ProgId` 名称（`Pylaios.App.<suffix>`）。
pub fn build_progid_name(suffix: &str) -> Result<String, BridgeError> {
    let trimmed = suffix.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(BridgeError::InvalidIdentifier(suffix.to_string()));
    }
    Ok(format!("Pylaios.App.{trimmed}"))
}

fn normalize_ext(ext: &str) -> Result<String, BridgeError> {
    let clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if clean.is_empty()
        || clean.len() > 32
        || !clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(BridgeError::InvalidIdentifier(ext.to_string()));
    }
    Ok(format!(".{clean}"))
}

fn dedup_extensions(extensions: &[&str]) -> Result<Vec<String>, BridgeError> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(extensions.len());
    for ext in extensions {
        let dot_ext = normalize_ext(ext)?;
        if seen.insert(dot_ext.clone()) {
            out.push(dot_ext);
        }
    }
    Ok(out)
}

fn build_open_command(exe_path: &Path) -> Result<(String, String), BridgeError> {
    let exe_str = exe_path.to_str().ok_or(BridgeError::InvalidExePath)?;
    if exe_str.is_empty() || exe_str.contains('"') || exe_str.contains('\0') {
        return Err(BridgeError::InvalidExePath);
    }
    Ok((format!("\"{exe_str}\" \"%1\""), format!("\"{exe_str}\",0")))
}

/// 仅向当前用户 `HKCU\Software\Classes` 补全绿色软件的 `ProgId` 与 `OpenWithProgids`，
/// 不触碰 `UserChoice`/`UCPD.sys`，使其可出现在 Windows 官方“默认应用”列表中。
/// 写入前先捕获原始注册表快照，任一步失败时自动无损回滚。
#[cfg(windows)]
pub fn register_portable_progid(
    suffix: &str,
    display_name: &str,
    exe_path: &Path,
    extensions: &[&str],
) -> Result<String, BridgeError> {
    let progid = build_progid_name(suffix)?;
    let (cmd, icon) = build_open_command(exe_path)?;
    let normalized_exts = dedup_extensions(extensions)?;

    let progid_key = format!(r"Software\Classes\{progid}");
    let icon_key = format!(r"{progid_key}\DefaultIcon");
    let cmd_key = format!(r"{progid_key}\shell\open\command");

    // 写入前捕获完整原始快照
    let progid_existed = reg_key_exists(&progid_key)?;
    let prev_display = read_reg_raw(&progid_key, None)?;
    let icon_existed = reg_key_exists(&icon_key)?;
    let prev_icon = read_reg_raw(&icon_key, None)?;
    let cmd_existed = reg_key_exists(&cmd_key)?;
    let prev_cmd = read_reg_raw(&cmd_key, None)?;

    let mut ext_snapshots: Vec<(String, bool, Option<RawRegValue>)> =
        Vec::with_capacity(normalized_exts.len());
    for dot_ext in &normalized_exts {
        let open_with_key = format!(r"Software\Classes\{dot_ext}\OpenWithProgids");
        let existed = reg_key_exists(&open_with_key)?;
        let prev_val = read_reg_raw(&open_with_key, Some(&progid))?;
        ext_snapshots.push((open_with_key, existed, prev_val));
    }

    let write_res: Result<(), BridgeError> = (|| {
        write_reg_sz(&progid_key, None, display_name)?;
        write_reg_sz(&icon_key, None, &icon)?;
        write_reg_sz(&cmd_key, None, &cmd)?;

        for (open_with_key, _, _) in &ext_snapshots {
            write_reg_sz(open_with_key, Some(&progid), "")?;
        }
        Ok(())
    })();

    if let Err(op_err) = write_res {
        let mut rb_errors = Vec::new();

        for (open_with_key, existed, prev_val) in ext_snapshots.iter().rev() {
            if let Err(e) = restore_reg_value(open_with_key, Some(&progid), prev_val.as_ref()) {
                rb_errors.push(e.to_string());
            }
            if !*existed
                && let Err(e) = delete_empty_reg_key(open_with_key)
            {
                rb_errors.push(e.to_string());
            }
        }

        if !progid_existed {
            if let Err(e) = delete_reg_tree(&progid_key) {
                rb_errors.push(e.to_string());
            }
        } else {
            if let Err(e) = restore_reg_value(&progid_key, None, prev_display.as_ref()) {
                rb_errors.push(e.to_string());
            }
            if !icon_existed {
                if let Err(e) = delete_reg_tree(&icon_key) {
                    rb_errors.push(e.to_string());
                }
            } else if let Err(e) = restore_reg_value(&icon_key, None, prev_icon.as_ref()) {
                rb_errors.push(e.to_string());
            }
            if !cmd_existed {
                if let Err(e) = delete_reg_tree(&cmd_key) {
                    rb_errors.push(e.to_string());
                }
            } else if let Err(e) = restore_reg_value(&cmd_key, None, prev_cmd.as_ref()) {
                rb_errors.push(e.to_string());
            }
        }

        if !rb_errors.is_empty() {
            return Err(BridgeError::RollbackFailed {
                operation: op_err.to_string(),
                rollback: rb_errors.join("; "),
            });
        }
        return Err(op_err);
    }

    Ok(progid)
}

#[cfg(not(windows))]
pub fn register_portable_progid(
    _suffix: &str,
    _display_name: &str,
    _exe_path: &Path,
    _extensions: &[&str],
) -> Result<String, BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

/// 从当前用户 `HKCU\Software\Classes` 移除已注册的绿色软件 `ProgId` 与关联声明。
/// 清理所有目标扩展名与 ProgId 键树，若部分步骤失败仍继续清理其余项并汇总报错。
#[cfg(windows)]
pub fn unregister_portable_progid(suffix: &str, extensions: &[&str]) -> Result<(), BridgeError> {
    let progid = build_progid_name(suffix)?;
    let normalized_exts = dedup_extensions(extensions)?;

    let mut errors = Vec::new();
    for dot_ext in &normalized_exts {
        let open_with_key = format!(r"Software\Classes\{dot_ext}\OpenWithProgids");
        if let Err(err) = delete_reg_value(&open_with_key, Some(&progid)) {
            errors.push(err.to_string());
        }
    }
    let progid_key = format!(r"Software\Classes\{progid}");
    if let Err(err) = delete_reg_tree(&progid_key) {
        errors.push(err.to_string());
    }

    if !errors.is_empty() {
        return Err(BridgeError::PartialCleanup(errors.join("; ")));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn unregister_portable_progid(_suffix: &str, _extensions: &[&str]) -> Result<(), BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

/// 打开 Windows 官方“默认应用”系统设置页，配合绿色软件 `ProgId` 完成系统级接力设置。
#[cfg(windows)]
pub fn open_windows_default_apps_settings() -> Result<(), BridgeError> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR};

    let verb = HSTRING::from("open");
    let target = HSTRING::from("ms-settings:defaultapps");
    let res = unsafe {
        ShellExecuteW(
            HWND::default(),
            &verb,
            &target,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        return Err(BridgeError::Win32 {
            op: "ShellExecuteW(ms-settings:defaultapps)",
            detail: format!("返回码 {}", res.0 as isize),
        });
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn open_windows_default_apps_settings() -> Result<(), BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

#[cfg(windows)]
pub(crate) fn reg_key_exists(subkey: &str) -> Result<bool, BridgeError> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    use windows::core::HSTRING;

    let subkey_h = HSTRING::from(subkey);
    let mut hkey = HKEY::default();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &subkey_h, 0, KEY_READ, &mut hkey) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if status != ERROR_SUCCESS {
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: status.0,
        });
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    Ok(true)
}

#[cfg(windows)]
pub(crate) fn read_reg_raw(
    subkey: &str,
    value_name: Option<&str>,
) -> Result<Option<RawRegValue>, BridgeError> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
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
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: open_status.0,
        });
    }

    let name_h = value_name.map(HSTRING::from);
    let name_pcw = match &name_h {
        Some(h) => PCWSTR(h.as_ptr()),
        None => PCWSTR::null(),
    };

    let result = (|| {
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
            return Ok(None);
        }
        if size_status != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: subkey.to_string(),
                code: size_status.0,
            });
        }

        let mut buf = vec![0u8; byte_len as usize];
        let mut actual_len = byte_len;
        let mut read_status = unsafe {
            RegQueryValueExW(
                hkey,
                name_pcw,
                None,
                Some(&mut value_type),
                if buf.is_empty() {
                    None
                } else {
                    Some(buf.as_mut_ptr())
                },
                Some(&mut actual_len),
            )
        };
        if read_status == ERROR_MORE_DATA {
            buf.resize(actual_len as usize, 0);
            read_status = unsafe {
                RegQueryValueExW(
                    hkey,
                    name_pcw,
                    None,
                    Some(&mut value_type),
                    Some(buf.as_mut_ptr()),
                    Some(&mut actual_len),
                )
            };
        }
        if read_status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if read_status != ERROR_SUCCESS {
            return Err(BridgeError::Registry {
                key: subkey.to_string(),
                code: read_status.0,
            });
        }
        buf.truncate(actual_len as usize);
        Ok(Some(RawRegValue {
            value_type: value_type.0,
            data: buf,
        }))
    })();

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

#[cfg(windows)]
pub(crate) fn write_reg_raw(
    subkey: &str,
    value_name: Option<&str>,
    raw: &RawRegValue,
) -> Result<(), BridgeError> {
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
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: create_status.0,
        });
    }

    let name_h = value_name.map(HSTRING::from);
    let name_pcw = match &name_h {
        Some(h) => PCWSTR(h.as_ptr()),
        None => PCWSTR::null(),
    };
    let set_status = unsafe {
        RegSetValueExW(
            hkey,
            name_pcw,
            0,
            REG_VALUE_TYPE(raw.value_type),
            Some(&raw.data),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if set_status != ERROR_SUCCESS {
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: set_status.0,
        });
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn restore_reg_value(
    subkey: &str,
    value_name: Option<&str>,
    prev: Option<&RawRegValue>,
) -> Result<(), BridgeError> {
    match prev {
        Some(raw) => write_reg_raw(subkey, value_name, raw),
        None => delete_reg_value(subkey, value_name),
    }
}

#[cfg(windows)]
pub(crate) fn write_reg_sz(
    subkey: &str,
    value_name: Option<&str>,
    data: &str,
) -> Result<(), BridgeError> {
    use windows::Win32::System::Registry::REG_SZ;

    let mut bytes = Vec::with_capacity((data.len() + 1) * 2);
    for unit in data.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes.extend_from_slice(&0u16.to_le_bytes());

    write_reg_raw(
        subkey,
        value_name,
        &RawRegValue {
            value_type: REG_SZ.0,
            data: bytes,
        },
    )
}

#[cfg(windows)]
pub(crate) fn delete_reg_value(subkey: &str, value_name: Option<&str>) -> Result<(), BridgeError> {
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
        return Err(BridgeError::Registry {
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
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: del_status.0,
        });
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn delete_reg_tree(subkey: &str) -> Result<(), BridgeError> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    use windows::core::HSTRING;

    let subkey_h = HSTRING::from(subkey);
    let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &subkey_h) };
    if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: status.0,
        });
    }
    Ok(())
}

#[cfg(windows)]
fn delete_empty_reg_key(subkey: &str) -> Result<(), BridgeError> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyW};
    use windows::core::HSTRING;

    let subkey_h = HSTRING::from(subkey);
    let status = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &subkey_h) };
    if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: status.0,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_progid_and_extensions_strictly() {
        assert_eq!(
            build_progid_name("mpv_portable").unwrap(),
            "Pylaios.App.mpv_portable"
        );
        assert!(build_progid_name("").is_err());
        assert!(build_progid_name(r"bad\path").is_err());

        assert_eq!(normalize_ext(".MKV").unwrap(), ".mkv");
        assert_eq!(normalize_ext("rs").unwrap(), ".rs");
        assert!(normalize_ext(r"a\b").is_err());
        assert_eq!(
            dedup_extensions(&[".MKV", "mkv", "mp4"]).unwrap(),
            vec![".mkv", ".mp4"]
        );
    }
}
