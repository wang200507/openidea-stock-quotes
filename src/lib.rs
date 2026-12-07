//! OpenIDEA real-time stock quotes plugin (plugin API 1.3).
//!
//! The tool window is a WebView page. The page owns the refresh timer and
//! speaks JSON to this component via `openidea.postMessage`; the component is
//! the only place allowed to fetch, and pushes formatted snapshots back with
//! `host::post_view_message`. This avoids `on-schedule`, which the host only
//! delivers while the plugin is inactive.

mod chart;
mod model;
mod quote;
mod search;
mod state;
mod sync;

use model::{Quote, WatchItem};
use openidea_plugin::{
    Context, Error, Invocation, PickItem, Plugin, StatusItem, host, register_plugin,
    views::{View, ViewEvent, Viewport, Views},
};
use state::{INTERVAL_KEY, State};

const VIEW_WATCHLIST: &str = "watchlist";
const STATUS_ID: &str = "stockquotes.index";

pub struct StockPlugin {
    state: State,
}

impl Default for StockPlugin {
    fn default() -> Self {
        Self { state: State::default() }
    }
}

fn fmt_num(value: Option<f64>, precision: usize) -> String {
    value
        .map(|v| format!("{:.*}", precision, v))
        .unwrap_or_else(|| "—".into())
}

fn fmt_signed(value: Option<f64>) -> String {
    value.map(|v| format!("{v:+.2}")).unwrap_or_else(|| "—".into())
}

fn fmt_pct(value: Option<f64>) -> String {
    value.map(|v| format!("{v:+.2}%")).unwrap_or_else(|| "—".into())
}

fn fmt_volume(value: Option<f64>, unit: &str) -> String {
    match value {
        Some(v) if v >= 10_000.0 => format!("{:.2}万{unit}", v / 10_000.0),
        Some(v) => format!("{v:.0}{unit}"),
        None => "—".into(),
    }
}

fn cells_of(item: &WatchItem, quote: Option<&Quote>) -> Vec<String> {
    let symbol = &item.symbol;
    let precision = model::precision_of(symbol);
    let name = item.alias.clone().or_else(|| quote.map(|q| q.name.clone()))
        .unwrap_or_else(|| symbol.clone());
    let time = quote
        .map(|q| if q.time_text.is_empty() { "—".into() } else { q.time_text.clone() })
        .unwrap_or_else(|| "—".into());
    vec![
        symbol.clone(),
        name,
        fmt_num(quote.and_then(|q| q.price), precision),
        fmt_signed(quote.and_then(|q| q.change)),
        fmt_pct(quote.and_then(|q| q.change_pct)),
        fmt_volume(quote.and_then(|q| q.volume), model::volume_unit(symbol)),
        time,
    ]
}

/// One message shape for the page. The page only renders; it never fetches.
fn snapshot_json(state: &State) -> String {
    let rows: Vec<serde_json::Value> = state
        .watch
        .iter()
        .map(|item| {
            let quote = state.snapshot.as_ref().and_then(|s| {
                s.quotes.iter().find(|q| q.symbol == item.symbol)
            });
            let cells = cells_of(item, quote);
            serde_json::json!({
                "symbol": item.symbol,
                "cells": cells,
                "quote": quote,
            })
        })
        .collect();
    let (clock, age) = match &state.snapshot {
        Some(s) => (state::clock_of(s.fetched_at), state::now_secs().saturating_sub(s.fetched_at)),
        None => (String::new(), -1),
    };
    serde_json::json!({
        "type": "snapshot",
        "columns": ["代码", "名称", "现价", "涨跌额", "涨跌幅", "成交量", "更新时间"],
        "rows": rows,
        "source": state.snapshot.as_ref().map(|s| s.source.as_str()).unwrap_or(""),
        "fetchedAt": state.snapshot.as_ref().map(|s| s.fetched_at).unwrap_or(0),
        "clock": clock,
        "ageSec": age,
        "error": state.meta.last_error,
        "status": state.status_text(),
        "intervalSec": state::interval_sec(),
    })
    .to_string()
}

pub(crate) fn publish(state: &State) {
    let _ = host::post_view_message(VIEW_WATCHLIST, &snapshot_json(state));
    let status = StatusItem {
        text: format!("{} 只行情", state.watch.len()),
        tooltip: Some(state.status_text()),
        command: Some("refresh".into()),
    };
    let _ = host::set_status_item(STATUS_ID, &status);
}

fn add_symbol(state: &mut State, symbol: &str) -> Result<(), Error> {
    if state.watch.len() >= model::MAX_WATCH {
        return Err(Error::Invalid(format!("自选股最多 {} 只", model::MAX_WATCH)));
    }
    if !state.watch.iter().any(|w| w.symbol == symbol) {
        state.watch.push(WatchItem { symbol: symbol.to_string(), alias: None });
        let _ = state.save_watch();
    }
    sync::sync(state, true)
}

fn pick_symbol(state: &State, arg: Option<&str>, title: &str) -> Result<Option<String>, Error> {
    if let Some(a) = arg {
        let a = a.trim();
        if !a.is_empty() {
            return Ok(Some(a.to_string()));
        }
    }
    let items: Vec<PickItem> = state
        .watch
        .iter()
        .map(|w| PickItem::new(&w.symbol, &w.symbol))
        .collect();
    Ok(host::pick(title, &items)?)
}

impl Plugin for StockPlugin {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        self.state = State::load();
        publish(&self.state);
        Ok(())
    }

    fn run_command(
        &mut self,
        id: &str,
        _ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "refresh" => {
                sync::sync(&mut self.state, true)?;
                publish(&self.state);
                Ok(Some(self.state.status_text()))
            }
            "reveal" => {
                host::reveal_view(VIEW_WATCHLIST)?;
                Ok(None)
            }
            "test-connection" => {
                let before = self.state.meta.failures;
                sync::sync(&mut self.state, true)?;
                if self.state.meta.failures > before {
                    Err(Error::Invalid(
                        self.state.meta.last_error.clone().unwrap_or_else(|| "行情源不可达".into()),
                    ))
                } else {
                    Ok(Some("腾讯行情连接正常".into()))
                }
            }
            "add" => {
                let typed = match arg {
                    Some(a) if !a.trim().is_empty() => Some(a.trim().to_string()),
                    _ => host::input("股票代码 / 名称 / 拼音首字母", None)?,
                };
                let Some(typed) = typed else { return Ok(None) };
                let keyword = typed.trim();
                if keyword.is_empty() {
                    return Ok(None);
                }
                // A direct code skips the network search and goes straight to quotes.
                if let Ok(symbol) = model::normalize(keyword) {
                    add_symbol(&mut self.state, &symbol)?;
                    publish(&self.state);
                    return Ok(Some(format!("已添加 {symbol}")));
                }
                let found = search::search_symbols(keyword)?;
                match found.len() {
                    0 => Err(Error::Invalid(format!("未找到匹配 “{keyword}” 的股票"))),
                    1 => {
                        add_symbol(&mut self.state, &found[0].0)?;
                        publish(&self.state);
                        Ok(Some(format!("已添加 {}", found[0].0)))
                    }
                    _ => {
                        let items: Vec<PickItem> = found
                            .iter()
                            .map(|(s, n)| PickItem::new(s.as_str(), n.as_str()))
                            .collect();
                        match host::pick("选择股票", &items)? {
                            Some(s) => {
                                add_symbol(&mut self.state, &s)?;
                                publish(&self.state);
                                Ok(Some(format!("已添加 {s}")))
                            }
                            None => Ok(None),
                        }
                    }
                }
            }
            "remove" => {
                let Some(symbol) = pick_symbol(&self.state, arg, "移除自选股")? else {
                    return Ok(None);
                };
                if !host::confirm("移除自选股", &format!("确定移除 {symbol}？"))? {
                    return Ok(None);
                }
                self.state.watch.retain(|w| w.symbol != symbol);
                let _ = self.state.save_watch();
                publish(&self.state);
                Ok(Some(format!("已移除 {symbol}")))
            }
            "open" => match pick_symbol(&self.state, arg, "打开行情页")? {
                Some(symbol) => {
                    host::open_url(&model::quote_url(&symbol))?;
                    Ok(Some(format!("已打开 {symbol}")))
                }
                None => Ok(None),
            },
            _ => Err(format!("unknown command {id}").into()),
        }
    }
}

impl Views for StockPlugin {
    fn render(
        &mut self,
        _view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        Ok(View::message("正在加载行情…"))
    }

    fn handle(&mut self, _view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        let ViewEvent::Message(text) = event else { return Ok(()) };
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(&text) else {
            return Ok(());
        };
        match msg.get("type").and_then(|v| v.as_str()).unwrap_or("") {
            "hello" => {
                let _ = sync::sync(&mut self.state, false);
                publish(&self.state);
            }
            "refresh" => {
                let _ = sync::sync(&mut self.state, true);
                publish(&self.state);
            }
            "add" => {
                let _ = self.run_command("add", ctx, None);
                publish(&self.state);
            }
            "remove" => {
                let Some(symbol) = msg.get("symbol").and_then(|v| v.as_str()) else {
                    return Ok(());
                };
                let _ = self.run_command("remove", ctx, Some(symbol));
                publish(&self.state);
            }
            "open" => {
                if let Some(symbol) = msg.get("symbol").and_then(|v| v.as_str()) {
                    let _ = host::open_url(&model::quote_url(symbol));
                }
            }
            "prefs" => {
                if let Some(n) = msg.get("intervalSec").and_then(|v| v.as_u64()) {
                    let secs = (n as u32).clamp(3, 300).to_string();
                    let _ = host::storage::set(INTERVAL_KEY, &secs);
                }
                publish(&self.state);
            }
            "chart" => {
                let Some(symbol) = msg.get("symbol").and_then(|v| v.as_str()) else {
                    return Ok(());
                };
                let kind = msg.get("kind").and_then(|v| v.as_str()).unwrap_or("kline");
                let payload = if kind == "minute" {
                    chart::minute_json(symbol)
                } else {
                    chart::kline_json(symbol)
                };
                let _ = host::post_view_message(VIEW_WATCHLIST, &payload);
            }
            _ => {}
        }
        Ok(())
    }
}

register_plugin!(StockPlugin, views);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::DEFAULT_INTERVAL_SECS;
    use encoding_rs::GBK;
    use openidea_plugin::{HttpResponse, mock::MockHost};

    fn gbk(s: &str) -> Vec<u8> {
        let (bytes, _, _) = GBK.encode(s);
        bytes.into_owned()
    }

    fn body() -> Vec<u8> {
        let mut all = vec![""; 39];
        all[1] = "贵州茅台";
        all[2] = "600519";
        all[3] = "1529.50";
        all[4] = "1513.00";
        all[30] = "20261207142449";
        all[31] = "16.50";
        all[32] = "1.09";
        all[6] = "33969";
        all[37] = "516848";
        gbk(&format!("v_sh600519=\"{}\";", all.join("~")))
    }

    fn mock() -> MockHost {
        MockHost::install().with_capabilities(&["storage", "net:qt.gtimg.cn", "net:proxy.finance.qq.com"])
    }

    fn plugin() -> (MockHost, StockPlugin) {
        let h = mock();
        let mut p = StockPlugin::default();
        p.activate(&h.context("wang200507.stock-quotes")).unwrap();
        (h, p)
    }

    fn message(p: &mut StockPlugin, h: &MockHost, json: &str) {
        p.handle(VIEW_WATCHLIST, ViewEvent::Message(json.into()), &h.invocation())
            .unwrap();
    }

    fn last_snapshot(h: &MockHost) -> String {
        h.view_messages()
            .iter()
            .rev()
            .find(|(v, m)| v == VIEW_WATCHLIST && m.contains("\"type\":\"snapshot\""))
            .map(|(_, m)| m.clone())
            .unwrap_or_default()
    }

    #[test]
    fn activation_publishes_a_snapshot_and_status_item() {
        let (h, _p) = plugin();
        assert!(last_snapshot(&h).contains("\"type\":\"snapshot\""));
        assert!(h.status_items().contains_key(STATUS_ID));
    }

    #[test]
    fn refresh_message_fetches_and_formats_required_fields() {
        let (h, mut p) = plugin();
        h.on_fetch(|_| Ok(HttpResponse { status: 200, headers: vec![], body: body() }));
        p.state.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        message(&mut p, &h, r#"{"type":"refresh"}"#);
        let snap = last_snapshot(&h);
        assert!(snap.contains("贵州茅台"), "{snap}");
        assert!(snap.contains("1529.50"));
        assert!(snap.contains("+1.09%"));
        assert!(snap.contains("3.40万手"));
        assert!(snap.contains("2026-12-07 14:24:49"));
    }

    #[test]
    fn hello_triggers_first_fetch() {
        let (h, mut p) = plugin();
        h.on_fetch(|_| Ok(HttpResponse { status: 200, headers: vec![], body: body() }));
        p.state.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        message(&mut p, &h, r#"{"type":"hello"}"#);
        assert_eq!(h.requests().len(), 1);
    }

    #[test]
    fn direct_code_add_persists_the_watchlist() {
        let (h, mut p) = plugin();
        h.on_fetch(|_| Ok(HttpResponse { status: 200, headers: vec![], body: body() }));
        h.answer_next_prompt(Some(&["600519"]));
        message(&mut p, &h, r#"{"type":"add"}"#);
        assert!(p.state.watch.iter().any(|w| w.symbol == "sh600519"));
        assert!(h.storage()["watch.v1"].contains("sh600519"));
    }

    #[test]
    fn prefs_clamp_the_refresh_interval() {
        let (h, mut p) = plugin();
        message(&mut p, &h, r#"{"type":"prefs","intervalSec":9999}"#);
        assert_eq!(h.storage()[INTERVAL_KEY], "300");
        message(&mut p, &h, r#"{"type":"prefs","intervalSec":1}"#);
        assert_eq!(h.storage()[INTERVAL_KEY], "3");
    }

    #[test]
    fn denied_quote_permission_keeps_the_panel_usable() {
        let h = MockHost::install().with_capabilities(&["storage"]);
        let mut p = StockPlugin::default();
        p.activate(&h.context("wang200507.stock-quotes")).unwrap();
        p.state.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        p.run_command("refresh", &h.invocation(), None).unwrap();
        assert!(last_snapshot(&h).contains("权限"));
    }

    #[test]
    fn open_command_uses_the_expected_quote_page() {
        let (h, mut p) = plugin();
        p.run_command("open", &h.invocation(), Some("hk00700")).unwrap();
        assert!(h.opened_urls().iter().any(|u| u.contains("10jqka.com.cn/HK00700/")));
        assert_eq!(DEFAULT_INTERVAL_SECS, 10);
    }
}
