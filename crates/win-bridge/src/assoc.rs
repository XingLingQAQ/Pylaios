//! Windows 原生文件关联推荐查询：
//! 直接调用 Shell API `SHAssocEnumHandlers(ext, ASSOC_FILTER_RECOMMENDED)` 获取微软官方
//! 认证的推荐处理器（含用户历史 MRU、OpenWithProgids、SupportedTypes 与 MSIX 关联），
//! 并读取 `HKCR\.ext\PerceivedType` 作为系统感知大类提示。

/// Windows 原生文件扩展名推荐结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowsExtRecommendations {
    /// 规范化后的推荐程序路径（小写、去 `\\?\` 前缀、反斜杠统一），按 Windows 返回顺序排列。
    pub recommended_exe_paths: Vec<String>,
    /// 推荐程序的 UI 显示名（小写），用于匹配 UWP/MSIX 或路径与快捷方式略有不同的应用。
    pub recommended_ui_names: Vec<String>,
    /// `HKCR\.ext` 的 `PerceivedType`（如 `"text"`, `"image"`, `"video"`, `"audio"`, `"compressed"`, `"document"`）。
    pub perceived_type: Option<String>,
}

/// 规范化 Windows 路径用于跨源匹配（去 `\\?\` 前缀、`/` 转 `\`、ASCII 小写）。
pub fn normalize_windows_path_str(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let without_prefix = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    without_prefix.replace('/', "\\").to_ascii_lowercase()
}

/// 查询指定扩展名（可带或不带前导 `.`）的 Windows 原生推荐程序列表。
/// 失败或非 Windows 平台时安全降级返回空结果，绝不阻塞选择器弹窗。
pub fn query_windows_ext_recommendations(ext: &str) -> WindowsExtRecommendations {
    let clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if clean.is_empty()
        || clean.len() > 32
        || !clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return WindowsExtRecommendations::default();
    }

    #[cfg(not(windows))]
    {
        let _ = clean;
        WindowsExtRecommendations::default()
    }

    #[cfg(windows)]
    {
        win_impl::query_windows_ext_recommendations_win(&format!(".{clean}"))
    }
}

#[cfg(windows)]
mod win_impl {
    use super::{WindowsExtRecommendations, normalize_windows_path_str};
    use std::collections::HashSet;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
    use windows::Win32::UI::Shell::{ASSOC_FILTER_RECOMMENDED, IAssocHandler, SHAssocEnumHandlers};
    use windows::core::{PCWSTR, PWSTR};

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn take_co_string(raw: PWSTR) -> Option<String> {
        if raw.is_null() {
            return None;
        }
        let s = unsafe { raw.to_string().ok() };
        unsafe {
            CoTaskMemFree(Some(raw.0.cast()));
        }
        s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
    }

    fn read_perceived_type(dot_ext: &str) -> Option<String> {
        let subkey = to_wide_null(dot_ext);
        let value_name = to_wide_null("PerceivedType");
        let mut buf = [0u16; 64];
        let mut bytes = (buf.len() * std::mem::size_of::<u16>()) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CLASSES_ROOT,
                PCWSTR(subkey.as_ptr()),
                PCWSTR(value_name.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if status.is_err() || bytes < 2 {
            return None;
        }
        let u16_len = (bytes as usize / 2).saturating_sub(1);
        let s = String::from_utf16_lossy(&buf[..u16_len]).trim().to_ascii_lowercase();
        (!s.is_empty()).then_some(s)
    }

    pub(super) fn query_windows_ext_recommendations_win(dot_ext: &str) -> WindowsExtRecommendations {
        let mut out = WindowsExtRecommendations {
            perceived_type: read_perceived_type(dot_ext),
            ..Default::default()
        };

        let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let should_uninit = com_hr.is_ok();

        let ext_w = to_wide_null(dot_ext);
        let enum_res = unsafe { SHAssocEnumHandlers(PCWSTR(ext_w.as_ptr()), ASSOC_FILTER_RECOMMENDED) };
        if let Ok(enumerator) = enum_res {
            let mut seen_paths = HashSet::new();
            let mut seen_names = HashSet::new();
            let mut batch: [Option<IAssocHandler>; 1] = [None];
            let mut count = 0usize;

            while count < 32 {
                let mut fetched = 0u32;
                let hr = unsafe { enumerator.Next(&mut batch, Some(&mut fetched)) };
                if hr.is_err() || fetched == 0 {
                    break;
                }
                count += 1;
                if let Some(handler) = batch[0].take() {
                    if let Ok(raw_path) = unsafe { handler.GetName() }
                        && let Some(path_str) = take_co_string(raw_path)
                    {
                        let norm = normalize_windows_path_str(&path_str);
                        if !norm.is_empty() && seen_paths.insert(norm.clone()) {
                            out.recommended_exe_paths.push(norm);
                        }
                    }
                    if let Ok(raw_ui) = unsafe { handler.GetUIName() }
                        && let Some(ui_str) = take_co_string(raw_ui)
                    {
                        let lower = ui_str.to_ascii_lowercase();
                        if !lower.is_empty() && seen_names.insert(lower.clone()) {
                            out.recommended_ui_names.push(lower);
                        }
                    }
                }
            }
        }

        if should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_windows_path_handles_prefix_and_slashes() {
        assert_eq!(
            normalize_windows_path_str(r#"\\?\C:/Program Files/Google/Chrome/chrome.exe"#),
            r"c:\program files\google\chrome\chrome.exe"
        );
    }

    #[test]
    fn invalid_ext_returns_empty_without_panic() {
        assert_eq!(
            query_windows_ext_recommendations(""),
            WindowsExtRecommendations::default()
        );
        assert_eq!(
            query_windows_ext_recommendations("../bad"),
            WindowsExtRecommendations::default()
        );
    }
}
