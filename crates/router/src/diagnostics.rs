use crate::eval::parse_size_threshold;
use pylaios_core::{AppEntry, LaunchProfile, RoutingRule, RuleAction, UrlRule, category};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDiagnostic {
    pub severity: DiagnosticSeverity,
    pub message: String,
}

impl RuleDiagnostic {
    fn error(message: impl Into<String>) -> Self {
        Self {
            severity: DiagnosticSeverity::Error,
            message: message.into(),
        }
    }

    fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: DiagnosticSeverity::Warning,
            message: message.into(),
        }
    }
}

fn check_single_target(
    spec: &str,
    apps: &[AppEntry],
    profiles: &BTreeMap<String, LaunchProfile>,
    allow_category: bool,
    out: &mut Vec<RuleDiagnostic>,
) {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Some(cat_raw) = trimmed.strip_prefix("category:") {
        if !allow_category {
            out.push(RuleDiagnostic::error(
                "静默直开只能指定单个应用或启动方案，不能指定分类",
            ));
            return;
        }
        match category::parse_category(cat_raw) {
            None => out.push(RuleDiagnostic::error(format!(
                "分类目标「{cat_raw}」格式无效"
            ))),
            Some(parsed) => {
                let any_visible = apps
                    .iter()
                    .any(|a| !a.hidden && category::contains(&parsed, &a.category));
                if !any_visible {
                    out.push(RuleDiagnostic::warning(format!(
                        "分类「{parsed}」下暂无已启用应用"
                    )));
                }
            }
        }
        return;
    }

    if let Some(profile_key) = trimmed.strip_prefix("profile:") {
        let Some(profile) = profiles.get(profile_key) else {
            out.push(RuleDiagnostic::error(format!(
                "引用的启动方案「{profile_key}」不存在"
            )));
            return;
        };
        let matched = apps
            .iter()
            .find(|a| a.matches_id(&profile.app_id) || a.matches_name(&profile.app_id));
        match matched {
            None => out.push(RuleDiagnostic::error(format!(
                "启动方案「{}」指向的应用不存在",
                profile.label
            ))),
            Some(app) if app.hidden => out.push(RuleDiagnostic::warning(format!(
                "启动方案「{}」指向的应用「{}」已被隐藏",
                profile.label, app.name
            ))),
            Some(_) => {}
        }
        return;
    }

    let matched = apps
        .iter()
        .find(|a| a.matches_id(trimmed) || a.matches_name(trimmed));
    match matched {
        None => out.push(RuleDiagnostic::error(format!(
            "目标应用「{trimmed}」在应用库中不存在"
        ))),
        Some(app) if app.hidden => out.push(RuleDiagnostic::warning(format!(
            "目标应用「{}」已被隐藏",
            app.name
        ))),
        Some(_) => {}
    }
}

fn check_action_targets(
    action: RuleAction,
    target: Option<&str>,
    candidates: &[String],
    apps: &[AppEntry],
    profiles: &BTreeMap<String, LaunchProfile>,
    out: &mut Vec<RuleDiagnostic>,
) {
    match action {
        RuleAction::Open => match target.map(str::trim).filter(|s| !s.is_empty()) {
            None => out.push(RuleDiagnostic::error("静默直开未指定目标应用或启动方案")),
            Some(t) => check_single_target(t, apps, profiles, false, out),
        },
        RuleAction::FilterPicker | RuleAction::PinPicker => {
            let non_empty: Vec<&str> = candidates
                .iter()
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            if non_empty.is_empty() {
                out.push(RuleDiagnostic::error("未配置任何候选应用、方案或分类"));
            } else {
                for spec in non_empty {
                    check_single_target(spec, apps, profiles, true, out);
                }
            }
        }
        RuleAction::BlockWarn => {
            if let Some(t) = target.map(str::trim).filter(|s| !s.is_empty()) {
                check_single_target(t, apps, profiles, false, out);
            }
        }
    }
}

fn norm_ext(raw: &str) -> String {
    raw.trim().trim_start_matches('.').to_ascii_lowercase()
}

fn norm_dir(raw: &str) -> String {
    // 与求值器 `normalize_dir_for_match` 保持一致：盘符根目录（如 `C:\`）保留末尾反斜杠，
    // 避免遮蔽诊断把 `C:\` 与 `C:\sub` 误判为同一前缀。
    let s = raw.trim().replace('/', "\\").to_ascii_lowercase();
    if s.len() > 3 {
        s.trim_end_matches('\\').to_string()
    } else {
        s
    }
}

fn is_file_rule_unconditional(rule: &RoutingRule) -> bool {
    rule.when_profile.is_empty()
        && rule.ext.is_empty()
        && rule.dir_paths.is_empty()
        && rule.has_ancestor.is_empty()
        && rule.when_process_running.is_none()
        && rule.zone_id_min.is_none()
        && rule.min_size.is_none()
        && rule.file_count.is_none()
        && rule.mime_prefix.is_none()
}

/// 判断前序启用规则 `earlier` 的匹配条件是否完全覆盖后序规则 `later`。
fn file_rule_covers(earlier: &RoutingRule, later: &RoutingRule) -> bool {
    // 1. when_profile
    if !earlier.when_profile.is_empty()
        && (later.when_profile.is_empty()
            || !later.when_profile.iter().all(|lp| {
                earlier
                    .when_profile
                    .iter()
                    .any(|ep| ep.eq_ignore_ascii_case(lp))
            }))
    {
        return false;
    }

    // 2. ext
    if !earlier.ext.is_empty() {
        if later.ext.is_empty() {
            return false;
        }
        let e_exts: Vec<String> = earlier.ext.iter().map(|e| norm_ext(e)).collect();
        if !later
            .ext
            .iter()
            .all(|le| e_exts.iter().any(|ee| ee == &norm_ext(le)))
        {
            return false;
        }
    }

    // 3. dir_paths
    if !earlier.dir_paths.is_empty() {
        if later.dir_paths.is_empty() || (!earlier.dir_recursive && later.dir_recursive) {
            return false;
        }
        let e_dirs: Vec<String> = earlier.dir_paths.iter().map(|d| norm_dir(d)).collect();
        let all_covered = later.dir_paths.iter().all(|ld| {
            let ln = norm_dir(ld);
            e_dirs.iter().any(|en| {
                if earlier.dir_recursive {
                    ln == *en
                        || (ln.starts_with(en)
                            && ln.as_bytes().get(en.len()) == Some(&b'\\'))
                } else {
                    ln == *en
                }
            })
        });
        if !all_covered {
            return false;
        }
    }

    // 4. has_ancestor (OR semantics: earlier matches if ANY of its markers exist)
    if !earlier.has_ancestor.is_empty()
        && (later.has_ancestor.is_empty()
            || !later.has_ancestor.iter().all(|la| {
                earlier
                    .has_ancestor
                    .iter()
                    .any(|ea| ea.trim().eq_ignore_ascii_case(la.trim()))
            }))
    {
        return false;
    }

    // 5. when_process_running
    if let Some(ep) = &earlier.when_process_running {
        match &later.when_process_running {
            Some(lp) if ep.trim().eq_ignore_ascii_case(lp.trim()) => {}
            _ => return false,
        }
    }

    // 6. zone_id_min
    if let Some(ez) = earlier.zone_id_min {
        match later.zone_id_min {
            Some(lz) if lz >= ez => {}
            _ => return false,
        }
    }

    // 7. min_size
    if let Some(es) = &earlier.min_size {
        let Some(e_bytes) = parse_size_threshold(es) else {
            return false;
        };
        let Some(l_bytes) = later.min_size.as_deref().and_then(parse_size_threshold) else {
            return false;
        };
        if l_bytes < e_bytes {
            return false;
        }
    }

    // 8. file_count
    if let Some(ec) = earlier.file_count
        && later.file_count != Some(ec)
    {
        return false;
    }

    // 9. mime_prefix
    if let Some(em) = &earlier.mime_prefix {
        let em_l = em.trim().to_ascii_lowercase();
        match &later.mime_prefix {
            Some(lm) if lm.trim().to_ascii_lowercase().starts_with(&em_l) => {}
            _ => return false,
        }
    }

    true
}

/// 对文件路由规则集做被动静态诊断（与 `rules` 长度一一对应）。
pub fn diagnose_file_rules(
    rules: &[RoutingRule],
    apps: &[AppEntry],
    profiles: &BTreeMap<String, LaunchProfile>,
) -> Vec<Vec<RuleDiagnostic>> {
    let mut results = Vec::with_capacity(rules.len());

    for (idx, rule) in rules.iter().enumerate() {
        let mut diags = Vec::new();

        // 1. 目标与候选有效性
        check_action_targets(
            rule.action,
            rule.target.as_deref(),
            &rule.candidates,
            apps,
            profiles,
            &mut diags,
        );

        // 2. 条件合法性
        if let Some(raw_size) = &rule.min_size
            && parse_size_threshold(raw_size).is_none()
        {
            diags.push(RuleDiagnostic::error(format!(
                "体积阈值「{raw_size}」格式无效（示例：50MB、100KB）"
            )));
        }
        if rule.enabled && is_file_rule_unconditional(rule) {
            diags.push(RuleDiagnostic::warning(
                "未设置任何匹配条件，将作为兜底规则匹配所有文件",
            ));
        }

        // 3. 前序规则遮蔽检查（仅检查启用规则）
        if rule.enabled {
            for (prev_idx, earlier) in rules[..idx].iter().enumerate() {
                if !earlier.enabled {
                    continue;
                }
                if file_rule_covers(earlier, rule) {
                    diags.push(RuleDiagnostic::warning(format!(
                        "可能被前序规则 #{}「{}」遮蔽而不会生效",
                        prev_idx + 1,
                        earlier.name
                    )));
                    break;
                }
            }
        }

        results.push(diags);
    }

    results
}

fn host_glob_covers(earlier_pattern: &str, later_pattern: &str) -> bool {
    let e = earlier_pattern.trim().to_ascii_lowercase();
    let l = later_pattern.trim().to_ascii_lowercase();
    if e.is_empty() || l.is_empty() {
        return false;
    }
    if e == "*" || e == l {
        return true;
    }
    if let Some(suffix) = e.strip_prefix('*') {
        return l.ends_with(suffix);
    }
    false
}

/// 对网址路由规则集做被动静态诊断（与 `rules` 长度一一对应）。
pub fn diagnose_url_rules(
    rules: &[UrlRule],
    apps: &[AppEntry],
    profiles: &BTreeMap<String, LaunchProfile>,
) -> Vec<Vec<RuleDiagnostic>> {
    let mut results = Vec::with_capacity(rules.len());

    for (idx, rule) in rules.iter().enumerate() {
        let mut diags = Vec::new();

        check_action_targets(
            rule.action,
            rule.target.as_deref(),
            &rule.candidates,
            apps,
            profiles,
            &mut diags,
        );

        let non_empty_hosts: Vec<&str> = rule
            .host_glob
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if rule.enabled && non_empty_hosts.is_empty() {
            diags.push(RuleDiagnostic::warning(
                "未设置域名匹配模式，该规则不会匹配任何网址",
            ));
        }

        if rule.enabled && !non_empty_hosts.is_empty() {
            for (prev_idx, earlier) in rules[..idx].iter().enumerate() {
                if !earlier.enabled || earlier.host_glob.is_empty() {
                    continue;
                }
                let covered = non_empty_hosts
                    .iter()
                    .all(|lh| earlier.host_glob.iter().any(|eh| host_glob_covers(eh, lh)));
                if covered {
                    diags.push(RuleDiagnostic::warning(format!(
                        "可能被前序网址规则 #{}「{}」遮蔽而不会生效",
                        prev_idx + 1,
                        earlier.name
                    )));
                    break;
                }
            }
        }

        results.push(diags);
    }

    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_normalization_keeps_drive_root_backslash_like_evaluator() {
        assert_eq!(norm_dir(r"C:\"), r"c:\");
        assert_eq!(norm_dir(r"C:/"), r"c:\");
        assert_eq!(norm_dir(r"C:\Project\"), r"c:\project");
        assert_eq!(norm_dir(r"D:\Project/OpenFlow\"), r"d:\project\openflow");
    }
    use pylaios_core::{AppSourceKind, MultiFileStrategy};

    fn sample_app(id: &str, name: &str, cat: &str, hidden: bool) -> AppEntry {
        AppEntry {
            id: id.into(),
            name: name.into(),
            pinyin_full: String::new(),
            pinyin_abbr: String::new(),
            exec_path: format!("C:\\Apps\\{name}.exe").into(),
            aumid: None,
            source: AppSourceKind::Manual,
            default_args: vec![],
            working_dir: None,
            icon_location: None,
            aliases: vec![],
            hidden,
            category: cat.into(),
            category_manual: false,
            updated_at: 0,
        }
    }

    fn base_rule(name: &str, ext: &[&str], action: RuleAction, target: Option<&str>) -> RoutingRule {
        RoutingRule {
            name: name.into(),
            enabled: true,
            when_profile: vec![],
            ext: ext.iter().map(|s| s.to_string()).collect(),
            dir_paths: vec![],
            dir_recursive: true,
            has_ancestor: vec![],
            when_process_running: None,
            zone_id_min: None,
            min_size: None,
            file_count: None,
            mime_prefix: None,
            action,
            target: target.map(str::to_string),
            candidates: vec![],
        }
    }

    #[test]
    fn diagnoses_missing_hidden_empty_and_shadowed_file_rules() {
        let apps = vec![
            sample_app("app:code", "VS Code", category::CODE, false),
            sample_app("app:hidden", "HiddenApp", category::OTHER, true),
        ];
        let mut profiles = BTreeMap::new();
        profiles.insert(
            "dev".into(),
            LaunchProfile {
                app_id: "app:code".into(),
                label: "开发模式".into(),
                args: vec![],
                cwd: None,
                env: BTreeMap::new(),
                elevate: false,
                multi_file: MultiFileStrategy::Merge,
            },
        );

        let mut r1 = base_rule("全部文本", &["md", "txt"], RuleAction::Open, Some("app:code"));
        let mut r2 = base_rule("Markdown 细分", &["md"], RuleAction::Open, Some("profile:missing"));
        r2.min_size = Some("bad_size".into());
        let mut r3 = base_rule("空分类筛选", &["zip"], RuleAction::FilterPicker, None);
        r3.candidates = vec!["category:压缩与工具".into(), "app:hidden".into()];
        let r4 = base_rule("无条件兜底", &[], RuleAction::Open, Some("profile:dev"));
        r1.enabled = true;

        let diags = diagnose_file_rules(&[r1, r2, r3, r4], &apps, &profiles);
        assert!(diags[0].is_empty());
        assert!(diags[1]
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error && d.message.contains("missing")));
        assert!(diags[1]
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error && d.message.contains("体积阈值")));
        assert!(diags[1]
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Warning && d.message.contains("遮蔽")));
        assert!(diags[2]
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Warning && d.message.contains("压缩与工具")));
        assert!(diags[2]
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Warning && d.message.contains("已被隐藏")));
        assert!(diags[3]
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Warning && d.message.contains("兜底")));
    }

    #[test]
    fn diagnoses_url_rule_shadowing_and_empty_host() {
        let apps = vec![sample_app("app:edge", "Edge", category::BROWSER, false)];
        let profiles = BTreeMap::new();
        let rules = vec![
            UrlRule {
                name: "所有 GitHub".into(),
                enabled: true,
                host_glob: vec!["*.github.com".into()],
                strip_query_params: vec![],
                action: RuleAction::Open,
                target: Some("app:edge".into()),
                candidates: vec![],
            },
            UrlRule {
                name: "Gist 细分".into(),
                enabled: true,
                host_glob: vec!["gist.github.com".into()],
                strip_query_params: vec![],
                action: RuleAction::Open,
                target: Some("app:edge".into()),
                candidates: vec![],
            },
            UrlRule {
                name: "空域名".into(),
                enabled: true,
                host_glob: vec![],
                strip_query_params: vec![],
                action: RuleAction::FilterPicker,
                target: None,
                candidates: vec![],
            },
        ];

        let diags = diagnose_url_rules(&rules, &apps, &profiles);
        assert!(diags[0].is_empty());
        assert!(diags[1]
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Warning && d.message.contains("遮蔽")));
        assert!(diags[2]
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error && d.message.contains("候选")));
        assert!(diags[2]
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Warning && d.message.contains("域名")));
    }
}
