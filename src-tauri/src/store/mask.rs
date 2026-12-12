//! 入库遮蔽（design.md D9）：写库之前遮蔽解析结果里的疑似密钥。
//!
//! 复用 `security` 的遮蔽规则；与工具页读取文件时一样，是尽力而为，不是安全边界。

use std::path::Path;

use serde_json::Value;

use crate::security::{is_config_file, is_sensitive_key, mask_text, MASK};
use crate::trace::model::{Action, TraceSession};

/// 遮蔽解析结果里的文本，返回遮蔽处数。路径、标识、模型名、文件触达和诊断不遮蔽。
pub fn mask_session(session: &mut TraceSession) -> u32 {
    let mut n = mask_opt(&mut session.title, true);
    for turn in &mut session.turns {
        n += mask_opt(&mut turn.user_text, true);
        n += mask_opt(&mut turn.assistant_text, true);
        for action in &mut turn.actions {
            let key_rules = action_key_rules(action);
            n += mask_opt(&mut action.output, key_rules);
            n += mask_json(&mut action.input, key_rules);
        }
    }
    n
}

/// 是否启用按键名遮蔽（D9）：有文件触达的动作按目标文件判断，与工具页读取这个文件时一致；
/// 其余动作（命令、MCP 等）一律启用。
fn action_key_rules(action: &Action) -> bool {
    if action.file_touches.is_empty() {
        return true;
    }
    action.file_touches.iter().any(|t| is_config_file(Path::new(&t.path)))
}

fn mask_opt(text: &mut Option<String>, key_rules: bool) -> u32 {
    match text {
        Some(t) => mask_string(t, key_rules),
        None => 0,
    }
}

fn mask_string(text: &mut String, key_rules: bool) -> u32 {
    let (masked, n) = mask_text(text, key_rules);
    if n > 0 {
        *text = masked;
    }
    n as u32
}

/// 逐个遮蔽 JSON 里的字符串值；键名是敏感键名的，整个值换成遮蔽标记。结构保持有效。
/// 敏感键名下的空字符串、布尔值和 null 不算密钥，原样保留。
pub fn mask_json(value: &mut Value, key_rules: bool) -> u32 {
    match value {
        Value::String(s) => mask_string(s, key_rules),
        Value::Array(items) => items.iter_mut().map(|v| mask_json(v, key_rules)).sum(),
        Value::Object(map) => {
            let mut n = 0;
            for (key, v) in map.iter_mut() {
                let secret_like = match v {
                    Value::String(s) => !s.is_empty() && s != MASK,
                    Value::Number(_) => true,
                    _ => false,
                };
                if is_sensitive_key(key) && secret_like {
                    *v = Value::String(MASK.to_string());
                    n += 1;
                } else {
                    n += mask_json(v, key_rules);
                }
            }
            n
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::MASK;
    use serde_json::json;

    /// 测试用的虚构令牌，在运行时拼出来，源码里不出现完整的令牌形态。
    pub(crate) fn fake_token() -> String {
        format!("gh{}_{}{}", "p", "abcdefghijklmnopqrstuvwxyz", "0123")
    }

    #[test]
    fn sensitive_keys_are_replaced_whole_and_structure_stays_valid() {
        let mut v = json!({
            "command": "ls",
            "password": "pw-value-1",
            "nested": { "apiKey": 12345, "list": [ { "client_secret": "s-2" }, "plain" ] },
            "empty_token": "",
            "flag_token": true
        });
        let n = mask_json(&mut v, false);
        assert_eq!(n, 3);
        assert_eq!(v["password"], json!(MASK));
        assert_eq!(v["nested"]["apiKey"], json!(MASK));
        assert_eq!(v["nested"]["list"][0]["client_secret"], json!(MASK));
        assert_eq!(v["nested"]["list"][1], json!("plain"));
        assert_eq!(v["command"], json!("ls"));
        assert_eq!(v["empty_token"], json!(""), "空值不算密钥");
        assert_eq!(v["flag_token"], json!(true));
        serde_json::from_str::<Value>(&v.to_string()).unwrap();
    }

    #[test]
    fn string_values_are_masked_by_text_rules() {
        let token = fake_token();
        let mut v = json!({ "command": format!("curl -H 'Authorization: Bearer {}' x", token), "n": 1 });
        assert!(mask_json(&mut v, false) >= 1);
        assert!(!v.to_string().contains(&token));
        // 按键名规则只在 key_rules 为真时作用于字符串内部
        let mut off = json!({ "command": "export API_TOKEN=plainvalue123" });
        assert_eq!(mask_json(&mut off, false), 0);
        let mut on = json!({ "command": "export API_TOKEN=plainvalue123" });
        assert_eq!(mask_json(&mut on, true), 1);
        assert!(!on.to_string().contains("plainvalue123"));
    }
}
