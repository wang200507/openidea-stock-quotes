//! A-share session clock. The panel shows whether the market is open so a
//! frozen price during the day is not mistaken for a stalled feed.

/// Beijing time is UTC+8 all year, so a fixed offset is enough.
const BEIJING_OFFSET: i64 = 8 * 3_600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarketStatus {
    pub label: &'static str,
    /// Stable identifier the page localises; `label` stays as a fallback.
    pub code: &'static str,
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

/// Where the clock sits inside the trading day, ignoring holidays. The page
/// timer uses this to decide whether polling may run at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Weekend,
    /// Before 09:30 on a weekday.
    PreOpen,
    /// 09:30–11:30.
    Morning,
    /// 11:30–13:00.
    Break,
    /// 13:00–15:00.
    Afternoon,
    /// After 15:00 on a weekday.
    AfterClose,
}

pub fn window(ts: i64) -> Window {
    let (_, secs) = beijing(ts);
    let minutes = secs / 60;
    let wd = weekday(ts);
    if wd == 0 || wd == 6 {
        return Window::Weekend;
    }
    if minutes < 9 * 60 + 30 {
        Window::PreOpen
    } else if minutes < 11 * 60 + 30 {
        Window::Morning
    } else if minutes < 13 * 60 {
        Window::Break
    } else if minutes < 15 * 60 {
        Window::Afternoon
    } else {
        Window::AfterClose
    }
}

/// Seconds until the next opening bell (09:30 or 13:00), skipping weekends.
/// Used to wake the poll timer exactly when trading resumes.
pub fn secs_to_next_open(ts: i64) -> i64 {
    const OPEN_MORNING: i64 = 9 * 3_600 + 30 * 60;
    const OPEN_AFTERNOON: i64 = 13 * 3_600;

    let (days, secs) = beijing(ts);
    let wd = weekday(ts);
    if wd != 0 && wd != 6 {
        for open in [OPEN_MORNING, OPEN_AFTERNOON] {
            if secs < open {
                return open - secs;
            }
        }
    }
    let mut day = days + 1;
    loop {
        let wd = (day + 4).rem_euclid(7);
        if wd != 0 && wd != 6 {
            return (day - days) * 86_400 + OPEN_MORNING - secs;
        }
        day += 1;
    }
}

/// `quote_day` is the `yyyy-MM-dd` prefix of the freshest index timestamp.
/// A weekday inside session hours whose quotes are still dated yesterday is a
/// holiday, not a stalled feed.
pub fn status(ts: i64, quote_day: Option<&str>) -> MarketStatus {
    let (_, secs) = beijing(ts);
    let minutes = secs / 60;
    let wd = weekday(ts);

    if wd == 0 || wd == 6 {
        return MarketStatus { label: "周末休市", code: "weekend", live: false };
    }
    let morning = (9 * 60 + 30..11 * 60 + 30).contains(&minutes);
    let afternoon = (13 * 60..15 * 60).contains(&minutes);
    if morning || afternoon {
        if let Some(day) = quote_day {
            if day != today(ts) {
                return MarketStatus { label: "休市", code: "holiday", live: false };
            }
        }
        return MarketStatus { label: "交易中", code: "live", live: true };
    }
    if (11 * 60 + 30..13 * 60).contains(&minutes) {
        MarketStatus { label: "午间休市", code: "break", live: false }
    } else if minutes < 9 * 60 + 30 {
        MarketStatus { label: "未开盘", code: "preopen", live: false }
    } else {
        MarketStatus { label: "已休市", code: "closed", live: false }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `at(y, m, d, hh, mm)` as a Unix timestamp, in Beijing time.
    pub(crate) fn at(y: i64, m: u32, d: u32, hh: i64, mm: i64) -> i64 {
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

    #[test]
    fn every_status_carries_a_stable_code() {
        assert_eq!(status(at(2026, 12, 7, 10, 0), Some("2026-12-07")).code, "live");
        assert_eq!(status(at(2026, 12, 7, 12, 0), Some("2026-12-07")).code, "break");
        assert_eq!(status(at(2026, 12, 7, 9, 0), Some("2026-12-07")).code, "preopen");
        assert_eq!(status(at(2026, 12, 7, 16, 0), Some("2026-12-07")).code, "closed");
        assert_eq!(status(at(2026, 12, 12, 10, 0), Some("2026-12-12")).code, "weekend");
        assert_eq!(status(at(2026, 12, 7, 10, 0), Some("2026-12-04")).code, "holiday");
    }

    #[test]
    fn window_splits_the_beijing_trading_day() {
        assert_eq!(window(at(2026, 12, 7, 9, 0)), Window::PreOpen);
        assert_eq!(window(at(2026, 12, 7, 9, 30)), Window::Morning);
        assert_eq!(window(at(2026, 12, 7, 12, 0)), Window::Break);
        assert_eq!(window(at(2026, 12, 7, 13, 0)), Window::Afternoon);
        assert_eq!(window(at(2026, 12, 7, 15, 0)), Window::AfterClose);
        assert_eq!(window(at(2026, 12, 12, 10, 0)), Window::Weekend);
    }

    #[test]
    fn next_open_skips_the_lunch_break_and_the_weekend() {
        // 08:00 Monday → 90 minutes to the bell.
        assert_eq!(secs_to_next_open(at(2026, 12, 7, 8, 0)), 90 * 60);
        // Lunch break → 13:00.
        assert_eq!(secs_to_next_open(at(2026, 12, 7, 12, 0)), 3_600);
        // 16:00 Monday → 17.5 hours to Tuesday 09:30.
        assert_eq!(secs_to_next_open(at(2026, 12, 7, 16, 0)), 17 * 3_600 + 30 * 60);
        // Friday after the close → Monday 09:30, 65.5 hours away.
        assert_eq!(secs_to_next_open(at(2026, 12, 11, 16, 0)), 65 * 3_600 + 30 * 60);
        // Saturday noon → Monday 09:30.
        assert_eq!(secs_to_next_open(at(2026, 12, 12, 12, 0)), 45 * 3_600 + 30 * 60);
    }
}
