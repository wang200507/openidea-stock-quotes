//! OpenIDEA real-time stock quotes plugin (plugin API 1.3).
//!
//! The tool window is a WebView page. The page owns the refresh timer and
//! speaks JSON to this component via `openidea.postMessage`; the component is
//! the only place allowed to fetch, and pushes formatted snapshots back with
//! `host::post_view_message`. This avoids `on-schedule`, which the host only
//! delivers while the plugin is inactive.

mod chart;
mod market;
mod model;
mod prefs;
mod quote;
mod search;
mod state;
mod sync;
mod text;

use model::{Group, INDICES, Quote, WatchItem};
use openidea_plugin::{
    Context, Error, Invocation, NotificationLevel, PickItem, Plugin, StatusItem, host,
    register_plugin,
    views::{View, ViewEvent, Viewport, Views},
};
use prefs::Prefs;
use state::State;

const VIEW_WATCHLIST: &str = "watchlist";
const STATUS_ID: &str = "stockquotes.index";

pub struct StockPlugin {
    state: State,
    /// Last alerted direction per symbol, so a threshold crossing notifies once.
    alerted: Vec<(String, i8)>,
}

impl Default for StockPlugin {
    fn default() -> Self {
        Self { state: State::default(), alerted: Vec::new() }
    }
}

fn quote_of<'a>(state: &'a State, symbol: &str) -> Option<&'a Quote> {
    state.snapshot.as_ref().and_then(|s| s.quotes.iter().find(|q| q.symbol == symbol))
}

/// `yyyy-MM-dd` of the freshest quote we hold (indices first, then the
/// watchlist). Inside session hours a value other than today means a holiday.
pub(crate) fn quote_day(state: &State) -> Option<&str> {
    let snapshot = state.snapshot.as_ref()?;
    snapshot
        .indices
        .iter()
        .chain(snapshot.quotes.iter())
        .filter_map(|q| q.time_text.get(..10))
        .find(|day| day.len() == 10)
}

/// HK and US quotes trade outside the A-share session, so a watchlist that
/// holds any of them keeps polling all day unless the user pins the hours.
fn is_overseas(symbol: &str) -> bool {
    let lower = symbol.to_ascii_lowercase();
    lower.starts_with("hk") || lower.starts_with("us")
}

fn overseas(watch: &[WatchItem]) -> Vec<String> {
    watch.iter().filter(|w| is_overseas(&w.symbol)).map(|w| w.symbol.clone()).collect()
}

/// Resolved session policy: the user's pin, otherwise "A-shares only".
fn session_only(state: &State) -> bool {
    state.prefs.session_only.unwrap_or_else(|| overseas(&state.watch).is_empty())
}

/// One message shape for the page. The page only renders; it never fetches.
fn snapshot_json(state: &State) -> String {
    let rows: Vec<serde_json::Value> = state
        .watch
        .iter()
        .map(|item| {
            serde_json::json!({
                "symbol": item.symbol,
                "group": item.group,
                "alias": item.alias,
                "cost": item.cost,
                "shares": item.shares,
                "quote": quote_of(state, &item.symbol),
            })
        })
        .collect();

    let indices: Vec<&Quote> = state
        .snapshot
        .as_ref()
        .map(|s| {
            INDICES
                .iter()
                .filter_map(|(symbol, _)| s.indices.iter().find(|q| q.symbol == *symbol))
                .collect()
        })
        .unwrap_or_default();

    let now = state::now_secs();
    let (clock, age) = match &state.snapshot {
        Some(s) => (state::clock_of(s.fetched_at), now.saturating_sub(s.fetched_at)),
        None => (String::new(), -1),
    };
    let market = market::status(now, quote_day(state));
    let next_ms = next_poll_ms(state, now, market.live);
    let watch_count = state.watch.iter().filter(|w| w.group == Group::Watch).count();
    let overseas = overseas(&state.watch);

    serde_json::json!({
        "type": "snapshot",
        "rows": rows,
        "indices": indices,
        "counts": { "watch": watch_count, "hold": state.watch.len() - watch_count },
        "prefs": state.prefs,
        "market": { "label": market.label, "code": market.code, "live": market.live },
        // What the poll timer is really doing, and why.
        "sessionPolicy": {
            "only": session_only(state),
            "auto": state.prefs.session_only.is_none(),
            "overseas": overseas,
        },
        "locale": host::locale(),
        "nextRefreshMs": next_ms,
        "source": state.snapshot.as_ref().map(|s| s.source.as_str()).unwrap_or(""),
        "fetchedAt": state.snapshot.as_ref().map(|s| s.fetched_at).unwrap_or(0),
        "clock": clock,
        "ageSec": age,
        "error": state.meta.last_error,
        "status": state.status_text(),
    })
    .to_string()
}

/// How long the page should wait before its next automatic poll, in
/// milliseconds. `0` tells the page to stop its timer and wait for a manual
/// refresh — that is how the panel stays silent after the close.
fn next_poll_ms(state: &State, now: i64, live: bool) -> i64 {
    if !state.prefs.auto_refresh {
        return 0;
    }
    let interval = i64::from(state.prefs.interval_sec.max(3)) * 1_000;
    if !session_only(state) {
        return interval;
    }
    if live {
        return interval;
    }
    let secs = match market::window(now) {
        // Inside the session window with quotes still dated yesterday: either
        // the first print is late or today is a holiday. Retry briefly, then
        // back off so a holiday does not turn into a poll storm.
        market::Window::Morning | market::Window::Afternoon => {
            if state.meta.stale_polls <= 2 {
                45
            } else {
                300
            }
        }
        _ => market::secs_to_next_open(now).clamp(30, 7 * 86_400),
    };
    secs * 1_000
}

fn status_text(state: &State) -> String {
    if state.prefs.hidden {
        return text::pick("盯盘 · 已隐藏", "Watchlist · hidden").into();
    }
    match state.prefs.status_bar.as_str() {
        "watch" => {
            let (mut up, mut down) = (0, 0);
            for item in &state.watch {
                match quote_of(state, &item.symbol).and_then(|q| q.change_pct) {
                    Some(p) if p > 0.0 => up += 1,
                    Some(p) if p < 0.0 => down += 1,
                    _ => {}
                }
            }
            let total = state.watch.len();
            if text::is_zh() {
                format!("{total} 只 · 涨 {up} 跌 {down}")
            } else {
                format!("{total} symbols · {up} up / {down} down")
            }
        }
        _ => state
            .snapshot
            .as_ref()
            .and_then(|s| s.indices.iter().find(|q| q.symbol == "sh000001"))
            .map(|q| {
                let price = q.price.map(|p| format!("{p:.2}")).unwrap_or_else(|| "—".into());
                let sign = if q.change_pct.unwrap_or(0.0) >= 0.0 { "+" } else { "" };
                let pct = q.change_pct.unwrap_or(0.0);
                format!("{} {price} {sign}{pct:.2}%", text::pick("上证", "SSE"))
            })
            .unwrap_or_else(|| text::pick("行情 —", "Quotes —").into()),
    }
}

pub(crate) fn publish(state: &State) {
    let _ = host::post_view_message(VIEW_WATCHLIST, &snapshot_json(state));
    if state.prefs.status_bar == "off" {
        host::remove_status_item(STATUS_ID);
        return;
    }
    let status = StatusItem {
        text: status_text(state),
        tooltip: Some(state.status_text()),
        command: Some("refresh".into()),
    };
    let _ = host::set_status_item(STATUS_ID, &status);
}

fn notice(level: &str, text: &str) {
    let payload = serde_json::json!({ "type": "notice", "level": level, "text": text });
    let _ = host::post_view_message(VIEW_WATCHLIST, &payload.to_string());
}

fn post_search(keyword: &str, found: &[(String, String)], error: &str) {
    let payload = serde_json::json!({
        "type": "search",
        "keyword": keyword,
        "results": found
            .iter()
            .map(|(s, n)| serde_json::json!({ "symbol": s, "name": n }))
            .collect::<Vec<_>>(),
        "error": error,
    });
    let _ = host::post_view_message(VIEW_WATCHLIST, &payload.to_string());
}

fn add_symbol(state: &mut State, symbol: &str) -> Result<(), Error> {
    if state.watch.len() >= model::MAX_WATCH {
        return Err(Error::Invalid(format!("{} {}", text::pick("自选股最多", "Watchlist holds at most"), model::MAX_WATCH)));
    }
    if !state.watch.iter().any(|w| w.symbol == symbol) {
        state.watch.push(WatchItem { symbol: symbol.to_string(), ..Default::default() });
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

impl StockPlugin {
    /// Resolve whatever the user typed: a code adds directly, anything else
    /// goes through search. From the panel the candidates go back to the page
    /// as a dropdown; from the command palette the host picker is used.
    fn add_typed(&mut self, typed: &str, from_view: bool) -> Result<Option<String>, Error> {
        let keyword = typed.trim();
        if keyword.is_empty() {
            return Ok(None);
        }
        if let Ok(symbol) = model::normalize(keyword) {
            add_symbol(&mut self.state, &symbol)?;
            return Ok(Some(format!("{} {symbol}", text::pick("已添加", "Added"))));
        }
        let found = search::search_symbols(keyword)?;
        match found.len() {
            0 => Err(Error::Invalid(format!("{} \u{201c}{keyword}\u{201d}", text::pick("未找到匹配的股票", "No match for")))),
            1 => {
                add_symbol(&mut self.state, &found[0].0)?;
                Ok(Some(format!("{} {}", text::pick("已添加", "Added"), found[0].0)))
            }
            _ if from_view => {
                post_search(keyword, &found, "");
                Ok(None)
            }
            _ => {
                let items: Vec<PickItem> = found
                    .iter()
                    .map(|(s, n)| PickItem::new(s.as_str(), n.as_str()))
                    .collect();
                match host::pick(text::pick("选择股票", "Choose a stock"), &items)? {
                    Some(s) => {
                        add_symbol(&mut self.state, &s)?;
                        Ok(Some(format!("{} {s}", text::pick("已添加", "Added"))))
                    }
                    None => Ok(None),
                }
            }
        }
    }

    fn set_group(&mut self, symbol: &str, group: Group) {
        if let Some(item) = self.state.watch.iter_mut().find(|w| w.symbol == symbol) {
            item.group = group;
            let _ = self.state.save_watch();
        }
    }

    fn edit_item(&mut self, symbol: &str, msg: &serde_json::Value) {
        let Some(item) = self.state.watch.iter_mut().find(|w| w.symbol == symbol) else {
            return;
        };
        if let Some(alias) = msg.get("alias").and_then(|v| v.as_str()) {
            let alias = alias.trim();
            item.alias = (!alias.is_empty()).then(|| alias.to_string());
        }
        let positive = |key: &str| {
            msg.get(key)
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite() && *v > 0.0)
        };
        item.cost = positive("cost");
        item.shares = positive("shares");
        let _ = self.state.save_watch();
    }

    /// Move `symbol` in front of `before` (or to the end when `before` is
    /// absent). The page sends this after a drag, so the order survives.
    fn move_item(&mut self, symbol: &str, before: Option<&str>) {
        let Some(from) = self.state.watch.iter().position(|w| w.symbol == symbol) else {
            return;
        };
        let item = self.state.watch.remove(from);
        let at = before
            .and_then(|b| self.state.watch.iter().position(|w| w.symbol == b))
            .unwrap_or(self.state.watch.len());
        self.state.watch.insert(at, item);
        let _ = self.state.save_watch();
    }

    fn set_prefs(&mut self, patch: &serde_json::Value) {
        if self.state.prefs.apply(patch) {
            text::set_override(&self.state.prefs.lang);
            let _ = self.state.save_prefs();
        }
    }

    fn check_alerts(&mut self) {
        let threshold = self.state.prefs.alert_pct;
        if threshold <= 0.0 {
            self.alerted.clear();
            return;
        }
        let Some(snapshot) = self.state.snapshot.as_ref() else { return };
        for item in &self.state.watch {
            let Some(quote) = snapshot.quotes.iter().find(|q| q.symbol == item.symbol) else {
                continue;
            };
            let Some(pct) = quote.change_pct else { continue };
            let dir = if pct >= threshold {
                1
            } else if pct <= -threshold {
                -1
            } else {
                0
            };
            let previous = self
                .alerted
                .iter()
                .find(|(s, _)| *s == item.symbol)
                .map(|(_, d)| *d)
                .unwrap_or(0);
            if dir != 0 && dir != previous {
                let name = item.alias.clone().unwrap_or_else(|| quote.name.clone());
                host::notify(
                    NotificationLevel::Warning,
                    text::pick("涨跌提醒", "Price alert"),
                    &format!("{name} {}{pct:.2}%", if dir > 0 { "+" } else { "" }),
                );
            }
            match self.alerted.iter_mut().find(|(s, _)| *s == item.symbol) {
                Some(entry) => entry.1 = dir,
                None => self.alerted.push((item.symbol.clone(), dir)),
            }
        }
    }

    fn refresh(&mut self, force: bool) {
        let _ = sync::sync(&mut self.state, force);
        self.check_alerts();
        publish(&self.state);
    }
}

impl Plugin for StockPlugin {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        self.state = State::load();
        text::set_override(&self.state.prefs.lang);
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
                self.refresh(true);
                Ok(Some(self.state.status_text()))
            }
            "reveal" => {
                host::reveal_view(VIEW_WATCHLIST)?;
                Ok(None)
            }
            "toggle-hide" => {
                let hidden = !self.state.prefs.hidden;
                self.set_prefs(&serde_json::json!({ "hidden": hidden }));
                publish(&self.state);
                Ok(Some(if hidden { text::pick("已隐藏行情", "Prices hidden") } else { text::pick("已显示行情", "Prices shown") }.into()))
            }
            "reset-prefs" => {
                self.state.prefs = Prefs::default();
                let _ = self.state.save_prefs();
                publish(&self.state);
                Ok(Some(text::pick("已恢复默认设置", "Defaults restored").into()))
            }
            "test-connection" => {
                let before = self.state.meta.failures;
                sync::sync(&mut self.state, true)?;
                if self.state.meta.failures > before {
                    Err(Error::Invalid(
                        self.state.meta.last_error.clone().unwrap_or_else(|| "行情源不可达".into()),
                    ))
                } else {
                    Ok(Some(text::pick("腾讯行情连接正常", "Tencent feed reachable").into()))
                }
            }
            "add" => {
                let typed = match arg {
                    Some(a) if !a.trim().is_empty() => Some(a.trim().to_string()),
                    _ => host::input(text::pick("股票代码 / 名称 / 拼音首字母", "Code, name or pinyin initials"), None)?,
                };
                let Some(typed) = typed else { return Ok(None) };
                let added = self.add_typed(&typed, false)?;
                publish(&self.state);
                Ok(added)
            }
            "remove" => {
                let Some(symbol) = pick_symbol(&self.state, arg, text::pick("移除自选股", "Remove from watchlist"))? else {
                    return Ok(None);
                };
                if !host::confirm(
                        text::pick("移除自选股", "Remove from watchlist"),
                        &format!("{} {symbol}", text::pick("确定移除", "Remove")),
                    )? {
                    return Ok(None);
                }
                self.state.watch.retain(|w| w.symbol != symbol);
                let _ = self.state.save_watch();
                publish(&self.state);
                Ok(Some(format!("{} {symbol}", text::pick("已移除", "Removed"))))
            }
            "open" => match pick_symbol(&self.state, arg, text::pick("打开行情页", "Open quote page"))? {
                Some(symbol) => {
                    host::open_url(&model::quote_url(&symbol))?;
                    Ok(Some(format!("{} {symbol}", text::pick("已打开", "Opened"))))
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
        let symbol = msg.get("symbol").and_then(|v| v.as_str()).unwrap_or("").to_string();
        match msg.get("type").and_then(|v| v.as_str()).unwrap_or("") {
            "hello" => self.refresh(false),
            "refresh" => self.refresh(true),
            "add" => {
                let typed = msg
                    .get("symbol")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or_else(|| msg.get("keyword").and_then(|v| v.as_str()).map(str::to_string));
                match typed {
                    Some(typed) => match self.add_typed(&typed, true) {
                        Ok(Some(done)) => notice("ok", &done),
                        Ok(None) => {}
                        Err(e) => notice("error", &e.to_string()),
                    },
                    None => {
                        let _ = self.run_command("add", ctx, None);
                    }
                }
                publish(&self.state);
            }
            "remove" => {
                if symbol.is_empty() {
                    return Ok(());
                }
                self.state.watch.retain(|w| w.symbol != symbol);
                let _ = self.state.save_watch();
                publish(&self.state);
            }
            "open" => {
                if !symbol.is_empty() {
                    let _ = host::open_url(&model::quote_url(&symbol));
                }
            }
            "group" => {
                if let Some(group) = msg.get("group").and_then(|v| v.as_str()).and_then(Group::parse)
                {
                    self.set_group(&symbol, group);
                    publish(&self.state);
                }
            }
            "edit" => {
                self.edit_item(&symbol, &msg);
                publish(&self.state);
            }
            "move" => {
                let before = msg.get("before").and_then(|v| v.as_str()).map(str::to_string);
                self.move_item(&symbol, before.as_deref());
                publish(&self.state);
            }
            "prefs" => {
                if let Some(patch) = msg.get("patch") {
                    self.set_prefs(patch);
                }
                publish(&self.state);
            }
            "reset-prefs" => {
                let _ = self.run_command("reset-prefs", ctx, None);
            }
            "search" => {
                let keyword = msg.get("keyword").and_then(|v| v.as_str()).unwrap_or("");
                match search::search_symbols(keyword) {
                    Ok(found) => post_search(keyword, &found, ""),
                    Err(e) => post_search(keyword, &[], &e.to_string()),
                }
            }
            "chart" => {
                if symbol.is_empty() {
                    return Ok(());
                }
                let kind = msg.get("kind").and_then(|v| v.as_str()).unwrap_or("kline");
                let payload = if kind == "minute" {
                    chart::minute_json(&symbol)
                } else {
                    chart::kline_json(&symbol)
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
        all[6] = "33969";
        all[30] = "20261207142449";
        all[31] = "16.50";
        all[32] = "1.09";
        all[37] = "516848";
        gbk(&format!("v_sh600519=\"{}\";", all.join("~")))
    }

    fn mock() -> MockHost {
        MockHost::install()
            .with_capabilities(&["storage", "net:qt.gtimg.cn", "net:proxy.finance.qq.com"])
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
    fn refresh_message_fetches_and_publishes_raw_quotes() {
        let (h, mut p) = plugin();
        h.on_fetch(|_| Ok(HttpResponse { status: 200, headers: vec![], body: body() }));
        p.state.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        message(&mut p, &h, r#"{"type":"refresh"}"#);
        let snap = last_snapshot(&h);
        assert!(snap.contains("贵州茅台"), "{snap}");
        assert!(snap.contains("1529.5"));
        assert!(snap.contains("\"change_pct\":1.09"));
        assert!(snap.contains("\"group\":\"watch\""));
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
        message(&mut p, &h, r#"{"type":"add","symbol":"600519"}"#);
        assert!(p.state.watch.iter().any(|w| w.symbol == "sh600519"));
        assert!(h.storage()["watch.v1"].contains("sh600519"));
    }

    #[test]
    fn group_edit_and_move_messages_persist() {
        let (h, mut p) = plugin();
        p.state.watch = vec![
            WatchItem { symbol: "sh600519".into(), ..Default::default() },
            WatchItem { symbol: "sz000001".into(), ..Default::default() },
        ];
        message(&mut p, &h, r#"{"type":"group","symbol":"sh600519","group":"hold"}"#);
        message(
            &mut p,
            &h,
            r#"{"type":"edit","symbol":"sh600519","alias":"茅台","cost":1500.5,"shares":100}"#,
        );
        message(&mut p, &h, r#"{"type":"move","symbol":"sz000001","before":"sh600519"}"#);
        let item = &p.state.watch[1];
        assert_eq!(p.state.watch[0].symbol, "sz000001");
        assert_eq!(item.group, Group::Hold);
        assert_eq!(item.alias.as_deref(), Some("茅台"));
        assert_eq!(item.cost, Some(1500.5));
        assert_eq!(item.shares, Some(100.0));
        assert!(h.storage()["watch.v1"].contains("1500.5"));
    }

    #[test]
    fn prefs_patch_round_trips_through_storage() {
        let (h, mut p) = plugin();
        message(&mut p, &h, r#"{"type":"prefs","patch":{"layout":"table","alertPct":2.5}}"#);
        assert_eq!(p.state.prefs.layout, "table");
        assert_eq!(p.state.prefs.alert_pct, 2.5);
        assert!(h.storage()[prefs::PREFS_KEY].contains("table"));
        message(&mut p, &h, r#"{"type":"reset-prefs"}"#);
        assert_eq!(p.state.prefs, Prefs::default());
    }

    /// The page only learns its language from the snapshot, so a `lang` patch
    /// has to come back in the very next one.
    #[test]
    fn lang_patch_is_echoed_in_the_next_snapshot() {
        let (h, mut p) = plugin();
        message(&mut p, &h, r#"{"type":"prefs","patch":{"lang":"zh"}}"#);
        let json: serde_json::Value = serde_json::from_str(&last_snapshot(&h)).unwrap();
        assert_eq!(json["prefs"]["lang"], "zh");
    }

    #[test]
    fn hide_toggle_flips_the_preference() {
        let (h, mut p) = plugin();
        p.run_command("toggle-hide", &h.invocation(), None).unwrap();
        assert!(p.state.prefs.hidden);
        p.run_command("toggle-hide", &h.invocation(), None).unwrap();
        assert!(!p.state.prefs.hidden);
    }

    #[test]
    fn threshold_crossing_notifies_once() {
        let (h, mut p) = plugin();
        h.on_fetch(|_| Ok(HttpResponse { status: 200, headers: vec![], body: body() }));
        p.state.prefs.alert_pct = 1.0;
        p.state.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        message(&mut p, &h, r#"{"type":"refresh"}"#);
        message(&mut p, &h, r#"{"type":"refresh"}"#);
        let notes = h.notifications();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].body.contains("贵州茅台"));
        assert!(notes[0].body.contains("+1.09%"));
    }

    #[test]
    fn denied_quote_permission_keeps_the_panel_usable() {
        let h = MockHost::install().with_capabilities(&["storage"]);
        h.set_locale("zh-CN");
        let mut p = StockPlugin::default();
        p.activate(&h.context("wang200507.stock-quotes")).unwrap();
        p.state.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        p.run_command("refresh", &h.invocation(), None).unwrap();
        assert!(last_snapshot(&h).contains("权限"));
    }

    #[test]
    fn session_policy_follows_the_watchlist_until_the_user_pins_it() {
        let _h = mock();
        let mut p = StockPlugin::default();
        p.state.watch = vec![WatchItem { symbol: "sh600519".into(), ..Default::default() }];
        assert!(session_only(&p.state), "A-shares only: session hours");
        assert!(next_poll_ms(&p.state, market::tests::at(2026, 12, 8, 16, 0), false) > 3_600_000);

        // One overseas symbol is enough to keep polling after the A-share close.
        p.state.watch.push(WatchItem { symbol: "hk00700".into(), ..Default::default() });
        assert!(!session_only(&p.state));
        assert_eq!(next_poll_ms(&p.state, market::tests::at(2026, 12, 8, 16, 0), false), 10_000);
        assert_eq!(overseas(&p.state.watch), vec!["hk00700".to_string()]);

        // A pin beats the watchlist, in both directions.
        p.state.prefs.session_only = Some(true);
        assert!(session_only(&p.state));
        p.state.watch = vec![WatchItem { symbol: "sh600519".into(), ..Default::default() }];
        p.state.prefs.session_only = Some(false);
        assert!(!session_only(&p.state));
        assert_eq!(next_poll_ms(&p.state, market::tests::at(2026, 12, 8, 16, 0), false), 10_000);
    }

    #[test]
    fn snapshot_exposes_the_session_policy_and_locale() {
        let (h, mut p) = plugin();
        p.state.watch.push(WatchItem { symbol: "hk00700".into(), ..Default::default() });
        publish(&p.state);
        let snap = last_snapshot(&h);
        assert!(snap.contains("\"only\":false"), "{snap}");
        assert!(snap.contains("\"auto\":true"), "{snap}");
        assert!(snap.contains("\"overseas\":[\"hk00700\"]"), "{snap}");
        assert!(snap.contains("\"locale\":\"en\""), "{snap}");
        assert!(snap.contains("\"code\":\""), "{snap}");
    }

    #[test]
    fn english_locale_keeps_the_status_bar_english() {
        let (h, _p) = plugin();
        h.set_locale("en");
        let status = h.status_items();
        let item = status.get(STATUS_ID).expect("status item");
        assert!(!item.text.is_empty());
        assert!(!item.text.contains('上'), "{}", item.text);
    }

    #[test]
    fn open_command_uses_the_expected_quote_page() {
        let (h, mut p) = plugin();
        p.run_command("open", &h.invocation(), Some("hk00700")).unwrap();
        assert!(h.opened_urls().iter().any(|u| u.contains("10jqka.com.cn/HK00700/")));
    }

    #[test]
    fn poll_timer_follows_the_session_and_stops_after_the_close() {
        let _h = mock();
        let mut p = StockPlugin::default();
        let open = market::tests::at(2026, 12, 8, 10, 0);
        let lunch = market::tests::at(2026, 12, 8, 12, 0);
        let close = market::tests::at(2026, 12, 8, 16, 0);

        // Pinned to all-day: the plain interval, whatever the clock says.
        p.state.prefs.session_only = Some(false);
        assert_eq!(next_poll_ms(&p.state, close, false), 10_000);

        // Pinned to the session, market live: the plain interval.
        p.state.prefs.session_only = Some(true);
        assert_eq!(next_poll_ms(&p.state, open, true), 10_000);

        // Lunch break: nap until 13:00 instead of polling.
        assert_eq!(next_poll_ms(&p.state, lunch, false), 3_600_000);

        // After the close on a Tuesday: wake at Wednesday 09:30.
        assert_eq!(next_poll_ms(&p.state, close, false), (17 * 3_600 + 30 * 60) * 1_000);

        // Auto refresh off: stop the timer outright.
        p.state.prefs.auto_refresh = false;
        assert_eq!(next_poll_ms(&p.state, open, true), 0);
    }

    #[test]
    fn a_stale_feed_backs_the_poll_timer_off() {
        let _h = mock();
        let mut p = StockPlugin::default();
        let morning = market::tests::at(2026, 12, 8, 10, 0);
        p.state.prefs.interval_sec = 5;

        // Inside the window but yesterday's date: retry quickly at first.
        assert_eq!(next_poll_ms(&p.state, morning, false), 45_000);
        // A holiday keeps answering with the old date: back off to 5 minutes.
        p.state.meta.stale_polls = 3;
        assert_eq!(next_poll_ms(&p.state, morning, false), 300_000);
    }
}
