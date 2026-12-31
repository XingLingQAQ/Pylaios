use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const PEEK_READ_CAP_BYTES: u64 = 8 * 1024;
const PEEK_MAX_LINES: usize = 10;
const PEEK_MAX_CHARS: usize = 520;
const DIR_ENTRY_SAMPLE_CAP: usize = 1000;

/// Picker 轻量文件速览摘要（严格有界读取，毫秒级完成）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePeekInfo {
    pub size_bytes: Option<u64>,
    pub kind_badge: String,
    pub meta_line: String,
    pub preview_text: String,
}

pub fn format_human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 为 Picker 面板生成轻量速览内容：
/// - 多选时汇总条目清单与总大小；
/// - 目录时统计前 1000 项文件/子目录数量；
/// - 单文件时读取前 8 KiB 识别 MIME/纯文本并展示安全截断片段。
pub fn build_file_peek(files: &[PathBuf]) -> FilePeekInfo {
    if files.is_empty() {
        return FilePeekInfo {
            size_bytes: None,
            kind_badge: "无目标".to_string(),
            meta_line: "未传入任何文件或文件夹".to_string(),
            preview_text: String::new(),
        };
    }

    if files.len() > 1 {
        let mut total_bytes: u64 = 0;
        let mut has_file = false;
        let mut dir_count = 0usize;
        let mut unreadable_count = 0usize;
        for f in files {
            match fs::metadata(f) {
                Ok(meta) => {
                    if meta.is_dir() {
                        dir_count += 1;
                    } else {
                        has_file |= meta.is_file();
                        total_bytes = total_bytes.saturating_add(meta.len());
                    }
                }
                Err(_) => {
                    unreadable_count += 1;
                }
            }
        }
        let mut lines = Vec::new();
        for (idx, f) in files.iter().take(6).enumerate() {
            let name = f
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| f.display().to_string());
            lines.push(format!("{}. {}", idx + 1, name));
        }
        if files.len() > 6 {
            lines.push(format!("... 其余 {} 项未展开", files.len() - 6));
        }
        let err_suffix = if unreadable_count > 0 {
            format!(" · {unreadable_count} 项无法读取")
        } else {
            String::new()
        };
        return FilePeekInfo {
            size_bytes: has_file.then_some(total_bytes),
            kind_badge: format!("多选 ({} 项)", files.len()),
            meta_line: format!(
                "文件总计 {} · 目录 {} 个{err_suffix}",
                format_human_size(total_bytes),
                dir_count
            ),
            preview_text: lines.join("\n"),
        };
    }

    peek_single_path(&files[0])
}

fn peek_single_path(path: &Path) -> FilePeekInfo {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(err) => {
            return FilePeekInfo {
                size_bytes: None,
                kind_badge: "不可读取".to_string(),
                meta_line: path.display().to_string(),
                preview_text: format!("读取目标元数据失败: {err}"),
            };
        }
    };

    if meta.is_dir() {
        let rd = match fs::read_dir(path) {
            Ok(rd) => rd,
            Err(err) => {
                return FilePeekInfo {
                    size_bytes: None,
                    kind_badge: "目录不可读".to_string(),
                    meta_line: path.display().to_string(),
                    preview_text: format!("无法读取目录内容: {err}"),
                };
            }
        };
        let mut file_cnt = 0usize;
        let mut sub_dir_cnt = 0usize;
        let mut entry_errors = 0usize;
        let mut truncated = false;
        let mut sample_names = Vec::new();
        for (idx, entry) in rd.enumerate() {
            if idx >= DIR_ENTRY_SAMPLE_CAP {
                truncated = true;
                break;
            }
            match entry {
                Ok(e) => match e.file_type() {
                    Ok(ft) => {
                        let is_d = ft.is_dir();
                        if is_d {
                            sub_dir_cnt += 1;
                        } else {
                            file_cnt += 1;
                        }
                        if sample_names.len() < 8 {
                            let tag = if is_d { "[目录]" } else { "[文件]" };
                            sample_names.push(format!("{tag} {}", e.file_name().to_string_lossy()));
                        }
                    }
                    Err(_) => {
                        entry_errors += 1;
                    }
                },
                Err(_) => {
                    entry_errors += 1;
                }
            }
        }
        let suffix = if truncated { "+" } else { "" };
        let err_suffix = if entry_errors > 0 {
            format!(" · {entry_errors} 项读取失败")
        } else {
            String::new()
        };
        return FilePeekInfo {
            size_bytes: None,
            kind_badge: "文件夹".to_string(),
            meta_line: format!(
                "子目录 {sub_dir_cnt}{suffix} · 文件 {file_cnt}{suffix}{err_suffix}"
            ),
            preview_text: if sample_names.is_empty() && entry_errors == 0 {
                "（空目录）".to_string()
            } else if sample_names.is_empty() {
                format!("部分目录项无法读取（{entry_errors} 项失败）")
            } else {
                sample_names.join("\n")
            },
        };
    }

    let size_label = format_human_size(meta.len());
    let mut buf = Vec::new();
    match File::open(path) {
        Ok(f) => {
            if let Err(err) = f.take(PEEK_READ_CAP_BYTES).read_to_end(&mut buf) {
                return FilePeekInfo {
                    size_bytes: meta.is_file().then_some(meta.len()),
                    kind_badge: "读取受限".to_string(),
                    meta_line: size_label,
                    preview_text: format!("无法读取文件预览片段: {err}"),
                };
            }
        }
        Err(err) => {
            return FilePeekInfo {
                size_bytes: meta.is_file().then_some(meta.len()),
                kind_badge: "读取受限".to_string(),
                meta_line: size_label,
                preview_text: format!("无法打开文件: {err}"),
            };
        }
    }

    if let Some(kind) = infer::get(&buf) {
        return FilePeekInfo {
            size_bytes: meta.is_file().then_some(meta.len()),
            kind_badge: kind.extension().to_ascii_uppercase(),
            meta_line: format!("{size_label} · MIME: {}", kind.mime_type()),
            preview_text: format!(
                "识别为 {}（{}）\n路径: {}",
                kind.mime_type(),
                size_label,
                path.display()
            ),
        };
    }

    // 无二进制 Magic 时判断是否包含 NUL 字节，区分纯文本与未知二进制
    if buf.contains(&0) {
        return FilePeekInfo {
            size_bytes: meta.is_file().then_some(meta.len()),
            kind_badge: "二进制文件".to_string(),
            meta_line: format!("{size_label} · 含 NUL 字节"),
            preview_text: format!("二进制内容不展示纯文本预览\n路径: {}", path.display()),
        };
    }

    let (text, encoding_label): (std::borrow::Cow<'_, str>, &str) = match std::str::from_utf8(&buf)
    {
        Ok(valid) => (std::borrow::Cow::Borrowed(valid), "UTF-8 预览"),
        Err(err) if err.error_len().is_none() => {
            // 仅在 8 KiB 截断边界切分了多字节 UTF-8 字符，取截断前的有效 UTF-8 前缀
            let valid = std::str::from_utf8(&buf[..err.valid_up_to()]).unwrap_or("");
            (std::borrow::Cow::Borrowed(valid), "UTF-8 预览")
        }
        Err(_) => (
            String::from_utf8_lossy(&buf),
            "非 UTF-8 文本（已按替换字符预览）",
        ),
    };
    let mut preview_lines = Vec::new();
    let mut char_budget = PEEK_MAX_CHARS;
    for line in text.lines().take(PEEK_MAX_LINES) {
        let cleaned: String = line
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .take(char_budget)
            .collect();
        char_budget = char_budget.saturating_sub(cleaned.chars().count());
        preview_lines.push(cleaned);
        if char_budget == 0 {
            break;
        }
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| format!(".{} 文本", s.to_ascii_lowercase()))
        .unwrap_or_else(|| "纯文本".to_string());

    FilePeekInfo {
        size_bytes: meta.is_file().then_some(meta.len()),
        kind_badge: ext,
        meta_line: format!("{size_label} · {encoding_label}"),
        preview_text: if preview_lines.is_empty() {
            "（空文件）".to_string()
        } else {
            preview_lines.join("\n")
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn peeks_utf8_text_file_with_line_and_size_summary() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let file = std::env::temp_dir().join(format!("pylaios_peek_{nanos}.rs"));
        fs::write(&file, "fn main() {\n    println!(\"hello pylaios\");\n}\n").unwrap();

        let peek = build_file_peek(std::slice::from_ref(&file));
        assert_eq!(peek.kind_badge, ".rs 文本");
        let len = file.metadata().unwrap().len();
        assert_eq!(peek.size_bytes, Some(len));
        let multiple =
            build_file_peek(&[file.clone(), file.clone(), file.with_extension("missing")]);
        assert_eq!(multiple.size_bytes, Some(2 * len));
        assert!(multiple.meta_line.contains("1 项无法读取"));
        assert!(peek.preview_text.contains("hello pylaios"));

        let _ = fs::remove_file(&file);
    }

    #[test]
    fn peeks_png_binary_magic_without_text_garbage() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let file = std::env::temp_dir().join(format!("pylaios_peek_{nanos}.bin"));
        fs::write(
            &file,
            [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00],
        )
        .unwrap();

        let peek = build_file_peek(std::slice::from_ref(&file));
        assert_eq!(peek.kind_badge, "PNG");
        assert!(peek.meta_line.contains("image/png"));

        let _ = fs::remove_file(&file);
    }
}
