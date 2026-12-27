use std::path::{Path, PathBuf};
use thiserror::Error;

/// 图标缓存 / UI 显示图标最大边长；40px 控件的 64px 资源保留高 DPI 清晰度。
pub const MAX_ICON_DIMENSION: u32 = 64;
/// Win32 源 HICON 读取安全上限，过大的源会在入缓存前降采样。
const MAX_SOURCE_ICON_DIMENSION: u32 = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Error)]
pub enum IconError {
    #[cfg(not(windows))]
    #[error("应用图标提取仅支持 Windows 平台")]
    UnsupportedPlatform,
    #[error("Win32 图标提取失败 ({op}): {detail}")]
    Win32 { op: &'static str, detail: String },
}

/// 展开路径中的 Windows 环境变量（如 `%windir%`、`%ProgramFiles(x86)%`）。
#[cfg(windows)]
fn expand_env_vars(raw: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows::core::HSTRING;

    if !raw.contains('%') {
        return raw.to_string();
    }
    let src = HSTRING::from(raw);
    let required = unsafe { ExpandEnvironmentStringsW(&src, None) };
    if required == 0 || required > 32_768 {
        return raw.to_string();
    }
    let mut buf = vec![0u16; required as usize];
    let written = unsafe { ExpandEnvironmentStringsW(&src, Some(&mut buf)) };
    if written == 0 || written as usize > buf.len() {
        return raw.to_string();
    }
    let len = buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(written.saturating_sub(1) as usize);
    String::from_utf16_lossy(&buf[..len])
}

#[cfg(not(windows))]
fn expand_env_vars(raw: &str) -> String {
    raw.to_string()
}

/// 解析 `icon_location`（如 `"C:\App\app.exe,0"` 或 `"%windir%\system32\notepad.exe,0"`），
/// 自动展开环境变量，返回规范化的源路径与图标索引；若为空或未提供则回退到 `(exec_path, 0)`。
pub fn resolve_icon_source(exec_path: &Path, icon_location: Option<&str>) -> (PathBuf, i32) {
    let Some(raw) = icon_location.map(str::trim).filter(|s| !s.is_empty()) else {
        return (exec_path.to_path_buf(), 0);
    };

    // 从右侧寻找最后一个逗号，支持路径中含逗号
    if let Some((path_part, idx_part)) = raw.rsplit_once(',')
        && let Ok(index) = idx_part.trim().parse::<i32>()
    {
        let clean = path_part.trim().trim_matches('"');
        if !clean.is_empty() {
            return (PathBuf::from(expand_env_vars(clean)), index);
        }
    }

    let clean = raw.trim_matches('"');
    if clean.is_empty() {
        (exec_path.to_path_buf(), 0)
    } else {
        (PathBuf::from(expand_env_vars(clean)), 0)
    }
}

#[cfg(windows)]
fn extract_icon_from_source(src_path: &Path, icon_index: i32) -> Result<Option<ExtractedIcon>, IconError> {
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::{
        ExtractIconExW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
    use windows::core::HSTRING;

    struct IconGuard(HICON);
    impl Drop for IconGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = DestroyIcon(self.0);
                }
            }
        }
    }

    if !src_path.exists() {
        return Ok(None);
    }

    let src_h = HSTRING::from(src_path.as_os_str());
    let mut large_icon = HICON::default();
    let extracted = unsafe { ExtractIconExW(&src_h, icon_index, Some(&mut large_icon), None, 1) };

    let hicon = if extracted > 0 && !large_icon.is_invalid() {
        IconGuard(large_icon)
    } else {
        // 回退使用 SHGetFileInfoW 获取外壳大图标（覆盖 .bat/.cmd/无内嵌资源的绿色程序）
        let mut shfi = SHFILEINFOW::default();
        let res = unsafe {
            SHGetFileInfoW(
                &src_h,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut shfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            )
        };
        if res == 0 || shfi.hIcon.is_invalid() {
            return Ok(None);
        }
        IconGuard(shfi.hIcon)
    };

    hicon_to_rgba(hicon.0).map(Some)
}

/// 从可执行文件或自定义图标源提取 32-bit RGBA 图标像素。
/// 若 `icon_location` 指向的文件不存在或无法提取图标，自动回退到 `exec_path` 本身。
#[cfg(windows)]
pub fn extract_app_icon(
    exec_path: &Path,
    icon_location: Option<&str>,
) -> Result<Option<ExtractedIcon>, IconError> {
    let (src_path, icon_index) = resolve_icon_source(exec_path, icon_location);
    if let Some(icon) = extract_icon_from_source(&src_path, icon_index)? {
        return Ok(Some(icon));
    }
    if src_path != exec_path || icon_index != 0 {
        return extract_icon_from_source(exec_path, 0);
    }
    Ok(None)
}

#[cfg(not(windows))]
pub fn extract_app_icon(
    _exec_path: &Path,
    _icon_location: Option<&str>,
) -> Result<Option<ExtractedIcon>, IconError> {
    Err(IconError::UnsupportedPlatform)
}

#[cfg(windows)]
fn hicon_to_rgba(
    hicon: windows::Win32::UI::WindowsAndMessaging::HICON,
) -> Result<ExtractedIcon, IconError> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    struct BitmapGuard(HBITMAP);
    impl Drop for BitmapGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(self.0.0));
                }
            }
        }
    }

    struct DcGuard(HDC);
    impl Drop for DcGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = DeleteDC(self.0);
                }
            }
        }
    }

    let mut info = ICONINFO::default();
    unsafe { GetIconInfo(hicon, &mut info) }.map_err(|e| IconError::Win32 {
        op: "GetIconInfo",
        detail: e.to_string(),
    })?;
    let color_bmp = BitmapGuard(info.hbmColor);
    let mask_bmp = BitmapGuard(info.hbmMask);

    let target_bmp = if !color_bmp.0.is_invalid() {
        color_bmp.0
    } else if !mask_bmp.0.is_invalid() {
        mask_bmp.0
    } else {
        return Err(IconError::Win32 {
            op: "GetIconInfo",
            detail: "图标不包含有效的位图句柄".to_string(),
        });
    };

    let mut bm = BITMAP::default();
    let obj_bytes = unsafe {
        GetObjectW(
            HGDIOBJ(target_bmp.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut BITMAP as *mut _),
        )
    };
    if obj_bytes == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return Err(IconError::Win32 {
            op: "GetObjectW",
            detail: "无法读取图标位图尺寸".to_string(),
        });
    }

    let width = bm.bmWidth as u32;
    // 单色图标没有 hbmColor 时，hbmMask 高度为 2*H（AND + XOR）
    let height = if color_bmp.0.is_invalid() && bm.bmHeight >= 2 {
        (bm.bmHeight / 2) as u32
    } else {
        bm.bmHeight as u32
    };
    if width == 0
        || height == 0
        || width > MAX_SOURCE_ICON_DIMENSION
        || height > MAX_SOURCE_ICON_DIMENSION
    {
        return Err(IconError::Win32 {
            op: "hicon_to_rgba",
            detail: format!(
                "图标位图尺寸超出安全上限 ({width}x{height}，上限 {MAX_SOURCE_ICON_DIMENSION}x{MAX_SOURCE_ICON_DIMENSION})"
            ),
        });
    }
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| IconError::Win32 {
            op: "hicon_to_rgba",
            detail: "图标像素数溢出".to_string(),
        })?;
    let byte_len = pixel_count.checked_mul(4).ok_or_else(|| IconError::Win32 {
        op: "hicon_to_rgba",
        detail: "图标字节缓冲区溢出".to_string(),
    })?;

    let dc = DcGuard(unsafe { CreateCompatibleDC(HDC::default()) });
    if dc.0.is_invalid() {
        return Err(IconError::Win32 {
            op: "CreateCompatibleDC",
            detail: "创建兼容设备上下文失败".to_string(),
        });
    }

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // 负高度表示 Top-Down 扫描行，输出 RGBA 像素缓冲（与 UI 图标纹理布局一致）
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bgra = vec![0u8; byte_len];
    let lines = unsafe {
        GetDIBits(
            dc.0,
            target_bmp,
            0,
            height,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    if lines < 0 || lines as u32 != height {
        return Err(IconError::Win32 {
            op: "GetDIBits(color)",
            detail: format!("读取图标 32-bit 像素行数不完整（期望 {height}，实际 {lines}）"),
        });
    }

    // BGRA -> RGBA，并检测是否为无 Alpha 通道的传统 24-bit 图标
    let mut has_any_alpha = false;
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
        if px[3] != 0 {
            has_any_alpha = true;
        }
    }

    if !has_any_alpha {
        if !mask_bmp.0.is_invalid() {
            let mut mask_buf = vec![0u8; byte_len];
            let mut mask_bmi = bmi;
            let mask_lines = unsafe {
                GetDIBits(
                    dc.0,
                    mask_bmp.0,
                    0,
                    height,
                    Some(mask_buf.as_mut_ptr() as *mut _),
                    &mut mask_bmi,
                    DIB_RGB_COLORS,
                )
            };
            if mask_lines < 0 || mask_lines as u32 != height {
                return Err(IconError::Win32 {
                    op: "GetDIBits(mask)",
                    detail: format!(
                        "读取图标掩码位图行数不完整（期望 {height}，实际 {mask_lines}）"
                    ),
                });
            }
            for (px, mask_px) in bgra
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(mask_buf.as_chunks::<4>().0.iter())
            {
                // 掩码像素全黑(0)表示不透明，白色(255)表示透明
                px[3] = if mask_px[0] == 0 { 255 } else { 0 };
            }
        } else {
            for px in bgra.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
        }
    }

    let image =
        image::RgbaImage::from_raw(width, height, bgra).ok_or_else(|| IconError::Win32 {
            op: "hicon_to_rgba",
            detail: "图标像素缓冲区长度与尺寸不匹配".to_string(),
        })?;
    let max_dimension = width.max(height);
    let (width, height, rgba) = if max_dimension > MAX_ICON_DIMENSION {
        let scaled_width = ((width as u64 * u64::from(MAX_ICON_DIMENSION))
            / u64::from(max_dimension))
        .max(1) as u32;
        let scaled_height = ((height as u64 * u64::from(MAX_ICON_DIMENSION))
            / u64::from(max_dimension))
        .max(1) as u32;
        let scaled = image::imageops::resize(
            &image,
            scaled_width,
            scaled_height,
            image::imageops::FilterType::Triangle,
        );
        (scaled_width, scaled_height, scaled.into_raw())
    } else {
        (width, height, image.into_raw())
    };

    Ok(ExtractedIcon {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_icon_location_with_positive_and_negative_indices() {
        let exe = Path::new(r"C:\Tools\app.exe");
        assert_eq!(
            resolve_icon_source(exe, None),
            (PathBuf::from(r"C:\Tools\app.exe"), 0)
        );
        assert_eq!(
            resolve_icon_source(exe, Some(r#""C:\Icons\my,app.dll",-101"#)),
            (PathBuf::from(r"C:\Icons\my,app.dll"), -101)
        );
        assert_eq!(
            resolve_icon_source(exe, Some(r"C:\Icons\custom.ico")),
            (PathBuf::from(r"C:\Icons\custom.ico"), 0)
        );
    }

    #[cfg(windows)]
    #[test]
    fn extracts_real_icon_from_windows_notepad() {
        let notepad = Path::new(r"C:\Windows\System32\notepad.exe");
        if notepad.exists() {
            let icon = extract_app_icon(notepad, None).unwrap().unwrap();
            assert!(icon.width >= 16 && icon.height >= 16);
            assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);

            // 验证包含 %windir% 环境变量的快捷方式 icon_location 也能正常展开并提取
            let (expanded, idx) =
                resolve_icon_source(notepad, Some(r"%windir%\system32\notepad.exe,0"));
            assert_eq!(idx, 0);
            assert!(expanded.exists(), "expected expanded path to exist: {expanded:?}");
            let icon_env = extract_app_icon(notepad, Some(r"%windir%\system32\notepad.exe,0"))
                .unwrap()
                .unwrap();
            assert!(icon_env.width >= 16 && icon_env.height >= 16);

            // 验证无效 icon_location 能回退到 exec_path 提取
            let icon_fallback = extract_app_icon(notepad, Some(r"C:\NonExistent\missing.ico,0"))
                .unwrap()
                .unwrap();
            assert!(icon_fallback.width >= 16 && icon_fallback.height >= 16);
        }
    }
}
