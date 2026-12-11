//! 来源时间戳统一成 UTC 毫秒（design.md D6）。

use serde_json::Value;

/// 一个时间戳字段的解析结果。缺失和无效分开，诊断里各自计数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimestampParse {
    /// 自 1970-01-01T00:00:00Z 起的毫秒数。超过毫秒的精度被截断，不四舍五入
    Valid(i64),
    /// 来源里没有这个字段，或它是 `null`
    Missing,
    /// 字段存在，但不是 RFC 3339 字符串
    Invalid,
}

impl TimestampParse {
    /// 缺失和无效都得到 `None`：模型里不用默认值顶替缺失的时间。
    pub fn ms(self) -> Option<i64> {
        match self {
            TimestampParse::Valid(ms) => Some(ms),
            TimestampParse::Missing | TimestampParse::Invalid => None,
        }
    }
}

/// 解析记录里的时间戳字段。`None` 表示记录里没有这个键。
pub fn parse_timestamp_ms(value: Option<&Value>) -> TimestampParse {
    match value {
        None | Some(Value::Null) => TimestampParse::Missing,
        Some(Value::String(text)) => match chrono::DateTime::parse_from_rfc3339(text) {
            // timestamp_millis 对 1970 年之后的时间是向下取整，即截断
            Ok(parsed) => TimestampParse::Valid(parsed.timestamp_millis()),
            Err(_) => TimestampParse::Invalid,
        },
        Some(_) => TimestampParse::Invalid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(v: Value) -> TimestampParse {
        parse_timestamp_ms(Some(&v))
    }

    #[test]
    fn utc_z_suffix() {
        // 2026-01-02T03:04:05.678Z
        assert_eq!(
            parse(json!("2026-01-02T03:04:05.678Z")),
            TimestampParse::Valid(1_767_323_045_678)
        );
    }

    #[test]
    fn offsets_convert_to_the_same_utc_instant() {
        let utc = parse(json!("2026-01-02T03:04:05.678Z"));
        assert_eq!(parse(json!("2026-01-02T11:04:05.678+08:00")), utc);
        assert_eq!(parse(json!("2026-01-01T22:04:05.678-05:00")), utc);
    }

    #[test]
    fn sub_millisecond_precision_is_truncated() {
        assert_eq!(
            parse(json!("2026-01-02T03:04:05.1239Z")),
            TimestampParse::Valid(1_767_323_045_123)
        );
        assert_eq!(
            parse(json!("2026-01-02T03:04:05.999999999Z")),
            TimestampParse::Valid(1_767_323_045_999)
        );
    }

    #[test]
    fn no_fraction_means_zero_milliseconds() {
        assert_eq!(
            parse(json!("2026-01-02T03:04:05Z")),
            TimestampParse::Valid(1_767_323_045_000)
        );
    }

    #[test]
    fn absent_or_null_is_missing() {
        assert_eq!(parse_timestamp_ms(None), TimestampParse::Missing);
        assert_eq!(parse(Value::Null), TimestampParse::Missing);
        assert_eq!(parse_timestamp_ms(None).ms(), None);
    }

    #[test]
    fn non_string_or_unparseable_is_invalid() {
        assert_eq!(parse(json!(1_767_323_045_678_i64)), TimestampParse::Invalid);
        assert_eq!(parse(json!("yesterday")), TimestampParse::Invalid);
        assert_eq!(parse(json!("")), TimestampParse::Invalid);
        assert_eq!(parse(json!("2026-13-40T00:00:00Z")), TimestampParse::Invalid);
        // 没有时区的时间不知道是哪个时刻，不猜
        assert_eq!(parse(json!("2026-01-02T03:04:05")), TimestampParse::Invalid);
        assert_eq!(parse(json!("yesterday")).ms(), None);
    }
}
