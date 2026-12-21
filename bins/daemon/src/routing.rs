use anyhow::{Context, Result, anyhow, bail};
use pylaios_core::{AppEntry, LaunchProfile, PylaiosConfig, StoragePaths};
use pylaios_discovery::{StateStore, scanner::normalize_path_key_bytes};
use pylaios_executor::{build_launch_plans, execute_plans};
use pylaios_router::{
    EnrichOptions, ModifierState, RouteDecision, enrich_request, evaluate_rules,
    find_nearest_dir_config, parse_trusted_dir_config,
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default)]
pub struct PickerLaunchOptions {
    pub elevate: bool,
    pub rule_banner: Option<String>,
    pub filter_candidates: Vec<String>,
    pub pin_candidates: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum RouteDispatchOutcome {
    SilentOpened(String),
    NeedPicker(PickerLaunchOptions),
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn compute_dir_hash(target: &Path) -> String {
    let Some(parent) = target.parent() else {
        return String::new();
    };
    let key_bytes = normalize_path_key_bytes(parent);
    let mut hasher = Sha256::new();
    hasher.update(&key_bytes);
    format!("{:x}", hasher.finalize())
}

pub fn record_open_history(
    db_path: &Path,
    files: &[PathBuf],
    app_or_profile_id: &str,
    history_days: u32,
) -> Result<()> {
    let mut store = StateStore::open(db_path)?;
    let entries: Vec<(String, String)> = files
        .iter()
        .map(|target| {
            let e = target
                .extension()
                .and_then(|s| s.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            (e, compute_dir_hash(target))
        })
        .collect();
    let now = now_unix_secs();
    store.record_opens(&entries, app_or_profile_id, now)?;
    if history_days > 0 {
        store.prune_history(history_days, now)?;
    }
    Ok(())
}

/// 将规则目标（`profile:<key>`、`app:<id>` 或无歧义应用 ID/别名/名称）解析为应用条目与可选启动预设。
pub fn resolve_target<'a>(
    cfg: &'a PylaiosConfig,
    apps: &'a [AppEntry],
    spec: &str,
) -> Result<(&'a AppEntry, Option<&'a LaunchProfile>, String)> {
    let trimmed = spec.trim();
    if let Some(profile_key) = trimmed.strip_prefix("profile:") {
        let profile = cfg
            .profiles
            .get(profile_key)
            .ok_or_else(|| anyhow!("未找到启动预设 `{profile_key}`"))?;
        let app = find_app_unambiguous(apps, &profile.app_id)
            .with_context(|| format!("解析启动预设 `{profile_key}` 引用的应用失败"))?;
        return Ok((app, Some(profile), trimmed.to_string()));
    }

    let app_key = trimmed.strip_prefix("app:").unwrap_or(trimmed);
    let app = find_app_unambiguous(apps, app_key)?;
    Ok((app, None, app.id.clone()))
}

fn find_app_unambiguous<'a>(apps: &'a [AppEntry], key: &str) -> Result<&'a AppEntry> {
    // 1. 优先唯一精确匹配应用 ID，避免被其他应用的别名或名称遮蔽
    if let Some(exact) = apps.iter().find(|a| a.id == key) {
        return Ok(exact);
    }

    // 2. 再收集全部别名/名称匹配项；存在多个候选时明确报歧义错误，绝不静默取第一个
    let matches: Vec<&AppEntry> = apps
        .iter()
        .filter(|a| {
            a.aliases.iter().any(|al| al.eq_ignore_ascii_case(key))
                || a.name.eq_ignore_ascii_case(key)
        })
        .collect();

    match matches.as_slice() {
        [] => bail!("未在应用库中找到规则目标 `{key}`"),
        [single] => Ok(single),
        many => {
            let desc = many
                .iter()
                .map(|a| format!("{} ({})", a.name, a.id))
                .collect::<Vec<_>>()
                .join(", ");
            bail!("规则目标 `{key}` 存在歧义，同时匹配了多个应用：{desc}，请改用精确 app:<id>");
        }
    }
}

/// 根据候选过滤与置顶列表裁剪和排序 Picker 展示的应用列表。
pub fn apply_picker_candidate_rules(
    apps: Vec<AppEntry>,
    filter_candidates: &[String],
    pin_candidates: &[String],
) -> Vec<AppEntry> {
    let mut working = if filter_candidates.is_empty() {
        apps
    } else {
        apps.into_iter()
            .filter(|a| candidate_matches(a, filter_candidates))
            .collect()
    };

    if !pin_candidates.is_empty() {
        working.sort_by_key(|a| {
            pin_candidates
                .iter()
                .position(|spec| {
                    let key = spec.strip_prefix("app:").unwrap_or(spec);
                    a.id == key
                        || a.aliases.iter().any(|al| al.eq_ignore_ascii_case(key))
                        || a.name.eq_ignore_ascii_case(key)
                })
                .unwrap_or(usize::MAX)
        });
    }
    working
}

fn candidate_matches(app: &AppEntry, specs: &[String]) -> bool {
    specs.iter().any(|spec| {
        let key = spec.strip_prefix("app:").unwrap_or(spec);
        app.id == key
            || app.aliases.iter().any(|al| al.eq_ignore_ascii_case(key))
            || app.name.eq_ignore_ascii_case(key)
    })
}

/// 执行完整的意图路由：合并受信任的目录级 `.openwith.toml` 规则 → 采集上下文 → 评估规则 → 静默直开或返回 Picker 参数。
pub fn evaluate_and_dispatch(
    paths: &StoragePaths,
    cfg: &PylaiosConfig,
    files: &[PathBuf],
    force_picker: bool,
    elevate: bool,
) -> Result<RouteDispatchOutcome> {
    if files.is_empty() {
        bail!("路由目标文件列表不能为空");
    }

    // 仅当最近的 `.openwith.toml` 已通过精确 SHA-256 信任校验时，才将其规则前置合并（优先级高于全局规则）
    let mut effective_cfg: Option<PylaiosConfig> = None;
    match find_nearest_dir_config(&files[0]) {
        Ok(Some(discovered)) => {
            let store = StateStore::open(&paths.state_db)?;
            if store.is_dir_config_trusted(&discovered.dir_path, &discovered.sha256_hex)? {
                let parsed = parse_trusted_dir_config(&discovered.raw_bytes)
                    .with_context(|| format!("解析受信任目录配置 {} 失败", discovered.file_path.display()))?;
                if !parsed.rules.is_empty() {
                    let mut merged = cfg.clone();
                    let mut combined = parsed.rules;
                    combined.extend(merged.rules);
                    merged.rules = combined;
                    effective_cfg = Some(merged);
                }
            } else {
                eprintln!(
                    "[Pylaios] 检测到未受信任或已变更的目录配置 {}，已忽略（如需启用请执行 `pyl trust \"{}\"`）。",
                    discovered.file_path.display(),
                    discovered.dir_path.display()
                );
            }
        }
        Ok(None) => {}
        Err(err) => {
            eprintln!("[Pylaios] 检查目录级 .openwith.toml 时出错（已忽略并继续全局路由）: {err}");
        }
    }
    let active_cfg = effective_cfg.as_ref().unwrap_or(cfg);

    let opts = EnrichOptions::from_rules(&active_cfg.rules);
    let ctx = enrich_request(
        files,
        &active_cfg.general.active_profile,
        ModifierState {
            shift: force_picker,
            ..Default::default()
        },
        opts,
    )
    .context("采集目标文件上下文失败")?;

    let decision = evaluate_rules(active_cfg, &ctx).context("路由规则求值失败")?;
    match decision {
        RouteDecision::SilentOpen { rule_name, target } => {
            let store = StateStore::open(&paths.state_db)?;
            let apps = store.list_apps(true)?;
            let (app, profile, history_id) = resolve_target(cfg, &apps, &target)?;
            let plans = build_launch_plans(app, profile, files, elevate)?;
            execute_plans(&plans)?;
            if !cfg.general.incognito {
                record_open_history(&paths.state_db, files, &history_id, cfg.general.history_days)?;
            }
            Ok(RouteDispatchOutcome::SilentOpened(format!(
                "命中规则「{rule_name}」，已通过「{}」静默打开 {} 个目标。",
                app.name,
                files.len()
            )))
        }
        RouteDecision::FilterPicker {
            rule_name,
            candidates,
        } => Ok(RouteDispatchOutcome::NeedPicker(PickerLaunchOptions {
            elevate,
            rule_banner: Some(format!("已按规则「{rule_name}」筛选推荐应用")),
            filter_candidates: candidates,
            pin_candidates: Vec::new(),
        })),
        RouteDecision::PinPicker {
            rule_name,
            candidates,
            forced_by_shift,
        } => {
            let banner = if forced_by_shift {
                format!("已响应 Shift 强弹覆盖（原命中规则「{rule_name}」）")
            } else {
                format!("已按规则「{rule_name}」置顶推荐应用")
            };
            Ok(RouteDispatchOutcome::NeedPicker(PickerLaunchOptions {
                elevate,
                rule_banner: Some(banner),
                filter_candidates: Vec::new(),
                pin_candidates: candidates,
            }))
        }
        RouteDecision::BlockWarn {
            rule_name,
            candidates,
            zone_id,
            ..
        } => {
            let zone_text = zone_id
                .map(|z| format!(" (ZoneId={z})"))
                .unwrap_or_default();
            Ok(RouteDispatchOutcome::NeedPicker(PickerLaunchOptions {
                elevate,
                rule_banner: Some(format!(
                    "安全提示：命中拦截规则「{rule_name}」{zone_text}，请确认后再选择打开方式"
                )),
                filter_candidates: candidates,
                pin_candidates: Vec::new(),
            }))
        }
        RouteDecision::FallbackPicker => Ok(RouteDispatchOutcome::NeedPicker(PickerLaunchOptions {
            elevate,
            rule_banner: None,
            filter_candidates: Vec::new(),
            pin_candidates: Vec::new(),
        })),
    }
}

/// 由守护进程拉起独立 Picker 子进程并传递筛选/置顶/告警参数。
pub fn spawn_picker_process(
    exe_path: &Path,
    files: &[PathBuf],
    opts: &PickerLaunchOptions,
) -> Result<()> {
    let mut cmd = std::process::Command::new(exe_path);
    cmd.arg("pick");
    if opts.elevate {
        cmd.arg("--elevate");
    }
    if let Some(banner) = &opts.rule_banner {
        cmd.arg("--rule-banner").arg(banner);
    }
    for c in &opts.filter_candidates {
        cmd.arg("--filter").arg(c);
    }
    for c in &opts.pin_candidates {
        cmd.arg("--pin").arg(c);
    }
    cmd.arg("--");
    for f in files {
        cmd.arg(f);
    }
    cmd.spawn().context("拉起 Picker 窗口进程失败")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pylaios_core::AppSourceKind;

    fn dummy_app(id: &str, name: &str, aliases: &[&str]) -> AppEntry {
        AppEntry {
            id: id.to_string(),
            name: name.to_string(),
            pinyin_full: String::new(),
            pinyin_abbr: String::new(),
            exec_path: PathBuf::from(r"C:\Apps\dummy.exe"),
            aumid: None,
            source: AppSourceKind::CustomDir,
            default_args: Vec::new(),
            working_dir: None,
            icon_location: None,
            aliases: aliases.iter().map(|s| (*s).to_string()).collect(),
            hidden: false,
            updated_at: 0,
        }
    }

    #[test]
    fn exact_id_is_never_shadowed_by_earlier_alias() {
        let cfg = PylaiosConfig::default();
        let apps = vec![
            dummy_app("other-id", "Fake", &["real-id"]),
            dummy_app("real-id", "Real App", &[]),
        ];
        let (app, _, _) = resolve_target(&cfg, &apps, "app:real-id").unwrap();
        assert_eq!(app.id, "real-id");
    }

    #[test]
    fn ambiguous_alias_returns_error_instead_of_first_match() {
        let cfg = PylaiosConfig::default();
        let apps = vec![
            dummy_app("id-1", "Editor A", &["code"]),
            dummy_app("id-2", "Editor B", &["code"]),
        ];
        let err = resolve_target(&cfg, &apps, "code").unwrap_err();
        assert!(err.to_string().contains("存在歧义"));
    }
}
