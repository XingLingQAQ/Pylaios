#![cfg(windows)]

use pylaios_ipc::{IpcRequest, IpcResponse, default_pipe_name, send_request};
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_NOTIMPL,
    E_OUTOFMEMORY, E_POINTER, HINSTANCE, HMODULE, S_FALSE, S_OK, TRUE,
};
use windows::Win32::System::Com::{
    CoTaskMemAlloc, CoTaskMemFree, IBindCtx, IClassFactory, IClassFactory_Impl,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::SystemServices::SFGAO_FILESYSTEM;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
use windows::Win32::UI::Shell::{
    ECF_DEFAULT, ECS_ENABLED, ECS_HIDDEN, IEnumExplorerCommand, IExplorerCommand,
    IExplorerCommand_Impl, IShellItemArray, SIGDN_FILESYSPATH,
};
use windows::core::{GUID, HRESULT, IUnknown, Interface, PWSTR, Result, implement};

/// Pylaios Windows 11 一级现代右键扩展 CLSID（与 AppxManifest.xml 保持一致）。
pub const PYLAIOS_EXPLORER_COMMAND_CLSID: GUID =
    GUID::from_u128(0x7a3e5d1c_4b8f_4a92_9e15_3c6d8a2f01b4);

const DLL_PROCESS_ATTACH: u32 = 1;

static DLL_MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static DLL_REF_COUNT: AtomicUsize = AtomicUsize::new(0);

fn alloc_cotask_pwstr(text: &str) -> Result<PWSTR> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len().checked_mul(2).ok_or(windows::core::Error::from(E_OUTOFMEMORY))?;
    let ptr = unsafe { CoTaskMemAlloc(byte_len) } as *mut u16;
    if ptr.is_null() {
        return Err(windows::core::Error::from(E_OUTOFMEMORY));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
    }
    Ok(PWSTR(ptr))
}

/// 获取与本 DLL 同目录的 `pylaios.exe` 路径（动态宽缓冲，支持长路径）。
fn sibling_pylaios_exe() -> Option<PathBuf> {
    let module_ptr = DLL_MODULE.load(Ordering::Acquire);
    if module_ptr.is_null() {
        return None;
    }
    let hmodule = HMODULE(module_ptr);
    let mut cap = 260usize;
    loop {
        let mut buf = vec![0u16; cap];
        let written = unsafe { GetModuleFileNameW(hmodule, &mut buf) } as usize;
        if written == 0 {
            return None;
        }
        if written < cap {
            let dll_path = PathBuf::from(OsString::from_wide(&buf[..written]));
            return dll_path.parent().map(|dir| dir.join("pylaios.exe"));
        }
        if cap >= 32_769 {
            return None;
        }
        cap = (cap * 2).min(32_769);
    }
}

fn extract_shell_items(items: &IShellItemArray) -> Result<Vec<PathBuf>> {
    let count = unsafe { items.GetCount()? };
    let mut out = Vec::with_capacity(count as usize);
    for idx in 0..count {
        let item = unsafe { items.GetItemAt(idx)? };
        // 明确区分虚拟壳层节点与真实文件系统项：仅跳过非 SFGAO_FILESYSTEM 的虚拟节点；
        // 真实文件系统项的属性查询或路径获取失败必须返回 COM 错误，禁止静默丢项执行不完整选区。
        let attrs = unsafe { item.GetAttributes(SFGAO_FILESYSTEM)? };
        if (attrs.0 & SFGAO_FILESYSTEM.0) == 0 {
            continue;
        }
        let pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH)? };
        let wide = unsafe { pwstr.as_wide() };
        let path = PathBuf::from(OsString::from_wide(wide));
        unsafe { CoTaskMemFree(Some(pwstr.0 as *const _)) };
        if path.as_os_str().is_empty() {
            return Err(windows::core::Error::from(E_FAIL));
        }
        out.push(path);
    }
    Ok(out)
}

fn dispatch_targets(paths: &[PathBuf], force_picker: bool) -> std::result::Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }

    // 所有路径为合法 UTF-8 时优先经 Named Pipe 秒传给常驻守护进程
    if let Some(utf8_files) = paths
        .iter()
        .map(|p| p.to_str().map(str::to_string))
        .collect::<Option<Vec<String>>>()
        && let Ok(pipe_name) = default_pipe_name()
    {
        let req = IpcRequest::OpenTargets {
            files: utf8_files,
            force_picker,
            elevate: false,
        };
        match send_request(&pipe_name, &req, 1500) {
            Ok(IpcResponse::Accepted { .. }) => return Ok(()),
            Ok(IpcResponse::Error { message }) => {
                return Err(format!("守护进程返回错误: {message}"));
            }
            Ok(other) => {
                return Err(format!("守护进程返回未预期的 IPC 响应: {other:?}"));
            }
            Err(err) => {
                // 任何 IPC 失败（服务未运行、连接被拒、超时等）都回退到直接拉起 pylaios.exe route，
                // 保证资源管理器右键/双击入口不因守护进程异常而失效。
                eprintln!("[Pylaios] Named Pipe 转发失败（{err}），回退为直接启动 pylaios.exe");
            }
        }
    }

    let exe = sibling_pylaios_exe().ok_or_else(|| "无法定位同目录 pylaios.exe".to_string())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("route");
    if force_picker {
        cmd.arg("--force-picker");
    }
    cmd.arg("--");
    for p in paths {
        cmd.arg(p);
    }
    cmd.spawn().map_err(|e| format!("启动 pylaios.exe 失败: {e}"))?;
    Ok(())
}

#[implement(IExplorerCommand)]
struct PylaiosExplorerCommand;

impl PylaiosExplorerCommand {
    fn new() -> Self {
        DLL_REF_COUNT.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for PylaiosExplorerCommand {
    fn drop(&mut self) {
        DLL_REF_COUNT.fetch_sub(1, Ordering::AcqRel);
    }
}

impl IExplorerCommand_Impl for PylaiosExplorerCommand_Impl {
    fn GetTitle(&self, _psiitemarray: Option<&IShellItemArray>) -> Result<PWSTR> {
        alloc_cotask_pwstr("使用 Pylaios 打开")
    }

    fn GetIcon(&self, _psiitemarray: Option<&IShellItemArray>) -> Result<PWSTR> {
        let Some(exe) = sibling_pylaios_exe() else {
            return Err(windows::core::Error::from(E_NOTIMPL));
        };
        let Some(exe_str) = exe.to_str() else {
            return Err(windows::core::Error::from(E_NOTIMPL));
        };
        alloc_cotask_pwstr(&format!("{exe_str},0"))
    }

    fn GetToolTip(&self, _psiitemarray: Option<&IShellItemArray>) -> Result<PWSTR> {
        alloc_cotask_pwstr("使用 Pylaios 应用选择器或本地意图路由打开选中项")
    }

    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(PYLAIOS_EXPLORER_COMMAND_CLSID)
    }

    fn GetState(&self, psiitemarray: Option<&IShellItemArray>, _foktobeslow: BOOL) -> Result<u32> {
        let Some(items) = psiitemarray else {
            return Ok(ECS_HIDDEN.0 as u32);
        };
        let count = unsafe { items.GetCount()? };
        if count > 0 {
            Ok(ECS_ENABLED.0 as u32)
        } else {
            Ok(ECS_HIDDEN.0 as u32)
        }
    }

    fn Invoke(
        &self,
        psiitemarray: Option<&IShellItemArray>,
        _pbc: Option<&IBindCtx>,
    ) -> Result<()> {
        let Some(items) = psiitemarray else {
            return Err(windows::core::Error::from(E_INVALIDARG));
        };
        let paths = extract_shell_items(items)?;
        if paths.is_empty() {
            return Ok(());
        }
        let force_picker = unsafe { GetAsyncKeyState(i32::from(VK_SHIFT.0)) } < 0;
        dispatch_targets(&paths, force_picker).map_err(|_| windows::core::Error::from(E_FAIL))
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(ECF_DEFAULT.0 as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        Err(windows::core::Error::from(E_NOTIMPL))
    }
}

#[implement(IClassFactory)]
struct PylaiosClassFactory;

impl PylaiosClassFactory {
    fn new() -> Self {
        DLL_REF_COUNT.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for PylaiosClassFactory {
    fn drop(&mut self) {
        DLL_REF_COUNT.fetch_sub(1, Ordering::AcqRel);
    }
}

impl IClassFactory_Impl for PylaiosClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> Result<()> {
        if ppvobject.is_null() || riid.is_null() {
            return Err(windows::core::Error::from(E_POINTER));
        }
        unsafe { *ppvobject = std::ptr::null_mut() };
        if punkouter.is_some() {
            return Err(windows::core::Error::from(CLASS_E_NOAGGREGATION));
        }
        let cmd: IExplorerCommand = PylaiosExplorerCommand::new().into();
        let hr = unsafe { cmd.query(riid, ppvobject) };
        hr.ok()
    }

    fn LockServer(&self, flock: BOOL) -> Result<()> {
        if flock.as_bool() {
            DLL_REF_COUNT.fetch_add(1, Ordering::AcqRel);
        } else {
            DLL_REF_COUNT.fetch_sub(1, Ordering::AcqRel);
        }
        Ok(())
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(
    hinst_dll: HINSTANCE,
    fdw_reason: u32,
    _lpv_reserved: *mut c_void,
) -> BOOL {
    if fdw_reason == DLL_PROCESS_ATTACH {
        DLL_MODULE.store(hinst_dll.0, Ordering::Release);
    }
    TRUE
}

/// COM DLL 标准类工厂导出入口。
///
/// # Safety
/// 调用方（Windows COM 运行时）必须保证 `rclsid`、`riid`、`ppv` 要么为空指针，要么指向有效的可读/可写内存。
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() || rclsid.is_null() || riid.is_null() {
        return E_POINTER;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if unsafe { *rclsid } != PYLAIOS_EXPLORER_COMMAND_CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = PylaiosClassFactory::new().into();
    unsafe { factory.query(riid, ppv) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if DLL_REF_COUNT.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}
