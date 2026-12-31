use pylaios_core::{
    AppEntry, LaunchProfile, MultiFileStrategy, TemplateError, render_args, render_single_token,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use thiserror::Error;

static PLAYLIST_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum ExecError {
    #[error("启动目标程序 `{program}` 失败: {source}")]
    Spawn {
        program: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("UAC 提权启动 `{program}` 失败（ShellExecuteW 返回码 {code}）")]
    ElevateFailed { program: PathBuf, code: isize },
    #[error("UAC 提权模式不支持向 `{program}` 注入自定义环境变量")]
    ElevatedEnvUnsupported { program: PathBuf },
    #[error("工作目录无效或不存在: `{cwd}`")]
    InvalidWorkingDir { cwd: PathBuf },
    #[error("创建临时播放列表 `{path}` 失败: {source}")]
    PlaylistIo {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("目标路径包含换行符，无法写入 M3U8 播放列表: `{path}`")]
    InvalidPlaylistEntry { path: PathBuf },
    #[error("参数模板渲染失败: {0}")]
    Template(#[from] TemplateError),
    #[error("读取文件 `{path}` 计算摘要失败: {source}")]
    ReadFile {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub elevate: bool,
}

/// 根据应用条目、可选启动预设与目标文件列表构造单次或多次启动计划。
pub fn build_launch_plans(
    app: &AppEntry,
    profile: Option<&LaunchProfile>,
    targets: &[PathBuf],
    force_elevate: bool,
) -> Result<Vec<LaunchPlan>, ExecError> {
    let strategy = profile
        .map(|p| p.multi_file)
        .unwrap_or(MultiFileStrategy::Merge);
    let elevate = force_elevate || profile.is_some_and(|p| p.elevate);
    let env = profile.map(|p| p.env.clone()).unwrap_or_default();

    let raw_templates = match profile {
        Some(p) if !p.args.is_empty() => p.args.clone(),
        _ if !app.default_args.is_empty() => {
            let mut v = app.default_args.clone();
            if !v.iter().any(|a| a.contains("{path")) {
                v.push("{paths}".to_string());
            }
            v
        }
        _ => vec!["{paths}".to_string()],
    };
    // 无目标启动（后台“立即启动/测试方案”）时过滤含路径占位符的参数，避免把 `{path}` 字面量传给进程。
    let raw_templates: Vec<String> = if targets.is_empty() {
        raw_templates
            .into_iter()
            .filter(|tpl| !pylaios_core::template_uses_targets(tpl))
            .collect()
    } else {
        raw_templates
    };

    let build_one =
        |arg_targets: &[PathBuf], context_targets: &[PathBuf]| -> Result<LaunchPlan, ExecError> {
            let primary_ctx = context_targets.first().map(PathBuf::as_path);
            let args = render_args(&raw_templates, arg_targets)?;
            let cwd = match profile.and_then(|p| p.cwd.as_deref()) {
                Some(tpl) => Some(expand_env_vars(&PathBuf::from(render_single_token(
                    tpl,
                    primary_ctx,
                    context_targets,
                )?))),
                None => app.working_dir.as_deref().map(expand_env_vars),
            };

            Ok(LaunchPlan {
                program: app.exec_path.clone(),
                args,
                cwd,
                env: env.clone(),
                elevate,
            })
        };

    match strategy {
        MultiFileStrategy::Separate if targets.len() > 1 => targets
            .iter()
            .map(|t| {
                let single = std::slice::from_ref(t);
                build_one(single, single)
            })
            .collect(),
        MultiFileStrategy::M3u8 if targets.len() > 1 => {
            let primary_ctx = targets.first().map(PathBuf::as_path);
            let resolved_cwd = match profile.and_then(|p| p.cwd.as_deref()) {
                Some(tpl) => Some(expand_env_vars(&PathBuf::from(render_single_token(
                    tpl,
                    primary_ctx,
                    targets,
                )?))),
                None => app.working_dir.as_deref().map(expand_env_vars),
            };
            let playlist_path = write_temp_m3u8(targets, resolved_cwd.as_deref())?;
            Ok(vec![build_one(
                std::slice::from_ref(&playlist_path),
                targets,
            )?])
        }
        _ => Ok(vec![build_one(targets, targets)?]),
    }
}

/// 展开路径中的 `%VAR%` 环境变量。
/// Windows 开始菜单快捷方式的工作目录常保存为 `%HOMEDRIVE%%HOMEPATH%` 这类未展开形式，
/// 在构造启动计划时展开后再交给 `execute_plans` 校验，避免合法快捷方式因 cwd 不存在而无法启动。
#[cfg(windows)]
pub fn expand_env_vars(path: &Path) -> PathBuf {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows::core::HSTRING;

    let Some(raw) = path.to_str() else {
        return path.to_path_buf();
    };
    if !raw.contains('%') {
        return path.to_path_buf();
    }
    let src = HSTRING::from(raw);
    let required = unsafe { ExpandEnvironmentStringsW(&src, None) };
    if required == 0 || required > 32_768 {
        return path.to_path_buf();
    }
    let mut buf = vec![0u16; required as usize];
    let written = unsafe { ExpandEnvironmentStringsW(&src, Some(&mut buf)) };
    if written == 0 || written as usize > buf.len() {
        return path.to_path_buf();
    }
    let len = buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(written.saturating_sub(1) as usize);
    PathBuf::from(String::from_utf16_lossy(&buf[..len]))
}

#[cfg(not(windows))]
pub fn expand_env_vars(path: &Path) -> PathBuf {
    path.to_path_buf()
}

fn write_temp_m3u8(targets: &[PathBuf], base_cwd: Option<&Path>) -> Result<PathBuf, ExecError> {
    let dir = std::env::temp_dir().join("pylaios-playlists");
    fs::create_dir_all(&dir).map_err(|source| ExecError::PlaylistIo {
        path: dir.clone(),
        source,
    })?;

    cleanup_expired_playlists(&dir);

    let process_cwd = std::env::current_dir().map_err(|source| ExecError::PlaylistIo {
        path: dir.clone(),
        source,
    })?;
    let resolve_base = match base_cwd {
        Some(c) if c.is_absolute() => c.to_path_buf(),
        Some(c) => process_cwd.join(c),
        None => process_cwd,
    };

    let mut content = String::from("#EXTM3U\n");
    for target in targets {
        let abs = if target.is_absolute() {
            target.clone()
        } else {
            resolve_base.join(target)
        };
        let s = abs
            .to_str()
            .ok_or_else(|| TemplateError::NonUtf8Path { path: abs.clone() })?;
        let clean = normalize_m3u8_entry(s);
        if clean.contains('\n') || clean.contains('\r') {
            return Err(ExecError::InvalidPlaylistEntry {
                path: target.clone(),
            });
        }
        content.push_str(&clean);
        content.push('\n');
    }

    let pid = std::process::id();
    for attempt in 0..8u32 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = PLAYLIST_SEQ.fetch_add(1, Ordering::Relaxed);
        let mut hasher = Sha256::new();
        hasher.update(pid.to_le_bytes());
        hasher.update(nanos.to_le_bytes());
        hasher.update(seq.to_le_bytes());
        hasher.update(attempt.to_le_bytes());
        let token = format!("{:x}", hasher.finalize());
        let playlist_path = dir.join(format!("pylaios_{}.m3u8", &token[..24]));

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&playlist_path)
        {
            Ok(mut file) => {
                if let Err(source) = file.write_all(content.as_bytes()) {
                    drop(file);
                    let _ = fs::remove_file(&playlist_path);
                    return Err(ExecError::PlaylistIo {
                        path: playlist_path,
                        source,
                    });
                }
                return Ok(playlist_path);
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(source) => {
                return Err(ExecError::PlaylistIo {
                    path: playlist_path,
                    source,
                });
            }
        }
    }

    Err(ExecError::PlaylistIo {
        path: dir,
        source: std::io::Error::new(ErrorKind::AlreadyExists, "无法生成唯一临时播放列表文件名"),
    })
}

fn normalize_m3u8_entry(raw: &str) -> String {
    if raw.len() >= 8 && raw.as_bytes()[..8].eq_ignore_ascii_case(br"\\?\UNC\") {
        return format!(r"\\{}", &raw[8..]);
    }
    raw.strip_prefix(r"\\?\").unwrap_or(raw).to_string()
}

fn cleanup_expired_playlists(dir: &Path) {
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(24 * 3600))
        .unwrap_or(UNIX_EPOCH);
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("m3u8") {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && let Ok(mtime) = meta.modified()
            && mtime < cutoff
        {
            let _ = fs::remove_file(&path);
        }
    }
}

/// 执行启动计划（普通模式走 `Command::spawn`，提权模式走 Win32 `ShellExecuteW("runas")`）。
pub fn execute_plans(plans: &[LaunchPlan]) -> Result<(), ExecError> {
    for plan in plans {
        if let Some(cwd) = &plan.cwd
            && !cwd.is_dir()
        {
            return Err(ExecError::InvalidWorkingDir { cwd: cwd.clone() });
        }

        if plan.elevate {
            if !plan.env.is_empty() {
                return Err(ExecError::ElevatedEnvUnsupported {
                    program: plan.program.clone(),
                });
            }
            spawn_elevated(plan)?;
        } else {
            let mut cmd = Command::new(&plan.program);
            cmd.args(&plan.args);
            if let Some(cwd) = &plan.cwd {
                cmd.current_dir(cwd);
            }
            for (k, v) in &plan.env {
                cmd.env(k, v);
            }
            cmd.spawn().map_err(|source| ExecError::Spawn {
                program: plan.program.clone(),
                source,
            })?;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn spawn_elevated(plan: &LaunchPlan) -> Result<(), ExecError> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::HSTRING;

    let verb = HSTRING::from("runas");
    let file = HSTRING::from(plan.program.as_os_str());
    let joined_args = join_windows_args(&plan.args);
    let params = HSTRING::from(joined_args);
    let dir = plan
        .cwd
        .as_ref()
        .map(|p| HSTRING::from(p.as_os_str()))
        .unwrap_or_default();

    let ret = unsafe { ShellExecuteW(None, &verb, &file, &params, &dir, SW_SHOWNORMAL) };
    let code = ret.0 as isize;
    if code <= 32 {
        return Err(ExecError::ElevateFailed {
            program: plan.program.clone(),
            code,
        });
    }
    Ok(())
}

#[cfg(not(windows))]
fn spawn_elevated(plan: &LaunchPlan) -> Result<(), ExecError> {
    Err(ExecError::ElevateFailed {
        program: plan.program.clone(),
        code: -1,
    })
}

/// 按 Windows CreateProcess 规则安全转义命令行参数，供 `ShellExecuteW` 传递。
pub fn join_windows_args(args: &[String]) -> String {
    args.iter()
        .map(|arg| quote_windows_arg(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// 内置微命令：流式计算文件 SHA256 十六进制摘要。
pub fn compute_file_sha256(path: &Path) -> Result<String, ExecError> {
    let file = File::open(path).map_err(|source| ExecError::ReadFile {
        path: path.to_path_buf(),
        source,
    })?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|source| ExecError::ReadFile {
                path: path.to_path_buf(),
                source,
            })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pylaios_core::AppSourceKind;

    fn sample_app() -> AppEntry {
        AppEntry {
            id: "app:test".into(),
            name: "Test".into(),
            pinyin_full: "test".into(),
            pinyin_abbr: "t".into(),
            exec_path: PathBuf::from(r"C:\test.exe"),
            aumid: None,
            source: AppSourceKind::CustomDir,
            default_args: vec![],
            working_dir: None,
            icon_location: None,
            aliases: vec![],
            hidden: false,
            category: "其他".into(),
            category_manual: false,
            updated_at: 0,
        }
    }

    #[test]
    fn quotes_windows_args_with_spaces_and_trailing_backslash() {
        let joined = join_windows_args(&[
            "-r".to_string(),
            r"D:\My Projects\Pylaios\".to_string(),
            r#"say "hi""#.to_string(),
        ]);
        assert_eq!(joined, r#"-r "D:\My Projects\Pylaios\\" "say \"hi\"""#);
    }

    #[cfg(windows)]
    #[test]
    fn expands_shortcut_env_vars_in_working_dir() {
        let mut app = sample_app();
        app.working_dir = Some(PathBuf::from(r"%HOMEDRIVE%%HOMEPATH%"));
        let plans = build_launch_plans(&app, None, &[], false).unwrap();
        let cwd = plans[0].cwd.clone().expect("cwd should be present");
        assert!(
            !cwd.to_string_lossy().contains('%'),
            "cwd={}",
            cwd.display()
        );
        assert!(cwd.is_dir(), "cwd={}", cwd.display());
    }

    #[test]
    fn no_target_launch_drops_path_placeholder_args() {
        let app = sample_app();
        let profile = LaunchProfile {
            app_id: "app:test".into(),
            label: "Dev".into(),
            args: vec!["--dev".into(), "{path}".into(), "--fixed".into()],
            cwd: None,
            env: BTreeMap::new(),
            elevate: false,
            multi_file: MultiFileStrategy::Merge,
        };
        let plans = build_launch_plans(&app, Some(&profile), &[], false).unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].args, vec!["--dev", "--fixed"]);
    }

    #[test]
    fn builds_separate_plans_when_requested() {
        let app = sample_app();
        let profile = LaunchProfile {
            app_id: "app:test".into(),
            label: "Separate".into(),
            args: vec!["--file".into(), "{path}".into()],
            cwd: None,
            env: BTreeMap::new(),
            elevate: false,
            multi_file: MultiFileStrategy::Separate,
        };
        let targets = vec![PathBuf::from("a.txt"), PathBuf::from("b.txt")];
        let plans = build_launch_plans(&app, Some(&profile), &targets, false).unwrap();
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].args, vec!["--file", "a.txt"]);
        assert_eq!(plans[1].args, vec!["--file", "b.txt"]);
    }

    #[test]
    fn builds_m3u8_playlist_for_multiple_targets() {
        let app = sample_app();
        let profile = LaunchProfile {
            app_id: "app:test".into(),
            label: "Playlist".into(),
            args: vec!["--playlist".into(), "{path}".into()],
            cwd: Some("{dir}".into()),
            env: BTreeMap::new(),
            elevate: false,
            multi_file: MultiFileStrategy::M3u8,
        };
        let targets = vec![
            PathBuf::from(r"D:\Music\1.flac"),
            PathBuf::from(r"\\?\Unc\nas\music\2.flac"),
        ];
        let plans = build_launch_plans(&app, Some(&profile), &targets, false).unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].cwd, Some(PathBuf::from(r"D:\Music")));
        assert_eq!(plans[0].args[0], "--playlist");
        let m3u8_path = PathBuf::from(&plans[0].args[1]);
        assert_eq!(m3u8_path.extension().and_then(|e| e.to_str()), Some("m3u8"));
        let body = fs::read_to_string(&m3u8_path).unwrap();
        assert_eq!(body, "#EXTM3U\nD:\\Music\\1.flac\n\\\\nas\\music\\2.flac\n");
        let _ = fs::remove_file(&m3u8_path);
    }

    #[test]
    fn rejects_invalid_cwd_and_elevated_env() {
        let bad_cwd_plan = LaunchPlan {
            program: PathBuf::from(r"C:\nonexistent.exe"),
            args: vec![],
            cwd: Some(PathBuf::from(r"Z:\definitely_not_existing_pylaios_dir")),
            env: BTreeMap::new(),
            elevate: false,
        };
        assert!(matches!(
            execute_plans(&[bad_cwd_plan]),
            Err(ExecError::InvalidWorkingDir { .. })
        ));

        let mut env = BTreeMap::new();
        env.insert("FOO".to_string(), "BAR".to_string());
        let elevated_env_plan = LaunchPlan {
            program: PathBuf::from(r"C:\nonexistent.exe"),
            args: vec![],
            cwd: None,
            env,
            elevate: true,
        };
        assert!(matches!(
            execute_plans(&[elevated_env_plan]),
            Err(ExecError::ElevatedEnvUnsupported { .. })
        ));
    }
}
