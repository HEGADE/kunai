// Dates for Settings: RFC 3339 in and out (what the scheduler speaks), local
// wall time for what a person reads and types, and "in 3h 12m" for when a job
// fires next.
//
// The crate has no calendar library, and one is not worth a dependency for
// four functions. The civil-date arithmetic is Howard Hinnant's well-known
// days-from-civil algorithm. The local UTC offset is asked of the system's own
// `date` (present on Linux and macOS alike) once per run; that is the offset
// now, so a time typed across a daylight-saving change is read an hour off,
// which is the accepted cost.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Seconds east of UTC, e.g. +19800 for India.
pub fn local_offset() -> i64 {
    static OFF: OnceLock<i64> = OnceLock::new();
    *OFF.get_or_init(|| {
        std::process::Command::new("date")
            .arg("+%z")
            .output()
            .ok()
            .and_then(|o| parse_offset(String::from_utf8_lossy(&o.stdout).trim()))
            .unwrap_or(0)
    })
}

/// "+0530" / "-08:00" / "Z" -> seconds east of UTC.
fn parse_offset(s: &str) -> Option<i64> {
    if s == "Z" || s == "z" {
        return Some(0);
    }
    let sign = match s.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let digits: String = s[1..].chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() != 4 {
        return None;
    }
    let h: i64 = digits[..2].parse().ok()?;
    let m: i64 = digits[2..].parse().ok()?;
    Some(sign * (h * 3600 + m * 60))
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// "2026-12-05T10:00:00Z", "...T10:00:00.123+05:30" -> unix seconds. A zero
/// Go time (year 1) and anything unparseable are None.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.len() < 19 {
        return None;
    }
    let num = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, se) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if y < 2000 {
        return None;
    }
    let mut rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        rest = frac.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let off = parse_offset(rest)?;
    Some(days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se - off)
}

/// Unix seconds -> "2026-12-05T10:00:00Z".
pub fn format_rfc3339(secs: i64) -> String {
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Local wall time typed as "2026-12-06 09:30" (a "T" works too) -> unix
/// seconds, at the given offset.
pub fn parse_local(s: &str, offset: i64) -> Option<i64> {
    let s = s.trim().replace('T', " ");
    let (date, time) = s.split_once(' ')?;
    let mut dp = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (dp.next()??, dp.next()??, dp.next()??);
    let mut tp = time.trim().split(':').map(|p| p.parse::<i64>().ok());
    let (h, mi) = (tp.next()??, tp.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(0..24).contains(&h) || !(0..60).contains(&mi) || y < 2000 {
        return None;
    }
    Some(days_from_civil(y, m, d) * 86400 + h * 3600 + mi * 60 - offset)
}

/// Unix seconds -> local "2026-12-06 09:30", the shape parse_local reads.
pub fn format_local(secs: i64, offset: i64) -> String {
    let t = secs + offset;
    let (days, rem) = (t.div_euclid(86400), t.rem_euclid(86400));
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, rem % 3600 / 60)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Unix seconds -> "Dec 6, 09:30" in local time.
pub fn short_local(secs: i64, offset: i64) -> String {
    let t = secs + offset;
    let (days, rem) = (t.div_euclid(86400), t.rem_euclid(86400));
    let (_, m, d) = civil_from_days(days);
    format!("{} {d}, {:02}:{:02}", MONTHS[(m - 1) as usize], rem / 3600, rem % 3600 / 60)
}

/// Unix seconds -> "6 Dec 2026" in local time.
pub fn day_local(secs: i64, offset: i64) -> String {
    let (y, m, d) = civil_from_days((secs + offset).div_euclid(86400));
    format!("{d} {} {y}", MONTHS[(m - 1) as usize])
}

/// "in 3h 12m", "2d 4h ago", the web's rel().
pub fn relative(at: i64, now: i64) -> String {
    let s = (at - now).abs();
    let (d, h, m) = (s / 86400, s % 86400 / 3600, s % 3600 / 60);
    let parts = if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    };
    if at < now { format!("{parts} ago") } else { format!("in {parts}") }
}

/// "5m ago", the web's shortAgo, for when a device was last seen.
pub fn ago(at: i64, now: i64) -> String {
    let s = (now - at).max(0);
    if s < 60 {
        "just now".into()
    } else if s < 3600 {
        format!("{}m ago", s / 60)
    } else if s < 86400 {
        format!("{}h ago", s / 3600)
    } else {
        format!("{}d ago", s / 86400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let t = parse_rfc3339("2026-12-05T10:00:00Z").unwrap();
        assert_eq!(format_rfc3339(t), "2026-12-05T10:00:00Z");
        assert_eq!(parse_rfc3339("2026-12-05T15:30:00.5+05:30"), Some(t));
        assert_eq!(parse_rfc3339("0001-01-01T00:00:00Z"), None);
        assert_eq!(parse_rfc3339(""), None);
        assert_eq!(format_rfc3339(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn local_wall_time() {
        let ist = 19800;
        let t = parse_local("2026-12-06 09:30", ist).unwrap();
        assert_eq!(format_rfc3339(t), "2026-12-06T04:00:00Z");
        assert_eq!(format_local(t, ist), "2026-12-06 09:30");
        assert_eq!(short_local(t, ist), "Dec 6, 09:30");
        assert_eq!(parse_local("2026-12-06T09:30", 0), parse_rfc3339("2026-12-06T09:30:00Z"));
        assert_eq!(parse_local("tomorrow", 0), None);
        assert_eq!(parse_local("2026-13-01 10:00", 0), None);
        assert_eq!(parse_offset("+0530"), Some(19800));
        assert_eq!(parse_offset("-0800"), Some(-28800));
    }

    #[test]
    fn relative_like_the_web() {
        assert_eq!(relative(1000 + 3 * 3600 + 12 * 60, 1000), "in 3h 12m");
        assert_eq!(relative(1000 - 2 * 86400 - 4 * 3600, 1000), "2d 4h ago");
        assert_eq!(relative(1000 + 59, 1000), "in 0m");
        assert_eq!(ago(1000, 1000 + 7200), "2h ago");
    }
}
