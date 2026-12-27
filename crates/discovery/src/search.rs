use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use pylaios_core::AppEntry;
use pinyin::ToPinyin;

/// 预生成应用名称的中文全拼与首字母索引字符串（纯 ASCII 字符按原样保留小写）。
pub fn build_pinyin_keys(name: &str) -> (String, String) {
    let mut full = String::with_capacity(name.len() * 2);
    let mut abbr = String::with_capacity(name.len());

    let mut prev_sep = true;
    for ch in name.chars() {
        if let Some(py) = ch.to_pinyin() {
            let plain = py.plain();
            full.push_str(plain);
            if let Some(first) = plain.chars().next() {
                abbr.push(first);
            }
            prev_sep = false;
        } else if ch.is_ascii_alphanumeric() {
            let lower = ch.to_ascii_lowercase();
            full.push(lower);
            if prev_sep {
                abbr.push(lower);
            }
            prev_sep = false;
        } else {
            prev_sep = true;
        }
    }

    (full, abbr)
}

#[derive(Debug, Clone)]
pub struct SearchHit<'a> {
    pub app: &'a AppEntry,
    pub score: u32,
}

/// 基于 `nucleo-matcher` 对名称、全拼、拼音首字母和别名进行模糊打分并降序返回。
pub fn fuzzy_search_apps<'a>(apps: &'a [AppEntry], query: &str) -> Vec<SearchHit<'a>> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return apps
            .iter()
            .map(|app| SearchHit { app, score: 0 })
            .collect();
    }

    let mut matcher = Matcher::new(Config::DEFAULT);
    let pattern = Pattern::parse(trimmed, CaseMatching::Ignore, Normalization::Smart);
    let mut buf = Vec::new();

    let mut hits = Vec::new();
    for app in apps {
        let mut best: Option<u32> = None;

        for (candidate, bonus) in [
            (app.name.as_str(), 40u32),
            (app.pinyin_abbr.as_str(), 25u32),
            (app.pinyin_full.as_str(), 15u32),
        ] {
            if candidate.is_empty() {
                continue;
            }
            buf.clear();
            let hay = Utf32Str::new(candidate, &mut buf);
            if let Some(s) = pattern.score(hay, &mut matcher) {
                let total = s.saturating_add(bonus);
                best = Some(best.map_or(total, |prev| prev.max(total)));
            }
        }

        for alias in &app.aliases {
            buf.clear();
            let hay = Utf32Str::new(alias.as_str(), &mut buf);
            if let Some(s) = pattern.score(hay, &mut matcher) {
                let total = s.saturating_add(30);
                best = Some(best.map_or(total, |prev| prev.max(total)));
            }
        }

        if let Some(score) = best {
            hits.push(SearchHit { app, score });
        }
    }

    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.app.name.cmp(&b.app.name))
    });
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use pylaios_core::AppSourceKind;
    use std::path::PathBuf;

    #[test]
    fn builds_chinese_and_ascii_pinyin_keys() {
        let (full, abbr) = build_pinyin_keys("记事本");
        assert_eq!(full, "jishiben");
        assert_eq!(abbr, "jsb");

        let (full2, abbr2) = build_pinyin_keys("Visual Studio Code");
        assert_eq!(full2, "visualstudiocode");
        assert_eq!(abbr2, "vsc");
    }

    #[test]
    fn fuzzy_matches_pinyin_initials_and_name() {
        let (pf1, pa1) = build_pinyin_keys("记事本");
        let (pf2, pa2) = build_pinyin_keys("Visual Studio Code");

        let apps = vec![
            AppEntry {
                id: "1".into(),
                name: "记事本".into(),
                pinyin_full: pf1,
                pinyin_abbr: pa1,
                exec_path: PathBuf::from("notepad.exe"),
                aumid: None,
                source: AppSourceKind::StartMenu,
                default_args: vec![],
                working_dir: None,
                icon_location: None,
                aliases: vec!["txt".into()],
                category: "代码与文本".into(),
                category_manual: false,
                hidden: false,
                updated_at: 0,
            },
            AppEntry {
                id: "2".into(),
                name: "Visual Studio Code".into(),
                pinyin_full: pf2,
                pinyin_abbr: pa2,
                exec_path: PathBuf::from("Code.exe"),
                aumid: None,
                source: AppSourceKind::Registry,
                default_args: vec![],
                working_dir: None,
                icon_location: None,
                aliases: vec!["code".into()],
                category: "代码与文本".into(),
                category_manual: false,
                hidden: false,
                updated_at: 0,
            },
        ];

        let jsb = fuzzy_search_apps(&apps, "jsb");
        assert_eq!(jsb.len(), 1);
        assert_eq!(jsb[0].app.name, "记事本");

        let vsc = fuzzy_search_apps(&apps, "vsc");
        assert_eq!(vsc.len(), 1);
        assert_eq!(vsc[0].app.name, "Visual Studio Code");
    }
}
