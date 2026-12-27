use pylaios_core::{AppEntry, PylaiosConfig, category};
use std::collections::HashSet;

/// Resolve to stable launch IDs, not just executable paths: multiple profiles of
/// the same browser must remain distinct. Preserve rule order across overlaps.
pub fn expand_candidates<'a>(
    cfg: &PylaiosConfig,
    apps: &'a [AppEntry],
    specs: &[String],
) -> Vec<(&'a AppEntry, String)> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    let mut push = |app: &'a AppEntry, id: String| {
        if !app.hidden && seen.insert(id.clone()) {
            result.push((app, id));
        }
    };
    for spec in specs.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if let Some(path) = spec.strip_prefix("category:") {
            if let Some(path) = category::parse_category(path) {
                for app in apps
                    .iter()
                    .filter(|a| category::contains(&path, &a.category))
                {
                    push(app, app.id.clone());
                }
            }
            continue;
        }
        let profile = spec.strip_prefix("profile:");
        let key = if let Some(key) = profile {
            let Some(profile) = cfg.profiles.get(key) else {
                continue;
            };
            profile.app_id.as_str()
        } else {
            spec
        };
        if let Some(app) = apps.iter().find(|a| a.matches_id(key)) {
            push(
                app,
                if profile.is_some() {
                    spec.into()
                } else {
                    app.id.clone()
                },
            );
        } else {
            let mut named = apps.iter().filter(|a| a.matches_name(key));
            if profile.is_some() {
                if let Some(app) = named.next()
                    && named.next().is_none()
                {
                    push(app, spec.into());
                }
            } else {
                for app in named {
                    push(app, app.id.clone());
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use pylaios_core::AppSourceKind;

    fn app(id: &str, category: &str, hidden: bool) -> AppEntry {
        AppEntry {
            id: id.into(),
            name: id.into(),
            pinyin_full: String::new(),
            pinyin_abbr: String::new(),
            exec_path: id.into(),
            aumid: None,
            source: AppSourceKind::Manual,
            default_args: vec![],
            working_dir: None,
            icon_location: None,
            aliases: vec![],
            hidden,
            category: category.into(),
            category_manual: true,
            updated_at: 0,
        }
    }

    #[test]
    fn category_expansion_is_dynamic_visible_ordered_and_unique() {
        let mut apps = [
            app("app:a", "浏览器", false),
            app("app:b", "浏览器/工作", false),
            app("app:c", "浏览器/工作", true),
            app("app:d", "浏览器扩展", false),
        ];
        let cfg: PylaiosConfig =
            toml::from_str("[profiles.dev]\napp_id='app:b'\nlabel='dev'").unwrap();
        let specs = [
            "profile:dev".into(),
            "app:app:b".into(),
            "category:浏览器".into(),
            "app:a".into(),
        ];
        let ids = |apps: &[AppEntry], specs: &[String]| {
            expand_candidates(&cfg, apps, specs)
                .into_iter()
                .map(|(_, id)| id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&apps, &specs), ["profile:dev", "app:b", "app:a"]);
        apps[0].category = "浏览器/工作".into();
        assert_eq!(
            ids(&apps, &["category:浏览器/工作".into()]),
            ["app:a", "app:b"]
        );
        assert!(ids(&apps, &["category:无".into()]).is_empty());
    }
}
