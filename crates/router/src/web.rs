use crate::{RouteDecision, RouterError, eval::decide};
use pylaios_core::PylaiosConfig;
use url::Url;

pub fn is_web_url(raw: &str) -> bool {
    raw.split_once("://")
        .is_some_and(|(s, _)| s.eq_ignore_ascii_case("https") || s.eq_ignore_ascii_case("http"))
}

fn glob_regex(pattern: &str) -> String {
    let escaped = regex::escape(pattern.trim())
        .replace(r"\*", ".*")
        .replace(r"\?", ".");
    format!("(?i)^{escaped}$")
}

fn matches_glob(pattern: &str, value: &str) -> bool {
    if !pattern.contains(['*', '?']) {
        return pattern.trim().eq_ignore_ascii_case(value);
    }
    regex::Regex::new(&glob_regex(pattern)).is_ok_and(|re| re.is_match(value))
}

/// Only compare the parsed hostname (never credentials, query or path). Keep the
/// original spelling/escaping of every retained query pair and of the fragment.
pub fn evaluate_url_rules(
    cfg: &PylaiosConfig,
    raw: &str,
    shift: bool,
) -> Result<(RouteDecision, String), RouterError> {
    let url = Url::parse(raw).map_err(|_| RouterError::InvalidUrl)?;
    let host = url
        .host_str()
        .filter(|_| is_web_url(raw))
        .ok_or(RouterError::InvalidUrl)?
        .trim_end_matches('.');
    let Some(rule) = cfg
        .url_rules
        .iter()
        .find(|r| r.enabled && r.host_glob.iter().any(|g| matches_glob(g, host)))
    else {
        return Ok((RouteDecision::FallbackPicker, raw.into()));
    };
    let decision = decide(
        &rule.name,
        rule.action,
        rule.target.as_deref(),
        &rule.candidates,
        shift,
        None,
    )?;
    let before_fragment = raw.split_once('#').map_or(raw, |(s, _)| s);
    let Some((base, query)) = before_fragment
        .split_once('?')
        .filter(|_| !rule.strip_query_params.is_empty())
    else {
        return Ok((decision, raw.into()));
    };
    let keys = regex::RegexSet::new(rule.strip_query_params.iter().map(|p| glob_regex(p)))
        .map_err(|_| RouterError::InvalidUrl)?;
    let retained = query
        .split('&')
        .filter(|pair| {
            let Some((key, _)) = url::form_urlencoded::parse(pair.as_bytes()).next() else {
                return true;
            };
            !keys.is_match(&key)
        })
        .collect::<Vec<_>>();
    let mut cleaned = base.to_string();
    if !retained.is_empty() {
        cleaned.push('?');
        cleaned.push_str(&retained.join("&"));
    }
    cleaned.push_str(&raw[before_fragment.len()..]);
    Ok((decision, cleaned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_filters_and_pins_use_host_and_preserve_encoding() {
        for action in ["filter_picker", "pin_picker"] {
            let cfg = toml::from_str(&format!("[[url_rules]]\nname='url'\nhost_glob=['*.example.org']\nstrip_query_params=['utm_*','spm']\naction='{action}'\ncandidates=['profile:x','category:浏览器']")).unwrap();
            let (result, url) = evaluate_url_rules(
                &cfg,
                "https://a.EXAMPLE.org:8080/x?utm_a=1&k=%2F%20&spm=3#x?y",
                false,
            )
            .unwrap();
            assert_eq!(url, "https://a.EXAMPLE.org:8080/x?k=%2F%20#x?y");
            let candidates = match result {
                RouteDecision::FilterPicker { candidates, .. } if action == "filter_picker" => {
                    candidates
                }
                RouteDecision::PinPicker { candidates, .. } if action == "pin_picker" => candidates,
                _ => panic!("unexpected decision"),
            };
            assert_eq!(candidates, ["profile:x", "category:浏览器"]);
            assert_eq!(
                evaluate_url_rules(&cfg, "https://a.example.org@other.test/", false)
                    .unwrap()
                    .0,
                RouteDecision::FallbackPicker
            );
        }
    }

    #[test]
    fn legacy_url_open_respects_forced_picker() {
        let cfg = toml::from_str(
            "[[url_rules]]\nname='url'\nhost_glob=['example.org']\ntarget='profile:x'",
        )
        .unwrap();
        assert!(matches!(
            evaluate_url_rules(&cfg, "https://example.org", false)
                .unwrap()
                .0,
            RouteDecision::SilentOpen { .. }
        ));
        assert!(matches!(
            evaluate_url_rules(&cfg, "https://example.org", true)
                .unwrap()
                .0,
            RouteDecision::PinPicker {
                forced_by_shift: true,
                ..
            }
        ));
    }
}
