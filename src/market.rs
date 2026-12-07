//! A-share session clock. The panel shows whether the market is open so a
//! frozen price during the day is not mistaken for a stalled feed.

/// Beijing time is UTC+8 all year, so a fixed offset is enough.
const BEIJING_OFFSET: i64 = 8 * 3_600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarketStatus {
    pub label: &'static str,
    pub live: bool,
}

/// `(days since epoch, seconds of day)` in Beijing time.
fn beijing(ts: i64) -> (i64, i64) {
    let local = ts + BEIJING_OFFSET;
    (local.div_euclid(86_400), local.rem_euclid(86_400))
}

/// 0 = Sunday … 6 = Saturday. 1970-01-01 was a Thursday.
pub fn weekday(ts: i64) -> u32 {
    (beijing(ts).0 + 4).rem_euclid(7) as u32
}

/// `yyyy-MM-dd` in Beijing time.
pub fn today(ts: i64) -> String {
    let (days, _) = beijing(ts);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `quote_day` is the `yyyy-MM-dd` prefix of the freshest index timestamp.
/// A weekday inside session hours whose quotes are still dated yesterday is a
/// holiday, not a stalled feed.
pub fn status(ts: i64, quote_day: Option<&str>) -> MarketStatus {
    let (_, secs) = beijing(ts);
    let minutes = secs / 60;
    let wd = weekday(ts);

    if wd == 0 || wd == 6 {
        return MarketStatus { label: "周末休市", live: false };
    }
    let morning = (9 * 60 + 30..11 * 60 + 30).contains(&minutes);
    let afternoon = (13 * 60..15 * 60).contains(&minutes);
    if morning || afternoon {
        if let Some(day) = quote_day {
            if day != today(ts) {
                return MarketStatus { label: "休市", live: false };
            }
        }
        return MarketStatus { label: "交易中", live: true };
    }
    if (11 * 60 + 30..13 * 60).contains(&minutes) {
        MarketStatus { label: "午间休市", live: false }
    } else if minutes < 9 * 60 + 30 {
        MarketStatus { label: "未开盘", live: false }
    } else {
        MarketStatus { label: "已休市", live: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `2026-12-07 10:00:00` Beijing, a Monday.
    fn at(y: i64, m: u32, d: u32, hh: i64, mm: i64) -> i64 {
        // Days from civil, then back to a Unix timestamp in Beijing time.
        let y2 = if m <= 2 { y - 1 } else { y };
        let era = y2.div_euclid(400);
        let yoe = y2 - era * 400;
        let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
        let doy = (153 * mp + 2) / 5 + d as i64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        (days * 86_400 + hh * 3_600 + mm * 60) - BEIJING_OFFSET
    }

    #[test]
    fn today_and_weekday_are_beijing_based() {
        let ts = at(2026, 12, 7, 10, 0);
        assert_eq!(today(ts), "2026-12-07");
        assert_eq!(weekday(ts), 1, "2026-12-07 is a Monday");
        // 23:30 Beijing on the 7th is 15:30 UTC on the same day.
        assert_eq!(today(at(2026, 12, 7, 23, 30)), "2026-12-07");
    }

    #[test]
    fn session_windows() {
        let open = status(at(2026, 12, 7, 10, 0), Some("2026-12-07"));
        assert!(open.live);
        assert_eq!(open.label, "交易中");
        assert_eq!(status(at(2026, 12, 7, 12, 0), Some("2026-12-07")).label, "午间休市");
        assert_eq!(status(at(2026, 12, 7, 9, 0), Some("2026-12-07")).label, "未开盘");
        assert_eq!(status(at(2026, 12, 7, 16, 0), Some("2026-12-07")).label, "已休市");
        assert_eq!(status(at(2026, 12, 12, 10, 0), Some("2026-12-12")).label, "周末休市");
    }

    #[test]
    fn stale_quote_day_inside_session_reads_as_a_holiday() {
        let s = status(at(2026, 12, 7, 10, 0), Some("2026-12-04"));
        assert!(!s.live);
        assert_eq!(s.label, "休市");
    }
}
