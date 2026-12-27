use crate::RouterError;
use pylaios_core::RoutingRule;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read};
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

pub const DIR_CONFIG_FILENAME: &str = ".openwith.toml";
/// 目录级 `.openwith.toml` 文件大小硬上限（64 KiB），防止恶意大文件造成内存耗尽。
pub const MAX_DIR_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_ANCESTOR_DEPTH: usize = 32;
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// 校验目录自身及路径链上不存在符号链接或 Windows 重解析点，并返回规范化的真实实体目录路径。
fn verify_real_dir_without_reparse(dir_path: &Path) -> Result<PathBuf, RouterError> {
    let abs = if dir_path.is_absolute() {
        dir_path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| RouterError::DirConfigIo {
                path: dir_path.display().to_string(),
                detail: e.to_string(),
            })?
            .join(dir_path)
    };

    // 逐段检查路径链上每个已存在的目录分量，拒绝任何 symlink / junction / reparse point
    let mut prefix = PathBuf::new();
    for comp in abs.components() {
        prefix.push(comp);
        if matches!(comp, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        let meta = fs::symlink_metadata(&prefix).map_err(|e| RouterError::DirConfigIo {
            path: prefix.display().to_string(),
            detail: e.to_string(),
        })?;
        if is_symlink_or_reparse(&meta) {
            return Err(RouterError::DirConfigInvalid(format!(
                "拒绝加载包含符号链接或重解析点的目录路径: {}",
                prefix.display()
            )));
        }
    }

    let dir_meta = fs::symlink_metadata(&abs).map_err(|e| RouterError::DirConfigIo {
        path: abs.display().to_string(),
        detail: e.to_string(),
    })?;
    if !dir_meta.is_dir() {
        return Err(RouterError::DirConfigInvalid(format!(
            "目录配置目标不是有效目录: {}",
            abs.display()
        )));
    }

    fs::canonicalize(&abs).map_err(|e| RouterError::DirConfigIo {
        path: abs.display().to_string(),
        detail: e.to_string(),
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct DirOpenWithConfig {
    #[serde(default)]
    pub rules: Vec<RoutingRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredDirConfig {
    pub dir_path: PathBuf,
    pub file_path: PathBuf,
    pub sha256_hex: String,
    pub raw_bytes: Vec<u8>,
}

/// 读取并校验指定目录下的 `.openwith.toml`（拒绝符号链接/重解析点、大小受 `MAX_DIR_CONFIG_BYTES` 限制），
/// 返回规范化实体目录路径、原始内容与 SHA-256 摘要。
pub fn read_dir_config_in(dir_path: &Path) -> Result<Option<DiscoveredDirConfig>, RouterError> {
    let real_dir = verify_real_dir_without_reparse(dir_path)?;
    let file_path = real_dir.join(DIR_CONFIG_FILENAME);
    let meta = match fs::symlink_metadata(&file_path) {
        Ok(m) => m,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(RouterError::DirConfigIo {
                path: file_path.display().to_string(),
                detail: err.to_string(),
            });
        }
    };
    if is_symlink_or_reparse(&meta) {
        return Err(RouterError::DirConfigInvalid(format!(
            "拒绝加载符号链接或重解析点配置文件: {}",
            file_path.display()
        )));
    }
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > MAX_DIR_CONFIG_BYTES {
        return Err(RouterError::DirConfigInvalid(format!(
            "目录配置 {} 体积超过安全上限 ({} > {} 字节)",
            file_path.display(),
            meta.len(),
            MAX_DIR_CONFIG_BYTES
        )));
    }

    // Windows 下使用 FILE_FLAG_OPEN_REPARSE_POINT 阻止内核在打开瞬间跟随重解析点（消除 TOCTOU）
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = opts.open(&file_path).map_err(|source| RouterError::DirConfigIo {
        path: file_path.display().to_string(),
        detail: source.to_string(),
    })?;

    let handle_meta = file.metadata().map_err(|source| RouterError::DirConfigIo {
        path: file_path.display().to_string(),
        detail: source.to_string(),
    })?;
    if is_symlink_or_reparse(&handle_meta) || !handle_meta.is_file() {
        return Err(RouterError::DirConfigInvalid(format!(
            "打开后的配置文件句柄为符号链接/重解析点或非常规文件: {}",
            file_path.display()
        )));
    }
    if handle_meta.len() > MAX_DIR_CONFIG_BYTES {
        return Err(RouterError::DirConfigInvalid(format!(
            "目录配置 {} 体积超过安全上限 ({} > {} 字节)",
            file_path.display(),
            handle_meta.len(),
            MAX_DIR_CONFIG_BYTES
        )));
    }

    let mut buf = Vec::with_capacity(handle_meta.len() as usize);
    file.take(MAX_DIR_CONFIG_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|source| RouterError::DirConfigIo {
            path: file_path.display().to_string(),
            detail: source.to_string(),
        })?;
    if buf.len() as u64 > MAX_DIR_CONFIG_BYTES {
        return Err(RouterError::DirConfigInvalid(format!(
            "目录配置 {} 体积超过安全上限 ({} 字节)",
            file_path.display(),
            MAX_DIR_CONFIG_BYTES
        )));
    }

    let mut hasher = Sha256::new();
    hasher.update(&buf);
    let sha256_hex = format!("{:x}", hasher.finalize());

    Ok(Some(DiscoveredDirConfig {
        dir_path: real_dir,
        file_path,
        sha256_hex,
        raw_bytes: buf,
    }))
}

/// 从目标文件所在目录向上最多查找 32 层，返回最近的一个 `.openwith.toml` 及其 SHA-256 摘要。
/// 注意：调用方必须先校验 `(dir_path, sha256_hex)` 已在受信任白名单中，绝不可直接执行未受信任配置。
pub fn find_nearest_dir_config(target: &Path) -> Result<Option<DiscoveredDirConfig>, RouterError> {
    let start_dir = if target.is_dir() {
        Some(target)
    } else {
        target.parent()
    };
    let mut cur = start_dir;
    let mut depth = 0usize;
    while let Some(dir) = cur {
        if depth >= MAX_ANCESTOR_DEPTH {
            break;
        }
        // 大多数目录并没有 .openwith.toml：先用一次轻量元数据探测快速跳过，
        // 避免为每个祖先目录重复校验整条路径链（深路径下会产生 O(depth²) 次 syscall）。
        let candidate = dir.join(DIR_CONFIG_FILENAME);
        match fs::symlink_metadata(&candidate) {
            Ok(_) => {
                if let Some(found) = read_dir_config_in(dir)? {
                    return Ok(Some(found));
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(RouterError::DirConfigIo {
                    path: candidate.display().to_string(),
                    detail: err.to_string(),
                });
            }
        }
        cur = dir.parent();
        depth += 1;
    }
    Ok(None)
}

/// 解析已通过 SHA-256 信任校验的 `.openwith.toml` 原始字节。
pub fn parse_trusted_dir_config(raw_bytes: &[u8]) -> Result<DirOpenWithConfig, RouterError> {
    let text = std::str::from_utf8(raw_bytes)
        .map_err(|e| RouterError::DirConfigInvalid(format!(".openwith.toml 非有效 UTF-8: {e}")))?;
    toml::from_str::<DirOpenWithConfig>(text)
        .map_err(|e| RouterError::DirConfigInvalid(format!("解析 .openwith.toml 失败: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn discovers_hashes_and_parses_nearest_dir_config() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("pylaios_dir_cfg_{nanos}"));
        let nested = root.join("src").join("sub");
        fs::create_dir_all(&nested).unwrap();

        let toml_body = r#"
[[rules]]
name = "本项目 Rust 直开"
ext = ["rs"]
action = "open"
target = "app:vscode"
"#;
        fs::write(root.join(DIR_CONFIG_FILENAME), toml_body).unwrap();
        let target = nested.join("main.rs");
        fs::write(&target, "fn main() {}").unwrap();

        let discovered = find_nearest_dir_config(&target).unwrap().unwrap();
        assert_eq!(discovered.dir_path, fs::canonicalize(&root).unwrap());
        assert_eq!(discovered.sha256_hex.len(), 64);

        let parsed = parse_trusted_dir_config(&discovered.raw_bytes).unwrap();
        assert_eq!(parsed.rules.len(), 1);
        assert_eq!(parsed.rules[0].name, "本项目 Rust 直开");

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_oversized_dir_config() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("pylaios_dir_cfg_big_{nanos}"));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join(DIR_CONFIG_FILENAME),
            vec![b'#'; (MAX_DIR_CONFIG_BYTES as usize) + 16],
        )
        .unwrap();

        let err = read_dir_config_in(&root).unwrap_err();
        assert!(matches!(err, RouterError::DirConfigInvalid(_)));

        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn rejects_directory_junction_reparse_point() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("pylaios_dir_cfg_junc_{nanos}"));
        let real_target = base.join("outside");
        let junction = base.join("linked_project");
        fs::create_dir_all(&real_target).unwrap();
        fs::write(real_target.join(DIR_CONFIG_FILENAME), "rules = []\n").unwrap();

        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction.to_string_lossy(),
                &real_target.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "创建测试 junction 失败");

        let err = read_dir_config_in(&junction).unwrap_err();
        assert!(matches!(err, RouterError::DirConfigInvalid(_)));

        // find_nearest_dir_config 的快速存在性探测必须仍然拒绝含配置的重解析点目录。
        let target = junction.join("main.rs");
        let err = find_nearest_dir_config(&target).unwrap_err();
        assert!(matches!(err, RouterError::DirConfigInvalid(_)));

        let _ = fs::remove_dir(&junction);
        let _ = fs::remove_dir_all(&base);
    }
}
