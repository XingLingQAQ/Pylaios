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

pub const ROUTER_PROGID: &str = "Pylaios.Router";

/// 记录 Pylaios 自动接管过默认 ProgId 的扩展名及其原始默认值，用于规则变更/删除时恢复。
#[cfg(windows)]
const ROUTER_TAKEOVER_TRACKING_KEY: &str = r"Software\Pylaios\RouterTakeover";
/// 记录为让接管真正生效而对 `FileExts\.ext\OpenWithList` 所做改动的原始快照，用于解绑时还原。
#[cfg(windows)]
const ROUTER_TAKEOVER_MRU_STATE_KEY: &str = r"Software\Pylaios\RouterTakeoverMru";
/// 当前用户资源管理器的扩展名关联数据（旧版 `OpenWithList` MRU 与 `UserChoice` 所在位置）。
#[cfg(windows)]
const FILE_EXTS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";
/// `Applications\pylaios.exe\SupportedTypes`，让 Pylaios 在系统「打开方式」/默认应用候选中被识别。
#[cfg(windows)]
const ROUTER_SUPPORTED_TYPES_KEY: &str = r"Software\Classes\Applications\pylaios.exe\SupportedTypes";
/// 记录为保留原文件类型图标而写入 `Software\Classes\.ext\DefaultIcon` 的内容，用于解绑时撤销。
#[cfg(windows)]
const ROUTER_TAKEOVER_ICON_STATE_KEY: &str = r"Software\Pylaios\RouterTakeoverIcon";
#[cfg(windows)]
const ROUTER_EXE_NAME: &str = "pylaios.exe";
/// 找不到原文件图标时的通用空白文件图标，避免回落到应用可执行文件图标。
#[cfg(windows)]
const GENERIC_FILE_ICON: &str = r"%SystemRoot%\System32\shell32.dll,0";

#[cfg(windows)]
type UndoEntry = (String, Option<String>, Option<RawRegValue>);

/// 为使扩展名默认关联真正生效而改写 `OpenWithList\MRUList` 的原始快照。
#[cfg(windows)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct MruTakeoverState {
    /// 指向 `pylaios.exe` 的单字母槽位名。
    letter: char,
    /// 该槽位是否由 Pylaios 新建（解绑时需要删除值）。
    owns_letter: bool,
    /// 接管前是否已存在 `MRUList` 值。
    had_mru: bool,
    /// Pylaios 写入的 `MRUList` 字符串，用于判断之后是否被用户或系统改动。
    written_mru: String,
    /// 接管前的 `MRUList` 原文（`had_mru=false` 时忽略）。
    prev_mru: String,
}

#[cfg(windows)]
impl MruTakeoverState {
    fn encode(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            self.letter,
            u8::from(self.owns_letter),
            u8::from(self.had_mru),
            self.written_mru,
            self.prev_mru
        )
    }

    fn decode(raw: &str) -> Option<Self> {
        let mut parts = raw.splitn(5, '|');
        let letter = parts.next()?.chars().next()?;
        if !letter.is_ascii_alphabetic() {
            return None;
        }
        let owns_letter = match parts.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        let had_mru = match parts.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        let written_mru = parts.next()?.to_string();
        let prev_mru = parts.next().unwrap_or_default().to_string();
        Some(Self {
            letter,
            owns_letter,
            had_mru,
            written_mru,
            prev_mru,
        })
    }
}

#[cfg(windows)]
fn tracked_write(
    undo: &mut Vec<UndoEntry>,
    subkey: &str,
    value_name: Option<&str>,
    data: &str,
) -> Result<(), BridgeError> {
    let prev = read_reg_raw(subkey, value_name)?;
    write_reg_sz(subkey, value_name, data)?;
    undo.push((subkey.to_string(), value_name.map(str::to_string), prev));
    Ok(())
}

#[cfg(windows)]
fn tracked_delete(
    undo: &mut Vec<UndoEntry>,
    subkey: &str,
    value_name: Option<&str>,
) -> Result<(), BridgeError> {
    let prev = read_reg_raw(subkey, value_name)?;
    delete_reg_value(subkey, value_name)?;
    undo.push((subkey.to_string(), value_name.map(str::to_string), prev));
    Ok(())
}

#[cfg(windows)]
fn list_reg_value_names(subkey: &str) -> Result<Vec<String>, BridgeError> {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;

    list_reg_value_names_in(HKEY_CURRENT_USER, subkey)
}

#[cfg(windows)]
fn list_reg_value_names_in(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
) -> Result<Vec<String>, BridgeError> {
    use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, KEY_READ, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
    };
    use windows::core::{HSTRING, PWSTR};

    let subkey_h = HSTRING::from(subkey);
    let mut hkey = HKEY::default();
    let status = unsafe { RegOpenKeyExW(root, &subkey_h, 0, KEY_READ, &mut hkey) };
    if status == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND {
        return Ok(Vec::new());
    }
    if status != ERROR_SUCCESS {
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: status.0,
        });
    }
    let mut names = Vec::new();
    let mut idx = 0u32;
    loop {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let res = unsafe {
            RegEnumValueW(
                hkey,
                idx,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if res == ERROR_NO_MORE_ITEMS {
            break;
        }
        if res != ERROR_SUCCESS {
            let _ = unsafe { RegCloseKey(hkey) };
            return Err(BridgeError::Registry {
                key: subkey.to_string(),
                code: res.0,
            });
        }
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if !name.is_empty() {
            names.push(name);
        }
        idx += 1;
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    Ok(names)
}

/// 以只读、失败即忽略的方式读取指定注册表根的字符串值（兼容 `REG_SZ` 与 `REG_EXPAND_SZ`），
/// 用于查询 `HKCR`/`HKLM` 中的原默认程序图标，查询失败不应阻断接管同步。
#[cfg(windows)]
fn read_reg_sz_or_expand(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    value_name: Option<&str>,
) -> Option<String> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW,
        RegQueryValueExW,
    };
    use windows::core::{HSTRING, PCWSTR};

    let subkey_h = HSTRING::from(subkey);
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(root, &subkey_h, 0, KEY_READ, &mut hkey) } != ERROR_SUCCESS {
        return None;
    }
    let name_h = value_name.map(HSTRING::from);
    let name_pcw = match &name_h {
        Some(h) => PCWSTR(h.as_ptr()),
        None => PCWSTR::null(),
    };
    let result = (|| -> Option<String> {
        let mut value_type = REG_VALUE_TYPE::default();
        let mut byte_len: u32 = 0;
        let q1 = unsafe {
            RegQueryValueExW(
                hkey,
                name_pcw,
                None,
                Some(&mut value_type),
                None,
                Some(&mut byte_len),
            )
        };
        if q1 == ERROR_FILE_NOT_FOUND || q1 != ERROR_SUCCESS || byte_len == 0 {
            return None;
        }
        if value_type != REG_SZ && value_type != REG_EXPAND_SZ {
            return None;
        }
        let mut buf = vec![0u8; byte_len as usize];
        let mut actual_len = byte_len;
        let q2 = unsafe {
            RegQueryValueExW(
                hkey,
                name_pcw,
                None,
                Some(&mut value_type),
                Some(buf.as_mut_ptr()),
                Some(&mut actual_len),
            )
        };
        if q2 != ERROR_SUCCESS {
            return None;
        }
        let words: Vec<u16> = buf[..actual_len as usize]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        let end = words.iter().position(|&w| w == 0).unwrap_or(words.len());
        let s = String::from_utf16_lossy(&words[..end]).trim().to_string();
        (!s.is_empty()).then_some(s)
    })();
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

#[cfg(windows)]
fn is_router_owned_progid(progid: &str) -> bool {
    let lower = progid.trim().to_ascii_lowercase();
    lower == ROUTER_PROGID.to_ascii_lowercase()
        || lower == r"applications\pylaios.exe"
        || lower.starts_with("pylaios.router.")
}

/// 判断 Capabilities\FileAssociations 中记录的值是否属于 Pylaios 路由器（共享或按扩展名独立 ProgID）。
#[cfg(windows)]
fn is_router_assoc_progid(progid: &str) -> bool {
    let lower = progid.trim().to_ascii_lowercase();
    lower == ROUTER_PROGID.to_ascii_lowercase() || lower.starts_with("pylaios.router.")
}

/// 为单个扩展名生成独立 ProgID（`Pylaios.Router.<ext>`），以便每个扩展名携带各自的原文件图标，
/// 而不是全部共享一个带 Pylaios 应用图标的 ProgID。超长扩展名用稳定哈希缩写，保证 ProgID 长度受控。
fn router_ext_progid(dot_ext: &str) -> String {
    let clean = dot_ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if clean.len() <= 24 {
        return format!("{ROUTER_PROGID}.{clean}");
    }
    let mut hash = 0xcbf29ce484222325u64;
    for byte in clean.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{ROUTER_PROGID}.x{hash:016x}")
}

/// 推导应当保留给扩展名文件的图标来源。
///
/// 接管后 `.ext` 默认 ProgID 会指向按扩展名生成的 `Pylaios.Router.<ext>`；把原文件类型图标写入该
/// 独立 ProgID 的 `DefaultIcon`，Shell 就会按照标准关联数组显示原文件图标，不会变成 Pylaios 应用图标。
/// 找不到任何原图标来源时退回系统通用文件图标，避免回落到命令程序（pylaios.exe）的应用图标。
#[cfg(windows)]
fn resolve_file_type_icon(dot_ext: &str, original_default: Option<&str>) -> String {
    use windows::Win32::System::Registry::{
        HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    };

    // 1. 已存在 `.ext\DefaultIcon`（HKCU/HKLM 合并视图）时沿用其图标
    if let Some(icon) =
        read_reg_sz_or_expand(HKEY_CLASSES_ROOT, &format!(r"{dot_ext}\DefaultIcon"), None)
    {
        return icon;
    }
    if let Some(icon) = read_reg_sz_or_expand(
        HKEY_CURRENT_USER,
        &format!(r"Software\Classes\{dot_ext}\DefaultIcon"),
        None,
    ) {
        return icon;
    }

    let mut candidates: Vec<String> = Vec::new();
    let mut push_candidate = |raw: Option<String>| {
        if let Some(value) = raw {
            let trimmed = value.trim();
            if !trimmed.is_empty()
                && !is_router_owned_progid(trimmed)
                && !candidates
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(trimmed))
            {
                candidates.push(trimmed.to_string());
            }
        }
    };

    push_candidate(original_default.map(str::to_string));
    push_candidate(read_reg_sz_or_expand(
        HKEY_CURRENT_USER,
        &format!(r"Software\Classes\{dot_ext}"),
        Some("PylaiosPrevDefault"),
    ));
    push_candidate(read_reg_sz_or_expand(HKEY_CLASSES_ROOT, dot_ext, None));
    push_candidate(read_reg_sz_or_expand(
        HKEY_LOCAL_MACHINE,
        &format!(r"Software\Classes\{dot_ext}"),
        None,
    ));
    for (root, subkey) in [
        (
            HKEY_CURRENT_USER,
            format!(r"Software\Classes\{dot_ext}\OpenWithProgids"),
        ),
        (HKEY_CLASSES_ROOT, format!(r"{dot_ext}\OpenWithProgids")),
    ] {
        if let Ok(names) = list_reg_value_names_in(root, &subkey) {
            for name in names {
                push_candidate(Some(name));
            }
        }
    }

    for progid in candidates {
        if let Some(icon) =
            read_reg_sz_or_expand(HKEY_CLASSES_ROOT, &format!(r"{progid}\DefaultIcon"), None)
        {
            return icon;
        }
        if let Some(icon) = read_reg_sz_or_expand(
            HKEY_LOCAL_MACHINE,
            &format!(r"Software\Classes\{progid}\DefaultIcon"),
            None,
        ) {
            return icon;
        }
    }

    // 找不到原图标来源时使用系统通用空白文件图标，而不是应用图标
    GENERIC_FILE_ICON.to_string()
}

/// 清理旧版本为了保图标而写入的 `Software\Classes\.ext\DefaultIcon` 与状态。
/// 新方案改为把原图标写入按扩展名独立的 `Pylaios.Router.<ext>\DefaultIcon`，不再改动扩展名键图标。
#[cfg(windows)]
fn restore_file_type_icon(dot_ext: &str, undo: &mut Vec<UndoEntry>) -> Result<(), BridgeError> {
    let Some(written_icon) = read_reg_sz_string(ROUTER_TAKEOVER_ICON_STATE_KEY, Some(dot_ext))?
    else {
        return Ok(());
    };
    let icon_key = format!(r"Software\Classes\{dot_ext}\DefaultIcon");
    if read_reg_sz_string(&icon_key, None)?.as_deref() == Some(written_icon.as_str()) {
        tracked_delete(undo, &icon_key, None)?;
        delete_reg_key_if_empty(&icon_key)?;
    }
    tracked_delete(undo, ROUTER_TAKEOVER_ICON_STATE_KEY, Some(dot_ext))?;
    Ok(())
}

#[cfg(windows)]
fn user_choice_progid(dot_ext: &str) -> Result<Option<String>, BridgeError> {
    let key = format!(r"{FILE_EXTS_KEY}\{dot_ext}\UserChoice");
    if !reg_key_exists(&key)? {
        return Ok(None);
    }
    read_reg_sz_string(&key, Some("ProgId"))
}

/// 注册/更新单个扩展名的独立路由 ProgID，并写入从原文件类型继承的 `DefaultIcon`。
#[cfg(windows)]
fn write_router_ext_progid(
    ext_progid: &str,
    route_cmd: &str,
    icon: &str,
    undo: &mut Vec<UndoEntry>,
) -> Result<(), BridgeError> {
    let progid_key = format!(r"Software\Classes\{ext_progid}");
    tracked_write(undo, &progid_key, None, "Pylaios 智能路由")?;
    tracked_write(undo, &format!(r"{progid_key}\DefaultIcon"), None, icon)?;
    tracked_write(
        undo,
        &format!(r"{progid_key}\shell\open\command"),
        None,
        route_cmd,
    )?;
    Ok(())
}

/// 解绑时移除 Pylaios 为某个扩展名创建的独立路由 ProgID（逐值快照删除，失败可回滚）。
#[cfg(windows)]
fn remove_router_ext_progid(dot_ext: &str, undo: &mut Vec<UndoEntry>) -> Result<(), BridgeError> {
    let ext_progid = router_ext_progid(dot_ext);
    let base = format!(r"Software\Classes\{ext_progid}");
    let icon_key = format!(r"{base}\DefaultIcon");
    let shell_key = format!(r"{base}\shell");
    let open_key = format!(r"{shell_key}\open");
    let cmd_key = format!(r"{open_key}\command");

    if read_reg_raw(&cmd_key, None)?.is_some() {
        tracked_delete(undo, &cmd_key, None)?;
    }
    if read_reg_raw(&icon_key, None)?.is_some() {
        tracked_delete(undo, &icon_key, None)?;
    }
    if read_reg_raw(&base, None)?.is_some() {
        tracked_delete(undo, &base, None)?;
    }
    for key in [cmd_key, open_key, shell_key, icon_key, base] {
        delete_reg_key_if_empty(&key)?;
    }
    Ok(())
}

/// 仅删除完全空的（无子键、无值）注册表键，避免 `RegDeleteKeyW` 清理空壳时误伤残留配置。
#[cfg(windows)]
fn delete_reg_key_if_empty(subkey: &str) -> Result<(), BridgeError> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegDeleteKeyW, RegOpenKeyExW,
        RegQueryInfoKeyW,
    };
    use windows::core::{HSTRING, PWSTR};

    let subkey_h = HSTRING::from(subkey);
    let mut hkey = HKEY::default();
    let open_status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &subkey_h, 0, KEY_READ, &mut hkey) };
    if open_status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if open_status != ERROR_SUCCESS {
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: open_status.0,
        });
    }
    let mut subkey_count: u32 = 0;
    let mut value_count: u32 = 0;
    let info_status = unsafe {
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
    if info_status != ERROR_SUCCESS {
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: info_status.0,
        });
    }
    if subkey_count > 0 || value_count > 0 {
        return Ok(());
    }
    let del_status = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &subkey_h) };
    if del_status != ERROR_SUCCESS && del_status != ERROR_FILE_NOT_FOUND {
        return Err(BridgeError::Registry {
            key: subkey.to_string(),
            code: del_status.0,
        });
    }
    Ok(())
}

fn mru_with_letter_first(current_mru: &str, letter: char) -> String {
    let mut out = String::with_capacity(current_mru.len() + 1);
    out.push(letter);
    for c in current_mru.chars() {
        if !c.eq_ignore_ascii_case(&letter) {
            out.push(c);
        }
    }
    out
}

fn pick_unused_mru_letter(existing_names: &[String]) -> Option<char> {
    (b'a'..=b'z').map(char::from).find(|candidate| {
        !existing_names.iter().any(|name| {
            let mut chars = name.chars();
            chars.next().is_some_and(|c| c.eq_ignore_ascii_case(candidate)) && chars.next().is_none()
        })
    })
}

#[cfg(windows)]
fn read_mru_takeover_state(dot_ext: &str) -> Result<Option<MruTakeoverState>, BridgeError> {
    let Some(raw) = read_reg_sz_string(ROUTER_TAKEOVER_MRU_STATE_KEY, Some(dot_ext))? else {
        return Ok(None);
    };
    Ok(MruTakeoverState::decode(&raw))
}

/// 确保 `FileExts\.ext\OpenWithList` 的 `MRUList` 首位是 `pylaios.exe`。
///
/// Windows 在 `Software\Classes\.ext\OpenWithProgids` 里除本程序外还存在其它候选、
/// 且 `FileExts\.ext\OpenWithList\MRUList` 指向其它程序时，`AssocQueryString` / Explorer
/// 会优先采用旧 MRU 程序而不是 `.ext` 默认 ProgID，导致“接管看似写入成功但实际不生效”。
/// 这里只调整 MRU 顺序并记录原始快照，解绑时按快照还原。
#[cfg(windows)]
fn ensure_open_with_list_mru(
    dot_ext: &str,
    undo: &mut Vec<UndoEntry>,
) -> Result<(), BridgeError> {
    let owl_key = format!(r"{FILE_EXTS_KEY}\{dot_ext}\OpenWithList");
    let previous_state = read_mru_takeover_state(dot_ext)?;
    let mru_opt = read_reg_sz_string(&owl_key, Some("MRUList"))?;
    let current_mru = mru_opt.clone().unwrap_or_default();
    let names = list_reg_value_names(&owl_key)?;

    let mut existing_letter: Option<char> = None;
    for name in &names {
        let mut chars = name.chars();
        let Some(c) = chars.next() else {
            continue;
        };
        if chars.next().is_some() || !c.is_ascii_alphabetic() {
            continue;
        }
        if read_reg_sz_string(&owl_key, Some(name))?
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case(ROUTER_EXE_NAME))
        {
            existing_letter = Some(c);
            break;
        }
    }

    let (letter, owns_letter) = if let Some(c) = existing_letter {
        let owned = previous_state
            .as_ref()
            .is_some_and(|s| s.owns_letter && s.letter.eq_ignore_ascii_case(&c));
        (c, owned)
    } else if let Some(prev_letter) = previous_state.as_ref().map(|s| s.letter) {
        if previous_state.as_ref().is_some_and(|s| s.owns_letter)
            && read_reg_sz_string(&owl_key, Some(&prev_letter.to_string()))?.is_none()
        {
            (prev_letter, true)
        } else if let Some(free) = pick_unused_mru_letter(&names) {
            (free, true)
        } else {
            (prev_letter, true)
        }
    } else if let Some(free) = pick_unused_mru_letter(&names) {
        (free, true)
    } else {
        return Err(BridgeError::Win32 {
            op: "sync_router_ext_associations",
            detail: format!(
                "扩展名 {dot_ext} 的 OpenWithList 槽位已用尽，无法写入默认程序接管"
            ),
        });
    };
    let letter_str = letter.to_string();
    if !read_reg_sz_string(&owl_key, Some(&letter_str))?
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case(ROUTER_EXE_NAME))
    {
        tracked_write(undo, &owl_key, Some(&letter_str), ROUTER_EXE_NAME)?;
    }

    // 之前自己添加的槽位与本次选中的不同：清理旧槽位，避免残留重复条目。
    if let Some(prev) = &previous_state
        && prev.owns_letter
        && !prev.letter.eq_ignore_ascii_case(&letter)
    {
        let prev_letter_str = prev.letter.to_string();
        if read_reg_sz_string(&owl_key, Some(&prev_letter_str))?
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case(ROUTER_EXE_NAME))
        {
            tracked_delete(undo, &owl_key, Some(&prev_letter_str))?;
        }
    }

    let new_mru = mru_with_letter_first(&current_mru, letter);
    if mru_opt.as_deref() != Some(new_mru.as_str()) {
        tracked_write(undo, &owl_key, Some("MRUList"), &new_mru)?;
    }

    let state = match previous_state {
        Some(mut prev) => {
            prev.letter = letter;
            prev.owns_letter = owns_letter;
            prev.written_mru = new_mru.clone();
            prev
        }
        None => MruTakeoverState {
            letter,
            owns_letter,
            had_mru: mru_opt.is_some(),
            written_mru: new_mru.clone(),
            prev_mru: current_mru,
        },
    };
    let encoded = state.encode();
    if read_reg_sz_string(ROUTER_TAKEOVER_MRU_STATE_KEY, Some(dot_ext))?.as_deref()
        != Some(encoded.as_str())
    {
        tracked_write(
            undo,
            ROUTER_TAKEOVER_MRU_STATE_KEY,
            Some(dot_ext),
            &encoded,
        )?;
    }
    Ok(())
}

#[cfg(windows)]
fn restore_open_with_list_mru(
    dot_ext: &str,
    undo: &mut Vec<UndoEntry>,
) -> Result<(), BridgeError> {
    let Some(state) = read_mru_takeover_state(dot_ext)? else {
        if read_reg_raw(ROUTER_TAKEOVER_MRU_STATE_KEY, Some(dot_ext))?.is_some() {
            tracked_delete(undo, ROUTER_TAKEOVER_MRU_STATE_KEY, Some(dot_ext))?;
        }
        return Ok(());
    };
    let owl_key = format!(r"{FILE_EXTS_KEY}\{dot_ext}\OpenWithList");
    let current_mru = read_reg_sz_string(&owl_key, Some("MRUList"))?;
    if current_mru.as_deref() == Some(state.written_mru.as_str()) {
        if state.had_mru {
            if current_mru.as_deref() != Some(state.prev_mru.as_str()) {
                tracked_write(undo, &owl_key, Some("MRUList"), &state.prev_mru)?;
            }
        } else if current_mru.is_some() {
            tracked_delete(undo, &owl_key, Some("MRUList"))?;
        }
    }
    if state.owns_letter {
        let final_mru = read_reg_sz_string(&owl_key, Some("MRUList"))?.unwrap_or_default();
        let still_referenced = final_mru
            .chars()
            .any(|c| c.eq_ignore_ascii_case(&state.letter));
        let letter_str = state.letter.to_string();
        if !still_referenced
            && read_reg_sz_string(&owl_key, Some(&letter_str))?
                .as_deref()
                .is_some_and(|v| v.eq_ignore_ascii_case(ROUTER_EXE_NAME))
        {
            tracked_delete(undo, &owl_key, Some(&letter_str))?;
        }
    }
    if read_reg_raw(ROUTER_TAKEOVER_MRU_STATE_KEY, Some(dot_ext))?.is_some() {
        tracked_delete(undo, ROUTER_TAKEOVER_MRU_STATE_KEY, Some(dot_ext))?;
    }
    delete_reg_key_if_empty(&owl_key)?;
    Ok(())
}

/// 路由规则扩展名接管同步结果。
#[derive(Debug, Clone, Default)]
pub struct RouterExtSyncReport {
    /// 已在 HKCU 自动绑定为 Pylaios 路由 ProgID（双击即走 Pylaios 路由规则）的扩展名。
    pub auto_bound: Vec<String>,
    /// 已被 Windows `UserChoice` 锁定给其他应用的扩展名（已注册到「默认应用/打开方式」，需在系统设置中选一次 Pylaios）。
    pub locked_by_user_choice: Vec<String>,
    /// 本次从自动接管中移除并恢复原默认值的扩展名。
    pub unbound: Vec<String>,
}

/// 将路由规则中启用的文件扩展名同步注册到当前用户 HKCU：
/// 1. 注册共享 `HKCU\Software\Classes\Pylaios.Router`（兼容旧版 UserChoice；不带应用图标）与 `Applications\pylaios.exe`；
/// 2. 为每个扩展名注册独立 ProgID `Pylaios.Router.<ext>`，把原默认程序/旧备份/`OpenWithProgids` 候选的
///    `DefaultIcon` 复制到该 ProgID，使文件保持原文件类型图标；同步写入 `Capabilities\FileAssociations`、
///    `.ext\OpenWithProgids` 与 `Applications\pylaios.exe\SupportedTypes`；
/// 3. 对尚未被 Windows `UserChoice` 锁定的扩展名，写入 `HKCU\Software\Classes\.ext` 默认值为独立 ProgID，
///    同步把 `FileExts\.ext\OpenWithList\MRUList` 首位设为 `pylaios.exe`（否则旧 MRU 会覆盖默认 ProgID 导致接管不生效），
///    并把原默认值与 MRU 快照记录到 `HKCU\Software\Pylaios\RouterTakeover*`；
/// 4. 不再出现在 `extensions` 中的已接管扩展名（含旧版本未留下跟踪记录的遗留项）会被恢复或清理；
/// 5. 任一步失败时按写入前快照回滚本次已做的注册表修改。
#[cfg(windows)]
pub fn sync_router_ext_associations(
    exe_path: &Path,
    extensions: &[&str],
) -> Result<RouterExtSyncReport, BridgeError> {
    use std::collections::BTreeMap;

    let apply = |undo: &mut Vec<UndoEntry>| -> Result<RouterExtSyncReport, BridgeError> {
        let exe_str = exe_path.to_str().ok_or(BridgeError::InvalidExePath)?;
        if exe_str.is_empty() || exe_str.contains('"') || exe_str.contains('\0') {
            return Err(BridgeError::InvalidExePath);
        }
        let route_cmd = format!("\"{exe_str}\" route \"%1\"");
        let icon_val = format!("\"{exe_str}\",0");

        // 1. 注册 Pylaios.Router ProgId 与 Applications\pylaios.exe
        let progid_key = format!(r"Software\Classes\{ROUTER_PROGID}");
        tracked_write(undo, &progid_key, None, "Pylaios 智能路由")?;
        // 共享的 Pylaios.Router 不再携带应用 DefaultIcon：它只作为旧版 UserChoice 的兼容入口，
// 使用通用文件图标而不让被接管文件显示成 Pylaios 应用图标。各扩展名的原文件图标由
// 独立的 Pylaios.Router.<ext>\DefaultIcon 提供；Pylaios 应用自身图标由
// Applications\pylaios.exe\DefaultIcon 与 Capabilities\ApplicationIcon 提供。
        tracked_write(
            undo,
            &format!(r"{progid_key}\DefaultIcon"),
            None,
            GENERIC_FILE_ICON,
        )?;
        tracked_write(
            undo,
            &format!(r"{progid_key}\shell\open\command"),
            None,
            &route_cmd,
        )?;

        let app_key = r"Software\Classes\Applications\pylaios.exe";
        tracked_write(undo, app_key, Some("FriendlyAppName"), "Pylaios")?;
        tracked_write(
            undo,
            &format!(r"{app_key}\DefaultIcon"),
            None,
            &icon_val,
        )?;
        tracked_write(
            undo,
            &format!(r"{app_key}\shell\open\command"),
            None,
            &route_cmd,
        )?;

        let cap_key = r"Software\Pylaios\Capabilities";
        let cap_assoc_key = r"Software\Pylaios\Capabilities\FileAssociations";
        tracked_write(undo, cap_key, Some("ApplicationName"), "Pylaios")?;
        tracked_write(
            undo,
            cap_key,
            Some("ApplicationDescription"),
            "Pylaios 现代应用选择器与本地意图路由器",
        )?;
        tracked_write(undo, cap_key, Some("ApplicationIcon"), &icon_val)?;
        tracked_write(
            undo,
            r"Software\RegisteredApplications",
            Some("Pylaios"),
            cap_key,
        )?;

        // 2. 规范化扩展名（忽略 folder 伪扩展名及非法值）
        let mut seen = HashSet::new();
        let mut normalized = Vec::new();
        for raw in extensions {
            let clean = raw.trim().trim_start_matches('.').to_ascii_lowercase();
            if clean.is_empty() || clean == "folder" {
                continue;
            }
            if let Ok(dot_ext) = normalize_ext(&clean)
                && seen.insert(dot_ext.clone())
            {
                normalized.push(dot_ext);
            }
        }
        let new_set: HashSet<&str> = normalized.iter().map(String::as_str).collect();

        // 3. 读取此前已接管的扩展名及其原始默认值；非 REG_SZ 的旧值也纳入清理
        let mut tracked: BTreeMap<String, String> = BTreeMap::new();
        for name in list_reg_value_names(ROUTER_TAKEOVER_TRACKING_KEY)? {
            let prev =
                read_reg_sz_string(ROUTER_TAKEOVER_TRACKING_KEY, Some(&name))?.unwrap_or_default();
            tracked.insert(name, prev);
        }

        // 旧版本可能只写了 Capabilities\FileAssociations 与 .ext 默认值而没有 RouterTakeover 记录，
        // 这类遗留接管必须通过 Capabilities 反向枚举出来，否则规则删除后仍会永久劫持默认程序。
        let mut stale_legacy: Vec<String> = Vec::new();
        for name in list_reg_value_names(cap_assoc_key)? {
            let norm = name.trim().to_ascii_lowercase();
            if norm.is_empty() || new_set.contains(norm.as_str()) {
                continue;
            }
            if tracked.keys().any(|k| k.eq_ignore_ascii_case(&name)) {
                continue;
            }
            if read_reg_sz_string(cap_assoc_key, Some(&name))?
                .as_deref()
                .is_some_and(is_router_assoc_progid)
            {
                stale_legacy.push(name);
            }
        }

        let mut report = RouterExtSyncReport::default();

        // 4. 解绑不再需要的扩展名并恢复原始默认值 / 旧 MRU 状态
        for (dot_ext, prev_default) in &tracked {
            let dot_lower = dot_ext.to_ascii_lowercase();
            if new_set.contains(dot_lower.as_str()) {
                continue;
            }
            let ext_class_key = format!(r"Software\Classes\{dot_ext}");
            let open_with_key = format!(r"{ext_class_key}\OpenWithProgids");
            // 仅当当前默认值确实仍由 Pylaios 接管时才恢复，避免覆盖用户后来手动改选的默认程序
            //（例如该扩展名曾因 UserChoice 锁定而未改写默认值）。
            let current_default = read_reg_sz_string(&ext_class_key, None)?;
            if current_default
                .as_deref()
                .is_some_and(is_router_assoc_progid)
            {
                // 旧版本把原默认值写在 `.ext\PylaiosPrevDefault`，新版本写在 RouterTakeover；
                // 新版清单为空时回退读取旧备份，避免解绑时丢失原默认程序。
                let legacy_prev = read_reg_sz_string(&ext_class_key, Some("PylaiosPrevDefault"))?
                    .filter(|v| !v.is_empty() && !is_router_assoc_progid(v));
                if !prev_default.is_empty() {
                    tracked_write(undo, &ext_class_key, None, prev_default)?;
                } else if let Some(legacy_prev) = legacy_prev {
                    tracked_write(undo, &ext_class_key, None, &legacy_prev)?;
                } else {
                    tracked_delete(undo, &ext_class_key, None)?;
                }
            }
            // 清理旧版本遗留的仅写备份值
            if read_reg_raw(&ext_class_key, Some("PylaiosPrevDefault"))?.is_some() {
                tracked_delete(undo, &ext_class_key, Some("PylaiosPrevDefault"))?;
            }
            let ext_progid = router_ext_progid(dot_ext);
            tracked_delete(undo, &open_with_key, Some(ROUTER_PROGID))?;
            tracked_delete(undo, &open_with_key, Some(&ext_progid))?;
            tracked_delete(undo, cap_assoc_key, Some(dot_ext))?;
            tracked_delete(undo, ROUTER_SUPPORTED_TYPES_KEY, Some(dot_ext))?;
            restore_open_with_list_mru(dot_ext, undo)?;
            restore_file_type_icon(dot_ext, undo)?;
            // 若用户曾在系统“默认应用”中显式选择了该独立 ProgID，UserChoice 仍会引用它；
            // 解绑规则时保留 ProgID 注册，避免系统默认程序指向不存在的类导致双击失效。
            if !user_choice_progid(dot_ext)?
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case(&ext_progid))
            {
                remove_router_ext_progid(dot_ext, undo)?;
            }
            tracked_delete(undo, ROUTER_TAKEOVER_TRACKING_KEY, Some(dot_ext))?;
            report.unbound.push(dot_ext.clone());
        }

        // 4.1 清理没有跟踪记录的旧版遗留接管项
        for dot_ext in stale_legacy {
            let ext_class_key = format!(r"Software\Classes\{dot_ext}");
            let open_with_key = format!(r"{ext_class_key}\OpenWithProgids");
            if read_reg_sz_string(&ext_class_key, None)?
                .as_deref()
                .is_some_and(is_router_assoc_progid)
            {
                let legacy_prev = read_reg_sz_string(&ext_class_key, Some("PylaiosPrevDefault"))?
                    .filter(|v| !v.is_empty() && !is_router_assoc_progid(v));
                if let Some(prev) = legacy_prev {
                    tracked_write(undo, &ext_class_key, None, &prev)?;
                } else {
                    tracked_delete(undo, &ext_class_key, None)?;
                }
            }
            if read_reg_raw(&ext_class_key, Some("PylaiosPrevDefault"))?.is_some() {
                tracked_delete(undo, &ext_class_key, Some("PylaiosPrevDefault"))?;
            }
            let ext_progid = router_ext_progid(&dot_ext);
            tracked_delete(undo, &open_with_key, Some(ROUTER_PROGID))?;
            tracked_delete(undo, &open_with_key, Some(&ext_progid))?;
            tracked_delete(undo, cap_assoc_key, Some(&dot_ext))?;
            tracked_delete(undo, ROUTER_SUPPORTED_TYPES_KEY, Some(&dot_ext))?;
            restore_open_with_list_mru(&dot_ext, undo)?;
            restore_file_type_icon(&dot_ext, undo)?;
            if !user_choice_progid(&dot_ext)?
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case(&ext_progid))
            {
                remove_router_ext_progid(&dot_ext, undo)?;
            }
            tracked_delete(undo, ROUTER_TAKEOVER_TRACKING_KEY, Some(&dot_ext))?;
            report.unbound.push(dot_ext);
        }

        // 5. 绑定当前启用的扩展名（含被 UserChoice 锁定的扩展名：仅登记到打开方式，不改默认值）
        for dot_ext in &normalized {
            let ext_class_key = format!(r"Software\Classes\{dot_ext}");
            let open_with_key = format!(r"{ext_class_key}\OpenWithProgids");

            let has_other_user_choice = user_choice_progid(dot_ext)?
                .as_deref()
                .is_some_and(|prog| !prog.is_empty() && !is_router_assoc_progid(prog));

            let current_default = read_reg_sz_string(&ext_class_key, None)?;
            let current_default = current_default
                .filter(|cur| !cur.is_empty() && !is_router_assoc_progid(cur));
            let original_for_icon = current_default.clone();
            // 清理旧版本写入的 `.ext\DefaultIcon` 兼容状态，新方案不再改动扩展名键图标。
            restore_file_type_icon(dot_ext, undo)?;

            // 所有被登记的扩展名都写入接管清单，确保规则删除后能完整清理打开方式注册；
            // 清单值为接管前的默认 ProgId（空字符串表示接管前无默认值）。
            if tracked.contains_key(dot_ext) {
                if !has_other_user_choice
                    && let Some(cur) = current_default
                {
                    // 被接管期间用户手动改了默认值：更新备份为最新原值
                    tracked_write(
                        undo,
                        ROUTER_TAKEOVER_TRACKING_KEY,
                        Some(dot_ext),
                        &cur,
                    )?;
                }
            } else {
                // 从旧版无跟踪接管升级时，旧版可能在 .ext\PylaiosPrevDefault 留有原始默认值
                let legacy_prev = read_reg_sz_string(&ext_class_key, Some("PylaiosPrevDefault"))?
                    .filter(|v| !v.is_empty() && !is_router_assoc_progid(v));
                let original = current_default.or(legacy_prev).unwrap_or_default();
                tracked_write(
                    undo,
                    ROUTER_TAKEOVER_TRACKING_KEY,
                    Some(dot_ext),
                    &original,
                )?;
            }

            // 每个扩展名使用独立 ProgID，携带从原默认程序复制来的文件图标，避免所有被接管文件
            // 都显示 Pylaios 应用图标。
            let ext_progid = router_ext_progid(dot_ext);
            let icon = resolve_file_type_icon(dot_ext, original_for_icon.as_deref());
            write_router_ext_progid(&ext_progid, &route_cmd, &icon, undo)?;
            // 清理旧版本共享 ProgID 在打开方式/能力表中的登记，切换到带原图标的独立 ProgID。
            tracked_delete(undo, &open_with_key, Some(ROUTER_PROGID))?;
            tracked_write(undo, &open_with_key, Some(&ext_progid), "")?;
            tracked_write(undo, cap_assoc_key, Some(dot_ext), &ext_progid)?;
            tracked_write(undo, ROUTER_SUPPORTED_TYPES_KEY, Some(dot_ext), "")?;

            if has_other_user_choice {
                report.locked_by_user_choice.push(dot_ext.clone());
                continue;
            }

            tracked_write(undo, &ext_class_key, None, &ext_progid)?;
            // 仅写 .ext 默认值还不够：若 FileExts\.ext\OpenWithList 的旧 MRU 指向其它程序，
            // Windows Shell 会优先采用该 MRU，导致双击仍打开旧程序。必须把 pylaios.exe 放到 MRU 首位。
            ensure_open_with_list_mru(dot_ext, undo)?;
            report.auto_bound.push(dot_ext.clone());
        }

        Ok(report)
    };

    let mut undo: Vec<UndoEntry> = Vec::new();
    match apply(&mut undo) {
        Ok(report) => {
            if !report.auto_bound.is_empty()
                || !report.unbound.is_empty()
                || !report.locked_by_user_choice.is_empty()
            {
                unsafe {
                    windows::Win32::UI::Shell::SHChangeNotify(
                        windows::Win32::UI::Shell::SHCNE_ASSOCCHANGED,
                        windows::Win32::UI::Shell::SHCNF_IDLIST,
                        None,
                        None,
                    );
                }
            }
            Ok(report)
        }
        Err(err) => {
            let mut rollback_errors = Vec::new();
            for (subkey, value_name, prev) in undo.iter().rev() {
                if let Err(rb) = restore_reg_value(subkey, value_name.as_deref(), prev.as_ref()) {
                    rollback_errors.push(rb.to_string());
                }
            }
            if rollback_errors.is_empty() {
                Err(err)
            } else {
                Err(BridgeError::RollbackFailed {
                    operation: err.to_string(),
                    rollback: rollback_errors.join("; "),
                })
            }
        }
    }
}

#[cfg(not(windows))]
pub fn sync_router_ext_associations(
    _exe_path: &Path,
    _extensions: &[&str],
) -> Result<RouterExtSyncReport, BridgeError> {
    Ok(RouterExtSyncReport::default())
}

#[cfg(windows)]
fn read_reg_sz_string(subkey: &str, value_name: Option<&str>) -> Result<Option<String>, BridgeError> {
    use windows::Win32::System::Registry::REG_SZ;

    let Some(raw) = read_reg_raw(subkey, value_name)? else {
        return Ok(None);
    };
    if raw.value_type != REG_SZ.0 {
        return Ok(None);
    }
    if raw.data.len() < 2 {
        return Ok(Some(String::new()));
    }
    let words: Vec<u16> = raw
        .data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    let trimmed = words
        .iter()
        .position(|&w| w == 0)
        .map(|pos| &words[..pos])
        .unwrap_or(&words);
    Ok(Some(String::from_utf16_lossy(trimmed)))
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

    #[test]
    fn mru_letter_is_moved_to_front_without_duplicates() {
        assert_eq!(mru_with_letter_first("a", 'b'), "ba");
        assert_eq!(mru_with_letter_first("abc", 'b'), "bac");
        assert_eq!(mru_with_letter_first("", 'c'), "c");
        assert_eq!(mru_with_letter_first("A", 'a'), "a");
    }

    #[test]
    fn detects_router_owned_progids_for_icon_source_filtering() {
        assert!(is_router_owned_progid("Pylaios.Router"));
        assert!(is_router_owned_progid("pylaios.router.d"));
        assert!(is_router_owned_progid(r"Applications\pylaios.exe"));
        assert!(!is_router_owned_progid("winc.D"));
        assert!(!is_router_owned_progid("txtfile"));
    }

    #[test]
    fn per_extension_router_progid_is_stable_and_bounded() {
        assert_eq!(router_ext_progid(".d"), "Pylaios.Router.d");
        assert_eq!(router_ext_progid("MKV"), "Pylaios.Router.mkv");
        let long = router_ext_progid(".abcdefghijklmnopqrstuvwxyz123456");
        assert!(long.starts_with("Pylaios.Router.x"));
        assert!(long.len() <= 39);
        assert_eq!(long, router_ext_progid(".abcdefghijklmnopqrstuvwxyz123456"));
        assert_ne!(long, router_ext_progid(".abcdefghijklmnopqrstuvwxyz123457"));
    }

    #[test]
    fn picks_first_unused_openwithlist_letter() {
        let names = vec!["a".to_string(), "b".to_string(), "MRUList".to_string()];
        assert_eq!(pick_unused_mru_letter(&names), Some('c'));
        let all: Vec<String> = (b'a'..=b'z').map(|b| (b as char).to_string()).collect();
        assert_eq!(pick_unused_mru_letter(&all), None);
    }

    #[test]
    fn mru_takeover_state_roundtrips() {
        let state = MruTakeoverState {
            letter: 'b',
            owns_letter: true,
            had_mru: true,
            written_mru: "ba".into(),
            prev_mru: "a".into(),
        };
        let raw = state.encode();
        assert_eq!(raw, "b|1|1|ba|a");
        assert_eq!(MruTakeoverState::decode(&raw), Some(state));

        let no_prev = MruTakeoverState {
            letter: 'a',
            owns_letter: false,
            had_mru: false,
            written_mru: "a".into(),
            prev_mru: String::new(),
        };
        assert_eq!(
            MruTakeoverState::decode(&no_prev.encode()),
            Some(no_prev)
        );
        assert_eq!(MruTakeoverState::decode("bad"), None);
    }
}
