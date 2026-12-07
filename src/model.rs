//! Pure data model and symbol helpers. No host calls live in this module.

use openidea_plugin::Error;
use serde::{Deserialize, Serialize};

/// Keep batch quote URLs short and the panel responsive.
pub const MAX_WATCH: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WatchItem {
    /// Tencent-style symbol: sh600519 / sz000001 / bj430047 / hk00700 / usAAPL.
    pub symbol: String,
    /// Optional display alias entered by the user.
    pub alias: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    pub symbol: String,
    pub name: String,
    pub price: Option<f64>,
    pub prev_close: Option<f64>,
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub change: Option<f64>,
    pub change_pct: Option<f64>,
    /// Raw volume as reported by the source: lots for A-shares, shares for HK/US.
    pub volume: Option<f64>,
    /// Raw turnover in the source currency.
    pub turnover: Option<f64>,
    /// Source timestamp, already formatted for display.
    pub time_text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Unix seconds when the plugin fetched this frame.
    pub fetched_at: i64,
    pub source: String,
    pub quotes: Vec<Quote>,
}

/// Accept explicit Tencent codes and bare 6-digit A-share codes.
/// Anything else is a search keyword and must not reach this function.
pub fn normalize(input: &str) -> Result<String, Error> {
    let raw = input.trim();
    let lower = raw.to_ascii_lowercase();

    if let Ok(code) = parse_market_code(&lower) {
        return Ok(code);
    }

    if raw.len() == 6 && raw.bytes().all(|b| b.is_ascii_digit()) {
        let market = match raw.as_bytes()[0] {
            b'6' | b'9' => "sh",
            b'4' | b'8' => "bj",
            _ => "sz",
        };
        return Ok(format!("{market}{raw}"));
    }

    Err(Error::Invalid(format!("无法识别股票代码：{input}")))
}

fn parse_market_code(lower: &str) -> Result<String, Error> {
    for prefix in ["sh", "sz", "bj"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if rest.len() == 6 && rest.bytes().all(|b| b.is_ascii_digit()) {
                return Ok(format!("{prefix}{rest}"));
            }
        }
    }
    if let Some(rest) = lower.strip_prefix("hk") {
        if rest.len() == 5 && rest.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(format!("hk{rest}"));
        }
    }
    if let Some(rest) = lower.strip_prefix("us") {
        let valid = !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.');
        if valid {
            return Ok(format!("us{}", rest.to_ascii_uppercase()));
        }
    }
    Err(Error::Invalid("not a market code".to_string()))
}

pub fn market_of(symbol: &str) -> &str {
    if symbol.len() >= 2 { &symbol[..2] } else { "" }
}

pub fn precision_of(symbol: &str) -> usize {
    if market_of(symbol) == "hk" { 3 } else { 2 }
}

pub fn volume_unit(symbol: &str) -> &'static str {
    if market_of(symbol) == "sh" || market_of(symbol) == "sz" || market_of(symbol) == "bj" {
        "手"
    } else {
        "股"
    }
}

/// `20261207142522` -> `2026-12-07 14:25:22`; HK/US already carry a
/// human-readable timestamp and are passed through unchanged.
pub fn format_time(raw: &str) -> String {
    let raw = raw.trim();
    if raw.len() == 14 && raw.bytes().all(|b| b.is_ascii_digit()) {
        format!(
            "{}-{}-{} {}:{}:{}",
            &raw[0..4],
            &raw[4..6],
            &raw[6..8],
            &raw[8..10],
            &raw[10..12],
            &raw[12..14]
        )
    } else {
        raw.to_string()
    }
}

pub fn quote_url(symbol: &str) -> String {
    let code = match market_of(symbol) {
        "hk" => format!("HK{}", &symbol[2..]),
        "us" => format!("US_{}", &symbol[2..]),
        _ if symbol.len() == 8 => symbol[2..].to_string(),
        _ => symbol.to_string(),
    };
    format!("https://stockpage.10jqka.com.cn/{code}/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_explicit_and_bare_codes() {
        assert_eq!(normalize("SH600519").unwrap(), "sh600519");
        assert_eq!(normalize("600519").unwrap(), "sh600519");
        assert_eq!(normalize("000001").unwrap(), "sz000001");
        assert_eq!(normalize("430047").unwrap(), "bj430047");
        assert_eq!(normalize("hk00700").unwrap(), "hk00700");
        assert_eq!(normalize("usAAPL").unwrap(), "usAAPL");
        assert!(normalize("us aapl").unwrap_err().to_string().contains("无法识别"));
    }

    #[test]
    fn formats_source_timestamps() {
        assert_eq!(format_time("20261207142522"), "2026-12-07 14:25:22");
        assert_eq!(format_time("2026/12/07 14:10:18"), "2026/12/07 14:10:18");
    }

    #[test]
    fn derives_display_hints_from_market() {
        assert_eq!(precision_of("hk00700"), 3);
        assert_eq!(precision_of("sh600519"), 2);
        assert_eq!(volume_unit("sz000001"), "手");
        assert_eq!(volume_unit("usAAPL"), "股");
    }

    #[test]
    fn quote_url_uses_10jqka() {
        assert_eq!(quote_url("sh600519"), "https://stockpage.10jqka.com.cn/600519/");
        assert_eq!(quote_url("sz000001"), "https://stockpage.10jqka.com.cn/000001/");
        assert_eq!(quote_url("bj430047"), "https://stockpage.10jqka.com.cn/430047/");
        assert_eq!(quote_url("hk00700"), "https://stockpage.10jqka.com.cn/HK00700/");
        assert_eq!(quote_url("usAAPL"), "https://stockpage.10jqka.com.cn/US_AAPL/");
    }
}
