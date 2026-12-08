//! Persisted state. The wasm instance is reclaimed after five idle minutes,
//! so `host::storage` is the only source of truth; memory is just a cache.

use crate::{
    model::{Snapshot, WatchItem},
    prefs::Prefs,
};
use openidea_plugin::{Error, LogLevel, host};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

const WATCH: &str = "watch.v1";
const QUOTES: &str = "quotes.v1";
const META: &str = "meta.v1";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub last_fetch_at: i64,
    pub failures: u32,
    pub last_error: Option<String>,
    /// Consecutive fetches that came back dated before today. Inside session
    /// hours that means a holiday (or a very late print), so the poll timer
    /// backs off instead of hammering the feed.
    #[serde(default)]
    pub stale_polls: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub watch: Vec<WatchItem>,
    pub snapshot: Option<Snapshot>,
    pub meta: Meta,
    pub prefs: Prefs,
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
            prefs: Prefs::load(),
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

    pub fn save_prefs(&self) -> Result<(), Error> {
        self.prefs.save()
    }

    pub fn status_text(&self) -> String {
        let base = match &self.snapshot {
            Some(s) => {
                let age = now_secs().saturating_sub(s.fetched_at);
                let stale = if age > 180 { crate::text::pick(" · 陈旧", " stale") } else { "" };
                let age_text = format_age(age);
                if crate::text::is_zh() {
                    format!("{} 只 · {} · {age_text} 前{stale}", self.watch.len(), s.source)
                } else {
                    format!("{} symbols · {} · {age_text} ago{stale}", self.watch.len(), s.source)
                }
            }
            None => {
                if crate::text::is_zh() {
                    format!("{} 只 · 未拉取", self.watch.len())
                } else {
                    format!("{} symbols · not fetched", self.watch.len())
                }
            }
        };
        match &self.meta.last_error {
            Some(e) => format!("{base} · {e}"),
            None => base,
        }
    }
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
        s.watch.push(WatchItem { symbol: "sh600519".into(), ..Default::default() });
        s.snapshot = Some(Snapshot {
            fetched_at: 123,
            source: "腾讯行情".into(),
            quotes: vec![Quote { symbol: "sh600519".into(), ..Default::default() }],
            indices: vec![Quote { symbol: "sh000001".into(), ..Default::default() }],
        });
        s.save_watch().unwrap();
        s.save_snapshot().unwrap();
        let restored = State::load();
        assert_eq!(restored.watch, s.watch);
        let snap = restored.snapshot.unwrap();
        assert_eq!(snap.fetched_at, 123);
        assert_eq!(snap.indices.len(), 1);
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
    fn prefs_survive_a_reload() {
        let _h = MockHost::install().with_capabilities(&["storage"]);
        let mut s = State::load();
        s.prefs.layout = "table".into();
        s.save_prefs().unwrap();
        assert_eq!(State::load().prefs.layout, "table");
    }

    #[test]
    fn status_reports_stale_and_error() {
        let h = MockHost::install().with_capabilities(&["storage"]);
        h.set_locale("zh-CN");
        let mut s = State::load();
        s.snapshot =
            Some(Snapshot { fetched_at: now_secs() - 500, source: "腾讯行情".into(), ..Default::default() });
        s.meta.last_error = Some("HTTP 500".into());
        let text = s.status_text();
        assert!(text.contains("陈旧"));
        assert!(text.contains("HTTP 500"));
    }
}
