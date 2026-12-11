// When a modifier on its own counts as a shortcut, as a pure state machine
// fed key presses and releases with their times, so the rules are tested
// with synthetic events rather than a keyboard.
//
// A modifier is also an ordinary key: Option+letter types accents, Ctrl+C
// copies. So it only counts when nothing else happened while it was down:
//
// - A TAP (the quick panel) fires on the release, if the modifier went down
//   with nothing else held, nothing else was pressed before it came up, and
//   it came up within `TAP_MS`. A slow press is somebody changing their mind.
// - A HOLD (pointing, talking) starts once the modifier has been held alone
//   for `HOLD_MS`, and ends on its release. Another key pressed before then
//   cancels it, so Ctrl+C never starts one; once it has started, keys pressed
//   while holding do not end it, only letting go does.
//
// Every rule above reads `down`, the keys held right now as the watcher was
// told, so a release it was never told about is not a small error: a key
// left in `down` makes every later press of the modifier "not alone", and
// the shortcut stops working with nothing to say why. Releases do go
// missing (a key let go while another app has secure keyboard entry on, or
// while focus is moving between apps, or swallowed by somebody else's
// shortcut), so `sync` checks `down` against what the system says is held
// and forgets what is not. The target is only forgotten once the system has
// been seen to report it held during this press: a key that some remapping
// tool makes look like Option never shows in the system's own state, and
// ending a hold the person is still making would be worse than the bug.

use crate::hotkey::spec::Modifier;
use std::collections::HashSet;

/// Longest press-and-release that is still a tap.
pub const TAP_MS: u64 = 400;
/// How long a modifier is held alone before a hold begins.
pub const HOLD_MS: u64 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Tap,
    Hold,
}

/// A key going down or up. `code` is the platform's own key number, only
/// compared with itself; `modifier` says which modifier (and side) it is,
/// when it is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub code: u32,
    pub modifier: Option<Modifier>,
}

/// What the shortcut's owner is told: the same press and release a
/// registered hot key reports. A tap reports both at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Press,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    /// The modifier went down alone at this time.
    Armed(u64),
    /// A hold that has begun.
    Holding,
    /// Down, but not alone: nothing fires until it is released.
    Spoiled,
}

#[derive(Debug)]
pub struct Machine {
    target: Modifier,
    mode: Mode,
    /// Every key down right now, the target included.
    down: HashSet<u32>,
    /// Which of those are the target (two, for an either-side target held
    /// on both sides).
    target_down: HashSet<u32>,
    /// Target keys the system has confirmed held during this press, and so
    /// may be forgotten once it says they are not.
    confirmed: HashSet<u32>,
    phase: Phase,
}

/// What `sync` changed: how many keys it forgot, and what the owner is told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    pub forgot: usize,
    pub out: Option<Out>,
}

impl Machine {
    pub fn new(target: Modifier, mode: Mode) -> Machine {
        Machine { target, mode, down: HashSet::new(), target_down: HashSet::new(), confirmed: HashSet::new(), phase: Phase::Idle }
    }

    pub fn target(&self) -> (Modifier, Mode) {
        (self.target, self.mode)
    }

    fn is_target(&self, k: Key) -> bool {
        k.modifier.is_some_and(|m| self.target.matches(m))
    }

    /// Whether `tick` has anything to do soon (a hold waiting to begin).
    pub fn waiting(&self) -> bool {
        self.mode == Mode::Hold && matches!(self.phase, Phase::Armed(_))
    }

    /// Whether anything is held or under way, so worth checking against the
    /// system.
    pub fn busy(&self) -> bool {
        self.phase != Phase::Idle || !self.down.is_empty()
    }

    /// Whether `code` is held, as far as this machine knows.
    pub fn holds(&self, code: u32) -> bool {
        self.down.contains(&code)
    }

    pub fn down(&mut self, k: Key, now: u64) -> Option<Out> {
        // A key the system repeats while held is not a new press.
        if !self.down.insert(k.code) {
            return self.tick(now);
        }
        if self.is_target(k) {
            self.target_down.insert(k.code);
            if self.phase == Phase::Idle {
                self.phase = if self.down.len() == 1 { Phase::Armed(now) } else { Phase::Spoiled };
            }
            return None;
        }
        // Anything else pressed before a hold begins, or during a tap,
        // means the modifier is being used with it.
        if let Phase::Armed(_) = self.phase {
            self.phase = Phase::Spoiled;
        }
        None
    }

    pub fn up(&mut self, k: Key, now: u64) -> Vec<Out> {
        self.down.remove(&k.code);
        if !self.is_target(k) {
            return Vec::new();
        }
        // An either-side target still held on the other side.
        self.target_down.remove(&k.code);
        self.confirmed.remove(&k.code);
        if !self.target_down.is_empty() {
            return Vec::new();
        }
        let phase = std::mem::replace(&mut self.phase, Phase::Idle);
        match (phase, self.mode) {
            (Phase::Armed(at), Mode::Tap) if now.saturating_sub(at) <= TAP_MS => vec![Out::Press, Out::Release],
            (Phase::Holding, _) => vec![Out::Release],
            _ => Vec::new(),
        }
    }

    /// Time passing with no key events: begins a hold that has waited long
    /// enough.
    pub fn tick(&mut self, now: u64) -> Option<Out> {
        if let (Phase::Armed(at), Mode::Hold) = (self.phase, self.mode)
            && now.saturating_sub(at) >= HOLD_MS
        {
            self.phase = Phase::Holding;
            return Some(Out::Press);
        }
        None
    }

    /// Checks what this machine believes is held against the system:
    /// `held(code)` is Some(true) or Some(false) when the system can say, and
    /// None when it cannot (then nothing is forgotten). A key the system says
    /// is up had its release lost, and is forgotten; if that ends the target,
    /// a hold under way ends with it.
    pub fn sync(&mut self, held: impl Fn(u32) -> Option<bool>) -> Synced {
        let mut forgot = 0;
        let stale: Vec<u32> = self.down.iter().copied().filter(|c| !self.target_down.contains(c) && held(*c) == Some(false)).collect();
        for c in stale {
            self.down.remove(&c);
            forgot += 1;
        }
        if self.target_down.is_empty() {
            return Synced { forgot, out: None };
        }
        let mut gone = Vec::new();
        for &c in &self.target_down {
            match held(c) {
                Some(true) => {
                    self.confirmed.insert(c);
                }
                Some(false) if self.confirmed.contains(&c) => gone.push(c),
                _ => {}
            }
        }
        for c in &gone {
            self.down.remove(c);
            self.target_down.remove(c);
            self.confirmed.remove(c);
            forgot += 1;
        }
        let mut out = None;
        if !gone.is_empty() && self.target_down.is_empty() {
            // The release that was lost: a hold ends, anything else is over.
            if std::mem::replace(&mut self.phase, Phase::Idle) == Phase::Holding {
                out = Some(Out::Release);
            }
        }
        Synced { forgot, out }
    }

    /// Forget everything held (the watcher lost track, or was paused).
    pub fn reset(&mut self) -> Option<Out> {
        self.down.clear();
        self.target_down.clear();
        self.confirmed.clear();
        let was = std::mem::replace(&mut self.phase, Phase::Idle);
        (was == Phase::Holding).then_some(Out::Release)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::spec::{ModKind, Side};

    const RALT: Key = Key { code: 108, modifier: Some(Modifier::new(ModKind::Alt, Side::Right)) };
    const LALT: Key = Key { code: 64, modifier: Some(Modifier::new(ModKind::Alt, Side::Left)) };
    const LCTRL: Key = Key { code: 37, modifier: Some(Modifier::new(ModKind::Ctrl, Side::Left)) };
    const K: Key = Key { code: 45, modifier: None };

    fn tap() -> Machine {
        Machine::new(Modifier::new(ModKind::Alt, Side::Right), Mode::Tap)
    }
    fn hold() -> Machine {
        Machine::new(Modifier::new(ModKind::Alt, Side::Right), Mode::Hold)
    }

    #[test]
    fn a_quick_tap_alone_fires_on_release() {
        let mut m = tap();
        assert_eq!(m.down(RALT, 1000), None);
        assert_eq!(m.up(RALT, 1120), vec![Out::Press, Out::Release]);
        // And again.
        m.down(RALT, 2000);
        assert_eq!(m.up(RALT, 2050), vec![Out::Press, Out::Release]);
    }

    #[test]
    fn a_slow_press_is_not_a_tap() {
        let mut m = tap();
        m.down(RALT, 1000);
        assert_eq!(m.tick(1300), None, "a tap never fires on time alone");
        assert_eq!(m.up(RALT, 1000 + TAP_MS + 1), vec![]);
    }

    #[test]
    fn the_modifier_used_with_a_key_never_taps() {
        let mut m = tap();
        m.down(RALT, 1000);
        m.down(K, 1040);
        m.up(K, 1080);
        assert_eq!(m.up(RALT, 1100), vec![], "Option+K types an accent; it is not the shortcut");
    }

    #[test]
    fn a_modifier_pressed_while_another_is_held_is_not_alone() {
        let mut m = tap();
        m.down(LCTRL, 1000);
        m.down(RALT, 1020);
        m.up(LCTRL, 1040);
        assert_eq!(m.up(RALT, 1060), vec![]);
        // Clean again afterwards.
        m.down(RALT, 2000);
        assert_eq!(m.up(RALT, 2100), vec![Out::Press, Out::Release]);
    }

    #[test]
    fn the_other_side_is_another_key() {
        let mut m = tap();
        m.down(LALT, 1000);
        assert_eq!(m.up(LALT, 1100), vec![], "Left Option is not Right Option");
        let mut either = Machine::new(Modifier::new(ModKind::Alt, Side::Either), Mode::Tap);
        either.down(LALT, 1000);
        assert_eq!(either.up(LALT, 1100), vec![Out::Press, Out::Release]);
    }

    #[test]
    fn a_repeat_while_held_is_not_a_new_press() {
        let mut m = tap();
        m.down(RALT, 1000);
        m.down(RALT, 1030);
        m.down(RALT, 1060);
        assert_eq!(m.up(RALT, 1100), vec![Out::Press, Out::Release]);
    }

    #[test]
    fn a_hold_begins_after_a_moment_alone_and_ends_on_release() {
        let mut m = hold();
        m.down(RALT, 1000);
        assert!(m.waiting());
        assert_eq!(m.tick(1100), None);
        assert_eq!(m.tick(1000 + HOLD_MS), Some(Out::Press));
        assert!(!m.waiting());
        assert_eq!(m.tick(1500), None, "begins once");
        // Keys pressed while holding do not end it.
        m.down(K, 1600);
        m.up(K, 1650);
        assert_eq!(m.up(RALT, 3000), vec![Out::Release]);
    }

    #[test]
    fn a_hold_released_early_never_begins() {
        let mut m = hold();
        m.down(RALT, 1000);
        assert_eq!(m.up(RALT, 1100), vec![]);
        assert_eq!(m.tick(1500), None);
    }

    #[test]
    fn another_key_first_cancels_a_hold() {
        let mut m = hold();
        m.down(RALT, 1000);
        m.down(K, 1050);
        assert_eq!(m.tick(1400), None, "Option+K is not a hold");
        assert_eq!(m.up(RALT, 1500), vec![]);
    }

    /// What the system says is held, for `sync`.
    fn system(held: &[Key]) -> impl Fn(u32) -> Option<bool> + '_ {
        move |c| Some(held.iter().any(|k| k.code == c))
    }

    #[test]
    fn a_lost_release_of_another_key_no_longer_spoils_every_hold() {
        // Cmd went down in kunai, was let go where the watcher could not
        // see (another app had secure keyboard entry on).
        const LCMD: Key = Key { code: 55, modifier: Some(Modifier::new(ModKind::Cmd, Side::Left)) };
        let mut m = hold();
        m.down(LCMD, 0);
        // Without a check, every later hold is "Cmd+Option" and never begins.
        m.down(RALT, 1000);
        assert_eq!(m.tick(1000 + HOLD_MS), None);
        m.up(RALT, 1500);
        assert!(m.busy(), "Cmd is still believed held");
        // The check before a press forgets it, and the hold works again.
        assert_eq!(m.sync(system(&[])), Synced { forgot: 1, out: None });
        assert!(!m.busy());
        m.down(RALT, 2000);
        assert_eq!(m.tick(2000 + HOLD_MS), Some(Out::Press));
        assert_eq!(m.up(RALT, 2600), vec![Out::Release]);
    }

    #[test]
    fn a_key_still_held_is_kept() {
        let mut m = hold();
        m.down(LCTRL, 0);
        assert_eq!(m.sync(system(&[LCTRL])), Synced::default());
        m.down(RALT, 100);
        assert_eq!(m.tick(100 + HOLD_MS), None, "Ctrl really is held: not alone");
    }

    #[test]
    fn a_system_that_cannot_say_forgets_nothing() {
        let mut m = hold();
        m.down(K, 0);
        assert_eq!(m.sync(|_| None), Synced::default());
        assert!(m.busy());
    }

    #[test]
    fn a_lost_release_of_the_hold_ends_it() {
        let mut m = hold();
        m.down(RALT, 0);
        assert_eq!(m.tick(HOLD_MS), Some(Out::Press));
        // The watchdog sees it held, then let go with no release reported.
        assert_eq!(m.sync(system(&[RALT])), Synced::default());
        assert_eq!(m.sync(system(&[])), Synced { forgot: 1, out: Some(Out::Release) });
        assert!(!m.busy());
        // And the next press is a press, not a repeat of the stuck one.
        m.down(RALT, 5000);
        assert_eq!(m.tick(5000 + HOLD_MS), Some(Out::Press));
    }

    #[test]
    fn a_hold_the_system_never_saw_is_not_ended() {
        // A remapped key looks like Option to the watcher and never shows in
        // the system's own state: the hold the person is making stands.
        let mut m = hold();
        m.down(RALT, 0);
        assert_eq!(m.tick(HOLD_MS), Some(Out::Press));
        assert_eq!(m.sync(system(&[])), Synced::default());
        assert_eq!(m.up(RALT, 900), vec![Out::Release]);
    }

    #[test]
    fn a_press_after_a_lost_release_starts_over() {
        // Option+K, then Option let go unseen: the machine is stuck spoiled,
        // and on its own reads the next press as a repeat that never holds.
        let mut stuck = hold();
        stuck.down(RALT, 0);
        stuck.down(K, 50);
        stuck.up(K, 80);
        stuck.down(RALT, 3000);
        assert_eq!(stuck.tick(3000 + HOLD_MS), None, "the bug: a press read as a repeat");
        // A Mac never repeats a modifier, so its watcher reports the missed
        // release first (`key_down_fresh`), and the press starts over.
        let mut m = hold();
        m.down(RALT, 0);
        m.down(K, 50);
        m.up(K, 80);
        assert_eq!(m.up(RALT, 3000), vec![]);
        m.down(RALT, 3000);
        assert_eq!(m.tick(3000 + HOLD_MS), Some(Out::Press));
    }

    #[test]
    fn a_repeated_key_is_not_counted_twice() {
        // Auto-repeat of an ordinary key while the modifier waits: still
        // one key, released once.
        let mut m = hold();
        m.down(K, 0);
        m.down(K, 30);
        m.down(K, 60);
        m.up(K, 90);
        assert!(!m.busy());
        m.down(RALT, 1000);
        assert_eq!(m.tick(1000 + HOLD_MS), Some(Out::Press));
    }

    #[test]
    fn reset_ends_a_hold_in_progress() {
        let mut m = hold();
        m.down(RALT, 0);
        m.tick(HOLD_MS);
        assert_eq!(m.reset(), Some(Out::Release));
        assert_eq!(m.reset(), None);
    }
}
