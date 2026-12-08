//! Quote fetch orchestration: one batched HTTPS request, bounded by a host
//! task, with graceful degradation. Nothing here runs during `render()`.

use crate::{
    market,
    model::{INDICES, Quote, Snapshot, is_index},
    state::{State, now_secs},
};
use openidea_plugin::{Error, HttpRequest, host};

const QUOTE_HOST: &str = "qt.gtimg.cn";
fn source_label() -> &'static str {
    crate::text::pick("腾讯行情", "Tencent Finance")
}
/// Guard against duplicate hello + timer requests; user refresh bypasses it.
const THROTTLE_SECS: i64 = 2;

fn build_url(symbols: &[String]) -> String {
    format!("https://{QUOTE_HOST}/q={}", symbols.join(","))
}

/// Watchlist first, then the index bar, without duplicates.
pub fn symbols_for(state: &State) -> Vec<String> {
    let mut symbols: Vec<String> = Vec::with_capacity(state.watch.len() + INDICES.len());
    for item in &state.watch {
        if !symbols.contains(&item.symbol) {
            symbols.push(item.symbol.clone());
        }
    }
    if state.prefs.show_index_bar {
        for (symbol, _) in INDICES {
            if !symbols.iter().any(|s| s == symbol) {
                symbols.push(symbol.to_string());
            }
        }
    }
    symbols
}

/// `force` bypasses the short throttle (toolbar / command / manual refresh).
/// All failures degrade to the last good snapshot and are reported in status.
pub fn sync(state: &mut State, force: bool) -> Result<(), Error> {
    let now = now_secs();
    if !force && now.saturating_sub(state.meta.last_fetch_at) < THROTTLE_SECS {
        return Ok(());
    }

    let symbols = symbols_for(state);
    if symbols.is_empty() {
        state.meta.last_error =
            Some(crate::text::pick("自选股为空，请先添加股票", "Empty watchlist: add a symbol first").into());
        let _ = state.save_meta();
        crate::publish(state);
        return Ok(());
    }

    let task = host::begin_task(crate::text::pick("刷新股票行情", "Refreshing quotes"), true);
    task.report(0, Some(3), Some(crate::text::pick("请求腾讯行情", "Requesting Tencent Finance")));
    if task.is_cancelled() {
        return Ok(());
    }

    let request = HttpRequest {
        timeout_ms: Some(4000),
        ..HttpRequest::get(&build_url(&symbols)).header("Accept", "text/plain")
    };

    let mut outcome: Option<Vec<Quote>> = None;
    let mut last_error: Option<String> = None;
    match host::fetch(&request) {
        Ok(response) if response.status == 200 => {
            match crate::quote::parse_tencent(&response.body) {
                Ok(quotes) => outcome = Some(quotes),
                Err(e) => {
                    last_error = Some(format!(
                        "{} {e}",
                        crate::text::pick("腾讯行情解析失败：", "Tencent payload unreadable:")
                    ))
                }
            }
        }
        Ok(response) => {
            last_error =
                Some(format!("{} HTTP {}", crate::text::pick("腾讯行情", "Tencent Finance"), response.status))
        }
        Err(Error::Denied(cap)) => {
            last_error = Some(format!(
                "{} {cap}",
                crate::text::pick(
                    "网络权限未授予，显示上次缓存：",
                    "Network grant missing, showing the last cache:"
                )
            ))
        }
        Err(Error::Cancelled) => return Ok(()),
        Err(e) => {
            last_error = Some(format!("{} {e}", crate::text::pick("腾讯行情：", "Tencent Finance:")))
        }
    }

    match outcome {
        Some(parsed) => {
            let (indices, quotes): (Vec<Quote>, Vec<Quote>) =
                parsed.into_iter().partition(|q| is_index(&q.symbol));
            state.snapshot =
                Some(Snapshot { fetched_at: now, source: source_label().into(), quotes, indices });
            state.meta.last_fetch_at = now;
            state.meta.failures = 0;
            state.meta.last_error = None;
            // A payload still dated before today keeps the poll timer honest:
            // during session hours it means a holiday, so back off instead of
            // retrying at the user's refresh interval.
            let day = crate::quote_day(state).map(str::to_string);
            state.meta.stale_polls = if day.as_deref() == Some(market::today(now).as_str()) {
                0
            } else if day.is_some() {
                state.meta.stale_polls.saturating_add(1)
            } else {
                0
            };
            let _ = state.save_snapshot();
            let _ = state.save_meta();
        }
        None => {
            state.meta.failures = state.meta.failures.saturating_add(1);
            state.meta.last_error = last_error.or_else(|| Some(crate::text::pick("行情源不可达", "Quote source unreachable").into()));
            let _ = state.save_meta();
        }
    }

    task.report(3, Some(3), None);
    crate::publish(state);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::WatchItem;
    use encoding_rs::GBK;
    use openidea_plugin::{HttpResponse, mock::MockHost};

    fn gbk(s: &str) -> Vec<u8> {
        let (bytes, _, _) = GBK.encode(s);
        bytes.into_owned()
    }

    fn stock_frame() -> String {
        let mut all = vec![""; 39];
        all[1] = "贵州茅台";
        all[2] = "600519";
        all[3] = "1529.50";
        all[4] = "1513.00";
        all[5] = "1518.00";
        all[6] = "33969";
        all[30] = "20261207142449";
        all[31] = "16.50";
        all[32] = "1.09";
        all[33] = "1530.00";
        all[34] = "1507.50";
        all[37] = "516848";
        format!("v_sh600519=\"{}\";", all.join("~"))
    }

    fn index_frame() -> String {
        let mut all = vec![""; 39];
        all[1] = "上证指数";
        all[3] = "3600.62";
        all[4] = "3618.69";
        all[30] = "20261207142449";
        all[31] = "-18.07";
        all[32] = "-0.50";
        format!("v_sh000001=\"{}\";", all.join("~"))
    }

    fn body() -> Vec<u8> {
        gbk(&stock_frame())
    }

    fn mock() -> MockHost {
        MockHost::install().with_capabilities(&["storage", "net:qt.gtimg.cn"])
    }

    #[test]
    fn fetches_one_batched_request_and_saves_snapshot() {
        let h = mock();
        h.on_fetch(|_| Ok(HttpResponse { status: 200, headers: vec![], body: body() }));
        let mut s = State::load();
        s.prefs.show_index_bar = false;
        s.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        sync(&mut s, true).unwrap();
        let requests = h.requests();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].url.starts_with("https://qt.gtimg.cn/q=sh600519"));
        assert_eq!(requests[0].timeout_ms, Some(4000));
        assert_eq!(s.snapshot.as_ref().unwrap().quotes[0].price, Some(1529.5));
        assert_eq!(s.meta.failures, 0);
    }

    #[test]
    fn index_bar_joins_the_same_request_and_is_stored_apart() {
        let h = mock();
        let both = gbk(&format!("{}{}", stock_frame(), index_frame()));
        h.on_fetch(move |_| Ok(HttpResponse { status: 200, headers: vec![], body: both.clone() }));

        let mut s = State::load();
        s.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        sync(&mut s, true).unwrap();
        assert_eq!(h.requests().len(), 1);
        let url = &h.requests()[0].url;
        assert!(url.contains("sh000001"), "{url}");
        let snap = s.snapshot.as_ref().unwrap();
        assert_eq!(snap.quotes.len(), 1);
        assert_eq!(snap.indices.len(), 1);
        assert_eq!(snap.indices[0].name, "上证指数");
    }

    #[test]
    fn index_bar_can_be_switched_off() {
        let _h = MockHost::install().with_capabilities(&["storage"]);
        let mut s = State::load();
        s.prefs.show_index_bar = false;
        s.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        assert_eq!(symbols_for(&s), vec!["sh600519".to_string()]);
        s.prefs.show_index_bar = true;
        assert_eq!(symbols_for(&s).len(), 4);
    }

    #[test]
    fn bad_payload_keeps_previous_snapshot() {
        let h = mock();
        h.set_locale("zh-CN");
        h.on_fetch(|_| Ok(HttpResponse { status: 200, headers: vec![], body: b"bad".to_vec() }));
        let mut s = State::load();
        s.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        s.snapshot = Some(Snapshot { fetched_at: 1, source: "旧缓存".into(), ..Default::default() });
        sync(&mut s, true).unwrap();
        assert_eq!(s.snapshot.unwrap().source, "旧缓存");
        assert!(s.meta.last_error.unwrap().contains("解析失败"));
    }

    #[test]
    fn denied_network_degrades_without_failing() {
        let h = MockHost::install().with_capabilities(&["storage"]);
        h.set_locale("zh-CN");
        let mut s = State::load();
        s.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        sync(&mut s, true).unwrap();
        assert!(s.meta.last_error.unwrap().contains("权限"));
    }

    #[test]
    fn short_throttle_skips_duplicate_poll() {
        let h = mock();
        h.on_fetch(|_| Ok(HttpResponse { status: 200, headers: vec![], body: body() }));
        let mut s = State::load();
        s.prefs.show_index_bar = false;
        s.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        sync(&mut s, true).unwrap();
        sync(&mut s, false).unwrap();
        assert_eq!(h.requests().len(), 1);
    }
}
