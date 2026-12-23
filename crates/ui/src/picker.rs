use crate::build_monogram;
use crate::peek::FilePeekInfo;
use crate::theme::{
    Palette, PylaiosAssets, apply_pylaios_theme, cached_icons_into_images, ease_out_cubic,
    lucide_icon, lucide_icon_hover, palette, pylaios_tooltip,
};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pylaios_core::{AppEntry, PickerLayout, ThemeMode};
use pylaios_discovery::{CachedIcon, fuzzy_search_apps};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(500);

/// 后台异步加载应用图标后投递给选择器窗口的事件。
pub enum PickerBgEvent {
    IconsLoaded {
        icons: HashMap<String, CachedIcon>,
        warnings: usize,
    },
    Error(String),
}

/// 选择器窗口启动所需的初始数据。
pub struct PickerInit {
    pub target_title: String,
    pub target_subtitle: String,
    pub target_ext: Option<String>,
    pub target_count: usize,
    pub apps: Vec<AppEntry>,
    pub initial_icons: HashMap<String, CachedIcon>,
    pub theme: ThemeMode,
    pub layout: PickerLayout,
    pub elevate: bool,
    pub enable_quick_preview: bool,
    pub rule_banner: Option<String>,
    pub file_peek: Option<FilePeekInfo>,
    /// L1：路由规则显式置顶/筛选的候选 ID 或名称
    pub pinned_candidates: Vec<String>,
    /// L1：当前扩展名 + 目录指纹的历史 Frecency 分数
    pub history_scores: HashMap<String, f64>,
    /// L2：Windows 原生 `SHAssocEnumHandlers(ASSOC_FILTER_RECOMMENDED)` 推荐路径（规范化小写）
    pub win_recommended_paths: Vec<String>,
    /// L2：Windows 原生推荐 UI 显示名（小写）
    pub win_recommended_names: Vec<String>,
    /// L2：`HKCR\.ext\PerceivedType` 感知大类
    pub win_perceived_type: Option<String>,
}

/// 选择器与守护进程之间的业务动作接口。
pub trait PickerActions: 'static {
    fn start_icon_loader(&mut self) -> Option<Receiver<PickerBgEvent>>;
    fn launch_app(&mut self, app_id: &str, elevate: bool) -> Result<(), String>;
    fn save_ext_rule(&mut self, ext: &str, app_id: &str) -> Result<(), String>;
    fn set_theme(&mut self, theme: ThemeMode) -> Result<(), String>;
    fn set_layout(&mut self, layout: PickerLayout) -> Result<(), String>;
    fn open_native_openwith(&mut self) -> Result<(), String>;
    fn open_console(&mut self) -> Result<(), String>;
}

#[derive(Clone)]
struct PickerVisibleSet {
    apps: Vec<AppEntry>,
    rec_count: usize,
    other_count: usize,
    rec_ids: HashSet<String>,
    is_searching: bool,
}

struct PickerView<A: PickerActions> {
    actions: A,
    target_title: String,
    target_subtitle: String,
    target_ext: Option<String>,
    target_count: usize,
    apps: Vec<AppEntry>,
    icons: HashMap<String, Arc<RenderImage>>,
    theme: ThemeMode,
    layout: PickerLayout,
    elevate: bool,
    remember_for_ext: bool,
    show_all_apps: bool,
    rule_banner: Option<String>,
    file_peek: Option<FilePeekInfo>,
    pinned_candidates: Vec<String>,
    history_scores: HashMap<String, f64>,
    win_recommended_paths: Vec<String>,
    win_recommended_names: Vec<String>,
    win_perceived_type: Option<String>,

    search_input: Entity<InputState>,
    search_query: String,
    selected_idx: usize,
    hovered_idx: Option<usize>,
    last_click: Option<(String, Instant)>,
    error_banner: Option<String>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
    visible_cache: Option<Arc<PickerVisibleSet>>,
}

fn file_icon_for_ext(ext: Option<&str>) -> LucideIcon {
    match ext
        .unwrap_or("")
        .trim_start_matches('.')
        .to_ascii_lowercase()
        .as_str()
    {
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "c" | "cpp" | "h" | "java" | "toml"
        | "json" | "yaml" | "yml" | "css" | "html" | "vue" | "sql" | "sh" | "ps1" => {
            LucideIcon::FileCode
        }
        "mp4" | "mkv" | "webm" | "avi" | "mov" => LucideIcon::Film,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" => LucideIcon::FileArchive,
        "" => LucideIcon::FolderOpen,
        _ => LucideIcon::FileText,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileCategory {
    Web,
    CodeOrText,
    Image,
    Video,
    Audio,
    Archive,
    Document,
    BinaryDebug,
    Directory,
    Unknown,
}

fn normalize_path_cmp(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim().strip_prefix(r"\\?\").unwrap_or(raw.trim());
    trimmed.replace('/', "\\").to_ascii_lowercase()
}

fn is_browser_app(app: &AppEntry) -> bool {
    let exe_stem = app
        .exec_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let name_lower = app.name.to_ascii_lowercase();
    matches!(
        exe_stem.as_str(),
        "chrome"
            | "msedge"
            | "firefox"
            | "brave"
            | "opera"
            | "vivaldi"
            | "arc"
            | "zen"
            | "iexplore"
    ) || name_lower.contains("chrome")
        || name_lower.contains("microsoft edge")
        || name_lower.contains("firefox")
}

fn classify_file_category(
    ext: &str,
    perceived_type: Option<&str>,
    file_peek: Option<&FilePeekInfo>,
) -> FileCategory {
    if let Some(peek) = file_peek
        && peek.kind_badge.contains("文件夹")
    {
        return FileCategory::Directory;
    }

    match ext {
        "html" | "htm" | "mhtml" | "xhtml" | "url" | "webloc" | "svg" => FileCategory::Web,
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go" | "c" | "cpp" | "cc"
        | "cxx" | "h" | "hpp" | "cs" | "java" | "kt" | "swift" | "rb" | "php" | "lua" | "zig"
        | "toml" | "json" | "jsonc" | "yaml" | "yml" | "xml" | "css" | "scss" | "less" | "vue"
        | "svelte" | "sql" | "sh" | "bash" | "zsh" | "ps1" | "bat" | "cmd" | "md" | "mdx"
        | "txt" | "log" | "csv" | "tsv" | "ini" | "cfg" | "conf" | "env" | "gitignore"
        | "dockerfile" | "makefile" | "lock" => FileCategory::CodeOrText,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "psd" | "tif" | "tiff"
        | "avif" | "heic" | "raw" => FileCategory::Image,
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "wmv" | "flv" | "m4v" => FileCategory::Video,
        "mp3" | "flac" | "wav" | "ogg" | "aac" | "m4a" | "wma" | "opus" => FileCategory::Audio,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" | "iso" | "cab" => {
            FileCategory::Archive
        }
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "wps" | "odt" | "epub" => {
            FileCategory::Document
        }
        "pdb" | "exe" | "dll" | "sys" | "so" | "dylib" | "bin" | "dat" | "o" | "obj" | "lib"
        | "a" | "wasm" | "class" | "pyc" | "dmp" => FileCategory::BinaryDebug,
        _ => {
            if let Some(pt) = perceived_type {
                match pt {
                    "text" => return FileCategory::CodeOrText,
                    "image" => return FileCategory::Image,
                    "video" => return FileCategory::Video,
                    "audio" => return FileCategory::Audio,
                    "compressed" => return FileCategory::Archive,
                    "document" => return FileCategory::Document,
                    _ => {}
                }
            }
            if let Some(peek) = file_peek {
                let badge = peek.kind_badge.as_str();
                if badge.contains("纯文本") || badge.contains("文本") || badge.contains("UTF-8")
                {
                    return FileCategory::CodeOrText;
                }
                if badge.contains("二进制") {
                    return FileCategory::BinaryDebug;
                }
            }
            FileCategory::Unknown
        }
    }
}

fn category_keywords(cat: FileCategory) -> &'static [&'static str] {
    match cat {
        FileCategory::Web => &[
            "chrome", "msedge", "edge", "firefox", "brave", "code", "cursor",
        ],
        FileCategory::CodeOrText => &[
            "cursor",
            "code",
            "vscode",
            "zed",
            "notepad++",
            "notepad",
            "sublime",
            "idea",
            "rustrover",
            "webstorm",
            "pycharm",
            "goland",
            "clion",
            "trae",
            "windsurf",
            "kiro",
            "fleet",
            "obsidian",
            "typora",
            "nvim",
            "vim",
        ],
        FileCategory::Image => &[
            "photoshop",
            "figma",
            "gimp",
            "paint",
            "photos",
            "imageglass",
            "irfanview",
            "honeyview",
            "xnview",
            "affinity",
        ],
        FileCategory::Video => &["potplayer", "vlc", "mpv", "mpc", "iina", "media player"],
        FileCategory::Audio => &[
            "foobar",
            "potplayer",
            "vlc",
            "mpv",
            "aimp",
            "musicbee",
            "media",
        ],
        FileCategory::Archive => &["7-zip", "7zfm", "winrar", "bandizip", "peazip", "nanazip"],
        FileCategory::Document => &[
            "acrobat",
            "foxit",
            "sumatrapdf",
            "wps",
            "winword",
            "word",
            "excel",
            "powerpnt",
            "msedge",
            "edge",
            "chrome",
        ],
        FileCategory::BinaryDebug => &[
            "devenv",
            "visual studio",
            "hxd",
            "010editor",
            "imhex",
            "ida",
            "ghidra",
            "x64dbg",
            "dnspy",
            "windbg",
            "notepad++",
            "code",
            "cursor",
        ],
        FileCategory::Directory => &[
            "code",
            "cursor",
            "zed",
            "windowsterminal",
            "wt",
            "explorer",
            "git-bash",
            "idea",
            "rustrover",
        ],
        FileCategory::Unknown => &[],
    }
}

struct RecommendContext<'a> {
    target_ext: Option<&'a str>,
    file_peek: Option<&'a FilePeekInfo>,
    pinned_candidates: &'a [String],
    history_scores: &'a HashMap<String, f64>,
    win_recommended_paths: &'a [String],
    win_recommended_names: &'a [String],
    win_perceived_type: Option<&'a str>,
}

/// 4 层混合推荐评分（L1 用户规则/历史 > L2 Windows 原生 SHAssocEnumHandlers > L3 内容嗅探+大类兜底 > L4 严格门槛）。
fn score_and_partition_apps(
    apps: &[AppEntry],
    ctx: &RecommendContext<'_>,
) -> (Vec<AppEntry>, Vec<AppEntry>) {
    const RECOMMEND_THRESHOLD: f64 = 60.0;
    const MAX_RECOMMENDED: usize = 6;

    let enabled: Vec<AppEntry> = apps.iter().filter(|a| !a.hidden).cloned().collect();
    if enabled.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let ext_lower = ctx
        .target_ext
        .unwrap_or("")
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let category = classify_file_category(&ext_lower, ctx.win_perceived_type, ctx.file_peek);
    let allow_browser_rec = matches!(
        category,
        FileCategory::Web | FileCategory::Document | FileCategory::Image
    );
    let cat_kws = category_keywords(category);

    let mut scored: Vec<(f64, usize, AppEntry)> = Vec::with_capacity(enabled.len());

    for (orig_idx, app) in enabled.into_iter().enumerate() {
        let mut score = 0.0_f64;
        let browser = is_browser_app(&app);
        let norm_path = normalize_path_cmp(&app.exec_path);
        let name_lower = app.name.to_ascii_lowercase();
        let id_lower = app.id.to_ascii_lowercase();

        // L1a：路由规则显式置顶/筛选命中（最高优先级）
        if ctx.pinned_candidates.iter().any(|cand| {
            let c = cand.trim().to_ascii_lowercase();
            let stripped = c.strip_prefix("app:").unwrap_or(&c);
            id_lower == c || id_lower == stripped || name_lower == c
        }) {
            score += 1000.0;
        }

        // L1b：同扩展名 / 同目录历史 Frecency（用户实际习惯）
        let hist = ctx
            .history_scores
            .get(&app.id)
            .copied()
            .or_else(|| {
                app.id
                    .strip_prefix("app:")
                    .and_then(|s| ctx.history_scores.get(s).copied())
            })
            .unwrap_or(0.0);
        if hist > 0.0 {
            score += 140.0 + (hist * 40.0).min(360.0);
        }

        // L2：Windows 原生 SHAssocEnumHandlers(ASSOC_FILTER_RECOMMENDED)
        if !browser || allow_browser_rec {
            if let Some(pos) = ctx
                .win_recommended_paths
                .iter()
                .position(|p| p == &norm_path)
            {
                score += 240.0 - (pos.min(20) as f64) * 4.0;
            } else if let Some(pos) = ctx.win_recommended_names.iter().position(|n| {
                n == &name_lower || app.aliases.iter().any(|a| a.eq_ignore_ascii_case(n))
            }) {
                score += 210.0 - (pos.min(20) as f64) * 4.0;
            }
        }

        // L3：内容嗅探 + 极简大类语义兜底（支持绿色软件 / 未注册工具）
        if !cat_kws.is_empty() && (!browser || allow_browser_rec) {
            let exe_stem = app
                .exec_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let hay = format!(
                "{} {} {}",
                name_lower,
                exe_stem,
                app.aliases.join(" ").to_ascii_lowercase()
            );
            if let Some(kw_pos) = cat_kws
                .iter()
                .position(|kw| exe_stem == *kw || name_lower == *kw || hay.contains(kw))
            {
                score += 95.0 - (kw_pos.min(20) as f64) * 1.5;
            }
        }

        scored.push((score, orig_idx, app));
    }

    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });

    // L4：严格推荐门槛——只有真正命中 L1–L3 之一才进入推荐区，绝不硬凑无关应用
    let mut recommended = Vec::new();
    let mut others = Vec::new();
    for (score, _, app) in scored {
        if score >= RECOMMEND_THRESHOLD && recommended.len() < MAX_RECOMMENDED {
            recommended.push(app);
        } else {
            others.push(app);
        }
    }
    (recommended, others)
}

impl<A: PickerActions> PickerView<A> {
    fn new(init: PickerInit, mut actions: A, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let icons = cached_icons_into_images(init.initial_icons);
        let bg_rx = actions.start_icon_loader();

        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入应用名、拼音或别名快速筛选…"));
        let focus_handle = cx.focus_handle();

        // 自动聚焦搜索框，唤起即搜
        search_input.focus_handle(cx).focus(window, cx);

        let sub =
            cx.subscribe_in(
                &search_input,
                window,
                |this, state, event, window, cx| match event {
                    InputEvent::Change => {
                        this.search_query = state.read(cx).value().to_string();
                        this.visible_cache = None;
                        this.selected_idx = 0;
                        this.hovered_idx = None;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        this.launch_selected(window, cx);
                    }
                    _ => {}
                },
            );

        // 后台非阻塞接收图标加载结果
        if let Some(rx) = bg_rx {
            cx.spawn(async move |this, cx| {
                let bg = cx
                    .background_executor()
                    .spawn(async move { rx.recv().ok() });
                if let Some(ev) = bg.await {
                    let _ = this.update(cx, |view, cx| {
                        match ev {
                            PickerBgEvent::IconsLoaded { icons, .. } => {
                                view.icons.extend(cached_icons_into_images(icons));
                            }
                            PickerBgEvent::Error(msg) => {
                                view.error_banner = Some(msg);
                            }
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        }

        let test_theme = match std::env::var("PYLAIOS_TEST_THEME")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "dark" => ThemeMode::Dark,
            "light" => ThemeMode::Light,
            "system" => ThemeMode::System,
            _ => init.theme,
        };
        let test_layout = match std::env::var("PYLAIOS_TEST_LAYOUT")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "list" => PickerLayout::List,
            "grid" => PickerLayout::Grid,
            "pie" => PickerLayout::Pie,
            _ => init.layout,
        };

        Self {
            actions,
            target_title: init.target_title,
            target_subtitle: init.target_subtitle,
            target_ext: init.target_ext,
            target_count: init.target_count,
            apps: init.apps,
            icons,
            theme: test_theme,
            layout: test_layout,
            elevate: init.elevate,
            remember_for_ext: false,
            show_all_apps: false,
            rule_banner: init.rule_banner,
            file_peek: init.file_peek,
            pinned_candidates: init.pinned_candidates,
            history_scores: init.history_scores,
            win_recommended_paths: init.win_recommended_paths,
            win_recommended_names: init.win_recommended_names,
            win_perceived_type: init.win_perceived_type,
            search_input,
            search_query: String::new(),
            selected_idx: 0,
            hovered_idx: None,
            last_click: None,
            error_banner: None,
            focus_handle,
            _subscriptions: vec![sub],
            visible_cache: None,
        }
    }

    /// 将已启用应用拆分为「推荐应用」和「其余应用」（4 层混合推荐 + 严格门槛，宁缺毋滥）。
    fn partition_apps(&self) -> (Vec<AppEntry>, Vec<AppEntry>) {
        score_and_partition_apps(
            &self.apps,
            &RecommendContext {
                target_ext: self.target_ext.as_deref(),
                file_peek: self.file_peek.as_ref(),
                pinned_candidates: &self.pinned_candidates,
                history_scores: &self.history_scores,
                win_recommended_paths: &self.win_recommended_paths,
                win_recommended_names: &self.win_recommended_names,
                win_perceived_type: self.win_perceived_type.as_deref(),
            },
        )
    }

    fn visible_apps(&mut self) -> Arc<PickerVisibleSet> {
        if let Some(visible) = &self.visible_cache {
            return visible.clone();
        }
        let (recommended, others) = self.partition_apps();
        let rec_ids: HashSet<String> = recommended.iter().map(|a| a.id.clone()).collect();
        let rec_count = recommended.len();
        let other_count = others.len();
        let q = self.search_query.trim();

        if !q.is_empty() {
            let mut pool = recommended;
            pool.extend(others);
            let matched: Vec<AppEntry> = fuzzy_search_apps(&pool, q)
                .into_iter()
                .map(|m| m.app.clone())
                .collect();
            let visible = Arc::new(PickerVisibleSet {
                apps: matched,
                rec_count,
                other_count,
                rec_ids,
                is_searching: true,
            });
            self.visible_cache = Some(visible.clone());
            return visible;
        }

        // 若本机确实没有高相关推荐，直接展示全部应用，不再硬凑假推荐
        let apps = if self.show_all_apps || rec_count == 0 || other_count == 0 {
            let mut all = recommended;
            all.extend(others);
            all
        } else {
            recommended
        };
        let visible = Arc::new(PickerVisibleSet {
            apps,
            rec_count,
            other_count,
            rec_ids,
            is_searching: false,
        });
        self.visible_cache = Some(visible.clone());
        visible
    }

    fn launch_app_id(&mut self, app_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.remember_for_ext
            && let Some(ext) = self.target_ext.as_deref()
            && let Err(err) = self.actions.save_ext_rule(ext, app_id)
        {
            self.error_banner = Some(format!("记住打开方式失败：{err}"));
            cx.notify();
            return;
        }
        match self.actions.launch_app(app_id, self.elevate) {
            Ok(()) => {
                window.remove_window();
                cx.quit();
            }
            Err(err) => {
                self.error_banner = Some(err);
                cx.notify();
            }
        }
    }

    fn launch_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let vis = self.visible_apps();
        if let Some(app) = vis.apps.get(self.selected_idx) {
            let id = app.id.clone();
            self.launch_app_id(&id, window, cx);
        }
    }

    fn handle_item_click(
        &mut self,
        idx: usize,
        app_id: String,
        single_click_launch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_idx = idx;
        if single_click_launch {
            self.launch_app_id(&app_id, window, cx);
            return;
        }
        let now = Instant::now();
        let is_double = self.last_click.as_ref().is_some_and(|(prev_id, prev_t)| {
            prev_id == &app_id && now.duration_since(*prev_t) <= DOUBLE_CLICK_WINDOW
        });
        if is_double {
            self.last_click = None;
            self.launch_app_id(&app_id, window, cx);
        } else {
            self.last_click = Some((app_id, now));
            cx.notify();
        }
    }

    fn render_app_icon(&self, app: &AppEntry, size: f32, pal: Palette) -> AnyElement {
        if let Some(icon) = self.icons.get(&app.id) {
            div()
                .size(px(size))
                .rounded(px(9.))
                .bg(pal.subtle_bg)
                .border_1()
                .border_color(pal.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(img(icon.clone()).size(px(size - 6.)).rounded(px(5.)))
                .into_any_element()
        } else {
            div()
                .size(px(size))
                .rounded(px(9.))
                .bg(pal.subtle_bg)
                .border_1()
                .border_color(pal.border)
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.ink_primary)
                .child(build_monogram(&app.name))
                .into_any_element()
        }
    }

    fn render_expand_button(
        &self,
        other_count: usize,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = if self.show_all_apps {
            "收起，仅显示推荐应用".to_string()
        } else {
            format!("展开更多应用 (+{other_count})")
        };
        let tip = if self.show_all_apps {
            "折叠列表，仅保留针对当前文件推荐的应用"
        } else {
            "展开全部已索引应用以供挑选"
        };
        div()
            .id("picker-toggle-more")
            .w_full()
            .py(px(7.))
            .rounded(px(10.))
            .bg(pal.surface_bg)
            .border_1()
            .border_color(pal.border)
            .hover(|s| s.bg(pal.hover_bg))
            .tooltip(move |window, cx| pylaios_tooltip(tip, window, cx))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(pal.ink_secondary)
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_all_apps = !this.show_all_apps;
                this.visible_cache = None;
                this.selected_idx = 0;
                this.hovered_idx = None;
                cx.notify();
            }))
            .child(label)
            .into_any_element()
    }

    fn render_pie_layout(
        &self,
        vis: &PickerVisibleSet,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slots: Vec<AppEntry> = vis.apps.iter().take(8).cloned().collect();
        let slot_count = slots.len().max(1);
        let wheel_size = 344.0_f32;
        let center = wheel_size / 2.0;
        let ring_r = 118.0_f32;
        let node_w = 82.0_f32;
        let node_h = 68.0_f32;

        let active_idx = self.hovered_idx.unwrap_or(self.selected_idx);
        let active_app = slots.get(active_idx);

        let mut wheel = div()
            .relative()
            .size(px(wheel_size))
            .rounded(px(wheel_size / 2.0))
            .bg(pal.subtle_bg)
            .border_1()
            .border_color(pal.border);

        for (i, app) in slots.iter().enumerate() {
            let angle = (i as f32) * (std::f32::consts::TAU / slot_count as f32)
                - std::f32::consts::FRAC_PI_2;
            let nx = center + ring_r * angle.cos() - node_w / 2.0;
            let ny = center + ring_r * angle.sin() - node_h / 2.0;
            let is_active = i == active_idx;
            let app_id = app.id.clone();

            wheel = wheel.child(
                div()
                    .id(("pie-slot", i))
                    .absolute()
                    .left(px(nx))
                    .top(px(ny))
                    .w(px(node_w))
                    .h(px(node_h))
                    .rounded(px(14.))
                    .px(px(6.))
                    .py(px(6.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .cursor_pointer()
                    .tooltip({
                        let tip = format!("{} — 单击直接打开", app.name);
                        move |window, cx| pylaios_tooltip(tip.clone(), window, cx)
                    })
                    .bg(if is_active {
                        pal.primary_bg
                    } else {
                        pal.surface_bg
                    })
                    .border_1()
                    .border_color(if is_active {
                        pal.primary_bg
                    } else {
                        pal.border
                    })
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.hovered_idx != Some(i) {
                            this.hovered_idx = Some(i);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.handle_item_click(i, app_id.clone(), true, window, cx);
                    }))
                    .child(self.render_app_icon(app, 30.0, pal))
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(11.))
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if is_active {
                                pal.primary_fg
                            } else {
                                pal.ink_primary
                            })
                            .child(app.name.clone()),
                    ),
            );
        }

        // 悬浮中心 Hub 读数盘
        let hub_size = 114.0_f32;
        let hub_pos = (wheel_size - hub_size) / 2.0;
        let hub_subtitle = if vis.is_searching {
            format!("{} 个匹配", slots.len())
        } else if self.show_all_apps {
            format!("全部 {} 个", slots.len())
        } else {
            format!("{} 个推荐", slots.len())
        };
        wheel = wheel.child(
            div()
                .absolute()
                .left(px(hub_pos))
                .top(px(hub_pos))
                .size(px(hub_size))
                .rounded(px(hub_size / 2.0))
                .bg(pal.surface_bg)
                .border_1()
                .border_color(pal.border)
                .shadow_md()
                .px(px(10.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(3.))
                .child(
                    div()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(99.))
                        .bg(pal.subtle_bg)
                        .text_size(px(10.))
                        .text_color(pal.ink_muted)
                        .child("单击直开"),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.ink_primary)
                        .text_center()
                        .truncate()
                        .w_full()
                        .child(
                            active_app
                                .map(|a| a.name.clone())
                                .unwrap_or_else(|| "无匹配".to_string()),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(pal.ink_muted)
                        .child(hub_subtitle),
                ),
        );

        let mut wrapper = div()
            .w_full()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .child(wheel);

        if !vis.is_searching && vis.rec_count > 0 && vis.other_count > 0 {
            wrapper = wrapper.child(div().w(px(220.)).child(self.render_expand_button(
                vis.other_count,
                pal,
                cx,
            )));
        }
        wrapper.into_any_element()
    }

    fn render_grid_layout(
        &self,
        vis: Arc<PickerVisibleSet>,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut col = div().w_full().flex_1().min_h_0().flex().flex_col().gap(px(10.));

        if !vis.is_searching {
            let ext_hint = if vis.rec_count == 0 {
                self.target_ext
                    .as_deref()
                    .map(|e| format!("暂无 .{e} 专属推荐 · 全部应用"))
                    .unwrap_or_else(|| "暂无专属推荐 · 全部应用".to_string())
            } else {
                self.target_ext
                    .as_deref()
                    .map(|e| format!("为 .{e} 推荐"))
                    .unwrap_or_else(|| "推荐应用".to_string())
            };
            let count_label = if self.show_all_apps || vis.rec_count == 0 {
                format!("全部 {} 个应用", vis.apps.len())
            } else {
                format!("{} 个推荐", vis.rec_count)
            };
            col = col.child(
                div()
                    .px(px(2.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.ink_muted)
                            .child(ext_hint),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(pal.ink_muted)
                            .child(count_label),
                    ),
            );
        }

        let visible_apps = vis.clone();
        let grid = uniform_list(
            "picker-grid-items",
            vis.apps.len().div_ceil(3),
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                range
                    .map(|row_idx| {
                        let mut row = div().w_full().h(px(152.)).pb(px(10.)).flex().gap(px(10.));
                        for column in 0..3 {
                            let i = row_idx * 3 + column;
                            let Some(app) = visible_apps.apps.get(i) else {
                                row = row.child(div().flex_1().min_w_0());
                                continue;
                            };
                            let is_sel = i == this.selected_idx;
                            let is_rec = visible_apps.rec_ids.contains(&app.id);
                            let app_id = app.id.clone();
                            let shortcut_tag = (i < 9).then(|| format!("{}", i + 1));

                            row = row.child(
                                div()
                                    .id(("grid-app", i))
                                    .relative()
                                    .flex_1()
                                    .h_full()
                                    .rounded(px(14.))
                                    .p(px(12.))
                                    .bg(pal.surface_bg)
                                    .border_1()
                                    .border_color(if is_sel { pal.primary_bg } else { pal.border })
                                    .hover(|s| {
                                        s.bg(pal.hover_bg).border_color(pal.ink_muted).shadow_sm()
                                    })
                                    .active(|s| s.bg(pal.subtle_bg).opacity(0.85))
                                    .cursor_pointer()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(8.))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.handle_item_click(
                                            i,
                                            app_id.clone(),
                                            false,
                                            window,
                                            cx,
                                        );
                                    }))
                                    .when_some(shortcut_tag, |el, sc| {
                                        el.child(
                                            div()
                                                .absolute()
                                                .top(px(7.))
                                                .left(px(8.))
                                                .px(px(5.))
                                                .py(px(1.))
                                                .rounded(px(5.))
                                                .bg(if is_sel {
                                                    pal.primary_bg
                                                } else {
                                                    pal.subtle_bg
                                                })
                                                .text_size(px(9.5))
                                                .text_color(if is_sel {
                                                    pal.primary_fg
                                                } else {
                                                    pal.ink_muted
                                                })
                                                .child(sc),
                                        )
                                    })
                                    .when(this.show_all_apps && is_rec, |el| {
                                        el.child(
                                            div()
                                                .absolute()
                                                .top(px(7.))
                                                .right(px(8.))
                                                .px(px(5.))
                                                .py(px(1.))
                                                .rounded(px(5.))
                                                .bg(pal.subtle_bg)
                                                .text_size(px(9.5))
                                                .text_color(pal.ink_muted)
                                                .child("推荐"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .mt(px(4.))
                                            .child(this.render_app_icon(app, 38.0, pal)),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .text_center()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(pal.ink_primary)
                                            .truncate()
                                            .child(app.name.clone()),
                                    ),
                            );
                        }
                        row
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .flex_1();
        col = col.child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .child(grid),
        );
        if !vis.is_searching && vis.rec_count > 0 && vis.other_count > 0 {
            col = col.child(self.render_expand_button(vis.other_count, pal, cx));
        }

        col.into_any_element()
    }

    fn render_list_layout(
        &self,
        vis: Arc<PickerVisibleSet>,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut list = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(4.));

        if !vis.is_searching {
            let ext_hint = if vis.rec_count == 0 {
                self.target_ext
                    .as_deref()
                    .map(|e| format!("暂无 .{e} 专属推荐 · 全部应用"))
                    .unwrap_or_else(|| "暂无专属推荐 · 全部应用".to_string())
            } else {
                self.target_ext
                    .as_deref()
                    .map(|e| format!("为 .{e} 推荐"))
                    .unwrap_or_else(|| "推荐应用".to_string())
            };
            let count_label = if self.show_all_apps || vis.rec_count == 0 {
                format!("全部 {} 个应用", vis.apps.len())
            } else {
                format!("{} 个推荐", vis.rec_count)
            };
            list = list.child(
                div()
                    .px(px(4.))
                    .pb(px(4.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(lucide_icon(LucideIcon::Sparkles, 12.0, pal.ink_muted))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.ink_muted)
                                    .child(ext_hint),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(pal.ink_muted)
                            .child(count_label),
                    ),
            );
        }

        let visible_apps = vis.clone();
        list = list.child(
            uniform_list(
                "picker-list-items",
                vis.apps.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                    range
                        .map(|i| {
                            let app = &visible_apps.apps[i];
                            let is_sel = i == this.selected_idx;
                            let is_rec = visible_apps.rec_ids.contains(&app.id);
                            let app_id = app.id.clone();
                            let app_id_btn = app.id.clone();
                            let shortcut_tag = (i < 9).then(|| format!("Alt+{}", i + 1));

                            div()
                                .id(("list-app", i))
                                .h(px(58.))
                                .relative()
                                .w_full()
                                .rounded(px(11.))
                                .px(px(12.))
                                .py(px(9.))
                                .bg(if is_sel { pal.surface_bg } else { pal.page_bg })
                                .border_1()
                                .border_color(if is_sel {
                                    pal.border
                                } else {
                                    pal.border_subtle
                                })
                                .hover(|s| s.bg(pal.hover_bg).border_color(pal.border))
                                .active(|s| s.bg(pal.subtle_bg).opacity(0.88))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.handle_item_click(i, app_id.clone(), false, window, cx);
                                }))
                                .when(is_sel, |el| {
                                    el.child(
                                        div()
                                            .absolute()
                                            .left(px(0.))
                                            .top(px(8.))
                                            .bottom(px(8.))
                                            .w(px(3.))
                                            .rounded(px(99.))
                                            .bg(pal.primary_bg),
                                    )
                                })
                                .child(this.render_app_icon(app, 30.0, pal))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(pal.ink_primary)
                                                        .truncate()
                                                        .child(app.name.clone()),
                                                )
                                                .when(is_rec, |el| {
                                                    el.child(
                                                        div()
                                                            .px(px(5.))
                                                            .py(px(1.))
                                                            .rounded(px(4.))
                                                            .bg(pal.primary_bg)
                                                            .text_size(px(9.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(pal.primary_fg)
                                                            .child("推荐"),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(pal.ink_muted)
                                                .truncate()
                                                .child(
                                                    app.exec_path.to_string_lossy().into_owned(),
                                                ),
                                        ),
                                )
                                .when_some(shortcut_tag, |el, sc| {
                                    el.child(
                                        div()
                                            .px(px(6.))
                                            .py(px(2.))
                                            .rounded(px(5.))
                                            .bg(pal.subtle_bg)
                                            .border_1()
                                            .border_color(pal.border_subtle)
                                            .text_size(px(10.5))
                                            .text_color(pal.ink_muted)
                                            .child(sc),
                                    )
                                })
                                .child({
                                    let app_name_for_tip = app.name.clone();
                                    div()
                                        .id(("list-open", i))
                                        .px(px(12.))
                                        .py(px(5.))
                                        .rounded(px(8.))
                                        .bg(if is_sel {
                                            pal.primary_bg
                                        } else {
                                            pal.subtle_bg
                                        })
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(if is_sel { pal.primary_bg } else { pal.hover_bg })
                                                .opacity(if is_sel { 0.88 } else { 1.0 })
                                        })
                                        .active(|s| s.opacity(0.75))
                                        .tooltip(move |window, cx| {
                                            pylaios_tooltip(
                                                format!("直接用 {app_name_for_tip} 打开"),
                                                window,
                                                cx,
                                            )
                                        })
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if is_sel {
                                            pal.primary_fg
                                        } else {
                                            pal.ink_secondary
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.launch_app_id(&app_id_btn, window, cx);
                                        }))
                                        .child("打开")
                                })
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .size_full()
            .flex_1()
            .min_h_0(),
        );

        if !vis.is_searching && vis.rec_count > 0 && vis.other_count > 0 {
            list = list.child(div().pt(px(6.)).child(self.render_expand_button(
                vis.other_count,
                pal,
                cx,
            )));
        }

        list.into_any_element()
    }
}

impl<A: PickerActions> Focusable for PickerView<A> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl<A: PickerActions> Render for PickerView<A> {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = palette(self.theme);
        let vis = self.visible_apps();
        if self.selected_idx >= vis.apps.len() && !vis.apps.is_empty() {
            self.selected_idx = 0;
        }

        let target_ext = self.target_ext.clone();
        let count_hint = if self.target_count > 1 {
            format!(" · 共 {} 项", self.target_count)
        } else {
            String::new()
        };

        let selected_app_short = vis.apps.get(self.selected_idx).map(|a| {
            a.name
                .split_whitespace()
                .next()
                .unwrap_or(&a.name)
                .to_string()
        });
        let file_icon = file_icon_for_ext(target_ext.as_deref());

        div()
            .id("picker-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(pal.page_bg)
            .text_color(pal.ink_primary)
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let key = ev.keystroke.key.as_str();
                if key == "escape" {
                    window.remove_window();
                    cx.quit();
                    return;
                }
                let vis = this.visible_apps();
                if vis.apps.is_empty() {
                    return;
                }
                if ev.keystroke.modifiers.alt
                    && let Some(ch) = key.chars().next()
                    && ('1'..='9').contains(&ch)
                {
                    let idx = (ch as usize) - ('1' as usize);
                    if let Some(app) = vis.apps.get(idx) {
                        let id = app.id.clone();
                        this.launch_app_id(&id, window, cx);
                    }
                    return;
                }
                match key {
                    "down" => {
                        this.selected_idx = (this.selected_idx + 1) % vis.apps.len();
                        cx.notify();
                    }
                    "up" => {
                        this.selected_idx = if this.selected_idx == 0 {
                            vis.apps.len() - 1
                        } else {
                            this.selected_idx - 1
                        };
                        cx.notify();
                    }
                    "enter" => {
                        this.launch_selected(window, cx);
                    }
                    _ => {}
                }
            }))
            // 移除独立系统标题栏，直接进入一体化可拖拽文件上下文头部 + 自定义关闭按钮
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(20.))
                    .pt(px(16.))
                    .pb(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .with_animation(
                        "picker-window-enter",
                        Animation::new(Duration::from_millis(200))
                            .with_easing(ease_out_cubic)
                            .with_max_fps(60.0),
                        |el, t| el.opacity(t),
                    )
                    // 目标文件信息条（左侧可拖拽，右侧“样式设置” + 自定义关闭按钮）
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.))
                            .child(
                                div()
                                    .id("picker-drag-area")
                                    .flex_1()
                                    .min_w_0()
                                    .window_control_area(WindowControlArea::Drag)
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                                        window.start_window_move();
                                    })
                                    .child(
                                        div()
                                            .size(px(40.))
                                            .rounded(px(12.))
                                            .bg(pal.subtle_bg)
                                            .border_1()
                                            .border_color(pal.border)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .child(lucide_icon(file_icon, 18.0, pal.ink_secondary)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(7.))
                                                    .child(
                                                        div()
                                                            .text_size(px(14.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(pal.ink_primary)
                                                            .truncate()
                                                            .child(format!(
                                                                "{}{}",
                                                                self.target_title, count_hint
                                                            )),
                                                    )
                                                    .when_some(target_ext.clone(), |el, ext| {
                                                        el.child(
                                                            div()
                                                                .px(px(7.))
                                                                .py(px(1.))
                                                                .rounded(px(99.))
                                                                .bg(pal.subtle_bg)
                                                                .border_1()
                                                                .border_color(pal.border)
                                                                .text_size(px(10.5))
                                                                .text_color(pal.ink_secondary)
                                                                .child(format!(".{ext}")),
                                                        )
                                                    }),
                                            )
                                            .child({
                                                let subtitle =
                                                    if let Some(peek) = self.file_peek.as_ref() {
                                                        format!(
                                                            "{}  ·  {} · {}",
                                                            self.target_subtitle,
                                                            peek.kind_badge,
                                                            peek.meta_line
                                                        )
                                                    } else {
                                                        self.target_subtitle.clone()
                                                    };
                                                let tip_path = self.target_subtitle.clone();
                                                div()
                                                    .id("picker-target-path")
                                                    .text_size(px(11.5))
                                                    .text_color(pal.ink_muted)
                                                    .truncate()
                                                    .tooltip(move |window, cx| {
                                                        pylaios_tooltip(
                                                            tip_path.clone(),
                                                            window,
                                                            cx,
                                                        )
                                                    })
                                                    .child(subtitle)
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .id("picker-style-settings")
                                            .px(px(9.))
                                            .py(px(6.))
                                            .rounded(px(8.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(pal.hover_bg))
                                            .tooltip(|window, cx| {
                                                pylaios_tooltip(
                                                    "前往设置切换选择器样式（列表 / 卡片 / 轮盘）",
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Err(err) = this.actions.open_console() {
                                                    this.error_banner = Some(err);
                                                    cx.notify();
                                                }
                                            }))
                                            .child(lucide_icon(
                                                LucideIcon::Settings,
                                                13.5,
                                                pal.ink_muted,
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(pal.ink_muted)
                                                    .child("样式设置"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("picker-close-btn")
                                            .group("picker-close-grp")
                                            .size(px(28.))
                                            .rounded(px(8.))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .hover(|s| s.bg(rgb(0xE81123)))
                                            .tooltip(|window, cx| {
                                                pylaios_tooltip("关闭选择器 (Esc)", window, cx)
                                            })
                                            .on_click(|_, window, cx| {
                                                window.remove_window();
                                                cx.quit();
                                            })
                                            .child(lucide_icon_hover(
                                                LucideIcon::X,
                                                14.5,
                                                pal.ink_muted,
                                                "picker-close-grp",
                                                rgb(0xFFFFFF).into(),
                                            )),
                                    ),
                            ),
                    )
                    // 规则/错误提示条
                    .when_some(self.rule_banner.clone(), |el, banner| {
                        el.child(
                            div()
                                .px(px(10.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .bg(pal.accent_bg)
                                .border_1()
                                .border_color(pal.border)
                                .text_xs()
                                .text_color(pal.ink_secondary)
                                .child(banner),
                        )
                    })
                    .when_some(self.error_banner.clone(), |el, err| {
                        el.child(
                            div()
                                .px(px(10.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .bg(pal.error_bg)
                                .text_xs()
                                .text_color(pal.error_text)
                                .child(err),
                        )
                    })
                    // 搜索栏
                    .child(Input::new(&self.search_input).prefix(IconName::Search).cleanable(true))
                    // 应用候选区（默认推荐 + 展开更多）
                    .child(if vis.apps.is_empty() {
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .text_color(pal.ink_muted)
                            .child("没有匹配的应用，试试清空搜索词或打开管理面板添加应用")
                            .into_any_element()
                    } else {
                        match self.layout {
                            PickerLayout::Pie => self.render_pie_layout(&vis, pal, cx),
                            PickerLayout::Grid => self.render_grid_layout(vis.clone(), pal, cx),
                            PickerLayout::List => self.render_list_layout(vis.clone(), pal, cx),
                        }
                    })
                    // 底部操作栏：胶囊式开关 + 主打开按钮 + 系统默认方式（对齐 React 原型）
                    .child(
                        div()
                            .w_full()
                            .pt(px(12.))
                            .border_t_1()
                            .border_color(pal.border_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .when_some(target_ext, |el, ext| {
                                        let active = self.remember_for_ext;
                                        el.child(
                                            div()
                                                .id("remember-ext")
                                                .px(px(10.))
                                                .py(px(5.))
                                                .rounded(px(8.))
                                                .bg(if active {
                                                    pal.primary_bg
                                                } else {
                                                    pal.subtle_bg
                                                })
                                                .border_1()
                                                .border_color(if active {
                                                    pal.primary_bg
                                                } else {
                                                    pal.border
                                                })
                                                .cursor_pointer()
                                                .tooltip({
                                                    let ext = ext.clone();
                                                    move |window, cx| {
                                                        pylaios_tooltip(
                                                            format!(
                                                                "保存后此类 .{ext} 文件下次将直接用所选应用打开"
                                                            ),
                                                            window,
                                                            cx,
                                                        )
                                                    }
                                                })
                                                .flex()
                                                .items_center()
                                                .gap(px(5.))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.remember_for_ext = !this.remember_for_ext;
                                                    cx.notify();
                                                }))
                                                .child(lucide_icon(
                                                    LucideIcon::Check,
                                                    12.0,
                                                    if active {
                                                        pal.primary_fg
                                                    } else {
                                                        pal.ink_muted
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(if active {
                                                            pal.primary_fg
                                                        } else {
                                                            pal.ink_secondary
                                                        })
                                                        .child(format!("记住 .{ext}")),
                                                ),
                                        )
                                    })
                                    .child({
                                        let active = self.elevate;
                                        div()
                                            .id("elevate-uac")
                                            .px(px(10.))
                                            .py(px(5.))
                                            .rounded(px(8.))
                                            .bg(if active {
                                                pal.primary_bg
                                            } else {
                                                pal.subtle_bg
                                            })
                                            .border_1()
                                            .border_color(if active {
                                                pal.primary_bg
                                            } else {
                                                pal.border
                                            })
                                            .cursor_pointer()
                                            .tooltip(|window, cx| {
                                                pylaios_tooltip(
                                                    "以管理员权限 (UAC) 启动所选应用",
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.elevate = !this.elevate;
                                                cx.notify();
                                            }))
                                            .child(lucide_icon(
                                                LucideIcon::Shield,
                                                12.0,
                                                if active {
                                                    pal.primary_fg
                                                } else {
                                                    pal.ink_muted
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(if active {
                                                        pal.primary_fg
                                                    } else {
                                                        pal.ink_secondary
                                                    })
                                                    .child("管理员提权"),
                                            )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .when_some(selected_app_short, |el, app_short| {
                                        el.when(self.layout != PickerLayout::Pie, |el2| {
                                            el2.child(
                                                div()
                                                    .id("picker-primary-open")
                                                    .px(px(13.))
                                                    .py(px(6.))
                                                    .rounded(px(8.))
                                                    .bg(pal.primary_bg)
                                                    .cursor_pointer()
                                                    .tooltip(|window, cx| {
                                                        pylaios_tooltip(
                                                            "使用当前选中应用打开 (Enter)",
                                                            window,
                                                            cx,
                                                        )
                                                    })
                                                    .text_size(px(12.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(pal.primary_fg)
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.launch_selected(window, cx);
                                                    }))
                                                    .child(format!("用 {app_short} 打开")),
                                            )
                                        })
                                    })
                                    .child(
                                        div()
                                            .id("picker-native")
                                            .px(px(10.))
                                            .py(px(6.))
                                            .rounded(px(8.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(pal.hover_bg))
                                            .tooltip(|window, cx| {
                                                pylaios_tooltip(
                                                    "回退至 Windows 系统默认打开方式",
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .text_size(px(12.))
                                            .text_color(pal.ink_muted)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if let Err(err) =
                                                    this.actions.open_native_openwith()
                                                {
                                                    this.error_banner = Some(err);
                                                    cx.notify();
                                                } else {
                                                    window.remove_window();
                                                    cx.quit();
                                                }
                                            }))
                                            .child("系统默认方式"),
                                    ),
                            ),
                    ),
            )
    }
}

/// 启动 GPUI 选择器窗口。
pub fn run_picker_window<A: PickerActions>(init: PickerInit, actions: A) -> Result<(), String> {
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
    let init_cell = std::cell::RefCell::new(Some((init, actions)));

    gpui_kit::application()
        .with_assets(PylaiosAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
            apply_pylaios_theme(theme, cx);

            let bounds = Bounds::centered(None, size(px(624.), px(540.)), cx);
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Pylaios — 选择打开方式".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_min_size: Some(size(px(520.), px(440.))),
                ..Default::default()
            };

            let pair = init_cell.borrow_mut().take();
            gpui_kit::open_window(opts, cx, move |window, cx| {
                let (init, actions) = pair.expect("picker init taken once");
                cx.new(|cx| PickerView::new(init, actions, window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pylaios_core::AppSourceKind;
    use std::path::PathBuf;

    fn mock_app(id: &str, name: &str, path: &str) -> AppEntry {
        AppEntry {
            id: id.to_string(),
            name: name.to_string(),
            pinyin_full: String::new(),
            pinyin_abbr: String::new(),
            exec_path: PathBuf::from(path),
            aumid: None,
            source: AppSourceKind::StartMenu,
            default_args: Vec::new(),
            working_dir: None,
            icon_location: None,
            aliases: Vec::new(),
            hidden: false,
            updated_at: 0,
        }
    }

    #[::core::prelude::v1::test]
    fn pdb_never_recommends_browsers() {
        let apps = vec![
            mock_app(
                "app:chrome",
                "Google Chrome",
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            ),
            mock_app(
                "app:edge",
                "Microsoft Edge",
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            ),
            mock_app("app:hxd", "HxD", r"C:\Tools\HxD\HxD.exe"),
        ];
        let peek = FilePeekInfo {
            kind_badge: "二进制文件".to_string(),
            meta_line: "1.2 MB".to_string(),
            preview_text: String::new(),
        };
        let empty_hist = HashMap::new();
        let (rec, others) = score_and_partition_apps(
            &apps,
            &RecommendContext {
                target_ext: Some("pdb"),
                file_peek: Some(&peek),
                pinned_candidates: &[],
                history_scores: &empty_hist,
                win_recommended_paths: &[],
                win_recommended_names: &[],
                win_perceived_type: None,
            },
        );
        assert_eq!(rec.len(), 1);
        assert_eq!(rec[0].name, "HxD");
        assert_eq!(others.len(), 2);
    }

    #[::core::prelude::v1::test]
    fn layered_priority_rules_win_assoc_and_history() {
        let apps = vec![
            mock_app("app:notepad", "Notepad", r"C:\Windows\notepad.exe"),
            mock_app("app:code", "Visual Studio Code", r"C:\Apps\Code\Code.exe"),
            mock_app("app:zed", "Zed", r"C:\Apps\Zed\zed.exe"),
        ];
        let mut hist = HashMap::new();
        hist.insert("app:zed".to_string(), 2.5);
        let pinned = vec!["app:notepad".to_string()];
        let win_paths = vec![r"c:\apps\code\code.exe".to_string()];
        let (rec, _) = score_and_partition_apps(
            &apps,
            &RecommendContext {
                target_ext: Some("rs"),
                file_peek: None,
                pinned_candidates: &pinned,
                history_scores: &hist,
                win_recommended_paths: &win_paths,
                win_recommended_names: &[],
                win_perceived_type: Some("text"),
            },
        );
        assert_eq!(rec[0].name, "Notepad");
        assert_eq!(rec[1].name, "Visual Studio Code");
        assert_eq!(rec[2].name, "Zed");
    }

    #[::core::prelude::v1::test]
    fn unknown_ext_with_plain_text_peek_recommends_editors() {
        let apps = vec![
            mock_app(
                "app:chrome",
                "Google Chrome",
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            ),
            mock_app("app:cursor", "Cursor", r"C:\Apps\Cursor\Cursor.exe"),
        ];
        let peek = FilePeekInfo {
            kind_badge: "UTF-8 纯文本".to_string(),
            meta_line: "2.1 KB".to_string(),
            preview_text: "hello".to_string(),
        };
        let empty_hist = HashMap::new();
        let (rec, _) = score_and_partition_apps(
            &apps,
            &RecommendContext {
                target_ext: Some("customcfg"),
                file_peek: Some(&peek),
                pinned_candidates: &[],
                history_scores: &empty_hist,
                win_recommended_paths: &[],
                win_recommended_names: &[],
                win_perceived_type: None,
            },
        );
        assert_eq!(rec.len(), 1);
        assert_eq!(rec[0].name, "Cursor");
    }
}
