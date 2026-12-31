use crate::{
    menu,
    routing::{self, PickerLaunchOptions},
    sync_rule_ext_takeover,
};
use anyhow::{Context as _, Result, anyhow, bail};
use pylaios_core::{
    AppEntry, AppSourceKind, DiscoveryConfig, GeneralSettingsPatch, LaunchProfile, MemoryMode,
    ModifierConfig, PickerLayout, PylaiosConfig, RoutingRule, RuleAction, StoragePaths, ThemeMode,
    UrlRule, WindowPosition,
    category::{self, CategoryChange},
    delete_launch_profile, load_or_create_config, now_unix_secs, patch_general_settings_ext,
    replace_file_rules, replace_url_rules, save_discovery_config, save_launch_profile,
    save_modifiers_config,
};
use pylaios_discovery::{StateStore, build_pinyin_keys, compute_app_id, discover_all};
use pylaios_executor::{build_launch_plans, execute_plans, expand_env_vars};
use pylaios_ipc::{IpcError, IpcRequest, IpcResponse, PipeServer, picker_host_pipe_name};
use pylaios_router::{
    RequestContext, expand_candidates, is_web_url, parse_trusted_dir_config, read_dir_config_in,
    trace_file_rules, trace_url_rules,
};
use pylaios_ui::{Context, Desktop, HostEvent, View, build_file_peek, run_window};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct GeneralPatch {
    theme: Option<ThemeMode>,
    motion: Option<pylaios_core::MotionMode>,
    picker_layout: Option<PickerLayout>,
    window_position: Option<WindowPosition>,
    memory_mode: Option<MemoryMode>,
    active_profile: Option<String>,
    hotkey: Option<String>,
    enable_quick_preview: Option<bool>,
    autostart: Option<bool>,
    auto_check_updates: Option<bool>,
    auto_update: Option<bool>,
    incognito: Option<bool>,
    history_days: Option<u32>,
}

#[derive(Deserialize)]
struct AppEdit {
    name: String,
    exec_path: PathBuf,
    default_args: Vec<String>,
    working_dir: Option<PathBuf>,
    aliases: Vec<String>,
    category: String,
}

#[derive(Deserialize)]
struct RuleList<R> {
    expected: Vec<R>,
    next: Vec<(Option<usize>, R)>,
}

#[derive(Deserialize)]
struct PreviewTarget {
    paths: Vec<PathBuf>,
    size: Option<u64>,
    zone_id: Option<u32>,
    mime_type: Option<String>,
    ancestors: Vec<String>,
    processes: Vec<String>,
}

fn trace_route(cfg: &PylaiosConfig, apps: &[AppEntry], args: &Value) -> Result<Value> {
    let sample: PreviewTarget = arg(args, "subject")?;
    let primary = sample
        .paths
        .first()
        .ok_or_else(|| anyhow!("请输入要试走的路径"))?;
    let raw = primary.to_str().ok_or_else(|| anyhow!("路径不是文本"))?;
    if raw.trim().is_empty() {
        bail!("请输入要试走的路径");
    }
    let (trace, cleaned) = if args["kind"] == "url" {
        let (trace, cleaned) = trace_url_rules(cfg, raw)?;
        (trace, Some(cleaned))
    } else {
        let is_dir = raw.ends_with(['\\', '/']);
        let primary_ext = if is_dir {
            category::FOLDER_PSEUDO_EXT.to_owned()
        } else {
            primary
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
        };
        let ctx = RequestContext {
            targets: sample.paths,
            primary_ext,
            is_dir,
            size_bytes: sample.size,
            size_error: None,
            mime_type: sample.mime_type,
            mime_error: None,
            zone_id: sample.zone_id,
            zone_error: None,
            running_processes: sample
                .processes
                .into_iter()
                .map(|p| p.trim().to_ascii_lowercase())
                .collect(),
            process_error: None,
            active_profile: cfg.general.active_profile.clone(),
            modifiers: Default::default(),
        };
        (trace_file_rules(cfg, &ctx, &sample.ancestors)?, None)
    };
    let rule = trace.hit.map(|i| {
        if args["kind"] == "url" {
            let r = &cfg.url_rules[i];
            (r.action, &r.name, &r.candidates)
        } else {
            let r = &cfg.rules[i];
            (r.action, &r.name, &r.candidates)
        }
    });
    let blocked = rule.is_some_and(|(action, _, _)| action == RuleAction::BlockWarn);
    let lead = rule.map_or_else(Vec::new, |(_, _, candidates)| {
        expand_candidates(cfg, apps, candidates)
            .into_iter()
            .map(|(_, id)| id)
            .collect()
    });
    let limited = rule.is_some_and(|(action, _, candidates)| {
        action == RuleAction::FilterPicker || (blocked && !candidates.is_empty())
    });
    let banner = rule.and_then(|(action, name, _)| match action {
        RuleAction::FilterPicker => Some(format!("已按规则「{name}」筛选推荐应用")),
        RuleAction::PinPicker => Some(format!("已按规则「{name}」置顶推荐应用")),
        RuleAction::BlockWarn => Some(format!(
            "安全提示：命中拦截规则「{name}」，请确认后再选择打开方式"
        )),
        RuleAction::Open => None,
    });
    Ok(json!({
        "hit": trace.hit.map_or(-1, |i| i as i64),
        "verdicts": trace.verdicts.into_iter().map(|(state, reason)| json!({"state":state,"reason":reason})).collect::<Vec<_>>(),
        "cleaned": cleaned,
        "picker": { "lead": lead, "filter":limited.then_some(&lead), "blocked":blocked, "banner":banner }
    }))
}

struct Picker {
    files: Vec<PathBuf>,
    options: PickerLaunchOptions,
}

impl Picker {
    fn is_web(&self) -> bool {
        self.files
            .first()
            .and_then(|p| p.to_str())
            .is_some_and(is_web_url)
    }

    fn ext(&self) -> &str {
        if self.is_web() {
            return "http://";
        }
        self.files.first().map_or("", |f| {
            if f.is_dir() {
                category::FOLDER_PSEUDO_EXT
            } else {
                f.extension().and_then(|x| x.to_str()).unwrap_or("")
            }
        })
    }

    fn blocked(&self) -> bool {
        self.options
            .rule_banner
            .as_deref()
            .is_some_and(|s| s.starts_with("安全提示："))
    }

    fn narrowed(&self) -> bool {
        !self.options.filter_candidates.is_empty()
            || self
                .options
                .rule_banner
                .as_deref()
                .is_some_and(|s| s.ends_with("筛选推荐应用"))
    }

    fn filter<'a>(
        &self,
        cfg: &PylaiosConfig,
        apps: &'a [AppEntry],
    ) -> Option<Vec<(&'a AppEntry, String)>> {
        self.narrowed()
            .then(|| expand_candidates(cfg, apps, &self.options.filter_candidates))
    }

    // Resolve names and profile references before narrowing the snapshot. A profile
    // needs its backing application's icon and label, but not a default launch option.
    fn narrow_snapshot(
        &self,
        cfg: &PylaiosConfig,
        apps: &mut Vec<AppEntry>,
    ) -> Option<Vec<String>> {
        let matches = self.filter(cfg, apps)?;
        let mut visible = HashSet::with_capacity(matches.len());
        let ids = matches
            .into_iter()
            .map(|(app, id)| {
                visible.insert(app.id.clone());
                id
            })
            .collect();
        apps.retain(|app| visible.contains(&app.id));
        Some(ids)
    }

    fn require_ack(&self, args: &Value) -> Result<()> {
        if self.blocked() && args["confirmed"] != true {
            bail!("请先确认安全提示，再选择打开方式")
        }
        Ok(())
    }
}

// New defaults belong just before the first matching fallback, never ahead of
// more specific conditions. Preserve the original rules and TOML table identities.
fn remembered_file_rules(
    rules: &[RoutingRule],
    ext: &str,
    reference: &str,
    label: &str,
) -> Result<Vec<(Option<usize>, RoutingRule)>> {
    let at = rules
        .iter()
        .position(|r| {
            r.enabled
                && !r.has_extra_file_conditions()
                && (r.ext.is_empty()
                    || r.ext
                        .iter()
                        .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(ext)))
        })
        .unwrap_or(rules.len());
    let mut next: Vec<_> = rules
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, r)| (Some(i), r))
        .collect();
    let prefix = format!("{ext} 默认用 ");
    let name = format!("{prefix}{label} 打开");
    if let Some((_, fallback)) = next.get_mut(at) {
        if fallback.action == RuleAction::BlockWarn {
            bail!("规则「{}」要求确认来源，不能改为默认直开", fallback.name);
        }
        if fallback.action == RuleAction::Open {
            if fallback.target.as_deref() == Some(reference) {
                return Ok(next);
            }
            if fallback.ext.len() == 1
                && fallback.name.starts_with(&prefix)
                && fallback.name.ends_with(" 打开")
            {
                fallback.name = name;
                fallback.target = Some(reference.into());
                return Ok(next);
            }
        }
    }
    next.insert(
        at,
        (
            None,
            RoutingRule {
                name,
                enabled: true,
                when_profile: vec![],
                ext: vec![ext.into()],
                dir_paths: vec![],
                dir_recursive: true,
                has_ancestor: vec![],
                when_process_running: None,
                zone_id_min: None,
                min_size: None,
                file_count: None,
                mime_prefix: None,
                action: RuleAction::Open,
                target: Some(reference.into()),
                candidates: vec![],
            },
        ),
    );
    Ok(next)
}

fn remembered_url_rules(
    cfg: &PylaiosConfig,
    raw: &str,
    reference: &str,
    label: &str,
) -> Result<Vec<(Option<usize>, UrlRule)>> {
    let host = pylaios_router::web_host(raw).context("无法识别网址")?;
    let (trace, _) = trace_url_rules(cfg, raw)?;
    let at = trace.hit.unwrap_or(cfg.url_rules.len());
    let mut next: Vec<_> = cfg
        .url_rules
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, r)| (Some(i), r))
        .collect();
    let name = format!("{host} 用 {label}");
    let mut strip_query_params = vec![];
    if let Some((_, fallback)) = next.get_mut(at) {
        if fallback.action == RuleAction::BlockWarn {
            bail!("规则「{}」要求确认来源，不能改为默认直开", fallback.name);
        }
        strip_query_params.clone_from(&fallback.strip_query_params);
        if fallback.action == RuleAction::Open {
            if fallback.target.as_deref() == Some(reference) {
                return Ok(next);
            }
            if fallback.host_glob == [host.as_str()]
                && fallback.name.starts_with(&format!("{host} 用 "))
            {
                fallback.name = name;
                fallback.target = Some(reference.into());
                return Ok(next);
            }
        }
    }
    next.insert(
        at,
        (
            None,
            UrlRule {
                name,
                enabled: true,
                host_glob: vec![host],
                strip_query_params,
                action: RuleAction::Open,
                target: Some(reference.into()),
                candidates: vec![],
            },
        ),
    );
    Ok(next)
}

struct Session {
    exe: PathBuf,
    paths: StoragePaths,
    picker: Option<Picker>,
    update: Option<pylaios_win_bridge::UpdateInfo>,
}

fn arg<T: DeserializeOwned>(args: &Value, key: &str) -> Result<T> {
    serde_json::from_value(args.get(key).cloned().unwrap_or_default())
        .with_context(|| format!("无效的参数：{key}"))
}

fn required_text<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key]
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| anyhow!("缺少参数：{key}"))
}

impl Session {
    fn new(exe: &Path, paths: &StoragePaths, picker: Option<Picker>) -> Self {
        Self {
            exe: exe.to_owned(),
            paths: paths.clone(),
            picker,
            update: None,
        }
    }

    fn config(&self) -> Result<PylaiosConfig> {
        Ok(load_or_create_config(&self.paths.config_file)?)
    }
    fn store(&self) -> Result<StateStore> {
        Ok(StateStore::open(&self.paths.state_db)?)
    }

    fn library(&self, store: &StateStore) -> Result<Vec<AppEntry>> {
        let mut apps = store.list_apps(self.picker.is_none())?;
        apps.sort_by_cached_key(|a| (a.name.to_lowercase(), a.id.clone()));
        Ok(apps)
    }
    fn history(&self, store: &StateStore) -> Result<Vec<Value>> {
        Ok(store.list_recent_history(10_000)?.into_iter().map(|h| json!({
            "id":h.id, "ext":if h.ext == "url" && h.dir_hash.is_empty() { "http://" } else { &h.ext }, "dir_hash":h.dir_hash,
            "app_or_profile_id":h.app_or_profile_id, "timestamp":h.timestamp
        })).collect())
    }
    fn integration(&self, store: &StateStore) -> Result<Value> {
        let trusted: Vec<_> = store
            .list_trusted_dir_configs()?
            .into_iter()
            .map(|d| {
                let valid = read_dir_config_in(&d.dir_path)
                    .ok()
                    .flatten()
                    .is_some_and(|f| f.sha256_hex == d.config_sha256);
                json!({ "path": d.dir_path, "sha256": d.config_sha256, "valid":valid })
            })
            .collect();
        let (open_with, error) = match pylaios_win_bridge::is_com_openwith_enabled() {
            Ok(enabled) => (enabled, None),
            Err(e) => (false, Some(e.to_string())),
        };
        Ok(json!({ "open_with": open_with, "open_with_error": error,
            "context_menu": menu::is_classic_menu_installed(&self.exe), "trusted_dirs":trusted }))
    }

    fn picker_data(
        &self,
        p: &Picker,
        cfg: &PylaiosConfig,
        store: &StateStore,
        apps: &mut Vec<AppEntry>,
    ) -> Result<Value> {
        let ext = p.ext().to_ascii_lowercase();
        let filter = p.narrow_snapshot(cfg, apps);
        let mut lead: Vec<_> = expand_candidates(cfg, apps, &p.options.pin_candidates)
            .into_iter()
            .map(|(_, id)| id)
            .collect();
        let mut scores: HashMap<&str, f64> = HashMap::new();
        if filter.is_none()
            && let Some(first) = p.files.first()
        {
            if !cfg.general.incognito {
                let hist_ext = if p.is_web() { "url" } else { &ext };
                let dir = if p.is_web() {
                    String::new()
                } else {
                    routing::compute_dir_hash(first)
                };
                let history = store.query_ext_frecency(hist_ext, &dir, now_unix_secs())?;
                // Common recent targets are stable IDs. Preserve the resolver for
                // profiles, old IDs and aliases; avoid repeated full library scans.
                let ids: HashMap<_, _> = if history.len() > 4 {
                    apps.iter().map(|a| (a.id.as_str(), a)).collect()
                } else {
                    HashMap::new()
                };
                for (key, score) in history {
                    let app = ids.get(key.as_str()).copied().or_else(|| {
                        routing::resolve_target(cfg, apps, &key)
                            .ok()
                            .map(|(a, _, _)| a)
                    });
                    if let Some(a) = app {
                        *scores.entry(&a.id).or_default() += score * 10.;
                    }
                }
            }
            let windows = if p.is_web() || ext == "folder" {
                Default::default()
            } else {
                pylaios_win_bridge::query_windows_ext_recommendations(&ext)
            };
            let expected = if p.is_web() {
                Some(category::BROWSER)
            } else {
                category::expected_category(&ext)
            };
            for a in apps.iter() {
                if (!windows.recommended_exe_paths.is_empty()
                    && a.exec_path
                        .to_str()
                        .map(pylaios_win_bridge::normalize_windows_path_str)
                        .is_some_and(|p| windows.recommended_exe_paths.contains(&p)))
                    || (!windows.recommended_ui_names.is_empty()
                        && windows
                            .recommended_ui_names
                            .contains(&a.name.to_lowercase()))
                {
                    *scores.entry(&a.id).or_default() += 50.;
                }
                if expected.is_some_and(|c| category::contains(c, &a.category)) {
                    *scores.entry(&a.id).or_default() += 1.;
                }
            }
            let mut ranked: Vec<_> = scores.into_iter().collect();
            ranked.sort_by(|(ai, a), (bi, b)| b.total_cmp(a).then_with(|| ai.cmp(bi)));
            for (id, _) in ranked.into_iter().take(6) {
                if !lead.iter().any(|pinned| pinned == id) {
                    lead.push(id.to_owned());
                }
            }
        }
        let (size, preview) =
            if cfg.general.enable_quick_preview && !p.is_web() && !p.files.is_empty() {
                let peek = build_file_peek(&p.files);
                let size = if ext == "folder" {
                    None
                } else {
                    peek.size_bytes
                };
                let preview: Vec<_> = peek.preview_text.lines().collect();
                (
                    size,
                    (!preview.is_empty())
                        .then(|| preview.into_iter().map(str::to_owned).collect::<Vec<_>>()),
                )
            } else {
                (None, None)
            };
        Ok(
            json!({"paths": p.files, "ext": ext, "size": size, "preview": preview,
            "banner":p.options.rule_banner, "filter":filter, "lead":lead,
            "elevate":p.options.elevate, "blocked":p.blocked(),
            "zone_id":null, "ancestors":[], "processes":[] }),
        )
    }

    fn load(&self, ctx: &Context) -> Result<Value> {
        let mut cfg = self.config()?;
        let store = self.store()?;
        let mut apps = self.library(&store)?;
        if self.picker.is_some() {
            // Preserve the developer overrides without writing them into config.toml.
            match std::env::var("PYLAIOS_TEST_THEME")
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "dark" => cfg.general.theme = ThemeMode::Dark,
                "light" => cfg.general.theme = ThemeMode::Light,
                "system" => cfg.general.theme = ThemeMode::System,
                _ => {}
            }
            match std::env::var("PYLAIOS_TEST_LAYOUT")
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "list" => cfg.general.picker_layout = PickerLayout::List,
                "grid" => cfg.general.picker_layout = PickerLayout::Grid,
                "pie" => cfg.general.picker_layout = PickerLayout::Pie,
                _ => {}
            }
        }
        // History can contain 10,000 rows. Fetch it only on the history page,
        // not during startup, icon refreshes or edits to unrelated app metadata.
        let (picker, integration) = if let Some(p) = &self.picker {
            (self.picker_data(p, &cfg, &store, &mut apps)?, Value::Null)
        } else {
            cfg.general.autostart = pylaios_win_bridge::is_autostart_enabled(&self.exe);
            (Value::Null, self.integration(&store)?)
        };
        if self.picker.is_some() {
            // Only the console edits rules and environment overrides. Launch always
            // reads the full, current profile directly from config.toml.
            cfg.rules.clear();
            cfg.url_rules.clear();
            for profile in cfg.profiles.values_mut() {
                profile.env.clear();
            }
        }
        let snapshot = json!({ "version": VERSION, "config": cfg, "history":[],
            "integration":integration, "picker":picker });
        ctx.apps(&self.paths.state_db, apps);
        Ok(snapshot)
    }

    fn general(&self, patch: GeneralPatch) -> Result<Value> {
        if self.picker.is_some()
            && (patch.hotkey.is_some()
                || patch.autostart.is_some()
                || patch.active_profile.is_some()
                || patch.memory_mode.is_some()
                || patch.window_position.is_some()
                || patch.enable_quick_preview.is_some()
                || patch.auto_check_updates.is_some()
                || patch.auto_update.is_some()
                || patch.incognito.is_some()
                || patch.history_days.is_some())
        {
            bail!("请在管理后台修改此设置")
        }
        let path = &self.paths.config_file;
        if let Some(hk) = &patch.hotkey {
            pylaios_core::validate_hotkey(hk).map_err(|e| anyhow!(e))?;
        }
        if patch
            .active_profile
            .as_deref()
            .is_some_and(|s| s.trim().is_empty())
        {
            bail!("场景名不能为空")
        }
        if patch.history_days.is_some_and(|d| d > 3650) {
            bail!("记录保留天数需在 0～3650 之间")
        }
        let prev = if let Some(enable) = patch.autostart {
            let prev = pylaios_win_bridge::capture_autostart_snapshot()?;
            pylaios_win_bridge::set_autostart_enabled(&self.exe, enable)?;
            Some(prev)
        } else {
            None
        };
        let result = patch_general_settings_ext(
            path,
            &GeneralSettingsPatch {
                theme: patch.theme,
                motion: patch.motion,
                picker_layout: patch.picker_layout,
                window_position: patch.window_position,
                memory_mode: patch.memory_mode,
                active_profile: patch.active_profile.as_deref().map(str::trim),
                hotkey: patch.hotkey.as_deref().map(str::trim),
                enable_quick_preview: patch.enable_quick_preview,
                autostart: patch.autostart,
                auto_check_updates: patch.auto_check_updates,
                auto_update: patch.auto_update,
                incognito: patch.incognito,
                history_days: patch.history_days,
            },
        );
        if let Err(e) = result {
            if let Some(prev) = prev {
                pylaios_win_bridge::restore_autostart_snapshot(&prev)
                    .with_context(|| format!("{e}；恢复开机自启失败"))?;
            }
            return Err(e.into());
        }
        let mut general = self.config()?.general;
        if self.picker.is_none() {
            general.autostart = pylaios_win_bridge::is_autostart_enabled(&self.exe);
        }
        Ok(json!(general))
    }

    fn launch(&self, args: &Value) -> Result<Value> {
        let requested = required_text(args, "ref")?;
        let cfg = self.config()?;
        let mut store = self.store()?;
        // A filter can contain categories and ambiguous names. Recheck it against
        // the full, current visible library, never just the requested app.
        let apps = if self.picker.as_ref().is_some_and(Picker::narrowed) {
            self.library(&store)?
        } else {
            routing::launch_candidates(&store, &cfg, requested, self.picker.is_none())?
        };
        let (app, profile, reference) = routing::resolve_target(&cfg, &apps, requested)?;
        let (files, elevate) = if let Some(p) = &self.picker {
            p.require_ack(args)?;
            if p.filter(&cfg, &apps)
                .is_some_and(|f| !f.iter().any(|(_, id)| id == &reference))
            {
                bail!("此应用不在规则允许的候选范围内")
            }
            (
                p.files.as_slice(),
                p.options.elevate || args["elevate"] == true,
            )
        } else {
            (&[][..], args["elevate"] == true)
        };
        execute_plans(&build_launch_plans(app, profile, files, elevate)?)?;
        let mut warning = None;
        if !files.is_empty()
            && !cfg.general.incognito
            && let Err(e) = routing::record_open_history(
                &mut store,
                files,
                &reference,
                cfg.general.history_days,
            )
        {
            warning = Some(format!("已打开，但写入记录失败：{e}"));
        }
        if let Some(p) = &self.picker
            && args["remember"] == true
            && !p.blocked()
            && let Err(e) = self.remember(p, &reference, &app.name)
        {
            let message = format!("已打开，但保存打开规则失败：{e}");
            warning = Some(warning.map_or(message.clone(), |previous| previous + "；" + &message));
        }
        Ok(json!({ "warning":warning }))
    }

    fn remember(&self, p: &Picker, reference: &str, label: &str) -> Result<()> {
        if p.files.is_empty() {
            bail!("没有可记住的目标")
        }
        let path = &self.paths.config_file;
        let cfg = self.config()?;
        if p.is_web() {
            let raw = p.files[0].to_str().context("无法识别网址")?;
            let next = remembered_url_rules(&cfg, raw, reference, label)?;
            replace_url_rules(path, &cfg.url_rules, next)?;
        } else {
            let ext = p.ext().to_ascii_lowercase();
            let next = remembered_file_rules(&cfg.rules, &ext, reference, label)?;
            replace_file_rules(path, &cfg.rules, next)?;
            sync_rule_ext_takeover(&self.exe, &self.config()?.rules);
        }
        Ok(())
    }

    fn edit_app(&self, args: &Value) -> Result<String> {
        let id: Option<String> = arg(args, "id")?;
        let edit: AppEdit = arg(args, "app")?;
        let mut store = self.store()?;
        let apps = store.list_apps(true)?;
        let existing = id
            .as_deref()
            .map(|id| {
                apps.iter()
                    .find(|a| a.id == id)
                    .cloned()
                    .context("应用已不存在")
            })
            .transpose()?;
        let exec_path = PathBuf::from(edit.exec_path.to_string_lossy().trim().trim_matches('"'));
        // Existing packaged apps may have a shell alias rather than an accessible executable.
        if !exec_path.is_file()
            && !existing
                .as_ref()
                .is_some_and(|a| a.aumid.is_some() && a.exec_path == exec_path)
        {
            bail!("找不到程序：{}", exec_path.display());
        }
        if let Some(cwd) = &edit.working_dir
            && !expand_env_vars(cwd).is_dir()
        {
            bail!("工作目录不存在：{}", cwd.display());
        }
        let name = if edit.name.trim().is_empty() {
            exec_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("未命名应用")
                .to_owned()
        } else {
            edit.name.trim().to_owned()
        };
        let (pinyin_full, pinyin_abbr) = build_pinyin_keys(&name);
        let key = compute_app_id(&exec_path, &edit.default_args);
        if let Some(clash) = apps
            .iter()
            .find(|a| a.id == key && Some(&a.id) != id.as_ref())
        {
            bail!("程序路径与默认参数和「{}」重复", clash.name);
        }
        let category =
            category::parse_category(&edit.category).context("分类应为主分类或主分类/子分支")?;
        if !category::BUILTINS.contains(&category.as_str())
            && !self.config()?.custom_categories.contains(&category)
        {
            pylaios_core::change_category(
                &self.paths.config_file,
                &CategoryChange::Add(category.clone()),
            )?;
        }
        let unchanged_path = existing.as_ref().is_some_and(|a| a.exec_path == exec_path);
        // The scanner owns executable metadata. Explicit overrides become manual
        // entries so that a rescan cannot overwrite them or prune their new ID.
        let source = existing
            .as_ref()
            .filter(|a| a.id == key && a.name == name && a.working_dir == edit.working_dir)
            .map_or(AppSourceKind::Manual, |a| a.source);
        let app = AppEntry {
            id: key.clone(),
            name,
            pinyin_full,
            pinyin_abbr,
            exec_path,
            aumid: existing
                .as_ref()
                .filter(|_| unchanged_path)
                .and_then(|a| a.aumid.clone()),
            source,
            default_args: edit.default_args,
            working_dir: edit.working_dir,
            icon_location: existing
                .as_ref()
                .filter(|_| unchanged_path)
                .and_then(|a| a.icon_location.clone()),
            aliases: edit.aliases,
            hidden: existing.as_ref().is_some_and(|a| a.hidden),
            category,
            category_manual: true,
            updated_at: now_unix_secs(),
        };
        if let Some(old) = &id {
            store.rekey_app(&self.paths.config_file, old, &key, &app)?;
        } else {
            store.upsert_apps(std::slice::from_ref(&app))?;
        }
        Ok(key)
    }
}

impl Desktop for Session {
    fn invoke(&mut self, method: &str, args: Value, ctx: &Context) -> Result<Value> {
        match method {
            "load" => return self.load(ctx),
            "general" => return self.general(serde_json::from_value(args)?),
            "launch" => return self.launch(&args),
            "systemDefault" if self.picker.is_some() => {
                let p = self.picker.as_ref().unwrap();
                p.require_ack(&args)?;
                if p.files.is_empty() {
                    bail!("没有选中目标")
                }
                let elevate = p.options.elevate || args["elevate"] == true;
                if routing::try_open_with_system_default(&p.files, p.is_web(), elevate)?.is_none() {
                    if p.files.len() == 1 && !p.is_web() && !elevate {
                        pylaios_win_bridge::launch_native_openwith(&p.files[0])?;
                    } else {
                        bail!("这些目标没有可用的系统默认应用")
                    }
                }
                return Ok(Value::Null);
            }
            _ => {}
        }
        if self.picker.is_some() {
            bail!("此操作仅可在管理后台使用")
        }
        let path = &self.paths.config_file;
        match method {
            "traceRoute" => {
                // The returned indices must refer to the rows the user can see, even
                // when a second window has since changed the file on disk.
                let cfg: PylaiosConfig = arg(&args, "config")?;
                trace_route(&cfg, &self.library(&self.store()?)?, &args)
            }
            "modifiers" => {
                let cfg = self.config()?;
                let mut next: ModifierConfig = cfg.modifiers;
                if let Some(v) = args["force_picker"].as_str() {
                    next.force_picker = v.to_owned();
                }
                if let Some(v) = args["elevate_uac"].as_str() {
                    next.elevate_uac = v.to_owned();
                }
                save_modifiers_config(path, &next)?;
                Ok(json!(self.config()?.modifiers))
            }
            "discovery" => {
                let mut next = serde_json::to_value(self.config()?.discovery)?;
                for (k, v) in args.as_object().context("无效的扫描设置")? {
                    next[k] = v.clone();
                }
                let next: DiscoveryConfig = serde_json::from_value(next)?;
                pylaios_discovery::scanner::validate_ignore_patterns(&next.ignore_patterns)
                    .map_err(|e| anyhow!(e.to_string()))?;
                save_discovery_config(path, &next)?;
                Ok(json!(self.config()?.discovery))
            }
            "rules" => {
                let edits: RuleList<RoutingRule> = serde_json::from_value(args)?;
                replace_file_rules(path, &edits.expected, edits.next)?;
                let rules = self.config()?.rules;
                sync_rule_ext_takeover(&self.exe, &rules);
                Ok(json!(rules))
            }
            "urlRules" => {
                let edits: RuleList<UrlRule> = serde_json::from_value(args)?;
                replace_url_rules(path, &edits.expected, edits.next)?;
                Ok(json!(self.config()?.url_rules))
            }
            "rescan" => {
                let cfg = self.config()?;
                let result = discover_all(&cfg.discovery)?;
                let mut store = self.store()?;
                store.reconcile_scan(&result, &cfg)?;
                if cfg.general.history_days > 0 {
                    store.prune_history(cfg.general.history_days, now_unix_secs())?;
                }
                let apps = self.library(&store)?;
                let issues: Vec<_> = result
                    .failed_sources
                    .iter()
                    .map(|(k, e)| format!("{}：{e}", k.display_label()))
                    .chain(
                        result
                            .partial_sources
                            .iter()
                            .map(|k| format!("{}：部分条目无法读取", k.display_label())),
                    )
                    .collect();
                let snapshot = json!({ "issues":issues });
                ctx.apps(&self.paths.state_db, apps);
                Ok(snapshot)
            }
            "upsertApp" => {
                let id = self.edit_app(&args)?;
                Ok(json!({"id":id,"state":self.load(ctx)?}))
            }
            "removeApp" => {
                let id = required_text(&args, "id")?;
                let store = self.store()?;
                let app = store
                    .list_apps(true)?
                    .into_iter()
                    .find(|a| a.id == id)
                    .context("应用已不存在")?;
                if app.source != AppSourceKind::Manual {
                    bail!("扫描到的应用只能隐藏")
                }
                for (key, p) in self.config()?.profiles {
                    if app.matches_id(p.app_id.trim()) {
                        delete_launch_profile(path, &key)?;
                    }
                }
                store.delete_app(id)?;
                self.load(ctx)
            }
            "hidden" => {
                self.store()?
                    .set_app_hidden(required_text(&args, "id")?, arg(&args, "hidden")?)?;
                self.load(ctx)
            }
            "profile" => {
                let key = required_text(&args, "key")?;
                if let Some(p) = arg::<Option<LaunchProfile>>(&args, "profile")? {
                    if !self
                        .store()?
                        .list_apps(true)?
                        .iter()
                        .any(|a| a.id == p.app_id)
                    {
                        bail!("启动方案对应的应用已不存在")
                    }
                    if let Some(dir) = &p.cwd
                        && !dir.contains('{')
                        && !expand_env_vars(Path::new(dir)).is_dir()
                    {
                        bail!("工作目录不存在：{dir}")
                    }
                    if p.elevate && !p.env.is_empty() {
                        bail!("管理员启动不支持自定义环境变量")
                    }
                    save_launch_profile(path, key, &p)?;
                } else {
                    delete_launch_profile(path, key)?;
                }
                Ok(json!(self.config()?.profiles))
            }
            "category" => {
                let from = required_text(&args, "from")?.to_owned();
                let change = if args["add"] == true {
                    CategoryChange::Add(from)
                } else if let Some(to) = args["to"].as_str() {
                    CategoryChange::Rename {
                        from,
                        to: to.to_owned(),
                    }
                } else {
                    CategoryChange::Delete(from)
                };
                self.store()?.change_category(path, &change)?;
                self.load(ctx)
            }
            "integration" => {
                if let Some(v) = args["open_with"].as_bool() {
                    if v {
                        pylaios_win_bridge::enable_com_openwith_takeover(&self.exe)?;
                    } else {
                        pylaios_win_bridge::disable_com_openwith_takeover()?;
                    }
                }
                if let Some(v) = args["context_menu"].as_bool() {
                    if v {
                        menu::register_classic_menu(&self.exe)?;
                    } else {
                        menu::unregister_classic_menu()?;
                    }
                }
                self.integration(&self.store()?)
            }
            "trust" => {
                let dir = arg::<PathBuf>(&args, "path")?;
                let store = self.store()?;
                if args["revoke"] == true {
                    store.revoke_dir_config(&dir)?;
                } else {
                    let discovered =
                        read_dir_config_in(&dir)?.context("所选目录中没有 .openwith.toml")?;
                    parse_trusted_dir_config(&discovered.raw_bytes)
                        .context("配置格式无效，不能加入信任列表")?;
                    store.trust_dir_config(
                        &discovered.dir_path,
                        &discovered.sha256_hex,
                        now_unix_secs(),
                    )?;
                }
                self.integration(&store)
            }
            "history" => Ok(Value::Array(self.history(&self.store()?)?)),
            "prune" => {
                let days = self.config()?.general.history_days;
                let store = self.store()?;
                let count = if days == 0 {
                    0
                } else {
                    store.prune_history(days, now_unix_secs())?
                };
                Ok(json!({"count":count,"history":self.history(&store)?}))
            }
            "openDefaultApps" => {
                pylaios_win_bridge::open_windows_default_apps_settings()?;
                Ok(Value::Null)
            }
            "openSetup" => {
                Command::new(&self.exe).arg("setup").spawn()?;
                Ok(Value::Null)
            }
            "openPicker" => {
                let opts = PickerLaunchOptions::default();
                if !routing::try_show_via_picker_host(&[], &opts) {
                    routing::spawn_picker_process(&self.exe, &[], &opts)?;
                }
                Ok(Value::Null)
            }
            "checkUpdate" => {
                self.update = None;
                let info = pylaios_win_bridge::check_latest_release(VERSION, !self.paths.portable)?;
                if !info.has_update {
                    return Ok(Value::Null);
                }
                let result = json!({"version":info.latest_version,"notes":info.notes.lines().map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>()});
                self.update = Some(info);
                Ok(result)
            }
            "installUpdate" => {
                let info = self.update.as_ref().context("请先检查更新")?;
                let res = pylaios_win_bridge::download_and_apply_update(
                    info,
                    &self.exe,
                    self.paths.portable,
                )?;
                if res.should_exit_app {
                    ctx.exit();
                }
                Ok(json!(res.message))
            }
            _ => bail!("不支持的操作：{method}"),
        }
    }
}

pub fn run_console(exe: &Path, paths: &StoragePaths) -> Result<()> {
    let Some(_guard) = pylaios_win_bridge::acquire_single_instance(
        "Local\\Pylaios.Console.SingleInstance",
        "Pylaios",
    ) else {
        return Ok(());
    };
    run_window(
        View::Console,
        Box::new(Session::new(exe, paths, None)),
        None,
    )
}

pub fn run_picker(
    exe: &Path,
    paths: &StoragePaths,
    files: &[PathBuf],
    options: PickerLaunchOptions,
) -> Result<()> {
    let Some(_guard) = pylaios_win_bridge::acquire_single_instance(
        "Local\\Pylaios.Picker.SingleInstance",
        "Pylaios — 选择打开方式",
    ) else {
        return Ok(());
    };
    run_window(
        View::Picker,
        Box::new(Session::new(
            exe,
            paths,
            Some(Picker {
                files: files.to_vec(),
                options,
            }),
        )),
        None,
    )
}

pub fn run_picker_host(exe: &Path, paths: &StoragePaths) -> Result<()> {
    let name = picker_host_pipe_name()?;
    let mut server = match PipeServer::bind(&name) {
        Ok(server) => server,
        Err(IpcError::AlreadyRunning) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = stop.clone();
    let bg_exe = exe.to_owned();
    let bg_paths = paths.clone();
    thread::spawn(move || {
        let _ = server.serve_until_stopped(stop_bg, |req| {
            let event = match req {
                IpcRequest::Ping => {
                    return IpcResponse::Pong {
                        pid: std::process::id(),
                        version: VERSION.to_owned(),
                    };
                }
                IpcRequest::ShowPicker {
                    files,
                    elevate,
                    rule_banner,
                    filter_candidates,
                    pin_candidates,
                } => HostEvent::Show(Box::new(Session::new(
                    &bg_exe,
                    &bg_paths,
                    Some(Picker {
                        files: files.into_iter().map(PathBuf::from).collect(),
                        options: PickerLaunchOptions {
                            elevate,
                            rule_banner,
                            filter_candidates,
                            pin_candidates,
                        },
                    }),
                ))),
                IpcRequest::Shutdown => HostEvent::Shutdown,
                _ => {
                    return IpcResponse::Error {
                        message: "选择器宿主不支持此请求".into(),
                    };
                }
            };
            if tx.send(event).is_ok() {
                IpcResponse::Accepted {
                    message: "已通知选择器宿主".into(),
                }
            } else {
                IpcResponse::Error {
                    message: "选择器宿主已关闭".into(),
                }
            }
        });
    });
    let idle = Picker {
        files: vec![],
        options: PickerLaunchOptions::default(),
    };
    let result = run_window(
        View::Picker,
        Box::new(Session::new(exe, paths, Some(idle))),
        Some(rx),
    );
    stop.store(true, Ordering::Release);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_uses_visible_rules_and_supplied_processes() {
        let mut args = json!({
            "kind": "file",
            "config": {
                "general": { "active_profile": "dev" }, "profiles": {}, "url_rules": [],
                "rules": [
                    {"uid":"a", "name":"文本", "ext":["txt"], "action":"open", "target":"app:a"},
                    {"uid":"b", "name":"项目", "ext":[""], "when_profile":["dev"], "when_process_running":"Code.exe", "action":"open", "target":"app:b"}
                ]
            },
            "subject": { "paths":["README"], "processes":[], "ancestors":[] }
        });
        let cfg: PylaiosConfig = arg(&args, "config").unwrap();
        assert_eq!(trace_route(&cfg, &[], &args).unwrap()["hit"], -1);
        args["subject"]["processes"] = json!(["code.EXE"]);
        assert_eq!(trace_route(&cfg, &[], &args).unwrap()["hit"], 1);
    }

    #[test]
    fn remember_keeps_conditional_rules_and_supersedes_unconditional_fallback_once() {
        let rule = remembered_file_rules(&[], "txt", "app:a", "A")
            .unwrap()
            .remove(0)
            .1;
        let mut fallback = rule.clone();
        fallback.name = "文本和日志".into();
        fallback.ext = vec![".TXT".into(), "log".into()];
        fallback.action = RuleAction::FilterPicker;
        fallback.target = None;
        fallback.candidates = vec!["app:a".into(), "app:b".into()];
        let mut guarded = rule;
        guarded.zone_id_min = Some(3);
        guarded.action = RuleAction::BlockWarn;
        let current = vec![guarded.clone(), fallback.clone()];
        let updated = remembered_file_rules(&current, "txt", "app:b", "B").unwrap();
        assert_eq!(updated[0], (Some(0), guarded.clone()));
        assert_eq!(updated[1].1.target.as_deref(), Some("app:b"));
        assert_eq!(updated[2], (Some(1), fallback));
        let saved: Vec<_> = updated.into_iter().map(|(_, rule)| rule).collect();
        let again = remembered_file_rules(&saved, "txt", "profile:c", "C").unwrap();
        assert_eq!(again.len(), 3);
        assert_eq!(again[1].0, Some(1));
        assert_eq!(again[1].1.target.as_deref(), Some("profile:c"));
        guarded.zone_id_min = None;
        assert!(remembered_file_rules(&[guarded], "txt", "app:b", "B").is_err());
    }

    #[test]
    fn remember_host_keeps_query_cleanup_and_never_bypasses_a_warning() {
        let mut cfg = PylaiosConfig::default();
        let raw = "https://www.example.org/x?utm_src=1&k=2";
        cfg.url_rules.push(UrlRule {
            name: "站点".into(),
            enabled: true,
            host_glob: vec!["*.example.org".into()],
            strip_query_params: vec!["utm_*".into()],
            action: RuleAction::BlockWarn,
            target: None,
            candidates: vec![],
        });
        assert!(remembered_url_rules(&cfg, raw, "app:a", "A").is_err());
        cfg.url_rules[0].action = RuleAction::PinPicker;
        cfg.url_rules[0].candidates.push("app:a".into());
        for name in ["A", "B"] {
            cfg.url_rules = remembered_url_rules(&cfg, raw, name, name)
                .unwrap()
                .into_iter()
                .map(|(_, rule)| rule)
                .collect();
            assert_eq!(cfg.url_rules.len(), 2);
            assert_eq!(cfg.url_rules[0].target.as_deref(), Some(name));
            assert_eq!(cfg.url_rules[0].host_glob, ["www.example.org"]);
            assert_eq!(
                trace_url_rules(&cfg, raw).unwrap().1,
                "https://www.example.org/x?k=2"
            );
        }
    }

    #[test]
    fn app_edits_survive_rescan_and_move_legacy_references() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!(
            "pylaios_edit_{}_{}",
            std::process::id(),
            now_unix_secs()
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(".portable"), "").unwrap();
        let paths = StoragePaths::resolve(&dir).unwrap();
        paths.ensure_dirs().unwrap();
        let exe = dir.join("sample.exe");
        fs::write(&exe, "").unwrap();
        let session = Session::new(&exe, &paths, None);
        let mut input = json!({"app":{"exec_path":exe,"default_args":[],"working_dir":null,"aliases":[],"name":"Original","category":"其他"}});
        let id = session.edit_app(&input).unwrap();
        input["id"] = json!(id);
        let mut store = session.store().unwrap();
        let mut scanned = store.list_apps(true).unwrap().remove(0);
        scanned.source = AppSourceKind::Registry;
        scanned.category_manual = false;
        store.delete_app(&id).unwrap();
        store.upsert_apps(std::slice::from_ref(&scanned)).unwrap();
        input["app"]["name"] = json!("Edited");
        input["app"]["working_dir"] = json!(dir);
        session.edit_app(&input).unwrap();
        store
            .reconcile_apps(&[scanned], &[AppSourceKind::Registry])
            .unwrap();
        let kept = store.list_apps(true).unwrap().remove(0);
        assert_eq!(kept.name, "Edited");
        assert_eq!(kept.working_dir.as_ref(), Some(&dir));
        fs::write(&paths.config_file, format!("[profiles.dev]\nlabel='Dev'\napp_id='app:{id}'\n[[rules]]\nname='text'\naction='open'\ntarget='app:{id}' # note\n[[url_rules]]\nname='web'\nhost_glob=['example.org']\naction='filter_picker'\ncandidates=['app:{id}','{id}']")).unwrap();
        store
            .record_open("txt", "dir", &format!("app:{id}"), 1)
            .unwrap();
        input["app"]["default_args"] = json!(["--edit"]);
        let new_id = session.edit_app(&input).unwrap();
        assert_ne!(id, new_id);
        store
            .reconcile_apps(&[], &[AppSourceKind::Registry])
            .unwrap();
        assert_eq!(store.list_apps(true).unwrap()[0].id, new_id);
        assert_eq!(
            store.list_recent_history(1).unwrap()[0].app_or_profile_id,
            new_id
        );
        let cfg = session.config().unwrap();
        assert_eq!(cfg.profiles["dev"].app_id, new_id);
        assert_eq!(cfg.rules[0].target.as_ref(), Some(&new_id));
        assert_eq!(
            cfg.url_rules[0].candidates,
            [&new_id, &new_id].map(String::as_str)
        );
        assert!(
            fs::read_to_string(&paths.config_file)
                .unwrap()
                .contains("# note")
        );
        drop(store);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn filter_keeps_an_empty_candidate_set_distinct_from_no_filter() {
        let mut picker = Picker {
            files: vec![],
            options: Default::default(),
        };
        let cfg = PylaiosConfig::default();
        assert_eq!(picker.filter(&cfg, &[]), None);
        picker.options.rule_banner = Some("已按规则「只选编辑器」筛选推荐应用".into());
        assert_eq!(picker.filter(&cfg, &[]), Some(vec![]));
        picker.options.filter_candidates = vec!["app:missing".into()];
        assert_eq!(picker.filter(&cfg, &[]), Some(vec![]));
    }

    #[test]
    fn profile_filter_only_transfers_the_allowed_backing_app() {
        let app = |id: &str| -> AppEntry {
            serde_json::from_value(json!({
                "id":id,"name":id,"exec_path":"tool.exe","source":"manual","hidden":false,
                "pinyin_full":"", "pinyin_abbr":"", "default_args":[], "aliases":["shared"],"updated_at":0,
            })).unwrap()
        };
        let mut cfg = PylaiosConfig::default();
        for (key, id) in [("ok", "app:b"), ("ambiguous", "shared")] {
            cfg.profiles.insert(
                key.into(),
                serde_json::from_value(json!({"app_id":id,"label":"Test"})).unwrap(),
            );
        }
        let mut apps = vec![app("app:a"), app("app:b")];
        let picker = Picker {
            files: vec![],
            options: PickerLaunchOptions {
                filter_candidates: vec!["profile:ok".into(), "profile:ambiguous".into()],
                ..Default::default()
            },
        };
        let ids = picker.narrow_snapshot(&cfg, &mut apps).unwrap();
        assert_eq!(ids, ["profile:ok"]);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].id, "app:b");
    }

    #[test]
    fn warning_requires_confirmation_even_without_a_candidate_filter() {
        let picker = Picker {
            files: vec![],
            options: PickerLaunchOptions {
                rule_banner: Some("安全提示：未知来源".into()),
                ..Default::default()
            },
        };
        assert!(picker.require_ack(&Value::Null).is_err());
        assert!(picker.require_ack(&json!({"confirmed": "true"})).is_err());
        assert!(picker.require_ack(&json!({"confirmed": true})).is_ok());
    }
}
