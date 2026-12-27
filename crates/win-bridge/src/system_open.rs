//! Windows 系统默认程序回退支持。
//!
//! 当 Pylaios 路由没有命中任何规则时，如果系统已经为文件类型/URL 协议记住默认应用，
//! 且默认程序不是 Pylaios 自身（避免从 `Pylaios.Router` 递归回到 `route`），
//! 则直接通过 Shell 调用系统默认应用打开目标。

use crate::BridgeError;
use std::path::Path;

/// 判断 Shell 关联命令所指向的可执行文件是否就是 Pylaios 自身。
///
/// 兼容带引号/不带引号的命令路径，并同时比对固定的 `pylaios.exe` 名称与当前进程名，
/// 避免默认回退再次调用 `pylaios.exe route` 造成递归弹窗。
fn command_targets_pylaios(command: &str) -> bool {
    let trimmed = command.trim();
    let exe = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        trimmed.split_whitespace().next().unwrap_or("")
    };
    if exe.is_empty() {
        return false;
    }
    let Some(file_name) = Path::new(exe).file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if file_name.eq_ignore_ascii_case("pylaios.exe") {
        return true;
    }
    std::env::current_exe()
        .ok()
        .and_then(|cur| cur.file_name().map(|n| n.to_os_string()))
        .and_then(|name| name.to_str().map(str::to_string))
        .is_some_and(|current_name| file_name.eq_ignore_ascii_case(&current_name))
}

#[cfg(windows)]
fn query_system_default_command(assoc: &str) -> Option<String> {
    use windows::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_COMMAND, AssocQueryStringW};
    use windows::core::{PCWSTR, PWSTR};

    let assoc_w = crate::to_wide_null(assoc);
    let verb_w = crate::to_wide_null("open");
    let mut buf = vec![0u16; 8192];
    let mut len = buf.len() as u32;
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_COMMAND,
            PCWSTR(assoc_w.as_ptr()),
            PCWSTR(verb_w.as_ptr()),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    if hr.is_err() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let command = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    (!command.is_empty()).then_some(command)
}

/// 系统是否为该文件/目录提供了可用的默认打开程序，且该程序不是 Pylaios 自身。
pub fn has_system_default_handler(target: &Path) -> bool {
    #[cfg(not(windows))]
    {
        let _ = target;
        false
    }
    #[cfg(windows)]
    {
        // 目录的默认行为是交给资源管理器打开，不存在 Pylaios 递归风险
        if target.is_dir() {
            return true;
        }
        let Some(raw) = target.to_str() else {
            return false;
        };
        query_system_default_command(raw)
            .is_some_and(|command| !command_targets_pylaios(&command))
    }
}

/// 系统是否为 `http`/`https` URL 配置了可用的默认浏览器，且不是 Pylaios 自身。
pub fn has_system_default_url_handler(url: &str) -> bool {
    #[cfg(not(windows))]
    {
        let _ = url;
        false
    }
    #[cfg(windows)]
    {
        let lower = url.trim().to_ascii_lowercase();
        let scheme = if lower.starts_with("https://") {
            "https"
        } else if lower.starts_with("http://") {
            "http"
        } else {
            return false;
        };
        query_system_default_command(scheme)
            .is_some_and(|command| !command_targets_pylaios(&command))
    }
}

/// 用系统默认程序打开单个目标（文件路径或 URL）。
pub fn open_with_system_default(target: &str, elevate: bool) -> Result<(), BridgeError> {
    #[cfg(not(windows))]
    {
        let _ = (target, elevate);
        Err(BridgeError::UnsupportedPlatform)
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, PCWSTR};

        let verb = HSTRING::from(if elevate { "runas" } else { "open" });
        let file = HSTRING::from(target);
        let result = unsafe {
            ShellExecuteW(
                HWND::default(),
                &verb,
                &file,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (result.0 as isize) <= 32 {
            return Err(BridgeError::Win32 {
                op: "ShellExecuteW(system default open)",
                detail: format!("返回码 {}，目标: {target}", result.0 as isize),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_pylaios_commands_for_recursion_guard() {
        assert!(command_targets_pylaios(
            r#""D:\Project\OpenFlow\target\release\pylaios.exe" route "%1""#
        ));
        assert!(command_targets_pylaios(
            r#"C:\Tools\Pylaios.exe route "%1""#
        ));
        assert!(!command_targets_pylaios(
            r#""C:\Windows\System32\notepad.exe" "%1""#
        ));
        assert!(!command_targets_pylaios(
            r#""C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe" --single-argument %1"#
        ));
        assert!(!command_targets_pylaios(""));
    }
}