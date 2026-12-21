use crate::model::{
    DiscoveryConfig, LaunchProfile, MemoryMode, ModifierConfig, MultiFileStrategy, PickerLayout,
    PylaiosConfig, RoutingRule, RuleAction, ThemeMode, UrlRule, WindowPosition,
};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, value};

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("无法读取或写入配置文件 {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("解析 TOML 配置文件失败: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("编辑 TOML 配置文件失败: {0}")]
    Edit(#[from] toml_edit::TomlError),
    #[error("序列化 TOML 配置文件失败: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("无法确定配置目录（缺少 APPDATA / LOCALAPPDATA 环境变量）")]
    MissingAppDataDir,
    #[error("路由规则配置无效: {0}")]
    InvalidRule(String),
    #[error("路由规则索引越界（请求索引 {index}，当前规则总数 {len}）")]
    RuleIndexOutOfBounds { index: usize, len: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoragePaths {
    pub portable: bool,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub config_file: PathBuf,
    pub state_db: PathBuf,
}

impl StoragePaths {
    /// 根据可执行文件所在目录是否存在 `.portable` 标记文件自动决策落盘路径。
    pub fn resolve(exe_dir: &Path) -> Result<Self, ConfigError> {
        if exe_dir.join(".portable").exists() {
            let data_dir = exe_dir.join("data");
            return Ok(Self {
                portable: true,
                config_file: data_dir.join("config.toml"),
                state_db: data_dir.join("state.db"),
                config_dir: data_dir.clone(),
                data_dir,
            });
        }

        let appdata = std::env::var_os("APPDATA").ok_or(ConfigError::MissingAppDataDir)?;
        let local_appdata =
            std::env::var_os("LOCALAPPDATA").ok_or(ConfigError::MissingAppDataDir)?;

        let config_dir = PathBuf::from(appdata).join("Pylaios");
        let data_dir = PathBuf::from(local_appdata).join("Pylaios");

        Ok(Self {
            portable: false,
            config_file: config_dir.join("config.toml"),
            state_db: data_dir.join("state.db"),
            config_dir,
            data_dir,
        })
    }

    pub fn ensure_dirs(&self) -> Result<(), ConfigError> {
        fs::create_dir_all(&self.config_dir).map_err(|source| ConfigError::Io {
            path: self.config_dir.clone(),
            source,
        })?;
        fs::create_dir_all(&self.data_dir).map_err(|source| ConfigError::Io {
            path: self.data_dir.clone(),
            source,
        })?;
        Ok(())
    }
}

/// 通过“同目录独占新建临时文件 (create_new) + sync_all + 原子替换”写回配置文件，避免崩溃截断与预置链接覆盖。
fn atomic_write(path: &Path, content: &str) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let pid = std::process::id();
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config.toml".to_string());

    let (tmp_path, mut tmp_file) = {
        let mut created = None;
        for attempt in 0..8u32 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let candidate =
                path.with_file_name(format!(".{file_name}.{pid}.{nanos}.{attempt}.tmp"));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(f) => {
                    created = Some((candidate, f));
                    break;
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(source) => {
                    return Err(ConfigError::Io {
                        path: candidate,
                        source,
                    });
                }
            }
        }
        created.ok_or_else(|| ConfigError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "无法创建唯一的配置文件临时副本",
            ),
        })?
    };

    let write_res = (|| -> std::io::Result<()> {
        tmp_file.write_all(content.as_bytes())?;
        tmp_file.sync_all()?;
        Ok(())
    })();
    drop(tmp_file);

    if let Err(source) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(ConfigError::Io {
            path: tmp_path,
            source,
        });
    }

    if let Err(source) = replace_file(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(ConfigError::Io {
            path: path.to_path_buf(),
            source,
        });
    }

    Ok(())
}

#[cfg(windows)]
fn replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    use windows::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    use windows::core::HSTRING;

    let src_h = HSTRING::from(src.as_os_str());
    let dst_h = HSTRING::from(dst.as_os_str());
    unsafe {
        MoveFileExW(
            &src_h,
            &dst_h,
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))
}

#[cfg(not(windows))]
fn replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::rename(src, dst)
}

struct ConfigFileLock {
    file: File,
}

impl Drop for ConfigFileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// 获取与配置文件同目录的跨进程独占锁，保证 read-modify-write 串行一致。
fn acquire_config_lock(config_path: &Path) -> Result<ConfigFileLock, ConfigError> {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let file_name = config_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config.toml".to_string());
    let lock_path = config_path.with_file_name(format!(".{file_name}.lock"));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|source| ConfigError::Io {
            path: lock_path.clone(),
            source,
        })?;
    file.lock().map_err(|source| ConfigError::Io {
        path: lock_path,
        source,
    })?;
    Ok(ConfigFileLock { file })
}

pub fn load_or_create_config(path: &Path) -> Result<PylaiosConfig, ConfigError> {
    if !path.exists() {
        let _lock = acquire_config_lock(path)?;
        if !path.exists() {
            let cfg = PylaiosConfig::default();
            let raw = toml::to_string_pretty(&cfg)?;
            atomic_write(path, &raw)?;
            return Ok(cfg);
        }
    }

    let raw = fs::read_to_string(path).map_err(|source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let cfg: PylaiosConfig = toml::from_str(&raw)?;
    Ok(cfg)
}

#[derive(Debug, Default, Clone)]
pub struct GeneralSettingsPatch<'a> {
    pub theme: Option<ThemeMode>,
    pub picker_layout: Option<PickerLayout>,
    pub window_position: Option<WindowPosition>,
    pub memory_mode: Option<MemoryMode>,
    pub active_profile: Option<&'a str>,
    pub hotkey: Option<&'a str>,
    pub enable_quick_preview: Option<bool>,
    pub autostart: Option<bool>,
    pub incognito: Option<bool>,
    pub history_days: Option<u32>,
}

/// 使用 `toml_edit` 原位更新 `[general]` 常用设置，完整保留用户手写的注释与排版（带跨进程文件锁）。
pub fn patch_general_settings(
    path: &Path,
    theme: Option<ThemeMode>,
    picker_layout: Option<PickerLayout>,
    memory_mode: Option<MemoryMode>,
    active_profile: Option<&str>,
    enable_quick_preview: Option<bool>,
) -> Result<(), ConfigError> {
    patch_general_settings_ext(
        path,
        &GeneralSettingsPatch {
            theme,
            picker_layout,
            memory_mode,
            active_profile,
            enable_quick_preview,
            ..Default::default()
        },
    )
}

/// 扩展版原位设置更新，支持设置面板的全部开关项。
pub fn patch_general_settings_ext(
    path: &Path,
    patch: &GeneralSettingsPatch<'_>,
) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let raw = if path.exists() {
        fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?
    } else {
        toml::to_string_pretty(&PylaiosConfig::default())?
    };

    let mut doc: DocumentMut = raw.parse()?;
    if !doc.contains_key("general") {
        doc["general"] = Item::Table(Table::new());
    }
    let general = doc["general"]
        .as_table_mut()
        .ok_or_else(|| ConfigError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "`general` 节点不是 TOML Table",
            ),
        })?;

    if let Some(t) = patch.theme {
        let s = match t {
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
            ThemeMode::System => "system",
        };
        general["theme"] = value(s);
    }
    if let Some(layout) = patch.picker_layout {
        let s = match layout {
            PickerLayout::Grid => "grid",
            PickerLayout::List => "list",
            PickerLayout::Pie => "pie",
        };
        general["picker_layout"] = value(s);
    }
    if let Some(pos) = patch.window_position {
        let s = match pos {
            WindowPosition::ScreenCenter => "screen_center",
            WindowPosition::CursorNear => "cursor_near",
        };
        general["window_position"] = value(s);
    }
    if let Some(mem) = patch.memory_mode {
        let s = match mem {
            MemoryMode::Fast => "fast",
            MemoryMode::LowMem => "low_mem",
        };
        general["memory_mode"] = value(s);
    }
    if let Some(profile) = patch.active_profile {
        general["active_profile"] = value(profile);
    }
    if let Some(hk) = patch.hotkey {
        general["hotkey"] = value(hk);
    }
    if let Some(preview) = patch.enable_quick_preview {
        general["enable_quick_preview"] = value(preview);
    }
    if let Some(autostart) = patch.autostart {
        general["autostart"] = value(autostart);
    }
    if let Some(incognito) = patch.incognito {
        general["incognito"] = value(incognito);
    }
    if let Some(days) = patch.history_days {
        general["history_days"] = value(i64::from(days));
    }

    atomic_write(path, &doc.to_string())
}

fn validate_routing_rule(rule: &RoutingRule) -> Result<(), ConfigError> {
    if rule.name.trim().is_empty() {
        return Err(ConfigError::InvalidRule("规则名称不能为空".to_string()));
    }
    match rule.action {
        RuleAction::Open => {
            if rule.target.as_deref().map(str::trim).unwrap_or("").is_empty() {
                return Err(ConfigError::InvalidRule(
                    "静默直开（open）规则必须指定目标应用或预设（target）".to_string(),
                ));
            }
        }
        RuleAction::FilterPicker | RuleAction::PinPicker => {
            let has_candidate = rule.candidates.iter().any(|c| !c.trim().is_empty());
            if !has_candidate {
                return Err(ConfigError::InvalidRule(
                    "筛选/置顶弹窗规则必须至少指定一个候选应用（candidates）".to_string(),
                ));
            }
        }
        RuleAction::BlockWarn => {}
    }
    Ok(())
}

fn toml_string_array(items: &[String]) -> Array {
    let mut arr = Array::new();
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty() {
            arr.push(trimmed);
        }
    }
    arr
}

fn routing_rule_to_table(rule: &RoutingRule) -> Table {
    let mut tbl = Table::new();
    tbl["name"] = value(rule.name.trim());
    tbl["enabled"] = value(rule.enabled);

    if !rule.when_profile.is_empty() {
        tbl["when_profile"] = value(toml_string_array(&rule.when_profile));
    }
    if !rule.ext.is_empty() {
        let normalized: Vec<String> = rule
            .ext
            .iter()
            .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        if !normalized.is_empty() {
            tbl["ext"] = value(toml_string_array(&normalized));
        }
    }
    if !rule.dir_paths.is_empty() {
        let normalized_dirs: Vec<String> = rule
            .dir_paths
            .iter()
            .map(|d| d.trim().replace('/', "\\"))
            .map(|d| {
                if d.len() > 3 {
                    d.trim_end_matches('\\').to_string()
                } else {
                    d
                }
            })
            .filter(|d| !d.is_empty())
            .collect();
        if !normalized_dirs.is_empty() {
            tbl["dir_paths"] = value(toml_string_array(&normalized_dirs));
            tbl["dir_recursive"] = value(rule.dir_recursive);
        }
    }
    if !rule.has_ancestor.is_empty() {
        tbl["has_ancestor"] = value(toml_string_array(&rule.has_ancestor));
    }
    if let Some(proc_name) = rule.when_process_running.as_deref().map(str::trim)
        && !proc_name.is_empty()
    {
        tbl["when_process_running"] = value(proc_name);
    }
    if let Some(zone) = rule.zone_id_min {
        tbl["zone_id_min"] = value(i64::from(zone));
    }
    if let Some(min_sz) = rule.min_size.as_deref().map(str::trim)
        && !min_sz.is_empty()
    {
        tbl["min_size"] = value(min_sz);
    }
    if let Some(fc) = rule.file_count {
        tbl["file_count"] = value(fc as i64);
    }
    if let Some(mime) = rule.mime_prefix.as_deref().map(str::trim)
        && !mime.is_empty()
    {
        tbl["mime_prefix"] = value(mime);
    }

    let action_str = match rule.action {
        RuleAction::Open => "open",
        RuleAction::FilterPicker => "filter_picker",
        RuleAction::PinPicker => "pin_picker",
        RuleAction::BlockWarn => "block_warn",
    };
    tbl["action"] = value(action_str);

    if let Some(target) = rule.target.as_deref().map(str::trim)
        && !target.is_empty()
    {
        tbl["target"] = value(target);
    }
    if !rule.candidates.is_empty() {
        tbl["candidates"] = value(toml_string_array(&rule.candidates));
    }

    tbl
}

fn load_doc_for_edit(path: &Path) -> Result<DocumentMut, ConfigError> {
    let raw = if path.exists() {
        fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?
    } else {
        toml::to_string_pretty(&PylaiosConfig::default())?
    };
    Ok(raw.parse()?)
}

/// 使用 `toml_edit` 无损追加一条 `[[rules]]` 路由规则（保留文件原有注释与排版，带跨进程锁）。
pub fn append_routing_rule(path: &Path, rule: &RoutingRule) -> Result<(), ConfigError> {
    validate_routing_rule(rule)?;
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;

    if !doc.contains_key("rules") {
        doc["rules"] = Item::ArrayOfTables(ArrayOfTables::new());
    }
    let rules_aot = doc["rules"]
        .as_array_of_tables_mut()
        .ok_or_else(|| {
            ConfigError::InvalidRule("配置文件中的 `rules` 节点不是 TOML 数组表（[[rules]]）".to_string())
        })?;
    rules_aot.push(routing_rule_to_table(rule));

    let rendered = doc.to_string();
    // 写盘前二次校验可反序列化为完整 PylaiosConfig，杜绝写入损坏配置
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

/// 原位切换第 `index` 条 `[[rules]]` 规则的启用状态（保留所有注释与其余字段）。
pub fn set_routing_rule_enabled(
    path: &Path,
    index: usize,
    enabled: bool,
) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;

    let rules_aot = doc
        .get_mut("rules")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or(ConfigError::RuleIndexOutOfBounds { index, len: 0 })?;
    let len = rules_aot.len();
    let tbl = rules_aot
        .get_mut(index)
        .ok_or(ConfigError::RuleIndexOutOfBounds { index, len })?;
    tbl["enabled"] = value(enabled);

    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

/// 原位删除第 `index` 条 `[[rules]]` 规则（保留其余规则与文件注释）。
pub fn delete_routing_rule(path: &Path, index: usize) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;

    let rules_aot = doc
        .get_mut("rules")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or(ConfigError::RuleIndexOutOfBounds { index, len: 0 })?;
    let len = rules_aot.len();
    if index >= len {
        return Err(ConfigError::RuleIndexOutOfBounds { index, len });
    }
    rules_aot.remove(index);

    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

/// 原位替换第 `index` 条 `[[rules]]` 规则。
pub fn update_routing_rule(
    path: &Path,
    index: usize,
    rule: &RoutingRule,
) -> Result<(), ConfigError> {
    validate_routing_rule(rule)?;
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;

    let rules_aot = doc
        .get_mut("rules")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or(ConfigError::RuleIndexOutOfBounds { index, len: 0 })?;
    let len = rules_aot.len();
    let tbl = rules_aot
        .get_mut(index)
        .ok_or(ConfigError::RuleIndexOutOfBounds { index, len })?;
    *tbl = routing_rule_to_table(rule);

    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

/// 调整 `[[rules]]` 规则顺序（将 `from` 移动到 `to`）。
pub fn move_routing_rule(path: &Path, from: usize, to: usize) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let mut cfg: PylaiosConfig = toml::from_str(&doc.to_string())?;
    let len = cfg.rules.len();
    if from >= len {
        return Err(ConfigError::RuleIndexOutOfBounds { index: from, len });
    }
    if to >= len {
        return Err(ConfigError::RuleIndexOutOfBounds { index: to, len });
    }
    if from == to {
        return Ok(());
    }
    let item = cfg.rules.remove(from);
    cfg.rules.insert(to, item);

    let mut aot = ArrayOfTables::new();
    for r in &cfg.rules {
        aot.push(routing_rule_to_table(r));
    }
    doc["rules"] = Item::ArrayOfTables(aot);

    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

/// 复制第 `index` 条 `[[rules]]` 规则并插入在其后。
pub fn duplicate_routing_rule(path: &Path, index: usize) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let mut cfg: PylaiosConfig = toml::from_str(&doc.to_string())?;
    let len = cfg.rules.len();
    if index >= len {
        return Err(ConfigError::RuleIndexOutOfBounds { index, len });
    }
    let mut copy = cfg.rules[index].clone();
    copy.name = format!("{} (副本)", copy.name);
    cfg.rules.insert(index + 1, copy);

    let mut aot = ArrayOfTables::new();
    for r in &cfg.rules {
        aot.push(routing_rule_to_table(r));
    }
    doc["rules"] = Item::ArrayOfTables(aot);

    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

fn validate_url_rule(rule: &UrlRule) -> Result<(), ConfigError> {
    if rule.name.trim().is_empty() {
        return Err(ConfigError::InvalidRule("网址规则名称不能为空".to_string()));
    }
    if !rule.host_glob.iter().any(|h| !h.trim().is_empty()) {
        return Err(ConfigError::InvalidRule(
            "网址规则必须至少指定一个域名模式（如 *.github.com）".to_string(),
        ));
    }
    match rule.action {
        RuleAction::Open => {
            if rule.target.as_deref().map(str::trim).unwrap_or("").is_empty() {
                return Err(ConfigError::InvalidRule(
                    "静默直开网址规则必须指定目标浏览器/应用".to_string(),
                ));
            }
        }
        RuleAction::FilterPicker | RuleAction::PinPicker => {
            if !rule.candidates.iter().any(|c| !c.trim().is_empty()) {
                return Err(ConfigError::InvalidRule(
                    "筛选/置顶网址规则必须至少指定一个候选应用".to_string(),
                ));
            }
        }
        RuleAction::BlockWarn => {}
    }
    Ok(())
}

fn url_rule_to_table(rule: &UrlRule) -> Table {
    let mut tbl = Table::new();
    tbl["name"] = value(rule.name.trim());
    tbl["enabled"] = value(rule.enabled);
    if !rule.host_glob.is_empty() {
        tbl["host_glob"] = value(toml_string_array(&rule.host_glob));
    }
    if !rule.strip_query_params.is_empty() {
        tbl["strip_query_params"] = value(toml_string_array(&rule.strip_query_params));
    }
    let action_str = match rule.action {
        RuleAction::Open => "open",
        RuleAction::FilterPicker => "filter_picker",
        RuleAction::PinPicker => "pin_picker",
        RuleAction::BlockWarn => "block_warn",
    };
    tbl["action"] = value(action_str);
    if let Some(target) = rule.target.as_deref().map(str::trim)
        && !target.is_empty()
    {
        tbl["target"] = value(target);
    }
    if !rule.candidates.is_empty() {
        tbl["candidates"] = value(toml_string_array(&rule.candidates));
    }
    tbl
}

pub fn append_url_rule(path: &Path, rule: &UrlRule) -> Result<(), ConfigError> {
    validate_url_rule(rule)?;
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    if !doc.contains_key("url_rules") {
        doc["url_rules"] = Item::ArrayOfTables(ArrayOfTables::new());
    }
    let aot = doc["url_rules"]
        .as_array_of_tables_mut()
        .ok_or_else(|| ConfigError::InvalidRule("`url_rules` 节点不是 TOML 数组表".to_string()))?;
    aot.push(url_rule_to_table(rule));
    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

pub fn update_url_rule(path: &Path, index: usize, rule: &UrlRule) -> Result<(), ConfigError> {
    validate_url_rule(rule)?;
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let aot = doc
        .get_mut("url_rules")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or(ConfigError::RuleIndexOutOfBounds { index, len: 0 })?;
    let len = aot.len();
    let tbl = aot
        .get_mut(index)
        .ok_or(ConfigError::RuleIndexOutOfBounds { index, len })?;
    *tbl = url_rule_to_table(rule);
    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

pub fn set_url_rule_enabled(path: &Path, index: usize, enabled: bool) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let aot = doc
        .get_mut("url_rules")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or(ConfigError::RuleIndexOutOfBounds { index, len: 0 })?;
    let len = aot.len();
    let tbl = aot
        .get_mut(index)
        .ok_or(ConfigError::RuleIndexOutOfBounds { index, len })?;
    tbl["enabled"] = value(enabled);
    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

pub fn delete_url_rule(path: &Path, index: usize) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let aot = doc
        .get_mut("url_rules")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or(ConfigError::RuleIndexOutOfBounds { index, len: 0 })?;
    let len = aot.len();
    if index >= len {
        return Err(ConfigError::RuleIndexOutOfBounds { index, len });
    }
    aot.remove(index);
    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

pub fn save_launch_profile(
    path: &Path,
    key: &str,
    profile: &LaunchProfile,
) -> Result<(), ConfigError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(ConfigError::InvalidRule("启动方案标识不能为空".to_string()));
    }
    if profile.app_id.trim().is_empty() || profile.label.trim().is_empty() {
        return Err(ConfigError::InvalidRule(
            "启动方案必须指定关联应用与显示名称".to_string(),
        ));
    }
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    if !doc.contains_key("profiles") {
        doc["profiles"] = Item::Table(Table::new());
    }
    let profiles_tbl = doc["profiles"]
        .as_table_mut()
        .ok_or_else(|| ConfigError::InvalidRule("`profiles` 节点不是 TOML Table".to_string()))?;

    let mut tbl = Table::new();
    tbl["app_id"] = value(profile.app_id.trim());
    tbl["label"] = value(profile.label.trim());
    if !profile.args.is_empty() {
        tbl["args"] = value(toml_string_array(&profile.args));
    }
    if let Some(cwd) = profile.cwd.as_deref().map(str::trim)
        && !cwd.is_empty()
    {
        tbl["cwd"] = value(cwd);
    }
    if !profile.env.is_empty() {
        let mut env_tbl = Table::new();
        for (k, v) in &profile.env {
            if !k.trim().is_empty() {
                env_tbl[k.trim()] = value(v.as_str());
            }
        }
        tbl["env"] = Item::Table(env_tbl);
    }
    tbl["elevate"] = value(profile.elevate);
    let mf = match profile.multi_file {
        MultiFileStrategy::Merge => "merge",
        MultiFileStrategy::Separate => "separate",
        MultiFileStrategy::M3u8 => "m3u8",
    };
    tbl["multi_file"] = value(mf);
    profiles_tbl[key] = Item::Table(tbl);

    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

pub fn delete_launch_profile(path: &Path, key: &str) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    if let Some(profiles_tbl) = doc.get_mut("profiles").and_then(Item::as_table_mut) {
        profiles_tbl.remove(key);
    }
    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

pub fn save_discovery_config(path: &Path, discovery: &DiscoveryConfig) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let mut tbl = Table::new();
    tbl["scan_start_menu"] = value(discovery.scan_start_menu);
    tbl["scan_registry"] = value(discovery.scan_registry);
    tbl["scan_scoop"] = value(discovery.scan_scoop);
    tbl["scan_path"] = value(discovery.scan_path);
    tbl["ignore_patterns"] = value(toml_string_array(&discovery.ignore_patterns));
    let mut dirs_aot = ArrayOfTables::new();
    for d in &discovery.custom_dirs {
        let mut dt = Table::new();
        dt["path"] = value(d.path.to_string_lossy().as_ref());
        dt["max_depth"] = value(d.max_depth as i64);
        dirs_aot.push(dt);
    }
    if !dirs_aot.is_empty() {
        tbl["custom_dirs"] = Item::ArrayOfTables(dirs_aot);
    }
    doc["discovery"] = Item::Table(tbl);
    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

pub fn save_modifiers_config(path: &Path, modifiers: &ModifierConfig) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let mut tbl = Table::new();
    tbl["force_picker"] = value(modifiers.force_picker.trim());
    tbl["secondary_edit"] = value(modifiers.secondary_edit.trim());
    tbl["elevate_uac"] = value(modifiers.elevate_uac.trim());
    doc["modifiers"] = Item::Table(tbl);
    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pylaios_test_{prefix}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn portable_marker_switches_storage_dir() {
        let dir = unique_temp_dir("portable");
        fs::write(dir.join(".portable"), "").unwrap();

        let paths = StoragePaths::resolve(&dir).unwrap();
        assert!(paths.portable);
        assert_eq!(paths.config_file, dir.join("data").join("config.toml"));
        assert_eq!(paths.state_db, dir.join("data").join("state.db"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn patch_general_preserves_user_comments() {
        let dir = unique_temp_dir("toml_comments");
        let cfg_path = dir.join("config.toml");
        let initial = "# 我的 Pylaios 注释\n[general]\ntheme = \"swiss_white\" # 默认白底\npicker_layout = \"grid\"\n";
        fs::write(&cfg_path, initial).unwrap();

        patch_general_settings(
            &cfg_path,
            Some(ThemeMode::Dark),
            Some(PickerLayout::List),
            Some(MemoryMode::LowMem),
            None,
            Some(false),
        )
        .unwrap();

        let updated = fs::read_to_string(&cfg_path).unwrap();
        assert!(updated.contains("# 我的 Pylaios 注释"));
        let parsed = load_or_create_config(&cfg_path).unwrap();
        assert_eq!(parsed.general.theme, ThemeMode::Dark);
        assert_eq!(parsed.general.picker_layout, PickerLayout::List);
        assert_eq!(parsed.general.memory_mode, MemoryMode::LowMem);
        assert!(!parsed.general.enable_quick_preview);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rule_crud_preserves_comments_and_validates_invariants() {
        let dir = unique_temp_dir("rule_crud");
        let cfg_path = dir.join("config.toml");
        let initial = "# 顶层用户注释\n[general]\ntheme = \"swiss_white\"\n";
        fs::write(&cfg_path, initial).unwrap();

        // 空目标的 open 规则必须被拒绝
        let invalid = RoutingRule {
            name: "非法规则".to_string(),
            enabled: true,
            when_profile: vec![],
            ext: vec!["rs".to_string()],
            dir_paths: vec![],
            dir_recursive: true,
            has_ancestor: vec![],
            when_process_running: None,
            zone_id_min: None,
            min_size: None,
            file_count: None,
            mime_prefix: None,
            action: RuleAction::Open,
            target: None,
            candidates: vec![],
        };
        assert!(matches!(
            append_routing_rule(&cfg_path, &invalid),
            Err(ConfigError::InvalidRule(_))
        ));

        let valid = RoutingRule {
            name: "Rust 项目直开".to_string(),
            enabled: true,
            when_profile: vec![],
            ext: vec![".RS".to_string(), "toml".to_string()],
            dir_paths: vec![r"D:\Project\OpenFlow".to_string()],
            dir_recursive: true,
            has_ancestor: vec!["Cargo.toml".to_string()],
            when_process_running: None,
            zone_id_min: None,
            min_size: None,
            file_count: None,
            mime_prefix: None,
            action: RuleAction::Open,
            target: Some("app:vscode".to_string()),
            candidates: vec![],
        };
        append_routing_rule(&cfg_path, &valid).unwrap();

        let text = fs::read_to_string(&cfg_path).unwrap();
        assert!(text.contains("# 顶层用户注释"));

        let cfg = load_or_create_config(&cfg_path).unwrap();
        assert_eq!(cfg.rules.len(), 1);
        assert_eq!(cfg.rules[0].name, "Rust 项目直开");
        assert_eq!(cfg.rules[0].ext, vec!["rs", "toml"]);
        assert!(cfg.rules[0].enabled);

        set_routing_rule_enabled(&cfg_path, 0, false).unwrap();
        let cfg2 = load_or_create_config(&cfg_path).unwrap();
        assert!(!cfg2.rules[0].enabled);

        assert!(matches!(
            delete_routing_rule(&cfg_path, 5),
            Err(ConfigError::RuleIndexOutOfBounds { index: 5, len: 1 })
        ));

        delete_routing_rule(&cfg_path, 0).unwrap();
        let cfg3 = load_or_create_config(&cfg_path).unwrap();
        assert!(cfg3.rules.is_empty());

        fs::remove_dir_all(&dir).unwrap();
    }
}
