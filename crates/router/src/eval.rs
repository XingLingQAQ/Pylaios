use crate::context::RequestContext;
use pylaios_core::{PylaiosConfig, RoutingRule, RuleAction};
use std::path::Path;
use thiserror::Error;

pub use pylaios_core::parse_size_threshold;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RouterError {
    #[error("网址格式无效")]
    InvalidUrl,
    #[error("规则「{rule_name}」没有有效候选")]
    EmptyCandidates { rule_name: String },
    #[error("目标文件列表不能为空")]
    EmptyTargets,
    #[error("规则「{rule_name}」的动作是静默直开，但未配置有效的 target")]
    MissingTargetForOpenRule { rule_name: String },
    #[error("规则「{rule_name}」需要评估条件 `{condition}`，但上下文采集失败: {detail}")]
    EnrichmentUnavailable {
        rule_name: String,
        condition: &'static str,
        detail: String,
    },
    #[error("规则「{rule_name}」在检查祖先标记时发生文件系统错误: {detail}")]
    AncestorCheckFailed { rule_name: String, detail: String },
    #[error("读取目录级配置 `{path}` 失败: {detail}")]
    DirConfigIo { path: String, detail: String },
    #[error("目录级配置无效: {0}")]
    DirConfigInvalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteDecision {
    SilentOpen {
        rule_name: String,
        target: String,
    },
    FilterPicker {
        rule_name: String,
        candidates: Vec<String>,
    },
    PinPicker {
        rule_name: String,
        candidates: Vec<String>,
        forced_by_shift: bool,
    },
    BlockWarn {
        rule_name: String,
        target: Option<String>,
        candidates: Vec<String>,
        zone_id: Option<u32>,
    },
    FallbackPicker,
}

/// 按优先级求值全部启用的路由规则。
pub fn evaluate_rules(
    cfg: &PylaiosConfig,
    ctx: &RequestContext,
) -> Result<RouteDecision, RouterError> {
    let Some(primary) = ctx.targets.first() else {
        return Err(RouterError::EmptyTargets);
    };

    for rule in &cfg.rules {
        if !rule.enabled {
            continue;
        }

        if rule_miss(rule, ctx, primary, has_any_ancestor_marker)?.is_some() {
            continue;
        }

        return decide(
            &rule.name,
            rule.action,
            rule.target.as_deref(),
            &rule.candidates,
            ctx.modifiers.shift,
            ctx.zone_id,
        );
    }

    Ok(RouteDecision::FallbackPicker)
}

/// Trace real rule conditions using the metadata supplied in the preview form.
/// Synthetic paths are not opened and their ancestor markers are not read from disk.
pub fn trace_file_rules(
    cfg: &PylaiosConfig,
    ctx: &RequestContext,
    ancestors: &[String],
) -> Result<RuleTrace, RouterError> {
    let primary = ctx.targets.first().ok_or(RouterError::EmptyTargets)?;
    let mut trace = RuleTrace::default();
    for (i, rule) in cfg.rules.iter().enumerate() {
        let verdict = if trace.hit.is_some() {
            ("skipped", String::new())
        } else if !rule.enabled {
            ("off", "已停用".to_owned())
        } else if let Some(reason) = rule_miss(rule, ctx, primary, |_, markers| {
            Ok(markers
                .iter()
                .any(|marker| ancestors.iter().any(|a| a.eq_ignore_ascii_case(marker))))
        })? {
            ("miss", reason.explain(ctx))
        } else {
            decide(
                &rule.name,
                rule.action,
                rule.target.as_deref(),
                &rule.candidates,
                ctx.modifiers.shift,
                ctx.zone_id,
            )?;
            trace.hit = Some(i);
            ("hit", "命中".to_owned())
        };
        trace.verdicts.push(verdict);
    }
    Ok(trace)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RuleTrace {
    pub hit: Option<usize>,
    pub verdicts: Vec<(&'static str, String)>,
}

enum Miss<'a> {
    Scene,
    Extension,
    Directory,
    Count,
    InvalidSize,
    Size(&'a str),
    Mime(&'a str),
    Zone,
    Process(&'a str),
    Ancestors(&'a [String]),
}

impl Miss<'_> {
    fn explain(self, ctx: &RequestContext) -> String {
        match self {
            Self::Scene => format!("当前场景是 {}", ctx.active_profile),
            Self::Extension if ctx.primary_ext.is_empty() => "没有后缀".into(),
            Self::Extension => format!("后缀是 .{}", ctx.primary_ext),
            Self::Directory => "不在限定目录里".into(),
            Self::Count => format!("选中了 {} 个文件", ctx.targets.len()),
            Self::InvalidSize => "体积阈值格式无效".into(),
            Self::Size(limit) => format!("体积不到 {limit}"),
            Self::Mime(prefix) => format!("类型不是 {prefix}"),
            Self::Zone => "来源区域不符合条件".into(),
            Self::Process(name) => format!("{name} 没在运行"),
            Self::Ancestors(markers) => format!("上级目录没有 {}", markers.join(" / ")),
        }
    }
}

fn rule_miss<'a>(
    rule: &'a RoutingRule,
    ctx: &RequestContext,
    primary: &Path,
    ancestor_matches: impl FnOnce(&Path, &[String]) -> std::io::Result<bool>,
) -> Result<Option<Miss<'a>>, RouterError> {
    // 1. 场景配置（Profile）
    if !rule.when_profile.is_empty()
        && !rule
            .when_profile
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&ctx.active_profile))
    {
        return Ok(Some(Miss::Scene));
    }

    // 2. 扩展名
    if !rule.ext.is_empty()
        && !rule.ext.iter().any(|e| {
            e.trim_start_matches('.')
                .eq_ignore_ascii_case(&ctx.primary_ext)
        })
    {
        return Ok(Some(Miss::Extension));
    }

    // 2.5 特定目录路由（支持递归子目录或仅当前目录）
    if !rule.dir_paths.is_empty()
        && !matches_any_dir_path(primary, &rule.dir_paths, rule.dir_recursive)
    {
        return Ok(Some(Miss::Directory));
    }

    // 3. 多选文件数量
    if let Some(expected_count) = rule.file_count
        && ctx.targets.len() != expected_count
    {
        return Ok(Some(Miss::Count));
    }

    // 4. 最小文件体积（阈值格式无效视为该规则不匹配，避免单条坏规则阻断全部路由）
    if let Some(min_size_raw) = &rule.min_size {
        let Some(threshold) = parse_size_threshold(min_size_raw) else {
            return Ok(Some(Miss::InvalidSize));
        };
        if let Some(err) = &ctx.size_error {
            return Err(RouterError::EnrichmentUnavailable {
                rule_name: rule.name.clone(),
                condition: "min_size",
                detail: err.clone(),
            });
        }
        match ctx.size_bytes {
            Some(sz) if sz >= threshold => {}
            _ => return Ok(Some(Miss::Size(min_size_raw))),
        }
    }

    // 5. Magic Bytes MIME 前缀
    if let Some(prefix) = &rule.mime_prefix {
        if let Some(err) = &ctx.mime_error {
            return Err(RouterError::EnrichmentUnavailable {
                rule_name: rule.name.clone(),
                condition: "mime_prefix",
                detail: err.clone(),
            });
        }
        let prefix_lower = prefix.trim().to_ascii_lowercase();
        match &ctx.mime_type {
            Some(mime) if mime.to_ascii_lowercase().starts_with(&prefix_lower) => {}
            _ => return Ok(Some(Miss::Mime(prefix))),
        }
    }

    // 6. NTFS Zone.Identifier 安全区域下限
    if let Some(min_zone) = rule.zone_id_min {
        if let Some(err) = &ctx.zone_error {
            return Err(RouterError::EnrichmentUnavailable {
                rule_name: rule.name.clone(),
                condition: "zone_id_min",
                detail: err.clone(),
            });
        }
        match ctx.zone_id {
            Some(z) if z >= min_zone => {}
            _ => return Ok(Some(Miss::Zone)),
        }
    }

    // 7. 活跃进程检测
    if let Some(proc_name) = &rule.when_process_running {
        if let Some(err) = &ctx.process_error {
            return Err(RouterError::EnrichmentUnavailable {
                rule_name: rule.name.clone(),
                condition: "when_process_running",
                detail: err.clone(),
            });
        }
        let needle = proc_name.trim().to_ascii_lowercase();
        if !ctx.running_processes.contains(&needle) {
            return Ok(Some(Miss::Process(proc_name)));
        }
    }

    // 8. 祖先目录项目标记文件（严格区分 NotFound 与 I/O 错误）
    if !rule.has_ancestor.is_empty() {
        match ancestor_matches(primary, &rule.has_ancestor) {
            Ok(true) => {}
            Ok(false) => {
                return Ok(Some(Miss::Ancestors(&rule.has_ancestor)));
            }
            Err(err) => {
                return Err(RouterError::AncestorCheckFailed {
                    rule_name: rule.name.clone(),
                    detail: err.to_string(),
                });
            }
        }
    }

    Ok(None)
}

pub(crate) fn decide(
    name: &str,
    action: RuleAction,
    target: Option<&str>,
    candidates: &[String],
    shift: bool,
    zone_id: Option<u32>,
) -> Result<RouteDecision, RouterError> {
    let rule_name = name.to_owned();
    match action {
        RuleAction::Open => {
            let target = target
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.starts_with("category:"))
                .ok_or_else(|| RouterError::MissingTargetForOpenRule {
                    rule_name: rule_name.clone(),
                })?
                .to_owned();
            if shift {
                Ok(RouteDecision::PinPicker {
                    rule_name,
                    candidates: vec![target],
                    forced_by_shift: true,
                })
            } else {
                Ok(RouteDecision::SilentOpen { rule_name, target })
            }
        }
        RuleAction::FilterPicker | RuleAction::PinPicker
            if candidates.iter().all(|c| c.trim().is_empty()) =>
        {
            Err(RouterError::EmptyCandidates { rule_name })
        }
        RuleAction::FilterPicker => Ok(RouteDecision::FilterPicker {
            rule_name,
            candidates: candidates.to_vec(),
        }),
        RuleAction::PinPicker => Ok(RouteDecision::PinPicker {
            rule_name,
            candidates: candidates.to_vec(),
            forced_by_shift: false,
        }),
        RuleAction::BlockWarn => Ok(RouteDecision::BlockWarn {
            rule_name,
            target: target.map(str::to_owned),
            candidates: candidates.to_vec(),
            zone_id,
        }),
    }
}

fn normalize_dir_for_match(raw: &str) -> String {
    let s = raw.trim().replace('/', "\\").to_ascii_lowercase();
    if s.len() > 3 {
        s.trim_end_matches('\\').to_string()
    } else {
        s
    }
}

fn matches_any_dir_path(file_path: &Path, dir_paths: &[String], recursive: bool) -> bool {
    let Some(parent) = file_path.parent() else {
        return false;
    };
    let parent_norm = normalize_dir_for_match(&parent.to_string_lossy());
    if parent_norm.is_empty() {
        return false;
    }
    dir_paths.iter().any(|raw_dir| {
        let dir_norm = normalize_dir_for_match(raw_dir);
        if dir_norm.is_empty() {
            return false;
        }
        if parent_norm == dir_norm {
            return true;
        }
        if !recursive {
            return false;
        }
        let prefix = if dir_norm.ends_with('\\') {
            dir_norm
        } else {
            format!("{dir_norm}\\")
        };
        parent_norm.starts_with(&prefix)
    })
}

fn has_any_ancestor_marker(path: &Path, markers: &[String]) -> std::io::Result<bool> {
    let mut cur = path.parent();
    while let Some(dir) = cur {
        for marker in markers {
            match std::fs::metadata(dir.join(marker)) {
                Ok(_) => return Ok(true),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        cur = dir.parent();
    }
    Ok(false)
}

pub fn format_decision_summary(decision: &RouteDecision, ext: &str) -> String {
    match decision {
        RouteDecision::SilentOpen { rule_name, target } => {
            format!("命中规则「{rule_name}」→ 动作：静默直开（目标：{target}）")
        }
        RouteDecision::FilterPicker {
            rule_name,
            candidates,
        } => format!(
            "命中规则「{rule_name}」→ 动作：筛选后弹窗（限定候选：{}）",
            if candidates.is_empty() {
                "全部应用".to_string()
            } else {
                candidates.join(", ")
            }
        ),
        RouteDecision::PinPicker {
            rule_name,
            candidates,
            forced_by_shift,
        } => {
            let suffix = if *forced_by_shift {
                "（由 Shift 键覆盖强弹）"
            } else {
                ""
            };
            format!(
                "命中规则「{rule_name}」→ 动作：置顶推荐并弹窗{suffix}（置顶：{}）",
                candidates.join(", ")
            )
        }
        RouteDecision::BlockWarn {
            rule_name, zone_id, ..
        } => {
            let zone_note = zone_id
                .map(|z| format!("，来源安全区域 ZoneId={z}"))
                .unwrap_or_default();
            format!("命中规则「{rule_name}」→ 动作：高风险来源安全拦截提示{zone_note}")
        }
        RouteDecision::FallbackPicker => format!(
            "未命中任何规则（扩展名：{}），将回退至应用选择器弹窗。",
            if ext.is_empty() { "无" } else { ext }
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::ModifierState;
    use pylaios_core::RoutingRule;
    use std::collections::HashSet;
    use std::path::PathBuf;

    fn sample_ctx() -> RequestContext {
        let mut procs = HashSet::new();
        procs.insert("code.exe".to_string());
        RequestContext {
            targets: vec![PathBuf::from(r"D:\Logs\server.log")],
            primary_ext: "log".to_string(),
            is_dir: false,
            size_bytes: Some(25 * 1024 * 1024),
            size_error: None,
            mime_type: Some("text/plain".to_string()),
            mime_error: None,
            zone_id: Some(3),
            zone_error: None,
            running_processes: procs,
            process_error: None,
            active_profile: "work".to_string(),
            modifiers: ModifierState::default(),
        }
    }

    #[test]
    fn parses_size_thresholds_strictly() {
        assert_eq!(parse_size_threshold("512B"), Some(512));
        assert_eq!(parse_size_threshold("10KB"), Some(10 * 1024));
        assert_eq!(parse_size_threshold("20MB"), Some(20 * 1024 * 1024));
        assert_eq!(parse_size_threshold("2GiB"), Some(2 * 1024 * 1024 * 1024));
        assert_eq!(parse_size_threshold("bad"), None);
        assert_eq!(parse_size_threshold("10XB"), None);
        assert_eq!(parse_size_threshold(""), None);
    }

    #[test]
    fn extensionless_is_not_a_catch_all() {
        let cfg: PylaiosConfig = toml::from_str(
            "[[rules]]
name='bare'
ext=['']
action='open'
target='app:editor'",
        )
        .unwrap();
        let mut ctx = sample_ctx();
        assert_eq!(
            evaluate_rules(&cfg, &ctx).unwrap(),
            RouteDecision::FallbackPicker
        );
        ctx.primary_ext.clear();
        ctx.targets = vec![PathBuf::from("README")];
        assert!(matches!(
            evaluate_rules(&cfg, &ctx).unwrap(),
            RouteDecision::SilentOpen { .. }
        ));
    }

    #[test]
    fn evaluates_multi_dimensional_rule_and_shift_override() {
        let mut cfg = PylaiosConfig::default();
        cfg.rules.push(RoutingRule {
            name: "大日志专用".to_string(),
            enabled: true,
            when_profile: vec!["work".to_string()],
            ext: vec!["log".to_string()],
            dir_paths: vec![],
            dir_recursive: true,
            has_ancestor: vec![],
            when_process_running: Some("code.exe".to_string()),
            zone_id_min: Some(3),
            min_size: Some("10MB".to_string()),
            file_count: Some(1),
            mime_prefix: Some("text/".to_string()),
            action: RuleAction::Open,
            target: Some("app:glogg".to_string()),
            candidates: vec![],
        });

        let mut ctx = sample_ctx();
        let decision = evaluate_rules(&cfg, &ctx).unwrap();
        assert_eq!(
            decision,
            RouteDecision::SilentOpen {
                rule_name: "大日志专用".to_string(),
                target: "app:glogg".to_string(),
            }
        );

        // Shift 键强制改为置顶弹窗
        ctx.modifiers.shift = true;
        let shifted = evaluate_rules(&cfg, &ctx).unwrap();
        assert_eq!(
            shifted,
            RouteDecision::PinPicker {
                rule_name: "大日志专用".to_string(),
                candidates: vec!["app:glogg".to_string()],
                forced_by_shift: true,
            }
        );
    }

    #[test]
    fn trace_uses_real_conditions_and_synthetic_ancestor_markers() {
        let cfg: PylaiosConfig = toml::from_str(
            r#"
            [[rules]]
            name = 'Disabled'
            enabled = false
            action = 'block_warn'
            [[rules]]
            name = 'Large log'
            ext = ['.LOG']
            min_size = '20MB'
            mime_prefix = ' TEXT/ '
            has_ancestor = ['Cargo.toml']
            action = 'open'
            target = 'app:log'
            [[rules]]
            name = 'Fallback'
            action = 'block_warn'
        "#,
        )
        .unwrap();
        let ctx = sample_ctx();
        let hit = trace_file_rules(&cfg, &ctx, &["CARGO.TOML".into()]).unwrap();
        assert_eq!(hit.hit, Some(1));
        assert_eq!(
            hit.verdicts.iter().map(|v| v.0).collect::<Vec<_>>(),
            ["off", "hit", "skipped"]
        );
        let miss = trace_file_rules(&cfg, &ctx, &[]).unwrap();
        assert_eq!(miss.hit, Some(2));
        assert_eq!(miss.verdicts[1], ("miss", "上级目录没有 Cargo.toml".into()));
    }

    #[test]
    fn reports_enrichment_error_instead_of_silent_miss() {
        let mut cfg = PylaiosConfig::default();
        cfg.rules.push(RoutingRule {
            name: "进程依赖规则".to_string(),
            enabled: true,
            when_profile: vec![],
            ext: vec!["log".to_string()],
            dir_paths: vec![],
            dir_recursive: true,
            has_ancestor: vec![],
            when_process_running: Some("code.exe".to_string()),
            zone_id_min: None,
            min_size: None,
            file_count: None,
            mime_prefix: None,
            action: RuleAction::Open,
            target: Some("app:vscode".to_string()),
            candidates: vec![],
        });

        let mut ctx = sample_ctx();
        ctx.process_error = Some("access denied".to_string());
        let err = evaluate_rules(&cfg, &ctx).unwrap_err();
        assert!(matches!(
            err,
            RouterError::EnrichmentUnavailable {
                condition: "when_process_running",
                ..
            }
        ));
    }

    #[test]
    fn evaluates_specific_directory_routing_recursive_and_exact() {
        let mut cfg = PylaiosConfig::default();
        cfg.rules.push(RoutingRule {
            name: "仅当前目录".to_string(),
            enabled: true,
            when_profile: vec![],
            ext: vec!["rs".to_string()],
            dir_paths: vec![r"D:\Project\OpenFlow".to_string()],
            dir_recursive: false,
            has_ancestor: vec![],
            when_process_running: None,
            zone_id_min: None,
            min_size: None,
            file_count: None,
            mime_prefix: None,
            action: RuleAction::Open,
            target: Some("app:cursor".to_string()),
            candidates: vec![],
        });

        let mut ctx = sample_ctx();
        ctx.primary_ext = "rs".to_string();
        ctx.targets = vec![std::path::PathBuf::from(r"D:\Project\OpenFlow\main.rs")];
        assert!(matches!(
            evaluate_rules(&cfg, &ctx).unwrap(),
            RouteDecision::SilentOpen { .. }
        ));

        // 非递归时不匹配子目录
        ctx.targets = vec![std::path::PathBuf::from(r"D:\Project\OpenFlow\src\main.rs")];
        assert_eq!(
            evaluate_rules(&cfg, &ctx).unwrap(),
            RouteDecision::FallbackPicker
        );

        // 开启递归后匹配子目录
        cfg.rules[0].dir_recursive = true;
        assert!(matches!(
            evaluate_rules(&cfg, &ctx).unwrap(),
            RouteDecision::SilentOpen { .. }
        ));

        // 防止前缀误匹配 D:\Project\OpenFlow2
        ctx.targets = vec![std::path::PathBuf::from(r"D:\Project\OpenFlow2\main.rs")];
        assert_eq!(
            evaluate_rules(&cfg, &ctx).unwrap(),
            RouteDecision::FallbackPicker
        );
    }

    #[test]
    fn rejects_empty_targets_without_panicking() {
        let cfg = PylaiosConfig::default();
        let mut ctx = sample_ctx();
        ctx.targets.clear();
        assert_eq!(evaluate_rules(&cfg, &ctx), Err(RouterError::EmptyTargets));
    }
}
