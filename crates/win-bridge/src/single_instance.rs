//! 进程级单实例窗口互斥锁：确保同类 GUI 窗口（管理后台 / 选择器）在同一用户会话中唯一，
//! 重复启动时通过 PID 文件 + EnumWindows（按 PID 优先、标题兜底）精准定位并恢复/前置已有窗口，
//! 新进程优雅退出。

#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, HANDLE};

/// 持有 Windows 命名互斥锁的 RAII 守卫；Drop 时自动释放句柄并清理 PID 文件。
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    handle: HANDLE,
    #[cfg(windows)]
    pid_file: Option<PathBuf>,
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if let Some(path) = self.pid_file.take() {
            let _ = std::fs::remove_file(path);
        }
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// 尝试获取单实例命名互斥锁。
/// - 返回 `Some(guard)`：当前进程为唯一实例，可继续创建窗口。
/// - 返回 `None`：已有同类窗口正在运行，已同步恢复并前置，当前进程应直接退出。
pub fn acquire_single_instance(
    mutex_name: &str,
    existing_window_title: &str,
) -> Option<SingleInstanceGuard> {
    #[cfg(not(windows))]
    {
        let _ = (mutex_name, existing_window_title);
        Some(SingleInstanceGuard {})
    }
    #[cfg(windows)]
    {
        win_impl::acquire_single_instance_win(mutex_name, existing_window_title)
    }
}

#[cfg(windows)]
mod win_impl {
    use super::SingleInstanceGuard;
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;
    use windows::Win32::Foundation::{
        BOOL, CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM,
        RECT, WPARAM,
    };
    use windows::Win32::System::Threading::{AttachThreadInput, CreateMutexW, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GetForegroundWindow,
        GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
        HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindowVisible, SC_RESTORE, SMTO_ABORTIFHUNG,
        SW_RESTORE, SW_SHOW, SWP_NOMOVE, SWP_NOSIZE, SendMessageTimeoutW, SetForegroundWindow,
        SetWindowPos, ShowWindow, WM_SYSCOMMAND,
    };
    use windows::core::PCWSTR;

    fn to_wide_null(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn pid_file_for_mutex(mutex_name: &str) -> PathBuf {
        let safe_name: String = mutex_name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        std::env::temp_dir().join(format!("{safe_name}.pid"))
    }

    fn read_recorded_pid(path: &PathBuf) -> Option<u32> {
        std::fs::read_to_string(path).ok()?.trim().parse::<u32>().ok()
    }

    pub(super) fn acquire_single_instance_win(
        mutex_name: &str,
        existing_window_title: &str,
    ) -> Option<SingleInstanceGuard> {
        let pid_file = pid_file_for_mutex(mutex_name);
        let name_w = to_wide_null(mutex_name);

        let handle = match unsafe { CreateMutexW(None, false, PCWSTR(name_w.as_ptr())) } {
            Ok(h) => h,
            Err(err) => {
                // 另一高权限实例已持有同名 Mutex 时 CreateMutexW 返回 ERROR_ACCESS_DENIED；
                // 此时同样视为已有实例存在并尝试前置窗口。
                if err.code() == ERROR_ACCESS_DENIED.to_hresult() {
                    let pid = read_recorded_pid(&pid_file);
                    focus_existing_window(pid, existing_window_title);
                }
                return None;
            }
        };

        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_exists {
            unsafe {
                let _ = CloseHandle(handle);
            }
            let pid = read_recorded_pid(&pid_file);
            focus_existing_window(pid, existing_window_title);
            return None;
        }

        let _ = std::fs::write(&pid_file, std::process::id().to_string());
        Some(SingleInstanceGuard {
            handle,
            pid_file: Some(pid_file),
        })
    }

    struct FindCtx<'a> {
        target_pid: Option<u32>,
        target_title: &'a str,
        by_pid: Option<HWND>,
        by_title: Option<HWND>,
    }

    unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam.0 as *mut FindCtx<'_>) };
        let visible_or_iconic =
            unsafe { IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() };
        if !visible_or_iconic {
            return BOOL(1);
        }

        // 过滤零尺寸隐藏辅助窗口
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w <= 0 || h <= 0 {
                return BOOL(1);
            }
        }

        if let Some(want_pid) = ctx.target_pid {
            let mut win_pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
            }
            if win_pid == want_pid && ctx.by_pid.is_none() {
                ctx.by_pid = Some(hwnd);
                return BOOL(0);
            }
        }

        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len > 0 {
            let mut buf = vec![0u16; (len as usize) + 1];
            let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
            if copied > 0 {
                let title = OsString::from_wide(&buf[..copied as usize])
                    .to_string_lossy()
                    .into_owned();
                if title == ctx.target_title {
                    ctx.by_title = Some(hwnd);
                    if ctx.target_pid.is_none() {
                        return BOOL(0);
                    }
                }
            }
        }
        BOOL(1)
    }

    fn focus_existing_window(target_pid: Option<u32>, title: &str) {
        let mut ctx = FindCtx {
            target_pid,
            target_title: title,
            by_pid: None,
            by_title: None,
        };
        unsafe {
            let _ = EnumWindows(
                Some(enum_windows_proc),
                LPARAM((&mut ctx as *mut FindCtx<'_>) as isize),
            );
        }
        let Some(hwnd) = ctx.by_pid.or(ctx.by_title) else {
            return;
        };

        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let fg_hwnd = GetForegroundWindow();
            let fg_tid = if !fg_hwnd.0.is_null() {
                GetWindowThreadProcessId(fg_hwnd, None)
            } else {
                0
            };
            let target_tid = GetWindowThreadProcessId(hwnd, None);
            let cur_tid = GetCurrentThreadId();

            let att_fg = fg_tid != 0
                && fg_tid != cur_tid
                && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
            let att_target = target_tid != 0
                && target_tid != cur_tid
                && target_tid != fg_tid
                && AttachThreadInput(cur_tid, target_tid, true).as_bool();

            if IsIconic(hwnd).as_bool() {
                let mut _res: usize = 0;
                let _ = SendMessageTimeoutW(
                    hwnd,
                    WM_SYSCOMMAND,
                    WPARAM(SC_RESTORE as usize),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    500,
                    Some(&mut _res),
                );
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);

            if att_target {
                let _ = AttachThreadInput(cur_tid, target_tid, false);
            }
            if att_fg {
                let _ = AttachThreadInput(cur_tid, fg_tid, false);
            }
        }
    }
}
