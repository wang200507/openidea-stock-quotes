//! Persisted state. The wasm instance is reclaimed after five idle minutes,
//! so `host::storage` is the only source of truth; memory is just a cache.

use crate::model::{Snapshot, WatchItem};
use openidea_plugin::{Error, LogLevel, host};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

const WATCH: &str = "watch.v1";
const QUOTES: &str = "quotes.v1";
const META: &str = "meta.v1";
pub const INTERVAL_KEY: &str = "web.intervalSec";
pub const DEFAULT_INTERVAL_SECS: u32 = 10;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub last_fetch_at: i64,
    pub failures: u32,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub watch: Vec<WatchItem>,
    pub snapshot: Option<Snapshot>,
    pub meta: Meta,
}

impl Default for State {
    fn default() -> Self {
        Self { watch: Vec::new(), snapshot: None, meta: Meta::default() }
    }
}

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn read<T: serde::de::DeserializeOwned>(key: &str, fallback: T) -> T {
    match host::storage::get(key) {
        Ok(Some(raw)) => serde_json::from_str(&raw).unwrap_or_else(|_| {
            host::log(LogLevel::Warn, &format!("{key} is corrupt; using defaults"));
            fallback
        }),
        _ => fallback,
    }
}

fn write<T: Serialize>(key: &str, value: &T) -> Result<(), Error> {
    let json = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
    host::storage::set(key, &json)
}

impl State {
    pub fn load() -> Self {
        let mut state = Self {
            watch: read(WATCH, Vec::new()),
            snapshot: read(QUOTES, None),
            meta: read(META, Meta::default()),
        };
        if state.watch.len() > crate::model::MAX_WATCH {
            state.watch.truncate(crate::model::MAX_WATCH);
        }
        state
    }

    pub fn save_watch(&self) -> Result<(), Error> {
        write(WATCH, &self.watch)
    }

    pub fn save_snapshot(&self) -> Result<(), Error> {
        match &self.snapshot {
            Some(s) => write(QUOTES, s),
            None => host::storage::delete(QUOTES),
        }
    }

    pub fn save_meta(&self) -> Result<(), Error> {
        write(META, &self.meta)
    }

    pub fn status_text(&self) -> String {
        let base = match &self.snapshot {
            Some(s) => {
                let age = now_secs().saturating_sub(s.fetched_at);
                let stale = if age > 180 { " · 陈旧" } else { "" };
                format!("{} 只 · {} · {} 前{}", self.watch.len(), s.source, format_age(age), stale)
            }
            None => format!("{} 只 · 未拉取", self.watch.len()),
        };
        match &self.meta.last_error {
            Some(e) => format!("{base} · {e}"),
            None => base,
        }
    }
}

/// Page refresh interval, persisted by the WebView (it has no local storage).
pub fn interval_sec() -> u32 {
    host::storage::get(INTERVAL_KEY)
        .ok()
        .flatten()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(DEFAULT_INTERVAL_SECS)
        .clamp(3, 300)
}

/// Beijing-time clock for a Unix timestamp.
pub fn clock_of(ts: i64) -> String {
    let secs = (ts + 8 * 3_600).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", secs / 3_600, (secs % 3_600) / 60, secs % 60)
}

fn format_age(secs: i64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else {
        format!("{}h", secs / 3600)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Quote;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn load_and_save_round_trip() {
        let _h = MockHost::install().with_capabilities(&["storage"]);
        let mut s = State::load();
        s.watch.push(WatchItem { symbol: "sh600519".into(), alias: None });
        s.snapshot = Some(Snapshot {
            fetched_at: 123,
            source: "腾讯行情".into(),
            quotes: vec![Quote { symbol: "sh600519".into(), ..Default::default() }],
        });
        s.save_watch().unwrap();
        s.save_snapshot().unwrap();
        let restored = State::load();
        assert_eq!(restored.watch, s.watch);
        assert_eq!(restored.snapshot.unwrap().fetched_at, 123);
    }

    #[test]
    fn corrupt_storage_falls_back_to_empty() {
        let _h = MockHost::install().with_capabilities(&["storage"]);
        host::storage::set(WATCH, "not-json").unwrap();
        host::storage::set(QUOTES, "{").unwrap();
        let s = State::load();
        assert!(s.watch.is_empty());
        assert!(s.snapshot.is_none());
    }

    #[test]
    fn interval_is_clamped() {
        let _h = MockHost::install().with_capabilities(&["storage"]);
        assert_eq!(interval_sec(), DEFAULT_INTERVAL_SECS);
        host::storage::set(INTERVAL_KEY, "999").unwrap();
        assert_eq!(interval_sec(), 300);
        host::storage::set(INTERVAL_KEY, "1").unwrap();
        assert_eq!(interval_sec(), 3);
    }

    #[test]
    fn status_reports_stale_and_error() {
        let _h = MockHost::install().with_capabilities(&["storage"]);
        let mut s = State::load();
        s.snapshot = Some(Snapshot { fetched_at: now_secs() - 500, source: "腾讯行情".into(), quotes: vec![] });
        s.meta.last_error = Some("HTTP 500".into());
        let text = s.status_text();
        assert!(text.contains("陈旧"));
        assert!(text.contains("HTTP 500"));
    }
}
