use crate::category::{CategoryChange, custom_paths, parse_category};
use crate::model::{
    DiscoveryConfig, LaunchProfile, MemoryMode, ModifierConfig, MotionMode, MultiFileStrategy,
    PickerLayout, PylaiosConfig, RoutingRule, RuleAction, ThemeMode, UrlRule, WindowPosition,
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
    let mut cfg: PylaiosConfig = toml::from_str(&raw)?;
    cfg.custom_categories = custom_paths(cfg.custom_categories.iter().map(String::as_str));
    Ok(cfg)
}

#[derive(Debug, Default, Clone)]
pub struct GeneralSettingsPatch<'a> {
    pub theme: Option<ThemeMode>,
    pub motion: Option<MotionMode>,
    pub picker_layout: Option<PickerLayout>,
    pub window_position: Option<WindowPosition>,
    pub memory_mode: Option<MemoryMode>,
    pub active_profile: Option<&'a str>,
    pub hotkey: Option<&'a str>,
    pub enable_quick_preview: Option<bool>,
    pub autostart: Option<bool>,
    pub auto_check_updates: Option<bool>,
    pub auto_update: Option<bool>,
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
    if let Some(mode) = patch.motion {
        general["motion"] = value(match mode {
            MotionMode::System => "system",
            MotionMode::On => "on",
            MotionMode::Off => "off",
        });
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
    if let Some(auto_check_updates) = patch.auto_check_updates {
        general["auto_check_updates"] = value(auto_check_updates);
    }
    if let Some(auto_update) = patch.auto_update {
        general["auto_update"] = value(auto_update);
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
    if let Some(raw) = &rule.min_size
        && crate::size::parse_size_threshold(raw).is_none()
    {
        return Err(ConfigError::InvalidRule(format!(
            "最小体积阈值 `{raw}` 格式无效（示例：50MB、100KB、512B）"
        )));
    }
    validate_action(rule.action, rule.target.as_deref(), &rule.candidates)
}

fn validate_action(
    action: RuleAction,
    target: Option<&str>,
    candidates: &[String],
) -> Result<(), ConfigError> {
    let valid = |spec: &str| {
        let spec = spec.trim();
        if let Some(path) = spec.strip_prefix("category:") {
            return action != RuleAction::Open && parse_category(path).is_some();
        }
        !spec
            .strip_prefix("app:")
            .or_else(|| spec.strip_prefix("profile:"))
            .unwrap_or(spec)
            .trim()
            .is_empty()
    };
    match action {
        RuleAction::Open if !target.is_some_and(valid) => Err(ConfigError::InvalidRule(
            "静默直开必须指定一个应用或启动方案".into(),
        )),
        RuleAction::FilterPicker | RuleAction::PinPicker
            if candidates.is_empty() || !candidates.iter().all(|c| valid(c)) =>
        {
            Err(ConfigError::InvalidRule(
                "筛选/置顶必须指定有效的应用、启动方案或分类".into(),
            ))
        }
        _ => Ok(()),
    }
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
        // [""] is an explicit extensionless match; [] means any extension.
        // The generic tag serializer drops empty strings and would broaden this rule.
        let mut extensions = Array::new();
        for ext in &rule.ext {
            extensions.push(ext.trim().trim_start_matches('.').to_ascii_lowercase());
        }
        tbl["ext"] = value(extensions);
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

    tbl["action"] = value(rule.action.as_str());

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

    if !doc.contains_key("rules") || doc["rules"].as_array().is_some_and(Array::is_empty) {
        doc["rules"] = Item::ArrayOfTables(ArrayOfTables::new());
    }
    let rules_aot = doc["rules"].as_array_of_tables_mut().ok_or_else(|| {
        ConfigError::InvalidRule(
            "配置文件中的 `rules` 节点不是 TOML 数组表（[[rules]]）".to_string(),
        )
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

/// 调整 `[[rules]]` 规则顺序（将 `from` 移动到 `to`），保留原有注释与排版。
pub fn move_routing_rule(path: &Path, from: usize, to: usize) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let rules_aot = doc
        .get_mut("rules")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or(ConfigError::RuleIndexOutOfBounds {
            index: from,
            len: 0,
        })?;
    let len = rules_aot.len();
    if from >= len {
        return Err(ConfigError::RuleIndexOutOfBounds { index: from, len });
    }
    if to >= len {
        return Err(ConfigError::RuleIndexOutOfBounds { index: to, len });
    }
    if from == to {
        return Ok(());
    }

    // 保留每个 Table 节点自身的 decor（注释/排版），只在数组内重新排序。
    let mut tables: Vec<Table> = rules_aot.iter().cloned().collect();
    rules_aot.clear();
    let mut positions: Vec<usize> = tables.iter().filter_map(Table::position).collect();
    positions.sort_unstable();
    let item = tables.remove(from);
    tables.insert(to, item);
    // toml_edit 序列化时会按 Table::position 排序输出，重排数组后必须把原有位置槽位重新分配给新顺序，
    // 否则写出结果仍保持旧顺序。
    if positions.len() == tables.len() {
        for (table, pos) in tables.iter_mut().zip(positions) {
            table.set_position(pos);
        }
    }
    for table in tables {
        rules_aot.push(table);
    }

    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

/// 复制第 `index` 条 `[[rules]]` 规则并插入在其后，保留其余规则原有注释与排版。
pub fn duplicate_routing_rule(path: &Path, index: usize) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let cfg: PylaiosConfig = toml::from_str(&doc.to_string())?;
    let copied_name = cfg
        .rules
        .get(index)
        .map(|r| format!("{} (副本)", r.name))
        .ok_or(ConfigError::RuleIndexOutOfBounds {
            index,
            len: cfg.rules.len(),
        })?;

    let rules_aot = doc
        .get_mut("rules")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or(ConfigError::RuleIndexOutOfBounds {
            index,
            len: cfg.rules.len(),
        })?;
    // 直接克隆原始 Table 节点以保留规则内的注释与模型未声明的未知字段，再仅改写名称。
    let mut cloned = rules_aot
        .get(index)
        .cloned()
        .ok_or(ConfigError::RuleIndexOutOfBounds {
            index,
            len: cfg.rules.len(),
        })?;
    cloned["name"] = value(copied_name.trim());
    let mut tables: Vec<Table> = rules_aot.iter().cloned().collect();
    rules_aot.clear();
    tables.insert(index + 1, cloned);
    for table in tables {
        rules_aot.push(table);
    }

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
    validate_action(rule.action, rule.target.as_deref(), &rule.candidates)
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
    tbl["action"] = value(rule.action.as_str());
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
    if !doc.contains_key("url_rules") || doc["url_rules"].as_array().is_some_and(Array::is_empty) {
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

/// Reconcile a complete rule list against the snapshot that was edited. Indices refer
/// to that snapshot, not names (which are not unique). Untouched tables keep their TOML.
pub fn replace_file_rules(
    path: &Path,
    expected: &[RoutingRule],
    next: Vec<(Option<usize>, RoutingRule)>,
) -> Result<(), ConfigError> {
    replace_rule_tables(
        path,
        ("rules", |cfg| cfg.rules),
        expected,
        next,
        validate_routing_rule,
        routing_rule_to_table,
        |r| &mut r.enabled,
    )
}

pub fn replace_url_rules(
    path: &Path,
    expected: &[UrlRule],
    next: Vec<(Option<usize>, UrlRule)>,
) -> Result<(), ConfigError> {
    replace_rule_tables(
        path,
        ("url_rules", |cfg| cfg.url_rules),
        expected,
        next,
        validate_url_rule,
        url_rule_to_table,
        |r| &mut r.enabled,
    )
}

fn replace_rule_tables<R: Clone + PartialEq>(
    path: &Path,
    (key, current_rules): (&str, impl FnOnce(PylaiosConfig) -> Vec<R>),
    expected: &[R],
    next: Vec<(Option<usize>, R)>,
    validate: impl Fn(&R) -> Result<(), ConfigError>,
    render: impl Fn(&R) -> Table,
    enabled: impl Fn(&mut R) -> &mut bool,
) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let current = current_rules(toml::from_str(&doc.to_string())?);
    if current != expected {
        return Err(ConfigError::InvalidRule(
            "规则已被其他窗口修改，已重新读取，请重试".into(),
        ));
    }
    let tables: Vec<Table> = doc
        .get(key)
        .and_then(Item::as_array_of_tables)
        .map(|a| a.iter().cloned().collect())
        .unwrap_or_default();
    let mut positions: Vec<_> = tables.iter().filter_map(Table::position).collect();
    positions.sort_unstable();
    let end = positions
        .last()
        .copied()
        .unwrap_or_else(|| doc.as_table().position().unwrap_or(0))
        + 1;
    let mut aot = ArrayOfTables::new();
    let mut used = std::collections::HashSet::new();
    for (i, (old, mut rule)) in next.into_iter().enumerate() {
        let mut table = if let Some(index) = old {
            if !used.insert(index) || index >= tables.len() || index >= current.len() {
                return Err(ConfigError::InvalidRule("无效的规则顺序".into()));
            }
            let mut previous = current[index].clone();
            *enabled(&mut previous) = *enabled(&mut rule);
            let mut table = tables[index].clone();
            if previous != rule {
                validate(&rule)?;
                let before = render(&current[index]);
                let after = render(&rule);
                for (key, _) in before.iter() {
                    if !after.contains_key(key) {
                        table.remove(key);
                    }
                }
                for (key, item) in after.iter() {
                    if before
                        .get(key)
                        .is_none_or(|old| old.to_string() != item.to_string())
                    {
                        replace_rule_field(&mut table, key, item.clone());
                    }
                }
            } else if current[index] != rule {
                replace_rule_field(&mut table, "enabled", value(*enabled(&mut rule)));
            }
            table
        } else {
            validate(&rule)?;
            render(&rule)
        };
        table.set_position(positions.get(i).copied().unwrap_or(end + i));
        aot.push(table);
    }
    if aot.is_empty() {
        doc.remove(key);
    } else {
        doc[key] = Item::ArrayOfTables(aot);
    }
    let output = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&output)?;
    atomic_write(path, &output)
}

fn replace_rule_field(table: &mut Table, key: &str, mut item: Item) {
    if let Some(old) = table.get_mut(key) {
        if let (Some(b), Some(a)) = (old.as_value(), item.as_value_mut()) {
            *a.decor_mut() = b.decor().clone();
        }
        *old = item;
    } else {
        table.insert(key, item);
    }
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
        // Profile arguments are argv, not tags. Even an empty token is significant.
        let mut args = Array::new();
        for arg in &profile.args {
            args.push(arg.as_str());
        }
        tbl["args"] = value(args);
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

/// Update the category tree and references under the same config lock. Removing the
/// last candidate disables the rule instead of widening it to all applications.
pub fn change_category(path: &Path, change: &CategoryChange) -> Result<PylaiosConfig, ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let cfg: PylaiosConfig = toml::from_str(&doc.to_string())?;
    let paths = change
        .apply(&cfg.custom_categories)
        .map_err(ConfigError::InvalidRule)?;
    doc["custom_categories"] = value(toml_string_array(&paths));
    if !matches!(change, CategoryChange::Add(_)) {
        for section in ["rules", "url_rules"] {
            let Some(item) = doc.get_mut(section) else {
                continue;
            };
            if item.is_array() && !item.as_array().is_some_and(Array::is_empty) {
                *item = Item::ArrayOfTables(
                    item.clone()
                        .into_array_of_tables()
                        .map_err(|_| ConfigError::InvalidRule(section.into()))?,
                );
            }
            let Some(tables) = item.as_array_of_tables_mut() else {
                continue;
            };
            for table in tables.iter_mut() {
                let Some(candidates) = table.get_mut("candidates").and_then(Item::as_array_mut)
                else {
                    continue;
                };
                let mut changed = false;
                for i in (0..candidates.len()).rev() {
                    let Some(category) = candidates
                        .get(i)
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.trim().strip_prefix("category:"))
                        .and_then(parse_category)
                    else {
                        continue;
                    };
                    match change.remap(&category) {
                        Some(new) if new == category => continue,
                        Some(new) => {
                            candidates.replace(i, format!("category:{new}"));
                        }
                        None => {
                            candidates.remove(i);
                        }
                    }
                    changed = true;
                }
                if changed
                    && candidates.is_empty()
                    && matches!(
                        table.get("action").and_then(Item::as_str),
                        Some("filter_picker" | "pin_picker" | "filter" | "pin")
                    )
                {
                    table["enabled"] = value(false);
                }
            }
        }
    }
    let rendered = doc.to_string();
    let updated = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)?;
    Ok(updated)
}

/// 原地更新 `[discovery]` 节点，保留该节内无关键与注释。
pub fn save_discovery_config(path: &Path, discovery: &DiscoveryConfig) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    if !doc.contains_key("discovery") {
        doc["discovery"] = Item::Table(Table::new());
    }
    let tbl = doc["discovery"]
        .as_table_mut()
        .ok_or_else(|| ConfigError::InvalidRule("`discovery` 节点不是 TOML Table".to_string()))?;
    tbl["scan_start_menu"] = value(discovery.scan_start_menu);
    tbl["scan_registry"] = value(discovery.scan_registry);
    tbl["scan_scoop"] = value(discovery.scan_scoop);
    tbl["scan_path"] = value(discovery.scan_path);
    tbl["ignore_patterns"] = value(toml_string_array(&discovery.ignore_patterns));
    if discovery.custom_dirs.is_empty() {
        tbl.remove("custom_dirs");
    } else {
        let mut dirs_aot = ArrayOfTables::new();
        for d in &discovery.custom_dirs {
            let mut dt = Table::new();
            dt["path"] = value(d.path.to_string_lossy().as_ref());
            dt["max_depth"] = value(d.max_depth as i64);
            dirs_aot.push(dt);
        }
        tbl["custom_dirs"] = Item::ArrayOfTables(dirs_aot);
    }
    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

/// 原地更新 `[modifiers]` 节点，保留该节注释并清理已废弃的 `secondary_edit` 键。
pub fn save_modifiers_config(path: &Path, modifiers: &ModifierConfig) -> Result<(), ConfigError> {
    crate::validate_modifier_combo(&modifiers.force_picker)
        .map_err(|msg| ConfigError::InvalidRule(format!("强制弹选择器修饰键：{msg}")))?;
    crate::validate_modifier_combo(&modifiers.elevate_uac)
        .map_err(|msg| ConfigError::InvalidRule(format!("管理员提权修饰键：{msg}")))?;
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    if !doc.contains_key("modifiers") {
        doc["modifiers"] = Item::Table(Table::new());
    }
    let tbl = doc["modifiers"]
        .as_table_mut()
        .ok_or_else(|| ConfigError::InvalidRule("`modifiers` 节点不是 TOML Table".to_string()))?;
    tbl["force_picker"] = value(modifiers.force_picker.trim());
    tbl["elevate_uac"] = value(modifiers.elevate_uac.trim());
    tbl.remove("secondary_edit");
    let rendered = doc.to_string();
    let _: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)
}

/// 将配置文件原子恢复为指定原始文本（用于跨存储操作失败后的补偿回滚）。
pub fn restore_config_raw(path: &Path, raw: &str) -> Result<(), ConfigError> {
    let _lock = acquire_config_lock(path)?;
    atomic_write(path, raw)
}

/// 以单次加锁、单次原子写入保存设置页的「快捷键 / 活跃场景 / 历史保留天数 / 修饰键」，
/// 先整体校验再写回，避免多项设置只提交一部分导致界面与配置不一致。
pub fn save_shortcut_settings(
    path: &Path,
    hotkey: &str,
    active_profile: &str,
    history_days: u32,
    modifiers: &ModifierConfig,
) -> Result<PylaiosConfig, ConfigError> {
    let hk = hotkey.trim();
    crate::validate_hotkey(hk).map_err(|msg| ConfigError::InvalidRule(msg.to_string()))?;
    let profile = active_profile.trim();
    if profile.is_empty() {
        return Err(ConfigError::InvalidRule("活跃场景名不能为空".to_string()));
    }
    if history_days > 3650 {
        return Err(ConfigError::InvalidRule(
            "历史保留天数需为 0～3650 的整数".to_string(),
        ));
    }
    crate::validate_modifier_combo(&modifiers.force_picker)
        .map_err(|msg| ConfigError::InvalidRule(format!("强制弹选择器修饰键：{msg}")))?;
    crate::validate_modifier_combo(&modifiers.elevate_uac)
        .map_err(|msg| ConfigError::InvalidRule(format!("管理员提权修饰键：{msg}")))?;

    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    if !doc.contains_key("general") {
        doc["general"] = Item::Table(Table::new());
    }
    let general = doc["general"]
        .as_table_mut()
        .ok_or_else(|| ConfigError::InvalidRule("`general` 节点不是 TOML Table".to_string()))?;
    general["hotkey"] = value(hk);
    general["active_profile"] = value(profile);
    general["history_days"] = value(i64::from(history_days));

    if !doc.contains_key("modifiers") {
        doc["modifiers"] = Item::Table(Table::new());
    }
    let mod_tbl = doc["modifiers"]
        .as_table_mut()
        .ok_or_else(|| ConfigError::InvalidRule("`modifiers` 节点不是 TOML Table".to_string()))?;
    mod_tbl["force_picker"] = value(modifiers.force_picker.trim());
    mod_tbl["elevate_uac"] = value(modifiers.elevate_uac.trim());
    mod_tbl.remove("secondary_edit");

    let rendered = doc.to_string();
    let cfg: PylaiosConfig = toml::from_str(&rendered)?;
    atomic_write(path, &rendered)?;
    Ok(cfg)
}

/// 将规则、网址规则与启动方案中对 `old_id` 的应用引用原地改写为 `new_id`，保留文件注释。
pub fn rename_app_references(path: &Path, old_id: &str, new_id: &str) -> Result<(), ConfigError> {
    if old_id == new_id {
        return Ok(());
    }
    let _lock = acquire_config_lock(path)?;
    let mut doc = load_doc_for_edit(path)?;
    let legacy = format!("app:{old_id}");
    let matches = |s: &str| s.trim() == old_id || s.trim() == legacy;
    for section in ["rules", "url_rules"] {
        let Some(item) = doc.get_mut(section) else {
            continue;
        };
        let Some(tables) = item.as_array_of_tables_mut() else {
            continue;
        };
        for table in tables.iter_mut() {
            if table
                .get("target")
                .and_then(Item::as_str)
                .is_some_and(matches)
            {
                replace_rule_field(table, "target", value(new_id));
            }
            if let Some(candidates) = table.get_mut("candidates").and_then(Item::as_array_mut) {
                for i in 0..candidates.len() {
                    if candidates
                        .get(i)
                        .and_then(|v| v.as_str())
                        .is_some_and(matches)
                    {
                        candidates.replace(i, new_id.to_string());
                    }
                }
            }
        }
    }
    if let Some(profiles) = doc.get_mut("profiles").and_then(Item::as_table_mut) {
        for (_, item) in profiles.iter_mut() {
            if let Some(profile) = item.as_table_mut()
                && profile
                    .get("app_id")
                    .and_then(Item::as_str)
                    .is_some_and(matches)
            {
                replace_rule_field(profile, "app_id", value(new_id));
            }
        }
    }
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
    fn legacy_url_defaults_to_open_and_multiselect_roundtrips() {
        let dir = unique_temp_dir("url_rules");
        let path = dir.join("config.toml");
        let legacy: UrlRule =
            toml::from_str("name='legacy'\nhost_glob=['example.org']\ntarget='app:x'").unwrap();
        assert_eq!(legacy.action, RuleAction::Open);
        assert!(legacy.candidates.is_empty());
        load_or_create_config(&path).unwrap();
        append_url_rule(&path, &legacy).unwrap();
        let multi = UrlRule {
            action: RuleAction::FilterPicker,
            target: None,
            candidates: vec![
                "profile:dev".into(),
                "category:浏览器".into(),
                "app:y".into(),
            ],
            ..legacy
        };
        update_url_rule(&path, 0, &multi).unwrap();
        assert_eq!(load_or_create_config(&path).unwrap().url_rules, [multi]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn category_changes_follow_both_rule_kinds_without_widening_filters() {
        let dir = unique_temp_dir("categories");
        let path = dir.join("config.toml");
        fs::write(&path, "# keep\ncustom_categories=['Work/Dev']\n[[rules]]\nname='f'\naction='pin_picker'\ncandidates=['category:Work/Dev','app:x']\n[[url_rules]]\nname='u'\naction='filter_picker'\ncandidates=['category:Work/Dev']").unwrap();
        let cfg = change_category(
            &path,
            &CategoryChange::Rename {
                from: "Work".into(),
                to: "项目".into(),
            },
        )
        .unwrap();
        assert_eq!(cfg.rules[0].candidates[0], "category:项目/Dev");
        assert_eq!(cfg.url_rules[0].candidates[0], "category:项目/Dev");
        let cfg = change_category(&path, &CategoryChange::Delete("项目/Dev".into())).unwrap();
        assert_eq!(cfg.rules[0].candidates, ["app:x"]);
        assert!(!cfg.url_rules[0].enabled);
        assert!(fs::read_to_string(path).unwrap().contains("# keep"));
        fs::remove_dir_all(dir).unwrap();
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
    fn motion_defaults_to_on_and_explicit_modes_are_preserved() {
        let dir = unique_temp_dir("motion");
        let path = dir.join("config.toml");
        assert_eq!(
            load_or_create_config(&path).unwrap().general.motion,
            MotionMode::On
        );
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("motion = \"on\"")
        );
        fs::write(&path, "[general]\ntheme = 'dark' # keep\n").unwrap();
        assert_eq!(
            load_or_create_config(&path).unwrap().general.motion,
            MotionMode::On
        );
        for mode in [MotionMode::On, MotionMode::Off, MotionMode::System] {
            patch_general_settings_ext(
                &path,
                &GeneralSettingsPatch {
                    motion: Some(mode),
                    ..Default::default()
                },
            )
            .unwrap();
            let g = load_or_create_config(&path).unwrap().general;
            assert_eq!((g.theme, g.motion), (ThemeMode::Dark, mode));
            assert!(fs::read_to_string(&path).unwrap().contains("# keep"));
        }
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

    #[test]
    fn move_and_duplicate_rules_preserve_rule_comments() {
        let dir = unique_temp_dir("rule_comments");
        let cfg_path = dir.join("config.toml");
        let initial = "# 顶层注释\n[general]\ntheme = \"light\"\n\n# 第一条规则注释\n[[rules]]\nname = \"first\" # 行尾注释一\next = [\"rs\"]\naction = \"open\"\ntarget = \"app:a\"\nx_unknown = \"keep-me\"\n\n# 第二条规则注释\n[[rules]]\nname = \"second\" # 行尾注释二\next = [\"md\"]\naction = \"open\"\ntarget = \"app:b\"\n";
        fs::write(&cfg_path, initial).unwrap();

        duplicate_routing_rule(&cfg_path, 0).unwrap();
        move_routing_rule(&cfg_path, 0, 2).unwrap();

        let rendered = fs::read_to_string(&cfg_path).unwrap();
        assert!(rendered.contains("# 顶层注释"));
        assert!(rendered.contains("# 第一条规则注释"));
        assert!(rendered.contains("# 行尾注释一"));
        assert!(rendered.contains("# 第二条规则注释"));
        assert!(rendered.contains("# 行尾注释二"));
        // 复制规则应保留模型未声明的未知字段（原规则与副本各一份）
        assert_eq!(rendered.matches("x_unknown = \"keep-me\"").count(), 2);

        let cfg = load_or_create_config(&cfg_path).unwrap();
        let names: Vec<&str> = cfg.rules.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["first (副本)", "second", "first"]);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extensionless_rule_survives_create_and_edit() {
        let dir = unique_temp_dir("extensionless_rule");
        let path = dir.join("config.toml");
        let mut rule: RoutingRule = toml::from_str(
            "name='bare'
ext=['']
action='open'
target='app:test'",
        )
        .unwrap();
        replace_file_rules(&path, &[], vec![(None, rule.clone())]).unwrap();
        let saved = load_or_create_config(&path).unwrap().rules;
        assert_eq!(saved[0].ext, [""]);
        rule.ext.push(".TXT".into());
        replace_file_rules(&path, &saved, vec![(Some(0), rule)]).unwrap();
        assert_eq!(
            load_or_create_config(&path).unwrap().rules[0].ext,
            ["", "txt"]
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replace_file_rules_preserves_toml_and_rejects_stale_edits() {
        let dir = unique_temp_dir("replace_file_rules");
        let path = dir.join("config.toml");
        fs::write(
            &path,
            r#"# user config
[general]
theme = "dark"

# first rule
[[rules]]
name = 'first' # name note
ext = ["txt"] # ext note
min_size = '10 KB'
action = "open"
target = "app:first"
x_custom = "retain"

# second rule
[[rules]]
name = 'second'
ext = ["log"]
action = "open"
target = "app:second"
"#,
        )
        .unwrap();
        let before = load_or_create_config(&path).unwrap().rules;
        let mut first = before[0].clone();
        first.name = "renamed".into();
        first.min_size = None;
        replace_file_rules(
            &path,
            &before,
            vec![(Some(1), before[1].clone()), (Some(0), first.clone())],
        )
        .unwrap();
        let cfg = load_or_create_config(&path).unwrap();
        assert_eq!(cfg.rules, vec![before[1].clone(), first]);
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.find("# second rule").unwrap() < content.find("# first rule").unwrap());
        assert!(content.contains("name = \"renamed\" # name note"));
        assert!(content.contains("ext = [\"txt\"] # ext note"));
        assert!(content.contains("x_custom = \"retain\""));
        assert!(content.contains("theme = \"dark\""));
        assert!(replace_file_rules(&path, &before, vec![]).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn launch_profile_with_non_bare_key_roundtrips() {
        let dir = unique_temp_dir("profile_key");
        let cfg_path = dir.join("config.toml");
        load_or_create_config(&cfg_path).unwrap();
        let profile = LaunchProfile {
            app_id: "app:abcdef123456".into(),
            label: "中文方案".into(),
            args: vec![
                "--flag".into(),
                "".into(),
                "  spaced  ".into(),
                "{path}".into(),
            ],
            cwd: None,
            env: std::collections::BTreeMap::from([("TEST_VAR".into(), "one, two=3".into())]),
            elevate: false,
            multi_file: MultiFileStrategy::Merge,
        };
        // 界面自动生成的 key 含冒号与中文，必须能作为 TOML 表键无损往返
        let key = "app:abcd_中文方案";
        save_launch_profile(&cfg_path, key, &profile).unwrap();
        let cfg = load_or_create_config(&cfg_path).unwrap();
        assert_eq!(cfg.profiles.get(key), Some(&profile));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_discovery_and_modifiers_preserve_comments_and_drop_legacy_key() {
        let dir = unique_temp_dir("discovery_comments");
        let cfg_path = dir.join("config.toml");
        let initial = "# 用户顶层注释\n[modifiers]\n# 修饰键注释\nforce_picker = \"Shift\"\nelevate_uac = \"Ctrl+Shift\"\nsecondary_edit = \"Alt\"\n\n[discovery]\n# 扫描注释\nscan_start_menu = true\nscan_registry = true\nscan_scoop = true\nscan_path = false\n";
        fs::write(&cfg_path, initial).unwrap();

        let modifiers = ModifierConfig {
            force_picker: "Ctrl+Alt".into(),
            elevate_uac: "Ctrl+Shift".into(),
        };
        save_modifiers_config(&cfg_path, &modifiers).unwrap();
        let discovery = DiscoveryConfig {
            scan_start_menu: false,
            scan_registry: true,
            scan_scoop: true,
            scan_path: true,
            custom_dirs: vec![crate::CustomScanDir {
                path: PathBuf::from(r"D:\Portable"),
                max_depth: 3,
            }],
            ignore_patterns: vec![r"(?i)^skip.*\.exe$".to_string()],
        };
        save_discovery_config(&cfg_path, &discovery).unwrap();

        let rendered = fs::read_to_string(&cfg_path).unwrap();
        assert!(rendered.contains("# 用户顶层注释"));
        assert!(rendered.contains("# 修饰键注释"));
        assert!(rendered.contains("# 扫描注释"));
        assert!(!rendered.contains("secondary_edit"));
        let cfg = load_or_create_config(&cfg_path).unwrap();
        assert_eq!(cfg.modifiers, modifiers);
        assert_eq!(cfg.discovery, discovery);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_shortcut_settings_is_atomic_and_validates_before_write() {
        let dir = unique_temp_dir("shortcut_atomic");
        let cfg_path = dir.join("config.toml");
        let initial =
            "# 用户注释\n[general]\ntheme = \"dark\"\n\n[modifiers]\nforce_picker = \"Shift\"\n";
        fs::write(&cfg_path, initial).unwrap();

        // 非法主键必须在写入前被拒绝，原文件保持不变
        let err = save_shortcut_settings(
            &cfg_path,
            "Alt+Shift+NotAKey",
            "dev",
            30,
            &ModifierConfig::default(),
        )
        .unwrap_err();
        assert!(matches!(err, ConfigError::InvalidRule(_)));
        assert_eq!(fs::read_to_string(&cfg_path).unwrap(), initial);

        // 空场景名也必须整体拒绝
        assert!(
            save_shortcut_settings(
                &cfg_path,
                "Alt+Shift+O",
                "   ",
                30,
                &ModifierConfig::default(),
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&cfg_path).unwrap(), initial);

        let modifiers = ModifierConfig {
            force_picker: "Ctrl+Alt".into(),
            elevate_uac: "Ctrl+Shift".into(),
        };
        let cfg = save_shortcut_settings(&cfg_path, "Alt+Shift+P", "work", 7, &modifiers).unwrap();
        assert_eq!(cfg.general.hotkey, "Alt+Shift+P");
        assert_eq!(cfg.general.active_profile, "work");
        assert_eq!(cfg.general.history_days, 7);
        assert_eq!(cfg.modifiers.force_picker, "Ctrl+Alt");
        assert_eq!(cfg.general.theme, ThemeMode::Dark);
        let text = fs::read_to_string(&cfg_path).unwrap();
        assert!(text.contains("# 用户注释"));

        fs::remove_dir_all(&dir).unwrap();
    }
}
