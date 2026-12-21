use crate::BridgeError;
use std::path::Path;

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "Pylaios";

/// 无损保存 `HKCU\...\Run\Pylaios` 的原始注册表值（含类型与原始字节），用于事务回滚。
#[derive(Debug, Clone)]
pub struct AutostartSnapshot {
    #[cfg(windows)]
    raw: Option<crate::progid::RawRegValue>,
}

fn build_autostart_command(exe_path: &Path) -> Result<String, BridgeError> {
    let exe_str = exe_path.to_str().ok_or(BridgeError::InvalidExePath)?;
    if exe_str.is_empty() || exe_str.contains('"') || exe_str.contains('\0') {
        return Err(BridgeError::InvalidExePath);
    }
    Ok(format!("\"{exe_str}\" daemon"))
}

/// 捕获当前用户 `HKCU\...\Run\Pylaios` 的原始快照（保留已有旧路径或非 REG_SZ 值）。
#[cfg(windows)]
pub fn capture_autostart_snapshot() -> Result<AutostartSnapshot, BridgeError> {
    let raw = crate::progid::read_reg_raw(RUN_SUBKEY, Some(RUN_VALUE_NAME))?;
    Ok(AutostartSnapshot { raw })
}

#[cfg(not(windows))]
pub fn capture_autostart_snapshot() -> Result<AutostartSnapshot, BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

/// 将 `HKCU\...\Run\Pylaios` 无损恢复到此前捕获的快照状态。
#[cfg(windows)]
pub fn restore_autostart_snapshot(snapshot: &AutostartSnapshot) -> Result<(), BridgeError> {
    crate::progid::restore_reg_value(RUN_SUBKEY, Some(RUN_VALUE_NAME), snapshot.raw.as_ref())
}

#[cfg(not(windows))]
pub fn restore_autostart_snapshot(_snapshot: &AutostartSnapshot) -> Result<(), BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

/// 检测当前用户 `HKCU\...\Run\Pylaios` 是否已指向当前可执行文件的守护进程模式。
#[cfg(windows)]
pub fn is_autostart_enabled(exe_path: &Path) -> bool {
    let Ok(expected) = build_autostart_command(exe_path) else {
        return false;
    };
    read_run_value().as_deref() == Some(expected.as_str())
}

#[cfg(not(windows))]
pub fn is_autostart_enabled(_exe_path: &Path) -> bool {
    false
}

/// 开启或关闭当前用户（HKCU）登录自启动 Pylaios 守护进程。
#[cfg(windows)]
pub fn set_autostart_enabled(exe_path: &Path, enabled: bool) -> Result<(), BridgeError> {
    if enabled {
        let cmd = build_autostart_command(exe_path)?;
        crate::progid::write_reg_sz(RUN_SUBKEY, Some(RUN_VALUE_NAME), &cmd)
    } else {
        crate::progid::delete_reg_value(RUN_SUBKEY, Some(RUN_VALUE_NAME))
    }
}

#[cfg(not(windows))]
pub fn set_autostart_enabled(_exe_path: &Path, _enabled: bool) -> Result<(), BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

#[cfg(windows)]
fn read_run_value() -> Option<String> {
    use windows::Win32::System::Registry::REG_SZ;

    let raw = crate::progid::read_reg_raw(RUN_SUBKEY, Some(RUN_VALUE_NAME))
        .ok()
        .flatten()?;
    if raw.value_type != REG_SZ.0 || raw.data.is_empty() || !raw.data.len().is_multiple_of(2) {
        return None;
    }
    let (chunks, remainder) = raw.data.as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let u16s: Vec<u16> = chunks.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let trimmed = match u16s.iter().position(|&c| c == 0) {
        Some(pos) => &u16s[..pos],
        None => &u16s,
    };
    String::from_utf16(trimmed).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_quoted_daemon_autostart_command() {
        let cmd = build_autostart_command(Path::new(r"C:\Program Files\Pylaios\pylaios.exe"))
            .unwrap();
        assert_eq!(cmd, r#""C:\Program Files\Pylaios\pylaios.exe" daemon"#);
    }
}
