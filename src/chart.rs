//! Chart data fetch: daily candlesticks and intraday minute series.
//! Both endpoints live on the already-declared proxy.finance.qq.com host.

use openidea_plugin::{Error, HttpRequest, host};

const CHART_HOST: &str = "proxy.finance.qq.com";

fn kline_url(symbol: &str) -> String {
    format!(
        "https://{CHART_HOST}/ifzqgtimg/appstock/app/kline/kline?param={symbol},day,,,60"
    )
}

fn minute_url(symbol: &str) -> String {
    format!(
        "https://{CHART_HOST}/ifzqgtimg/appstock/app/minute/query?code={symbol}"
    )
}

fn fetch_text(url: &str) -> Result<serde_json::Value, Error> {
    let req = HttpRequest {
        timeout_ms: Some(5000),
        ..HttpRequest::get(url).header("Accept", "application/json")
    };
    let response = host::fetch(&req)?;
    if response.status != 200 {
        return Err(Error::Invalid(format!("HTTP {}", response.status)));
    }
    serde_json::from_slice(&response.body)
        .map_err(|e| Error::Invalid(format!("JSON: {e}")))
}

fn prev_close(root: &serde_json::Value, symbol: &str) -> f64 {
    root.pointer(&format!("/data/{symbol}/qt/{symbol}/4"))
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0)
}

pub fn kline_json(symbol: &str) -> String {
    match fetch_text(&kline_url(symbol)) {
        Err(e) => error_json(symbol, "kline", &e.to_string()),
        Ok(root) => {
            let rows = root
                .pointer(&format!("/data/{symbol}/day"))
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let points: Vec<serde_json::Value> = rows
                .iter()
                .filter_map(|row| {
                    let a = row.as_array()?;
                    let num = |i: usize| a.get(i)?.as_str()?.parse::<f64>().ok();
                    Some(serde_json::json!({
                        "t": a.get(0)?.as_str()?,
                        "o": num(1)?,
                        "c": num(2)?,
                        "h": num(3)?,
                        "l": num(4)?,
                        "v": num(5).unwrap_or(0.0),
                    }))
                })
                .collect();
            chart_json(symbol, "kline", points, prev_close(&root, symbol), None)
        }
    }
}

pub fn minute_json(symbol: &str) -> String {
    match fetch_text(&minute_url(symbol)) {
        Err(e) => error_json(symbol, "minute", &e.to_string()),
        Ok(root) => {
            let rows = root
                .pointer(&format!("/data/{symbol}/data/data"))
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let points: Vec<serde_json::Value> = rows
                .iter()
                .filter_map(|row| {
                    let line = row.as_str()?;
                    let mut it = line.split_whitespace();
                    let t = it.next()?;
                    let p = it.next()?.parse::<f64>().ok()?;
                    let v = it.next().and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0);
                    Some(serde_json::json!({ "t": t, "p": p, "v": v }))
                })
                .collect();
            chart_json(symbol, "minute", points, prev_close(&root, symbol), None)
        }
    }
}

fn chart_json(
    symbol: &str,
    kind: &str,
    points: Vec<serde_json::Value>,
    prev_close: f64,
    error: Option<&str>,
) -> String {
    serde_json::json!({
        "type": "chart",
        "symbol": symbol,
        "kind": kind,
        "points": points,
        "prevClose": prev_close,
        "error": error.unwrap_or(""),
    })
    .to_string()
}

fn error_json(symbol: &str, kind: &str, error: &str) -> String {
    chart_json(symbol, kind, Vec::new(), 0.0, Some(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_use_authorized_host() {
        assert!(kline_url("sh600519").contains("proxy.finance.qq.com"));
        assert!(minute_url("hk00700").contains("code=hk00700"));
    }

    #[test]
    fn chart_json_shape() {
        let v: serde_json::Value =
            serde_json::from_str(&chart_json("sh600519", "kline", vec![], 12.0, None)).unwrap();
        assert_eq!(v["type"], "chart");
        assert_eq!(v["prevClose"], 12.0);
    }
}
