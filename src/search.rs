//! Fuzzy search via Tencent smartbox: code fragment, Chinese name or pinyin
//! initials. The `/s3/` text endpoint returns mostly ETFs for broad Chinese
//! terms; the JSON endpoint exposes `data.stock` with an instrument type tag.

use openidea_plugin::{Error, HttpRequest, host};

pub const SEARCH_HOST: &str = "proxy.finance.qq.com";

/// `(symbol, name)` pairs ready to add to the watchlist.
pub fn search_symbols(keyword: &str) -> Result<Vec<(String, String)>, Error> {
    let kw = keyword.trim();
    if kw.is_empty() {
        return Ok(Vec::new());
    }
    let url = format!(
        "https://{SEARCH_HOST}/ifzqgtimg/appstock/smartbox/search/get?q={}",
        urlencode(kw)
    );
    let request = HttpRequest {
        timeout_ms: Some(4000),
        ..HttpRequest::get(&url).header("Accept", "application/json")
    };
    let response = host::fetch(&request).map_err(|e| match e {
        Error::Denied(_) => Error::Invalid(format!(
            "{} net:{SEARCH_HOST}",
            crate::text::pick("股票搜索需要网络权限，请授权", "Searching needs the network grant")
        )),
        other => Error::Invalid(format!(
            "{} {other}",
            crate::text::pick("搜索行情源不可达：", "Search source unreachable:")
        )),
    })?;
    if response.status != 200 {
        return Err(Error::Invalid(format!(
            "{} HTTP {}",
            crate::text::pick("搜索行情源返回", "Search source returned"),
            response.status
        )));
    }
    parse_search(&response.body)
}

fn parse_search(bytes: &[u8]) -> Result<Vec<(String, String)>, Error> {
    let root: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };
    let Some(stocks) = root
        .get("data")
        .and_then(|d| d.get("stock"))
        .and_then(|s| s.as_array())
    else {
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    for item in stocks {
        let Some(fields) = item.as_array() else { continue };
        let Some(market) = fields.first().and_then(|v| v.as_str()) else { continue };
        let Some(code) = fields.get(1).and_then(|v| v.as_str()) else { continue };
        let Some(name) = fields.get(2).and_then(|v| v.as_str()) else { continue };
        // GP-A = A-share; GP = HK/US; everything else (ETF, fund, index) is skipped.
        let kind = fields.get(4).and_then(|v| v.as_str()).unwrap_or("");
        if kind != "GP-A" && kind != "GP" {
            continue;
        }
        let Some(symbol) = to_symbol(market, code) else { continue };
        out.push((symbol, name.to_string()));
    }
    Ok(out)
}

fn to_symbol(market: &str, code: &str) -> Option<String> {
    match market {
        "sh" | "sz" | "bj" if code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()) => {
            Some(format!("{market}{code}"))
        }
        "hk" if code.len() == 5 && code.bytes().all(|b| b.is_ascii_digit()) => {
            Some(format!("hk{code}"))
        }
        "us" if !code.is_empty()
            && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.') =>
        {
            Some(format!("us{}", code.to_ascii_uppercase()))
        }
        _ => None,
    }
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{:02X}", b));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::{HttpResponse, mock::MockHost};

    const SEARCH: &str = r#"{"code":0,"msg":"","data":{"stock":[
        ["sh","600519","贵州茅台","","GP-A"],
        ["hk","00700","腾讯控股","","GP"],
        ["us","AAPL.OQ","苹果","","GP"],
        ["us","BACHY.PS","中国银行","","GP"],
        ["sh","512800","银行ETF华宝","","ETF"]
    ]}}"#;

    #[test]
    fn parses_stock_types_and_drops_funds() {
        let got = parse_search(SEARCH.as_bytes()).unwrap();
        assert_eq!(got.len(), 4);
        assert!(got.contains(&("sh600519".into(), "贵州茅台".into())));
        assert!(got.contains(&("hk00700".into(), "腾讯控股".into())));
        assert!(got.contains(&("usAAPL.OQ".into(), "苹果".into())));
        assert!(!got.iter().any(|(s, _)| s.contains("512800")));
    }

    #[test]
    fn malformed_and_empty_bodies_mean_no_match() {
        for body in ["not json", "{}", r#"{"data":{}}"#, r#"{"data":{"stock":[]}}"#] {
            assert!(parse_search(body.as_bytes()).unwrap().is_empty());
        }
    }

    #[test]
    fn query_hits_json_endpoint_with_encoded_keyword() {
        let h = MockHost::install().with_capabilities(&["net:proxy.finance.qq.com"]);
        h.on_fetch(|req| {
            assert!(req.url.starts_with("https://proxy.finance.qq.com/ifzqgtimg/appstock/smartbox/search/get?q="));
            assert!(req.url.contains("%E8%8C%85%E5%8F%B0"));
            Ok(HttpResponse { status: 200, headers: vec![], body: SEARCH.as_bytes().to_vec() })
        });
        assert_eq!(search_symbols("茅台").unwrap().len(), 4);
    }

    #[test]
    fn missing_grant_is_actionable() {
        let _h = MockHost::install().with_capabilities(&["storage"]);
        let err = search_symbols("茅台").unwrap_err();
        assert!(format!("{err}").contains("net:proxy.finance.qq.com"));
    }
}
