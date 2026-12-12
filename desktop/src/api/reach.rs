// Whether a machine answers, as every list of machines draws it: the
// sidebar, the Settings tree, the account card and the new-session picker.
//
// Three states, not two. A machine nobody has heard from in this run is
// UNKNOWN, and unknown is never drawn as online. It used to be: the frame
// asked "has its poll failed?", and a machine whose first poll had not come
// back yet had not failed, so it was green. An offline tailnet peer does not
// refuse a connection, it swallows it, so that first poll took the client's
// whole 15s timeout to fail, and every restart opened on an offline machine
// with a green dot for fifteen seconds.
//
// What may make a machine online, in order:
// - its own answer in THIS run (a poll or a stats read that came back);
// - before that, the hub's `reach` from /api/machines, which is "online" only
//   off a fresh tailscale scan whose probe answered (discover.go).
// Anything remembered (Settings' fleet.json, the hub's sticky peer cache) may
// order and label a machine, and claims nothing about it.

/// What is known about whether a machine answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Reach {
    /// Nothing current says either way: not asked yet, or asking.
    #[default]
    Unknown,
    Online,
    Offline,
}

impl Reach {
    /// The hub's `reach` field. Anything it does not recognise (an older hub
    /// sends nothing) is unknown.
    pub fn from_wire(s: &str) -> Reach {
        match s {
            "online" => Reach::Online,
            "offline" => Reach::Offline,
            _ => Reach::Unknown,
        }
    }

    /// The same words back, for a file that remembers one.
    pub fn as_wire(self) -> &'static str {
        match self {
            Reach::Online => "online",
            Reach::Offline => "offline",
            Reach::Unknown => "unknown",
        }
    }

    /// A request in this run finished: it answered or it did not.
    pub fn from_answer(ok: bool) -> Reach {
        if ok { Reach::Online } else { Reach::Offline }
    }

    pub fn is_online(self) -> bool {
        self == Reach::Online
    }

    pub fn is_offline(self) -> bool {
        self == Reach::Offline
    }

    pub fn is_known(self) -> bool {
        self != Reach::Unknown
    }

    /// This, or `other` when this says nothing.
    pub fn or(self, other: Reach) -> Reach {
        if self.is_known() { self } else { other }
    }
}

/// A machine's reach: its own answer in this run (`None` until one comes
/// back) wins over whatever the hub reported.
pub fn resolve(own: Option<bool>, hub: Reach) -> Reach {
    match own {
        Some(ok) => Reach::from_answer(ok),
        None => hub,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_heard_is_unknown_never_online() {
        assert_eq!(resolve(None, Reach::Unknown), Reach::Unknown);
        assert!(!resolve(None, Reach::Unknown).is_online());
        // An older hub sends no reach at all.
        assert_eq!(Reach::from_wire(""), Reach::Unknown);
        assert_eq!(Reach::from_wire("bogus"), Reach::Unknown);
    }

    #[test]
    fn the_hub_fills_in_until_the_machine_answers_for_itself() {
        // The hub's fresh scan says tailscale has it down: offline at once,
        // rather than after a 15s timeout.
        assert_eq!(resolve(None, Reach::from_wire("offline")), Reach::Offline);
        assert_eq!(resolve(None, Reach::from_wire("online")), Reach::Online);
        // Its own answer wins either way.
        assert_eq!(resolve(Some(false), Reach::Online), Reach::Offline);
        assert_eq!(resolve(Some(true), Reach::Offline), Reach::Online);
    }

    #[test]
    fn a_failed_answer_flips_it_offline_and_a_good_one_back() {
        let mut own = None;
        assert_eq!(resolve(own, Reach::Unknown), Reach::Unknown);
        own = Some(true);
        assert_eq!(resolve(own, Reach::Unknown), Reach::Online);
        own = Some(false); // a poll timed out
        assert_eq!(resolve(own, Reach::Unknown), Reach::Offline);
        own = Some(true);
        assert_eq!(resolve(own, Reach::Unknown), Reach::Online);
    }

    #[test]
    fn or_takes_the_first_known() {
        assert_eq!(Reach::Unknown.or(Reach::Offline), Reach::Offline);
        assert_eq!(Reach::Online.or(Reach::Offline), Reach::Online);
        assert_eq!(Reach::Unknown.or(Reach::Unknown), Reach::Unknown);
    }
}
