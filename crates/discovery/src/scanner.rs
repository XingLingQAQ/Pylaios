pub(crate) mod filters;

use crate::search::build_pinyin_keys;
use pylaios_core::{AppEntry, AppSourceKind, DiscoveryConfig, now_unix_secs};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use thiserror::Error;
use tracing::warn;

const MAX_SCAN_DEPTH: usize = 16;
const MAX_SCAN_FILES: usize = 10_000;

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("无效的过滤正则表达式 `{pattern}`: {source}")]
    InvalidRegex {
        pattern: String,
        #[source]
        source: regex::Error,
    },
    #[error("读取扫描目录 `{path}` 失败: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("打开注册表键 {hive} 失败 (Win32 错误码 {code})")]
    RegistryOpen { hive: &'static str, code: u32 },
    #[error("COM STA 初始化失败 (HRESULT = 0x{hresult:08x})")]
    ComInit { hresult: u32 },
    #[error("COM 解析线程异常终止")]
    ComThreadPanicked,
    #[error("解析 Windows 命令行参数失败")]
    CommandLineParseFailed,
}

/// 单个应用源的扫描结果。`complete == false` 表示扫描过程中遇到子项读取/枚举错误或达到上限，
/// 仍可 UPSERT 已发现的应用，但禁止清理该源的旧记录。
#[derive(Debug)]
pub struct SourceScanResult {
    pub entries: Vec<AppEntry>,
    pub complete: bool,
}

#[derive(Debug)]
pub struct DiscoveryOutcome {
    pub apps: Vec<AppEntry>,
    pub(crate) secondary_ids: HashSet<String>,
    pub succeeded_sources: Vec<AppSourceKind>,
    pub partial_sources: Vec<AppSourceKind>,
    pub failed_sources: Vec<(AppSourceKind, ScanError)>,
}

pub trait AppSource {
    fn source_kind(&self) -> AppSourceKind;
    fn discover(&self, now: i64) -> Result<SourceScanResult, ScanError>;
}

/// 生成基于无损规范化路径 + 启动参数的稳定去重 ID（保留完整 SHA-256 摘要）。
pub fn compute_app_id(exec_path: &Path, default_args: &[String]) -> String {
    let key_bytes = normalize_path_key_bytes(exec_path);
    let mut hasher = Sha256::new();
    hasher.update(&key_bytes);
    hasher.update(b"\0\0");
    for arg in default_args {
        hasher.update(arg.as_bytes());
        hasher.update(b"\0");
    }
    let digest = hasher.finalize();
    format!("app:{:x}", digest)
}

/// 生成无损、大小写与斜杠归一化的路径键字节序列，避免 `to_string_lossy` 在非标准 UTF-16 路径下碰撞。
pub fn normalize_path_key_bytes(path: &Path) -> Vec<u8> {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let units: Vec<u16> = canonical.as_os_str().encode_wide().collect();
        let prefix: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
        let trimmed = units.strip_prefix(&prefix).unwrap_or(&units);
        let mut out = Vec::with_capacity(trimmed.len() * 2);
        for &u in trimmed {
            let norm = if u == b'/' as u16 {
                b'\\' as u16
            } else if (b'A' as u16..=b'Z' as u16).contains(&u) {
                u + 32
            } else {
                u
            };
            out.extend_from_slice(&norm.to_le_bytes());
        }
        out
    }
    #[cfg(not(windows))]
    {
        canonical
            .to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase()
            .into_bytes()
    }
}

/// Validate with the same regex engine and syntax as discovery, before persisting user edits.
pub fn validate_ignore_patterns(patterns: &[String]) -> Result<(), ScanError> {
    compile_ignore_regexes(patterns).map(|_| ())
}

fn compile_ignore_regexes(patterns: &[String]) -> Result<Vec<Regex>, ScanError> {
    patterns
        .iter()
        .map(|p| {
            Regex::new(p).map_err(|source| ScanError::InvalidRegex {
                pattern: p.clone(),
                source,
            })
        })
        .collect()
}

fn is_ignored_executable(path: &Path, ignore: &[Regex]) -> bool {
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    ignore.iter().any(|re| re.is_match(file_name)) || filters::is_noise(path)
}

fn is_exe(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

enum TargetCheck {
    ValidFile,
    MissingOrNotFile,
    IoError(std::io::Error),
}

/// 区分“目标文件确实不存在/非文件”与“权限或 I/O 读取错误”，防止暂时不可访问时误删旧索引。
fn check_target_file(path: &Path) -> TargetCheck {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => TargetCheck::ValidFile,
        Ok(_) => TargetCheck::MissingOrNotFile,
        Err(err) if err.kind() == ErrorKind::NotFound => TargetCheck::MissingOrNotFile,
        Err(err) => TargetCheck::IoError(err),
    }
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

fn build_entry(
    mut name: String,
    exec_path: PathBuf,
    source: AppSourceKind,
    default_args: Vec<String>,
    working_dir: Option<PathBuf>,
    icon_location: Option<String>,
    now: i64,
) -> AppEntry {
    let mut aliases = Vec::new();
    let mut initial_category = pylaios_core::category::OTHER.to_string();

    if source != AppSourceKind::Manual
        && let Some(rule) = pylaios_core::category::lookup_known_app(&name, &exec_path)
    {
        let mut seen: HashSet<String> = HashSet::new();
        seen.insert(rule.canonical_name.to_ascii_lowercase());
        let orig_trimmed = name.trim();
        if !orig_trimmed.is_empty() && seen.insert(orig_trimmed.to_ascii_lowercase()) {
            aliases.push(orig_trimmed.to_string());
        }
        for alias in rule.aliases {
            let trimmed = alias.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_ascii_lowercase()) {
                aliases.push(trimmed.to_string());
            }
        }
        name = rule.canonical_name.to_string();
        initial_category = rule.category.to_string();
    }

    let (pinyin_full, pinyin_abbr) = build_pinyin_keys(&name);
    let id = compute_app_id(&exec_path, &default_args);
    AppEntry {
        id,
        name,
        pinyin_full,
        pinyin_abbr,
        exec_path,
        aumid: None,
        source,
        default_args,
        working_dir,
        icon_location,
        aliases,
        hidden: false,
        category: initial_category,
        category_manual: false,
        updated_at: now,
    }
}

/// 按配置聚合所有应用源并去重合并，严格区分“完整成功 / 部分失败 / 失败”，避免误删旧记录。
pub fn discover_all(config: &DiscoveryConfig) -> Result<DiscoveryOutcome, ScanError> {
    let ignore = compile_ignore_regexes(&config.ignore_patterns)?;
    let now = now_unix_secs();

    let mut sources: Vec<Box<dyn AppSource>> = Vec::new();
    if config.scan_start_menu {
        sources.push(Box::new(StartMenuSource {
            ignore: ignore.clone(),
        }));
    }
    if config.scan_registry {
        sources.push(Box::new(RegistryAppPathsSource {
            ignore: ignore.clone(),
        }));
    }
    if config.scan_scoop {
        sources.push(Box::new(ScoopSource {
            ignore: ignore.clone(),
        }));
    }
    if config.scan_path {
        sources.push(Box::new(PathEnvSource {
            ignore: ignore.clone(),
        }));
    }
    for dir in &config.custom_dirs {
        sources.push(Box::new(CustomDirSource {
            root: dir.path.clone(),
            max_depth: dir.max_depth,
            ignore: ignore.clone(),
        }));
    }

    let mut merged: HashMap<String, AppEntry> = HashMap::new();
    let mut ok_kinds: HashSet<AppSourceKind> = HashSet::new();
    let mut partial_kinds: HashSet<AppSourceKind> = HashSet::new();
    let mut failed_kinds: HashSet<AppSourceKind> = HashSet::new();
    let mut failed_sources: Vec<(AppSourceKind, ScanError)> = Vec::new();

    if config.custom_dirs.is_empty() {
        ok_kinds.insert(AppSourceKind::CustomDir);
    }

    for src in sources {
        let kind = src.source_kind();
        match src.discover(now) {
            Ok(res) => {
                if res.complete {
                    ok_kinds.insert(kind);
                } else {
                    partial_kinds.insert(kind);
                }
                for entry in res.entries {
                    merged.entry(entry.id.clone()).or_insert(entry);
                }
            }
            Err(err) => {
                warn!("应用源 {:?} 扫描失败: {err}", kind);
                failed_kinds.insert(kind);
                failed_sources.push((kind, err));
            }
        }
    }

    let succeeded_sources: Vec<AppSourceKind> = ok_kinds
        .into_iter()
        .filter(|k| !failed_kinds.contains(k) && !partial_kinds.contains(k))
        .collect();
    let partial_sources: Vec<AppSourceKind> = partial_kinds
        .into_iter()
        .filter(|k| !failed_kinds.contains(k))
        .collect();

    let mut apps: Vec<AppEntry> = dedup_apps_by_exec_path(merged.into_values().collect());
    let primary = filters::Entrypoints::index(&mut apps);
    let shared_roots: HashSet<_> = config
        .custom_dirs
        .iter()
        .map(|d| normalize_path_key_bytes(&d.path))
        .collect();
    let mut secondary_ids = HashSet::new();
    apps.retain(|app| {
        if primary.secondary(app, &shared_roots) {
            secondary_ids.insert(app.id.clone());
            false
        } else {
            true
        }
    });
    apps.sort_by_key(|a| a.name.to_lowercase());

    Ok(DiscoveryOutcome {
        apps,
        secondary_ids,
        succeeded_sources,
        partial_sources,
        failed_sources,
    })
}

/// 过滤 Windows 快捷方式中仅用于遥测或默认目录、不影响文件打开的无害参数。
fn is_benign_shortcut_arg(arg: &str) -> bool {
    let lower = arg.trim().to_ascii_lowercase();
    lower.starts_with("--source-shortcut-location=")
        || lower == "--cd-to-home"
        || lower.starts_with("/prefetch:")
}

fn strip_benign_shortcut_args(args: Vec<String>) -> Vec<String> {
    args.into_iter()
        .filter(|a| !is_benign_shortcut_arg(a))
        .collect()
}

fn source_priority(source: AppSourceKind) -> u8 {
    match source {
        AppSourceKind::Manual => 6,
        AppSourceKind::StartMenu => 5,
        AppSourceKind::Registry => 4,
        AppSourceKind::Scoop => 3,
        AppSourceKind::CustomDir => 2,
        AppSourceKind::Builtin => 1,
        AppSourceKind::PathEnv => 0,
    }
}

fn display_name_quality(entry: &AppEntry) -> (u8, u8, usize) {
    let stem = entry
        .exec_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let is_friendly = !entry.name.eq_ignore_ascii_case(stem)
        || entry.name.contains(' ')
        || entry.name.chars().any(|c| c.is_uppercase());
    (
        source_priority(entry.source),
        u8::from(is_friendly),
        entry.name.len(),
    )
}

fn merge_app_entries(a: AppEntry, b: AppEntry) -> AppEntry {
    let (mut winner, loser) = if display_name_quality(&b) > display_name_quality(&a) {
        (b, a)
    } else {
        (a, b)
    };

    if winner.icon_location.is_none() {
        winner.icon_location = loser.icon_location;
    }
    if winner.working_dir.is_none() {
        winner.working_dir = loser.working_dir;
    }
    if winner.aumid.is_none() {
        winner.aumid = loser.aumid;
    }
    winner.hidden = winner.hidden || loser.hidden;
    winner.updated_at = winner.updated_at.max(loser.updated_at);

    // 合并旧名与别名，确保搜索 "chrome" 或 "Google Chrome" 均能命中
    let mut alias_seen: HashSet<String> = winner
        .aliases
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    alias_seen.insert(winner.name.to_ascii_lowercase());

    for cand in std::iter::once(loser.name).chain(loser.aliases) {
        let trimmed = cand.trim();
        if !trimmed.is_empty() && alias_seen.insert(trimmed.to_ascii_lowercase()) {
            winner.aliases.push(trimmed.to_string());
        }
    }
    winner
}

/// 判断两个应用条目是否为同一安装目录下的嵌套壳/内核可执行文件重复项
///（例如 `DoubaoWork\Application\DoubaoWork.exe` 与 `DoubaoWork\Application\app\DoubaoWork.exe`）。
fn is_nested_same_app(a: &AppEntry, b: &AppEntry) -> bool {
    if a.source == AppSourceKind::Manual || b.source == AppSourceKind::Manual {
        return false;
    }
    if a.default_args != b.default_args {
        return false;
    }
    let Some(file_a) = a.exec_path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let Some(file_b) = b.exec_path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if !file_a.eq_ignore_ascii_case(file_b) {
        return false;
    }
    let (Some(dir_a), Some(dir_b)) = (a.exec_path.parent(), b.exec_path.parent()) else {
        return false;
    };
    let comps_a: Vec<String> = dir_a
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    let comps_b: Vec<String> = dir_b
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    let (shorter, longer) = if comps_a.len() <= comps_b.len() {
        (&comps_a, &comps_b)
    } else {
        (&comps_b, &comps_a)
    };
    let depth_diff = longer.len().saturating_sub(shorter.len());
    if !(1..=2).contains(&depth_diff) || !longer.starts_with(shorter) {
        return false;
    }
    let Some(ancestor_leaf) = shorter.last().map(String::as_str) else {
        return false;
    };
    !matches!(
        ancestor_leaf,
        "windows"
            | "system32"
            | "syswow64"
            | "program files"
            | "program files (x86)"
            | "programs"
            | "local"
            | "roaming"
            | "appdata"
            | "users"
            | "apps"
            | "tools"
            | "bin"
            | "shims"
            | "windowsapps"
    )
}

/// 按规范化 `exec_path` 合并重复应用条目：
/// - 同一可执行文件且清洗无害快捷方式参数后均无独立业务参数的条目（如 StartMenu `Google Chrome` 与 Registry `chrome`）自动合并；
/// - 同一应用安装目录下嵌套子目录的同名主程序（如 `Application\DoubaoWork.exe` 与 `Application\app\DoubaoWork.exe`）自动合并；
/// - 保留更友好的显示名与图标，将被合并名称写入 `aliases`；
/// - 均带实质性不同命令参数的快捷方式（如不同 PowerShell 脚本入口）仍保留独立条目。
pub fn dedup_apps_by_exec_path(apps: Vec<AppEntry>) -> Vec<AppEntry> {
    let mut buckets = HashMap::with_capacity(apps.len());
    for mut app in apps {
        app.default_args.retain(|arg| !is_benign_shortcut_arg(arg));
        let key = (
            normalize_path_key_bytes(&app.exec_path),
            app.default_args.clone(),
        );
        if let Some(existing) = buckets.remove(&key) {
            app = merge_app_entries(existing, app);
        }
        buckets.insert(key, app);
    }

    // Only equal filenames and argument lists can be launcher/kernel pairs.
    // Reuse the first pass's argument key rather than cloning it again.
    let mut by_name: HashMap<(String, Vec<String>), Vec<AppEntry>> = HashMap::new();
    let mut deduped = Vec::with_capacity(buckets.len());
    for ((_, args), app) in buckets {
        let Some(name) = app.exec_path.file_name().and_then(|n| n.to_str()) else {
            deduped.push(app);
            continue;
        };
        if app.source == AppSourceKind::Manual {
            deduped.push(app);
            continue;
        }
        let group = by_name
            .entry((name.to_ascii_lowercase(), args))
            .or_default();
        if let Some(pos) = group
            .iter()
            .position(|other| is_nested_same_app(other, &app))
        {
            let existing = group.swap_remove(pos);
            group.push(merge_app_entries(existing, app));
        } else {
            group.push(app);
        }
    }
    deduped.extend(by_name.into_values().flatten());
    deduped
}

/// 环境变量 `PATH` 目录扫描器（非递归扫描 PATH 中每个目录的 `.exe` 可执行文件）。
pub struct PathEnvSource {
    pub ignore: Vec<Regex>,
}

impl AppSource for PathEnvSource {
    fn source_kind(&self) -> AppSourceKind {
        AppSourceKind::PathEnv
    }

    fn discover(&self, now: i64) -> Result<SourceScanResult, ScanError> {
        let mut results = Vec::new();
        let mut complete = true;
        let Some(path_var) = std::env::var_os("PATH") else {
            return Ok(SourceScanResult {
                entries: results,
                complete,
            });
        };

        let mut seen_dirs = HashSet::new();
        for dir in std::env::split_paths(&path_var) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            let dir_key = normalize_path_key_bytes(&dir);
            if !seen_dirs.insert(dir_key) {
                continue;
            }
            let entries = match fs::read_dir(&dir) {
                Ok(e) => e,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => {
                    warn!("跳过无法读取的 PATH 目录 ({}): {err}", dir.display());
                    complete = false;
                    continue;
                }
            };
            for entry_res in entries {
                if results.len() >= MAX_SCAN_FILES {
                    complete = false;
                    return Ok(SourceScanResult {
                        entries: results,
                        complete,
                    });
                }
                let entry = match entry_res {
                    Ok(e) => e,
                    Err(err) => {
                        warn!("枚举 PATH 目录项失败 ({}): {err}", dir.display());
                        complete = false;
                        continue;
                    }
                };
                let Some((path, args)) = auto_target(entry.path(), &self.ignore) else {
                    continue;
                };
                match check_target_file(&path) {
                    TargetCheck::ValidFile => {}
                    TargetCheck::MissingOrNotFile => continue,
                    TargetCheck::IoError(err) => {
                        warn!("检查 PATH 目标文件失败 ({}): {err}", path.display());
                        complete = false;
                        continue;
                    }
                }
                let name = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                let working_dir = path.parent().map(Path::to_path_buf);
                results.push(build_entry(
                    name,
                    path,
                    AppSourceKind::PathEnv,
                    args,
                    working_dir,
                    None,
                    now,
                ));
            }
        }
        Ok(SourceScanResult {
            entries: results,
            complete,
        })
    }
}

/// 自定义绿色软件目录扫描器（仅扫描 `.exe`；根目录不可访问时返回错误，子项错误降级为不完整扫描以防误删旧索引）。
pub struct CustomDirSource {
    pub root: PathBuf,
    pub max_depth: usize,
    pub ignore: Vec<Regex>,
}

impl AppSource for CustomDirSource {
    fn source_kind(&self) -> AppSourceKind {
        AppSourceKind::CustomDir
    }

    fn discover(&self, now: i64) -> Result<SourceScanResult, ScanError> {
        let mut results = Vec::new();
        let mut complete = true;
        walk_custom_dir(
            &self.root,
            0,
            self.max_depth,
            &self.ignore,
            now,
            &mut results,
            &mut complete,
        )?;
        Ok(SourceScanResult {
            entries: results,
            complete,
        })
    }
}

fn walk_custom_dir(
    dir: &Path,
    depth: usize,
    user_max_depth: usize,
    ignore: &[Regex],
    now: i64,
    out: &mut Vec<AppEntry>,
    complete: &mut bool,
) -> Result<(), ScanError> {
    if depth > user_max_depth {
        return Ok(());
    }
    if out.len() >= MAX_SCAN_FILES {
        *complete = false;
        return Ok(());
    }
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        // 仅来源根目录不可用时返回错误；子目录读取失败降级为“不完整扫描”，不丢弃其他子目录已发现条目。
        Err(source) if depth == 0 => {
            return Err(ScanError::Io {
                path: dir.to_path_buf(),
                source,
            });
        }
        Err(err) => {
            warn!("读取子目录失败，已跳过 ({}): {err}", dir.display());
            *complete = false;
            return Ok(());
        }
    };
    for entry_res in entries {
        if out.len() >= MAX_SCAN_FILES {
            *complete = false;
            return Ok(());
        }
        let entry = match entry_res {
            Ok(e) => e,
            Err(err) => {
                warn!("枚举自定义目录项失败 ({}): {err}", dir.display());
                *complete = false;
                continue;
            }
        };
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => {
                warn!("读取文件元数据失败 ({}): {err}", path.display());
                *complete = false;
                continue;
            }
        };
        if meta.is_dir() {
            if is_reparse_or_symlink(&meta) {
                continue;
            }
            if depth < user_max_depth {
                if depth >= MAX_SCAN_DEPTH {
                    warn!(
                        "自定义目录触及安全递归深度上限 ({MAX_SCAN_DEPTH})，已标记为不完整扫描: {}",
                        path.display()
                    );
                    *complete = false;
                } else {
                    walk_custom_dir(&path, depth + 1, user_max_depth, ignore, now, out, complete)?;
                }
            }
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let Some((path, args)) = auto_target(path, ignore) else {
            continue;
        };
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let working_dir = path.parent().map(Path::to_path_buf);
        out.push(build_entry(
            name,
            path,
            AppSourceKind::CustomDir,
            args,
            working_dir,
            None,
            now,
        ));
    }
    Ok(())
}

/// Scoop shims 扫描器（解析 `shims/*.shim` 还原真实可执行路径与参数）。
pub struct ScoopSource {
    pub ignore: Vec<Regex>,
}

impl AppSource for ScoopSource {
    fn source_kind(&self) -> AppSourceKind {
        AppSourceKind::Scoop
    }

    fn discover(&self, now: i64) -> Result<SourceScanResult, ScanError> {
        let mut results = Vec::new();
        let mut complete = true;
        let shims_dir = std::env::var_os("SCOOP")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("scoop")))
            .map(|root| root.join("shims"));

        let Some(shims_dir) = shims_dir else {
            return Ok(SourceScanResult {
                entries: results,
                complete,
            });
        };
        let entries = match fs::read_dir(&shims_dir) {
            Ok(e) => e,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Ok(SourceScanResult {
                    entries: results,
                    complete,
                });
            }
            Err(source) => {
                return Err(ScanError::Io {
                    path: shims_dir,
                    source,
                });
            }
        };

        for entry_res in entries {
            if results.len() >= MAX_SCAN_FILES {
                complete = false;
                break;
            }
            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    warn!("枚举 Scoop shims 失败: {err}");
                    complete = false;
                    continue;
                }
            };
            let path = entry.path();
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("shim"))
            {
                continue;
            }
            let content = match read_shim(&path) {
                Ok(c) => c,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => {
                    warn!("读取 Scoop shim 失败 ({}): {err}", path.display());
                    complete = false;
                    continue;
                }
            };
            let parsed = match parse_scoop_shim(&content) {
                Ok(Some(v)) => v,
                Ok(None) => continue,
                Err(err) => {
                    warn!("解析 Scoop shim 参数失败，已跳过 {}: {err}", path.display());
                    complete = false;
                    continue;
                }
            };
            let (target, args) = parsed;
            if !is_exe(&target) || is_ignored_executable(&target, &self.ignore) {
                continue;
            }
            match check_target_file(&target) {
                TargetCheck::ValidFile => {}
                TargetCheck::MissingOrNotFile => continue,
                TargetCheck::IoError(err) => {
                    warn!("检查 Scoop 目标文件失败 ({}): {err}", target.display());
                    complete = false;
                    continue;
                }
            }
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let working_dir = target.parent().map(Path::to_path_buf);
            results.push(build_entry(
                name,
                target,
                AppSourceKind::Scoop,
                args,
                working_dir,
                None,
                now,
            ));
        }

        Ok(SourceScanResult {
            entries: results,
            complete,
        })
    }
}

fn read_shim(path: &Path) -> std::io::Result<String> {
    let data = fs::read(path)?;
    if let Some(bytes) = data.strip_prefix(&[0xff, 0xfe]) {
        let (units, tail) = bytes.as_chunks::<2>();
        if !tail.is_empty() {
            return Err(ErrorKind::InvalidData.into());
        }
        return String::from_utf16(
            &units
                .iter()
                .map(|&b| u16::from_le_bytes(b))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| ErrorKind::InvalidData.into());
    }
    String::from_utf8(data).map_err(|_| ErrorKind::InvalidData.into())
}

/// PATH, shortcuts and custom folders can point to the wrapper rather than the app.
pub(crate) fn shim_target(path: &Path) -> Option<(PathBuf, Vec<String>)> {
    if !path.parent()?.file_name()?.eq_ignore_ascii_case("shims") {
        return None;
    }
    let raw = read_shim(&path.with_extension("shim")).ok()?;
    parse_scoop_shim(&raw).ok()?
}

fn auto_target(path: PathBuf, ignore: &[Regex]) -> Option<(PathBuf, Vec<String>)> {
    if !is_exe(&path) {
        return None;
    }
    let (target, args) = match shim_target(&path) {
        Some((target, args)) if is_exe(&target) && target.is_file() => (target, args),
        Some(_) => return None,
        None => (path, Vec::new()),
    };
    (!is_ignored_executable(&target, ignore)).then_some((target, args))
}

pub fn parse_scoop_shim(content: &str) -> Result<Option<(PathBuf, Vec<String>)>, ScanError> {
    let mut path_val: Option<PathBuf> = None;
    let mut args_val: Vec<String> = Vec::new();

    for line in content.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "path" {
                let unquoted = val.trim_matches('"');
                if !unquoted.is_empty() {
                    path_val = Some(PathBuf::from(unquoted));
                }
            } else if key == "args" && !val.is_empty() {
                args_val = parse_windows_args(val)?;
            }
        }
    }

    Ok(path_val.map(|p| (p, args_val)))
}

/// 使用 Win32 `CommandLineToArgvW` 精确拆分 Windows 命令行参数（支持空参数 `""` 与转义引号）。
#[cfg(windows)]
pub fn parse_windows_args(raw: &str) -> Result<Vec<String>, ScanError> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::UI::Shell::CommandLineToArgvW;
    use windows::core::{HSTRING, PWSTR};

    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }

    let synthetic = HSTRING::from(format!("pylaios_dummy {raw}"));
    let mut argc: i32 = 0;
    let argv_ptr = unsafe { CommandLineToArgvW(&synthetic, &mut argc) };
    if argv_ptr.is_null() {
        return Err(ScanError::CommandLineParseFailed);
    }

    struct LocalFreeGuard(*mut PWSTR);
    impl Drop for LocalFreeGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = LocalFree(HLOCAL(self.0.cast()));
            }
        }
    }
    let _guard = LocalFreeGuard(argv_ptr);

    let slice = unsafe { std::slice::from_raw_parts(argv_ptr, argc.max(0) as usize) };
    let mut out = Vec::with_capacity(slice.len().saturating_sub(1));
    for pwstr in slice.iter().skip(1) {
        let s = unsafe { pwstr.to_string() }.map_err(|_| ScanError::CommandLineParseFailed)?;
        out.push(s);
    }
    Ok(out)
}

#[cfg(not(windows))]
pub fn parse_windows_args(raw: &str) -> Result<Vec<String>, ScanError> {
    Ok(raw.split_whitespace().map(ToString::to_string).collect())
}

/// 开始菜单 `.lnk` 快捷方式扫描器（独立 STA 线程 + Win32 COM `IShellLinkW` 解析）。
pub struct StartMenuSource {
    pub ignore: Vec<Regex>,
}

impl AppSource for StartMenuSource {
    fn source_kind(&self) -> AppSourceKind {
        AppSourceKind::StartMenu
    }

    fn discover(&self, now: i64) -> Result<SourceScanResult, ScanError> {
        let mut dirs = Vec::new();
        if let Some(pd) = std::env::var_os("ProgramData") {
            dirs.push(PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs"));
        }
        if let Some(ad) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(ad).join(r"Microsoft\Windows\Start Menu\Programs"));
        }

        let mut lnk_files = Vec::new();
        let mut complete = true;
        for dir in dirs {
            collect_lnk_files(&dir, 0, &mut lnk_files, &mut complete)?;
        }

        let ignore = self.ignore.clone();
        let mut res = std::thread::spawn(move || resolve_lnk_batch(&lnk_files, &ignore, now))
            .join()
            .map_err(|_| ScanError::ComThreadPanicked)??;
        res.complete = res.complete && complete;
        Ok(res)
    }
}

fn collect_lnk_files(
    dir: &Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
    complete: &mut bool,
) -> Result<(), ScanError> {
    if depth > MAX_SCAN_DEPTH {
        *complete = false;
        return Ok(());
    }
    if out.len() >= MAX_SCAN_FILES {
        *complete = false;
        return Ok(());
    }
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            warn!("读取开始菜单目录失败，已跳过 ({}): {err}", dir.display());
            *complete = false;
            return Ok(());
        }
    };
    for entry_res in entries {
        if out.len() >= MAX_SCAN_FILES {
            *complete = false;
            return Ok(());
        }
        let entry = match entry_res {
            Ok(e) => e,
            Err(err) => {
                warn!("枚举开始菜单目录项失败 ({}): {err}", dir.display());
                *complete = false;
                continue;
            }
        };
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => {
                warn!("读取开始菜单项元数据失败 ({}): {err}", path.display());
                *complete = false;
                continue;
            }
        };
        if is_reparse_or_symlink(&meta) {
            continue;
        }
        if meta.is_dir() {
            collect_lnk_files(&path, depth + 1, out, complete)?;
        } else if meta.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            out.push(path);
        }
    }
    Ok(())
}

#[cfg(windows)]
enum ShellLinkQuery {
    Value(Vec<u16>),
    Empty,
    Failed(windows::core::HRESULT),
    Truncated,
}

#[cfg(windows)]
fn query_shell_link_wide<F>(mut fetch: F) -> ShellLinkQuery
where
    F: FnMut(&mut [u16]) -> windows::core::HRESULT,
{
    use windows::Win32::Foundation::{S_FALSE, S_OK};

    const INITIAL_LEN: usize = 1024;
    // Windows 扩展路径最大长度为 32,767 个 UTF-16 字符；额外保留 2 个槽位（1 个 NUL + 1 个哨兵），
    // 确保所有合法长度（<= 32,767）的完整字符串其 NUL 均位于 `buf.len() - 1` 之前，不会被误判为截断。
    const MAX_LEN: usize = 32_769;

    let mut len = INITIAL_LEN;
    loop {
        let mut buf = vec![0u16; len];
        let hr = fetch(&mut buf);
        if hr == S_FALSE {
            return ShellLinkQuery::Empty;
        }
        if hr != S_OK {
            return ShellLinkQuery::Failed(hr);
        }
        if let Some(units) = checked_utf16_z_wide(&buf) {
            return if units.is_empty() {
                ShellLinkQuery::Empty
            } else {
                ShellLinkQuery::Value(units)
            };
        }
        if len >= MAX_LEN {
            return ShellLinkQuery::Truncated;
        }
        len = (len * 2).min(MAX_LEN);
    }
}

#[cfg(windows)]
fn resolve_lnk_batch(
    lnk_files: &[PathBuf],
    ignore: &[Regex],
    now: i64,
) -> Result<SourceScanResult, ScanError> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
    use windows::core::{HSTRING, Interface, PWSTR};

    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if com_hr.is_err() {
        return Err(ScanError::ComInit {
            hresult: com_hr.0 as u32,
        });
    }

    struct ComUninitGuard;
    impl Drop for ComUninitGuard {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }
    let _com_guard = ComUninitGuard;

    let mut out = Vec::new();
    let mut complete = true;

    for lnk in lnk_files {
        let Ok(shell_link) =
            (unsafe { CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) })
        else {
            continue;
        };
        let Ok(persist) = shell_link.cast::<IPersistFile>() else {
            continue;
        };
        let wide_lnk = HSTRING::from(lnk.as_os_str());
        if unsafe { persist.Load(&wide_lnk, STGM_READ) }.is_err() {
            warn!("加载快捷方式失败，已跳过: {}", lnk.display());
            continue;
        }

        let target_units = match query_shell_link_wide(|buf| unsafe {
            (Interface::vtable(&shell_link).GetPath)(
                Interface::as_raw(&shell_link),
                PWSTR(buf.as_mut_ptr()),
                buf.len() as i32,
                std::ptr::null_mut(),
                SLGP_RAWPATH.0 as u32,
            )
        }) {
            ShellLinkQuery::Value(units) => units,
            ShellLinkQuery::Empty => continue,
            ShellLinkQuery::Failed(hr) => {
                warn!(
                    "读取快捷方式目标路径失败，已跳过 ({}, HRESULT=0x{:08x})",
                    lnk.display(),
                    hr.0 as u32
                );
                continue;
            }
            ShellLinkQuery::Truncated => {
                warn!(
                    "快捷方式目标路径超过 32768 字符上限，已跳过: {}",
                    lnk.display()
                );
                continue;
            }
        };

        let target_units = if target_units.contains(&(b'%' as u16)) {
            expand_env_strings_wide(&target_units).unwrap_or(target_units)
        } else {
            target_units
        };
        let target = PathBuf::from(OsString::from_wide(&target_units));
        let Some((target, mut shim_args)) = auto_target(target, ignore) else {
            continue;
        };
        match check_target_file(&target) {
            TargetCheck::ValidFile => {}
            TargetCheck::MissingOrNotFile => continue,
            TargetCheck::IoError(err) => {
                warn!("检查快捷方式目标文件失败 ({}): {err}", target.display());
                complete = false;
                continue;
            }
        }

        let args = match query_shell_link_wide(|buf| unsafe {
            (Interface::vtable(&shell_link).GetArguments)(
                Interface::as_raw(&shell_link),
                PWSTR(buf.as_mut_ptr()),
                buf.len() as i32,
            )
        }) {
            ShellLinkQuery::Value(units) => match String::from_utf16(&units) {
                Ok(raw) => match parse_windows_args(&raw) {
                    Ok(v) => v,
                    Err(_) => {
                        warn!("解析快捷方式参数失败，已跳过: {}", lnk.display());
                        continue;
                    }
                },
                Err(_) => {
                    warn!(
                        "快捷方式参数包含非有效 UTF-16 字符，已跳过: {}",
                        lnk.display()
                    );
                    continue;
                }
            },
            ShellLinkQuery::Empty => Vec::new(),
            ShellLinkQuery::Failed(hr) => {
                warn!(
                    "读取快捷方式参数失败，已忽略 ({}, HRESULT=0x{:08x})",
                    lnk.display(),
                    hr.0 as u32
                );
                Vec::new()
            }
            ShellLinkQuery::Truncated => {
                warn!("快捷方式参数超过 32768 字符上限，已忽略: {}", lnk.display());
                Vec::new()
            }
        };

        let working_dir = match query_shell_link_wide(|buf| unsafe {
            (Interface::vtable(&shell_link).GetWorkingDirectory)(
                Interface::as_raw(&shell_link),
                PWSTR(buf.as_mut_ptr()),
                buf.len() as i32,
            )
        }) {
            ShellLinkQuery::Value(units) => Some(PathBuf::from(OsString::from_wide(&units))),
            ShellLinkQuery::Empty => target.parent().map(Path::to_path_buf),
            ShellLinkQuery::Failed(hr) => {
                warn!(
                    "读取快捷方式工作目录失败，回退目标父目录 ({}, HRESULT=0x{:08x})",
                    lnk.display(),
                    hr.0 as u32
                );
                target.parent().map(Path::to_path_buf)
            }
            ShellLinkQuery::Truncated => {
                warn!(
                    "快捷方式工作目录超过 32768 字符上限，回退目标父目录: {}",
                    lnk.display()
                );
                target.parent().map(Path::to_path_buf)
            }
        };

        let mut icon_idx = 0i32;
        let icon_location = match query_shell_link_wide(|buf| unsafe {
            (Interface::vtable(&shell_link).GetIconLocation)(
                Interface::as_raw(&shell_link),
                PWSTR(buf.as_mut_ptr()),
                buf.len() as i32,
                &mut icon_idx,
            )
        }) {
            ShellLinkQuery::Value(units) => match String::from_utf16(&units) {
                Ok(raw) => Some(format!("{raw},{icon_idx}")),
                Err(_) => {
                    warn!(
                        "快捷方式图标路径包含非有效 UTF-16 字符，已忽略: {}",
                        lnk.display()
                    );
                    None
                }
            },
            ShellLinkQuery::Empty => None,
            ShellLinkQuery::Failed(hr) => {
                warn!(
                    "读取快捷方式图标路径失败，已忽略 ({}, HRESULT=0x{:08x})",
                    lnk.display(),
                    hr.0 as u32
                );
                None
            }
            ShellLinkQuery::Truncated => {
                warn!(
                    "快捷方式图标路径超过 32768 字符上限，已忽略: {}",
                    lnk.display()
                );
                None
            }
        };

        let name = lnk
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }

        shim_args.extend(strip_benign_shortcut_args(args));
        out.push(build_entry(
            name,
            target,
            AppSourceKind::StartMenu,
            shim_args,
            working_dir,
            icon_location,
            now,
        ));
    }

    Ok(SourceScanResult {
        entries: out,
        complete,
    })
}

#[cfg(not(windows))]
fn resolve_lnk_batch(
    _lnk_files: &[PathBuf],
    _ignore: &[Regex],
    _now: i64,
) -> Result<SourceScanResult, ScanError> {
    Ok(SourceScanResult {
        entries: Vec::new(),
        complete: true,
    })
}

/// 验证定长 UTF-16 缓冲区存在 NUL 终止且未占满最后一位（防止静默截断），无损返回原始 UTF-16 单元。
#[cfg(windows)]
fn checked_utf16_z_wide(buf: &[u16]) -> Option<Vec<u16>> {
    let nul_pos = buf.iter().position(|&c| c == 0)?;
    if nul_pos + 1 >= buf.len() {
        return None;
    }
    Some(buf[..nul_pos].to_vec())
}

/// 系统注册表 `App Paths` 扫描器（HKCU + HKLM）。
pub struct RegistryAppPathsSource {
    pub ignore: Vec<Regex>,
}

impl AppSource for RegistryAppPathsSource {
    fn source_kind(&self) -> AppSourceKind {
        AppSourceKind::Registry
    }

    fn discover(&self, now: i64) -> Result<SourceScanResult, ScanError> {
        #[cfg(windows)]
        {
            scan_registry_app_paths(&self.ignore, now)
        }
        #[cfg(not(windows))]
        {
            let _ = now;
            Ok(SourceScanResult {
                entries: Vec::new(),
                complete: true,
            })
        }
    }
}

#[cfg(windows)]
fn scan_registry_app_paths(ignore: &[Regex], now: i64) -> Result<SourceScanResult, ScanError> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ,
        REG_VALUE_TYPE, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::{HSTRING, PCWSTR, PWSTR};

    const MAX_REG_VALUE_BYTES: u32 = 65_536;

    let mut out = Vec::new();
    let mut complete = true;
    let subkey = HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\App Paths");

    for (hive_name, root) in [("HKCU", HKEY_CURRENT_USER), ("HKLM", HKEY_LOCAL_MACHINE)] {
        let mut hkey = HKEY::default();
        let status = unsafe { RegOpenKeyExW(root, &subkey, 0, KEY_READ, &mut hkey) };
        if status == ERROR_FILE_NOT_FOUND {
            continue;
        }
        if status != ERROR_SUCCESS {
            warn!(
                "打开注册表 App Paths 失败，跳过 {hive_name} (code={})",
                status.0
            );
            complete = false;
            continue;
        }

        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let enum_res = unsafe {
                RegEnumKeyExW(
                    hkey,
                    index,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                )
            };
            if enum_res == ERROR_NO_MORE_ITEMS {
                break;
            }
            if enum_res != ERROR_SUCCESS {
                warn!("枚举注册表子键失败 ({hive_name}, code={})", enum_res.0);
                complete = false;
                break;
            }
            index += 1;

            let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            // 跳过 Windows 历史兼容别名（如 mplayer2.exe -> wmplayer.exe），避免重复条目
            if sub_name.eq_ignore_ascii_case("mplayer2.exe")
                || sub_name.eq_ignore_ascii_case("mplayer2")
            {
                continue;
            }
            let sub_h = HSTRING::from(&sub_name);
            let mut app_key = HKEY::default();
            let open_sub = unsafe { RegOpenKeyExW(hkey, &sub_h, 0, KEY_READ, &mut app_key) };
            if open_sub == ERROR_FILE_NOT_FOUND {
                continue;
            }
            if open_sub != ERROR_SUCCESS {
                warn!(
                    "打开注册表子键 {hive_name}\\{sub_name} 失败 (code={})",
                    open_sub.0
                );
                complete = false;
                continue;
            }

            let mut val_bytes = 0u32;
            let mut val_type = REG_VALUE_TYPE::default();
            let size_res = unsafe {
                RegQueryValueExW(
                    app_key,
                    PCWSTR::null(),
                    None,
                    Some(&mut val_type),
                    None,
                    Some(&mut val_bytes),
                )
            };
            if size_res == ERROR_FILE_NOT_FOUND {
                unsafe {
                    let _ = RegCloseKey(app_key);
                }
                continue;
            }
            if size_res != ERROR_SUCCESS {
                warn!(
                    "读取注册表默认值长度失败 ({hive_name}\\{sub_name}, code={})",
                    size_res.0
                );
                complete = false;
                unsafe {
                    let _ = RegCloseKey(app_key);
                }
                continue;
            }
            if val_bytes == 0 {
                unsafe {
                    let _ = RegCloseKey(app_key);
                }
                continue;
            }
            if (val_type != REG_SZ && val_type != REG_EXPAND_SZ)
                || !val_bytes.is_multiple_of(2)
                || val_bytes > MAX_REG_VALUE_BYTES
            {
                warn!(
                    "注册表默认值类型或长度异常 ({hive_name}\\{sub_name}, type={}, bytes={val_bytes})",
                    val_type.0
                );
                complete = false;
                unsafe {
                    let _ = RegCloseKey(app_key);
                }
                continue;
            }

            let mut val_buf = vec![0u16; (val_bytes as usize) / 2];
            let mut read_bytes = val_bytes;
            let mut read_type = REG_VALUE_TYPE::default();
            let q_res = unsafe {
                RegQueryValueExW(
                    app_key,
                    PCWSTR::null(),
                    None,
                    Some(&mut read_type),
                    Some(val_buf.as_mut_ptr() as *mut u8),
                    Some(&mut read_bytes),
                )
            };
            unsafe {
                let _ = RegCloseKey(app_key);
            }
            if q_res != ERROR_SUCCESS {
                warn!(
                    "读取注册表默认值失败 ({hive_name}\\{sub_name}, code={})",
                    q_res.0
                );
                complete = false;
                continue;
            }
            if (read_type != REG_SZ && read_type != REG_EXPAND_SZ) || !read_bytes.is_multiple_of(2)
            {
                warn!(
                    "注册表读取结果类型或对齐异常 ({hive_name}\\{sub_name}, type={}, bytes={read_bytes})",
                    read_type.0
                );
                complete = false;
                continue;
            }

            let word_len = ((read_bytes as usize) / 2).min(val_buf.len());
            let slice = &val_buf[..word_len];
            let nul_pos = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            let mut raw_units: Vec<u16> = slice[..nul_pos].to_vec();

            if read_type == REG_EXPAND_SZ {
                let Some(expanded) = expand_env_strings_wide(&raw_units) else {
                    complete = false;
                    continue;
                };
                raw_units = expanded;
            }

            let cleaned_units = trim_wide_quotes_and_ws(&raw_units);
            if cleaned_units.is_empty() {
                continue;
            }
            let exec_path = PathBuf::from(OsString::from_wide(cleaned_units));
            let Some((exec_path, args)) = auto_target(exec_path, ignore) else {
                continue;
            };
            match check_target_file(&exec_path) {
                TargetCheck::ValidFile => {}
                TargetCheck::MissingOrNotFile => continue,
                TargetCheck::IoError(err) => {
                    warn!("检查注册表目标文件失败 ({}): {err}", exec_path.display());
                    complete = false;
                    continue;
                }
            }

            let display_name = Path::new(&sub_name)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or(sub_name);
            let working_dir = exec_path.parent().map(Path::to_path_buf);

            out.push(build_entry(
                display_name,
                exec_path,
                AppSourceKind::Registry,
                args,
                working_dir,
                None,
                now,
            ));
        }

        let close_res = unsafe { RegCloseKey(hkey) };
        if close_res != ERROR_SUCCESS {
            warn!("关闭注册表句柄失败: {:?}", close_res);
        }
    }

    Ok(SourceScanResult {
        entries: out,
        complete,
    })
}

#[cfg(windows)]
fn trim_wide_quotes_and_ws(mut units: &[u16]) -> &[u16] {
    let is_ws =
        |u: u16| u == b' ' as u16 || u == b'\t' as u16 || u == b'\r' as u16 || u == b'\n' as u16;
    while let Some(&first) = units.first() {
        if is_ws(first) {
            units = &units[1..];
        } else {
            break;
        }
    }
    while let Some(&last) = units.last() {
        if is_ws(last) {
            units = &units[..units.len() - 1];
        } else {
            break;
        }
    }
    while let Some(&first) = units.first() {
        if first == b'"' as u16 {
            units = &units[1..];
        } else {
            break;
        }
    }
    while let Some(&last) = units.last() {
        if last == b'"' as u16 {
            units = &units[..units.len() - 1];
        } else {
            break;
        }
    }
    units
}

#[cfg(windows)]
fn expand_env_strings_wide(input: &[u16]) -> Option<Vec<u16>> {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows::core::PCWSTR;

    let mut src = Vec::with_capacity(input.len() + 1);
    src.extend_from_slice(input);
    src.push(0);

    let required = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), None) };
    if required == 0 || required > 32_769 {
        return None;
    }
    let mut buf = vec![0u16; required as usize];
    let written = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), Some(&mut buf)) };
    if written == 0 || written > required {
        return None;
    }
    let nul_pos = buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or((written as usize).saturating_sub(1));
    Some(buf[..nul_pos].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn parses_windows_args_with_empty_quotes_and_escapes() {
        let parsed = parse_windows_args(r#"--flag "" --msg "say \"hi\"" "C:\My Dir\\""#).unwrap();
        assert_eq!(
            parsed,
            vec!["--flag", "", "--msg", r#"say "hi""#, r"C:\My Dir\"]
        );
        assert!(parse_windows_args("   ").unwrap().is_empty());
    }

    #[test]
    fn parses_scoop_shim_file() {
        let raw = "path = \"D:\\Scoop\\apps\\mpv\\current\\mpv.exe\"\nargs = --ytdl-format=best \"--ontop\"\n";
        let (path, args) = parse_scoop_shim(raw).unwrap().unwrap();
        assert_eq!(path, PathBuf::from(r"D:\Scoop\apps\mpv\current\mpv.exe"));
        assert_eq!(args, vec!["--ytdl-format=best", "--ontop"]);
    }

    #[test]
    fn settings_use_scanner_regex_syntax() {
        assert!(validate_ignore_patterns(&[r"(?i)^Tool [0-9]{1,3}\.exe$".into()]).is_ok());
        assert!(validate_ignore_patterns(&["[".into()]).is_err());
    }

    #[test]
    fn compute_app_id_uses_full_sha256_hex() {
        let id = compute_app_id(Path::new(r"C:\Apps\Zed.exe"), &[]);
        assert!(id.starts_with("app:"));
        assert_eq!(id.len(), 4 + 64);
    }

    #[test]
    fn nested_dedup_preserves_distinct_launchers_and_manual_entries() {
        let entry = |path: &str, source, args| {
            build_entry(path.to_owned(), path.into(), source, args, None, None, 1)
        };
        let items = dedup_apps_by_exec_path(vec![
            entry(r"C:\Suite\Tool.exe", AppSourceKind::StartMenu, vec![]),
            entry(r"C:\Suite\app\TOOL.exe", AppSourceKind::Registry, vec![]),
            entry(r"C:\Suite\bin\tool.exe", AppSourceKind::Manual, vec![]),
            entry(
                r"C:\Suite\app\tool.exe",
                AppSourceKind::Registry,
                vec!["--work".into()],
            ),
            entry(r"C:\Other\tool.exe", AppSourceKind::Registry, vec![]),
        ]);
        assert_eq!(items.len(), 4);
        assert!(items.iter().any(|a| a.source == AppSourceKind::Manual));
        assert!(items.iter().any(|a| a.default_args == ["--work"]));
        assert!(
            items
                .iter()
                .any(|a| a.source == AppSourceKind::StartMenu && a.aliases.len() == 1)
        );
    }

    #[test]
    fn dedup_merges_chrome_start_menu_and_registry_entries() {
        let reg = build_entry(
            "chrome".to_string(),
            PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            AppSourceKind::Registry,
            vec![],
            None,
            None,
            10,
        );
        let sm = build_entry(
            "Google Chrome".to_string(),
            PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            AppSourceKind::StartMenu,
            vec!["--source-shortcut-location=start-menu".to_string()],
            None,
            Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe,0".to_string()),
            20,
        );
        let deduped = dedup_apps_by_exec_path(vec![reg, sm]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].name, "Google Chrome");
        assert!(deduped[0].default_args.is_empty());
        assert!(
            deduped[0]
                .aliases
                .iter()
                .any(|a| a.eq_ignore_ascii_case("chrome"))
        );
    }

    #[test]
    fn custom_dir_errors_when_root_missing_instead_of_fake_success() {
        let src = CustomDirSource {
            root: PathBuf::from(r"Z:\nonexistent_pylaios_custom_dir_xyz"),
            max_depth: 1,
            ignore: Vec::new(),
        };
        assert!(matches!(src.discover(123), Err(ScanError::Io { .. })));
    }

    #[test]
    fn custom_dir_filters_noise_and_non_exe_files() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pylaios_scan_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("zed.exe"), b"").unwrap();
        fs::write(dir.join("helper.ps1"), b"").unwrap();
        fs::write(dir.join("unins000.exe"), b"").unwrap();
        fs::write(dir.join("crashpad_handler.exe"), b"").unwrap();

        let ignore = compile_ignore_regexes(&pylaios_core::default_ignore_patterns()).unwrap();
        let src = CustomDirSource {
            root: dir.clone(),
            max_depth: 1,
            ignore,
        };
        let res = src.discover(123).unwrap();
        assert!(res.complete);
        assert_eq!(res.entries.len(), 1);
        assert_eq!(res.entries[0].name, "Zed");
        assert_eq!(res.entries[0].category, pylaios_core::category::CODE);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn build_entry_normalizes_wt_and_dedups_prefetch_arg() {
        let wt = build_entry(
            "wt".into(),
            PathBuf::from(r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal\wt.exe"),
            AppSourceKind::PathEnv,
            vec![],
            None,
            None,
            100,
        );
        assert_eq!(wt.name, "Windows Terminal");
        assert_eq!(wt.category, pylaios_core::category::CODE);
        assert!(wt.aliases.iter().any(|a| a.eq_ignore_ascii_case("wt")));
        assert!(wt.aliases.iter().any(|a| a == "终端"));

        let wmp_shortcut = build_entry(
            "Windows Media Player Legacy".into(),
            PathBuf::from(r"C:\Program Files (x86)\Windows Media Player\wmplayer.exe"),
            AppSourceKind::StartMenu,
            vec!["/prefetch:1".into()],
            None,
            None,
            100,
        );
        let wmp_reg = build_entry(
            "wmplayer".into(),
            PathBuf::from(r"C:\Program Files (x86)\Windows Media Player\wmplayer.exe"),
            AppSourceKind::Registry,
            vec![],
            None,
            None,
            100,
        );
        let deduped = dedup_apps_by_exec_path(vec![wmp_shortcut, wmp_reg]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].name, "Windows Media Player");
        assert!(deduped[0].default_args.is_empty());

        let doubao_launcher = build_entry(
            "豆包工作".into(),
            PathBuf::from(r"C:\Users\demo\AppData\Local\DoubaoWork\Application\DoubaoWork.exe"),
            AppSourceKind::StartMenu,
            vec![],
            None,
            Some(r"C:\Users\demo\AppData\Local\DoubaoWork\Application\icon.ico,0".into()),
            100,
        );
        let doubao_inner = build_entry(
            "DoubaoWork".into(),
            PathBuf::from(r"C:\Users\demo\AppData\Local\DoubaoWork\Application\app\DoubaoWork.exe"),
            AppSourceKind::Registry,
            vec![],
            None,
            None,
            100,
        );
        let doubao_deduped = dedup_apps_by_exec_path(vec![doubao_inner, doubao_launcher]);
        assert_eq!(doubao_deduped.len(), 1);
        assert_eq!(
            doubao_deduped[0].exec_path,
            PathBuf::from(r"C:\Users\demo\AppData\Local\DoubaoWork\Application\DoubaoWork.exe")
        );
        assert!(doubao_deduped[0].icon_location.is_some());
    }
}
