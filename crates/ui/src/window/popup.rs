use gpui_kit::Window;
use pylaios_core::WindowPosition;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ScreenToClient,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, BringWindowToTop, GWL_EXSTYLE, GetClientRect, GetCursorPos,
    GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST,
    SW_HIDE, SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

const PICKER_LOGICAL_W: u32 = 640;
const PICKER_LOGICAL_H: u32 = 568;

fn extract_hwnd(window: &Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// GPUI's active flag can remain true on a disconnected Windows desktop.
/// Only rely on animation frames for initial visibility in the foreground.
pub(super) fn is_foreground(window: &Window) -> bool {
    extract_hwnd(window).is_some_and(|hwnd| unsafe { GetForegroundWindow() == hwnd })
}

/// 配置原生 Windows 11 浮层样式：圆角 + DWM 阴影 + 非任务栏工具浮层（彻底与主应用窗口分离）。
pub fn configure_native_popup_window(window: &Window) {
    let Some(hwnd) = extract_hwnd(window) else {
        return;
    };
    unsafe {
        let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of_val(&corner) as u32,
        );
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = (ex & !(WS_EX_APPWINDOW.0 as isize))
            | (WS_EX_TOOLWINDOW.0 as isize)
            | (WS_EX_TOPMOST.0 as isize);
        if next != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

/// 按用户设置把浮层锁定为 640×568 逻辑尺寸（随窗口 DPI 缩放）并摆到光标所在显示器工作区：
/// `ScreenCenter` 居中，`CursorNear` 贴近光标并夹在工作区内。
pub fn apply_window_position(window: &Window, position: WindowPosition) {
    let Some(hwnd) = extract_hwnd(window) else {
        return;
    };
    unsafe {
        let mut pt = POINT::default();
        // A switched/locked input desktop may have no cursor. Always apply the
        // requested client size, even when Windows denies cursor access.
        let has_cursor = GetCursorPos(&mut pt).is_ok();
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return;
        }
        let dpi = GetDpiForWindow(hwnd);
        let dpi = if dpi == 0 { 96 } else { dpi };
        let w = ((PICKER_LOGICAL_W * dpi) + 48) / 96;
        let h = ((PICKER_LOGICAL_H * dpi) + 48) / 96;
        let work = mi.rcWork;
        let (x, y) = match if has_cursor {
            position
        } else {
            WindowPosition::ScreenCenter
        } {
            WindowPosition::ScreenCenter => (
                work.left + ((work.right - work.left) - w as i32) / 2,
                work.top + ((work.bottom - work.top) - h as i32) / 2,
            ),
            WindowPosition::CursorNear => {
                let max_x = work.right - w as i32;
                let max_y = work.bottom - h as i32;
                (
                    (pt.x + 16).clamp(work.left, max_x.max(work.left)),
                    (pt.y + 16).clamp(work.top, max_y.max(work.top)),
                )
            }
        };
        // SetWindowPos takes the outside rectangle, including the invisible DWM
        // resize frame. Its size varies with DPI and Windows theme.
        let mut outer = RECT::default();
        let mut client = RECT::default();
        let (dx, dy) = if GetWindowRect(hwnd, &mut outer).is_ok()
            && GetClientRect(hwnd, &mut client).is_ok()
        {
            (
                (outer.right - outer.left - client.right).max(0),
                (outer.bottom - outer.top - client.bottom).max(0),
            )
        } else {
            (0, 0)
        };
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x - dx / 2,
            y,
            w as i32 + dx,
            h as i32 + dy,
            SWP_NOACTIVATE,
        );
    }
}

/// 按设定位置展示浮层并可靠抢占前台键盘焦点（兼容 Explorer 双击/右键后的前台锁）。
pub fn show_and_focus_popup(window: &Window, position: WindowPosition) {
    let Some(hwnd) = extract_hwnd(window) else {
        return;
    };
    apply_window_position(window, position);
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.is_invalid() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let attached =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(fg_tid, cur_tid, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(fg_tid, cur_tid, false);
        }
    }
}

/// Track the real client coordinate after repositioning. GPUI's cached pointer
/// may still refer to the old hidden window until the first mouse event.
pub fn pointer_position(window: &Window) -> Option<gpui_kit::Point<gpui_kit::Pixels>> {
    let hwnd = extract_hwnd(window)?;
    let mut pt = POINT::default();
    unsafe {
        GetCursorPos(&mut pt).ok()?;
        ScreenToClient(hwnd, &mut pt).ok().ok()?;
    }
    let scale = window.scale_factor();
    Some(gpui_kit::point(
        gpui_kit::px(pt.x as f32 / scale),
        gpui_kit::px(pt.y as f32 / scale),
    ))
}

/// 隐藏常驻浮层。
pub fn hide_popup(window: &Window) {
    let Some(hwnd) = extract_hwnd(window) else {
        return;
    };
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}
