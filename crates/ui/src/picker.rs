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
use pylaios_core::{AppEntry, LaunchProfile, PickerLayout, ThemeMode, WindowPosition};
use pylaios_discovery::{CachedIcon, build_pinyin_keys, fuzzy_search_apps};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(500);

/// 后台异步加载应用图标与系统元信息后投递给选择器窗口的事件。
pub enum PickerBgEvent {
    IconsLoaded {
        icons: HashMap<String, CachedIcon>,
        warnings: usize,
    },
    MetadataLoaded {
        file_peek: Option<FilePeekInfo>,
        win_recommended_paths: Vec<String>,
        win_recommended_names: Vec<String>,
        win_perceived_type: Option<String>,
    },
    Error(String),
}

/// 预热选择器宿主接收的控制指令（免冷启动毫秒级复用同一 GPUI 浮层窗口）。
pub enum PickerHostCommand<A: PickerActions> {
    Show(Box<PickerInit>, A),
    Shutdown,
}

#[cfg(windows)]
mod win_popup {
    use gpui_kit::Window;
    use pylaios_core::WindowPosition;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Dwm::{
        DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    use windows::Win32::System::Threading::{
        AttachThreadInput, GetCurrentProcess, GetCurrentThreadId, SetProcessWorkingSetSize,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, BringWindowToTop, GWL_EXSTYLE, GetCursorPos,
        GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId, HWND_TOPMOST, SW_HIDE,
        SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
        SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_EX_APPWINDOW,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    };

    const PICKER_LOGICAL_W: u32 = 624;
    const PICKER_LOGICAL_H: u32 = 540;

    fn extract_hwnd(window: &Window) -> Option<HWND> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
            _ => None,
        }
    }

    /// 配置原生 Windows 11 浮层样式：圆角 + DWM 阴影 + 非任务栏工具浮层（彻底与主应用窗口分离）。
    pub fn configure_native_popup_window(window: &Window) {
        let Some(hwnd) = extract_hwnd(window) else {
            return;
        };
        unsafe {
            let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as *const _,
                std::mem::size_of_val(&corner) as u32,
            );
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next = (ex & !(WS_EX_APPWINDOW.0 as isize))
                | (WS_EX_TOOLWINDOW.0 as isize)
                | (WS_EX_TOPMOST.0 as isize);
            if next != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }

    /// 按用户设置把浮层锁定为 624×540 逻辑尺寸（随窗口 DPI 缩放）并摆到光标所在显示器工作区：
    /// `ScreenCenter` 居中，`CursorNear` 贴近光标并夹在工作区内。
    pub fn apply_window_position(window: &Window, position: WindowPosition) {
        let Some(hwnd) = extract_hwnd(window) else {
            return;
        };
        unsafe {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_err() {
                return;
            }
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
                return;
            }
            let dpi = GetDpiForWindow(hwnd);
            let dpi = if dpi == 0 { 96 } else { dpi };
            let w = ((PICKER_LOGICAL_W * dpi) + 48) / 96;
            let h = ((PICKER_LOGICAL_H * dpi) + 48) / 96;
            let work = mi.rcWork;
            let (x, y) = match position {
                WindowPosition::ScreenCenter => (
                    work.left + ((work.right - work.left) - w as i32) / 2,
                    work.top + ((work.bottom - work.top) - h as i32) / 2,
                ),
                WindowPosition::CursorNear => {
                    let max_x = work.right - w as i32;
                    let max_y = work.bottom - h as i32;
                    (
                        (pt.x + 16).clamp(work.left, max_x.max(work.left)),
                        (pt.y + 16).clamp(work.top, max_y.max(work.top)),
                    )
                }
            };
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w as i32, h as i32, SWP_NOACTIVATE);
        }
    }

    /// 按设定位置展示浮层并可靠抢占前台键盘焦点（兼容 Explorer 双击/右键后的前台锁）。
    pub fn show_and_focus_popup(window: &Window, position: WindowPosition) {
        let Some(hwnd) = extract_hwnd(window) else {
            return;
        };
        apply_window_position(window, position);
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let fg = GetForegroundWindow();
            let cur_tid = GetCurrentThreadId();
            let fg_tid = if !fg.is_invalid() {
                GetWindowThreadProcessId(fg, None)
            } else {
                0
            };
            let attached = fg_tid != 0
                && fg_tid != cur_tid
                && AttachThreadInput(fg_tid, cur_tid, true).as_bool();
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            if attached {
                let _ = AttachThreadInput(fg_tid, cur_tid, false);
            }
        }
    }

    /// 隐藏常驻浮层并立即回收空闲工作集。
    pub fn hide_popup(window: &Window) {
        let Some(hwnd) = extract_hwnd(window) else {
            return;
        };
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
}

#[cfg(not(windows))]
mod win_popup {
    use gpui_kit::Window;
    use pylaios_core::WindowPosition;
    pub fn configure_native_popup_window(_window: &Window) {}
    pub fn show_and_focus_popup(_window: &Window, _position: WindowPosition) {}
    pub fn hide_popup(_window: &Window) {}
}

/// 选择器窗口启动所需的初始数据。
pub struct PickerInit {
    pub target_title: String,
    pub target_subtitle: String,
    pub target_ext: Option<String>,
    pub target_count: usize,
    pub apps: Vec<AppEntry>,
    pub profiles: BTreeMap<String, LaunchProfile>,
    pub initial_icons: HashMap<String, CachedIcon>,
    pub theme: ThemeMode,
    pub layout: PickerLayout,
    pub window_position: WindowPosition,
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
    /// `need_icons = false` 时跳过图标缓存重载，仅启动文件预览/系统推荐等元数据加载线程。
    fn start_icon_loader(&mut self, need_icons: bool) -> Option<Receiver<PickerBgEvent>>;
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
    profiles: BTreeMap<String, LaunchProfile>,
    profile_picker_app: Option<AppEntry>,
    icons: HashMap<String, Arc<RenderImage>>,
    theme: ThemeMode,
    layout: PickerLayout,
    window_position: WindowPosition,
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
    /// 轮盘画布在窗口坐标系中的实际边界，用于扇形命中测试。
    pie_bounds: Rc<Cell<Bounds<Pixels>>>,
    is_host: bool,
    visible: bool,
    shown_at: Instant,
    was_ever_active: bool,
    _subscriptions: Vec<Subscription>,
    visible_cache: Option<Arc<PickerVisibleSet>>,
    /// 每次 reconfigure 递增，用于丢弃上一轮 Show 迟到的后台元数据事件。
    bg_generation: u64,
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
        "" | "folder" => LucideIcon::FolderOpen,
        _ => LucideIcon::FileText,
    }
}

fn ext_display_label(ext: &str) -> String {
    let clean = ext.trim().trim_start_matches('.');
    if clean.eq_ignore_ascii_case(pylaios_core::category::FOLDER_PSEUDO_EXT) {
        "文件夹".to_string()
    } else {
        format!(".{clean}")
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
        "folder" => FileCategory::Directory,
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
    let cold_category = ctx
        .history_scores
        .is_empty()
        .then(|| pylaios_core::category::expected_category(&ext_lower))
        .flatten();

    // The daemon already resolved names, category branches and profiles to launch IDs.
    let pinned: HashSet<&str> = ctx.pinned_candidates.iter().map(String::as_str).collect();
    let limit = MAX_RECOMMENDED.max(pinned.len());
    let mut scored: Vec<(f64, usize, AppEntry)> = Vec::with_capacity(enabled.len());

    for (orig_idx, app) in enabled.into_iter().enumerate() {
        let mut score = 0.0_f64;
        let browser = is_browser_app(&app);
        let norm_path = normalize_path_cmp(&app.exec_path);
        let name_lower = app.name.to_ascii_lowercase();
        // L1a：路由规则显式置顶/筛选命中（最高优先级）
        if pinned.contains(app.id.as_str()) {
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

        // At the recommendation threshold, below keyword, OS and explicit signals.
        if let Some(expected) = cold_category
            && pylaios_core::category::contains(expected, &app.category)
            && (!browser || allow_browser_rec)
        {
            score += if score == 0.0 {
                RECOMMEND_THRESHOLD
            } else {
                8.0
            };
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
        if score >= RECOMMEND_THRESHOLD && recommended.len() < limit {
            recommended.push(app);
        } else {
            others.push(app);
        }
    }
    (recommended, others)
}

/// 轮盘选择器的几何常量与命中测试（与原型 356px 轮盘等比收敛到选择器可用高度内）。
const PIE_WHEEL_SIZE: f32 = 316.0;
const PIE_OUTER_RADIUS: f32 = 136.0;
const PIE_INNER_RADIUS: f32 = 55.0;
const PIE_LABEL_RADIUS: f32 = 98.0;
const PIE_HUB_SIZE: f32 = 98.0;
const PIE_SLOT_GAP: f32 = 0.032;
const PIE_MAX_SLOTS: usize = 8;

fn pie_sector_angles(index: usize, slot_count: usize) -> (f32, f32) {
    let span = std::f32::consts::TAU / slot_count.max(1) as f32;
    let base = index as f32 * span - std::f32::consts::FRAC_PI_2;
    (base + PIE_SLOT_GAP / 2.0, base + span - PIE_SLOT_GAP / 2.0)
}

fn pie_sector_hit_test(
    position: Point<Pixels>,
    bounds: Bounds<Pixels>,
    slot_count: usize,
) -> Option<usize> {
    let count = slot_count.max(1);
    let center_x = bounds.origin.x.as_f32() + PIE_WHEEL_SIZE / 2.0;
    let center_y = bounds.origin.y.as_f32() + PIE_WHEEL_SIZE / 2.0;
    let dx = position.x.as_f32() - center_x;
    let dy = position.y.as_f32() - center_y;
    let radius = dx.hypot(dy);
    if !(PIE_INNER_RADIUS..=PIE_OUTER_RADIUS + 3.0).contains(&radius) {
        return None;
    }
    // 将屏幕角度换算为以 12 点钟为 0°、顺时针递增的扇区坐标。
    let angle = (dy.atan2(dx) + std::f32::consts::FRAC_PI_2).rem_euclid(std::f32::consts::TAU);
    let span = std::f32::consts::TAU / count as f32;
    let idx = (angle / span).floor() as usize;
    let offset = angle - idx as f32 * span;
    (offset >= PIE_SLOT_GAP / 2.0 && offset <= span - PIE_SLOT_GAP / 2.0)
        .then_some(idx.min(count - 1))
}

/// 构建环形扇区路径；`stroke_width` 为 `Some` 时返回描边路径，否则返回填充路径。
fn pie_sector_path(
    center_x: f32,
    center_y: f32,
    inner_r: f32,
    outer_r: f32,
    start: f32,
    end: f32,
    stroke_width: Option<f32>,
) -> Option<Path> {
    let mut builder = match stroke_width {
        Some(width) => PathBuilder::stroke(px(width)),
        None => PathBuilder::fill(),
    };
    let point_at = |radius: f32, angle: f32| {
        point(
            px(center_x + radius * angle.cos()),
            px(center_y + radius * angle.sin()),
        )
    };
    let large_arc = (end - start).abs() > std::f32::consts::PI;
    builder.move_to(point_at(outer_r, start));
    builder.arc_to(
        point(px(outer_r), px(outer_r)),
        px(0.),
        large_arc,
        true,
        point_at(outer_r, end),
    );
    builder.line_to(point_at(inner_r, end));
    builder.arc_to(
        point(px(inner_r), px(inner_r)),
        px(0.),
        large_arc,
        false,
        point_at(inner_r, start),
    );
    builder.close();
    builder.build().ok()
}

fn pie_pointer_path(center_x: f32, center_y: f32, angle: f32) -> Option<Path> {
    let mut builder = PathBuilder::stroke(px(2.0));
    builder.move_to(point(px(center_x), px(center_y)));
    builder.line_to(point(
        px(center_x + PIE_INNER_RADIUS * angle.cos()),
        px(center_y + PIE_INNER_RADIUS * angle.sin()),
    ));
    builder.build().ok()
}

impl<A: PickerActions> PickerView<A> {
    fn new(
        init: PickerInit,
        mut actions: A,
        is_host: bool,
        initially_visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let icons = cached_icons_into_images(init.initial_icons);
        // 冷启动预取已命中全部图标时不再后台重开数据库；预热宿主则复用已解码的 RenderImage。
        let need_icons = init.apps.iter().any(|a| !icons.contains_key(&a.id));
        let bg_rx = actions.start_icon_loader(need_icons);

        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入应用名、拼音或别名快速筛选…"));
        let focus_handle = cx.focus_handle();

        win_popup::configure_native_popup_window(window);
        if initially_visible {
            win_popup::show_and_focus_popup(window, init.window_position);
            search_input.focus_handle(cx).focus(window, cx);
        } else {
            win_popup::hide_popup(window);
        }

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

        let sub_activation = cx.observe_window_activation(window, |this, window, cx| {
            if !this.visible {
                return;
            }
            if window.is_window_active() {
                this.was_ever_active = true;
            } else if this.was_ever_active && this.shown_at.elapsed() > Duration::from_millis(120) {
                this.dismiss(window, cx);
            }
        });

        // 后台非阻塞流式接收图标与系统推荐元信息加载结果
        if let Some(rx) = bg_rx {
            Self::spawn_bg_receiver(rx, 1, cx);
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
            profiles: init.profiles,
            profile_picker_app: None,
            icons,
            theme: test_theme,
            layout: test_layout,
            window_position: init.window_position,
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
            pie_bounds: Rc::new(Cell::new(Bounds::default())),
            is_host,
            visible: initially_visible,
            shown_at: Instant::now(),
            was_ever_active: initially_visible && window.is_window_active(),
            _subscriptions: vec![sub, sub_activation],
            visible_cache: None,
            bg_generation: 1,
        }
    }

    fn spawn_bg_receiver(rx: Receiver<PickerBgEvent>, generation: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut rx = rx;
            loop {
                let (next_rx, ev) = cx
                    .background_executor()
                    .spawn(async move {
                        let ev = rx.recv().ok();
                        (rx, ev)
                    })
                    .await;
                rx = next_rx;
                let Some(ev) = ev else {
                    break;
                };
                let ok = this
                    .update(cx, |view, cx| {
                        // 丢弃来自上一次 Show 的迟到事件，避免旧目标元数据覆盖当前目标。
                        if view.bg_generation != generation {
                            return;
                        }
                        match ev {
                            PickerBgEvent::IconsLoaded { icons, .. } => {
                                view.extend_missing_icons(icons);
                            }
                            PickerBgEvent::MetadataLoaded {
                                file_peek,
                                win_recommended_paths,
                                win_recommended_names,
                                win_perceived_type,
                            } => {
                                if file_peek.is_some() {
                                    view.file_peek = file_peek;
                                }
                                if !win_recommended_paths.is_empty()
                                    || !win_recommended_names.is_empty()
                                    || win_perceived_type.is_some()
                                {
                                    view.win_recommended_paths = win_recommended_paths;
                                    view.win_recommended_names = win_recommended_names;
                                    view.win_perceived_type = win_perceived_type;
                                }
                                // 无论仅 file_peek 变化还是系统推荐到达，都必须让推荐缓存失效后重算。
                                view.visible_cache = None;
                            }
                            PickerBgEvent::Error(msg) => {
                                view.error_banner = Some(msg);
                            }
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_host {
            self.visible = false;
            self.was_ever_active = false;
            self.profile_picker_app = None;
            win_popup::hide_popup(window);
            cx.notify();
        } else {
            window.remove_window();
            cx.quit();
        }
    }

    /// 仅把当前尚未缓存的图标解码为 `RenderImage`，避免预热宿主机每次 Show 都重复创建纹理。
    fn extend_missing_icons(&mut self, icons: HashMap<String, CachedIcon>) {
        let missing: HashMap<String, CachedIcon> = icons
            .into_iter()
            .filter(|(app_id, _)| !self.icons.contains_key(app_id))
            .collect();
        if !missing.is_empty() {
            self.icons.extend(cached_icons_into_images(missing));
        }
    }

    /// 预热宿主模式下原位刷新目标文件与候选应用，保留已解码图标缓存并毫秒级唤醒浮层。
    fn reconfigure(
        &mut self,
        init: PickerInit,
        mut actions: A,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if init.theme != self.theme {
            apply_pylaios_theme(init.theme, cx);
            self.theme = init.theme;
        }
        if !init.initial_icons.is_empty() {
            self.extend_missing_icons(init.initial_icons);
        }
        // 应用集合未出现缺少图标的新 ID 时，无需再次打开 SQLite 重载并解码全部图标。
        let need_icons = init.apps.iter().any(|a| !self.icons.contains_key(&a.id));
        let bg_rx = actions.start_icon_loader(need_icons);
        self.actions = actions;
        self.target_title = init.target_title;
        self.target_subtitle = init.target_subtitle;
        self.target_ext = init.target_ext;
        self.target_count = init.target_count;
        self.apps = init.apps;
        self.profiles = init.profiles;
        self.profile_picker_app = None;
        self.layout = init.layout;
        self.window_position = init.window_position;
        self.elevate = init.elevate;
        self.remember_for_ext = false;
        self.show_all_apps = false;
        self.rule_banner = init.rule_banner;
        self.file_peek = init.file_peek;
        self.pinned_candidates = init.pinned_candidates;
        self.history_scores = init.history_scores;
        self.win_recommended_paths = init.win_recommended_paths;
        self.win_recommended_names = init.win_recommended_names;
        self.win_perceived_type = init.win_perceived_type;
        self.search_query.clear();
        self.search_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.selected_idx = 0;
        self.hovered_idx = None;
        self.last_click = None;
        self.error_banner = None;
        self.visible_cache = None;
        self.visible = true;
        self.shown_at = Instant::now();
        self.was_ever_active = false;
        self.bg_generation = self.bg_generation.wrapping_add(1);
        let generation = self.bg_generation;

        if let Some(rx) = bg_rx {
            Self::spawn_bg_receiver(rx, generation, cx);
        }

        win_popup::show_and_focus_popup(window, self.window_position);
        self.search_input.focus_handle(cx).focus(window, cx);
        cx.notify();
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

    fn profiles_for_app(&self, app: &AppEntry) -> Vec<(String, LaunchProfile)> {
        if app.id.starts_with("profile:") {
            return Vec::new();
        }
        self.profiles
            .iter()
            .filter(|(_, p)| app.matches_id(&p.app_id) || app.matches_name(&p.app_id))
            .map(|(k, p)| (k.clone(), p.clone()))
            .collect()
    }

    fn build_profile_choice(parent: &AppEntry, key: &str, profile: &LaunchProfile) -> AppEntry {
        let mut choice = parent.clone();
        choice.id = format!("profile:{key}");
        choice.name = format!("{} · {} [方案]", profile.label, parent.name);
        (choice.pinyin_full, choice.pinyin_abbr) = build_pinyin_keys(&choice.name);
        if !profile.args.is_empty() {
            choice.default_args = profile.args.clone();
        }
        choice
    }

    fn enter_profile_subview(&mut self, app: AppEntry, cx: &mut Context<Self>) {
        self.profile_picker_app = Some(app);
        self.visible_cache = None;
        self.selected_idx = 0;
        self.hovered_idx = None;
        cx.notify();
    }

    fn exit_profile_subview(&mut self, cx: &mut Context<Self>) {
        if self.profile_picker_app.take().is_some() {
            self.visible_cache = None;
            self.selected_idx = 0;
            self.hovered_idx = None;
            cx.notify();
        }
    }

    fn visible_apps(&mut self) -> Arc<PickerVisibleSet> {
        if let Some(visible) = &self.visible_cache {
            return visible.clone();
        }

        let q = self.search_query.trim();
        if let Some(parent) = self.profile_picker_app.clone() {
            let mut choices = vec![parent.clone()];
            for (key, prof) in self.profiles_for_app(&parent) {
                choices.push(Self::build_profile_choice(&parent, &key, &prof));
            }
            let apps = if q.is_empty() {
                choices
            } else {
                fuzzy_search_apps(&choices, q)
                    .into_iter()
                    .map(|m| m.app.clone())
                    .collect()
            };
            let visible = Arc::new(PickerVisibleSet {
                apps,
                rec_count: 0,
                other_count: 0,
                rec_ids: HashSet::new(),
                is_searching: !q.is_empty(),
            });
            self.visible_cache = Some(visible.clone());
            return visible;
        }

        let (recommended, others) = self.partition_apps();
        let rec_ids: HashSet<String> = recommended.iter().map(|a| a.id.clone()).collect();
        let rec_count = recommended.len();
        let other_count = others.len();

        if !q.is_empty() {
            let mut pool = recommended;
            pool.extend(others);
            let mut existing_ids: HashSet<String> = pool.iter().map(|a| a.id.clone()).collect();
            // 不克隆整份应用池：遍历原始候选，只追加尚未存在的启动方案行。
            let mut profile_choices = Vec::new();
            for app in &pool {
                for (key, prof) in self.profiles_for_app(app) {
                    let pid = format!("profile:{key}");
                    if existing_ids.insert(pid) {
                        profile_choices.push(Self::build_profile_choice(app, &key, &prof));
                    }
                }
            }
            pool.extend(profile_choices);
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
                self.dismiss(window, cx);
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
        let resolved_icon = self.icons.get(&app.id).or_else(|| {
            let key = app.id.strip_prefix("profile:")?;
            let prof = self.profiles.get(key)?;
            let parent = self
                .apps
                .iter()
                .find(|a| a.matches_id(&prof.app_id) || a.matches_name(&prof.app_id))?;
            self.icons.get(&parent.id)
        });
        let radius: f32 = if size >= 40.0 { 11.0 } else { 9.0 };
        let image_radius = (radius - 4.0).max(4.0);
        if let Some(icon) = resolved_icon {
            div()
                .size(px(size))
                .rounded(px(radius))
                .bg(pal.subtle_bg)
                .border_1()
                .border_color(pal.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(
                    img(icon.clone())
                        .size(px(size - 6.))
                        .rounded(px(image_radius)),
                )
                .into_any_element()
        } else {
            div()
                .size(px(size))
                .rounded(px(radius))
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
        let slots: Vec<AppEntry> = vis.apps.iter().take(PIE_MAX_SLOTS).cloned().collect();
        let slot_count = slots.len().max(1);
        let active_idx = self
            .hovered_idx
            .unwrap_or(self.selected_idx)
            .min(slots.len().saturating_sub(1));
        let active_app = slots.get(active_idx);
        let center = PIE_WHEEL_SIZE / 2.0;
        let node_w = 86.0_f32;
        let node_h = 46.0_f32;

        let click_ids: Vec<String> = slots.iter().map(|app| app.id.clone()).collect();
        let hover_bounds = self.pie_bounds.clone();
        let click_bounds = self.pie_bounds.clone();
        let paint_active = active_idx;
        let paint_pal = pal;

        let wheel_canvas = canvas(
            {
                let bounds_slot = self.pie_bounds.clone();
                move |bounds, _window, _cx| {
                    bounds_slot.set(bounds);
                }
            },
            move |bounds, (), window, _cx| {
                let center_x = bounds.origin.x.as_f32() + center;
                let center_y = bounds.origin.y.as_f32() + center;
                // 先绘制全部未激活扇区，再单独绘制激活扇区，避免相邻扇区描边相互覆盖。
                for i in 0..slot_count {
                    if i == paint_active {
                        continue;
                    }
                    let (start, end) = pie_sector_angles(i, slot_count);
                    if let Some(path) = pie_sector_path(
                        center_x,
                        center_y,
                        PIE_INNER_RADIUS,
                        PIE_OUTER_RADIUS,
                        start,
                        end,
                        None,
                    ) {
                        window.paint_path(path, paint_pal.surface_bg);
                    }
                    if let Some(stroke) = pie_sector_path(
                        center_x,
                        center_y,
                        PIE_INNER_RADIUS,
                        PIE_OUTER_RADIUS,
                        start,
                        end,
                        Some(1.25),
                    ) {
                        window.paint_path(stroke, paint_pal.border);
                    }
                }
                if active_idx < slot_count {
                    let (start, end) = pie_sector_angles(active_idx, slot_count);
                    let active_outer = PIE_OUTER_RADIUS + 3.0;
                    if let Some(path) = pie_sector_path(
                        center_x,
                        center_y,
                        PIE_INNER_RADIUS,
                        active_outer,
                        start,
                        end,
                        None,
                    ) {
                        window.paint_path(path, paint_pal.subtle_bg);
                    }
                    if let Some(stroke) = pie_sector_path(
                        center_x,
                        center_y,
                        PIE_INNER_RADIUS,
                        active_outer,
                        start,
                        end,
                        Some(1.5),
                    ) {
                        window.paint_path(stroke, paint_pal.primary_bg);
                    }
                    let mid = (start + end) / 2.0;
                    if let Some(pointer) = pie_pointer_path(center_x, center_y, mid) {
                        window.paint_path(pointer, paint_pal.primary_bg.opacity(0.65));
                    }
                }
            },
        )
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .size(px(PIE_WHEEL_SIZE));

        let mut wheel = div()
            .id("picker-pie-wheel")
            .relative()
            .size(px(PIE_WHEEL_SIZE))
            .cursor_pointer()
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _window, cx| {
                if let Some(idx) = pie_sector_hit_test(ev.position, hover_bounds.get(), slot_count)
                    && (this.selected_idx != idx || this.hovered_idx != Some(idx))
                {
                    this.selected_idx = idx;
                    this.hovered_idx = Some(idx);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                let Some(pos) = ev.mouse_position() else {
                    return;
                };
                if let Some(idx) = pie_sector_hit_test(pos, click_bounds.get(), slot_count)
                    && let Some(app_id) = click_ids.get(idx)
                {
                    this.handle_item_click(idx, app_id.clone(), true, window, cx);
                }
            }))
            .child(wheel_canvas);

        for (i, app) in slots.iter().enumerate() {
            let (start, end) = pie_sector_angles(i, slot_count);
            let mid = (start + end) / 2.0;
            let nx = center + PIE_LABEL_RADIUS * mid.cos() - node_w / 2.0;
            let ny = center + PIE_LABEL_RADIUS * mid.sin() - node_h / 2.0;
            let is_active = i == active_idx;

            wheel = wheel.child(
                div()
                    .absolute()
                    .left(px(nx))
                    .top(px(ny))
                    .w(px(node_w))
                    .h(px(node_h))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(3.))
                    .child(self.render_app_icon(app, 28.0, pal))
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(10.5))
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_active {
                                pal.ink_primary
                            } else {
                                pal.ink_secondary
                            })
                            .child(app.name.clone()),
                    ),
            );
        }

        let hub_pos = (PIE_WHEEL_SIZE - PIE_HUB_SIZE) / 2.0;
        let hub_subtitle = if vis.is_searching {
            format!("{} 个匹配", slots.len())
        } else if vis.rec_count == 0 || self.show_all_apps {
            format!("全部 {} 个应用", vis.apps.len())
        } else {
            format!("{} 个推荐", vis.rec_count)
        };
        wheel = wheel.child(
            div()
                .absolute()
                .left(px(hub_pos))
                .top(px(hub_pos))
                .size(px(PIE_HUB_SIZE))
                .rounded(px(PIE_HUB_SIZE / 2.0))
                .bg(pal.surface_bg)
                .border_1()
                .border_color(pal.border)
                .shadow_md()
                .px(px(8.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .when_some(active_app, |el, app| {
                    el.child(self.render_app_icon(app, 28.0, pal))
                })
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.ink_primary)
                        .truncate()
                        .child(
                            active_app
                                .map(|a| a.name.clone())
                                .unwrap_or_else(|| "无匹配".to_string()),
                        ),
                )
                .child(
                    div()
                        .text_size(px(9.5))
                        .text_color(pal.ink_muted)
                        .child(hub_subtitle),
                ),
        );

        let hint_label = if active_app.is_some() {
            format!("滑过扇区即指即开 · Alt+{} 直达", active_idx + 1)
        } else {
            "滑过扇区即指即开".to_string()
        };

        let mut wrapper = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.));

        if let Some(parent) = &self.profile_picker_app {
            wrapper = wrapper.child(
                div()
                    .w_full()
                    .child(self.render_profile_subview_bar(parent, pal, cx)),
            );
        }

        wrapper = wrapper.child(wheel).child(
            div()
                .text_size(px(10.5))
                .text_color(pal.ink_muted)
                .child(hint_label),
        );

        wrapper.into_any_element()
    }

    fn render_grid_layout(
        &self,
        vis: Arc<PickerVisibleSet>,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut col = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(10.));

        if let Some(parent) = &self.profile_picker_app {
            col = col.child(self.render_profile_subview_bar(parent, pal, cx));
        } else if !vis.is_searching {
            let ext_hint = if vis.rec_count == 0 {
                self.target_ext
                    .as_deref()
                    .map(|e| format!("暂无 {} 专属推荐 · 全部应用", ext_display_label(e)))
                    .unwrap_or_else(|| "暂无专属推荐 · 全部应用".to_string())
            } else {
                self.target_ext
                    .as_deref()
                    .map(|e| format!("为 {} 推荐", ext_display_label(e)))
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

        // 四列紧凑卡片网格（对齐原型 `.app-grid` 与 `.app-card`）。
        let visible_apps = vis.clone();
        let grid = uniform_list(
            "picker-grid-items",
            vis.apps.len().div_ceil(4),
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                range
                    .map(|row_idx| {
                        let mut row = div().w_full().h(px(106.)).pb(px(8.)).flex().gap(px(8.));
                        for column in 0..4 {
                            let i = row_idx * 4 + column;
                            let Some(app) = visible_apps.apps.get(i) else {
                                row = row.child(div().flex_1().min_w_0());
                                continue;
                            };
                            let is_sel = i == this.selected_idx;
                            let is_rec = visible_apps.rec_ids.contains(&app.id);
                            let prof_cnt = if this.profile_picker_app.is_none() {
                                this.profiles_for_app(app).len()
                            } else {
                                0
                            };
                            let app_for_prof = app.clone();
                            let app_id = app.id.clone();
                            let shortcut_tag = (i < 9).then(|| format!("{}", i + 1));

                            row = row.child(
                                div()
                                    .id(("grid-app", i))
                                    .relative()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .rounded(px(12.))
                                    .px(px(8.))
                                    .pt(px(11.))
                                    .pb(px(9.))
                                    .bg(if is_sel { pal.subtle_bg } else { pal.page_bg })
                                    .border_1()
                                    .border_color(if is_sel { pal.primary_bg } else { pal.page_bg })
                                    .hover(|s| {
                                        s.bg(pal.hover_bg).border_color(if is_sel {
                                            pal.primary_bg
                                        } else {
                                            pal.accent_border
                                        })
                                    })
                                    .active(|s| s.bg(pal.subtle_bg).opacity(0.88))
                                    .cursor_pointer()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(7.))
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
                                                .top(px(6.))
                                                .left(px(6.))
                                                .min_w(px(17.))
                                                .h(px(17.))
                                                .px(px(4.))
                                                .rounded(px(5.))
                                                .bg(if is_sel {
                                                    pal.primary_bg
                                                } else {
                                                    pal.subtle_bg
                                                })
                                                .border_1()
                                                .border_color(if is_sel {
                                                    pal.primary_bg
                                                } else {
                                                    pal.border
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_size(px(9.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if is_sel {
                                                    pal.primary_fg
                                                } else {
                                                    pal.ink_muted
                                                })
                                                .child(sc),
                                        )
                                    })
                                    .when(prof_cnt > 0, |el| {
                                        el.child(
                                            div()
                                                .id(("grid-app-profiles", i))
                                                .absolute()
                                                .top(px(6.))
                                                .right(px(6.))
                                                .px(px(4.))
                                                .py(px(1.))
                                                .rounded(px(5.))
                                                .bg(pal.success_bg)
                                                .hover(|s| s.opacity(0.85))
                                                .cursor_pointer()
                                                .text_size(px(9.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(pal.success_text)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.enter_profile_subview(
                                                        app_for_prof.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child(format!("{prof_cnt} 方案")),
                                        )
                                    })
                                    .when(prof_cnt == 0 && this.show_all_apps && is_rec, |el| {
                                        el.child(
                                            div()
                                                .absolute()
                                                .top(px(6.))
                                                .right(px(6.))
                                                .px(px(4.))
                                                .py(px(1.))
                                                .rounded(px(5.))
                                                .bg(pal.subtle_bg)
                                                .text_size(px(9.))
                                                .text_color(pal.ink_muted)
                                                .child("推荐"),
                                        )
                                    })
                                    .child(this.render_app_icon(app, 42.0, pal))
                                    .child(
                                        div()
                                            .w_full()
                                            .text_center()
                                            .text_size(px(12.5))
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

    fn render_profile_subview_bar(
        &self,
        parent: &AppEntry,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .px(px(4.))
            .pb(px(4.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("profile-subview-back")
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(6.))
                    .bg(pal.subtle_bg)
                    .hover(|s| s.bg(pal.hover_bg))
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.ink_primary)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.exit_profile_subview(cx);
                    }))
                    .child(format!("← 返回 · 「{}」启动方案", parent.name)),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(pal.ink_muted)
                    .child("按 ← 或 Esc 返回"),
            )
            .into_any_element()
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

        if let Some(parent) = &self.profile_picker_app {
            list = list.child(self.render_profile_subview_bar(parent, pal, cx));
        } else if !vis.is_searching {
            let ext_hint = if vis.rec_count == 0 {
                self.target_ext
                    .as_deref()
                    .map(|e| format!("暂无 {} 专属推荐 · 全部应用", ext_display_label(e)))
                    .unwrap_or_else(|| "暂无专属推荐 · 全部应用".to_string())
            } else {
                self.target_ext
                    .as_deref()
                    .map(|e| format!("为 {} 推荐", ext_display_label(e)))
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
                            let prof_count = if this.profile_picker_app.is_none() {
                                this.profiles_for_app(app).len()
                            } else {
                                0
                            };
                            let app_for_prof = app.clone();
                            let subtitle = if this.profile_picker_app.is_some() {
                                if app.id.starts_with("profile:") {
                                    if app.default_args.is_empty() {
                                        "自定义启动方案（无额外参数）".to_string()
                                    } else {
                                        format!("参数: {}", app.default_args.join(" "))
                                    }
                                } else {
                                    "默认启动方式".to_string()
                                }
                            } else {
                                app.exec_path.to_string_lossy().into_owned()
                            };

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
                                                .child(subtitle),
                                        ),
                                )
                                .when(prof_count > 0, |el| {
                                    el.child(
                                        div()
                                            .id(("list-prof", i))
                                            .px(px(7.))
                                            .py(px(3.))
                                            .rounded(px(6.))
                                            .bg(pal.accent_bg)
                                            .hover(|s| s.opacity(0.82))
                                            .cursor_pointer()
                                            .tooltip(|window, cx| {
                                                pylaios_tooltip(
                                                    "查看并选择此应用的启动方案（快捷键 →）",
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.accent_text)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.enter_profile_subview(
                                                    app_for_prof.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child(format!("{prof_count} 方案 ▸")),
                                    )
                                })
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
        if self.layout == PickerLayout::Pie
            && self.profile_picker_app.is_none()
            && !vis.apps.is_empty()
            && self.selected_idx >= vis.apps.len().min(PIE_MAX_SLOTS)
        {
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
                    if this.profile_picker_app.is_some() {
                        this.exit_profile_subview(cx);
                        return;
                    }
                    this.dismiss(window, cx);
                    return;
                }
                if key == "left" && this.profile_picker_app.is_some() {
                    this.exit_profile_subview(cx);
                    return;
                }
                let vis = this.visible_apps();
                if vis.apps.is_empty() {
                    return;
                }
                if key == "right"
                    && this.profile_picker_app.is_none()
                    && let Some(app) = vis.apps.get(this.selected_idx)
                    && !this.profiles_for_app(app).is_empty()
                {
                    this.enter_profile_subview(app.clone(), cx);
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
                    "down" | "up" => {
                        let in_profile = this.profile_picker_app.is_some();
                        let is_pie = this.layout == PickerLayout::Pie && !in_profile;
                        let is_grid = this.layout == PickerLayout::Grid && !in_profile;
                        let nav_len = if is_pie {
                            vis.apps.len().min(PIE_MAX_SLOTS)
                        } else {
                            vis.apps.len()
                        };
                        let step = if is_grid { 4.min(nav_len) } else { 1 };
                        if key == "down" {
                            this.selected_idx = (this.selected_idx + step) % nav_len;
                        } else {
                            this.selected_idx = (this.selected_idx + nav_len - step) % nav_len;
                        }
                        this.hovered_idx = None;
                        cx.notify();
                    }
                    "left" | "right"
                        if this.layout == PickerLayout::Grid
                            && this.profile_picker_app.is_none() =>
                    {
                        let nav_len = vis.apps.len();
                        this.selected_idx = if key == "right" {
                            (this.selected_idx + 1) % nav_len
                        } else {
                            (this.selected_idx + nav_len - 1) % nav_len
                        };
                        this.hovered_idx = None;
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
                        Animation::new(Duration::from_millis(90))
                            .with_easing(ease_out_cubic)
                            .with_max_fps(60.0),
                        |el, t| el.opacity(0.72 + 0.28 * t),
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
                                                                .child(ext_display_label(&ext)),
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
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.dismiss(window, cx);
                                            }))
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
                    } else if self.profile_picker_app.is_some() {
                        self.render_list_layout(vis.clone(), pal, cx)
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
                                                    let label = ext_display_label(&ext);
                                                    move |window, cx| {
                                                        pylaios_tooltip(
                                                            format!(
                                                                "保存后此类 {label} 下次将直接用所选应用打开"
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
                                                        .child(format!(
                                                            "记住 {}",
                                                            ext_display_label(&ext)
                                                        )),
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
                                                    "以管理员身份启动所选应用",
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
                                                    this.dismiss(window, cx);
                                                }
                                            }))
                                            .child("系统默认方式"),
                                    ),
                            ),
                    ),
            )
    }
}

/// 按实际主题（支持 `PYLAIOS_TEST_THEME` 覆盖）创建并展示选择器浮层。
fn open_picker_window<A: PickerActions>(init: PickerInit, actions: A, cx: &mut gpui_kit::App) {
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

    let bounds = Bounds::centered(None, size(px(624.), px(540.)), cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Pylaios — 选择打开方式".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: true,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    };

    let pair = (init, actions);
    gpui_kit::open_window(opts, cx, move |window, cx| {
        let (init, actions) = pair;
        cx.new(|cx| PickerView::new(init, actions, false, true, window, cx))
    })
    .detach_and_log_err(cx);
}

/// 启动 GPUI 选择器独立浮层窗口（回退模式：当预热宿主未运行时使用）。
pub fn run_picker_window<A: PickerActions>(init: PickerInit, actions: A) -> Result<(), String> {
    gpui_kit::application()
        .with_assets(PylaiosAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
            open_picker_window(init, actions, cx);
        });
    Ok(())
}

/// 启动选择器独立浮层，并在 GPUI 平台（Direct3D/DirectWrite）初始化期间于后台线程并行准备初始数据。
/// 这样冷启动关键路径只等待「平台初始化」与「数据准备」中较慢的一个，而不是两者串行相加。
pub fn run_picker_window_deferred<A, F>(loader: F) -> Result<(), String>
where
    A: PickerActions + Send + 'static,
    F: FnOnce() -> Result<(PickerInit, A), String> + Send + 'static,
{
    let payload = std::thread::spawn(loader);
    let error_slot: Arc<std::sync::Mutex<Option<String>>> = Arc::new(std::sync::Mutex::new(None));
    let error_writer = Arc::clone(&error_slot);

    gpui_kit::application()
        .with_assets(PylaiosAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
            match payload.join() {
                Ok(Ok((init, actions))) => open_picker_window(init, actions, cx),
                Ok(Err(err)) => {
                    if let Ok(mut slot) = error_writer.lock() {
                        *slot = Some(err);
                    }
                    cx.quit();
                }
                Err(_) => {
                    if let Ok(mut slot) = error_writer.lock() {
                        *slot = Some("准备选择器初始数据时后台线程异常退出".to_string());
                    }
                    cx.quit();
                }
            }
        });

    match error_slot.lock() {
        Ok(slot) => slot.clone().map_or(Ok(()), Err),
        Err(_) => Err("读取选择器启动错误状态失败".to_string()),
    }
}

/// 启动常驻预热 GPUI 选择器宿主：提前完成 Direct3D/DirectWrite/图标缓存初始化并隐藏待命，
/// 收到 `PickerHostCommand::Show` 后原位刷新数据并毫秒级弹出。
pub fn run_picker_host_window<A: PickerActions + Send>(
    initial_init: PickerInit,
    initial_actions: A,
    cmd_rx: Receiver<PickerHostCommand<A>>,
) -> Result<(), String> {
    let theme = initial_init.theme;
    let init_cell = std::cell::RefCell::new(Some((initial_init, initial_actions, cmd_rx)));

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
                focus: false,
                show: false,
                kind: WindowKind::PopUp,
                is_movable: true,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Opaque,
                ..Default::default()
            };

            let triple = init_cell.borrow_mut().take();
            gpui_kit::open_window(opts, cx, move |window, cx| {
                let (init, actions, cmd_rx) = triple.expect("picker host init taken once");
                let view = cx.new(|cx| PickerView::new(init, actions, true, false, window, cx));
                let weak_view = view.downgrade();
                let window_handle = window.window_handle();

                cx.spawn(async move |cx| {
                    let mut rx = cmd_rx;
                    loop {
                        let (next_rx, cmd) = cx
                            .background_executor()
                            .spawn(async move {
                                let cmd = rx.recv().ok();
                                (rx, cmd)
                            })
                            .await;
                        rx = next_rx;
                        match cmd {
                            Some(PickerHostCommand::Show(next_init, next_actions)) => {
                                let _ = cx.update_window(window_handle, |_, window, cx| {
                                    let _ = weak_view.update(cx, |v, cx| {
                                        v.reconfigure(*next_init, next_actions, window, cx);
                                    });
                                });
                            }
                            Some(PickerHostCommand::Shutdown) | None => {
                                let _ = cx.update_window(window_handle, |_, window, cx| {
                                    window.remove_window();
                                    cx.quit();
                                });
                                break;
                            }
                        }
                    }
                })
                .detach();

                view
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
            category: "其他".into(),
            category_manual: false,
            updated_at: 0,
        }
    }

    #[::core::prelude::v1::test]
    fn explicit_candidates_are_not_truncated_to_six() {
        let apps: Vec<_> = (0..9)
            .map(|i| mock_app(&format!("app:{i}"), "App", "app.exe"))
            .collect();
        let pinned = apps.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        let ctx = RecommendContext {
            target_ext: None,
            file_peek: None,
            pinned_candidates: &pinned,
            history_scores: &HashMap::new(),
            win_recommended_names: &[],
            win_recommended_paths: &[],
            win_perceived_type: None,
        };
        assert_eq!(score_and_partition_apps(&apps, &ctx).0.len(), 9);
    }

    #[::core::prelude::v1::test]
    fn category_bonus_only_on_cold_start_below_explicit_rules() {
        let mut custom = mock_app("app:custom", "Alpha", "alpha.exe");
        custom.category = "代码与文本/编辑器".into();
        let apps = [custom, mock_app("app:pin", "Beta", "beta.exe")];
        let mut ctx = RecommendContext {
            target_ext: Some("rs"),
            file_peek: None,
            pinned_candidates: &["app:pin".into()],
            history_scores: &HashMap::new(),
            win_recommended_names: &[],
            win_recommended_paths: &[],
            win_perceived_type: None,
        };
        let (rec, _) = score_and_partition_apps(&apps, &ctx);
        assert_eq!(rec, [apps[1].clone(), apps[0].clone()]);
        let hist = HashMap::from([("app:pin".to_string(), 1.0)]);
        ctx.history_scores = &hist;
        assert_eq!(score_and_partition_apps(&apps, &ctx).0.len(), 1);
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

    #[::core::prelude::v1::test]
    fn folder_pseudo_ext_labels_and_recommends_directory_tools() {
        assert_eq!(ext_display_label("folder"), "文件夹");
        assert_eq!(ext_display_label("rs"), ".rs");
        assert_eq!(
            classify_file_category("folder", None, None),
            FileCategory::Directory
        );

        let apps = vec![
            mock_app("app:wt", "Windows Terminal", r"C:\Apps\wt.exe"),
            mock_app("app:vlc", "VLC Media Player", r"C:\Apps\vlc.exe"),
        ];
        let empty_hist = HashMap::new();
        let (rec, _) = score_and_partition_apps(
            &apps,
            &RecommendContext {
                target_ext: Some("folder"),
                file_peek: None,
                pinned_candidates: &[],
                history_scores: &empty_hist,
                win_recommended_paths: &[],
                win_recommended_names: &[],
                win_perceived_type: None,
            },
        );
        assert_eq!(rec.len(), 1);
        assert_eq!(rec[0].id, "app:wt");
    }

    #[::core::prelude::v1::test]
    fn pie_hit_test_matches_sector_midpoints_and_rejects_gaps() {
        let bounds = Bounds::new(
            point(px(10.), px(20.)),
            size(px(PIE_WHEEL_SIZE), px(PIE_WHEEL_SIZE)),
        );
        let center_x = 10.0 + PIE_WHEEL_SIZE / 2.0;
        let center_y = 20.0 + PIE_WHEEL_SIZE / 2.0;
        for count in [2usize, 4, 8] {
            let span = std::f32::consts::TAU / count as f32;
            for i in 0..count {
                let (start, end) = pie_sector_angles(i, count);
                let mid = (start + end) / 2.0;
                let midpoint = point(
                    px(center_x + PIE_LABEL_RADIUS * mid.cos()),
                    px(center_y + PIE_LABEL_RADIUS * mid.sin()),
                );
                assert_eq!(pie_sector_hit_test(midpoint, bounds, count), Some(i));

                let boundary = i as f32 * span - std::f32::consts::FRAC_PI_2;
                let gap = point(
                    px(center_x + PIE_LABEL_RADIUS * boundary.cos()),
                    px(center_y + PIE_LABEL_RADIUS * boundary.sin()),
                );
                assert_eq!(pie_sector_hit_test(gap, bounds, count), None);
            }
        }
        assert_eq!(
            pie_sector_hit_test(point(px(center_x), px(center_y)), bounds, 8),
            None
        );
        assert_eq!(
            pie_sector_hit_test(
                point(px(center_x + PIE_OUTER_RADIUS + 8.0), px(center_y)),
                bounds,
                8
            ),
            None
        );
    }

    #[::core::prelude::v1::test]
    fn pie_sector_paths_build_for_single_and_full_wheels() {
        for count in [1usize, 2, 8] {
            for i in 0..count {
                let (start, end) = pie_sector_angles(i, count);
                assert!(
                    pie_sector_path(
                        0.0,
                        0.0,
                        PIE_INNER_RADIUS,
                        PIE_OUTER_RADIUS,
                        start,
                        end,
                        None,
                    )
                    .is_some()
                );
                assert!(
                    pie_sector_path(
                        0.0,
                        0.0,
                        PIE_INNER_RADIUS,
                        PIE_OUTER_RADIUS,
                        start,
                        end,
                        Some(1.25),
                    )
                    .is_some()
                );
            }
        }
        assert!(pie_pointer_path(0.0, 0.0, 0.0).is_some());
    }
}
