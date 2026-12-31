use crate::routing::{RouteDispatchOutcome, evaluate_and_dispatch, spawn_picker_process};
use anyhow::{Context, Result};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use pylaios_core::{StoragePaths, load_or_create_config};
use pylaios_discovery::{AppDirWatcher, DEFAULT_WATCH_DEBOUNCE};
use pylaios_ipc::{
    IpcRequest, IpcResponse, PipeServer, default_pipe_name, picker_host_pipe_name, send_request,
};
use pylaios_win_bridge::capture_foreground_explorer_selection;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};

/// 生成 Pylaios 32x32 瑞士极简风 RGBA 托盘图标（陶瓷白底 + 墨黑 Π 门框 + 朱红推开门扉）。
fn build_tray_icon() -> Result<Icon> {
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            // 归一化到 SVG 512x512 坐标系
            let u = (x as f32 + 0.5) * (512.0 / size as f32);
            let v = (y as f32 + 0.5) * (512.0 / size as f32);

            // 圆角矩形底板 [24..488], rx=108
            let cx = u.clamp(132.0, 380.0);
            let cy = v.clamp(132.0, 380.0);
            let dist = ((u - cx).powi(2) + (v - cy).powi(2)).sqrt();
            if dist > 108.0 {
                continue;
            }

            let idx = (y * size + x) * 4;
            // 默认陶瓷白底 + 细灰描边
            let mut color = if dist > 102.0 {
                [212u8, 212, 206, 255]
            } else {
                [246u8, 246, 243, 255]
            };

            // Π 字建筑门框：左柱 [118..178], 右柱 [334..394], 顶梁 [120..180], 整体 y=[120..392]
            let in_outer_gate = (118.0..=394.0).contains(&u) && (120.0..=392.0).contains(&v);
            let in_inner_hole = (178.0..=334.0).contains(&u) && (180.0..=392.0).contains(&v);
            if in_outer_gate && !in_inner_hole {
                color = [22, 24, 28, 255];
            }

            // 向内推开的国际朱红门扉：x=[196..310]，上下边按透视斜率线性收窄
            if (196.0..=310.0).contains(&u) {
                let t = (u - 196.0) / (310.0 - 196.0);
                let top_y = 198.0 + t * (226.0 - 198.0);
                let bot_y = 392.0 - t * (392.0 - 364.0);
                if v >= top_y && v <= bot_y {
                    let handle_d2 = (u - 282.0).powi(2) + (v - 295.0).powi(2);
                    if handle_d2 <= 12.0 * 12.0 {
                        color = [250, 250, 248, 255];
                    } else {
                        color = [229, 78, 38, 255];
                    }
                }
            }

            rgba[idx..idx + 4].copy_from_slice(&color);
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32).context("生成托盘图标失败")
}

/// 通知 Windows 回收后台空闲守护进程的工作集（启动/路由阶段触摸过的临时页面），显著降低常驻 Working Set。
#[cfg(windows)]
fn trim_idle_working_set() {
    use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};

    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// 后台自动检查更新线程：启动延迟 12 秒后检查，随后每 12 小时复查一次。
/// - 开启“自动更新”时静默下载并应用更新；
/// - 关闭“自动更新”时弹出系统提示框询问用户是否立即更新。
#[cfg(windows)]
fn spawn_daemon_update_checker(exe_path: PathBuf, paths: StoragePaths, stop_flag: Arc<AtomicBool>) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
        MessageBoxW,
    };
    use windows::core::PCWSTR;

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn sleep_interruptible(secs: u64, stop: &AtomicBool) -> bool {
        for _ in 0..secs {
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        !stop.load(Ordering::Relaxed)
    }

    std::thread::spawn(move || {
        // 避免与开机登录高峰争抢网络和 CPU
        if !sleep_interruptible(12, &stop_flag) {
            return;
        }
        let mut last_prompted_tag: Option<String> = None;

        loop {
            if let Ok(cfg) = load_or_create_config(&paths.config_file)
                && cfg.general.auto_check_updates
            {
                match pylaios_win_bridge::check_latest_release(
                    env!("CARGO_PKG_VERSION"),
                    !paths.portable,
                ) {
                    Ok(info) if info.has_update => {
                        if last_prompted_tag.as_deref() != Some(info.tag_name.as_str()) {
                            last_prompted_tag = Some(info.tag_name.clone());
                            let confirmed = cfg.general.auto_update
                                || {
                                    let title = to_wide("Pylaios 发现新版本");
                                    let body = to_wide(&format!(
                                        "检测到 Pylaios 新版本 v{}（当前版本 v{}）。\n\n是否立即下载并更新？完成后会重新打开管理面板。",
                                        info.latest_version, info.current_version
                                    ));
                                    let choice = unsafe {
                                        MessageBoxW(
                                            None,
                                            PCWSTR(body.as_ptr()),
                                            PCWSTR(title.as_ptr()),
                                            MB_YESNO
                                                | MB_ICONINFORMATION
                                                | MB_SETFOREGROUND
                                                | MB_TOPMOST,
                                        )
                                    };
                                    choice == IDYES
                                };
                            if confirmed {
                                match pylaios_win_bridge::download_and_apply_update(
                                    &info,
                                    &exe_path,
                                    paths.portable,
                                ) {
                                    Ok(result) if result.should_exit_app => {
                                        stop_flag.store(true, Ordering::Release);
                                        return;
                                    }
                                    Ok(_) => {}
                                    Err(err) if cfg.general.auto_update => {
                                        eprintln!("[Pylaios] 后台自动更新失败: {err}");
                                    }
                                    Err(err) => {
                                        let err_title = to_wide("Pylaios 更新失败");
                                        let err_body = to_wide(&format!(
                                            "自动更新失败：{err}\n\n请稍后在“设置 → 软件更新”中重试。"
                                        ));
                                        unsafe {
                                            let _ = MessageBoxW(
                                                None,
                                                PCWSTR(err_body.as_ptr()),
                                                PCWSTR(err_title.as_ptr()),
                                                MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Ok(_) => {}
                    Err(err) => {
                        eprintln!("[Pylaios] 后台自动检查更新失败: {err}");
                    }
                }
            }

            // 每 12 小时复查一次
            if !sleep_interruptible(12 * 3600, &stop_flag) {
                return;
            }
        }
    });
}

fn trigger_selection_route(exe_path: &Path, paths: &StoragePaths) {
    let selected = match capture_foreground_explorer_selection() {
        Ok(items) => items,
        Err(err) => {
            eprintln!("[Pylaios] 捕获资源管理器选中项失败: {err}");
            return;
        }
    };
    let cfg = match load_or_create_config(&paths.config_file) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("[Pylaios] 读取配置失败: {err}");
            return;
        }
    };
    let force_picker = crate::is_combo_pressed(&cfg.modifiers.force_picker);
    let elevate = crate::is_combo_pressed(&cfg.modifiers.elevate_uac);
    match evaluate_and_dispatch(paths, &cfg, &selected, force_picker, elevate) {
        Ok(RouteDispatchOutcome::SilentOpened(msg)) => {
            println!("[Pylaios] {msg}");
        }
        Ok(RouteDispatchOutcome::NeedPicker(opts, targets)) => {
            if let Err(err) = spawn_picker_process(exe_path, &targets, &opts) {
                eprintln!("[Pylaios] 拉起 Picker 失败: {err:#}");
            }
        }
        Err(err) => {
            eprintln!("[Pylaios] 路由执行失败: {err:#}");
        }
    }
}

/// 启动常驻守护进程：先完成托盘图标与全局快捷键初始化，再绑定 Named Pipe IPC 并在主线程运行 Win32 事件/消息循环。
#[cfg(windows)]
pub fn run_daemon_with_tray(exe_path: &Path, paths: &StoragePaths) -> Result<()> {
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, HANDLE, WAIT_FAILED, WAIT_OBJECT_0,
    };
    use windows::Win32::System::Threading::{CreateEventW, SetEvent};
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
        TranslateMessage, WM_QUIT,
    };
    use windows::core::PCWSTR;

    /// 跨线程安全的手动重置 Win32 Event 句柄包装（仅用于跨线程唤醒主消息循环，生命周期由 Arc 管理）。
    struct OwnedEvent(HANDLE);
    // Win32 Event HANDLE 是内核对象，可在任意线程调用 SetEvent / WaitForSingleObject
    unsafe impl Send for OwnedEvent {}
    unsafe impl Sync for OwnedEvent {}
    impl Drop for OwnedEvent {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    // 1. 先读取配置并注册配置的全局快捷键（失败回退默认 Alt+Shift+O，仅告警不中止守护进程）
    let cfg = load_or_create_config(&paths.config_file).unwrap_or_else(|err| {
        eprintln!("[Pylaios] 读取配置失败，使用默认设置: {err}");
        pylaios_core::PylaiosConfig::default()
    });
    let mut hotkey_text = {
        let raw = cfg.general.hotkey.trim();
        if !raw.is_empty() && raw.parse::<HotKey>().is_ok() {
            raw.to_string()
        } else {
            if !raw.is_empty() {
                eprintln!("[Pylaios] 配置的全局快捷键 `{raw}` 格式无效，回退默认 Alt+Shift+O");
            }
            "Alt+Shift+O".to_string()
        }
    };
    let mut route_hotkey = hotkey_text
        .parse::<HotKey>()
        .unwrap_or_else(|_| HotKey::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyO));
    let hotkey_manager = match GlobalHotKeyManager::new() {
        Ok(mgr) => Some(mgr),
        Err(err) => {
            eprintln!("[Pylaios] 初始化全局快捷键管理器失败: {err}");
            None
        }
    };
    let mut hotkey_id = if let Some(mgr) = &hotkey_manager {
        match mgr.register(route_hotkey) {
            Ok(()) => Some(route_hotkey.id()),
            Err(err) => {
                eprintln!("[Pylaios] 全局快捷键 {hotkey_text} 注册失败（可能被占用）: {err}");
                None
            }
        }
    } else {
        None
    };

    // 2. 先构建托盘图标与菜单，避免托盘初始化失败后遗留已启动的 IPC 线程
    let item_console = MenuItem::new("打开管理后台", true, None);
    let route_label = if hotkey_id.is_some() {
        format!("打开资源管理器选中项 ({hotkey_text})")
    } else {
        "打开资源管理器选中项 (快捷键不可用)".to_string()
    };
    let item_route_sel = MenuItem::new(route_label, true, None);
    let item_quit = MenuItem::new("退出 Pylaios", true, None);

    let tray_menu = Menu::new();
    tray_menu.append(&item_console)?;
    tray_menu.append(&item_route_sel)?;
    tray_menu.append(&PredefinedMenuItem::separator())?;
    tray_menu.append(&item_quit)?;

    let icon = build_tray_icon()?;
    let _tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip("Pylaios — 现代应用选择器与本地意图路由器")
        .with_icon(icon)
        .build()
        .context("创建系统托盘图标失败")?;

    // 3. 创建内核级手动重置停止事件，用于跨线程可靠唤醒 MsgWaitForMultipleObjects（彻底摆脱 PostThreadMessageW 丢消息风险）
    let raw_event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .context("创建守护进程停止事件句柄失败")?;
    let stop_event = Arc::new(OwnedEvent(raw_event));

    // 4. 绑定单实例 Named Pipe 并启动后台 IPC 服务线程
    let pipe_name = default_pipe_name().context("解析当前用户 Named Pipe 名称失败")?;
    let mut server = PipeServer::bind(&pipe_name).context("绑定守护进程 Named Pipe 失败")?;
    println!("Pylaios 守护进程已启动，监听管道：{}", server.pipe_name());

    // 预热常驻隐藏选择器宿主（预先初始化 GPUI 窗口，首次唤起再读取应用库）；
    // LowMem 内存模式下跳过预热，改由需要时按需启动以节省常驻内存。
    if cfg.general.memory_mode == pylaios_core::MemoryMode::LowMem {
        println!("[Pylaios] 低内存模式：已跳过预热选择器宿主，将按需启动。");
    } else if let Err(err) = std::process::Command::new(exe_path)
        .arg("picker-host")
        .spawn()
    {
        eprintln!("[Pylaios] 启动预热选择器宿主失败（将回退按需启动）: {err}");
    }

    let stop_flag = Arc::new(AtomicBool::new(false));
    spawn_daemon_update_checker(
        exe_path.to_path_buf(),
        paths.clone(),
        Arc::clone(&stop_flag),
    );
    let stop_bg = Arc::clone(&stop_flag);
    let stop_event_bg = Arc::clone(&stop_event);
    let exe_bg = exe_path.to_path_buf();
    let paths_bg = paths.clone();
    let (ipc_done_tx, ipc_done_rx) = mpsc::sync_channel::<()>(1);

    // 启动目录增量监听器（2 秒防抖自动同步开始菜单/Scoop/自定义目录变化，失败仅告警不中止守护进程）
    let dir_watcher = match AppDirWatcher::start(
        paths.clone(),
        Arc::clone(&stop_flag),
        DEFAULT_WATCH_DEBOUNCE,
    ) {
        Ok(w) => {
            println!(
                "Pylaios 目录增量监听器已启动：已监听 {} 个，待创建自动挂接 {} 个，失败 {} 个。",
                w.watched_dirs().len(),
                w.pending_dirs().len(),
                w.failed_dirs().len()
            );
            for (failed_dir, reason) in w.failed_dirs() {
                eprintln!(
                    "[Pylaios] 目录监听部分失败 ({}): {reason}",
                    failed_dir.display()
                );
            }
            Some(w)
        }
        Err(err) => {
            eprintln!("[Pylaios] 启动目录增量监听器失败（将仅支持手动扫描）: {err}");
            None
        }
    };

    let ipc_thread = std::thread::spawn(move || {
        let serve_res = server.serve_until_stopped(Arc::clone(&stop_bg), |req| match req {
            IpcRequest::Ping => IpcResponse::Pong {
                pid: std::process::id(),
                version: env!("CARGO_PKG_VERSION").to_string(),
            },
            IpcRequest::ShowConsole => {
                let resp = match std::process::Command::new(&exe_bg).arg("console").spawn() {
                    Ok(_) => IpcResponse::Accepted {
                        message: "已拉起 Pylaios 管理后台".to_string(),
                    },
                    Err(err) => IpcResponse::Error {
                        message: format!("拉起管理后台失败: {err}"),
                    },
                };
                trim_idle_working_set();
                resp
            }
            IpcRequest::OpenTargets {
                files,
                force_picker,
                elevate,
            } => {
                let file_paths: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
                let result = (|| -> Result<String> {
                    let cfg = load_or_create_config(&paths_bg.config_file)?;
                    // 客户端显式传入的标志与当前物理修饰键（可在配置中自定义）取并集。
                    let force_picker =
                        force_picker || crate::is_combo_pressed(&cfg.modifiers.force_picker);
                    let elevate = elevate || crate::is_combo_pressed(&cfg.modifiers.elevate_uac);
                    match evaluate_and_dispatch(
                        &paths_bg,
                        &cfg,
                        &file_paths,
                        force_picker,
                        elevate,
                    )? {
                        RouteDispatchOutcome::SilentOpened(msg) => Ok(msg),
                        RouteDispatchOutcome::NeedPicker(opts, targets) => {
                            spawn_picker_process(&exe_bg, &targets, &opts)?;
                            Ok("已弹出应用选择器".to_string())
                        }
                    }
                })();
                trim_idle_working_set();
                match result {
                    Ok(message) => IpcResponse::Accepted { message },
                    Err(err) => IpcResponse::Error {
                        message: format!("路由执行失败: {err:#}"),
                    },
                }
            }
            IpcRequest::ShowPicker { .. } => IpcResponse::Error {
                message: "ShowPicker 请求应发送到选择器宿主管道".to_string(),
            },
            IpcRequest::Shutdown => IpcResponse::Accepted {
                message: "Pylaios 守护进程正在关闭".to_string(),
            },
        });
        if let Err(err) = serve_res {
            eprintln!("[Pylaios IPC] Named Pipe 服务异常退出: {err}");
        }
        // 置位停止标志、发出完成信号，并触发内核事件可靠唤醒主线程消息循环
        stop_bg.store(true, Ordering::Release);
        let _ = ipc_done_tx.try_send(());
        if let Err(err) = unsafe { SetEvent(stop_event_bg.0) } {
            eprintln!("[Pylaios] 触发主线程停止事件失败: {err}");
        }
    });

    let console_id = item_console.id().clone();
    let route_sel_id = item_route_sel.id().clone();
    let quit_id = item_quit.id().clone();
    let mut last_attempted_hotkey: Option<String> = None;

    // 启动初始化完成后主动回收空闲工作集，降低无管理后台时的内存占用
    trim_idle_working_set();

    // 5. Win32 事件/消息循环：同时等待内核停止事件与窗口消息，彻底避免退出死等
    let mut msg = MSG::default();
    let mut loop_error: Option<anyhow::Error> = None;
    'msg_loop: loop {
        if stop_flag.load(Ordering::Acquire) {
            break 'msg_loop;
        }

        // 先排空当前消息队列中的所有窗口消息（含托盘与快捷键回调）
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                break 'msg_loop;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let mut handled_action = false;
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == console_id {
                if let Err(err) = std::process::Command::new(exe_path).arg("console").spawn() {
                    eprintln!("[Pylaios] 拉起管理后台失败: {err}");
                }
                handled_action = true;
            } else if event.id == route_sel_id {
                trigger_selection_route(exe_path, paths);
                handled_action = true;
            } else if event.id == quit_id {
                // 直接在主线程置位停止标志并跳出消息循环，绝不依赖 PostThreadMessageW
                stop_flag.store(true, Ordering::Release);
                break 'msg_loop;
            }
        }

        if let Some(target_hk_id) = hotkey_id {
            while let Ok(hk_event) = GlobalHotKeyEvent::receiver().try_recv() {
                if hk_event.id == target_hk_id && hk_event.state == HotKeyState::Pressed {
                    trigger_selection_route(exe_path, paths);
                    handled_action = true;
                }
            }
        }

        if handled_action {
            trim_idle_working_set();
        }

        // 设置页修改快捷键后无需重启守护进程：周期性对比配置并在线重注册。
        // last_attempted_hotkey 记录上一次已尝试过的目标值，避免注册失败或格式无效时每 500ms 重复刷日志与重试。
        if let Ok(latest_cfg) = load_or_create_config(&paths.config_file) {
            let desired = latest_cfg.general.hotkey.trim().to_string();
            if !desired.is_empty()
                && desired != hotkey_text
                && last_attempted_hotkey.as_deref() != Some(desired.as_str())
            {
                last_attempted_hotkey = Some(desired.clone());
                match desired.parse::<HotKey>() {
                    Ok(new_hotkey) => {
                        if let Some(mgr) = &hotkey_manager {
                            if hotkey_id.is_some() {
                                let _ = mgr.unregister(route_hotkey);
                            }
                            match mgr.register(new_hotkey) {
                                Ok(()) => {
                                    route_hotkey = new_hotkey;
                                    hotkey_id = Some(new_hotkey.id());
                                    hotkey_text = desired;
                                    println!("[Pylaios] 全局快捷键已更新为 {hotkey_text}");
                                }
                                Err(err) => {
                                    // 重新注册失败时恢复原快捷键，避免用户失去已有热键。
                                    if let Err(restore_err) = mgr.register(route_hotkey) {
                                        hotkey_id = None;
                                        eprintln!(
                                            "[Pylaios] 恢复原快捷键 {hotkey_text} 失败: {restore_err}"
                                        );
                                    }
                                    eprintln!(
                                        "[Pylaios] 更新后的全局快捷键 {desired} 注册失败（可能被占用）: {err}"
                                    );
                                }
                            }
                        }
                    }
                    Err(err) => {
                        eprintln!("[Pylaios] 配置中的全局快捷键 `{desired}` 格式无效: {err}");
                    }
                }
            }
        }

        if stop_flag.load(Ordering::Acquire) {
            break 'msg_loop;
        }

        let wait_res =
            unsafe { MsgWaitForMultipleObjects(Some(&[stop_event.0]), false, 500, QS_ALLINPUT) };
        if wait_res == WAIT_OBJECT_0 {
            break 'msg_loop;
        }
        if wait_res == WAIT_FAILED {
            let err = unsafe { GetLastError() };
            loop_error = Some(anyhow::anyhow!(
                "MsgWaitForMultipleObjects 等待消息循环失败 (Win32 错误码 {})",
                err.0
            ));
            break 'msg_loop;
        }
    }

    // 无论因托盘 Quit、外部 Shutdown 还是异常退出，均确保停止标志置位并有界等待后台线程退出（最长 2s）
    stop_flag.store(true, Ordering::Release);
    if let Ok(picker_pipe) = picker_host_pipe_name() {
        let _ = send_request(&picker_pipe, &IpcRequest::Shutdown, 500);
    }
    if let Some(watcher) = dir_watcher {
        watcher.shutdown(Duration::from_secs(2));
    }
    if hotkey_id.is_some()
        && let Some(mgr) = &hotkey_manager
        && let Err(err) = mgr.unregister(route_hotkey)
    {
        eprintln!("[Pylaios] 注销全局快捷键 {hotkey_text} 失败: {err}");
    }
    match ipc_done_rx.recv_timeout(Duration::from_secs(2)) {
        Ok(()) | Err(RecvTimeoutError::Disconnected) => {
            if let Err(panic_payload) = ipc_thread.join() {
                eprintln!("[Pylaios IPC] 后台线程异常 panic: {panic_payload:?}");
            }
        }
        Err(RecvTimeoutError::Timeout) => {
            eprintln!(
                "[Pylaios] 等待 IPC 线程在 2 秒内收敛超时（仍有耗时请求执行中），将直接结束守护进程。"
            );
        }
    }

    if let Some(err) = loop_error {
        return Err(err);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn run_daemon_with_tray(_exe_path: &Path, _paths: &StoragePaths) -> Result<()> {
    anyhow::bail!("守护进程托盘模式仅支持 Windows 平台")
}
