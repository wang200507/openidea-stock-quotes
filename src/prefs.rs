//! Panel preferences, persisted in `host::storage`.
//!
//! The WebView has no storage of its own, so every toggle the page shows is
//! owned here: the page sends a partial patch, this module validates it and
//! writes the whole struct back.

use openidea_plugin::{Error, host};
use serde::{Deserialize, Serialize};

pub const PREFS_KEY: &str = "prefs.v1";
pub const LEGACY_INTERVAL_KEY: &str = "web.intervalSec";
pub const DEFAULT_INTERVAL_SECS: u32 = 10;

/// Every column the table view knows about, in the default order.
pub const ALL_COLUMNS: [&str; 17] = [
    "code", "name", "price", "pct", "change", "prevClose", "open", "high", "low", "volume",
    "amount", "turnover", "cost", "shares", "pnl", "pnlPct", "time",
];

pub fn preset_columns(preset: &str) -> Option<Vec<String>> {
    let cols: &[&str] = match preset {
        "std" => &["code", "name", "price", "pct", "change", "prevClose", "volume"],
        "lite" => &["code", "name", "price", "pct"],
        "all" => &ALL_COLUMNS,
        _ => return None,
    };
    Some(cols.iter().map(|c| c.to_string()).collect())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    /// `cn` red-up, `intl` green-up, `cbf` colour-blind safe.
    pub color_scheme: String,
    /// `card` or `table`.
    pub layout: String,
    /// `tabs` (自选/持仓), `merged` (one list), `watch` (自选 only).
    pub organize: String,
    /// `compact`, `normal`, `loose`.
    pub density: String,
    /// `s`, `m`, `l`.
    pub font_size: String,
    /// Price decimals for non-HK quotes.
    pub decimals: usize,
    /// `min`, `std`, `full`.
    pub card_detail: String,
    pub show_index_bar: bool,
    pub show_range_bar: bool,
    /// `std`, `lite`, `all`, `custom`.
    pub table_preset: String,
    pub table_header: bool,
    /// Visible table columns, in display order.
    pub columns: Vec<String>,
    pub hidden: bool,
    pub hide_names: bool,
    pub hide_prices: bool,
    /// `index`, `watch`, `off`.
    pub status_bar: String,
    pub interval_sec: u32,
    pub auto_refresh: bool,
    /// `None` follows the watchlist (all A-shares → session hours only);
    /// `Some(true)` forces A-share session hours, `Some(false)` polls all day.
    pub session_only: Option<bool>,
    /// `auto`, `zh` or `en` for the WebView text.
    pub lang: String,
    /// Absolute change percent that triggers a notification; 0 disables it.
    pub alert_pct: f64,
    /// `manual`, `code`, `name`, `price`, `pct`, `change`, `volume`, `pnl`.
    pub sort_by: String,
    pub sort_desc: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            color_scheme: "cn".into(),
            layout: "card".into(),
            organize: "tabs".into(),
            density: "normal".into(),
            font_size: "m".into(),
            decimals: 2,
            card_detail: "std".into(),
            show_index_bar: true,
            show_range_bar: true,
            table_preset: "std".into(),
            table_header: true,
            columns: preset_columns("std").unwrap_or_default(),
            hidden: false,
            hide_names: true,
            hide_prices: true,
            status_bar: "index".into(),
            interval_sec: DEFAULT_INTERVAL_SECS,
            auto_refresh: true,
            session_only: None,
            lang: "auto".into(),
            alert_pct: 0.0,
            sort_by: "manual".into(),
            sort_desc: false,
        }
    }
}

fn one_of(value: &str, allowed: &[&str]) -> Option<String> {
    allowed.contains(&value).then(|| value.to_string())
}

impl Prefs {
    pub fn load() -> Self {
        let stored = host::storage::get(PREFS_KEY).ok().flatten();
        let mut prefs: Self = stored
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or_default();
        if stored.is_none() {
            // Pre-0.2 installs kept only the refresh interval.
            if let Some(secs) = host::storage::get(LEGACY_INTERVAL_KEY)
                .ok()
                .flatten()
                .and_then(|s| s.trim().parse::<u32>().ok())
            {
                prefs.interval_sec = secs.clamp(3, 300);
            }
        }
        prefs.normalize();
        prefs
    }

    pub fn save(&self) -> Result<(), Error> {
        host::storage::set(PREFS_KEY, &serde_json::to_string(self).unwrap_or_default())
    }

    /// Repair anything a hand-edited or older payload could get wrong.
    fn normalize(&mut self) {
        self.interval_sec = self.interval_sec.clamp(3, 300);
        self.decimals = self.decimals.clamp(1, 4);
        if !(0.0..=20.0).contains(&self.alert_pct) || !self.alert_pct.is_finite() {
            self.alert_pct = 0.0;
        }
        self.columns = self
            .columns
            .iter()
            .filter(|c| ALL_COLUMNS.contains(&c.as_str()))
            .cloned()
            .collect();
        self.columns.dedup();
        if self.columns.is_empty() {
            self.columns = preset_columns("std").unwrap_or_default();
            self.table_preset = "std".into();
        }
        if preset_columns(&self.table_preset).is_none() && self.table_preset != "custom" {
            self.table_preset = "custom".into();
        }
    }

    /// Apply a partial patch from the page. Unknown keys and out-of-range
    /// values are ignored; returns whether anything changed.
    pub fn apply(&mut self, patch: &serde_json::Value) -> bool {
        let Some(obj) = patch.as_object() else { return false };
        let before = self.clone();

        let text = |key: &str| obj.get(key).and_then(|v| v.as_str());
        let flag = |key: &str| obj.get(key).and_then(|v| v.as_bool());

        if let Some(v) = text("colorScheme").and_then(|v| one_of(v, &["cn", "intl", "cbf"])) {
            self.color_scheme = v;
        }
        if let Some(v) = text("layout").and_then(|v| one_of(v, &["card", "table"])) {
            self.layout = v;
        }
        if let Some(v) = text("organize").and_then(|v| one_of(v, &["tabs", "merged", "watch"])) {
            self.organize = v;
        }
        if let Some(v) = text("density").and_then(|v| one_of(v, &["compact", "normal", "loose"])) {
            self.density = v;
        }
        if let Some(v) = text("fontSize").and_then(|v| one_of(v, &["s", "m", "l"])) {
            self.font_size = v;
        }
        if let Some(v) = text("cardDetail").and_then(|v| one_of(v, &["min", "std", "full"])) {
            self.card_detail = v;
        }
        if let Some(v) = text("statusBar").and_then(|v| one_of(v, &["index", "watch", "off"])) {
            self.status_bar = v;
        }
        if let Some(v) = text("sortBy").and_then(|v| {
            one_of(v, &["manual", "code", "name", "price", "pct", "change", "volume", "pnl"])
        }) {
            self.sort_by = v;
        }
        if let Some(v) = obj.get("decimals").and_then(|v| v.as_u64()) {
            self.decimals = (v as usize).clamp(1, 4);
        }
        if let Some(v) = obj.get("intervalSec").and_then(|v| v.as_u64()) {
            self.interval_sec = (v as u32).clamp(3, 300);
        }
        if let Some(v) = obj.get("alertPct").and_then(|v| v.as_f64()) {
            if v.is_finite() {
                self.alert_pct = v.clamp(0.0, 20.0);
            }
        }
        for (key, slot) in [
            ("showIndexBar", &mut self.show_index_bar),
            ("showRangeBar", &mut self.show_range_bar),
            ("tableHeader", &mut self.table_header),
            ("hidden", &mut self.hidden),
            ("hideNames", &mut self.hide_names),
            ("hidePrices", &mut self.hide_prices),
            ("autoRefresh", &mut self.auto_refresh),
            ("sortDesc", &mut self.sort_desc),
        ] {
            if let Some(v) = flag(key) {
                *slot = v;
            }
        }
        // Three states: `null` follows the watchlist, a boolean pins it.
        if let Some(v) = obj.get("sessionOnly") {
            if v.is_null() {
                self.session_only = None;
            } else if let Some(b) = v.as_bool() {
                self.session_only = Some(b);
            }
        }
        if let Some(v) = text("lang").and_then(|v| one_of(v, &["auto", "zh", "en"])) {
            self.lang = v;
        }
        if let Some(v) = text("tablePreset").and_then(|v| one_of(v, &["std", "lite", "all", "custom"]))
        {
            self.table_preset = v.clone();
            if let Some(cols) = preset_columns(&v) {
                self.columns = cols;
            }
        }
        if let Some(list) = obj.get("columns").and_then(|v| v.as_array()) {
            let cols: Vec<String> = list
                .iter()
                .filter_map(|v| v.as_str())
                .filter(|c| ALL_COLUMNS.contains(c))
                .map(|c| c.to_string())
                .collect();
            if !cols.is_empty() {
                self.columns = cols;
                self.table_preset = "custom".into();
            }
        }

        self.normalize();
        *self != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    fn host() -> MockHost {
        MockHost::install().with_capabilities(&["storage"])
    }

    #[test]
    fn defaults_are_a_sane_first_run() {
        let p = Prefs::default();
        assert_eq!(p.layout, "card");
        assert_eq!(p.interval_sec, DEFAULT_INTERVAL_SECS);
        assert!(p.show_index_bar);
        assert!(!p.hidden);
        assert_eq!(p.columns, preset_columns("std").unwrap());
    }

    #[test]
    fn patch_applies_known_keys_only() {
        let mut p = Prefs::default();
        let changed = p.apply(&serde_json::json!({
            "layout": "table",
            "density": "nonsense",
            "decimals": 9,
            "alertPct": 3.5,
            "unknown": true
        }));
        assert!(changed);
        assert_eq!(p.layout, "table");
        assert_eq!(p.density, "normal");
        assert_eq!(p.decimals, 4);
        assert_eq!(p.alert_pct, 3.5);
    }

    #[test]
    fn preset_switch_replaces_columns_and_custom_keeps_them() {
        let mut p = Prefs::default();
        p.apply(&serde_json::json!({"tablePreset": "lite"}));
        assert_eq!(p.columns, vec!["code", "name", "price", "pct"]);
        p.apply(&serde_json::json!({"columns": ["code", "price", "bogus"]}));
        assert_eq!(p.table_preset, "custom");
        assert_eq!(p.columns, vec!["code", "price"]);
    }

    #[test]
    fn empty_column_patch_is_rejected() {
        let mut p = Prefs::default();
        p.apply(&serde_json::json!({"columns": []}));
        assert_eq!(p.columns, preset_columns("std").unwrap());
    }

    #[test]
    fn interval_is_clamped_and_legacy_key_is_migrated() {
        let h = host();
        host::storage::set(LEGACY_INTERVAL_KEY, "30").unwrap();
        assert_eq!(Prefs::load().interval_sec, 30);
        let mut p = Prefs::load();
        p.apply(&serde_json::json!({"intervalSec": 9999}));
        assert_eq!(p.interval_sec, 300);
        p.apply(&serde_json::json!({"intervalSec": 1}));
        assert_eq!(p.interval_sec, 3);
        p.save().unwrap();
        assert_eq!(Prefs::load().interval_sec, 3);
        let _ = h;
    }

    #[test]
    fn session_policy_is_three_way_and_defaults_to_auto() {
        let mut p = Prefs::default();
        assert_eq!(p.session_only, None, "auto by default");
        assert!(p.apply(&serde_json::json!({"sessionOnly": true})));
        assert_eq!(p.session_only, Some(true));
        assert!(p.apply(&serde_json::json!({"sessionOnly": false})));
        assert_eq!(p.session_only, Some(false));
        assert!(p.apply(&serde_json::json!({"sessionOnly": null})));
        assert_eq!(p.session_only, None, "null restores automatic mode");
    }

    #[test]
    fn lang_accepts_known_tags_only() {
        let mut p = Prefs::default();
        assert_eq!(p.lang, "auto");
        assert!(p.apply(&serde_json::json!({"lang": "en"})));
        assert_eq!(p.lang, "en");
        assert!(!p.apply(&serde_json::json!({"lang": "de"})));
        assert_eq!(p.lang, "en");
    }

    #[test]
    fn corrupt_payload_falls_back_to_defaults() {
        let _h = host();
        host::storage::set(PREFS_KEY, "{not json").unwrap();
        assert_eq!(Prefs::load(), Prefs::default());
    }
}
