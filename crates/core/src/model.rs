use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    #[serde(alias = "swiss_white", alias = "liquid_glass")]
    Light,
    Dark,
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
    pub updated_at: i64,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleAction {
    Open,
    FilterPicker,
    PinPicker,
    BlockWarn,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UrlRule {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub host_glob: Vec<String>,
    #[serde(default)]
    pub strip_query_params: Vec<String>,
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
    #[serde(default)]
    pub incognito: bool,
    #[serde(default = "default_history_days")]
    pub history_days: u32,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Light,
            active_profile: default_profile(),
            memory_mode: MemoryMode::Fast,
            picker_layout: PickerLayout::List,
            window_position: WindowPosition::ScreenCenter,
            hotkey: default_hotkey(),
            enable_quick_preview: true,
            autostart: true,
            incognito: false,
            history_days: default_history_days(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModifierConfig {
    #[serde(default = "default_force_picker")]
    pub force_picker: String,
    #[serde(default = "default_secondary_edit")]
    pub secondary_edit: String,
    #[serde(default = "default_elevate_uac")]
    pub elevate_uac: String,
}

impl Default for ModifierConfig {
    fn default() -> Self {
        Self {
            force_picker: default_force_picker(),
            secondary_edit: default_secondary_edit(),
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
    "Alt+O".to_string()
}
fn default_history_days() -> u32 {
    30
}
fn default_force_picker() -> String {
    "Shift".to_string()
}
fn default_secondary_edit() -> String {
    "Alt".to_string()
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
