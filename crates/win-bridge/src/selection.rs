use crate::BridgeError;
use std::path::PathBuf;

/// 抓取当前前台 Windows 资源管理器活动标签页中选中的所有本地文件/文件夹路径（无损 UTF-16 宽字符）。
#[cfg(windows)]
pub fn capture_foreground_explorer_selection() -> Result<Vec<PathBuf>, BridgeError> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize, IServiceProvider,
    };
    use windows::Win32::System::SystemServices::SFGAO_FILESYSTEM;
    use windows::Win32::UI::Shell::{
        IFolderView2, IShellBrowser, IShellItemArray, IShellWindows, IWebBrowserApp,
        SID_STopLevelBrowser, SIGDN_FILESYSPATH, ShellWindows,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GA_ROOT, GetAncestor, GetForegroundWindow, IsWindowVisible,
    };
    use windows::core::{Interface, PCWSTR, VARIANT, w};

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let need_uninit = if hr.is_ok() {
        true
    } else if hr == RPC_E_CHANGED_MODE {
        false
    } else {
        return Err(BridgeError::Win32 {
            op: "CoInitializeEx",
            detail: hr.message(),
        });
    };
    let _com_guard = ComGuard(need_uninit);

    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return Err(BridgeError::NoExplorerSelection);
    }
    let fg_root = unsafe { GetAncestor(fg, GA_ROOT) };
    let target_hwnd = if fg_root.0.is_null() { fg } else { fg_root };

    // 在 Windows 11 多标签资源管理器（CabinetWClass）中，Z 序最顶层的 ShellTabWindowClass 子窗口即为当前活动标签页。
    // Windows 10 单标签资源管理器同样拥有唯一的 ShellTabWindowClass 子窗口。
    let active_tab_hwnd = unsafe {
        FindWindowExW(
            target_hwnd,
            HWND::default(),
            w!("ShellTabWindowClass"),
            PCWSTR::null(),
        )
    }
    .ok()
    .filter(|h| !h.0.is_null());

    let shell_windows: IShellWindows =
        unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_ALL) }.map_err(|e| {
            BridgeError::Win32 {
                op: "CoCreateInstance(ShellWindows)",
                detail: e.to_string(),
            }
        })?;

    let count = unsafe { shell_windows.Count() }.map_err(|e| BridgeError::Win32 {
        op: "IShellWindows::Count",
        detail: e.to_string(),
    })?;

    let mut matched_browsers: Vec<IShellBrowser> = Vec::new();
    for idx in 0..count {
        let var_idx = VARIANT::from(idx);
        let Ok(disp) = (unsafe { shell_windows.Item(&var_idx) }) else {
            continue;
        };
        let Ok(browser_app) = disp.cast::<IWebBrowserApp>() else {
            continue;
        };
        let Ok(raw_hwnd) = (unsafe { browser_app.HWND() }) else {
            continue;
        };
        let win_hwnd = HWND(raw_hwnd.0 as *mut _);
        if win_hwnd != target_hwnd {
            continue;
        }

        let Ok(sp) = disp.cast::<IServiceProvider>() else {
            continue;
        };
        let Ok(shell_browser) =
            (unsafe { sp.QueryService::<IShellBrowser>(&SID_STopLevelBrowser) })
        else {
            continue;
        };

        let Ok(tab_hwnd) = (unsafe { shell_browser.GetWindow() }) else {
            continue;
        };

        if let Some(expected_tab) = active_tab_hwnd {
            if tab_hwnd != expected_tab {
                continue;
            }
        } else if !unsafe { IsWindowVisible(tab_hwnd) }.as_bool() {
            continue;
        }

        matched_browsers.push(shell_browser);
    }

    let active_browser = match matched_browsers.len() {
        0 => return Err(BridgeError::NoExplorerSelection),
        1 => matched_browsers.pop().unwrap(),
        n => return Err(BridgeError::AmbiguousExplorerTab(n)),
    };

    let shell_view = unsafe { active_browser.QueryActiveShellView() }.map_err(|e| {
        BridgeError::Win32 {
            op: "IShellBrowser::QueryActiveShellView",
            detail: e.to_string(),
        }
    })?;
    let folder_view = shell_view.cast::<IFolderView2>().map_err(|e| BridgeError::Win32 {
        op: "IShellView::cast(IFolderView2)",
        detail: e.to_string(),
    })?;
    let items: IShellItemArray = unsafe { folder_view.GetSelection(false) }.map_err(|e| {
        BridgeError::Win32 {
            op: "IFolderView2::GetSelection",
            detail: e.to_string(),
        }
    })?;
    let item_count = unsafe { items.GetCount() }.map_err(|e| BridgeError::Win32 {
        op: "IShellItemArray::GetCount",
        detail: e.to_string(),
    })?;
    if item_count == 0 {
        return Err(BridgeError::NoExplorerSelection);
    }

    let mut paths = Vec::with_capacity(item_count as usize);
    for i in 0..item_count {
        let item = unsafe { items.GetItemAt(i) }.map_err(|e| BridgeError::Win32 {
            op: "IShellItemArray::GetItemAt",
            detail: e.to_string(),
        })?;
        // 明确区分虚拟壳层节点（如“此电脑”/“回收站”）与真实文件系统对象：
        // 仅跳过非 SFGAO_FILESYSTEM 的虚拟节点；真实文件系统项路径获取失败必须报错，绝不静默丢项。
        let attrs = unsafe { item.GetAttributes(SFGAO_FILESYSTEM) }.map_err(|e| {
            BridgeError::Win32 {
                op: "IShellItem::GetAttributes",
                detail: e.to_string(),
            }
        })?;
        if (attrs.0 & SFGAO_FILESYSTEM.0) == 0 {
            continue;
        }
        let pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.map_err(|e| {
            BridgeError::Win32 {
                op: "IShellItem::GetDisplayName(SIGDN_FILESYSPATH)",
                detail: e.to_string(),
            }
        })?;
        let wide_slice = unsafe { pwstr.as_wide() };
        let path = PathBuf::from(OsString::from_wide(wide_slice));
        unsafe { CoTaskMemFree(Some(pwstr.0 as *const _)) };
        if path.as_os_str().is_empty() {
            return Err(BridgeError::Win32 {
                op: "IShellItem::GetDisplayName(SIGDN_FILESYSPATH)",
                detail: "真实文件系统项返回了空路径".to_string(),
            });
        }
        paths.push(path);
    }

    if paths.is_empty() {
        return Err(BridgeError::NoExplorerSelection);
    }
    Ok(paths)
}

#[cfg(not(windows))]
pub fn capture_foreground_explorer_selection() -> Result<Vec<PathBuf>, BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}
