use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
/// 界面主题模式。
pub enum ThemeMode {
    #[default]
    /// 兼容旧版 `swiss_white` / `liquid_glass` 配置值：两者均映射为浅色主题。
    #[serde(alias = "swiss_white", alias = "liquid_glass")]
    Light,
    Dark,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MotionMode {
    #[default]
    On,
    Off,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MemoryMode {
    #[default]
    Fast,
    LowMem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PickerLayout {
    Grid,
    #[default]
    List,
    Pie,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WindowPosition {
    #[default]
    ScreenCenter,
    CursorNear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MultiFileStrategy {
    #[default]
    Merge,
    Separate,
    M3u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppSourceKind {
    StartMenu,
    Registry,
    Scoop,
    PathEnv,
    CustomDir,
    Manual,
    Builtin,
}

impl AppSourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::StartMenu => "start_menu",
            Self::Registry => "registry",
            Self::Scoop => "scoop",
            Self::PathEnv => "path_env",
            Self::CustomDir => "custom_dir",
            Self::Manual => "manual",
            Self::Builtin => "builtin",
        }
    }

    pub fn display_label(&self) -> &'static str {
        match self {
            Self::StartMenu => "开始菜单",
            Self::Registry => "系统安装",
            Self::Scoop => "Scoop",
            Self::PathEnv => "PATH 环境变量",
            Self::CustomDir => "绿色目录",
            Self::Manual => "手动添加",
            Self::Builtin => "内置预设",
        }
    }

    pub fn from_db_str(s: &str) -> Option<Self> {
        match s {
            "start_menu" => Some(Self::StartMenu),
            "registry" => Some(Self::Registry),
            "scoop" => Some(Self::Scoop),
            "path_env" => Some(Self::PathEnv),
            "custom_dir" => Some(Self::CustomDir),
            "manual" => Some(Self::Manual),
            "builtin" => Some(Self::Builtin),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub pinyin_full: String,
    pub pinyin_abbr: String,
    pub exec_path: PathBuf,
    pub aumid: Option<String>,
    pub source: AppSourceKind,
    pub default_args: Vec<String>,
    pub working_dir: Option<PathBuf>,
    pub icon_location: Option<String>,
    pub aliases: Vec<String>,
    pub hidden: bool,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub category_manual: bool,
    pub updated_at: i64,
}

fn default_category() -> String {
    crate::category::OTHER.into()
}

impl AppEntry {
    /// Scanner IDs already include `app:`; older editors sometimes added it twice.
    pub fn matches_id(&self, spec: &str) -> bool {
        self.id == spec || spec.strip_prefix("app:") == Some(&self.id)
    }

    pub fn matches_name(&self, spec: &str) -> bool {
        let key = spec.strip_prefix("app:").unwrap_or(spec);
        self.name.eq_ignore_ascii_case(key)
            || self.aliases.iter().any(|a| a.eq_ignore_ascii_case(key))
    }

    pub fn reference(&self) -> String {
        if self.id.starts_with("app:") {
            self.id.clone()
        } else {
            format!("app:{}", self.id)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchProfile {
    pub app_id: String,
    pub label: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub elevate: bool,
    #[serde(default)]
    pub multi_file: MultiFileStrategy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RuleAction {
    #[default]
    Open,
    #[serde(alias = "filter")]
    FilterPicker,
    #[serde(alias = "pin")]
    PinPicker,
    BlockWarn,
}

impl RuleAction {
    /// 配置序列化使用的稳定英文标识。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::FilterPicker => "filter_picker",
            Self::PinPicker => "pin_picker",
            Self::BlockWarn => "block_warn",
        }
    }

    /// 管理后台展示使用的中文名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "静默直开",
            Self::FilterPicker => "筛选选择器",
            Self::PinPicker => "置顶候选",
            Self::BlockWarn => "安全警告拦截",
        }
    }
}

impl MultiFileStrategy {
    /// 管理后台展示使用的中文名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::Merge => "合并参数",
            Self::Separate => "逐个打开",
            Self::M3u8 => "M3U8 列表",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingRule {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub when_profile: Vec<String>,
    #[serde(default)]
    pub ext: Vec<String>,
    /// 限定目录前缀；多选目标时仅按第一个目标（主目标）的父目录判断。
    #[serde(default)]
    pub dir_paths: Vec<String>,
    #[serde(default = "default_true")]
    pub dir_recursive: bool,
    #[serde(default)]
    pub has_ancestor: Vec<String>,
    pub when_process_running: Option<String>,
    pub zone_id_min: Option<u32>,
    pub min_size: Option<String>,
    pub file_count: Option<usize>,
    pub mime_prefix: Option<String>,
    pub action: RuleAction,
    pub target: Option<String>,
    #[serde(default)]
    pub candidates: Vec<String>,
}

/// Windows 默认扩展名接管对单条规则的可执行性判定：
/// 仅启用、显式限定扩展名、无任何附加条件（这些条件无法用单个扩展名默认程序表达）
/// 且动作参数完整（open 有合法目标、筛选/置顶有候选）的规则才会自动接管对应扩展名。
impl RoutingRule {
    /// 是否带有无法在扩展名级别表达的附加匹配条件。
    pub fn has_extra_file_conditions(&self) -> bool {
        !self.when_profile.is_empty()
            || !self.dir_paths.is_empty()
            || !self.has_ancestor.is_empty()
            || self.when_process_running.is_some()
            || self.zone_id_min.is_some()
            || self.min_size.is_some()
            || self.file_count.is_some()
            || self.mime_prefix.is_some()
    }

    /// 该规则是否应触发对应扩展名的系统默认程序接管。
    pub fn is_ext_auto_takeover_eligible(&self) -> bool {
        let has_extension = self.ext.iter().any(|e| {
            let e = e.trim().trim_start_matches('.');
            !e.is_empty() && !e.eq_ignore_ascii_case(crate::category::FOLDER_PSEUDO_EXT)
        });
        if !self.enabled || !has_extension || self.has_extra_file_conditions() {
            return false;
        }
        match self.action {
            RuleAction::Open => self
                .target
                .as_deref()
                .map(str::trim)
                .is_some_and(|t| !t.is_empty() && !t.starts_with("category:")),
            RuleAction::FilterPicker | RuleAction::PinPicker => {
                self.candidates.iter().any(|c| !c.trim().is_empty())
            }
            // 安全警告规则无需目标或候选也可独立生效
            RuleAction::BlockWarn => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UrlRule {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub host_glob: Vec<String>,
    #[serde(default)]
    pub strip_query_params: Vec<String>,
    #[serde(default)]
    pub action: RuleAction,
    pub target: Option<String>,
    #[serde(default)]
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomScanDir {
    pub path: PathBuf,
    #[serde(default = "default_scan_depth")]
    pub max_depth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralConfig {
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default)]
    pub motion: MotionMode,
    #[serde(default = "default_profile")]
    pub active_profile: String,
    #[serde(default)]
    pub memory_mode: MemoryMode,
    #[serde(default)]
    pub picker_layout: PickerLayout,
    #[serde(default)]
    pub window_position: WindowPosition,
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    #[serde(default = "default_true")]
    pub enable_quick_preview: bool,
    #[serde(default = "default_true")]
    pub autostart: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub auto_update: bool,
    #[serde(default)]
    pub incognito: bool,
    #[serde(default = "default_history_days")]
    pub history_days: u32,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Light,
            motion: MotionMode::default(),
            active_profile: default_profile(),
            memory_mode: MemoryMode::Fast,
            picker_layout: PickerLayout::List,
            window_position: WindowPosition::ScreenCenter,
            hotkey: default_hotkey(),
            enable_quick_preview: true,
            autostart: true,
            auto_check_updates: true,
            auto_update: false,
            incognito: false,
            history_days: default_history_days(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModifierConfig {
    /// 强制弹出完整选择器的修饰键组合（如 `Shift`、`Ctrl+Alt`）。
    #[serde(default = "default_force_picker")]
    pub force_picker: String,
    /// 以管理员身份（UAC）启动的修饰键组合（如 `Ctrl+Shift`）。
    #[serde(default = "default_elevate_uac")]
    pub elevate_uac: String,
}

impl Default for ModifierConfig {
    fn default() -> Self {
        Self {
            force_picker: default_force_picker(),
            elevate_uac: default_elevate_uac(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryConfig {
    #[serde(default = "default_true")]
    pub scan_start_menu: bool,
    #[serde(default = "default_true")]
    pub scan_registry: bool,
    #[serde(default = "default_true")]
    pub scan_scoop: bool,
    #[serde(default)]
    pub scan_path: bool,
    #[serde(default)]
    pub custom_dirs: Vec<CustomScanDir>,
    #[serde(default = "default_ignore_patterns")]
    pub ignore_patterns: Vec<String>,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            scan_start_menu: true,
            scan_registry: true,
            scan_scoop: true,
            scan_path: false,
            custom_dirs: Vec::new(),
            ignore_patterns: default_ignore_patterns(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PylaiosConfig {
    #[serde(default)]
    pub custom_categories: Vec<String>,
    #[serde(default)]
    pub general: GeneralConfig,
    #[serde(default)]
    pub modifiers: ModifierConfig,
    #[serde(default)]
    pub discovery: DiscoveryConfig,
    #[serde(default)]
    pub profiles: BTreeMap<String, LaunchProfile>,
    #[serde(default)]
    pub rules: Vec<RoutingRule>,
    #[serde(default)]
    pub url_rules: Vec<UrlRule>,
}

fn default_true() -> bool {
    true
}
fn default_scan_depth() -> usize {
    2
}
fn default_profile() -> String {
    "dev".to_string()
}
fn default_hotkey() -> String {
    "Alt+Shift+O".to_string()
}
fn default_history_days() -> u32 {
    30
}
fn default_force_picker() -> String {
    "Shift".to_string()
}
fn default_elevate_uac() -> String {
    "Ctrl+Shift".to_string()
}
pub fn default_ignore_patterns() -> Vec<String> {
    vec![
        r"(?i)^unins.*\.exe$".to_string(),
        r"(?i)^uninstall.*\.exe$".to_string(),
        r"(?i)update.*\.exe$".to_string(),
        r"(?i)crashpad.*\.exe$".to_string(),
        r"(?i)crashreporter.*\.exe$".to_string(),
        r"(?i)^elevate.*\.exe$".to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(ext: &[&str], action: RuleAction) -> RoutingRule {
        RoutingRule {
            name: "测试规则".into(),
            enabled: true,
            when_profile: vec![],
            ext: ext.iter().map(|s| (*s).to_string()).collect(),
            dir_paths: vec![],
            dir_recursive: true,
            has_ancestor: vec![],
            when_process_running: None,
            zone_id_min: None,
            min_size: None,
            file_count: None,
            mime_prefix: None,
            action,
            target: Some("app:demo".into()),
            candidates: vec!["app:one".into()],
        }
    }

    #[test]
    fn unconditional_rules_of_each_action_are_takeover_eligible() {
        let mut open = rule(&["d"], RuleAction::Open);
        assert!(open.is_ext_auto_takeover_eligible());

        let mut filter = rule(&["d"], RuleAction::FilterPicker);
        assert!(filter.is_ext_auto_takeover_eligible());

        let mut pin = rule(&["d"], RuleAction::PinPicker);
        assert!(pin.is_ext_auto_takeover_eligible());

        let mut block = rule(&["exe"], RuleAction::BlockWarn);
        block.target = None;
        block.candidates.clear();
        assert!(block.is_ext_auto_takeover_eligible());

        // 无扩展名、带附加条件或禁用时均不应接管
        assert!(!rule(&["", "folder"], RuleAction::Open).is_ext_auto_takeover_eligible());
        assert!(rule(&["", "txt"], RuleAction::Open).is_ext_auto_takeover_eligible());
        open.ext.clear();
        assert!(!open.is_ext_auto_takeover_eligible());
        let mut conditional = rule(&["d"], RuleAction::FilterPicker);
        conditional.min_size = Some("1MB".into());
        assert!(!conditional.is_ext_auto_takeover_eligible());
        filter.enabled = false;
        assert!(!filter.is_ext_auto_takeover_eligible());
        pin.candidates = vec!["  ".into()];
        assert!(!pin.is_ext_auto_takeover_eligible());
    }

    #[test]
    fn incomplete_open_rule_is_not_takeover_eligible() {
        let mut open = rule(&["md"], RuleAction::Open);
        open.target = None;
        assert!(!open.is_ext_auto_takeover_eligible());
        open.target = Some(" category:代码 ".into());
        assert!(!open.is_ext_auto_takeover_eligible());
        open.target = Some("app:ok".into());
        assert!(open.is_ext_auto_takeover_eligible());
    }
}
