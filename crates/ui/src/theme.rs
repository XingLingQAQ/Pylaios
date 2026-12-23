use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Theme, ThemeMode as GpuiThemeMode};
use gpui_kit::{
    AnyElement, AnyView, App, Hsla, InteractiveElement as _, IntoElement as _, RenderImage,
    SharedString, Styled as _, TimedTransformation, Transformation, Window, px, rgb, rgba, svg,
};
use image::{Frame, ImageFormat, RgbaImage};
use pylaios_core::ThemeMode;
use pylaios_discovery::{CachedIcon, MAX_ICON_DIMENSION};
use smallvec::smallvec;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

// Only icons referenced by the UI plus the component's small default bundle are embedded.
gpui_kit::assets::icon_assets!(
    PylaiosLucideAssets,
    [
        AppWindow,
        ArrowLeft,
        Check,
        CircleX,
        Clock,
        Compass,
        Copy,
        FileArchive,
        FileCode,
        FileText,
        Film,
        FolderOpen,
        GitBranch,
        LayoutGrid,
        List,
        Minus,
        Monitor,
        Moon,
        Pencil,
        Play,
        Plus,
        RefreshCw,
        Search,
        Settings,
        Shield,
        Sparkles,
        Square,
        Sun,
        Wand,
        X,
    ]
);

#[derive(Clone, Copy, Default)]
pub struct PylaiosAssets;

impl gpui_kit::AssetSource for PylaiosAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(asset) = PylaiosLucideAssets.load(path)? {
            return Ok(Some(asset));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<gpui_kit::SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(PylaiosLucideAssets.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// 编译期嵌入的 64×64 Pylaios 品牌图标。
const BRAND_ICON_PNG: &[u8] = include_bytes!("../../../assets/pylaios-icon-64.png");

/// 将 RGBA8 字节流转换为 GPUI 所需的 BGRA8 `RenderImage`。
pub fn rgba_to_render_image(
    rgba_bytes: &[u8],
    width: u32,
    height: u32,
) -> Option<Arc<RenderImage>> {
    rgba_vec_to_render_image(rgba_bytes.to_vec(), width, height)
}

fn rgba_vec_to_render_image(
    mut rgba_bytes: Vec<u8>,
    width: u32,
    height: u32,
) -> Option<Arc<RenderImage>> {
    if width == 0
        || height == 0
        || width > MAX_ICON_DIMENSION
        || height > MAX_ICON_DIMENSION
        || rgba_bytes.len()
            != (width as usize)
                .saturating_mul(height as usize)
                .saturating_mul(4)
    {
        return None;
    }
    for pixel in rgba_bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let img = RgbaImage::from_raw(width, height, rgba_bytes)?;
    Some(Arc::new(RenderImage::new(smallvec![Frame::new(img)])))
}

/// 加载内嵌 Pylaios 品牌图标。
pub fn load_brand_icon() -> Option<Arc<RenderImage>> {
    let decoded = image::load_from_memory_with_format(BRAND_ICON_PNG, ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let (w, h) = decoded.dimensions();
    rgba_to_render_image(decoded.as_raw(), w, h)
}

/// 批量将 SQLite / Shell 提取出的 RGBA8 缓存图标转为 GPUI `RenderImage`。
pub fn cached_icons_to_images(
    icons: &HashMap<String, CachedIcon>,
) -> HashMap<String, Arc<RenderImage>> {
    let mut out = HashMap::with_capacity(icons.len());
    for (app_id, icon) in icons {
        if let Some(img) = rgba_to_render_image(&icon.rgba, icon.width, icon.height) {
            out.insert(app_id.clone(), img);
        }
    }
    out
}

/// 消费 RGBA 缓存，原地转换成 RenderImage，避免同时保留两份完整像素图。
pub fn cached_icons_into_images(
    icons: HashMap<String, CachedIcon>,
) -> HashMap<String, Arc<RenderImage>> {
    let mut out = HashMap::with_capacity(icons.len());
    for (app_id, icon) in icons {
        if let Some(img) = rgba_vec_to_render_image(icon.rgba, icon.width, icon.height) {
            out.insert(app_id, img);
        }
    }
    out
}

/// 读取 Windows 11 系统浅色/深色应用主题（`AppsUseLightTheme == 0` 表示深色模式）。
#[cfg(windows)]
pub fn detect_system_dark_mode() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;

    let mut value: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut std::ffi::c_void),
            Some(&mut size),
        )
    };
    status.is_ok() && value == 0
}

#[cfg(not(windows))]
pub fn detect_system_dark_mode() -> bool {
    false
}

/// 将用户配置的主题模式解析为实际明暗状态。
pub fn resolve_is_dark(mode: ThemeMode) -> bool {
    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => detect_system_dark_mode(),
    }
}

/// 初始化并应用 Pylaios GPUI 主题（现代极简纯白 / 中性灰黑暗色，去蓝、克制高对比、极细半透明滚动条）。
pub fn apply_pylaios_theme(mode: ThemeMode, cx: &mut App) {
    let dark = resolve_is_dark(mode);
    Theme::change(
        if dark {
            GpuiThemeMode::Dark
        } else {
            GpuiThemeMode::Light
        },
        None,
        cx,
    );

    let theme = Theme::global_mut(cx);
    theme.radius = px(8.);
    theme.radius_lg = px(12.);
    theme.window_radius = px(12.);
    theme.shadow = false;

    let c = &mut theme.colors;
    if dark {
        c.background = rgb(0x131316).into();
        c.foreground = rgb(0xF4F4F5).into();
        c.title_bar = rgb(0x131316).into();
        c.title_bar_border = rgb(0x222227).into();
        c.sidebar = rgb(0x0E0E11).into();
        c.sidebar_border = rgb(0x232328).into();
        c.border = rgb(0x27272D).into();
        c.window_border = rgb(0x27272D).into();
        c.input = rgb(0x2C2C33).into();
        c.primary = rgb(0xF4F4F5).into();
        c.primary_hover = rgb(0xE4E4E7).into();
        c.primary_active = rgb(0xD4D4D8).into();
        c.primary_foreground = rgb(0x09090B).into();
        c.button_primary = rgb(0xF4F4F5).into();
        c.button_primary_hover = rgb(0xE4E4E7).into();
        c.button_primary_active = rgb(0xD4D4D8).into();
        c.button_primary_foreground = rgb(0x09090B).into();
        c.button = rgb(0x1B1B20).into();
        c.button_hover = rgb(0x26262C).into();
        c.button_active = rgb(0x2E2E35).into();
        c.button_foreground = rgb(0xF4F4F5).into();
        c.secondary = rgb(0x1E1E23).into();
        c.secondary_hover = rgb(0x27272E).into();
        c.secondary_active = rgb(0x303038).into();
        c.secondary_foreground = rgb(0xF4F4F5).into();
        c.accent = rgb(0x222228).into();
        c.accent_foreground = rgb(0xF4F4F5).into();
        c.muted = rgb(0x1C1C21).into();
        c.muted_foreground = rgb(0x8B8B95).into();
        c.popover = rgb(0x232329).into();
        c.popover_foreground = rgb(0xF4F4F5).into();
        c.ring = rgb(0x3F3F46).into();
        c.switch = rgb(0x3F3F46).into();
        c.switch_thumb = rgb(0xFFFFFF).into();
        c.scrollbar = rgba(0x00000000).into();
        c.scrollbar_thumb = rgba(0xFFFFFF24).into();
        c.scrollbar_thumb_hover = rgba(0xFFFFFF4D).into();
    } else {
        c.background = rgb(0xFFFFFF).into();
        c.foreground = rgb(0x09090B).into();
        c.title_bar = rgb(0xFFFFFF).into();
        c.title_bar_border = rgb(0xF0F0F2).into();
        c.sidebar = rgb(0xFAFAFA).into();
        c.sidebar_border = rgb(0xE8E8EC).into();
        c.border = rgb(0xE8E8EC).into();
        c.window_border = rgb(0xE8E8EC).into();
        c.input = rgb(0xE4E4E7).into();
        c.primary = rgb(0x18181B).into();
        c.primary_hover = rgb(0x27272A).into();
        c.primary_active = rgb(0x09090B).into();
        c.primary_foreground = rgb(0xFFFFFF).into();
        c.button_primary = rgb(0x18181B).into();
        c.button_primary_hover = rgb(0x27272A).into();
        c.button_primary_active = rgb(0x09090B).into();
        c.button_primary_foreground = rgb(0xFFFFFF).into();
        c.button = rgb(0xFFFFFF).into();
        c.button_hover = rgb(0xF4F4F5).into();
        c.button_active = rgb(0xEAEAEE).into();
        c.button_foreground = rgb(0x18181B).into();
        c.secondary = rgb(0xF4F4F5).into();
        c.secondary_hover = rgb(0xECECEF).into();
        c.secondary_active = rgb(0xE4E4E7).into();
        c.secondary_foreground = rgb(0x18181B).into();
        c.accent = rgb(0xF4F4F5).into();
        c.accent_foreground = rgb(0x18181B).into();
        c.muted = rgb(0xF4F4F5).into();
        c.muted_foreground = rgb(0x71717A).into();
        c.popover = rgb(0xFFFFFF).into();
        c.popover_foreground = rgb(0x09090B).into();
        c.ring = rgb(0xD4D4D8).into();
        c.switch = rgb(0xD4D4D8).into();
        c.switch_thumb = rgb(0xFFFFFF).into();
        c.scrollbar = rgba(0x00000000).into();
        c.scrollbar_thumb = rgba(0x18181B24).into();
        c.scrollbar_thumb_hover = rgba(0x18181B52).into();
    }
}

/// 平滑的 Cubic-Out 缓动曲线（比 Quint 更舒展，桌面端转场清晰顺滑）。
pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

/// 轻微回弹的 Back-Out 缓动曲线（适合 Toast、徽章与卡片弹出）。
pub fn ease_out_back(t: f32) -> f32 {
    let c1 = 1.35_f32;
    let c3 = c1 + 1.0;
    let x = t.clamp(0.0, 1.0) - 1.0;
    1.0 + c3 * x * x * x + c1 * x * x
}

/// 渲染统一尺寸与颜色的 Lucide 矢量图标。
pub fn lucide_icon(name: LucideIcon, size_px: f32, color: Hsla) -> AnyElement {
    svg()
        .path(name.path())
        .size(px(size_px))
        .text_color(color)
        .flex_shrink_0()
        .into_any_element()
}

/// 渲染持续旋转的 Lucide 矢量图标（GPU 变换，无布局抖动，用于扫描/加载中状态）。
pub fn lucide_icon_spin(name: LucideIcon, size_px: f32, color: Hsla) -> AnyElement {
    svg()
        .path(name.path())
        .size(px(size_px))
        .text_color(color)
        .with_timed_transformation(TimedTransformation::rotation(
            std::time::Duration::from_millis(850),
            Transformation::default(),
        ))
        .flex_shrink_0()
        .into_any_element()
}

/// 渲染带组悬停变色的 Lucide 矢量图标（显式着默认色，悬停父级 group 时切换为高亮色）。
pub fn lucide_icon_hover(
    name: LucideIcon,
    size_px: f32,
    default_color: Hsla,
    group_name: impl Into<SharedString>,
    hover_color: Hsla,
) -> AnyElement {
    svg()
        .path(name.path())
        .size(px(size_px))
        .text_color(default_color)
        .group_hover(group_name, move |s| s.text_color(hover_color))
        .flex_shrink_0()
        .into_any_element()
}

/// 构建统一风格、随主题自动切换明暗配色的 Tooltip 视图。
pub fn pylaios_tooltip(
    text: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    Tooltip::new(text.into())
        .text_xs()
        .px(px(8.))
        .py(px(3.))
        .rounded(px(6.))
        .build(window, cx)
}

/// Pylaios 语义色板（纯白极简亮色 / 中性灰黑暗色，严格零廉价蓝底）。
#[derive(Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub sidebar_bg: Hsla,
    pub page_bg: Hsla,
    pub surface_bg: Hsla,
    pub subtle_bg: Hsla,
    pub hover_bg: Hsla,
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub primary_bg: Hsla,
    pub primary_fg: Hsla,
    pub accent_bg: Hsla,
    pub accent_border: Hsla,
    pub accent_text: Hsla,
    pub success_bg: Hsla,
    pub success_text: Hsla,
    pub success_dot: Hsla,
    pub warning_bg: Hsla,
    pub warning_text: Hsla,
    pub warning_border: Hsla,
    pub error_bg: Hsla,
    pub error_text: Hsla,
    pub ink_primary: Hsla,
    pub ink_secondary: Hsla,
    pub ink_muted: Hsla,
}

pub fn palette(mode: ThemeMode) -> Palette {
    if resolve_is_dark(mode) {
        Palette {
            is_dark: true,
            sidebar_bg: rgb(0x0E0E11).into(),
            page_bg: rgb(0x131316).into(),
            surface_bg: rgb(0x18181C).into(),
            subtle_bg: rgb(0x202025).into(),
            hover_bg: rgb(0x26262C).into(),
            border: rgb(0x28282F).into(),
            border_subtle: rgb(0x202026).into(),
            primary_bg: rgb(0xF4F4F5).into(),
            primary_fg: rgb(0x09090B).into(),
            accent_bg: rgb(0x232329).into(),
            accent_border: rgb(0x52525B).into(),
            accent_text: rgb(0xF4F4F5).into(),
            success_bg: rgb(0x0E2417).into(),
            success_text: rgb(0x4ADE80).into(),
            success_dot: rgb(0x22C55E).into(),
            warning_bg: rgb(0x261F0D).into(),
            warning_text: rgb(0xFACC15).into(),
            warning_border: rgb(0x4D3C12).into(),
            error_bg: rgb(0x2B1215).into(),
            error_text: rgb(0xF87171).into(),
            ink_primary: rgb(0xF4F4F5).into(),
            ink_secondary: rgb(0xD4D4D8).into(),
            ink_muted: rgb(0x8B8B95).into(),
        }
    } else {
        Palette {
            is_dark: false,
            sidebar_bg: rgb(0xFAFAFA).into(),
            page_bg: rgb(0xFFFFFF).into(),
            surface_bg: rgb(0xFFFFFF).into(),
            subtle_bg: rgb(0xF4F4F5).into(),
            hover_bg: rgb(0xF4F4F5).into(),
            border: rgb(0xEBEBEF).into(),
            border_subtle: rgb(0xF2F2F5).into(),
            primary_bg: rgb(0x18181B).into(),
            primary_fg: rgb(0xFFFFFF).into(),
            accent_bg: rgb(0xF4F4F5).into(),
            accent_border: rgb(0xD4D4D8).into(),
            accent_text: rgb(0x18181B).into(),
            success_bg: rgb(0xF0FDF4).into(),
            success_text: rgb(0x15803D).into(),
            success_dot: rgb(0x22C55E).into(),
            warning_bg: rgb(0xFEFCE8).into(),
            warning_text: rgb(0xA16207).into(),
            warning_border: rgb(0xFEF08A).into(),
            error_bg: rgb(0xFEF2F2).into(),
            error_text: rgb(0xDC2626).into(),
            ink_primary: rgb(0x09090B).into(),
            ink_secondary: rgb(0x3F3F46).into(),
            ink_muted: rgb(0x71717A).into(),
        }
    }
}

/// 将 Unix 秒级时间戳格式化为简洁的中文相对时间。
pub fn format_unix_relative(ts: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let diff = now.saturating_sub(ts);
    if diff < 60 {
        "刚刚".to_string()
    } else if diff < 3_600 {
        format!("{} 分钟前", diff / 60)
    } else if diff < 86_400 {
        format!("{} 小时前", diff / 3_600)
    } else {
        format!("{} 天前", diff / 86_400)
    }
}

/// 缩略展示 SHA-256 指纹（用于可信目录校验）。
pub fn format_sha256_short(hex: &str) -> String {
    if hex.len() <= 16 {
        hex.to_string()
    } else {
        format!("{}…{}", &hex[..8], &hex[hex.len() - 6..])
    }
}
