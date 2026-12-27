use std::collections::BTreeSet;
use std::path::Path;

pub const CODE: &str = "代码与文本";
pub const BROWSER: &str = "浏览器";
pub const OFFICE: &str = "办公与文档";
pub const MEDIA: &str = "影音媒体";
pub const IMAGE: &str = "图像与设计";
pub const TOOLS: &str = "压缩与工具";
pub const OTHER: &str = "其他";
pub const BUILTINS: [&str; 7] = [CODE, BROWSER, OFFICE, MEDIA, IMAGE, TOOLS, OTHER];
pub const FOLDER_PSEUDO_EXT: &str = "folder";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownAppRule {
    pub canonical_name: &'static str,
    pub category: &'static str,
    pub aliases: &'static [&'static str],
}

/// 内置常见应用规范化字典：解决裸 exe 缩写（如 `wt`、`mspaint`、`7zFM`、`wmplayer`）
/// 以及无文件关联的常见效率/AI/开发应用缺少友好名称、搜索别名或分类的问题。
pub fn lookup_known_app(name: &str, path: &Path) -> Option<KnownAppRule> {
    let exe_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let name_lower = name.trim().to_ascii_lowercase();

    const RULES: &[(&[&str], KnownAppRule)] = &[
        // 终端与代码/文本
        (
            &["wt", "windowsterminal"],
            KnownAppRule {
                canonical_name: "Windows Terminal",
                category: CODE,
                aliases: &["wt", "terminal", "终端", "命令行"],
            },
        ),
        (
            &["notepad"],
            KnownAppRule {
                canonical_name: "记事本",
                category: CODE,
                aliases: &["notepad", "记事本"],
            },
        ),
        (
            &["notepad++"],
            KnownAppRule {
                canonical_name: "Notepad++",
                category: CODE,
                aliases: &["npp", "notepad++"],
            },
        ),
        (
            &["code"],
            KnownAppRule {
                canonical_name: "Visual Studio Code",
                category: CODE,
                aliases: &["vscode", "vs code", "code"],
            },
        ),
        (
            &["code - insiders", "code-insiders"],
            KnownAppRule {
                canonical_name: "Visual Studio Code Insiders",
                category: CODE,
                aliases: &["vscode", "code-insiders"],
            },
        ),
        (
            &["cursor"],
            KnownAppRule {
                canonical_name: "Cursor",
                category: CODE,
                aliases: &["cursor"],
            },
        ),
        (
            &["trae"],
            KnownAppRule {
                canonical_name: "Trae",
                category: CODE,
                aliases: &["trae"],
            },
        ),
        (
            &["windsurf"],
            KnownAppRule {
                canonical_name: "Windsurf",
                category: CODE,
                aliases: &["windsurf"],
            },
        ),
        (
            &["zed"],
            KnownAppRule {
                canonical_name: "Zed",
                category: CODE,
                aliases: &["zed"],
            },
        ),
        (
            &["sublime_text"],
            KnownAppRule {
                canonical_name: "Sublime Text",
                category: CODE,
                aliases: &["sublime", "subl"],
            },
        ),
        (
            &["idea64"],
            KnownAppRule {
                canonical_name: "IntelliJ IDEA",
                category: CODE,
                aliases: &["idea", "intellij", "jetbrains"],
            },
        ),
        (
            &["pycharm64"],
            KnownAppRule {
                canonical_name: "PyCharm",
                category: CODE,
                aliases: &["pycharm", "jetbrains"],
            },
        ),
        (
            &["webstorm64"],
            KnownAppRule {
                canonical_name: "WebStorm",
                category: CODE,
                aliases: &["webstorm", "jetbrains"],
            },
        ),
        (
            &["goland64"],
            KnownAppRule {
                canonical_name: "GoLand",
                category: CODE,
                aliases: &["goland", "jetbrains"],
            },
        ),
        (
            &["clion64"],
            KnownAppRule {
                canonical_name: "CLion",
                category: CODE,
                aliases: &["clion", "jetbrains"],
            },
        ),
        (
            &["rustrover64"],
            KnownAppRule {
                canonical_name: "RustRover",
                category: CODE,
                aliases: &["rustrover", "jetbrains"],
            },
        ),
        (
            &["rider64"],
            KnownAppRule {
                canonical_name: "Rider",
                category: CODE,
                aliases: &["rider", "jetbrains"],
            },
        ),
        (
            &["datagrip64"],
            KnownAppRule {
                canonical_name: "DataGrip",
                category: CODE,
                aliases: &["datagrip", "jetbrains"],
            },
        ),
        (
            &["devenv"],
            KnownAppRule {
                canonical_name: "Visual Studio",
                category: CODE,
                aliases: &["vs", "visual studio", "devenv"],
            },
        ),
        (
            &["powershell_ise"],
            KnownAppRule {
                canonical_name: "Windows PowerShell ISE",
                category: CODE,
                aliases: &["powershell", "ise"],
            },
        ),
        (
            &["wezterm-gui"],
            KnownAppRule {
                canonical_name: "WezTerm",
                category: CODE,
                aliases: &["wezterm", "terminal", "终端"],
            },
        ),
        (
            &["alacritty"],
            KnownAppRule {
                canonical_name: "Alacritty",
                category: CODE,
                aliases: &["alacritty", "terminal", "终端"],
            },
        ),
        // 浏览器
        (
            &["msedge"],
            KnownAppRule {
                canonical_name: "Microsoft Edge",
                category: BROWSER,
                aliases: &["edge", "msedge", "浏览器"],
            },
        ),
        (
            &["chrome"],
            KnownAppRule {
                canonical_name: "Google Chrome",
                category: BROWSER,
                aliases: &["chrome", "谷歌浏览器", "浏览器"],
            },
        ),
        (
            &["firefox"],
            KnownAppRule {
                canonical_name: "Mozilla Firefox",
                category: BROWSER,
                aliases: &["firefox", "火狐", "浏览器"],
            },
        ),
        (
            &["brave"],
            KnownAppRule {
                canonical_name: "Brave",
                category: BROWSER,
                aliases: &["brave", "浏览器"],
            },
        ),
        (
            &["arc"],
            KnownAppRule {
                canonical_name: "Arc",
                category: BROWSER,
                aliases: &["arc", "浏览器"],
            },
        ),
        (
            &["vivaldi"],
            KnownAppRule {
                canonical_name: "Vivaldi",
                category: BROWSER,
                aliases: &["vivaldi", "浏览器"],
            },
        ),
        (
            &["opera"],
            KnownAppRule {
                canonical_name: "Opera",
                category: BROWSER,
                aliases: &["opera", "浏览器"],
            },
        ),
        (
            &["zen"],
            KnownAppRule {
                canonical_name: "Zen Browser",
                category: BROWSER,
                aliases: &["zen", "浏览器"],
            },
        ),
        // 办公、文档、笔记与协作/AI 办公
        (
            &["winword"],
            KnownAppRule {
                canonical_name: "Microsoft Word",
                category: OFFICE,
                aliases: &["word", "winword", "文档"],
            },
        ),
        (
            &["excel"],
            KnownAppRule {
                canonical_name: "Microsoft Excel",
                category: OFFICE,
                aliases: &["excel", "表格"],
            },
        ),
        (
            &["powerpnt"],
            KnownAppRule {
                canonical_name: "Microsoft PowerPoint",
                category: OFFICE,
                aliases: &["ppt", "powerpoint", "演示"],
            },
        ),
        (
            &["onenote"],
            KnownAppRule {
                canonical_name: "Microsoft OneNote",
                category: OFFICE,
                aliases: &["onenote", "笔记"],
            },
        ),
        (
            &["outlook", "olk"],
            KnownAppRule {
                canonical_name: "Microsoft Outlook",
                category: OFFICE,
                aliases: &["outlook", "邮件"],
            },
        ),
        (
            &["wps"],
            KnownAppRule {
                canonical_name: "WPS Office",
                category: OFFICE,
                aliases: &["wps", "办公"],
            },
        ),
        (
            &["wordpad", "write"],
            KnownAppRule {
                canonical_name: "写字板",
                category: OFFICE,
                aliases: &["wordpad", "写字板"],
            },
        ),
        (
            &["typora"],
            KnownAppRule {
                canonical_name: "Typora",
                category: OFFICE,
                aliases: &["typora", "markdown", "md"],
            },
        ),
        (
            &["obsidian"],
            KnownAppRule {
                canonical_name: "Obsidian",
                category: OFFICE,
                aliases: &["obsidian", "笔记", "markdown"],
            },
        ),
        (
            &["notion"],
            KnownAppRule {
                canonical_name: "Notion",
                category: OFFICE,
                aliases: &["notion", "笔记"],
            },
        ),
        (
            &["sumatrapdf"],
            KnownAppRule {
                canonical_name: "SumatraPDF",
                category: OFFICE,
                aliases: &["sumatra", "pdf"],
            },
        ),
        (
            &["acrobat", "acrord32"],
            KnownAppRule {
                canonical_name: "Adobe Acrobat",
                category: OFFICE,
                aliases: &["acrobat", "pdf"],
            },
        ),
        (
            &["foxitpdfreader", "foxitreader"],
            KnownAppRule {
                canonical_name: "Foxit PDF Reader",
                category: OFFICE,
                aliases: &["foxit", "福昕", "pdf"],
            },
        ),
        (
            &["doubaowork"],
            KnownAppRule {
                canonical_name: "豆包工作",
                category: OFFICE,
                aliases: &["doubao", "doubaowork", "豆包"],
            },
        ),
        (
            &["doubao"],
            KnownAppRule {
                canonical_name: "豆包",
                category: OFFICE,
                aliases: &["doubao", "豆包"],
            },
        ),
        (
            &["workbuddy"],
            KnownAppRule {
                canonical_name: "WorkBuddy",
                category: OFFICE,
                aliases: &["workbuddy"],
            },
        ),
        (
            &["feishu", "lark"],
            KnownAppRule {
                canonical_name: "飞书",
                category: OFFICE,
                aliases: &["feishu", "lark", "飞书"],
            },
        ),
        (
            &["dingtalk", "dingtalklauncher"],
            KnownAppRule {
                canonical_name: "钉钉",
                category: OFFICE,
                aliases: &["dingtalk", "钉钉"],
            },
        ),
        (
            &["wxwork"],
            KnownAppRule {
                canonical_name: "企业微信",
                category: OFFICE,
                aliases: &["wxwork", "wecom", "企业微信"],
            },
        ),
        (
            &["wechat", "weixin"],
            KnownAppRule {
                canonical_name: "微信",
                category: OFFICE,
                aliases: &["wechat", "weixin", "微信"],
            },
        ),
        (
            &["qq"],
            KnownAppRule {
                canonical_name: "QQ",
                category: OFFICE,
                aliases: &["qq", "腾讯qq"],
            },
        ),
        // 影音媒体
        (
            &["wmplayer"],
            KnownAppRule {
                canonical_name: "Windows Media Player",
                category: MEDIA,
                aliases: &["wmplayer", "wmp", "播放器"],
            },
        ),
        (
            &["vlc"],
            KnownAppRule {
                canonical_name: "VLC Media Player",
                category: MEDIA,
                aliases: &["vlc", "播放器"],
            },
        ),
        (
            &["potplayermini64", "potplayermini", "potplayer64", "potplayer"],
            KnownAppRule {
                canonical_name: "PotPlayer",
                category: MEDIA,
                aliases: &["potplayer", "播放器"],
            },
        ),
        (
            &["mpv"],
            KnownAppRule {
                canonical_name: "mpv",
                category: MEDIA,
                aliases: &["mpv", "播放器"],
            },
        ),
        (
            &["foobar2000"],
            KnownAppRule {
                canonical_name: "foobar2000",
                category: MEDIA,
                aliases: &["foobar", "音乐"],
            },
        ),
        (
            &["musicbee"],
            KnownAppRule {
                canonical_name: "MusicBee",
                category: MEDIA,
                aliases: &["musicbee", "音乐"],
            },
        ),
        (
            &["cloudmusic"],
            KnownAppRule {
                canonical_name: "网易云音乐",
                category: MEDIA,
                aliases: &["cloudmusic", "网易云", "音乐"],
            },
        ),
        (
            &["qqmusic"],
            KnownAppRule {
                canonical_name: "QQ 音乐",
                category: MEDIA,
                aliases: &["qqmusic", "音乐"],
            },
        ),
        (
            &["obs64"],
            KnownAppRule {
                canonical_name: "OBS Studio",
                category: MEDIA,
                aliases: &["obs", "录屏", "直播"],
            },
        ),
        (
            &["jianyingpro"],
            KnownAppRule {
                canonical_name: "剪映专业版",
                category: MEDIA,
                aliases: &["jianying", "剪映", "剪辑"],
            },
        ),
        // 图像与设计
        (
            &["mspaint"],
            KnownAppRule {
                canonical_name: "画图",
                category: IMAGE,
                aliases: &["mspaint", "paint", "画图"],
            },
        ),
        (
            &["photoshop"],
            KnownAppRule {
                canonical_name: "Adobe Photoshop",
                category: IMAGE,
                aliases: &["ps", "photoshop"],
            },
        ),
        (
            &["illustrator"],
            KnownAppRule {
                canonical_name: "Adobe Illustrator",
                category: IMAGE,
                aliases: &["ai", "illustrator"],
            },
        ),
        (
            &["figma"],
            KnownAppRule {
                canonical_name: "Figma",
                category: IMAGE,
                aliases: &["figma", "设计"],
            },
        ),
        (
            &["gimp", "gimp-2.10", "gimp-3"],
            KnownAppRule {
                canonical_name: "GIMP",
                category: IMAGE,
                aliases: &["gimp"],
            },
        ),
        (
            &["inkscape"],
            KnownAppRule {
                canonical_name: "Inkscape",
                category: IMAGE,
                aliases: &["inkscape", "svg"],
            },
        ),
        (
            &["blender"],
            KnownAppRule {
                canonical_name: "Blender",
                category: IMAGE,
                aliases: &["blender", "3d"],
            },
        ),
        (
            &["sharex"],
            KnownAppRule {
                canonical_name: "ShareX",
                category: IMAGE,
                aliases: &["sharex", "截图"],
            },
        ),
        (
            &["snipaste"],
            KnownAppRule {
                canonical_name: "Snipaste",
                category: IMAGE,
                aliases: &["snipaste", "截图", "贴图"],
            },
        ),
        (
            &["pixpin"],
            KnownAppRule {
                canonical_name: "PixPin",
                category: IMAGE,
                aliases: &["pixpin", "截图", "贴图"],
            },
        ),
        (
            &["snippingtool"],
            KnownAppRule {
                canonical_name: "截图工具",
                category: IMAGE,
                aliases: &["snippingtool", "截图"],
            },
        ),
        (
            &["i_view64", "i_view32"],
            KnownAppRule {
                canonical_name: "IrfanView",
                category: IMAGE,
                aliases: &["irfanview", "看图"],
            },
        ),
        // 压缩与工具
        (
            &["7zfm"],
            KnownAppRule {
                canonical_name: "7-Zip",
                category: TOOLS,
                aliases: &["7z", "7zip", "7zfm", "压缩", "解压"],
            },
        ),
        (
            &["winrar"],
            KnownAppRule {
                canonical_name: "WinRAR",
                category: TOOLS,
                aliases: &["winrar", "rar", "压缩", "解压"],
            },
        ),
        (
            &["bandizip"],
            KnownAppRule {
                canonical_name: "Bandizip",
                category: TOOLS,
                aliases: &["bandizip", "压缩", "解压"],
            },
        ),
        (
            &["peazip"],
            KnownAppRule {
                canonical_name: "PeaZip",
                category: TOOLS,
                aliases: &["peazip", "压缩", "解压"],
            },
        ),
        (
            &["everything"],
            KnownAppRule {
                canonical_name: "Everything",
                category: TOOLS,
                aliases: &["everything", "搜索"],
            },
        ),
        (
            &["powertoys"],
            KnownAppRule {
                canonical_name: "Microsoft PowerToys",
                category: TOOLS,
                aliases: &["powertoys"],
            },
        ),
        (
            &["listary"],
            KnownAppRule {
                canonical_name: "Listary",
                category: TOOLS,
                aliases: &["listary", "搜索"],
            },
        ),
        (
            &["utools"],
            KnownAppRule {
                canonical_name: "uTools",
                category: TOOLS,
                aliases: &["utools"],
            },
        ),
    ];

    for (keys, rule) in RULES {
        if keys.iter().any(|k| *k == exe_stem || *k == name_lower) {
            return Some(*rule);
        }
    }
    None
}

/// Validate user input separately from the tolerant read path for legacy data.
pub fn parse_category(raw: &str) -> Option<String> {
    let mut parts = raw.split(['/', '\\', '／']).map(str::trim);
    let valid = |s: &str| !s.is_empty() && !s.chars().any(char::is_control);
    let root = parts.next().filter(|s| valid(s))?;
    match (parts.next(), parts.next()) {
        (None, None) => Some(root.into()),
        (Some(child), None) if valid(child) => Some(format!("{root}/{child}")),
        _ => None,
    }
}

pub fn normalize_category(raw: &str) -> String {
    parse_category(raw).unwrap_or_else(|| OTHER.into())
}

pub fn root(path: &str) -> &str {
    path.split_once('/').map_or(path, |(parent, _)| parent)
}

pub fn contains(parent: &str, path: &str) -> bool {
    path == parent || root(path) == parent
}

/// Keep even empty parents after their last child is removed.
pub fn custom_paths<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out = BTreeSet::new();
    for path in paths.into_iter().filter_map(parse_category) {
        if !BUILTINS.contains(&root(&path)) {
            out.insert(root(&path).to_string());
        }
        if path.contains('/') {
            out.insert(path);
        }
    }
    out.into_iter().collect()
}

#[derive(Debug, Clone)]
pub enum CategoryChange {
    Add(String),
    Rename { from: String, to: String },
    Delete(String),
}

impl CategoryChange {
    /// None means the branch was deleted. Never match a sibling by string prefix.
    pub fn remap(&self, path: &str) -> Option<String> {
        match self {
            Self::Rename { from, to } if contains(from, path) => {
                Some(format!("{to}{}", &path[from.len()..]))
            }
            Self::Delete(from) if contains(from, path) => None,
            _ => Some(path.into()),
        }
    }

    pub fn apply(&self, paths: &[String]) -> Result<Vec<String>, String> {
        let paths = custom_paths(paths.iter().map(String::as_str));
        let (old, new) = match self {
            Self::Add(path) => (None, Some(path)),
            Self::Rename { from, to } => (Some(from), Some(to)),
            Self::Delete(path) => (Some(path), None),
        };
        if old.is_some_and(|p| !paths.contains(p)) {
            return Err("只能修改已有的自定义分类或分支".into());
        }
        if let Some(p) = new {
            if parse_category(p).as_ref() != Some(p)
                || old.is_some_and(|prev| prev.contains('/') != p.contains('/'))
            {
                return Err("请输入主分类或主分类/子分支，重命名时请保持原有层级".into());
            }
            if BUILTINS.contains(&p.as_str()) || paths.contains(p) {
                return Err("该分类已存在".into());
            }
        }
        let mut changed: Vec<_> = paths.iter().filter_map(|p| self.remap(p)).collect();
        if let Self::Add(p) = self {
            changed.push(p.clone());
        }
        Ok(custom_paths(changed.iter().map(String::as_str)))
    }
}

pub fn expected_category(ext: &str) -> Option<&'static str> {
    Some(
        match ext
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "html" | "htm" | "xhtml" | "mht" | "mhtml" | "url" | "webloc" => BROWSER,
            "folder" => CODE,
            "txt" | "log" | "ini" | "cfg" | "conf" | "xml" | "yaml" | "yml" | "json" | "toml"
            | "js" | "ts" | "jsx" | "tsx" | "css" | "vue" | "rs" | "py" | "c" | "cpp" | "cs"
            | "h" | "hpp" | "go" | "java" | "kt" | "php" | "rb" | "sh" | "ps1" | "bat" | "sql" => {
                CODE
            }
            "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "rtf"
            | "pdf" | "epub" | "csv" | "md" | "markdown" | "wps" | "et" | "dps" => OFFICE,
            "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "mpg" | "m4v" | "mp3"
            | "flac" | "wav" | "m4a" | "ogg" | "aac" | "wma" | "opus" | "m3u" | "m3u8" | "srt" => {
                MEDIA
            }
            "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" | "gif" | "ico" | "heic"
            | "svg" | "avif" | "psd" | "ai" | "xcf" | "fig" | "raw" => IMAGE,
            "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst" | "iso" | "cab" => TOOLS,
            _ => return None,
        },
    )
}

pub fn infer_category(name: &str, path: &Path, extensions: &[String]) -> &'static str {
    let mut votes = [0usize; BUILTINS.len()];
    for cat in extensions.iter().filter_map(|ext| expected_category(ext)) {
        if let Some(i) = BUILTINS.iter().position(|&c| c == cat) {
            votes[i] += 1;
        }
    }
    let best = votes.into_iter().max().unwrap_or(0);
    if best > 0 && votes.iter().filter(|&&v| v == best).count() == 1 {
        return BUILTINS[votes.iter().position(|&v| v == best).unwrap()];
    }
    if let Some(rule) = lookup_known_app(name, path)
        && (best == 0 || extensions.iter().any(|e| expected_category(e) == Some(rule.category)))
    {
        return rule.category;
    }
    // Prefer the executable and friendly name over generic installation directories.
    let path = path.to_string_lossy().to_ascii_lowercase();
    let exe = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim_end_matches(".exe");
    let name = name.to_ascii_lowercase();
    let by_name = [
        (
            CODE,
            &[
                "visual studio code",
                "vs code",
                "vscode",
                "cursor",
                "jetbrains",
                "sublime",
                "notepad",
                "powershell_ise",
                "intellij",
                "pycharm",
                "webstorm",
                "goland",
                "clion",
                "记事本",
            ][..],
        ),
        (
            BROWSER,
            &[
                "chrome",
                "chromium",
                "msedge",
                "microsoft edge",
                "firefox",
                "brave",
                "vivaldi",
                "浏览器",
            ],
        ),
        (
            OFFICE,
            &[
                "winword",
                "excel",
                "powerpnt",
                "powerpoint",
                "wps",
                "typora",
                "obsidian",
                "sumatrapdf",
                "acrobat",
                "xpsrchvw",
                "libreoffice",
                "microsoft word",
            ],
        ),
        (
            MEDIA,
            &["vlc", "potplayer", "foobar", "mpv", "musicbee", "播放器"],
        ),
        (
            IMAGE,
            &[
                "photoshop",
                "figma",
                "gimp",
                "sharex",
                "snipaste",
                "irfanview",
                "mspaint",
                "snippingtool",
                "i_view",
                "illustrator",
                "inkscape",
            ],
        ),
        (
            TOOLS,
            &[
                "7-zip",
                "7zip",
                "7zfm",
                "winrar",
                "everything",
                "powertoys",
                "bandizip",
            ],
        ),
    ];
    for text in [exe, name.as_str(), &path] {
        let category = match text {
            "code" | "code - insiders" | "zed" | "idea64" | "nvim" | "vim" => Some(CODE),
            "edge" | "arc" | "opera" => Some(BROWSER),
            "word" | "et" | "wpp" => Some(OFFICE),
            "7z" => Some(TOOLS),
            _ => by_name
                .iter()
                .find(|(_, keys)| keys.iter().any(|key| text.contains(key)))
                .map(|(cat, _)| *cat),
        };
        if let Some(cat) = category
            && (best == 0 || extensions.iter().any(|e| expected_category(e) == Some(cat)))
        {
            return cat;
        }
    }
    if best == 0 {
        OTHER
    } else {
        BUILTINS[votes.iter().position(|&v| v == best).unwrap()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_paths_have_two_levels_and_segment_boundaries() {
        assert_eq!(
            normalize_category(" 代码与文本 ／ 编辑器 "),
            "代码与文本/编辑器"
        );
        assert_eq!(normalize_category(""), OTHER);
        for bad in ["a/b/c", "a//b", "/b", "a/"] {
            assert!(parse_category(bad).is_none());
        }
        assert!(contains("代码", "代码/编辑器"));
        assert!(!contains("代码", "代码与文本/编辑器"));
    }

    #[test]
    fn custom_paths_preserve_empty_parents_and_rename_subtrees() {
        let paths = custom_paths(["工作/开发", "工作/开发", CODE]);
        let renamed = CategoryChange::Rename {
            from: "工作".into(),
            to: "项目".into(),
        }
        .apply(&paths)
        .unwrap();
        assert_eq!(renamed, ["项目", "项目/开发"]);
        assert_eq!(
            CategoryChange::Delete("项目/开发".into())
                .apply(&renamed)
                .unwrap(),
            ["项目"]
        );
        assert!(CategoryChange::Delete(CODE.into()).apply(&paths).is_err());
    }

    #[test]
    fn supported_types_beat_keywords_and_ignore_unknown_extensions() {
        let types = [
            ".PNG".into(),
            ".jpg".into(),
            ".txt".into(),
            ".unknown".into(),
        ];
        assert_eq!(infer_category("Code", Path::new("Code.exe"), &types), IMAGE);
        assert_eq!(
            infer_category("Unknown", Path::new("thing.exe"), &[]),
            OTHER
        );
    }

    #[test]
    fn known_app_rules_normalize_common_executables_and_categories() {
        let wt = lookup_known_app(
            "wt",
            Path::new(r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.25.3131.0_x64__8wekyb3d8bbwe\wt.exe"),
        )
        .unwrap();
        assert_eq!(wt.canonical_name, "Windows Terminal");
        assert_eq!(wt.category, CODE);
        assert!(wt.aliases.contains(&"wt"));
        assert!(wt.aliases.contains(&"终端"));
        assert_eq!(
            infer_category(
                "wt",
                Path::new(r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal\wt.exe"),
                &[]
            ),
            CODE
        );

        let doubao = lookup_known_app(
            "豆包工作",
            Path::new(r"C:\Users\demo\AppData\Local\DoubaoWork\Application\DoubaoWork.exe"),
        )
        .unwrap();
        assert_eq!(doubao.canonical_name, "豆包工作");
        assert_eq!(doubao.category, OFFICE);

        let notepad = lookup_known_app("Notepad", Path::new(r"C:\WINDOWS\system32\notepad.exe")).unwrap();
        assert_eq!(notepad.canonical_name, "记事本");
        assert_eq!(notepad.category, CODE);

        let paint = lookup_known_app("Paint", Path::new(r"C:\WINDOWS\system32\mspaint.exe")).unwrap();
        assert_eq!(paint.canonical_name, "画图");
        assert_eq!(paint.category, IMAGE);

        let z7 = lookup_known_app("7zFM", Path::new(r"C:\Program Files\7-Zip\7zFM.exe")).unwrap();
        assert_eq!(z7.canonical_name, "7-Zip");
        assert_eq!(z7.category, TOOLS);
    }

    #[test]
    fn classifies_common_app_names_and_install_paths() {
        for (cat, names) in [
            (CODE, "Code Cursor Sublime Notepad++ JetBrains"),
            (BROWSER, "Chrome Edge Firefox Brave Arc"),
            (OFFICE, "Word Excel WPS Typora Obsidian SumatraPDF"),
            (MEDIA, "VLC PotPlayer mpv Foobar"),
            (IMAGE, "Photoshop Figma GIMP ShareX Snipaste IrfanView"),
            (TOOLS, "7-Zip WinRAR Everything PowerToys Bandizip"),
        ] {
            for name in names.split_whitespace() {
                assert_eq!(
                    infer_category("", Path::new(&format!("{name}.exe")), &[]),
                    cat,
                    "{name}"
                );
            }
        }
        assert_eq!(
            infer_category("IDE", Path::new(r"C:\JetBrains\bin\ide.exe"), &[]),
            CODE
        );
    }
}
