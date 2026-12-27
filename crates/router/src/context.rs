use pylaios_core::RoutingRule;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use thiserror::Error;

const MAGIC_SNIFF_BYTES: usize = 8192;

#[derive(Debug, Error)]
pub enum EnrichError {
    #[error("目标文件列表不能为空")]
    EmptyTargets,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModifierState {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// 按当前启用的规则按需决定采集哪些系统/磁盘探针，避免无谓的 I/O 与进程快照开销。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EnrichOptions {
    pub need_size: bool,
    pub need_mime: bool,
    pub need_zone: bool,
    pub need_processes: bool,
}

impl EnrichOptions {
    pub fn from_rules(rules: &[RoutingRule]) -> Self {
        let mut opts = Self::default();
        for r in rules.iter().filter(|r| r.enabled) {
            if r.min_size.is_some() {
                opts.need_size = true;
            }
            if r.mime_prefix.is_some() {
                opts.need_mime = true;
            }
            if r.zone_id_min.is_some() {
                opts.need_zone = true;
            }
            if r.when_process_running.is_some() {
                opts.need_processes = true;
            }
        }
        opts
    }

    pub fn all() -> Self {
        Self {
            need_size: true,
            need_mime: true,
            need_zone: true,
            need_processes: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RequestContext {
    pub targets: Vec<PathBuf>,
    pub primary_ext: String,
    pub is_dir: bool,
    pub size_bytes: Option<u64>,
    pub size_error: Option<String>,
    pub mime_type: Option<String>,
    pub mime_error: Option<String>,
    pub zone_id: Option<u32>,
    pub zone_error: Option<String>,
    pub running_processes: HashSet<String>,
    pub process_error: Option<String>,
    pub active_profile: String,
    pub modifiers: ModifierState,
}

/// 根据目标路径数组采集上下文信息（元数据、Magic Bytes、NTFS Zone.Identifier、活跃进程表）。
pub fn enrich_request(
    targets: &[PathBuf],
    active_profile: &str,
    modifiers: ModifierState,
    opts: EnrichOptions,
) -> Result<RequestContext, EnrichError> {
    if targets.is_empty() {
        return Err(EnrichError::EmptyTargets);
    }

    let primary = &targets[0];
    let mut is_dir = false;
    let mut size_bytes = None;
    let mut size_error = None;
    let mut primary_exists_file = false;

    match std::fs::metadata(primary) {
        Ok(meta) => {
            is_dir = meta.is_dir();
            if meta.is_file() {
                primary_exists_file = true;
                if opts.need_size || opts.need_mime {
                    size_bytes = Some(meta.len());
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            if opts.need_size || opts.need_mime {
                size_error = Some(err.to_string());
            }
        }
    }

    let primary_ext = if is_dir {
        pylaios_core::category::FOLDER_PSEUDO_EXT.to_string()
    } else {
        primary
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default()
    };

    let mut mime_type = None;
    let mut mime_error = None;
    if opts.need_mime {
        if let Some(meta_err) = &size_error {
            mime_error = Some(meta_err.clone());
        } else if primary_exists_file {
            match sniff_mime_type(primary) {
                Ok(m) => mime_type = m,
                Err(err) => mime_error = Some(err.to_string()),
            }
        }
    }

    let mut zone_id = None;
    let mut zone_error = None;
    if opts.need_zone {
        match read_ntfs_zone_id(primary) {
            Ok(z) => zone_id = z,
            Err(err) => zone_error = Some(err),
        }
    }

    let mut running_processes = HashSet::new();
    let mut process_error = None;
    if opts.need_processes {
        match list_running_processes() {
            Ok(set) => running_processes = set,
            Err(err) => process_error = Some(err),
        }
    }

    Ok(RequestContext {
        targets: targets.to_vec(),
        primary_ext,
        is_dir,
        size_bytes,
        size_error,
        mime_type,
        mime_error,
        zone_id,
        zone_error,
        running_processes,
        process_error,
        active_profile: active_profile.to_string(),
        modifiers,
    })
}

fn sniff_mime_type(path: &Path) -> std::io::Result<Option<String>> {
    let mut file = File::open(path)?;
    let mut buf = [0u8; MAGIC_SNIFF_BYTES];
    let n = file.read(&mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    let head = &buf[..n];
    if let Some(kind) = infer::get(head) {
        return Ok(Some(kind.mime_type().to_string()));
    }
    // 无魔数可识别时，对不含 NUL 且为有效 UTF-8（或仅在 8 KiB 截断边界被切开的多字节字符）的内容按纯文本处理，
    // 使 `mime_prefix = "text/"` 规则对 .txt/.log/.md 等普通文本生效。
    if !head.contains(&0) {
        let is_utf8_text = match std::str::from_utf8(head) {
            Ok(_) => true,
            Err(err) => err.error_len().is_none(),
        };
        if is_utf8_text {
            return Ok(Some("text/plain".to_string()));
        }
    }
    Ok(None)
}

/// 解析 NTFS `Zone.Identifier` 备用数据流文本中的 `[ZoneTransfer]` -> `ZoneId=N`。
pub fn parse_zone_identifier(content: &str) -> Option<u32> {
    let mut in_zone_transfer = false;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = &line[1..line.len() - 1];
            in_zone_transfer = section.trim().eq_ignore_ascii_case("ZoneTransfer");
            continue;
        }
        if in_zone_transfer
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case("ZoneId")
            && let Ok(id) = v.trim().parse::<u32>()
        {
            return Some(id);
        }
    }
    None
}

#[cfg(windows)]
fn read_ntfs_zone_id(path: &Path) -> Result<Option<u32>, String> {
    use std::ffi::OsString;

    let mut ads_os = OsString::from(path.as_os_str());
    ads_os.push(":Zone.Identifier");
    let ads_path = PathBuf::from(ads_os);

    match std::fs::read_to_string(&ads_path) {
        Ok(content) => Ok(parse_zone_identifier(&content)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => {
            // 非 NTFS 卷（如 FAT32/exFAT）不支持 ADS，Win32 错误码 123 (ERROR_INVALID_NAME) 或 1 (ERROR_INVALID_FUNCTION)
            if matches!(err.raw_os_error(), Some(1) | Some(50) | Some(123)) {
                Ok(None)
            } else {
                Err(format!("读取 Zone.Identifier 失败: {err}"))
            }
        }
    }
}

#[cfg(not(windows))]
fn read_ntfs_zone_id(_path: &Path) -> Result<Option<u32>, String> {
    Ok(None)
}

#[cfg(windows)]
fn list_running_processes() -> Result<HashSet<String>, String> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_FILES, HANDLE};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map_err(|e| format!("CreateToolhelp32Snapshot 失败: {e}"))?;

    struct SnapshotGuard(HANDLE);
    impl Drop for SnapshotGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _guard = SnapshotGuard(snapshot);

    let mut set = HashSet::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    unsafe { Process32FirstW(snapshot, &mut entry) }
        .map_err(|e| format!("Process32FirstW 失败: {e}"))?;

    loop {
        let nul_pos = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..nul_pos]).to_ascii_lowercase();
        if !name.is_empty() {
            set.insert(name);
        }
        match unsafe { Process32NextW(snapshot, &mut entry) } {
            Ok(()) => {}
            Err(err) if err.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
            Err(err) => return Err(format!("Process32NextW 失败: {err}")),
        }
    }

    Ok(set)
}

#[cfg(not(windows))]
fn list_running_processes() -> Result<HashSet<String>, String> {
    Ok(HashSet::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn parses_zone_identifier_content() {
        let sample = "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://example.com\r\n";
        assert_eq!(parse_zone_identifier(sample), Some(3));

        let other_section = "[Other]\nZoneId=3\n[ZoneTransfer]\nZoneId=4\n";
        assert_eq!(parse_zone_identifier(other_section), Some(4));

        let missing = "[Other]\nZoneId=3\n";
        assert_eq!(parse_zone_identifier(missing), None);
    }

    #[test]
    fn sniffs_png_magic_bytes_without_extension() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let file_path = std::env::temp_dir().join(format!("pylaios_magic_{nanos}"));
        let png_header: [u8; 16] = [
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R',
        ];
        std::fs::write(&file_path, png_header).unwrap();

        let ctx = enrich_request(
            std::slice::from_ref(&file_path),
            "default",
            ModifierState::default(),
            EnrichOptions {
                need_size: true,
                need_mime: true,
                need_zone: false,
                need_processes: false,
            },
        )
        .unwrap();
        assert_eq!(ctx.size_bytes, Some(16));
        assert_eq!(ctx.mime_type.as_deref(), Some("image/png"));

        let _ = std::fs::remove_file(&file_path);
    }

    #[test]
    fn sniffs_plain_text_as_text_plain_without_extension() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let file_path = std::env::temp_dir().join(format!("pylaios_text_{nanos}"));
        std::fs::write(&file_path, "plain text log line\nsecond line\n").unwrap();

        let ctx = enrich_request(
            std::slice::from_ref(&file_path),
            "default",
            ModifierState::default(),
            EnrichOptions {
                need_size: true,
                need_mime: true,
                need_zone: false,
                need_processes: false,
            },
        )
        .unwrap();
        assert_eq!(ctx.mime_type.as_deref(), Some("text/plain"));

        let _ = std::fs::remove_file(&file_path);
    }

    #[test]
    fn recognizes_directory_as_folder_pseudo_ext_even_with_dot_in_name() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir_path = std::env::temp_dir().join(format!("pylaios_dir_{nanos}.project"));
        std::fs::create_dir_all(&dir_path).unwrap();

        let ctx = enrich_request(
            std::slice::from_ref(&dir_path),
            "default",
            ModifierState::default(),
            EnrichOptions::default(),
        )
        .unwrap();
        assert!(ctx.is_dir);
        assert_eq!(ctx.primary_ext, pylaios_core::category::FOLDER_PSEUDO_EXT);

        let _ = std::fs::remove_dir_all(&dir_path);
    }
}
