//! 长度预算、截断、时间和游标（design D4）：纯函数，不碰库。

use serde_json::Value;

/// 每个响应的文本上限（Unicode 标量值），按最终序列化后的 JSON 文本度量。
pub const MAX_RESPONSE_CHARS: usize = 8000;
/// 用户文本、助手文本、动作输入输出、摘要的字符上限。
pub const FIELD_CHARS: usize = 1500;
/// 路径、标题、工具名的字符上限。
pub const SHORT_CHARS: usize = 500;
/// 一个轮次最多输出的动作数。
pub const MAX_ACTIONS: usize = 8;
pub const DEFAULT_LIMIT: u32 = 10;
pub const MAX_LIMIT: u32 = 20;
/// 预算收缩的最大级数：字段上限每级减半，`FIELD_CHARS >> 12` 为 0。
pub const MAX_SHRINK: u32 = 12;

/// 解析时间参数：RFC 3339，或 `YYYY-MM-DD`（UTC 0 点）。返回毫秒。
pub fn parse_time(s: &str) -> Result<i64, String> {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return Ok(dt.timestamp_millis());
    }
    match chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        Ok(d) if s.len() == 10 => Ok(d.and_hms_opt(0, 0, 0).map(|t| t.and_utc().timestamp_millis()).unwrap_or(0)),
        _ => Err("时间要写成 RFC 3339（如 2026-12-14T08:00:00Z）或 YYYY-MM-DD".to_string()),
    }
}

/// 毫秒转 RFC 3339（UTC，毫秒精度，`Z` 结尾）。
pub fn format_time(ms: i64) -> String {
    match chrono::DateTime::from_timestamp_millis(ms) {
        Some(dt) => dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        None => String::new(),
    }
}

/// 按字符数截断；超过上限时附“…[已截断，原文共 N 字符]”。返回文本和是否被截断。
/// 按 `char_indices` 找边界，不会在多字节字符中间切开。
pub fn truncate(s: &str, max: usize) -> (String, bool) {
    match s.char_indices().nth(max) {
        None => (s.to_string(), false),
        Some((byte, _)) => (format!("{}…[已截断，原文共 {} 字符]", &s[..byte], s.chars().count()), true),
    }
}

/// 对已经在 SQL 里截过的文本（`text` 至多上限加一个字符，`chars` 是原文的字符数）做同样的处理。
pub fn truncate_prefix(text: &str, original_chars: usize, max: usize) -> (String, bool) {
    if original_chars <= max {
        return (text.to_string(), false);
    }
    let end = text.char_indices().nth(max).map_or(text.len(), |(b, _)| b);
    (format!("{}…[已截断，原文共 {} 字符]", &text[..end], original_chars), true)
}

/// 游标里解出的内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub offset: i64,
    /// `read_session` 用：第一页解析出的来源文件路径
    pub extra: Option<String>,
}

const CURSOR_VERSION: u32 = 1;

/// FNV-1a 64 位：实现固定，游标在不同版本的程序之间不会因为哈希变了而失效。
fn fnv1a(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for b in *part {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// 请求指纹：工具名加归一化后的参数（不含 `limit` 和 `cursor`）。
pub fn fingerprint(tool: &str, normalized_args: &str) -> u64 {
    fnv1a(&[tool.as_bytes(), &[0], normalized_args.as_bytes()])
}

pub fn encode_cursor(fingerprint: u64, offset: i64, extra: Option<&str>) -> String {
    encode_cursor_with_version(CURSOR_VERSION, fingerprint, offset, extra)
}

fn encode_cursor_with_version(version: u32, fingerprint: u64, offset: i64, extra: Option<&str>) -> String {
    let extra = match extra {
        Some(e) => format!("+{e}"),
        None => "-".to_string(),
    };
    let body = format!("{version}:{offset}:{fingerprint:016x}:{extra}");
    let payload = format!("{version}:{:016x}:{offset}:{fingerprint:016x}:{extra}", fnv1a(&[body.as_bytes()]));
    payload.bytes().map(|b| format!("{b:02x}")).collect()
}

pub fn decode_cursor(s: &str, fingerprint: u64) -> Result<Cursor, String> {
    let bad = || "游标无效，请从第一页重新查询".to_string();
    if s.is_empty() || !s.len().is_multiple_of(2) || !s.is_ascii() {
        return Err(bad());
    }
    let bytes: Option<Vec<u8>> = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect();
    let text = String::from_utf8(bytes.ok_or_else(bad)?).map_err(|_| bad())?;
    let mut parts = text.splitn(5, ':');
    let (version, check, offset, fp, extra) = match (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(a), Some(b), Some(c), Some(d), Some(e)) => (a, b, c, d, e),
        _ => return Err(bad()),
    };
    if version != CURSOR_VERSION.to_string() {
        return Err(bad());
    }
    let body = format!("{version}:{offset}:{fp}:{extra}");
    if format!("{:016x}", fnv1a(&[body.as_bytes()])) != check || fp != format!("{fingerprint:016x}") {
        return Err(bad());
    }
    let offset: i64 = offset.parse().map_err(|_| bad())?;
    if offset < 0 {
        return Err(bad());
    }
    let extra = match extra.strip_prefix('+') {
        Some(e) => Some(e.to_string()),
        None if extra == "-" => None,
        None => return Err(bad()),
    };
    Ok(Cursor { offset, extra })
}

/// 序列化后的字符数。
pub fn json_chars(v: &Value) -> usize {
    v.to_string().chars().count()
}

/// 按预算放条目：`render(条目, 收缩级数)` 给出该条目在这个级数下的 JSON；
/// 序列化后的长度累加（每条另加一个逗号），超过 `budget - overhead` 就停；一页至少放一条，
/// 第一条放不下时逐级收缩，到最大级数仍放不下也放进去（保证翻页向前）。返回放进去的条目。
pub fn fit_page<T>(items: &[T], overhead: usize, budget: usize, render: impl Fn(&T, u32) -> Value) -> Vec<Value> {
    let available = budget.saturating_sub(overhead);
    let mut out: Vec<Value> = Vec::new();
    let mut used = 0usize;
    for item in items {
        let mut placed = false;
        for level in 0..=MAX_SHRINK {
            let v = render(item, level);
            let len = json_chars(&v) + 1;
            if used + len <= available || (out.is_empty() && level == MAX_SHRINK) {
                used += len;
                out.push(v);
                placed = true;
                break;
            }
            if !out.is_empty() {
                break;
            }
        }
        if !placed {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn times_parse_in_both_forms_and_reject_garbage() {
        assert_eq!(parse_time("2026-12-14"), Ok(1_797_206_400_000));
        assert_eq!(parse_time("2026-12-14T00:00:00Z"), Ok(1_797_206_400_000));
        assert_eq!(parse_time("2026-12-14T08:00:00+08:00"), Ok(1_797_206_400_000));
        assert_eq!(parse_time("2026-12-14T00:00:00.250Z"), Ok(1_797_206_400_250));
        assert_eq!(parse_time("1970-01-01"), Ok(0));
        for bad in ["", "yesterday", "2026-13-01", "2026-02-30", "2026/12/14", "2026-12-14 00:00:00", "1797206400000", " 2026-12-14"] {
            assert!(parse_time(bad).is_err(), "{bad:?} 应当解析失败");
        }
    }

    #[test]
    fn times_format_as_utc_rfc3339() {
        assert_eq!(format_time(1_797_206_400_250), "2026-12-14T00:00:00.250Z");
        assert_eq!(format_time(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(parse_time(&format_time(1_797_206_400_250)), Ok(1_797_206_400_250));
    }

    #[test]
    fn truncation_works_on_characters_not_bytes() {
        assert_eq!(truncate("短文本", 10), ("短文本".to_string(), false));
        let (t, cut) = truncate("你好世界你好世界", 3);
        assert!(cut);
        assert_eq!(t, "你好世…[已截断，原文共 8 字符]");
        // emoji（4 字节）和组合字符都不会在中间切开
        let (t, cut) = truncate("😀😀😀😀", 2);
        assert!(cut && t.starts_with("😀😀…"), "{t}");
        let (t, _) = truncate("e\u{301}e\u{301}e\u{301}", 4);
        assert!(t.chars().count() > 4);
        // 恰好等于上限不截断
        assert_eq!(truncate("abc", 3), ("abc".to_string(), false));
        assert_eq!(truncate("", 0), (String::new(), false));
        assert!(truncate("a", 0).1);
    }

    #[test]
    fn truncating_a_prefix_uses_the_original_length() {
        // SQL 里已截到上限加一个字符：text 有 4 个字符，原文 9000
        let (t, cut) = truncate_prefix("abcd", 9000, 3);
        assert!(cut);
        assert_eq!(t, "abc…[已截断，原文共 9000 字符]");
        assert_eq!(truncate_prefix("abc", 3, 3), ("abc".to_string(), false));
        assert_eq!(truncate_prefix("", 0, 3), (String::new(), false));
    }

    #[test]
    fn cursors_round_trip_and_reject_foreign_or_damaged_ones() {
        let fp = fingerprint("search", r#"{"query":"x"}"#);
        let c = encode_cursor(fp, 20, None);
        assert_eq!(decode_cursor(&c, fp), Ok(Cursor { offset: 20, extra: None }));
        let c2 = encode_cursor(fp, 3, Some("C:/a:b/会话.jsonl"));
        assert_eq!(decode_cursor(&c2, fp), Ok(Cursor { offset: 3, extra: Some("C:/a:b/会话.jsonl".into()) }));
        // 指纹不同（来自另一次查询）
        assert!(decode_cursor(&c, fingerprint("search", r#"{"query":"y"}"#)).is_err());
        assert!(decode_cursor(&c, fingerprint("list_projects", r#"{"query":"x"}"#)).is_err());
        // 被篡改、不是游标、版本不对、负偏移
        let mut chars: Vec<char> = c.chars().collect();
        let last = chars.len() - 1;
        chars[last] = if chars[last] == '0' { '1' } else { '0' };
        assert!(decode_cursor(&chars.into_iter().collect::<String>(), fp).is_err());
        for bad in ["", "zz", "not a cursor", "00", "ffffffff"] {
            assert!(decode_cursor(bad, fp).is_err(), "{bad:?}");
        }
        let neg = encode_cursor(fp, -1, None);
        assert!(decode_cursor(&neg, fp).is_err(), "负偏移不是合法游标");
        let old = encode_cursor_with_version(2, fp, 5, None);
        assert!(decode_cursor(&old, fp).is_err(), "版本号不对");
    }

    #[test]
    fn a_cursor_with_a_changed_offset_fails_the_checksum() {
        // 指纹没动、只改偏移：只有校验和能发现
        let fp = fingerprint("search", "{}");
        let hex = encode_cursor(fp, 20, None);
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let text = String::from_utf8(bytes).unwrap();
        let forged = text.replacen(":20:", ":90:", 1);
        assert_ne!(forged, text);
        let forged_hex: String = forged.bytes().map(|b| format!("{b:02x}")).collect();
        assert!(decode_cursor(&forged_hex, fp).is_err());
        assert!(decode_cursor(&hex, fp).is_ok());
    }

    /// 序列化后恰好 100 个字符的条目，与收缩级数无关。
    fn hundred(_: &usize, _: u32) -> Value {
        json!({ "t": "a".repeat(92) })
    }

    #[test]
    fn each_item_counts_its_separating_comma() {
        assert_eq!(json_chars(&hundred(&0, 0)), 100);
        // 每条 100 加一个逗号 = 101：300 的预算只放得下 2 条
        assert_eq!(fit_page(&[0, 1, 2, 3], 0, 300, hundred).len(), 2);
        assert_eq!(fit_page(&[0, 1, 2, 3], 0, 303, hundred).len(), 3);
    }

    #[test]
    fn the_page_stops_at_the_first_item_that_does_not_fit_instead_of_skipping_it() {
        // 第二条放不下，第三条很小：不能跳过第二条去放第三条，否则翻页会漏掉第二条
        let items = vec!["a".to_string(), "b".repeat(1400), "c".to_string()];
        let page = fit_page(&items, 0, 400, render);
        assert_eq!(page.len(), 1);
    }

    #[test]
    fn a_prefix_that_is_shorter_than_the_original_is_still_marked_truncated() {
        let (t, cut) = truncate_prefix("abc", 9000, 3);
        assert!(cut);
        assert!(t.ends_with("原文共 9000 字符]"));
    }

    #[test]
    fn fingerprints_depend_on_tool_and_arguments_and_are_stable() {
        assert_eq!(fingerprint("a", "b"), fingerprint("a", "b"));
        assert_ne!(fingerprint("a", "b"), fingerprint("b", "a"));
        assert_ne!(fingerprint("ab", ""), fingerprint("a", "b"));
        // 固定值：换了哈希实现游标会失效，这里钉住
        assert_eq!(fingerprint("search", "{}"), 0x696f_7c82_2b0a_8657);
    }

    /// 一条按收缩级数缩短的条目：字符串字段的上限是 `FIELD_CHARS >> 级数`。
    #[allow(clippy::ptr_arg)] // fit_page 的条目类型是 String，闭包参数必须是 &String
    fn render(text: &String, level: u32) -> Value {
        let (t, cut) = truncate(text, FIELD_CHARS >> level);
        json!({ "text": t, "truncated": cut })
    }

    #[test]
    fn the_budget_counts_serialized_length_not_raw_length() {
        // 1000 个引号原文 1000 字符，序列化后每个变成 \" 两个字符
        let items: Vec<String> = (0..10).map(|_| "\"".repeat(1000)).collect();
        let page = fit_page(&items, 200, MAX_RESPONSE_CHARS, render);
        assert!(!page.is_empty() && page.len() < items.len());
        let total: usize = page.iter().map(|v| json_chars(v) + 1).sum::<usize>() + 200;
        assert!(total <= MAX_RESPONSE_CHARS, "{total}");
        // 按原文度量会多放：8000 / 1000 个字符约 7 条，按序列化度量约 3 条
        assert!(page.len() <= 3, "{}", page.len());
    }

    #[test]
    fn control_characters_and_newlines_stay_within_the_budget() {
        let items: Vec<String> = vec![format!("{}\n\t\u{1}\"\\", "行\n".repeat(700)); 6];
        let page = fit_page(&items, 100, MAX_RESPONSE_CHARS, render);
        assert!(page.len() >= 2);
        let whole = serde_json::to_string(&Value::Array(page.clone())).unwrap();
        assert!(whole.chars().count() + 100 <= MAX_RESPONSE_CHARS, "{}", whole.chars().count());
    }

    #[test]
    fn a_single_oversized_item_is_shrunk_and_still_placed() {
        // 一条放不下：逐级收缩直到放下，页里至少一条
        let items = vec!["\"".repeat(5000)];
        let page = fit_page(&items, 7900, MAX_RESPONSE_CHARS, render);
        assert_eq!(page.len(), 1);
        assert!(json_chars(&page[0]) + 1 + 7900 <= MAX_RESPONSE_CHARS, "{}", json_chars(&page[0]));
        assert_eq!(page[0]["truncated"], json!(true));
    }

    #[test]
    fn even_an_impossible_budget_places_one_item_so_paging_moves_forward() {
        let items = vec!["x".repeat(100), "y".repeat(100)];
        let page = fit_page(&items, 10_000, 100, render);
        assert_eq!(page.len(), 1, "放不下也放一条");
        assert!(fit_page::<String>(&[], 0, 100, render).is_empty());
    }

    #[test]
    fn paging_by_the_budget_neither_repeats_nor_skips() {
        let items: Vec<String> = (0..40).map(|i| format!("{i}:{}", "内容".repeat(300))).collect();
        let mut seen = Vec::new();
        let mut at = 0;
        while at < items.len() {
            let page = fit_page(&items[at..], 150, MAX_RESPONSE_CHARS, render);
            assert!(!page.is_empty());
            for v in &page {
                seen.push(v["text"].as_str().unwrap().split(':').next().unwrap().to_string());
            }
            at += page.len();
        }
        assert_eq!(seen, (0..40).map(|i| i.to_string()).collect::<Vec<_>>());
    }
}
