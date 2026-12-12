// What the folder search decides, kept apart from drawing so it can be tested:
// how a folder's place reads, how a typed query ranks the folders a machine
// has, and what a typed path refers to and completes to.
//
// The ranking is tiers first, then preferences inside a tier, and a
// preference never lifts a folder over a better tier: typing "web" must put
// a folder called web above a recent one called web-old, however recent.
//   exact name > name prefix > name substring > name subsequence > path subsequence
// Inside a tier a recent folder and a git checkout come first, then the one
// worked in last, then the shallower and shorter one.

/// How a path reads with the machine's home as "~". The home is that
/// machine's, not this computer's: a peer's folders are under its own.
pub fn compact(path: &str, home: &str) -> String {
    let home = home.trim_end_matches('/');
    if !home.is_empty() {
        if path == home {
            return "~".into();
        }
        if let Some(rest) = path.strip_prefix(home)
            && rest.starts_with('/')
        {
            return format!("~{rest}");
        }
    }
    path.to_string()
}

/// The quiet line beside a folder's name: where it is. That is its parent
/// (`~/coding` for kunai), except for a folder at the top of the disk, whose
/// parent is a lone "/" that reads like a glitch; that one shows its whole
/// path (`/tmp`).
pub fn place(path: &str, home: &str) -> String {
    let parent = super::plan::parent(path);
    if parent.is_empty() || parent == "/" {
        return compact(path, home);
    }
    compact(&parent, home)
}

/// A folder the search can offer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Candidate {
    pub path: String,
    pub name: String,
    /// A session on this machine worked there.
    pub recent: bool,
    pub repo: bool,
    pub branch: String,
    /// When its git state last changed (unix seconds), 0 when unknown.
    pub touched: i64,
}

/// One ranked match: which candidate, and the characters that matched, as
/// char indices into its name and into its `place` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub i: usize,
    pub score: i64,
    pub name_hits: Vec<usize>,
    pub place_hits: Vec<usize>,
}

const TIER: i64 = 10_000;

fn lower(s: &str) -> Vec<char> {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// The char indices of `needle` in `hay` as a subsequence, preferring the
/// start of a word (after `/`, `-`, `_`, `.`, a space, or a lower-to-upper
/// step) when the next character could match more than one place. Greedy
/// from the left, which is what a reader expects highlighted.
fn subsequence(hay: &[char], needle: &[char]) -> Option<Vec<usize>> {
    let mut out = Vec::with_capacity(needle.len());
    let mut at = 0;
    for &n in needle {
        let rest = &hay[at..];
        let first = rest.iter().position(|&c| c == n)?;
        // A word start within the next few characters beats an earlier
        // match mid-word ("ks" in kunai-site: the s of site, not of nothing).
        let boundary = rest.iter().enumerate().skip(first).take(12).find(|&(j, &c)| {
            c == n && {
                let k = at + j;
                k == 0 || matches!(hay[k - 1], '/' | '-' | '_' | '.' | ' ')
            }
        });
        let j = boundary.map_or(first, |(j, _)| j);
        out.push(at + j);
        at += j + 1;
    }
    Some(out)
}

/// How far a matched set is spread out: tighter reads as a better match.
fn spread(hits: &[usize]) -> i64 {
    match (hits.first(), hits.last()) {
        (Some(a), Some(b)) => (b - a) as i64,
        _ => 0,
    }
}

/// Ranks `cands` against `query`. `home` is the machine's home, for the
/// path the last tier matches against; `now` (unix seconds) ages checkouts.
pub fn rank(query: &str, cands: &[Candidate], home: &str, now: i64) -> Vec<Hit> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let ql = lower(q);
    let q_tight: Vec<char> = ql.iter().copied().filter(|c| !c.is_whitespace()).collect();
    let qs: String = ql.iter().collect();
    let mut out = Vec::new();
    for (i, c) in cands.iter().enumerate() {
        let name = lower(&c.name);
        let ns: String = name.iter().collect();
        let (tier, name_hits, place_hits, tight) = if ns == qs {
            (5, (0..name.len()).collect(), Vec::new(), 0)
        } else if ns.starts_with(&qs) {
            (4, (0..ql.len()).collect(), Vec::new(), 0)
        } else if let Some(b) = ns.find(&qs) {
            let start = ns[..b].chars().count();
            (3, (start..start + ql.len()).collect(), Vec::new(), start as i64)
        } else if let Some(h) = subsequence(&name, &q_tight) {
            let s = spread(&h);
            (2, h, Vec::new(), s)
        } else {
            // The whole path as it is shown: place, then the name.
            let pl = place(&c.path, home);
            let full = compact(&c.path, home);
            let fl = lower(&full);
            let Some(h) = subsequence(&fl, &q_tight) else { continue };
            let pn = pl.chars().count();
            let name_from = fl.len().saturating_sub(name.len());
            let place_hits: Vec<usize> = h.iter().copied().filter(|&k| k < pn).collect();
            // A place line that IS the whole path (a folder at the top of
            // the disk) already shows the name; only mark the name when it
            // is separate.
            let name_hits: Vec<usize> = if pn == fl.len() { Vec::new() } else { h.iter().filter(|&&k| k >= name_from).map(|&k| k - name_from).collect() };
            let s = spread(&h);
            (1, name_hits, place_hits, s)
        };
        let mut score = tier * TIER;
        if c.recent {
            score += 3000;
        }
        if c.repo {
            score += 2000;
        }
        if c.touched > 0 && now > c.touched {
            // Up to 1000 for a checkout worked in today, fading over a month.
            let days = (now - c.touched) / 86_400;
            score += (1000 - days * 33).max(0);
        }
        let depth = compact(&c.path, home).matches('/').count() as i64;
        score -= depth * 40 + tight * 8 + c.name.chars().count() as i64;
        out.push(Hit { i, score, name_hits, place_hits });
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| cands[a.i].path.cmp(&cands[b.i].path)));
    out
}

/// A typed path: what the query names once it starts with `/` or `~`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathQuery {
    /// The folder whose children are offered, absolute.
    pub dir: String,
    /// The part after the last `/`, which filters them.
    pub seg: String,
    /// The text up to and including the last `/`, as typed (so `~` stays
    /// `~`), which a completion keeps.
    pub prefix: String,
}

/// Whether text is a path rather than a search.
pub fn is_path(text: &str) -> bool {
    text.starts_with('/') || text.starts_with('~')
}

/// The typed path, or None for a search (or a `~` path before the
/// machine's home is known).
pub fn path_query(text: &str, home: &str) -> Option<PathQuery> {
    if !is_path(text) {
        return None;
    }
    // A pasted path often carries a doubled slash; it names the same folder.
    let mut t = String::with_capacity(text.len());
    for c in text.chars() {
        if !(c == '/' && t.ends_with('/')) {
            t.push(c);
        }
    }
    if t.starts_with('~') && !t.starts_with("~/") {
        // "~" and "~co" are home's children, filtered by what follows.
        t = format!("~/{}", &t[1..]);
    }
    let cut = t.rfind('/').map_or(0, |i| i + 1);
    let (prefix, seg) = t.split_at(cut);
    let typed_dir = prefix.trim_end_matches('/');
    let dir = if let Some(rest) = typed_dir.strip_prefix('~') {
        let home = home.trim_end_matches('/');
        if home.is_empty() {
            return None;
        }
        format!("{home}{rest}")
    } else if typed_dir.is_empty() {
        "/".into()
    } else {
        typed_dir.to_string()
    };
    Some(PathQuery { dir, seg: seg.to_string(), prefix: prefix.to_string() })
}

/// The text a Tab leaves: the typed folder plus the chosen child, and a
/// slash so its own children come next.
pub fn complete(q: &PathQuery, name: &str) -> String {
    format!("{}{name}/", q.prefix)
}

/// The children worth offering for a typed path, in order, with the
/// characters of each name that matched. A dotfolder is offered only once
/// the segment itself starts with a dot.
pub fn filter_children(names: &[&str], seg: &str) -> Vec<(usize, Vec<usize>)> {
    let hidden_ok = seg.starts_with('.');
    let visible: Vec<usize> = (0..names.len()).filter(|&i| hidden_ok || !names[i].starts_with('.')).collect();
    if seg.is_empty() {
        return visible.into_iter().map(|i| (i, Vec::new())).collect();
    }
    let cands: Vec<Candidate> = visible.iter().map(|&i| Candidate { name: names[i].to_string(), path: format!("/{}", names[i]), ..Default::default() }).collect();
    rank(seg, &cands, "", 0)
        .into_iter()
        // A child is matched on its name; the path tier would match the
        // typed folder's own path, which every child shares.
        .filter(|h| h.score >= 2 * TIER - TIER / 2)
        .map(|h| (visible[h.i], h.name_hits))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/me";

    fn cand(path: &str) -> Candidate {
        Candidate { path: path.into(), name: super::super::plan::leaf(path), ..Default::default() }
    }

    fn order(q: &str, cands: &[Candidate]) -> Vec<String> {
        rank(q, cands, HOME, 0).into_iter().map(|h| cands[h.i].path.clone()).collect()
    }

    #[test]
    fn places_read_from_the_machines_home() {
        assert_eq!(compact("/home/me/coding/kunai", HOME), "~/coding/kunai");
        assert_eq!(compact("/home/me", HOME), "~");
        assert_eq!(compact("/home/meadow", HOME), "/home/meadow");
        assert_eq!(place("/home/me/coding/kunai", HOME), "~/coding");
        assert_eq!(place("/home/me/notes", HOME), "~");
        // The old oddities: tmp showed a lone "/", and work its raw parent.
        assert_eq!(place("/tmp", HOME), "/tmp");
        assert_eq!(place("/tmp/acctx/work", HOME), "/tmp/acctx");
        // A peer's home is its own, not this computer's.
        assert_eq!(place("/Users/ana/code/app", "/Users/ana"), "~/code");
    }

    #[test]
    fn tiers_rank_before_preferences() {
        let mut old = cand("/home/me/web-old");
        old.recent = true;
        old.repo = true;
        let cands = vec![
            cand("/home/me/a/b/mywebsite"),
            old,
            cand("/home/me/coding/kunai/web"),
            cand("/home/me/w-e-b"),
            cand("/home/me/work/eb"),
        ];
        assert_eq!(
            order("web", &cands),
            [
                "/home/me/coding/kunai/web", // exact, though deeper and not recent
                "/home/me/web-old",          // prefix
                "/home/me/a/b/mywebsite",    // substring
                "/home/me/w-e-b",            // name subsequence
                "/home/me/work/eb",          // only the path has it in order
            ]
        );
    }

    #[test]
    fn inside_a_tier_recent_and_repos_come_first() {
        let mut repo = cand("/home/me/x/kunai-site");
        repo.repo = true;
        let mut recent = cand("/home/me/y/kunai-notes");
        recent.recent = true;
        let cands = vec![cand("/home/me/kunai-old"), repo, recent];
        assert_eq!(order("kun", &cands), ["/home/me/y/kunai-notes", "/home/me/x/kunai-site", "/home/me/kunai-old"]);
    }

    #[test]
    fn a_checkout_worked_in_lately_beats_a_stale_one() {
        let now = 1_000 * 86_400;
        let mut fresh = cand("/home/me/b/app");
        fresh.repo = true;
        fresh.touched = now - 3600;
        let mut stale = cand("/home/me/a/app");
        stale.repo = true;
        stale.touched = now - 200 * 86_400;
        let cands = vec![stale, fresh];
        let got: Vec<_> = rank("app", &cands, HOME, now).into_iter().map(|h| cands[h.i].path.clone()).collect();
        assert_eq!(got, ["/home/me/b/app", "/home/me/a/app"]);
    }

    #[test]
    fn matched_characters_are_marked() {
        let cands = vec![cand("/home/me/coding/kunai")];
        let h = &rank("kun", &cands, HOME, 0)[0];
        assert_eq!(h.name_hits, [0, 1, 2]);
        let h = &rank("nai", &cands, HOME, 0)[0];
        assert_eq!(h.name_hits, [2, 3, 4]);
        // Path tier: "cokun" is c, o of coding then k, u, n of kunai. The
        // place line is "~/coding": c is at 2.
        let h = &rank("cokun", &cands, HOME, 0)[0];
        assert_eq!(h.place_hits, [2, 3]);
        assert_eq!(h.name_hits, [0, 1, 2]);
        // A word start is preferred: "ks" is the k and the s of kunai-site.
        let cands = vec![cand("/home/me/kunai-site")];
        assert_eq!(rank("ks", &cands, HOME, 0)[0].name_hits, [0, 6]);
        assert!(rank("zz", &cands, HOME, 0).is_empty());
        assert!(rank("  ", &cands, HOME, 0).is_empty());
    }

    #[test]
    fn typed_paths_split_into_folder_and_filter() {
        let q = path_query("~/cod", HOME).unwrap();
        assert_eq!(q, PathQuery { dir: "/home/me".into(), seg: "cod".into(), prefix: "~/".into() });
        assert_eq!(complete(&q, "coding"), "~/coding/");
        let q = path_query("~/coding/", HOME).unwrap();
        assert_eq!((q.dir.as_str(), q.seg.as_str()), ("/home/me/coding", ""));
        let q = path_query("~", HOME).unwrap();
        assert_eq!((q.dir.as_str(), q.seg.as_str(), q.prefix.as_str()), ("/home/me", "", "~/"));
        let q = path_query("/", HOME).unwrap();
        assert_eq!((q.dir.as_str(), q.seg.as_str()), ("/", ""));
        let q = path_query("/ho", HOME).unwrap();
        assert_eq!((q.dir.as_str(), q.seg.as_str()), ("/", "ho"));
        assert_eq!(complete(&q, "home"), "/home/");
        let q = path_query("//srv//app", HOME).unwrap();
        assert_eq!((q.dir.as_str(), q.seg.as_str()), ("/srv", "app"));
        assert_eq!(path_query("kunai", HOME), None);
        // "~" means a home that is not known yet: wait for it.
        assert_eq!(path_query("~/x", ""), None);
    }

    #[test]
    fn children_filter_by_the_segment_and_hide_dotfolders() {
        let names = [".config", "coding", "Desktop", "docs", "work"];
        let all: Vec<usize> = filter_children(&names, "").into_iter().map(|(i, _)| i).collect();
        assert_eq!(all, [1, 2, 3, 4]);
        let mut d: Vec<usize> = filter_children(&names, "d").into_iter().map(|(i, _)| i).collect();
        assert_eq!(d.pop(), Some(1), "coding only contains a d, so it comes after the prefixes");
        d.sort();
        assert_eq!(d, [2, 3], "Desktop and docs start with it");
        assert_eq!(filter_children(&names, ".c")[0].0, 0);
        assert_eq!(filter_children(&names, "cod")[0], (1, vec![0, 1, 2]));
    }
}
