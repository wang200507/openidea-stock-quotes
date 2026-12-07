//! Parser for `https://qt.gtimg.cn/q=...`.
//!
//! The endpoint returns one `v_<symbol>="field~field~...";` statement per
//! symbol, encoded as GBK. Field positions were verified against live
//! responses on 2026-12-07 for A-shares, HK and US listings.

use crate::model::{Quote, format_time};
use encoding_rs::GBK;

const F_NAME: usize = 1;
const F_PRICE: usize = 3;
const F_PREV_CLOSE: usize = 4;
const F_OPEN: usize = 5;
const F_TIME: usize = 30;
const F_CHANGE: usize = 31;
const F_CHANGE_PCT: usize = 32;
const F_HIGH: usize = 33;
const F_LOW: usize = 34;
/// HK/US repeat volume here; A-shares report volume at index 6.
const F_VOLUME_GLOBAL: usize = 36;
const F_TURNOVER_GLOBAL: usize = 37;
const F_VOLUME_A: usize = 6;
const MIN_FIELDS: usize = 38;

fn num(field: Option<&str>) -> Option<f64> {
    let field = field?.trim();
    if field.is_empty() || field == "-" {
        return None;
    }
    field.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn is_a_share(symbol: &str) -> bool {
    matches!(&symbol[..symbol.len().min(2)], "sh" | "sz" | "bj")
}

/// Parse every usable statement. A malformed statement is skipped rather than
/// failing the whole frame; an entirely unusable body is an error so callers
/// keep the previous good snapshot.
pub fn parse_tencent(bytes: &[u8]) -> Result<Vec<Quote>, String> {
    let (text, _, _) = GBK.decode(bytes);
    let mut quotes = Vec::new();

    for statement in text.split(';') {
        let statement = statement.trim();
        if statement.is_empty() {
            continue;
        }
        let Some((key, value)) = statement.split_once('=') else { continue };
        let Some(symbol) = key.trim().strip_prefix("v_").map(str::trim) else { continue };
        if !symbol.starts_with("sh") && !symbol.starts_with("sz") && !symbol.starts_with("bj")
            && !symbol.starts_with("hk") && !symbol.starts_with("us")
        {
            continue;
        }
        let fields: Vec<&str> = value.trim().trim_matches('"').split('~').collect();
        if fields.len() < MIN_FIELDS {
            continue;
        }

        let volume_at = if is_a_share(symbol) { F_VOLUME_A } else { F_VOLUME_GLOBAL };
        quotes.push(Quote {
            symbol: symbol.to_string(),
            name: fields[F_NAME].trim().to_string(),
            price: num(fields.get(F_PRICE).copied()),
            prev_close: num(fields.get(F_PREV_CLOSE).copied()),
            open: num(fields.get(F_OPEN).copied()),
            high: num(fields.get(F_HIGH).copied()),
            low: num(fields.get(F_LOW).copied()),
            change: num(fields.get(F_CHANGE).copied()),
            change_pct: num(fields.get(F_CHANGE_PCT).copied()),
            volume: num(fields.get(volume_at).copied()),
            turnover: num(fields.get(F_TURNOVER_GLOBAL).copied()),
            time_text: format_time(fields.get(F_TIME).copied().unwrap_or("")),
        });
    }

    if quotes.is_empty() {
        return Err("行情响应中没有可用数据".into());
    }
    Ok(quotes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gbk(s: &str) -> Vec<u8> {
        let (bytes, _, _) = GBK.encode(s);
        bytes.into_owned()
    }

    fn frame(symbol: &str, fields: &[(usize, &str)]) -> String {
        let mut all = vec![""; MIN_FIELDS + 1];
        for (index, value) in fields {
            all[*index] = value;
        }
        format!("v_{symbol}=\"{}\";", all.join("~"))
    }

    fn common() -> Vec<(usize, &'static str)> {
        vec![
            (F_NAME, "贵州茅台"),
            (F_PRICE, "1529.50"),
            (F_PREV_CLOSE, "1513.00"),
            (F_OPEN, "1518.00"),
            (F_VOLUME_A, "33969"),
            (F_TIME, "20261207142449"),
            (F_CHANGE, "16.50"),
            (F_CHANGE_PCT, "1.09"),
            (F_HIGH, "1530.00"),
            (F_LOW, "1507.50"),
            (F_TURNOVER_GLOBAL, "516847"),
        ]
    }

    #[test]
    fn parses_a_share_fields() {
        let body = gbk(&frame("sh600519", &common()));
        let q = parse_tencent(&body).unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].name, "贵州茅台");
        assert_eq!(q[0].price, Some(1529.5));
        assert_eq!(q[0].change_pct, Some(1.09));
        assert_eq!(q[0].volume, Some(33_969.0));
        assert_eq!(q[0].time_text, "2026-12-07 14:24:49");
    }

    #[test]
    fn parses_hk_and_us_with_global_volume_index() {
        let mut hk = common();
        hk.push((F_VOLUME_GLOBAL, "14082603.0"));
        hk.push((F_TIME, "2026/12/07 14:10:18"));
        let mut us = common();
        us.push((F_VOLUME_GLOBAL, "34402411"));
        us.push((F_TIME, "2026-12-04 16:00:01"));

        let body = gbk(&format!("{}{}", frame("hk00700", &hk), frame("usAAPL", &us)));
        let q = parse_tencent(&body).unwrap();
        assert_eq!(q.len(), 2);
        assert_eq!(q[0].symbol, "hk00700");
        assert_eq!(q[0].volume, Some(14_082_603.0));
        assert_eq!(q[0].time_text, "2026/12/07 14:10:18");
        assert_eq!(q[1].symbol, "usAAPL");
        assert_eq!(q[1].volume, Some(34_402_411.0));
    }

    #[test]
    fn skips_bad_statements_and_rejects_empty_frames() {
        let body = gbk("garbage;v_sh600519=\"1~x\";v_zz000001=\"1~坏代码\";");
        assert!(parse_tencent(&body).is_err());
    }

    #[test]
    fn missing_numbers_become_none() {
        let body = gbk(&frame("sh600519", &[(F_NAME, "停牌股"), (F_TIME, "20261207150000")]));
        let q = parse_tencent(&body).unwrap();
        assert_eq!(q[0].price, None);
        assert_eq!(q[0].volume, None);
        assert_eq!(q[0].name, "停牌股");
    }
}
