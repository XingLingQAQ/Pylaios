use crate::BridgeError;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/XingLingQAQ/Pylaios/releases/latest";
/// GitHub Releases Atom 源：不消耗 API 速率配额，作为更新检查的首选来源。
pub const GITHUB_RELEASES_ATOM_URL: &str = "https://github.com/XingLingQAQ/Pylaios/releases.atom";
const GITHUB_RELEASES_DOWNLOAD_BASE: &str =
    "https://github.com/XingLingQAQ/Pylaios/releases/download";

/// 检查更新返回的结构化版本信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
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

/// 自动更新执行结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateApplyResult {
    pub message: String,
    pub should_exit_app: bool,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

/// 返回当前构建架构标识（与 Release 产物命名一致）。
pub fn current_arch_tag() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}

/// 解析 `v0.1.0` / `0.1.2-rc.1` 形式的版本号三元组。
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

/// 判断 `latest` 是否严格高于 `current`。
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// 从标准 `SHA256SUMS.txt` 文本中解析目标文件名对应的 SHA-256 十六进制摘要。
pub fn parse_sha256sums(content: &str, target_filename: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && name.eq_ignore_ascii_case(target_filename)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// 解码 XML/HTML 命名实体与数字实体（用于解析 GitHub Releases Atom 内容）。
fn decode_xml_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let after = &rest[idx..];
        let mut consumed = false;
        if let Some(semi) = after.find(';').filter(|&pos| pos <= 12) {
            let entity = &after[1..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| {
                        entity
                            .strip_prefix('#')
                            .and_then(|dec| dec.parse::<u32>().ok())
                    })
                    .and_then(char::from_u32),
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                consumed = true;
            }
        }
        if !consumed {
            out.push('&');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    out
}

/// 去除 HTML 标签并按块级元素换行，生成适合更新卡片展示的纯文本说明。
fn html_to_plain_text(html: &str) -> String {
    let mut plain = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in html.chars() {
        if in_tag {
            if ch == '>' {
                in_tag = false;
                let trimmed = tag.trim().trim_start_matches('/');
                let name = trimmed
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let is_block = matches!(
                    name.as_str(),
                    "br" | "p"
                        | "li"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "div"
                        | "tr"
                        | "pre"
                        | "ul"
                        | "ol"
                );
                if is_block && !plain.ends_with('\n') {
                    plain.push('\n');
                }
                tag.clear();
            } else {
                tag.push(ch);
            }
        } else if ch == '<' {
            in_tag = true;
        } else {
            plain.push(ch);
        }
    }
    decode_xml_entities(&plain)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// 提取 XML 中指定标签的首个文本内容（要求标签不带命名空间前缀）。
fn extract_xml_element<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open_prefix = format!("<{tag}");
    let start = xml.find(&open_prefix)?;
    let after_open = &xml[start + open_prefix.len()..];
    let gt = after_open.find('>')?;
    let content = &after_open[gt + 1..];
    let close = format!("</{tag}>");
    let end = content.find(&close)?;
    Some(&content[..end])
}

fn extract_xml_attr(tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = tag.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(decode_xml_entities(&rest[..end]))
}

/// 解析 GitHub Releases Atom 源的首个条目，并按发布资产命名约定构造安装包/校验文件地址。
/// Atom 源不经过 GitHub REST API，不受未认证 60 次/小时限流影响（代理共享出口 IP 时尤其关键）。
pub fn parse_latest_release_atom(
    xml: &str,
    current_version: &str,
    prefer_setup: bool,
) -> Result<UpdateInfo, BridgeError> {
    let entry = extract_xml_element(xml, "entry").ok_or_else(|| BridgeError::Win32 {
        op: "parse_release_atom",
        detail: "GitHub Releases Atom 源中没有发布条目".to_string(),
    })?;
    let link_start = entry.find("<link").ok_or_else(|| BridgeError::Win32 {
        op: "parse_release_atom",
        detail: "GitHub Releases Atom 条目缺少发布页链接".to_string(),
    })?;
    let link_rest = &entry[link_start..];
    let link_end = link_rest.find('>').unwrap_or(link_rest.len());
    let link_tag = &link_rest[..=link_end.min(link_rest.len() - 1)];
    let release_url = extract_xml_attr(link_tag, "href")
        .filter(|href| href.contains("/releases/tag/"))
        .ok_or_else(|| BridgeError::Win32 {
            op: "parse_release_atom",
            detail: "GitHub Releases Atom 条目缺少有效的发布页链接".to_string(),
        })?;
    let tag = release_url
        .split("/releases/tag/")
        .nth(1)
        .and_then(|tail| tail.split(['/', '?', '#']).next())
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .ok_or_else(|| BridgeError::Win32 {
            op: "parse_release_atom",
            detail: "无法从 GitHub Releases Atom 条目中解析版本标签".to_string(),
        })?
        .to_string();

    let notes = extract_xml_element(entry, "content")
        .map(|raw| html_to_plain_text(&decode_xml_entities(raw)))
        .unwrap_or_default();

    let arch = current_arch_tag();
    let setup_name = format!("pylaios-{tag}-{arch}-setup.exe");
    let portable_name = format!("pylaios-{tag}-{arch}.exe");
    let asset_name = if prefer_setup {
        setup_name
    } else {
        portable_name
    };
    let asset_url = format!("{GITHUB_RELEASES_DOWNLOAD_BASE}/{tag}/{asset_name}");
    let checksums_url = Some(format!(
        "{GITHUB_RELEASES_DOWNLOAD_BASE}/{tag}/SHA256SUMS.txt"
    ));
    let latest_version = tag.trim_start_matches(['v', 'V']).to_string();
    let has_update = is_newer_version(current_version, &latest_version);

    Ok(UpdateInfo {
        current_version: current_version.trim_start_matches(['v', 'V']).to_string(),
        latest_version,
        tag_name: tag,
        release_url,
        notes,
        asset_name,
        asset_url,
        checksums_url,
        has_update,
    })
}

/// 查询 GitHub Releases 最新版本并匹配当前架构的安装包或便携版资产。
/// 首选 Releases Atom 源（无 API 限流）；失败时回退 GitHub REST API 获取完整资产列表。
#[cfg(windows)]
pub fn check_latest_release(
    current_version: &str,
    prefer_setup: bool,
) -> Result<UpdateInfo, BridgeError> {
    let atom_result = http_get_bytes(
        GITHUB_RELEASES_ATOM_URL,
        &[("Accept", "application/atom+xml")],
    )
    .and_then(|body| {
        let text = String::from_utf8_lossy(&body);
        parse_latest_release_atom(&text, current_version, prefer_setup)
    });
    match atom_result {
        Ok(info) => Ok(info),
        Err(atom_err) => match check_latest_release_from_api(current_version, prefer_setup) {
            Ok(info) => Ok(info),
            Err(api_err) => Err(BridgeError::Win32 {
                op: "check_latest_release",
                detail: format!(
                    "GitHub Releases Atom 源检查失败（{atom_err}），REST API 回退也失败（{api_err}）"
                ),
            }),
        },
    }
}

#[cfg(windows)]
fn check_latest_release_from_api(
    current_version: &str,
    prefer_setup: bool,
) -> Result<UpdateInfo, BridgeError> {
    let body = http_get_bytes(
        GITHUB_LATEST_RELEASE_API,
        &[
            ("Accept", "application/vnd.github+json"),
            ("X-GitHub-Api-Version", "2022-11-28"),
        ],
    )?;

    let release: GithubRelease =
        serde_json::from_slice(&body).map_err(|err| BridgeError::Win32 {
            op: "parse_github_release",
            detail: format!("解析 GitHub Release JSON 失败: {err}"),
        })?;

    let arch = current_arch_tag();
    let tag = release.tag_name.trim().to_string();
    let expected_setup = format!("pylaios-{tag}-{arch}-setup.exe");
    let expected_portable = format!("pylaios-{tag}-{arch}.exe");

    let primary_name = if prefer_setup {
        &expected_setup
    } else {
        &expected_portable
    };
    let fallback_name = if prefer_setup {
        &expected_portable
    } else {
        &expected_setup
    };

    let chosen_asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(primary_name))
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(fallback_name))
        });

    let (asset_name, asset_url) = match chosen_asset {
        Some(a) => (a.name.clone(), a.browser_download_url.clone()),
        None => (String::new(), String::new()),
    };

    let checksums_url = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .map(|a| a.browser_download_url.clone());

    let latest_version = tag.trim_start_matches(['v', 'V']).to_string();
    let has_update = is_newer_version(current_version, &latest_version);

    Ok(UpdateInfo {
        current_version: current_version.trim_start_matches(['v', 'V']).to_string(),
        latest_version,
        tag_name: tag,
        release_url: release.html_url,
        notes: release.body,
        asset_name,
        asset_url,
        checksums_url,
        has_update,
    })
}

#[cfg(not(windows))]
pub fn check_latest_release(
    _current_version: &str,
    _prefer_setup: bool,
) -> Result<UpdateInfo, BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

/// 下载最新更新包，强制通过 `SHA256SUMS.txt` 校验完整性，随后自动应用更新。
#[cfg(windows)]
pub fn download_and_apply_update(
    info: &UpdateInfo,
    current_exe: &Path,
    is_portable: bool,
) -> Result<UpdateApplyResult, BridgeError> {
    if info.asset_url.is_empty() || info.asset_name.is_empty() {
        return Err(BridgeError::Win32 {
            op: "download_update",
            detail: "目标 Release 中未找到适配当前架构的更新安装包".to_string(),
        });
    }
    let checksums_url = info
        .checksums_url
        .as_deref()
        .ok_or_else(|| BridgeError::Win32 {
            op: "verify_checksum",
            detail: "版本校验信息缺失，为安全起见已取消自动更新".to_string(),
        })?;

    // 1. 拉取 SHA256SUMS.txt 并提取预期哈希
    let sums_bytes = http_get_bytes(checksums_url, &[])?;
    let sums_text = String::from_utf8_lossy(&sums_bytes);
    let expected_hash =
        parse_sha256sums(&sums_text, &info.asset_name).ok_or_else(|| BridgeError::Win32 {
            op: "verify_checksum",
            detail: format!("SHA256SUMS.txt 中未包含 `{}` 的校验值", info.asset_name),
        })?;

    // 2. 下载目标资产并同步计算 SHA-256
    let stage_dir = update_dir();
    std::fs::create_dir_all(&stage_dir).map_err(|err| BridgeError::Win32 {
        op: "create_update_dir",
        detail: err.to_string(),
    })?;
    let download_path = stage_dir.join(&info.asset_name);
    let actual_hash = http_download_file_sha256(&info.asset_url, &download_path)?;

    if !actual_hash.eq_ignore_ascii_case(&expected_hash) {
        let _ = std::fs::remove_file(&download_path);
        return Err(BridgeError::Win32 {
            op: "verify_checksum",
            detail: format!(
                "SHA-256 校验不匹配（预期 {}，实际 {}），已删除损坏文件",
                &expected_hash[..12],
                &actual_hash[..12]
            ),
        });
    }

    // 由已校验的新程序接管，待旧进程退出、文件替换成功后再启动管理面板。
    spawn_update(&download_path, current_exe, is_portable)?;
    Ok(UpdateApplyResult {
        message: format!(
            "校验通过，正在更新至 v{}，完成后将重新打开管理面板。",
            info.latest_version
        ),
        should_exit_app: true,
    })
}

#[cfg(not(windows))]
pub fn download_and_apply_update(
    _info: &UpdateInfo,
    _current_exe: &Path,
    _is_portable: bool,
) -> Result<UpdateApplyResult, BridgeError> {
    Err(BridgeError::UnsupportedPlatform)
}

fn update_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("PylaiosUpdate")
}

/// 兼容旧版更新器：v0.2.0 仅向暂存的安装器传递 --silent。
pub fn is_staged_setup(exe: &Path) -> bool {
    exe == staged_binary(true)
}

fn staged_binary(setup: bool) -> std::path::PathBuf {
    let suffix = if setup { "-setup" } else { "" };
    update_dir().join(format!(
        "pylaios-v{}-{}{suffix}.exe",
        env!("CARGO_PKG_VERSION"),
        current_arch_tag()
    ))
}

/// 更新助手等待旧进程释放文件锁和管理面板的单实例锁后，才原子替换原程序。
pub fn replace_portable_update(
    source: &Path,
    target: &Path,
    parent: u32,
) -> Result<(), BridgeError> {
    if !(source == staged_binary(false) || is_staged_setup(source))
        || !target.is_absolute()
        || !target
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        || !target.is_file()
        || !target
            .parent()
            .is_some_and(|dir| dir.join(".portable").exists())
        || target == source
    {
        return Err(BridgeError::InvalidExePath);
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };

        // 旧进程可能已自行退出；最终以原子替换的结果为准。
        if let Ok(handle) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, parent) } {
            let result = unsafe { WaitForSingleObject(handle, 15_000) };
            let _ = unsafe { CloseHandle(handle) };
            if result != WAIT_OBJECT_0 {
                return Err(BridgeError::Win32 {
                    op: "wait_for_update_exit",
                    detail: "旧版 Pylaios 未能及时退出，已取消替换".into(),
                });
            }
        }
    }
    #[cfg(not(windows))]
    let _ = parent;
    crate::installer::copy_exe_atomically(source, target)
}

fn update_command(download: &Path, current_exe: &Path, portable: bool) -> std::process::Command {
    let mut command = std::process::Command::new(download);
    if portable {
        command
            .arg("apply-portable-update")
            .arg(current_exe)
            .arg(std::process::id().to_string());
    } else {
        // 显式指定 setup，兼容发布页仅提供单文件程序时的回退。
        command.args(["setup", "--silent", "--reopen-console"]);
    }
    command
}

#[cfg(windows)]
fn spawn_update(download: &Path, current_exe: &Path, portable: bool) -> Result<(), BridgeError> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;

    if portable && std::env::current_exe().as_deref().ok() != Some(current_exe) {
        return Err(BridgeError::InvalidExePath);
    }
    update_command(download, current_exe, portable)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| BridgeError::Win32 {
            op: "spawn_update",
            detail: err.to_string(),
        })?;
    if portable {
        // 只允许原进程收尾自己的同路径实例（包括预热宿主），不根据外部参数终止进程。
        // 当前进程由管理面板或托盘的正常退出路径收尾，更新助手负责等待文件锁释放。
        if let Err(err) = crate::installer::terminate_matching_instances(current_exe) {
            eprintln!("[Pylaios] 无法关闭旧版便携程序：{err}");
        }
    }
    Ok(())
}

#[cfg(windows)]
struct ParsedHttpsUrl {
    host: String,
    port: u16,
    path_and_query: String,
}

#[cfg(windows)]
fn parse_https_url(url: &str) -> Result<ParsedHttpsUrl, BridgeError> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| BridgeError::Win32 {
            op: "parse_https_url",
            detail: format!("仅允许通过 HTTPS 访问更新资源: {url}"),
        })?;
    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() => {
            let parsed_port = p.parse::<u16>().map_err(|_| BridgeError::Win32 {
                op: "parse_https_url",
                detail: format!("无效端口: {p}"),
            })?;
            (h.to_string(), parsed_port)
        }
        _ => (authority.to_string(), 443),
    };
    if host.is_empty() {
        return Err(BridgeError::Win32 {
            op: "parse_https_url",
            detail: "URL 缺少主机名".to_string(),
        });
    }
    Ok(ParsedHttpsUrl {
        host,
        port,
        path_and_query,
    })
}

#[cfg(windows)]
fn http_get_bytes(url: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>, BridgeError> {
    let mut out = Vec::new();
    winhttp_fetch(url, headers, |chunk| {
        out.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(out)
}

#[cfg(windows)]
fn http_download_file_sha256(url: &str, dest: &Path) -> Result<String, BridgeError> {
    use std::io::Write;

    let mut file = std::fs::File::create(dest).map_err(|err| BridgeError::Win32 {
        op: "create_download_file",
        detail: err.to_string(),
    })?;
    let mut hasher = Sha256::new();
    let res = winhttp_fetch(url, &[], |chunk| {
        file.write_all(chunk).map_err(|err| BridgeError::Win32 {
            op: "write_download_file",
            detail: err.to_string(),
        })?;
        hasher.update(chunk);
        Ok(())
    });
    if let Err(err) = res {
        drop(file);
        let _ = std::fs::remove_file(dest);
        return Err(err);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

/// 更新请求默认代理来源的环境变量优先级。
const PROXY_ENV_VARS: &[&str] = &[
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "HTTP_PROXY",
    "http_proxy",
];

/// 将代理地址规范化为 WinHTTP `WINHTTP_ACCESS_TYPE_NAMED_PROXY` 可接受的 `http://host:port` 形式。
/// 仅支持 HTTP/HTTPS 代理；SOCKS 等 WinHTTP 不支持直接使用的协议返回 `None` 以回退自动代理。
fn normalize_proxy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let without_scheme = if let Some(rest) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
    {
        rest
    } else if trimmed.contains("://") {
        return None;
    } else {
        trimmed
    };
    if without_scheme.is_empty() {
        return None;
    }
    Some(format!("http://{without_scheme}"))
}

/// 解析 Windows `Internet Settings\ProxyServer` 设置：
/// 既支持单一 `host:port`，也支持 `http=host:port;https=host:port` 协议列表（优先 HTTPS 代理）。
fn proxy_from_server_setting(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if !raw.contains('=') {
        return normalize_proxy_url(raw);
    }
    let mut http_proxy = None;
    let mut https_proxy = None;
    for part in raw.split(';') {
        let Some((scheme, addr)) = part.split_once('=') else {
            continue;
        };
        let addr = addr.trim();
        if addr.is_empty() {
            continue;
        }
        match scheme.trim().to_ascii_lowercase().as_str() {
            "https" => https_proxy = Some(addr),
            "http" => http_proxy = Some(addr),
            _ => {}
        }
    }
    https_proxy.or(http_proxy).and_then(normalize_proxy_url)
}

/// 优先读取常见代理环境变量（HTTPS_PROXY / ALL_PROXY / HTTP_PROXY）。
fn resolve_proxy_from_env() -> Option<String> {
    for key in PROXY_ENV_VARS {
        if let Ok(raw) = std::env::var(key)
            && let Some(proxy) = normalize_proxy_url(&raw)
        {
            return Some(proxy);
        }
    }
    None
}

/// 读取 Windows 系统代理（HKCU Internet Settings），供从资源管理器启动、没有继承终端环境变量的进程使用。
#[cfg(windows)]
fn resolve_proxy_from_system() -> Option<String> {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::core::w;

    let subkey = w!(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
    let mut enabled: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            w!("ProxyEnable"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut enabled as *mut u32 as *mut std::ffi::c_void),
            Some(&mut size),
        )
    };
    if status.is_err() || enabled == 0 {
        return None;
    }

    let mut buf = vec![0u16; 2048];
    let mut bytes = (buf.len() * std::mem::size_of::<u16>()) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            w!("ProxyServer"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            Some(&mut bytes),
        )
    };
    if status.is_err() {
        return None;
    }
    let len = buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or((bytes as usize / 2).min(buf.len()));
    let raw = String::from_utf16_lossy(&buf[..len]);
    proxy_from_server_setting(&raw)
}

/// 解析一次更新请求应使用的代理：环境变量优先，其次 Windows 系统代理。
/// 返回 `None` 表示未显式配置代理，交给 WinHTTP 自动代理（PAC/WPAD/直连）处理。
fn resolve_update_proxy() -> Option<String> {
    if let Some(proxy) = resolve_proxy_from_env() {
        return Some(proxy);
    }
    #[cfg(windows)]
    if let Some(proxy) = resolve_proxy_from_system() {
        return Some(proxy);
    }
    None
}

#[cfg(windows)]
fn winhttp_fetch(
    url: &str,
    headers: &[(&str, &str)],
    mut on_chunk: impl FnMut(&[u8]) -> Result<(), BridgeError>,
) -> Result<(), BridgeError> {
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NAMED_PROXY,
        WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetOption,
    };
    use windows::core::PCWSTR;

    let parsed = parse_https_url(url)?;
    let ua_w = crate::to_wide_null(concat!("Pylaios/", env!("CARGO_PKG_VERSION")));
    let host_w = crate::to_wide_null(&parsed.host);
    let verb_w = crate::to_wide_null("GET");
    let path_w = crate::to_wide_null(&parsed.path_and_query);

    // 更新检查与下载默认走系统/环境代理；没有显式代理配置时再交给 WinHTTP 自动代理探测。
    let proxy_w = resolve_update_proxy().map(|p| crate::to_wide_null(&p));
    let (access_type, proxy_ptr) = match &proxy_w {
        Some(proxy) => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, PCWSTR(proxy.as_ptr())),
        None => (WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null()),
    };
    let session = unsafe {
        WinHttpOpen(
            PCWSTR(ua_w.as_ptr()),
            access_type,
            proxy_ptr,
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        return Err(BridgeError::Win32 {
            op: "WinHttpOpen",
            detail: std::io::Error::last_os_error().to_string(),
        });
    }

    // GitHub Release 资产下载会先返回 302 跳转到 objects.githubusercontent.com；显式允许跟随重定向。
    let redirect_policy = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS.to_ne_bytes();
    if let Err(err) = unsafe {
        WinHttpSetOption(
            Some(session as *const std::ffi::c_void),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect_policy),
        )
    } {
        let _ = unsafe { WinHttpCloseHandle(session) };
        return Err(BridgeError::Win32 {
            op: "WinHttpSetOption",
            detail: err.to_string(),
        });
    }

    let result = (|| -> Result<(), BridgeError> {
        let connect = unsafe { WinHttpConnect(session, PCWSTR(host_w.as_ptr()), parsed.port, 0) };
        if connect.is_null() {
            return Err(BridgeError::Win32 {
                op: "WinHttpConnect",
                detail: std::io::Error::last_os_error().to_string(),
            });
        }

        let inner = (|| -> Result<(), BridgeError> {
            let request = unsafe {
                WinHttpOpenRequest(
                    connect,
                    PCWSTR(verb_w.as_ptr()),
                    PCWSTR(path_w.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    WINHTTP_FLAG_SECURE,
                )
            };
            if request.is_null() {
                return Err(BridgeError::Win32 {
                    op: "WinHttpOpenRequest",
                    detail: std::io::Error::last_os_error().to_string(),
                });
            }

            let req_res = (|| -> Result<(), BridgeError> {
                for (k, v) in headers {
                    let hdr_w = crate::to_wide_null(&format!("{k}: {v}\r\n"));
                    unsafe {
                        WinHttpAddRequestHeaders(
                            request,
                            &hdr_w[..hdr_w.len() - 1],
                            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                        )
                    }
                    .map_err(|err| BridgeError::Win32 {
                        op: "WinHttpAddRequestHeaders",
                        detail: err.to_string(),
                    })?;
                }

                unsafe { WinHttpSendRequest(request, None, None, 0, 0, 0) }.map_err(|err| {
                    BridgeError::Win32 {
                        op: "WinHttpSendRequest",
                        detail: err.to_string(),
                    }
                })?;

                unsafe { WinHttpReceiveResponse(request, std::ptr::null_mut()) }.map_err(
                    |err| BridgeError::Win32 {
                        op: "WinHttpReceiveResponse",
                        detail: err.to_string(),
                    },
                )?;

                let mut status_code: u32 = 0;
                let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
                unsafe {
                    WinHttpQueryHeaders(
                        request,
                        WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                        PCWSTR::null(),
                        Some(&mut status_code as *mut u32 as *mut std::ffi::c_void),
                        &mut status_len,
                        std::ptr::null_mut(),
                    )
                }
                .map_err(|err| BridgeError::Win32 {
                    op: "WinHttpQueryHeaders",
                    detail: err.to_string(),
                })?;

                if status_code == 404 {
                    return Err(BridgeError::Win32 {
                        op: "http_status",
                        detail: "远程尚未发布任何 Release 版本 (HTTP 404)".to_string(),
                    });
                }
                if !(200..300).contains(&status_code) {
                    return Err(BridgeError::Win32 {
                        op: "http_status",
                        detail: format!("更新服务器返回异常状态码 HTTP {status_code}"),
                    });
                }

                let mut buf = vec![0u8; 32 * 1024];
                loop {
                    let mut avail: u32 = 0;
                    unsafe { WinHttpQueryDataAvailable(request, &mut avail) }.map_err(|err| {
                        BridgeError::Win32 {
                            op: "WinHttpQueryDataAvailable",
                            detail: err.to_string(),
                        }
                    })?;
                    if avail == 0 {
                        break;
                    }
                    let mut remaining = avail as usize;
                    while remaining > 0 {
                        let to_read = remaining.min(buf.len()) as u32;
                        let mut read: u32 = 0;
                        unsafe {
                            WinHttpReadData(
                                request,
                                buf.as_mut_ptr() as *mut std::ffi::c_void,
                                to_read,
                                &mut read,
                            )
                        }
                        .map_err(|err| BridgeError::Win32 {
                            op: "WinHttpReadData",
                            detail: err.to_string(),
                        })?;
                        if read == 0 {
                            break;
                        }
                        on_chunk(&buf[..read as usize])?;
                        remaining = remaining.saturating_sub(read as usize);
                    }
                }
                Ok(())
            })();

            let _ = unsafe { WinHttpCloseHandle(request) };
            req_res
        })();

        let _ = unsafe { WinHttpCloseHandle(connect) };
        inner
    })();

    let _ = unsafe { WinHttpCloseHandle(session) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_commands_distinguish_silent_install_from_native_portable_handoff() {
        let target = Path::new(r"D:\应用 & Tools\100%\我的便携程序.exe");
        for source in [staged_binary(false), staged_binary(true)] {
            let setup = update_command(&source, target, false);
            assert_eq!(setup.get_program(), source);
            assert_eq!(
                setup.get_args().collect::<Vec<_>>(),
                ["setup", "--silent", "--reopen-console"]
            );
            let portable = update_command(&source, target, true);
            assert_eq!(portable.get_program(), source);
            let mut args = portable.get_args();
            assert_eq!(args.next().unwrap(), "apply-portable-update");
            assert_eq!(args.next().unwrap(), target);
            assert_eq!(
                args.next().unwrap().to_str().unwrap(),
                std::process::id().to_string()
            );
            assert_eq!(args.next(), None);
        }
    }

    #[test]
    fn portable_handoff_rejects_unstaged_sources_and_missing_targets() {
        let invalid = Path::new("not-an-update.exe");
        assert!(!is_staged_setup(invalid));
        assert!(replace_portable_update(invalid, &staged_binary(false), 0).is_err());
        assert!(replace_portable_update(&staged_binary(false), invalid, 0).is_err());
    }

    #[test]
    fn parses_and_compares_semver() {
        assert_eq!(parse_semver("v0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver("1.2.3-beta.1"), Some((1, 2, 3)));
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.9", "0.2.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
    }

    #[test]
    fn parses_release_atom_and_builds_asset_urls() {
        let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1/v0.1.1</id>
    <link rel="alternate" type="text/html" href="https://github.com/XingLingQAQ/Pylaios/releases/tag/v0.1.1"/>
    <title>Pylaios v0.1.1</title>
    <content type="html">&lt;h2&gt;更新内容&lt;/h2&gt;
&lt;ul&gt;
&lt;li&gt;支持系统代理 &amp;amp; 环境变量代理&lt;/li&gt;
&lt;/ul&gt;</content>
  </entry>
</feed>"#;
        let info = parse_latest_release_atom(xml, "0.1.0", true).unwrap();
        assert_eq!(info.tag_name, "v0.1.1");
        assert_eq!(info.latest_version, "0.1.1");
        assert!(info.has_update);
        assert_eq!(
            info.release_url,
            "https://github.com/XingLingQAQ/Pylaios/releases/tag/v0.1.1"
        );
        assert_eq!(
            info.asset_name,
            format!("pylaios-v0.1.1-{}-setup.exe", current_arch_tag())
        );
        assert!(info.asset_url.ends_with(&info.asset_name));
        assert_eq!(
            info.checksums_url.as_deref(),
            Some("https://github.com/XingLingQAQ/Pylaios/releases/download/v0.1.1/SHA256SUMS.txt")
        );
        assert!(info.notes.contains("更新内容"));
        assert!(info.notes.contains("支持系统代理 & 环境变量代理"));

        let portable = parse_latest_release_atom(xml, "0.1.1", false).unwrap();
        assert_eq!(
            portable.asset_name,
            format!("pylaios-v0.1.1-{}.exe", current_arch_tag())
        );
        assert!(!portable.has_update);
    }

    #[test]
    fn parses_proxy_settings_and_env_urls() {
        assert_eq!(
            normalize_proxy_url("http://127.0.0.1:7890/").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            normalize_proxy_url("127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            normalize_proxy_url("https://proxy.local:8443").as_deref(),
            Some("http://proxy.local:8443")
        );
        assert_eq!(normalize_proxy_url("socks5://127.0.0.1:1080"), None);
        assert_eq!(normalize_proxy_url("  "), None);
        assert_eq!(
            proxy_from_server_setting("127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            proxy_from_server_setting("http=127.0.0.1:8080;https=127.0.0.1:8443").as_deref(),
            Some("http://127.0.0.1:8443")
        );
        assert_eq!(
            proxy_from_server_setting("http=127.0.0.1:8080").as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(proxy_from_server_setting("socks=127.0.0.1:1080"), None);
    }

    #[test]
    fn parses_sha256sums_correctly() {
        let content = "\
cfd878c984925ab501c9201f671734a1eec6e8d5c8b9c50832ef70006e8843f9  pylaios-v0.1.1-x64-setup.exe
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *pylaios-v0.1.1-x64.exe
";
        assert_eq!(
            parse_sha256sums(content, "pylaios-v0.1.1-x64-setup.exe").as_deref(),
            Some("cfd878c984925ab501c9201f671734a1eec6e8d5c8b9c50832ef70006e8843f9")
        );
        assert_eq!(
            parse_sha256sums(content, "pylaios-v0.1.1-x64.exe").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert!(parse_sha256sums(content, "missing.exe").is_none());
    }
}
