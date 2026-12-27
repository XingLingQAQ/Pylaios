/// 解析类似 `512B` / `10KB` / `20MB` / `2GiB` 的文件大小阈值（严格无溢出）。
///
/// 供配置保存校验（`core`）与路由求值 / 诊断（`router`）共用，保证两处语义一致。
pub fn parse_size_threshold(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let split_idx = trimmed
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(trimmed.len());
    let num_part = &trimmed[..split_idx];
    let unit_part = trimmed[split_idx..].trim().to_ascii_uppercase();
    if num_part.is_empty() {
        return None;
    }
    let base: u64 = num_part.parse().ok()?;
    let multiplier: u64 = match unit_part.as_str() {
        "" | "B" => 1,
        "K" | "KB" | "KIB" => 1024,
        "M" | "MB" | "MIB" => 1024 * 1024,
        "G" | "GB" | "GIB" => 1024 * 1024 * 1024,
        "T" | "TB" | "TIB" => 1024u64 * 1024 * 1024 * 1024,
        _ => return None,
    };
    base.checked_mul(multiplier)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}