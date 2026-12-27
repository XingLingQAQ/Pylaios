pub mod console;
pub mod peek;
pub mod picker;
pub mod setup;
pub mod theme;

pub use console::{
    ConsoleActions, ConsoleBgEvent, ConsoleInit, EditAppInput, NewAppInput, UpdateAppOutcome,
    UpdateCheckUiInfo, run_console_window, run_console_window_deferred,
};
pub use peek::{FilePeekInfo, build_file_peek, format_human_size};
pub use picker::{
    PickerActions, PickerBgEvent, PickerHostCommand, PickerInit, run_picker_host_window,
    run_picker_window, run_picker_window_deferred,
};
pub use setup::{
    SetupActions, SetupInit, SetupMode, SetupOptions, SetupProgressEvent, run_setup_window,
};
pub use theme::{
    apply_pylaios_theme, cached_icons_to_images, format_sha256_short, format_unix_relative,
    load_brand_icon, rgba_to_render_image,
};

use pylaios_core::PylaiosConfig;
use pylaios_router::{
    EnrichOptions, ModifierState, enrich_request, evaluate_rules, format_decision_summary,
};
use std::path::PathBuf;

/// 为应用生成 1~2 字符的极简首字母徽标（图标缺失时降级展示）。
pub fn build_monogram(name: &str) -> String {
    let mut chars = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.chars().next());
    match (chars.next(), chars.next()) {
        (Some(a), Some(b)) if a.is_ascii_alphanumeric() && b.is_ascii_alphanumeric() => {
            format!("{}{}", a.to_ascii_uppercase(), b.to_ascii_uppercase())
        }
        (Some(a), _) => a.to_uppercase().to_string(),
        (None, _) => "?".to_string(),
    }
}

/// CLI / 单元测试使用的规则求值辅助函数。
pub fn evaluate_dry_run(cfg: &PylaiosConfig, raw_path: &str) -> String {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return "请输入文件路径后再执行测试。".to_string();
    }
    if pylaios_router::is_web_url(trimmed) {
        return match pylaios_router::evaluate_url_rules(cfg, trimmed, false) {
            Ok((decision, _)) => format_decision_summary(&decision, "url"),
            Err(err) => format!("规则求值无法完成：{err}"),
        };
    }
    let targets = vec![PathBuf::from(trimmed)];
    let opts = EnrichOptions::from_rules(&cfg.rules);
    let ctx = match enrich_request(
        &targets,
        &cfg.general.active_profile,
        ModifierState::default(),
        opts,
    ) {
        Ok(c) => c,
        Err(err) => return format!("上下文采集失败：{err}"),
    };

    match evaluate_rules(cfg, &ctx) {
        Ok(decision) => format_decision_summary(&decision, &ctx.primary_ext),
        Err(err) => format!("规则求值无法完成：{err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pylaios_core::{RoutingRule, RuleAction};

    #[test]
    fn builds_clean_monograms() {
        assert_eq!(build_monogram("Visual Studio Code"), "VS");
        assert_eq!(build_monogram("mpv"), "M");
        assert_eq!(build_monogram("记事本"), "记");
        assert_eq!(build_monogram(""), "?");
    }

    #[test]
    fn dry_run_matches_ext_rule_and_falls_back() {
        let mut cfg = PylaiosConfig::default();
        cfg.rules.push(RoutingRule {
            name: "Rust 源码直开".to_string(),
            enabled: true,
            when_profile: vec![],
            ext: vec!["rs".to_string()],
            dir_paths: vec![],
            dir_recursive: true,
            has_ancestor: vec![],
            when_process_running: None,
            zone_id_min: None,
            min_size: None,
            file_count: None,
            mime_prefix: None,
            action: RuleAction::Open,
            target: Some("app:vscode".to_string()),
            candidates: vec![],
        });

        let hit = evaluate_dry_run(&cfg, r"D:\Project\main.rs");
        assert!(hit.contains("Rust 源码直开"));
        assert!(hit.contains("静默直开"));

        let miss = evaluate_dry_run(&cfg, r"D:\Project\notes.txt");
        assert!(miss.contains("未命中"));
    }
}
