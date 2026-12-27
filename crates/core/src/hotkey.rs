/// 校验用户填写的全局快捷键文本（如 `Alt+Shift+O`、`Ctrl+Alt+F1`）。
///
/// 规则：至少包含一个修饰键（Ctrl/Control/Alt/Option/Shift/Super/Cmd/Command）与且仅一个主键，
/// 主键必须位于末尾；该格式与 `global-hotkey` 的 `HotKey::from_str` 兼容。
pub fn validate_hotkey(raw: &str) -> Result<(), &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("全局快捷键不能为空");
    }
    let tokens: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    if tokens.iter().any(|t| t.is_empty()) {
        return Err("快捷键格式无效，示例：Alt+Shift+O");
    }
    let mut modifiers = 0usize;
    let mut key: Option<&str> = None;
    for (idx, token) in tokens.iter().enumerate() {
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" | "alt" | "option" | "shift" | "super" | "cmd" | "command" => {
                modifiers += 1;
            }
            _ => {
                if key.is_some() {
                    return Err("快捷键只能包含一个主键");
                }
                if idx != tokens.len() - 1 {
                    return Err("主键必须放在最后，例如 Alt+Shift+O");
                }
                key = Some(token);
            }
        }
    }
    if modifiers == 0 {
        return Err("快捷键至少需要一个修饰键（Ctrl/Alt/Shift）");
    }
    if key.is_none() {
        return Err("快捷键缺少主键，例如 Alt+Shift+O");
    }
    // 使用与守护进程注册时相同的 global-hotkey 解析器校验主键名称，避免保存看似合法但实际无法注册的快捷键。
    if trimmed.parse::<global_hotkey::hotkey::HotKey>().is_err() {
        return Err("快捷键主键无效，请使用字母、数字、F1～F24 或常见按键名");
    }
    Ok(())
}

/// 校验修饰键组合配置（如 `Shift`、`Ctrl+Alt`），空字符串表示禁用该修饰键行为。
pub fn validate_modifier_combo(raw: &str) -> Result<(), &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let mut seen = [false; 3];
    for token in trimmed.split('+').map(str::trim) {
        if token.is_empty() {
            return Err("修饰键组合格式无效，示例：Ctrl+Shift");
        }
        let slot = match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => 0,
            "alt" | "option" => 1,
            "shift" => 2,
            _ => return Err("不支持的修饰键，仅支持 Ctrl / Alt / Shift 组合"),
        };
        if seen[slot] {
            return Err("修饰键组合中存在重复按键");
        }
        seen[slot] = true;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_common_combinations_and_rejects_malformed_ones() {
        assert!(validate_hotkey("Alt+O").is_ok());
        assert!(validate_hotkey("Alt + Shift + O").is_ok());
        assert!(validate_hotkey("Ctrl+Alt+F1").is_ok());
        assert!(validate_hotkey("").is_err());
        assert!(validate_hotkey("O").is_err());
        assert!(validate_hotkey("Alt+Shift").is_err());
        assert!(validate_hotkey("Alt+Shift+O+P").is_err());
        assert!(validate_hotkey("Alt++O").is_err());
        assert!(validate_hotkey("Alt+Shift+NotAKey").is_err());
        assert!(validate_modifier_combo("Shift").is_ok());
        assert!(validate_modifier_combo("Ctrl+Alt").is_ok());
        assert!(validate_modifier_combo("").is_ok());
        assert!(validate_modifier_combo("Ctrl+Meta").is_err());
        assert!(validate_modifier_combo("Ctrl++Alt").is_err());
        assert!(validate_modifier_combo("Ctrl+Ctrl").is_err());
    }
}