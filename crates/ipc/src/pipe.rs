use crate::framing::{read_frame, write_frame};
use crate::protocol::{IpcRequest, IpcResponse};
use thiserror::Error;

/// 服务端单次客户端连接允许的最大帧读写总时长（防止慢客户端或半包永久阻塞服务端）。
pub const DEFAULT_SERVER_IO_TIMEOUT_MS: u32 = 5_000;

#[derive(Debug, Error)]
pub enum IpcError {
    #[cfg(not(windows))]
    #[error("Named Pipe IPC 仅支持 Windows 平台")]
    UnsupportedPlatform,
    #[error("无效的 Named Pipe 名称（必须以 \\\\.\\pipe\\ 开头）: {0}")]
    InvalidPipeName(String),
    #[error("IPC 帧大小无效 ({len} 字节，允许 1..={max})")]
    FrameTooLarge { len: usize, max: usize },
    #[error("JSON 编解码失败: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O 读写失败: {0}")]
    Io(#[from] std::io::Error),
    #[error("守护进程 Named Pipe 已在运行（单实例冲突）")]
    AlreadyRunning,
    #[error("未检测到正在运行的 Pylaios 守护进程")]
    ServerNotRunning,
    #[error("连接或通信超时")]
    Timeout,
    #[error("Win32 API `{op}` 失败: {detail}")]
    Win32 { op: &'static str, detail: String },
}

fn validate_pipe_name(pipe_name: &str) -> Result<(), IpcError> {
    if !pipe_name.starts_with(r"\\.\pipe\") || pipe_name.len() <= r"\\.\pipe\".len() {
        return Err(IpcError::InvalidPipeName(pipe_name.to_string()));
    }
    Ok(())
}

/// 生成当前用户 SID 隔离的默认 Named Pipe 路径：`\\.\pipe\pylaios-ipc-<sid>`。
#[cfg(windows)]
pub fn default_pipe_name() -> Result<String, IpcError> {
    let sid = current_user_sid_string()?;
    Ok(format!(r"\\.\pipe\pylaios-ipc-{sid}"))
}

/// 生成当前用户 SID 隔离的预热选择器宿主 Named Pipe 路径：`\\.\pipe\pylaios-picker-<sid>`。
#[cfg(windows)]
pub fn picker_host_pipe_name() -> Result<String, IpcError> {
    let sid = current_user_sid_string()?;
    Ok(format!(r"\\.\pipe\pylaios-picker-{sid}"))
}

#[cfg(not(windows))]
pub fn picker_host_pipe_name() -> Result<String, IpcError> {
    Err(IpcError::UnsupportedPlatform)
}

#[cfg(not(windows))]
pub fn default_pipe_name() -> Result<String, IpcError> {
    Err(IpcError::UnsupportedPlatform)
}

#[cfg(windows)]
fn current_user_sid_string() -> Result<String, IpcError> {
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE, HLOCAL, LocalFree,
    };
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::PWSTR;

    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.map_err(|e| {
        IpcError::Win32 {
            op: "OpenProcessToken",
            detail: e.to_string(),
        }
    })?;

    struct TokenGuard(HANDLE);
    impl Drop for TokenGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _guard = TokenGuard(token);

    let mut needed: u32 = 0;
    let first = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    if let Err(err) = first
        && err.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()
    {
        return Err(IpcError::Win32 {
            op: "GetTokenInformation(size)",
            detail: err.to_string(),
        });
    }
    if needed == 0 {
        return Err(IpcError::Win32 {
            op: "GetTokenInformation(size)",
            detail: "返回缓冲区长度为 0".to_string(),
        });
    }

    let mut buf = vec![0u8; needed as usize];
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr() as *mut _),
            needed,
            &mut needed,
        )
    }
    .map_err(|e| IpcError::Win32 {
        op: "GetTokenInformation(data)",
        detail: e.to_string(),
    })?;

    let token_user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut sid_pwstr = PWSTR::null();
    unsafe { ConvertSidToStringSidW(token_user.User.Sid, &mut sid_pwstr) }.map_err(|e| {
        IpcError::Win32 {
            op: "ConvertSidToStringSidW",
            detail: e.to_string(),
        }
    })?;

    let sid_str = unsafe { sid_pwstr.to_string() }.map_err(|e| IpcError::Win32 {
        op: "PWSTR::to_string",
        detail: e.to_string(),
    });
    unsafe {
        let _ = LocalFree(HLOCAL(sid_pwstr.0 as *mut _));
    }
    sid_str
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::io::{self, Read, Write};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND,
        ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, FALSE, GENERIC_READ,
        GENERIC_WRITE, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
        WAIT_TIMEOUT,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
        FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::core::HSTRING;

    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    struct OwnedSecurityDescriptor(PSECURITY_DESCRIPTOR);
    impl Drop for OwnedSecurityDescriptor {
        fn drop(&mut self) {
            if !self.0.0.is_null() {
                unsafe {
                    let _ = LocalFree(HLOCAL(self.0.0));
                }
            }
        }
    }

    /// 构造受保护的显式 DACL（仅允许当前用户 SID 访问，拒绝本机其他所有用户）。
    fn build_owner_only_sd() -> Result<OwnedSecurityDescriptor, IpcError> {
        let sid = current_user_sid_string()?;
        // D:P(A;;GA;;;{sid}) = Protected DACL, Allow Generic All strictly to current user SID
        let sddl = HSTRING::from(format!("D:P(A;;GA;;;{sid})"));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &sddl,
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
        }
        .map_err(|e| IpcError::Win32 {
            op: "ConvertStringSecurityDescriptorToSecurityDescriptorW",
            detail: e.to_string(),
        })?;
        Ok(OwnedSecurityDescriptor(sd))
    }

    fn create_manual_event() -> io::Result<OwnedHandle> {
        let h = unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| io::Error::other(format!("CreateEventW 失败: {e}")))?;
        Ok(OwnedHandle(h))
    }

    fn remaining_ms(deadline: Instant) -> io::Result<u32> {
        let now = Instant::now();
        if now >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "IPC 通信超时"));
        }
        let ms = (deadline - now).as_millis().min(u128::from(u32::MAX - 1)) as u32;
        Ok(ms.max(1))
    }

    /// 等待已提交的异步 I/O 在 deadline 前完成；超时时取消并同步等待内核释放缓冲区后返回 TimedOut。
    fn wait_overlapped_io(
        pipe: HANDLE,
        overlapped: &mut OVERLAPPED,
        event: HANDLE,
        deadline: Instant,
    ) -> io::Result<u32> {
        let wait_ms = remaining_ms(deadline)?;
        let wait_res = unsafe { WaitForSingleObject(event, wait_ms) };
        if wait_res == WAIT_OBJECT_0 {
            let mut transferred: u32 = 0;
            match unsafe { GetOverlappedResult(pipe, overlapped, &mut transferred, false) } {
                Ok(()) => Ok(transferred),
                Err(err) if err.code() == ERROR_BROKEN_PIPE.to_hresult() => Ok(0),
                Err(err) => Err(io::Error::other(format!("GetOverlappedResult 失败: {err}"))),
            }
        } else if wait_res == WAIT_TIMEOUT {
            unsafe {
                let _ = CancelIoEx(pipe, Some(overlapped as *const OVERLAPPED));
                let mut ignored: u32 = 0;
                // 必须等待内核彻底停止访问本次调用的栈/堆缓冲区后再返回
                let _ = GetOverlappedResult(pipe, overlapped, &mut ignored, true);
            }
            Err(io::Error::new(io::ErrorKind::TimedOut, "IPC 读写超时"))
        } else {
            unsafe {
                let _ = CancelIoEx(pipe, Some(overlapped as *const OVERLAPPED));
                let mut ignored: u32 = 0;
                let _ = GetOverlappedResult(pipe, overlapped, &mut ignored, true);
            }
            Err(io::Error::other(format!(
                "WaitForSingleObject 失败: {:?}",
                wait_res
            )))
        }
    }

    struct OverlappedPipeStream {
        handle: HANDLE,
        deadline: Instant,
    }

    impl Read for OverlappedPipeStream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let event = create_manual_event()?;
            let mut overlapped = OVERLAPPED {
                hEvent: event.0,
                ..Default::default()
            };
            let to_read = buf.len().min(u32::MAX as usize);
            match unsafe { ReadFile(self.handle, Some(&mut buf[..to_read]), None, Some(&mut overlapped)) }
            {
                Ok(()) => {
                    let mut transferred: u32 = 0;
                    unsafe { GetOverlappedResult(self.handle, &overlapped, &mut transferred, false) }
                        .map_err(|e| io::Error::other(e.to_string()))?;
                    Ok(transferred as usize)
                }
                Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
                    let n = wait_overlapped_io(self.handle, &mut overlapped, event.0, self.deadline)?;
                    Ok(n as usize)
                }
                Err(err) if err.code() == ERROR_BROKEN_PIPE.to_hresult() => Ok(0),
                Err(err) => Err(io::Error::other(format!("ReadFile 失败: {err}"))),
            }
        }
    }

    impl Write for OverlappedPipeStream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let event = create_manual_event()?;
            let mut overlapped = OVERLAPPED {
                hEvent: event.0,
                ..Default::default()
            };
            let to_write = buf.len().min(u32::MAX as usize);
            match unsafe { WriteFile(self.handle, Some(&buf[..to_write]), None, Some(&mut overlapped)) }
            {
                Ok(()) => {
                    let mut transferred: u32 = 0;
                    unsafe { GetOverlappedResult(self.handle, &overlapped, &mut transferred, false) }
                        .map_err(|e| io::Error::other(e.to_string()))?;
                    Ok(transferred as usize)
                }
                Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
                    let n = wait_overlapped_io(self.handle, &mut overlapped, event.0, self.deadline)?;
                    Ok(n as usize)
                }
                Err(err) => Err(io::Error::other(format!("WriteFile 失败: {err}"))),
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            // WriteFile 直接写入内核管道缓冲区；不调用阻塞式 FlushFileBuffers，避免慢客户端不读取导致服务端永久挂起
            Ok(())
        }
    }

    pub struct PipeServer {
        handle: HANDLE,
        pipe_name: String,
        io_timeout: Duration,
    }

    // Safety: PipeServer 独占拥有底层 Win32 Named Pipe 句柄，移交线程所有权安全（不实现 Sync）。
    unsafe impl Send for PipeServer {}

    impl PipeServer {
        /// 绑定独占单实例 Named Pipe，附带仅当前用户 SID 可访问的显式 Protected DACL 与 `PIPE_REJECT_REMOTE_CLIENTS`。
        pub fn bind(pipe_name: &str) -> Result<Self, IpcError> {
            Self::bind_with_timeout(pipe_name, Duration::from_millis(u64::from(DEFAULT_SERVER_IO_TIMEOUT_MS)))
        }

        pub fn bind_with_timeout(pipe_name: &str, io_timeout: Duration) -> Result<Self, IpcError> {
            validate_pipe_name(pipe_name)?;
            let sd = build_owner_only_sd()?;
            let sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd.0.0,
                bInheritHandle: FALSE,
            };

            let name_h = HSTRING::from(pipe_name);
            let handle = unsafe {
                CreateNamedPipeW(
                    &name_h,
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    64 * 1024,
                    64 * 1024,
                    0,
                    Some(&sa),
                )
            };
            drop(sd);

            if handle == INVALID_HANDLE_VALUE {
                let err = windows::core::Error::from_win32();
                if err.code() == ERROR_ACCESS_DENIED.to_hresult()
                    || err.code() == ERROR_PIPE_BUSY.to_hresult()
                {
                    return Err(IpcError::AlreadyRunning);
                }
                return Err(IpcError::Win32 {
                    op: "CreateNamedPipeW",
                    detail: err.to_string(),
                });
            }
            Ok(Self {
                handle,
                pipe_name: pipe_name.to_string(),
                io_timeout,
            })
        }

        pub fn pipe_name(&self) -> &str {
            &self.pipe_name
        }

        /// 等待下一个客户端连接；若 `stop` 置为 true 则取消等待并返回 `Ok(false)`。
        fn accept_one(&mut self, stop: &AtomicBool) -> Result<bool, IpcError> {
            if stop.load(Ordering::Acquire) {
                return Ok(false);
            }
            let event = create_manual_event()?;
            let mut overlapped = OVERLAPPED {
                hEvent: event.0,
                ..Default::default()
            };
            match unsafe { ConnectNamedPipe(self.handle, Some(&mut overlapped)) } {
                Ok(()) => Ok(true),
                Err(err) if err.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(true),
                Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => loop {
                    if stop.load(Ordering::Acquire) {
                        unsafe {
                            let _ = CancelIoEx(self.handle, Some(&overlapped as *const OVERLAPPED));
                            let mut ignored: u32 = 0;
                            let _ = GetOverlappedResult(self.handle, &overlapped, &mut ignored, true);
                        }
                        return Ok(false);
                    }
                    let wait_res = unsafe { WaitForSingleObject(event.0, 100) };
                    if wait_res == WAIT_OBJECT_0 {
                        let mut ignored: u32 = 0;
                        unsafe { GetOverlappedResult(self.handle, &overlapped, &mut ignored, false) }
                            .map_err(|e| IpcError::Win32 {
                                op: "GetOverlappedResult(ConnectNamedPipe)",
                                detail: e.to_string(),
                            })?;
                        return Ok(true);
                    } else if wait_res == WAIT_TIMEOUT {
                        continue;
                    } else {
                        unsafe {
                            let _ = CancelIoEx(self.handle, Some(&overlapped as *const OVERLAPPED));
                            let mut ignored: u32 = 0;
                            let _ = GetOverlappedResult(self.handle, &overlapped, &mut ignored, true);
                        }
                        return Err(IpcError::Win32 {
                            op: "WaitForSingleObject(ConnectNamedPipe)",
                            detail: format!("{wait_res:?}"),
                        });
                    }
                },
                Err(err) => Err(IpcError::Win32 {
                    op: "ConnectNamedPipe",
                    detail: err.to_string(),
                }),
            }
        }

        /// 循环接收并处理单次请求-响应（受 `io_timeout` 约束防止慢客户端阻塞），收到 `IpcRequest::Shutdown` 时优雅退出。
        pub fn serve<F>(&mut self, handler: F) -> Result<(), IpcError>
        where
            F: FnMut(IpcRequest) -> IpcResponse,
        {
            let never_stop = Arc::new(AtomicBool::new(false));
            self.serve_until_stopped(never_stop, handler)
        }

        /// 与外部 `stop` 原子标志协同的可中断服务循环：无论是外部置位 `stop` 还是收到 `IpcRequest::Shutdown` 均可优雅退出。
        pub fn serve_until_stopped<F>(
            &mut self,
            stop: Arc<AtomicBool>,
            mut handler: F,
        ) -> Result<(), IpcError>
        where
            F: FnMut(IpcRequest) -> IpcResponse,
        {
            loop {
                if !self.accept_one(&stop)? {
                    break;
                }

                let mut stream = OverlappedPipeStream {
                    handle: self.handle,
                    deadline: Instant::now() + self.io_timeout,
                };
                let mut should_shutdown = false;

                match read_frame::<_, IpcRequest>(&mut stream) {
                    Ok(req) => {
                        if matches!(req, IpcRequest::Shutdown) {
                            should_shutdown = true;
                        }
                        let resp = if !should_shutdown && stop.load(Ordering::Acquire) {
                            IpcResponse::Error {
                                message: "Pylaios 守护进程正在关闭，已拒绝新请求".to_string(),
                            }
                        } else {
                            handler(req)
                        };
                        if let Err(err) = write_frame(&mut stream, &resp) {
                            eprintln!("[Pylaios IPC] 写回响应帧失败: {err}");
                        } else {
                            // 受限于同一个 deadline 等待客户端读完响应并关闭连接，避免 DisconnectNamedPipe 过早丢弃未读缓冲
                            let mut eof_buf = [0u8; 1];
                            let _ = stream.read(&mut eof_buf);
                        }
                    }
                    Err(err) => {
                        let resp = IpcResponse::Error {
                            message: format!("请求帧无效或超时: {err}"),
                        };
                        let _ = write_frame(&mut stream, &resp);
                    }
                }

                unsafe {
                    let _ = DisconnectNamedPipe(self.handle);
                }

                if should_shutdown || stop.load(Ordering::Acquire) {
                    break;
                }
            }
            Ok(())
        }
    }

    impl Drop for PipeServer {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }

    /// 向正在运行的 Named Pipe 服务端发送单条请求并等待响应；`timeout_ms` 同时覆盖连接、写入与读取全过程。
    pub fn send_request(
        pipe_name: &str,
        req: &IpcRequest,
        timeout_ms: u32,
    ) -> Result<IpcResponse, IpcError> {
        validate_pipe_name(pipe_name)?;
        let name_h = HSTRING::from(pipe_name);
        let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms.max(100)));

        let handle = loop {
            match unsafe {
                CreateFileW(
                    &name_h,
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                    None,
                )
            } {
                Ok(h) => break h,
                Err(err) if err.code() == ERROR_FILE_NOT_FOUND.to_hresult() => {
                    return Err(IpcError::ServerNotRunning);
                }
                Err(err) if err.code() == ERROR_PIPE_BUSY.to_hresult() => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(IpcError::Timeout);
                    }
                    let remain_ms = (deadline - now).as_millis().min(u128::from(u32::MAX)) as u32;
                    let waited = unsafe { WaitNamedPipeW(&name_h, remain_ms.max(1)) };
                    if !waited.as_bool() {
                        return Err(IpcError::Timeout);
                    }
                }
                Err(err) => {
                    return Err(IpcError::Win32 {
                        op: "CreateFileW",
                        detail: err.to_string(),
                    });
                }
            }
        };

        let owned = OwnedHandle(handle);
        let mut stream = OverlappedPipeStream {
            handle: owned.0,
            deadline,
        };
        let map_timeout = |err: IpcError| match err {
            IpcError::Io(io_err) if io_err.kind() == io::ErrorKind::TimedOut => IpcError::Timeout,
            other => other,
        };
        write_frame(&mut stream, req).map_err(map_timeout)?;
        read_frame(&mut stream).map_err(map_timeout)
    }
}

#[cfg(windows)]
pub use win_impl::{PipeServer, send_request};

#[cfg(not(windows))]
pub struct PipeServer;

#[cfg(not(windows))]
impl PipeServer {
    pub fn bind(_pipe_name: &str) -> Result<Self, IpcError> {
        Err(IpcError::UnsupportedPlatform)
    }

    pub fn pipe_name(&self) -> &str {
        ""
    }

    pub fn serve<F>(&mut self, _handler: F) -> Result<(), IpcError>
    where
        F: FnMut(IpcRequest) -> IpcResponse,
    {
        Err(IpcError::UnsupportedPlatform)
    }

    pub fn serve_until_stopped<F>(
        &mut self,
        _stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
        _handler: F,
    ) -> Result<(), IpcError>
    where
        F: FnMut(IpcRequest) -> IpcResponse,
    {
        Err(IpcError::UnsupportedPlatform)
    }
}

#[cfg(not(windows))]
pub fn send_request(
    _pipe_name: &str,
    _req: &IpcRequest,
    _timeout_ms: u32,
) -> Result<IpcResponse, IpcError> {
    Err(IpcError::UnsupportedPlatform)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[test]
    fn default_pipe_name_uses_current_user_sid() {
        let name = default_pipe_name().unwrap();
        assert!(name.starts_with(r"\\.\pipe\pylaios-ipc-S-"));
    }

    #[test]
    fn named_pipe_roundtrip_ping_and_shutdown() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let pipe_name = format!(r"\\.\pipe\pylaios-test-{nanos}");
        let mut server = PipeServer::bind(&pipe_name).unwrap();

        // 验证单实例限制：重复绑定同一路径应返回 AlreadyRunning
        let dup = PipeServer::bind(&pipe_name);
        assert!(matches!(dup, Err(IpcError::AlreadyRunning)));

        let server_thread = std::thread::spawn(move || {
            server
                .serve(|req| match req {
                    IpcRequest::Ping => IpcResponse::Pong {
                        pid: std::process::id(),
                        version: "0.1.0".to_string(),
                    },
                    IpcRequest::Shutdown => IpcResponse::Accepted {
                        message: "bye".to_string(),
                    },
                    _ => IpcResponse::Error {
                        message: "unsupported".to_string(),
                    },
                })
                .unwrap();
        });

        let pong = send_request(&pipe_name, &IpcRequest::Ping, 2000).unwrap();
        assert!(matches!(pong, IpcResponse::Pong { .. }));

        let bye = send_request(&pipe_name, &IpcRequest::Shutdown, 2000).unwrap();
        assert_eq!(
            bye,
            IpcResponse::Accepted {
                message: "bye".to_string()
            }
        );

        server_thread.join().unwrap();
    }

    #[test]
    fn stalled_client_times_out_without_blocking_subsequent_requests() {
        use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE};
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING,
        };
        use windows::core::HSTRING;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let pipe_name = format!(r"\\.\pipe\pylaios-timeout-{nanos}");
        let mut server =
            PipeServer::bind_with_timeout(&pipe_name, Duration::from_millis(200)).unwrap();

        let server_thread = std::thread::spawn(move || {
            server
                .serve(|req| match req {
                    IpcRequest::Ping => IpcResponse::Pong {
                        pid: std::process::id(),
                        version: "0.1.0".to_string(),
                    },
                    IpcRequest::Shutdown => IpcResponse::Accepted {
                        message: "ok".to_string(),
                    },
                    _ => IpcResponse::Error {
                        message: "unsupported".to_string(),
                    },
                })
                .unwrap();
        });

        // 模拟恶意/卡死客户端：仅连接但完全不发送任何字节
        let name_h = HSTRING::from(pipe_name.as_str());
        let stalled = unsafe {
            CreateFileW(
                &name_h,
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .unwrap();

        // 服务端应在 ~200ms 内超时断开该客户端，随后正常客户端可成功 Ping 与 Shutdown
        let pong = send_request(&pipe_name, &IpcRequest::Ping, 2000).unwrap();
        assert!(matches!(pong, IpcResponse::Pong { .. }));

        let _ = send_request(&pipe_name, &IpcRequest::Shutdown, 2000).unwrap();
        unsafe {
            let _ = CloseHandle(stalled);
        }
        server_thread.join().unwrap();
    }
}
