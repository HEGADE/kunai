// The arithmetic every chart renderer must do identically: where an axis
// starts and ends, which ticks it carries, how a number and a date are read
// and written. This is the twin of internal/chart/scale.go (and of the web's
// web/src/lib/chart/scale.ts); internal/chart/testdata/format.json pins all
// three to the same answers, and the tests below read that file. Change one,
// change the others and the fixtures in the same commit.

/// A nice domain and the ticks across it.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub lo: f64,
    pub hi: f64,
    pub step: f64,
    pub ticks: Vec<f64>,
}

/// Extends [lo, hi] outwards to round numbers and lists about five ticks, at
/// steps of 1, 2, 2.5 or 5 times a power of ten. `zero` keeps 0 inside the
/// domain, which a bar or an area needs: its length IS the value.
pub fn nice_scale(mut lo: f64, mut hi: f64, zero: bool) -> Scale {
    if zero {
        lo = lo.min(0.);
        hi = hi.max(0.);
    }
    if lo == hi {
        let pad = if lo.abs() * 0.1 == 0. { 1. } else { lo.abs() * 0.1 };
        if lo >= 0. && (zero || lo == 0.) {
            lo = 0.;
            hi += pad;
        } else {
            lo -= pad;
            hi += pad;
        }
    }
    let raw = (hi - lo) / 5.;
    let mut mag = 10f64.powf(raw.log10().floor());
    // log10 is not exact at powers of ten everywhere, so the magnitude is
    // corrected by hand rather than trusted (as the Go twin does).
    if mag * 10. <= raw {
        mag *= 10.;
    }
    if mag > raw {
        mag /= 10.;
    }
    let r = raw / mag;
    let m = if r <= 1. {
        1.
    } else if r <= 2. {
        2.
    } else if r <= 2.5 {
        2.5
    } else if r <= 5. {
        5.
    } else {
        10.
    };
    let step = m * mag;
    let k0 = (lo / step + 1e-9).floor();
    let k1 = (hi / step - 1e-9).ceil();
    let mut ticks = Vec::new();
    let mut k = k0;
    while k <= k1 + 1e-9 {
        ticks.push(clean(k * step));
        k += 1.;
    }
    Scale { lo: clean(k0 * step), hi: clean(k1 * step), step, ticks }
}

/// Drops float noise by rounding to 12 significant digits.
fn clean(v: f64) -> f64 {
    let c: f64 = format!("{v:.11e}").parse().unwrap_or(v);
    if c == 0. { 0. } else { c }
}

fn decimals_for(step: f64) -> usize {
    for d in 0..6 {
        let p = step * 10f64.powi(d as i32);
        if (p - p.round()).abs() < 1e-6 * p.max(1.) {
            return d;
        }
    }
    6
}

fn compact_unit(max_abs: f64) -> (f64, &'static str) {
    if max_abs >= 1e9 {
        (1e9, "B")
    } else if max_abs >= 1e6 {
        (1e6, "M")
    } else if max_abs >= 1e4 {
        (1e3, "K")
    } else {
        (1., "")
    }
}

/// A scale's ticks as text: in full under 10,000, compact on an axis that
/// reaches it, the decimals the step needs, and a currency or percent sign.
pub fn tick_labels(sc: &Scale, unit: &str) -> Vec<String> {
    let max_abs = sc.ticks.iter().fold(0f64, |m, t| m.max(t.abs()));
    let (div, suffix) = compact_unit(max_abs);
    let d = decimals_for(sc.step / div);
    sc.ticks
        .iter()
        .map(|&t| {
            if t == 0. {
                tick_unit("0", unit)
            } else {
                tick_unit(&format!("{}{suffix}", group(&fixed(t / div, d))), unit)
            }
        })
        .collect()
}

/// One value for a tooltip or a table.
pub fn format_value(v: f64, unit: &str) -> String {
    let a = v.abs();
    let s = if a >= 1e6 {
        let (div, suffix) = compact_unit(a);
        format!("{}{suffix}", group(&trim(&fixed(v / div, 2))))
    } else if a >= 1. || a == 0. {
        group(&trim(&fixed(v, 2)))
    } else {
        trim(&fixed(v, 4))
    };
    with_unit(&s, unit)
}

/// A currency symbol before the number, a percent sign straight after it,
/// anything else after a space.
pub fn with_unit(s: &str, unit: &str) -> String {
    if unit.is_empty() {
        s.to_string()
    } else if is_currency(unit) {
        match s.strip_prefix('-') {
            Some(rest) => format!("-{unit}{rest}"),
            None => format!("{unit}{s}"),
        }
    } else if unit == "%" {
        format!("{s}%")
    } else {
        format!("{s} {unit}")
    }
}

/// An axis tick carries only a currency or percent sign; any other unit goes
/// in the axis title once.
pub fn tick_unit(s: &str, unit: &str) -> String {
    if is_currency(unit) || unit == "%" { with_unit(s, unit) } else { s.to_string() }
}

/// An axis's title with the unit its ticks do not carry: "Latency (ms)".
pub fn axis_title(label: &str, field: &str, unit: &str) -> String {
    let mut t = if label.is_empty() { field.to_string() } else { label.to_string() };
    if !unit.is_empty() && !is_currency(unit) && unit != "%" {
        t.push_str(&format!(" ({unit})"));
    }
    t
}

fn is_currency(u: &str) -> bool {
    matches!(u, "$" | "€" | "£" | "¥" | "₹")
}

fn fixed(v: f64, d: usize) -> String {
    let s = format!("{v:.d$}");
    if s.trim_matches(|c| c == '-' || c == '0' || c == '.').is_empty() {
        return s.trim_start_matches('-').to_string();
    }
    s
}

fn trim(s: &str) -> String {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() }
}

fn group(s: &str) -> String {
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let (int, frac) = match s.find('.') {
        Some(i) => (&s[..i], &s[i..]),
        None => (s, ""),
    };
    let mut out = String::new();
    let n = int.len();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out.push_str(frac);
    if neg { format!("-{out}") } else { out }
}

/// The ISO 8601 shapes a model writes (a month, a day, a time with or without
/// seconds and zone) as milliseconds since the epoch. No zone reads as UTC, so
/// every renderer places it identically whatever the reader's clock says.
pub fn parse_time(s: &str) -> Option<f64> {
    let b = s.trim().as_bytes();
    let mut i = 0;
    let num = |i: &mut usize, n: usize| -> Option<i64> {
        let part = b.get(*i..*i + n)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        *i += n;
        std::str::from_utf8(part).ok()?.parse().ok()
    };
    let lit = |i: &mut usize, c: u8| -> bool {
        if b.get(*i) == Some(&c) {
            *i += 1;
            true
        } else {
            false
        }
    };
    let y = num(&mut i, 4)?;
    if !lit(&mut i, b'-') {
        return None;
    }
    let mo = num(&mut i, 2)?;
    let (mut d, mut h, mut mi, mut sec) = (1, 0, 0, 0);
    if b.get(i) == Some(&b'-') {
        i += 1;
        d = num(&mut i, 2)?;
        if matches!(b.get(i), Some(b'T') | Some(b' ')) {
            i += 1;
            h = num(&mut i, 2)?;
            if !lit(&mut i, b':') {
                return None;
            }
            mi = num(&mut i, 2)?;
            if lit(&mut i, b':') {
                sec = num(&mut i, 2)?;
                if lit(&mut i, b'.') {
                    let start = i;
                    while b.get(i).is_some_and(u8::is_ascii_digit) {
                        i += 1;
                    }
                    if i == start {
                        return None;
                    }
                }
            }
        }
    }
    let mut offset = 0i64;
    match b.get(i) {
        None => {}
        Some(b'Z') => i += 1,
        Some(&c) if c == b'+' || c == b'-' => {
            i += 1;
            let zh = num(&mut i, 2)?;
            lit(&mut i, b':');
            let zm = num(&mut i, 2)?;
            offset = (if c == b'-' { -1 } else { 1 }) * (zh * 3600 + zm * 60);
        }
        _ => return None,
    }
    if i != b.len() || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let days = days_from_civil(y, mo, d);
    Some((days * 86_400_000 + (h * 3600 + mi * 60 + sec) * 1000 - offset * 1000) as f64)
}

/// A temporal x value: an ISO string, or a number already in epoch ms.
pub fn time_of(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => parse_time(s),
        _ => None,
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn format_fixture() -> Value {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../internal/chart/testdata/format.json");
        serde_json::from_str(&std::fs::read_to_string(p).expect("format.json")).unwrap()
    }

    #[test]
    fn values_match_the_shared_fixture() {
        for c in format_fixture()["values"].as_array().unwrap() {
            let got = format_value(c["v"].as_f64().unwrap(), c["unit"].as_str().unwrap());
            assert_eq!(got, c["want"].as_str().unwrap(), "{c}");
        }
    }

    #[test]
    fn scales_match_the_shared_fixture() {
        for c in format_fixture()["scales"].as_array().unwrap() {
            let sc = nice_scale(c["lo"].as_f64().unwrap(), c["hi"].as_f64().unwrap(), c["zero"].as_bool().unwrap());
            let d: Vec<f64> = c["domain"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            let want: Vec<&str> = c["ticks"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
            assert_eq!((sc.lo, sc.hi), (d[0], d[1]), "{c}");
            assert_eq!(tick_labels(&sc, c["unit"].as_str().unwrap()), want, "{c}");
        }
    }

    #[test]
    fn times_match_the_shared_fixture() {
        for c in format_fixture()["times"].as_array().unwrap() {
            let got = parse_time(c["s"].as_str().unwrap());
            assert_eq!(got, c["want"].as_f64(), "{c}");
        }
    }
}
