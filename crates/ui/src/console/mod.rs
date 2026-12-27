mod app_editors;
mod apps_page;
mod categories;
mod history_page;
mod rule_editors;
mod rules_page;
mod settings_page;
mod sidebar;

use crate::build_monogram;
use crate::theme::{
    Palette, PylaiosAssets, apply_pylaios_theme, cached_icons_into_images, detect_system_dark_mode,
    ease_out_back, ease_out_cubic, format_unix_relative, load_brand_icon, lucide_icon,
    lucide_icon_hover, lucide_icon_spin, palette, pylaios_tooltip,
};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pylaios_core::PylaiosConfig;
use pylaios_core::category::{self, CategoryChange};
use pylaios_core::{
    AppEntry, AppSourceKind, CustomScanDir, DiscoveryConfig, LaunchProfile, ModifierConfig,
    MultiFileStrategy, PickerLayout, RoutingRule, RuleAction, ThemeMode, UrlRule, WindowPosition,
};
use pylaios_discovery::{CachedIcon, HistoryRow, TrustedDirConfig, fuzzy_search_apps};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

#[derive(Clone)]
struct ConsoleToast {
    seq: u64,
    ok: bool,
    msg: SharedString,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleTab {
    Rules,
    Apps,
    History,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RulesSubTab {
    Files,
    Urls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuleFilter {
    All,
    Enabled,
    Disabled,
    Guard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppFilter {
    All,
    Manual,
    WithProfiles,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppViewMode {
    List,
    Grid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryFilter {
    All,
    WithExt,
    NoExt,
}

/// 管理后台更新中心展示用的版本检查结果。
#[derive(Debug, Clone)]
pub struct UpdateCheckUiInfo {
    pub current_version: String,
    pub latest_version: String,
    pub tag_name: String,
    pub release_url: String,
    pub notes: String,
    pub asset_name: String,
    pub asset_url: String,
    pub checksums_url: Option<String>,
    pub has_update: bool,
}

/// 后台线程发回管理面板的事件。
pub enum ConsoleBgEvent {
    IconsLoaded {
        icons: HashMap<String, CachedIcon>,
        warnings: usize,
    },
    RescanFinished {
        apps: Vec<AppEntry>,
        icons: HashMap<String, CachedIcon>,
        history: Vec<HistoryRow>,
        message: String,
    },
    Banner {
        message: String,
        is_error: bool,
    },
    UpdateCheckFinished {
        silent: bool,
        result: Result<UpdateCheckUiInfo, String>,
    },
    UpdateApplyFinished {
        result: Result<(String, bool), String>,
    },
}

/// 管理后台启动所需的全部初始数据快照。
pub struct ConsoleInit {
    pub custom_categories: Vec<String>,
    pub apps: Vec<AppEntry>,
    pub rules: Vec<RoutingRule>,
    pub url_rules: Vec<UrlRule>,
    pub profiles: BTreeMap<String, LaunchProfile>,
    pub history: Vec<HistoryRow>,
    pub trusted_dirs: Vec<TrustedDirConfig>,
    pub discovery: DiscoveryConfig,
    pub modifiers: ModifierConfig,

    pub theme: ThemeMode,
    pub layout: PickerLayout,
    pub window_pos: WindowPosition,
    pub active_profile: String,
    pub hotkey: String,
    pub quick_preview: bool,
    pub autostart: bool,
    pub auto_check_updates: bool,
    pub auto_update: bool,
    pub current_version: String,
    pub incognito: bool,
    pub history_keep_days: u32,

    pub classic_menu_installed: bool,
    pub com_openwith_installed: bool,
    pub com_openwith_error: Option<String>,
}

/// 手动添加应用表单提交载荷。
pub struct NewAppInput {
    pub category: String,
    pub name: String,
    pub exec_path: String,
    pub default_args_raw: String,
    pub working_dir: String,
    pub aliases_csv: String,
}

/// 完整编辑应用表单提交载荷。
pub struct EditAppInput {
    pub category: String,
    pub app_id: String,
    pub name: String,
    pub exec_path: String,
    pub default_args_raw: String,
    pub working_dir: String,
    pub aliases_csv: String,
}

/// `update_app` 返回更新后的应用列表、新提取的图标与（可能随 ID 迁移改写过的）启动方案表。
pub type UpdateAppOutcome = (
    Vec<AppEntry>,
    HashMap<String, CachedIcon>,
    BTreeMap<String, LaunchProfile>,
);

/// 管理后台与后端（SQLite / TOML / Win32 注册表）之间的真实操作接口。
pub trait ConsoleActions: 'static {
    fn start_initial_icon_load(&mut self) -> Option<Receiver<ConsoleBgEvent>>;
    fn trigger_rescan(&mut self) -> Result<Receiver<ConsoleBgEvent>, String>;
    fn open_picker_now(&mut self) -> Result<(), String>;

    // 应用库 & 启动方案
    fn change_category(
        &mut self,
        change: CategoryChange,
    ) -> Result<(PylaiosConfig, Vec<AppEntry>), String>;
    fn set_app_hidden(&mut self, app_id: &str, hidden: bool) -> Result<(), String>;
    fn add_manual_app(
        &mut self,
        input: NewAppInput,
    ) -> Result<(Vec<AppEntry>, HashMap<String, CachedIcon>), String>;
    fn update_app(&mut self, input: EditAppInput) -> Result<UpdateAppOutcome, String>;
    fn delete_manual_app(&mut self, app_id: &str) -> Result<Vec<AppEntry>, String>;
    fn launch_app_directly(
        &mut self,
        app_id: &str,
        profile_key: Option<&str>,
    ) -> Result<(), String>;
    fn save_launch_profile(
        &mut self,
        key: String,
        profile: LaunchProfile,
    ) -> Result<BTreeMap<String, LaunchProfile>, String>;
    fn delete_launch_profile(
        &mut self,
        key: &str,
    ) -> Result<BTreeMap<String, LaunchProfile>, String>;

    // 文件路由规则
    fn add_rule(&mut self, rule: RoutingRule) -> Result<Vec<RoutingRule>, String>;
    fn update_rule(&mut self, index: usize, rule: RoutingRule) -> Result<Vec<RoutingRule>, String>;
    fn move_rule(&mut self, from: usize, to: usize) -> Result<Vec<RoutingRule>, String>;
    fn duplicate_rule(&mut self, index: usize) -> Result<Vec<RoutingRule>, String>;
    fn toggle_rule_enabled(
        &mut self,
        index: usize,
        enabled: bool,
    ) -> Result<Vec<RoutingRule>, String>;
    fn delete_rule(&mut self, index: usize) -> Result<Vec<RoutingRule>, String>;

    // 网址路由规则
    fn add_url_rule(&mut self, rule: UrlRule) -> Result<Vec<UrlRule>, String>;
    fn update_url_rule(&mut self, index: usize, rule: UrlRule) -> Result<Vec<UrlRule>, String>;
    fn toggle_url_rule_enabled(
        &mut self,
        index: usize,
        enabled: bool,
    ) -> Result<Vec<UrlRule>, String>;
    fn delete_url_rule(&mut self, index: usize) -> Result<Vec<UrlRule>, String>;

    // 历史记录
    fn reopen_history_item(&mut self, target_path: &str, app_id: &str) -> Result<(), String>;
    fn prune_history_now(&mut self) -> Result<(usize, Vec<HistoryRow>), String>;

    // 系统集成 & 信任目录
    fn trust_directory(&mut self, raw_dir: &str)
    -> Result<(Vec<TrustedDirConfig>, String), String>;
    fn revoke_trusted_dir(
        &mut self,
        raw_dir: &str,
    ) -> Result<(Vec<TrustedDirConfig>, String), String>;
    fn toggle_classic_menu(&mut self, install: bool) -> Result<bool, (bool, String)>;
    fn toggle_com_openwith(&mut self, enable: bool)
    -> Result<bool, (bool, Option<String>, String)>;
    fn open_default_apps_settings(&mut self) -> Result<(), String>;

    // 通用偏好、快捷键、修饰键与扫描配置
    fn select_theme(&mut self, mode: ThemeMode) -> Result<(), String>;
    fn select_layout(&mut self, layout: PickerLayout) -> Result<(), String>;
    fn select_window_pos(&mut self, pos: WindowPosition) -> Result<(), String>;
    /// 单次原子保存快捷键、活跃场景、历史保留天数与修饰键设置。
    fn save_shortcut_settings(
        &mut self,
        hotkey: &str,
        active_profile: &str,
        history_days: u32,
        modifiers: ModifierConfig,
    ) -> Result<(), String>;
    fn toggle_quick_preview(&mut self, enabled: bool) -> Result<(), String>;
    fn toggle_autostart(&mut self, enabled: bool) -> Result<bool, (bool, String)>;
    fn toggle_auto_check_updates(&mut self, enabled: bool) -> Result<(), String>;
    fn toggle_auto_update(&mut self, enabled: bool) -> Result<(), String>;
    fn toggle_incognito(&mut self, enabled: bool) -> Result<(), String>;
    fn update_discovery(&mut self, discovery: DiscoveryConfig) -> Result<(), String>;

    // 检查更新与自动更新
    fn check_for_updates(&mut self, silent: bool) -> Receiver<ConsoleBgEvent>;
    fn apply_update(&mut self, info: UpdateCheckUiInfo) -> Receiver<ConsoleBgEvent>;
}

// ---------------- 抽屉表单独立状态 ----------------

#[derive(Clone)]
struct RuleEditorDraft {
    editing_index: Option<usize>,
    enabled: bool,
    name: Entity<InputState>,
    exts: Entity<InputState>,
    dir_input: Entity<InputState>,
    dir_paths: Vec<String>,
    dir_recursive: bool,
    ancestors: Entity<InputState>,
    profiles: Entity<InputState>,
    min_size: Entity<InputState>,
    file_count: Entity<InputState>,
    proc_running: Entity<InputState>,
    mime_prefix: Entity<InputState>,
    zone_id_enabled: bool,
    targets: TargetDraft,
}

#[derive(Clone)]
struct TargetDraft {
    app_filter: Entity<InputState>,
    action: RuleAction,
    selected_target: Option<String>,
    selected_candidates: Vec<String>,
    page: usize,
}

#[derive(Clone)]
struct UrlRuleEditorDraft {
    editing_index: Option<usize>,
    enabled: bool,
    name: Entity<InputState>,
    host_glob: Entity<InputState>,
    strip_params: Entity<InputState>,
    targets: TargetDraft,
}

#[derive(Clone)]
struct CategoryDraft {
    input: Entity<InputState>,
    editing: Option<String>,
}

#[derive(Clone)]
struct AppAddDraft {
    category: Entity<InputState>,
    name: Entity<InputState>,
    exec_path: Entity<InputState>,
    default_args: Entity<InputState>,
    working_dir: Entity<InputState>,
    aliases: Entity<InputState>,
}

#[derive(Clone)]
struct AppEditDraft {
    category: Entity<InputState>,
    app_id: String,
    name: Entity<InputState>,
    exec_path: Entity<InputState>,
    default_args: Entity<InputState>,
    working_dir: Entity<InputState>,
    aliases: Entity<InputState>,
    // 新增 / 编辑启动方案子表单
    editing_profile_key: Option<String>,
    prof_label: Entity<InputState>,
    prof_args: Entity<InputState>,
    prof_cwd: Entity<InputState>,
    prof_elevate: bool,
    prof_multi_file: MultiFileStrategy,
}

struct ConsoleView<A: ConsoleActions> {
    actions: A,
    active_tab: ConsoleTab,
    rules_subtab: RulesSubTab,

    /// 与可执行文件/安装包一致的 Pylaios 真实品牌图标（加载失败时回退线性图标）。
    brand_icon: Option<Arc<RenderImage>>,
    apps: Vec<AppEntry>,
    icons: HashMap<String, Arc<RenderImage>>,
    rules: Vec<RoutingRule>,
    url_rules: Vec<UrlRule>,
    profiles: BTreeMap<String, LaunchProfile>,
    history: Vec<HistoryRow>,
    trusted_dirs: Vec<TrustedDirConfig>,
    discovery: DiscoveryConfig,
    modifiers: ModifierConfig,

    theme: ThemeMode,
    layout: PickerLayout,
    window_pos: WindowPosition,
    active_profile: String,
    hotkey: String,
    quick_preview: bool,
    autostart: bool,
    incognito: bool,
    history_keep_days: u32,
    classic_menu_installed: bool,
    com_openwith_installed: bool,
    com_openwith_error: Option<String>,
    scanning: bool,

    // 检查更新与自动更新状态
    current_version: String,
    auto_check_updates: bool,
    auto_update: bool,
    update_checking: bool,
    update_applying: bool,
    update_prompt_open: bool,
    update_info: Option<UpdateCheckUiInfo>,
    update_status_msg: Option<(bool, String)>,

    // 页面搜索与筛选
    rule_search_input: Entity<InputState>,
    rule_search: String,
    rule_filter: RuleFilter,

    app_search_input: Entity<InputState>,
    app_search: String,
    app_filter: AppFilter,
    custom_categories: Vec<String>,
    category_filter: Option<String>,
    category_draft: Option<CategoryDraft>,
    target_subscription: Option<Subscription>,
    app_view_mode: AppViewMode,

    history_search_input: Entity<InputState>,
    history_search: String,
    history_filter: HistoryFilter,

    // 设置页输入框
    hotkey_input: Entity<InputState>,
    profile_input: Entity<InputState>,
    history_days_input: Entity<InputState>,
    mod_force_input: Entity<InputState>,
    mod_elevate_input: Entity<InputState>,
    ignore_patterns_input: Entity<InputState>,

    // 当前打开的子页面草稿
    rule_draft: Option<RuleEditorDraft>,
    url_rule_draft: Option<UrlRuleEditorDraft>,
    app_add_draft: Option<AppAddDraft>,
    app_edit_draft: Option<AppEditDraft>,

    // 交互反馈与转场动画序列
    toast: Option<ConsoleToast>,
    toast_seq: u64,
    page_anim_seq: u64,
    list_anim_seq: u64,

    _subscriptions: Vec<Subscription>,
}

fn split_csv(raw: &str) -> Vec<String> {
    raw.split([',', '，', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn action_label(action: RuleAction) -> &'static str {
    action.label()
}

fn multi_file_label(mf: MultiFileStrategy) -> &'static str {
    mf.label()
}

fn shell_quote_args(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.contains(' ') {
                format!("\"{a}\"")
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl<A: ConsoleActions> ConsoleView<A> {
    fn new(init: ConsoleInit, mut actions: A, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let bg_rx = actions.start_initial_icon_load();

        let rule_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索规则名、扩展名、域名或目标应用…")
        });
        let app_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索应用名称、拼音、路径或别名…"));
        let history_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索文件路径、链接或打开应用…"));

        let hotkey_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 Alt+O")
                .default_value(init.hotkey.clone())
        });
        let profile_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 dev / work")
                .default_value(init.active_profile.clone())
        });
        let history_days_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("30")
                .default_value(init.history_keep_days.to_string())
        });
        let mod_force_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 Shift")
                .default_value(init.modifiers.force_picker.clone())
        });
        let mod_elevate_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 Ctrl+Shift")
                .default_value(init.modifiers.elevate_uac.clone())
        });
        let ignore_patterns_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 unins*.exe, *setup*.exe")
                .default_value(init.discovery.ignore_patterns.join(", "))
        });

        let sub1 = cx.subscribe_in(&rule_search_input, window, |this, state, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.rule_search = state.read(cx).value().to_string();
                cx.notify();
            }
        });
        let sub2 = cx.subscribe_in(&app_search_input, window, |this, state, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.app_search = state.read(cx).value().to_string();
                cx.notify();
            }
        });
        let sub3 = cx.subscribe_in(&history_search_input, window, |this, state, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.history_search = state.read(cx).value().to_string();
                cx.notify();
            }
        });

        let initial_tab = match std::env::var("PYLAIOS_INITIAL_TAB")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "rules" => ConsoleTab::Rules,
            "history" => ConsoleTab::History,
            "settings" => ConsoleTab::Settings,
            _ => ConsoleTab::Apps,
        };
        let initial_theme = match std::env::var("PYLAIOS_TEST_THEME")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "dark" => ThemeMode::Dark,
            "light" => ThemeMode::Light,
            "system" => ThemeMode::System,
            _ => init.theme,
        };

        let auto_check_rx = if init.auto_check_updates {
            Some(actions.check_for_updates(true))
        } else {
            None
        };

        let view = Self {
            actions,
            active_tab: initial_tab,
            rules_subtab: RulesSubTab::Files,
            brand_icon: load_brand_icon(),
            apps: init.apps,
            icons: HashMap::new(),
            rules: init.rules,
            url_rules: init.url_rules,
            profiles: init.profiles,
            history: init.history,
            trusted_dirs: init.trusted_dirs,
            discovery: init.discovery,
            modifiers: init.modifiers,
            theme: initial_theme,
            layout: init.layout,
            window_pos: init.window_pos,
            active_profile: init.active_profile,
            hotkey: init.hotkey,
            quick_preview: init.quick_preview,
            autostart: init.autostart,
            incognito: init.incognito,
            history_keep_days: init.history_keep_days,
            classic_menu_installed: init.classic_menu_installed,
            com_openwith_installed: init.com_openwith_installed,
            com_openwith_error: init.com_openwith_error,
            scanning: false,
            current_version: init.current_version,
            auto_check_updates: init.auto_check_updates,
            auto_update: init.auto_update,
            update_checking: auto_check_rx.is_some(),
            update_applying: false,
            update_prompt_open: false,
            update_info: None,
            update_status_msg: None,
            rule_search_input,
            rule_search: String::new(),
            rule_filter: RuleFilter::All,
            app_search_input,
            app_search: String::new(),
            app_filter: AppFilter::All,
            custom_categories: init.custom_categories,
            category_filter: None,
            category_draft: None,
            target_subscription: None,
            app_view_mode: AppViewMode::List,
            history_search_input,
            history_search: String::new(),
            history_filter: HistoryFilter::All,
            hotkey_input,
            profile_input,
            history_days_input,
            mod_force_input,
            mod_elevate_input,
            ignore_patterns_input,
            rule_draft: None,
            url_rule_draft: None,
            app_add_draft: None,
            app_edit_draft: None,
            toast: None,
            toast_seq: 0,
            page_anim_seq: 1,
            list_anim_seq: 1,
            _subscriptions: vec![sub1, sub2, sub3],
        };

        if let Some(rx) = bg_rx {
            Self::spawn_bg_receiver(rx, cx);
        }
        if let Some(rx) = auto_check_rx {
            Self::spawn_bg_receiver(rx, cx);
        }
        view
    }

    fn spawn_bg_receiver(rx: Receiver<ConsoleBgEvent>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let bg = cx
                .background_executor()
                .spawn(async move { rx.recv().ok() });
            if let Some(ev) = bg.await {
                let _ = this.update(cx, |view, cx| {
                    match ev {
                        ConsoleBgEvent::IconsLoaded { icons, .. } => {
                            view.icons.extend(cached_icons_into_images(icons));
                        }
                        ConsoleBgEvent::RescanFinished {
                            apps,
                            icons,
                            history,
                            ..
                        } => {
                            let cnt = apps.iter().filter(|a| !a.hidden).count();
                            view.apps = apps;
                            view.icons = cached_icons_into_images(icons);
                            view.history = history;
                            view.scanning = false;
                            view.push_toast(true, format!("扫描完成，共索引 {cnt} 个应用"), cx);
                        }
                        ConsoleBgEvent::Banner { message, is_error } => {
                            view.scanning = false;
                            view.push_toast(!is_error, message, cx);
                        }
                        ConsoleBgEvent::UpdateCheckFinished { silent, result } => {
                            view.update_checking = false;
                            match result {
                                Ok(info) => {
                                    if info.has_update {
                                        if silent && view.auto_update && !view.update_applying {
                                            view.update_applying = true;
                                            let msg = format!(
                                                "发现新版本 v{}，正在自动下载并更新…",
                                                info.latest_version
                                            );
                                            view.update_status_msg = Some((true, msg.clone()));
                                            view.push_toast(true, msg, cx);
                                            let rx = view.actions.apply_update(info.clone());
                                            Self::spawn_bg_receiver(rx, cx);
                                        } else {
                                            let msg = format!(
                                                "发现新版本 v{}（当前 v{}）",
                                                info.latest_version, info.current_version
                                            );
                                            view.update_status_msg = Some((true, msg.clone()));
                                            view.update_prompt_open = true;
                                            view.push_toast(true, msg, cx);
                                        }
                                    } else {
                                        let msg = format!(
                                            "当前已是最新版本 v{}",
                                            info.current_version
                                        );
                                        view.update_status_msg = Some((true, msg.clone()));
                                        if !silent {
                                            view.push_toast(true, msg, cx);
                                        }
                                    }
                                    view.update_info = Some(info);
                                }
                                Err(err) => {
                                    view.update_status_msg = Some((false, err.clone()));
                                    if !silent {
                                        view.push_toast(false, err, cx);
                                    }
                                }
                            }
                        }
                        ConsoleBgEvent::UpdateApplyFinished { result } => {
                            view.update_applying = false;
                            match result {
                                Ok((msg, should_exit)) => {
                                    view.update_status_msg = Some((true, msg.clone()));
                                    view.push_toast(true, msg, cx);
                                    if should_exit {
                                        cx.spawn(async move |_this, cx| {
                                            cx.background_executor()
                                                .timer(Duration::from_millis(900))
                                                .await;
                                            cx.update(|cx| cx.quit());
                                        })
                                        .detach();
                                    }
                                }
                                Err(err) => {
                                    view.update_status_msg = Some((false, err.clone()));
                                    view.push_toast(false, err, cx);
                                }
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn trigger_page_anim(&mut self) {
        self.page_anim_seq = self.page_anim_seq.wrapping_add(1);
    }

    pub(super) fn bump_page_anim(&mut self) {
        self.trigger_page_anim();
    }

    pub(super) fn bump_list_anim(&mut self) {
        self.list_anim_seq = self.list_anim_seq.wrapping_add(1);
    }

    fn push_toast(&mut self, ok: bool, msg: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast = Some(ConsoleToast {
            seq,
            ok,
            msg: msg.into(),
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2600))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.toast.as_ref().is_some_and(|t| t.seq == seq) {
                    view.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn notify_ok(
        &mut self,
        msg: impl Into<SharedString>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.push_toast(true, msg, cx);
    }

    fn notify_err(
        &mut self,
        msg: impl Into<SharedString>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.push_toast(false, msg, cx);
    }

    fn render_toast(&self, pal: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.toast.as_ref()?.clone();
        let (badge_bg, badge_fg, icon_name) = if toast.ok {
            (pal.success_bg, pal.success_text, LucideIcon::Check)
        } else {
            (pal.error_bg, pal.error_text, LucideIcon::CircleX)
        };
        Some(
            div()
                .id(("console-toast", toast.seq & 1))
                .absolute()
                .right(px(24.))
                .bottom(px(20.))
                .max_w(px(420.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(12.))
                .bg(pal.surface_bg)
                .border_1()
                .border_color(pal.border)
                .shadow_lg()
                .cursor_pointer()
                .hover(|s| s.border_color(pal.ink_muted))
                .active(|s| s.opacity(0.85))
                .flex()
                .items_center()
                .gap(px(10.))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toast = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .size(px(22.))
                        .rounded_full()
                        .bg(badge_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(lucide_icon(icon_name, 13.0, badge_fg)),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.ink_primary)
                        .child(toast.msg),
                )
                .with_animation(
                    ("toast-anim", toast.seq & 1),
                    Animation::new(Duration::from_millis(220))
                        .with_easing(ease_out_back)
                        .with_max_fps(60.0),
                    |el, delta| {
                        el.opacity(delta.clamp(0.0, 1.0))
                            .mb(px(-14.0 * (1.0 - delta)))
                    },
                )
                .into_any_element(),
        )
    }

    fn resolve_target_display(&self, raw: &str) -> (String, Option<Arc<RenderImage>>) {
        let trimmed = raw.trim();
        if let Some(path) = trimmed.strip_prefix("category:") {
            return (format!("[分类] {path}"), None);
        }
        if let Some(key) = trimmed.strip_prefix("profile:") {
            return match self.profiles.get(key) {
                Some(prof) => (
                    format!("[方案] {}", prof.label),
                    self.icons.get(&prof.app_id).cloned(),
                ),
                None => (format!("[方案] {key}"), None),
            };
        }
        if let Some(app) = self
            .apps
            .iter()
            .find(|a| a.matches_id(trimmed))
            .or_else(|| self.apps.iter().find(|a| a.matches_name(trimmed)))
        {
            return (app.name.clone(), self.icons.get(&app.id).cloned());
        }
        (trimmed.to_string(), None)
    }

    /// 渲染 Pylaios 品牌徽标：优先使用内嵌真实软件图标，加载失败时退回默认 Wand 线性图标。
    pub(super) fn render_brand_icon_badge(
        &self,
        size: f32,
        fallback_glyph_px: f32,
        pal: Palette,
    ) -> AnyElement {
        let radius = (size * 0.30).min(10.0);
        if let Some(icon) = self.brand_icon.clone() {
            div()
                .size(px(size))
                .rounded(px(radius))
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(img(icon).size(px(size)).rounded(px(radius)))
                .into_any_element()
        } else {
            div()
                .size(px(size))
                .rounded(px(radius))
                .bg(pal.primary_bg)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(lucide_icon(
                    LucideIcon::Wand,
                    fallback_glyph_px,
                    pal.primary_fg,
                ))
                .into_any_element()
        }
    }

    fn render_app_icon_box(&self, app_id: &str, name: &str, size: f32, pal: Palette) -> AnyElement {
        if let Some(icon) = self.icons.get(app_id) {
            div()
                .size(px(size))
                .rounded(px(10.))
                .bg(pal.surface_bg)
                .border_1()
                .border_color(pal.border_subtle)
                .shadow_xs()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .flex_shrink_0()
                .child(img(icon.clone()).size(px(size - 8.)).rounded(px(5.)))
                .into_any_element()
        } else {
            div()
                .size(px(size))
                .rounded(px(10.))
                .bg(pal.subtle_bg)
                .border_1()
                .border_color(pal.border)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.ink_primary)
                .child(build_monogram(name))
                .into_any_element()
        }
    }

    pub(super) fn has_active_subpage(&self) -> bool {
        self.category_draft.is_some()
            || self.rule_draft.is_some()
            || self.url_rule_draft.is_some()
            || self.app_add_draft.is_some()
            || self.app_edit_draft.is_some()
    }

    pub(super) fn close_active_drawer(&mut self, cx: &mut Context<Self>) {
        let had = self.has_active_subpage();
        self.category_draft = None;
        self.target_subscription = None;
        self.rule_draft = None;
        self.url_rule_draft = None;
        self.app_add_draft = None;
        self.app_edit_draft = None;
        if had {
            self.trigger_page_anim();
        }
        cx.notify();
    }

    /// 在右侧主内容区域渲染当前打开的独立子页面（编辑应用 / 添加应用 / 文件规则 / 网址规则）。
    fn render_active_subpage(&self, pal: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = cx.entity().clone();
        let (back_label, title, subtitle, body, actions): (
            &'static str,
            String,
            &'static str,
            AnyElement,
            AnyElement,
        ) = if let Some(draft) = self.category_draft.as_ref() {
            ("返回应用库", "管理分类".into(), "输入主分类或主分类/子分支，内置主分类不可删除或重命名。",
             self.render_category_manager(draft, pal, cx),
             Button::new("save-category").primary().label(if draft.editing.is_some() { "保存重命名" } else { "新建分类" })
                .on_click(cx.listener(|this, _, window, cx| this.commit_category(false, window, cx))).into_any_element())
        } else if let Some(draft) = self.app_edit_draft.as_ref() {
            let app_opt = self.apps.iter().find(|a| a.id == draft.app_id);
            let title = app_opt
                .map(|a| format!("编辑应用 · {}", a.name))
                .unwrap_or_else(|| "编辑应用".to_string());
            let is_manual = app_opt.is_some_and(|a| a.source == AppSourceKind::Manual);
            let id_del = draft.app_id.clone();
            let id_launch = draft.app_id.clone();
            let body = self.render_edit_app_body(view.clone(), cx);
            let actions = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_shrink_0()
                .when(is_manual, |el| {
                    el.child(
                        Button::new("edit-app-del")
                            .danger()
                            .label("删除应用")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                match this.actions.delete_manual_app(&id_del) {
                                    Ok(apps) => {
                                        this.apps = apps;
                                        this.close_active_drawer(cx);
                                        this.notify_ok("已删除手动应用", window, cx);
                                    }
                                    Err(err) => this.notify_err(err, window, cx),
                                }
                            })),
                    )
                })
                .child(
                    Button::new("edit-app-run")
                        .label("立即启动")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Err(err) = this.actions.launch_app_directly(&id_launch, None) {
                                this.notify_err(err, window, cx);
                            }
                        })),
                )
                .child(
                    Button::new("edit-app-cancel")
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_active_drawer(cx);
                        })),
                )
                .child(
                    Button::new("edit-app-save")
                        .primary()
                        .label("保存修改")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.commit_edit_app(window, cx);
                        })),
                )
                .into_any_element();
            (
                "返回应用库",
                title,
                "修改应用基础属性、启动参数、搜索别名与多启动方案",
                body,
                actions,
            )
        } else if self.app_add_draft.is_some() {
            let body = self.render_add_app_body(cx);
            let actions = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_shrink_0()
                .child(
                    Button::new("add-app-cancel")
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_active_drawer(cx);
                        })),
                )
                .child(
                    Button::new("add-app-submit")
                        .primary()
                        .label("添加到应用库")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.commit_add_app(window, cx);
                        })),
                )
                .into_any_element();
            (
                "返回应用库",
                "添加应用到应用库".to_string(),
                "手动登记本地可执行程序，支持自定义启动参数与搜索别名",
                body,
                actions,
            )
        } else if let Some(draft) = self.rule_draft.as_ref() {
            let title = if draft.editing_index.is_some() {
                "编辑文件路由规则"
            } else {
                "新建文件路由规则"
            }
            .to_string();
            let body = self.render_rule_editor_body(view.clone(), cx);
            let actions = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_shrink_0()
                .child(
                    Button::new("rule-cancel")
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_active_drawer(cx);
                        })),
                )
                .child(
                    Button::new("rule-save")
                        .primary()
                        .label("保存规则")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.commit_rule_draft(window, cx);
                        })),
                )
                .into_any_element();
            (
                "返回路由规则",
                title,
                "按文件扩展名、路径或目录条件自动分流到指定应用",
                body,
                actions,
            )
        } else {
            let draft = self.url_rule_draft.as_ref()?;
            let title = if draft.editing_index.is_some() {
                "编辑网址路由规则"
            } else {
                "新建网址路由规则"
            }
            .to_string();
            let body = self.render_url_rule_editor_body(view, cx);
            let actions = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_shrink_0()
                .child(
                    Button::new("url-cancel")
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_active_drawer(cx);
                        })),
                )
                .child(
                    Button::new("url-save")
                        .primary()
                        .label("保存网址规则")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.commit_url_rule_draft(window, cx);
                        })),
                )
                .into_any_element();
            (
                "返回路由规则",
                title,
                "按域名与路径分流不同浏览器，并支持剥离追踪参数",
                body,
                actions,
            )
        };

        Some(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(pal.page_bg)
                .flex()
                .flex_col()
                // 固定顶部返回栏与操作栏
                .child(
                    div()
                        .px(px(32.))
                        .pt(px(18.))
                        .pb(px(16.))
                        .border_b_1()
                        .border_color(pal.border_subtle)
                        .bg(pal.page_bg)
                        .flex_shrink_0()
                        .child(
                            div()
                                .w_full()
                                .max_w(px(760.))
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .child(
                                    div().flex().items_center().child(
                                        div()
                                            .id("subpage-back-btn")
                                            .group("subpage-back-grp")
                                            .px(px(8.))
                                            .py(px(4.))
                                            .ml(px(-8.))
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .hover(|s| s.bg(pal.hover_bg))
                                            .active(|s| s.bg(pal.subtle_bg).opacity(0.8))
                                            .tooltip(|window, cx| {
                                                pylaios_tooltip("返回列表（Esc）", window, cx)
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.close_active_drawer(cx);
                                            }))
                                            .child(lucide_icon_hover(
                                                LucideIcon::ArrowLeft,
                                                14.0,
                                                pal.ink_muted,
                                                "subpage-back-grp",
                                                pal.ink_primary,
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(pal.ink_secondary)
                                                    .child(back_label),
                                            ),
                                    ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(16.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(3.))
                                                .child(
                                                    div()
                                                        .text_size(px(20.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(pal.ink_primary)
                                                        .truncate()
                                                        .child(title),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .text_color(pal.ink_muted)
                                                        .truncate()
                                                        .child(subtitle),
                                                ),
                                        )
                                        .child(actions),
                                ),
                        ),
                )
                // 独立滚动表单内容区
                .child(
                    div()
                        .id("subpage-body-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .px(px(32.))
                        .py(px(20.))
                        .child(div().w_full().max_w(px(760.)).pb(px(28.)).child(body)),
                )
                .into_any_element(),
        )
    }

    // ---------------- 打开抽屉：文件路由规则编辑器 ----------------
}

impl<A: ConsoleActions> Render for ConsoleView<A> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = palette(self.theme);
        let is_maximized = window.is_maximized();

        div()
            .relative()
            .size_full()
            .bg(pal.page_bg)
            .text_color(pal.ink_primary)
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    if this.update_prompt_open && !this.update_applying {
                        this.update_prompt_open = false;
                        cx.notify();
                    } else if this.has_active_subpage() {
                        this.close_active_drawer(cx);
                    }
                }
            }))
            // 完全自定义 44px 一体化顶栏（支持拖拽、双击最大化、Windows 11 原生贴靠菜单与红底悬停关闭按钮）
            .child(
                div()
                    .h(px(44.))
                    .w_full()
                    .pl(px(16.))
                    .pr(px(0.))
                    .bg(pal.page_bg)
                    .border_b_1()
                    .border_color(pal.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .child(
                        // 左侧可拖拽区域：品牌徽标 + 标题 + 副标题
                        div()
                            .id("console-titlebar-drag")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .window_control_area(WindowControlArea::Drag)
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .on_mouse_down(MouseButton::Left, |ev, window, _| {
                                if ev.click_count == 2 {
                                    window.zoom_window();
                                } else {
                                    window.start_window_move();
                                }
                            })
                            .child(self.render_brand_icon_badge(20.0, 11.5, pal))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.ink_primary)
                                    .child("Pylaios"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.ink_muted)
                                    .truncate()
                                    .child("· 现代应用选择器与本地意图路由器"),
                            ),
                    )
                    // 右侧：快捷操作 + 竖分隔线 + 自定义窗口控制按钮（- □ ×）
                    .child(
                        div()
                            .h_full()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id("titlebar-open-picker")
                                    .mr(px(12.))
                                    .px(px(10.))
                                    .py(px(4.))
                                    .rounded(px(8.))
                                    .bg(pal.surface_bg)
                                    .border_1()
                                    .border_color(pal.border)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pal.hover_bg))
                                    .active(|s| s.bg(pal.subtle_bg).opacity(0.85))
                                    .tooltip(|window, cx| {
                                        pylaios_tooltip("以当前样式立即唤起选择器窗口", window, cx)
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Err(err) = this.actions.open_picker_now() {
                                            this.notify_err(err, window, cx);
                                        }
                                    }))
                                    .child(lucide_icon(LucideIcon::Compass, 13.0, pal.ink_muted))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.ink_secondary)
                                            .child("预览选择器"),
                                    ),
                            )
                            .child(div().h(px(16.)).w(px(1.)).bg(pal.border).mr(px(4.)))
                            // 最小化
                            .child(
                                div()
                                    .id("win-ctrl-min")
                                    .group("win-ctrl-min-grp")
                                    .w(px(44.))
                                    .h_full()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(pal.hover_bg))
                                    .tooltip(|window, cx| pylaios_tooltip("最小化", window, cx))
                                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, window, cx| {
                                        cx.stop_propagation();
                                        window.minimize_window();
                                    })
                                    .child(lucide_icon_hover(
                                        LucideIcon::Minus,
                                        14.0,
                                        pal.ink_secondary,
                                        "win-ctrl-min-grp",
                                        pal.ink_primary,
                                    )),
                            )
                            // 最大化 / 向下还原
                            .child(
                                div()
                                    .id("win-ctrl-max")
                                    .group("win-ctrl-max-grp")
                                    .w(px(44.))
                                    .h_full()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(pal.hover_bg))
                                    .tooltip(move |window, cx| {
                                        pylaios_tooltip(
                                            if is_maximized {
                                                "向下还原"
                                            } else {
                                                "最大化"
                                            },
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, window, cx| {
                                        cx.stop_propagation();
                                        window.zoom_window();
                                    })
                                    .child(lucide_icon_hover(
                                        if is_maximized {
                                            LucideIcon::Copy
                                        } else {
                                            LucideIcon::Square
                                        },
                                        11.5,
                                        pal.ink_secondary,
                                        "win-ctrl-max-grp",
                                        pal.ink_primary,
                                    )),
                            )
                            // 关闭（Windows 11 悬停红底 #E81123）
                            .child(
                                div()
                                    .id("win-ctrl-close")
                                    .group("win-ctrl-close-grp")
                                    .w(px(44.))
                                    .h_full()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(rgb(0xE81123)))
                                    .tooltip(|window, cx| pylaios_tooltip("关闭窗口", window, cx))
                                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, window, cx| {
                                        cx.stop_propagation();
                                        window.remove_window();
                                    })
                                    .child(lucide_icon_hover(
                                        LucideIcon::X,
                                        15.0,
                                        pal.ink_secondary,
                                        "win-ctrl-close-grp",
                                        rgb(0xFFFFFF).into(),
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .child(self.render_sidebar(pal, cx))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex_col()
                            .min_w_0()
                            .h_full()
                            .bg(pal.page_bg)
                            .flex()
                            .child(if let Some(subpage) = self.render_active_subpage(pal, cx) {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .flex()
                                    .child(subpage)
                                    .with_animation(
                                        ("subpage-enter", self.page_anim_seq & 1),
                                        Animation::new(Duration::from_millis(240))
                                            .with_easing(ease_out_cubic)
                                            .with_max_fps(60.0),
                                        |el, t| el.opacity(t),
                                    )
                                    .into_any_element()
                            } else {
                                let page = match self.active_tab {
                                    ConsoleTab::Apps => self.render_apps_page(pal, cx),
                                    ConsoleTab::Rules => self.render_rules_page(pal, cx),
                                    ConsoleTab::History => self.render_history_page(pal, cx),
                                    ConsoleTab::Settings => self.render_settings_page(pal, cx),
                                };
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .min_h_0()
                                    .w_full()
                                    .child(page)
                                    .with_animation(
                                        ("page-enter", self.page_anim_seq & 1),
                                        Animation::new(Duration::from_millis(220))
                                            .with_easing(ease_out_cubic)
                                            .with_max_fps(60.0),
                                        |el, t| el.opacity(t),
                                    )
                                    .into_any_element()
                            })
                            .when_some(self.render_toast(pal, cx), |el, toast| el.child(toast)),
                    ),
            )
            .when_some(
                self.render_update_prompt_modal(pal, cx),
                |el, modal| el.child(modal),
            )
    }
}

/// 按实际主题（支持 `PYLAIOS_TEST_THEME` 覆盖）创建并展示管理后台主窗口。
fn open_console_window<A: ConsoleActions>(init: ConsoleInit, actions: A, cx: &mut gpui_kit::App) {
    let theme = match std::env::var("PYLAIOS_TEST_THEME")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "dark" => ThemeMode::Dark,
        "light" => ThemeMode::Light,
        "system" => ThemeMode::System,
        _ => init.theme,
    };
    apply_pylaios_theme(theme, cx);

    let bounds = Bounds::centered(None, size(px(1120.), px(720.)), cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Pylaios".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_min_size: Some(size(px(900.), px(600.))),
        ..Default::default()
    };

    let pair = (init, actions);
    gpui_kit::open_window(opts, cx, move |window, cx| {
        let (init, actions) = pair;
        cx.new(|cx| ConsoleView::new(init, actions, window, cx))
    })
    .detach_and_log_err(cx);
}

/// 启动 GPUI 管理后台窗口。
pub fn run_console_window<A: ConsoleActions>(init: ConsoleInit, actions: A) -> Result<(), String> {
    gpui_kit::application()
        .with_assets(PylaiosAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
            open_console_window(init, actions, cx);
        });
    Ok(())
}

/// 启动管理后台窗口，并在 GPUI 平台初始化期间后台并行读取配置、数据库与系统关联状态。
pub fn run_console_window_deferred<A, F>(loader: F) -> Result<(), String>
where
    A: ConsoleActions + Send + 'static,
    F: FnOnce() -> Result<(ConsoleInit, A), String> + Send + 'static,
{
    let payload = std::thread::spawn(loader);
    let error_slot: std::sync::Arc<std::sync::Mutex<Option<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let error_writer = std::sync::Arc::clone(&error_slot);

    gpui_kit::application()
        .with_assets(PylaiosAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
            match payload.join() {
                Ok(Ok((init, actions))) => open_console_window(init, actions, cx),
                Ok(Err(err)) => {
                    if let Ok(mut slot) = error_writer.lock() {
                        *slot = Some(err);
                    }
                    cx.quit();
                }
                Err(_) => {
                    if let Ok(mut slot) = error_writer.lock() {
                        *slot = Some("准备管理后台初始数据时后台线程异常退出".to_string());
                    }
                    cx.quit();
                }
            }
        });

    match error_slot.lock() {
        Ok(slot) => slot.clone().map_or(Ok(()), Err),
        Err(_) => Err("读取管理后台启动错误状态失败".to_string()),
    }
}
