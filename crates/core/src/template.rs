use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TemplateError {
    #[error("路径包含非有效 UTF-8 字符，无法渲染为文本参数: {path:?}")]
    NonUtf8Path { path: PathBuf },
}

fn require_utf8(path: &Path) -> Result<&str, TemplateError> {
    path.to_str().ok_or_else(|| TemplateError::NonUtf8Path {
        path: path.to_path_buf(),
    })
}

/// 将 Windows 绝对盘符路径转换为 WSL 路径（例如 `D:\Project\a.conf` -> `/mnt/d/Project/a.conf`）。
/// 仅处理明确的盘符绝对路径（含 `\\?\D:\...` 扩展前缀）；`\\?\UNC\server\share`（大小写不敏感）转为 `//server/share`，
/// `C:foo` 驱动器相对路径与普通 UNC 路径不做误转。
pub fn to_wsl_path(path: &Path) -> Result<String, TemplateError> {
    let raw = require_utf8(path)?;
    if raw.len() >= 8 && raw.as_bytes()[..8].eq_ignore_ascii_case(br"\\?\UNC\") {
        return Ok(format!("//{}", raw[8..].replace('\\', "/")));
    }
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let bytes = stripped.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = stripped[2..].replace('\\', "/");
        Ok(format!("/mnt/{drive}{rest}"))
    } else {
        Ok(stripped.replace('\\', "/"))
    }
}

/// 将反斜杠统一替换为 POSIX 斜杠。
pub fn to_posix_path(path: &Path) -> Result<String, TemplateError> {
    Ok(require_utf8(path)?.replace('\\', "/"))
}

/// 向上查找最近的 `.git` 目录或文件，未命中时回退到目标父目录。
pub fn find_git_root(path: &Path) -> PathBuf {
    let start_dir = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    };

    let mut current = Some(start_dir.as_path());
    while let Some(dir) = current {
        if dir.join(".git").exists() {
            return dir.to_path_buf();
        }
        current = dir.parent();
    }

    start_dir
}

/// 判断参数模板是否引用了目标文件路径相关的占位符。
///
/// 无目标启动（如后台"立即启动/测试方案"）时应过滤这类参数，避免把 `{path}` 字面量传给进程。
pub fn template_uses_targets(template: &str) -> bool {
    const KEYS: [&str; 10] = [
        "{paths}",
        "{path}",
        "{dir}",
        "{name}",
        "{stem}",
        "{ext}",
        "{git_root}",
        "{wsl_path}",
        "{posix_path}",
        "{path[",
    ];
    KEYS.iter().any(|key| template.contains(key))
}

/// 渲染单条命令行参数模板，支持 `{paths}` 展开为多个独立参数。
/// 遇到非有效 UTF-8 路径时显式返回错误，不做有损 `` 替换。
pub fn render_args(templates: &[String], targets: &[PathBuf]) -> Result<Vec<String>, TemplateError> {
    let mut rendered = Vec::with_capacity(templates.len());
    let primary = targets.first().map(PathBuf::as_path);

    for tpl in templates {
        if tpl == "{paths}" {
            for p in targets {
                rendered.push(require_utf8(p)?.to_string());
            }
            continue;
        }
        rendered.push(render_single_token(tpl, primary, targets)?);
    }

    Ok(rendered)
}

/// 单遍从左到右扫描并替换原始模板中的占位符，绝不对替换后的值进行二次扫描，避免占位符互相污染。
pub fn render_single_token(
    template: &str,
    primary: Option<&Path>,
    targets: &[PathBuf],
) -> Result<String, TemplateError> {
    let mut out = String::with_capacity(template.len());
    let bytes = template.as_bytes();
    let mut cursor = 0usize;

    while cursor < bytes.len() {
        let Some(rel_open) = template[cursor..].find('{') else {
            out.push_str(&template[cursor..]);
            break;
        };
        let open = cursor + rel_open;
        out.push_str(&template[cursor..open]);

        let Some(rel_close) = template[open + 1..].find('}') else {
            out.push_str(&template[open..]);
            break;
        };
        let close = open + 1 + rel_close;
        let key = &template[open + 1..close];

        if let Some(replacement) = resolve_placeholder(key, primary, targets)? {
            out.push_str(&replacement);
            cursor = close + 1;
        } else {
            out.push('{');
            cursor = open + 1;
        }
    }

    Ok(out)
}

fn resolve_placeholder(
    key: &str,
    primary: Option<&Path>,
    targets: &[PathBuf],
) -> Result<Option<String>, TemplateError> {
    if let Some(idx_str) = key.strip_prefix("path[").and_then(|s| s.strip_suffix(']'))
        && let Ok(idx) = idx_str.parse::<usize>()
    {
        return match targets.get(idx) {
            Some(p) => Ok(Some(require_utf8(p)?.to_string())),
            None => Ok(None),
        };
    }

    let Some(p) = primary else {
        return Ok(None);
    };

    match key {
        "path" => Ok(Some(require_utf8(p)?.to_string())),
        "dir" => {
            if p.is_dir() {
                Ok(Some(require_utf8(p)?.to_string()))
            } else {
                match p.parent() {
                    Some(d) => Ok(Some(require_utf8(d)?.to_string())),
                    None => Ok(Some(String::new())),
                }
            }
        }
        "name" => match p.file_name() {
            Some(n) => {
                let s = n.to_str().ok_or_else(|| TemplateError::NonUtf8Path {
                    path: p.to_path_buf(),
                })?;
                Ok(Some(s.to_string()))
            }
            None => Ok(Some(String::new())),
        },
        "stem" => match p.file_stem() {
            Some(s) => {
                let st = s.to_str().ok_or_else(|| TemplateError::NonUtf8Path {
                    path: p.to_path_buf(),
                })?;
                Ok(Some(st.to_string()))
            }
            None => Ok(Some(String::new())),
        },
        "ext" => match p.extension() {
            Some(e) => {
                let es = e.to_str().ok_or_else(|| TemplateError::NonUtf8Path {
                    path: p.to_path_buf(),
                })?;
                Ok(Some(es.to_string()))
            }
            None => Ok(Some(String::new())),
        },
        "git_root" => {
            let root = find_git_root(p);
            Ok(Some(require_utf8(&root)?.to_string()))
        }
        "wsl_path" => Ok(Some(to_wsl_path(p)?)),
        "posix_path" => Ok(Some(to_posix_path(p)?)),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_windows_path_to_wsl_strictly() {
        assert_eq!(
            to_wsl_path(Path::new(r"D:\Project\Pylaios\a.conf")).unwrap(),
            "/mnt/d/Project/Pylaios/a.conf"
        );
        assert_eq!(
            to_wsl_path(Path::new(r"\\?\D:\Project\a.conf")).unwrap(),
            "/mnt/d/Project/a.conf"
        );
        assert_eq!(to_wsl_path(Path::new(r"C:\")).unwrap(), "/mnt/c/");
        assert_eq!(to_wsl_path(Path::new("C:foo")).unwrap(), "C:foo");
        assert_eq!(
            to_wsl_path(Path::new(r"\\server\share\a.txt")).unwrap(),
            "//server/share/a.txt"
        );
        assert_eq!(
            to_wsl_path(Path::new(r"\\?\UNC\server\share\a.txt")).unwrap(),
            "//server/share/a.txt"
        );
        assert_eq!(
            to_wsl_path(Path::new(r"\\?\Unc\server\share\a.txt")).unwrap(),
            "//server/share/a.txt"
        );
    }

    #[test]
    fn renders_without_placeholder_reexpansion_pollution() {
        let targets = vec![PathBuf::from(r"C:\work\{dir}.txt")];
        let out = render_single_token("{path}", targets.first().map(PathBuf::as_path), &targets)
            .unwrap();
        assert_eq!(out, r"C:\work\{dir}.txt");
    }

    #[cfg(windows)]
    #[test]
    fn rejects_non_utf8_windows_path_instead_of_lossy_replacement() {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;

        let bad = PathBuf::from(OsString::from_wide(&[
            b'C' as u16,
            b':' as u16,
            b'\\' as u16,
            0xD800,
        ]));
        let res = render_args(&["{paths}".to_string()], &[bad]);
        assert!(matches!(res, Err(TemplateError::NonUtf8Path { .. })));
    }

    #[test]
    fn renders_diff_and_multi_paths() {
        let targets = vec![
            PathBuf::from(r"D:\Project\a.toml"),
            PathBuf::from(r"D:\Project\b.toml"),
        ];
        let diff_args = render_args(
            &[
                "--diff".to_string(),
                "{path[0]}".to_string(),
                "{path[1]}".to_string(),
            ],
            &targets,
        )
        .unwrap();
        assert_eq!(
            diff_args,
            vec!["--diff", r"D:\Project\a.toml", r"D:\Project\b.toml"]
        );

        let merged = render_args(&["-r".to_string(), "{paths}".to_string()], &targets).unwrap();
        assert_eq!(
            merged,
            vec!["-r", r"D:\Project\a.toml", r"D:\Project\b.toml"]
        );
    }

    #[test]
    fn renders_file_parts_and_wsl() {
        let targets = vec![PathBuf::from(r"D:\Project\Pylaios\DESIGN.md")];
        let out = render_single_token(
            "{dir}|{name}|{stem}|{ext}|{wsl_path}",
            targets.first().map(PathBuf::as_path),
            &targets,
        )
        .unwrap();
        assert_eq!(
            out,
            r"D:\Project\Pylaios|DESIGN.md|DESIGN|md|/mnt/d/Project/Pylaios/DESIGN.md"
        );
    }
}
