// The battery as the app reads it: pure, so every rule the design states is
// a test rather than a picture.
//
// - The instrument is 50 cells, each 2%. A cell is full once the level
//   reaches its top (`filled = round(level / 2)`); the cell a threshold sits
//   in is `ceil(value / 2)`.
// - Its colour follows the battery's state and nothing else: ink while fine,
//   warn at or below the low alert ON BATTERY, danger at or below critical,
//   grey while the machine is offline and this is only its last reading.
// - A machine row carries a small battery and its level ONLY while that
//   machine is on battery, or was last seen on battery while offline (then
//   with the time it was last heard from). On power it says nothing: a glyph
//   on every row would say "fine" twelve times and stop being read.

use super::wire::{Power, PowerSettings};

/// How many cells the instrument has, and how much each holds.
pub const CELLS: i64 = 50;

/// How many cells are full at `level`.
pub fn filled(level: i64) -> i64 {
    ((level.clamp(0, 100) as f64) / 2.).round() as i64
}

/// The cell (1-based) a percentage sits in.
pub fn cell_of(pct: i64) -> i64 {
    ((pct.clamp(0, 100) as f64) / 2.).ceil().max(1.) as i64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Fine,
    Low,
    Critical,
    /// Offline: the last reading, frozen.
    Gone,
}

pub fn mood(p: &Power, s: &PowerSettings, offline: bool) -> Mood {
    if offline {
        Mood::Gone
    } else if p.level <= s.critical_at && p.on_battery() {
        Mood::Critical
    } else if p.level <= s.low_at && p.on_battery() {
        Mood::Low
    } else {
        Mood::Fine
    }
}

/// What one cell of the instrument is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Full,
    /// The next cell while charging: it breathes.
    Next,
    /// Above the charge limit: capacity held back on purpose, a dash.
    Held,
    /// An empty cell a threshold sits in.
    Mark,
    Empty,
}

/// The 50 cells, left to right.
pub fn cells(p: &Power, s: &PowerSettings) -> Vec<Cell> {
    let full = filled(p.level);
    let marks = [s.critical_at, s.low_at, p.limit].into_iter().filter(|v| *v > 0).map(cell_of).collect::<Vec<_>>();
    (1..=CELLS)
        .map(|k| {
            if k <= full {
                Cell::Full
            } else if p.charging && k == full + 1 {
                Cell::Next
            } else if p.limit > 0 && k > cell_of(p.limit) {
                Cell::Held
            } else if marks.contains(&k) {
                Cell::Mark
            } else {
                Cell::Empty
            }
        })
        .collect()
}

/// "1 h 45 min", "33 min", with the non-breaking spaces the alerts use.
pub fn duration(min: i64) -> String {
    let (h, m) = (min / 60, min % 60);
    match (h, m) {
        (0, m) => format!("{m}\u{a0}min"),
        (h, 0) => format!("{h}\u{a0}h"),
        (h, m) => format!("{h}\u{a0}h\u{a0}{m}\u{a0}min"),
    }
}

/// "16:42", local.
pub fn clock(secs: i64, offset: i64) -> String {
    let t = (secs + offset).rem_euclid(86400);
    format!("{:02}:{:02}", t / 3600, t % 3600 / 60)
}

/// The small battery a machine row carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glyph {
    pub level: i64,
    /// At or below the low alert: the glyph and its number take the warn ink.
    pub warn: bool,
    /// What sits beside it: "18%", or the time it was last heard from.
    pub text: String,
    /// Offline: the sentence a hover shows.
    pub tip: Option<String>,
}

/// The glyph a machine row shows, or None (on power, no battery, or offline
/// without a reading on battery to show).
pub fn glyph(p: Option<&Power>, s: Option<&PowerSettings>, offline: bool, last_seen: Option<i64>, offset: i64) -> Option<Glyph> {
    let p = p.filter(|p| p.on_battery())?;
    if offline {
        let at = clock(last_seen?, offset);
        return Some(Glyph {
            level: p.level,
            warn: false,
            tip: Some(format!("Offline since {at}. Last seen at {}% on battery.", p.level)),
            text: at,
        });
    }
    let low = s.map(|s| s.low_at).unwrap_or(20);
    Some(Glyph { level: p.level, warn: p.level <= low, text: format!("{}%", p.level), tip: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bat(level: i64) -> Power {
        Power { level, source: "battery".into(), ..Default::default() }
    }

    #[test]
    fn a_cell_is_full_once_the_level_reaches_its_top() {
        assert_eq!(filled(0), 0);
        assert_eq!(filled(1), 1); // round(0.5) rounds away from zero
        assert_eq!(filled(2), 1);
        assert_eq!(filled(99), 50);
        assert_eq!(filled(100), 50);
        assert_eq!(filled(18), 9);
        assert_eq!(cell_of(5), 3);
        assert_eq!(cell_of(20), 10);
        assert_eq!(cell_of(80), 40);
    }

    #[test]
    fn the_cells_hold_thresholds_and_the_limit() {
        let s = PowerSettings::default();
        let mut p = bat(18);
        p.limit = 80;
        let c = cells(&p, &s);
        assert_eq!(c.len(), 50);
        assert_eq!(c.iter().filter(|c| **c == Cell::Full).count(), 9);
        assert_eq!(c[9], Cell::Mark); // low 20% sits in cell 10, still empty
        assert_eq!(c[39], Cell::Mark); // the limit's own cell
        assert!(c[40..].iter().all(|c| *c == Cell::Held));
        // Charging: the next cell breathes.
        let p = Power { level: 86, source: "ac".into(), charging: true, ..Default::default() };
        let c = cells(&p, &s);
        assert_eq!(c[43], Cell::Next);
        assert_eq!(c[2], Cell::Full); // critical's cell, full
    }

    #[test]
    fn colour_follows_status() {
        let s = PowerSettings::default();
        assert_eq!(mood(&bat(18), &s, false), Mood::Low);
        assert_eq!(mood(&bat(5), &s, false), Mood::Critical);
        assert_eq!(mood(&bat(64), &s, false), Mood::Fine);
        // Low on power is not low: it is charging.
        assert_eq!(mood(&Power { level: 15, source: "ac".into(), ..Default::default() }, &s, false), Mood::Fine);
        assert_eq!(mood(&bat(12), &s, true), Mood::Gone);
    }

    #[test]
    fn the_glyph_shows_only_on_battery() {
        let s = PowerSettings::default();
        let on_power = Power { level: 80, source: "ac".into(), ..Default::default() };
        assert_eq!(glyph(Some(&on_power), Some(&s), false, None, 0), None);
        assert_eq!(glyph(None, Some(&s), false, None, 0), None);
        let g = glyph(Some(&bat(18)), Some(&s), false, None, 0).unwrap();
        assert_eq!((g.text.as_str(), g.warn), ("18%", true));
        assert!(!glyph(Some(&bat(64)), Some(&s), false, None, 0).unwrap().warn);
        // Offline, last seen on battery at 16:42 UTC: the time, and why.
        let at = 16 * 3600 + 42 * 60;
        let g = glyph(Some(&bat(12)), Some(&s), true, Some(at), 0).unwrap();
        assert_eq!(g.text, "16:42");
        assert_eq!(g.tip.as_deref(), Some("Offline since 16:42. Last seen at 12% on battery."));
        // Offline on power keeps "offline".
        assert_eq!(glyph(Some(&on_power), Some(&s), true, Some(at), 0), None);
    }

    #[test]
    fn durations_read_as_the_alerts_do() {
        assert_eq!(duration(33), "33\u{a0}min");
        assert_eq!(duration(105), "1\u{a0}h\u{a0}45\u{a0}min");
        assert_eq!(duration(120), "2\u{a0}h");
    }
}
