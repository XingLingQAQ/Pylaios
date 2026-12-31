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

pub use pylaios_core::now_unix_secs;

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
    NeedPicker(PickerLaunchOptions, Vec<PathBuf>),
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
    store: &mut StateStore,
    files: &[PathBuf],
    app_or_profile_id: &str,
    history_days: u32,
) -> Result<()> {
    let mut directories = std::collections::HashMap::new();
    let entries: Vec<(String, String)> = files
        .iter()
        .map(|target| {
            if target.to_str().is_some_and(pylaios_router::is_web_url) {
                return ("url".into(), String::new());
            }
            let e = if target.is_dir() {
                pylaios_core::category::FOLDER_PSEUDO_EXT.to_string()
            } else {
                target
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default()
            };
            let dir = directories
                .entry(target.parent())
                .or_insert_with(|| compute_dir_hash(target));
            (e, dir.clone())
        })
        .collect();
    let now = now_unix_secs();
    store.record_opens(&entries, app_or_profile_id, now)?;
    if history_days > 0 {
        store.prune_history(history_days, now)?;
    }
    Ok(())
}

/// Exact IDs are the common path in saved rules and picker selections.
/// Resolve aliases against the full set only when the indexed lookup misses.
pub fn launch_candidates(
    store: &StateStore,
    cfg: &PylaiosConfig,
    spec: &str,
    include_hidden: bool,
) -> Result<Vec<AppEntry>> {
    let spec = spec.trim();
    let key = spec
        .strip_prefix("profile:")
        .and_then(|k| cfg.profiles.get(k))
        .map_or(spec, |p| p.app_id.as_str());
    Ok(store.launch_candidates(key, include_hidden)?)
}

/// 将规则目标（`profile:<key>`、`app:<id>` 或无歧义应用 ID/别名/名称）解析为应用条目与可选启动预设。
pub fn resolve_target<'a>(
    cfg: &'a PylaiosConfig,
    apps: &'a [AppEntry],
    spec: &str,
) -> Result<(&'a AppEntry, Option<&'a LaunchProfile>, String)> {
    resolve_target_with_profiles(&cfg.profiles, apps, spec)
}

/// 选择器/管理后台共用同一套目标解析语义：支持 `profile:<key>`，应用 ID 精确优先，名称/别名歧义显式报错。
pub fn resolve_target_with_profiles<'a>(
    profiles: &'a std::collections::BTreeMap<String, LaunchProfile>,
    apps: &'a [AppEntry],
    spec: &str,
) -> Result<(&'a AppEntry, Option<&'a LaunchProfile>, String)> {
    let trimmed = spec.trim();
    if let Some(profile_key) = trimmed.strip_prefix("profile:") {
        let profile = profiles
            .get(profile_key)
            .ok_or_else(|| anyhow!("未找到启动预设 `{profile_key}`"))?;
        let app = find_app_unambiguous(apps, &profile.app_id)
            .with_context(|| format!("解析启动预设 `{profile_key}` 引用的应用失败"))?;
        return Ok((app, Some(profile), trimmed.to_string()));
    }

    let app = find_app_unambiguous(apps, trimmed)?;
    Ok((app, None, app.id.clone()))
}

fn find_app_unambiguous<'a>(apps: &'a [AppEntry], key: &str) -> Result<&'a AppEntry> {
    // 1. 优先唯一精确匹配应用 ID，避免被其他应用的别名或名称遮蔽
    if let Some(exact) = apps.iter().find(|a| a.matches_id(key)) {
        return Ok(exact);
    }

    // 2. 再收集全部别名/名称匹配项；存在多个候选时明确报歧义错误，绝不静默取第一个
    let matches: Vec<&AppEntry> = apps.iter().filter(|a| a.matches_name(key)).collect();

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
#[cfg(test)]
pub fn apply_picker_candidate_rules(
    cfg: &PylaiosConfig,
    apps: Vec<AppEntry>,
    filter_candidates: &[String],
    pin_candidates: &[String],
) -> (Vec<AppEntry>, Vec<String>) {
    let filtered = pylaios_router::expand_candidates(cfg, &apps, filter_candidates);
    let pinned = pylaios_router::expand_candidates(cfg, &apps, pin_candidates);
    let ids = pinned
        .iter()
        .chain(&filtered)
        .map(|(_, id)| id.clone())
        .collect();
    let mut working = Vec::new();
    // Profiles are separate picker rows, never persisted as fake applications.
    for (app, id) in if filter_candidates.is_empty() {
        pinned
    } else {
        filtered
    } {
        if let Some(key) = id.strip_prefix("profile:") {
            let mut choice = app.clone();
            // 配置缺失/并发删除时回退显示 profile key，避免索引 panic 崩溃选择器。
            let profile_label = cfg
                .profiles
                .get(key)
                .map(|p| p.label.as_str())
                .unwrap_or(key);
            choice.name = format!("{} · {} [方案]", profile_label, app.name);
            choice.id = id;
            (choice.pinyin_full, choice.pinyin_abbr) =
                pylaios_discovery::build_pinyin_keys(&choice.name);
            working.push(choice);
        } else if !filter_candidates.is_empty() {
            working.push(app.clone());
        }
    }
    if filter_candidates.is_empty() {
        working.extend(apps.into_iter().filter(|a| !a.hidden));
    }
    (working, ids)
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

    // URLs bypass all filesystem probes (including directory-level rules). Both
    // IPC and in-process pickers receive the exact same cleaned launch argument.
    if let Some(raw) = files[0].to_str().filter(|s| pylaios_router::is_web_url(s)) {
        let (decision, cleaned) = pylaios_router::evaluate_url_rules(cfg, raw, force_picker)?;
        let mut targets = files.to_vec();
        targets[0] = cleaned.into();
        return dispatch(paths, cfg, &targets, elevate, force_picker, true, decision);
    }

    // 仅当最近的 `.openwith.toml` 已通过精确 SHA-256 信任校验时，才将其规则前置合并（优先级高于全局规则）
    let mut effective_cfg: Option<PylaiosConfig> = None;
    match find_nearest_dir_config(&files[0]) {
        Ok(Some(discovered)) => {
            let store = StateStore::open(&paths.state_db)?;
            if store.is_dir_config_trusted(&discovered.dir_path, &discovered.sha256_hex)? {
                let parsed =
                    parse_trusted_dir_config(&discovered.raw_bytes).with_context(|| {
                        format!("解析受信任目录配置 {} 失败", discovered.file_path.display())
                    })?;
                if !parsed.rules.is_empty() {
                    let mut merged = cfg.clone();
                    let mut combined = parsed.rules;
                    combined.extend(merged.rules);
                    merged.rules = combined;
                    effective_cfg = Some(merged);
                }
            } else {
                eprintln!(
                    "[Pylaios] 检测到未受信任或已变更的目录配置 {}，已忽略（如需启用请执行 `pylaios trust \"{}\"`）。",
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
    dispatch(paths, cfg, files, elevate, force_picker, false, decision)
}

/// 路由未命中任何规则时，优先用系统已记住的默认程序/默认浏览器直接打开；
/// 没有可用默认程序（例如未关联文件接管尚未选择过应用）或默认程序是 Pylaios 自身时返回 `None`，
/// 由调用方继续回退到 Pylaios 选择器。
pub(crate) fn try_open_with_system_default(
    files: &[PathBuf],
    is_url: bool,
    elevate: bool,
) -> Result<Option<RouteDispatchOutcome>> {
    if files.is_empty() {
        return Ok(None);
    }
    let Some(targets) = files
        .iter()
        .map(|p| p.to_str())
        .collect::<Option<Vec<&str>>>()
    else {
        return Ok(None);
    };
    if is_url {
        if targets.len() != 1 || !pylaios_win_bridge::has_system_default_url_handler(targets[0]) {
            return Ok(None);
        }
    } else if !files
        .iter()
        .all(|f| pylaios_win_bridge::has_system_default_handler(f))
    {
        return Ok(None);
    }
    let mut opened = 0usize;
    for target in &targets {
        match pylaios_win_bridge::open_with_system_default(target, elevate) {
            Ok(()) => opened += 1,
            Err(err) => {
                eprintln!(
                    "[Pylaios] 使用系统默认程序打开 `{target}` 失败，将回退到 Pylaios 选择器: {err}"
                );
            }
        }
    }
    if opened == 0 {
        // 默认程序命令存在但实际唤起失败（例如关联损坏/应用被卸载）时，回退选择器让用户手动选择。
        return Ok(None);
    }
    Ok(Some(RouteDispatchOutcome::SilentOpened(
        if opened == files.len() {
            format!(
                "未命中路由规则，已使用系统默认程序打开 {} 个目标。",
                files.len()
            )
        } else {
            format!(
                "未命中路由规则，已使用系统默认程序打开 {opened}/{} 个目标；其余目标打开失败，请手动重试。",
                files.len()
            )
        },
    )))
}

fn dispatch(
    paths: &StoragePaths,
    cfg: &PylaiosConfig,
    files: &[PathBuf],
    elevate: bool,
    force_picker: bool,
    is_url: bool,
    decision: RouteDecision,
) -> Result<RouteDispatchOutcome> {
    let picker = |opts| Ok(RouteDispatchOutcome::NeedPicker(opts, files.to_vec()));
    match decision {
        RouteDecision::SilentOpen { rule_name, target } => {
            let mut store = StateStore::open(&paths.state_db)?;
            let apps = launch_candidates(&store, cfg, &target, true)?;
            let (app, profile, history_id) = resolve_target(cfg, &apps, &target)?;
            let plans = build_launch_plans(app, profile, files, elevate)?;
            execute_plans(&plans)?;
            if !cfg.general.incognito {
                record_open_history(&mut store, files, &history_id, cfg.general.history_days)?;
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
        } => picker(PickerLaunchOptions {
            elevate,
            rule_banner: Some(format!("已按规则「{rule_name}」筛选推荐应用")),
            filter_candidates: candidates,
            pin_candidates: Vec::new(),
        }),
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
            picker(PickerLaunchOptions {
                elevate,
                rule_banner: Some(banner),
                filter_candidates: Vec::new(),
                pin_candidates: candidates,
            })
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
            picker(PickerLaunchOptions {
                elevate,
                rule_banner: Some(format!(
                    "安全提示：命中拦截规则「{rule_name}」{zone_text}，请确认后再选择打开方式"
                )),
                filter_candidates: candidates,
                pin_candidates: Vec::new(),
            })
        }
        RouteDecision::FallbackPicker => {
            if !force_picker
                && let Some(outcome) = try_open_with_system_default(files, is_url, elevate)?
            {
                return Ok(outcome);
            }
            picker(PickerLaunchOptions {
                elevate,
                ..Default::default()
            })
        }
    }
}

/// 优先通过 Named Pipe 毫秒级唤醒常驻预热选择器宿主；若宿主未就绪或含非 UTF-8 路径则返回 false。
pub fn try_show_via_picker_host(files: &[PathBuf], opts: &PickerLaunchOptions) -> bool {
    let Some(utf8_files) = files
        .iter()
        .map(|p| p.to_str().map(str::to_string))
        .collect::<Option<Vec<String>>>()
    else {
        return false;
    };
    let Ok(pipe_name) = pylaios_ipc::picker_host_pipe_name() else {
        return false;
    };
    let req = pylaios_ipc::IpcRequest::ShowPicker {
        files: utf8_files,
        elevate: opts.elevate,
        rule_banner: opts.rule_banner.clone(),
        filter_candidates: opts.filter_candidates.clone(),
        pin_candidates: opts.pin_candidates.clone(),
    };
    matches!(
        pylaios_ipc::send_request(&pipe_name, &req, 600),
        Ok(pylaios_ipc::IpcResponse::Accepted { .. })
    )
}

/// 优先唤醒常驻预热选择器宿主；未就绪时回退拉起独立 Picker 子进程并传递筛选/置顶/告警参数。
pub fn spawn_picker_process(
    exe_path: &Path,
    files: &[PathBuf],
    opts: &PickerLaunchOptions,
) -> Result<()> {
    if try_show_via_picker_host(files, opts) {
        return Ok(());
    }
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
            category: "浏览器/开发".into(),
            category_manual: false,
            updated_at: 0,
        }
    }

    #[test]
    fn profile_and_app_remain_distinct_picker_launches() {
        let mut cfg = PylaiosConfig::default();
        let apps = vec![dummy_app("app:web", "Browser", &[])];
        cfg.profiles.insert(
            "dev".into(),
            LaunchProfile {
                app_id: "app:web".into(),
                label: "Work".into(),
                args: vec!["--dev".into(), "{path}".into()],
                cwd: None,
                env: Default::default(),
                elevate: false,
                multi_file: Default::default(),
            },
        );
        let (visible, pinned) = apply_picker_candidate_rules(
            &cfg,
            apps.clone(),
            &["profile:dev".into(), "category:浏览器".into()],
            &[],
        );
        assert_eq!(pinned, ["profile:dev", "app:web"]);
        assert_eq!(visible[0].id, "profile:dev");
        assert_eq!(visible[1].id, "app:web");
        for id in ["app:web", "app:app:web"] {
            assert_eq!(resolve_target(&cfg, &apps, id).unwrap().0.id, "app:web");
        }
        let (app, profile, _) = resolve_target(&cfg, &apps, &visible[0].id).unwrap();
        assert_eq!(
            build_launch_plans(app, profile, &["https://example.org".into()], false).unwrap()[0]
                .args,
            ["--dev", "https://example.org"]
        );
        assert!(
            apply_picker_candidate_rules(&cfg, apps, &["category:空".into()], &[])
                .0
                .is_empty()
        );
    }

    #[test]
    fn indexed_launch_keeps_legacy_ids_hidden_policy_and_alias_ambiguity() {
        let mut store = StateStore::open(Path::new(":memory:")).unwrap();
        let mut cfg = PylaiosConfig::default();
        let profile = serde_json::from_value(serde_json::json!({
            "app_id": "app:app:b", "label": "Work"
        }))
        .unwrap();
        cfg.profiles.insert("dev".into(), profile);
        let apps = [
            dummy_app("app:a", "A", &["shared"]),
            dummy_app("app:b", "B", &["shared"]),
        ];
        store.upsert_apps(&apps).unwrap();
        for key in ["app:b", "app:app:b", "profile:dev"] {
            let found = launch_candidates(&store, &cfg, key, false).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(resolve_target(&cfg, &found, key).unwrap().0.id, "app:b");
        }
        let found = launch_candidates(&store, &cfg, "shared", false).unwrap();
        assert!(resolve_target(&cfg, &found, "shared").is_err());
        store.set_app_hidden("app:b", true).unwrap();
        let visible = launch_candidates(&store, &cfg, "profile:dev", false).unwrap();
        assert!(resolve_target(&cfg, &visible, "profile:dev").is_err());
        let full = launch_candidates(&store, &cfg, "profile:dev", true).unwrap();
        assert!(resolve_target(&cfg, &full, "profile:dev").unwrap().0.hidden);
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

    #[test]
    fn ext_filter_picker_rule_narrows_candidates_for_dot_d_file() {
        let mut cfg = PylaiosConfig::default();
        cfg.rules.push(pylaios_core::RoutingRule {
            name: "1".into(),
            enabled: true,
            when_profile: Vec::new(),
            ext: vec!["d".into()],
            mime_prefix: None,
            dir_paths: Vec::new(),
            dir_recursive: true,
            has_ancestor: Vec::new(),
            min_size: None,
            when_process_running: None,
            file_count: None,
            zone_id_min: None,
            action: pylaios_core::RuleAction::FilterPicker,
            target: None,
            candidates: vec!["app:a1".into(), "app:a2".into()],
        });
        let ctx = enrich_request(
            &[PathBuf::from(r"C:\Temp\demo.d")],
            "work",
            ModifierState::default(),
            EnrichOptions::from_rules(&cfg.rules),
        )
        .unwrap();
        let decision = evaluate_rules(&cfg, &ctx).unwrap();
        let RouteDecision::FilterPicker {
            rule_name,
            candidates,
        } = decision
        else {
            panic!("expected FilterPicker, got {decision:?}");
        };
        assert_eq!(rule_name, "1");
        let apps = vec![
            dummy_app("app:a1", "App One", &[]),
            dummy_app("app:a2", "App Two", &[]),
            dummy_app("app:a3", "Other App", &[]),
        ];
        let (visible, pinned) = apply_picker_candidate_rules(&cfg, apps, &candidates, &[]);
        let visible_ids: Vec<&str> = visible.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(visible_ids, ["app:a1", "app:a2"]);
        assert_eq!(pinned, ["app:a1", "app:a2"]);
    }
}
