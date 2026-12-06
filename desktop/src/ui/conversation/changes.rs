// The files a turn changed, as one list under the reply: a header that says
// how many and how much, then a dense row per file (diffcard.rs draws a row
// and folds its lines open). A turn that touched a dozen files used to stack a
// dozen bordered cards, each with its full absolute path and its buttons
// showing, which filled the screen and pushed the conversation out of it.
//
// A row names the file first, in the ink, and where it lives after it, quieter
// and shortened (relative to the session's folder, else `~` for a home): the
// name is what a reader scans for, so it is never the part that gets cut.

use super::*;
use std::ops::Range;

/// Files shown before "Show N more".
const SHOWN: usize = 6;
/// A directory longer than this keeps its last segments behind an ellipsis.
const DIR_CHARS: usize = 48;
const ROW_H: f32 = 30.;

/// How many of `n` files the list shows: all of them once asked for, or when
/// the rest would be a single file (a "Show 1 more" row costs what the file
/// would).
pub(super) fn shown(n: usize, all: bool) -> usize {
    if all || n <= SHOWN + 1 { n } else { SHOWN }
}

/// A changed file's path as (name, where it lives), the second shortened:
/// relative to `cwd` when the file is inside it (empty at its top), `~` for a
/// home directory, and the last segments behind an ellipsis when still long.
/// Home is read from the path itself, since the session may run on another
/// machine with another home.
pub(super) fn split_path(path: &str, cwd: &str) -> (String, String) {
    let (dir, name) = match path.rfind('/') {
        Some(i) => (&path[..i], &path[i + 1..]),
        None => ("", path),
    };
    let cwd = cwd.trim_end_matches('/');
    let dir = if path.starts_with('/') && !cwd.is_empty() && dir == cwd {
        String::new()
    } else if !cwd.is_empty() && dir.starts_with(cwd) && dir[cwd.len()..].starts_with('/') {
        dir[cwd.len() + 1..].to_string()
    } else {
        home_short(dir)
    };
    (name.to_string(), short_dir(&dir, DIR_CHARS))
}

/// `/home/me/x` and `/Users/me/x` as `~/x`.
fn home_short(dir: &str) -> String {
    let home_len = if let Some(rest) = dir.strip_prefix("/home/").or_else(|| dir.strip_prefix("/Users/")) {
        let user = rest.split('/').next().unwrap_or("");
        (!user.is_empty()).then(|| dir.len() - rest.len() + user.len())
    } else if dir == "/root" || dir.starts_with("/root/") {
        Some(5)
    } else {
        None
    };
    match home_len {
        Some(n) => format!("~{}", &dir[n..]),
        None => dir.to_string(),
    }
}

/// A directory cut to its last segments when it runs past `max` characters,
/// since the end of a path says the most about where a file is.
fn short_dir(dir: &str, max: usize) -> String {
    if dir.chars().count() <= max {
        return dir.to_string();
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut len = 2; // "\u{2026}/"
    for seg in dir.rsplit('/') {
        let add = seg.chars().count() + 1;
        if len + add > max && !kept.is_empty() {
            break;
        }
        len += add;
        kept.push(seg);
    }
    kept.reverse();
    format!("\u{2026}/{}", kept.join("/"))
}

/// Lines added and removed, as the list shows them: a zero is left out (a new
/// file is all additions, and "-0" beside it is noise).
fn counts(added: u32, removed: u32, t: &Theme) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .justify_end()
        .gap(px(6.))
        .min_w(px(64.))
        .font_family(theme::MONO)
        .text_size(px(12.))
        .when(added > 0, |d| d.child(div().text_color(t.ok).child(format!("+{added}"))))
        .when(removed > 0, |d| d.child(div().text_color(t.del).child(format!("\u{2212}{removed}"))))
}

/// One file's line: the fold chevron, the name, where it lives, its actions
/// when it has them showing, and its counts at the right edge (the actions
/// sit before the counts, so the counts never move).
pub(super) fn file_line(
    name: &str,
    dir: &str,
    added: u32,
    removed: u32,
    open: f32,
    actions: Option<AnyElement>,
    t: &Theme,
) -> gpui::Div {
    use gpui::{Transformation, radians};
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(ROW_H))
        .pl(px(10.))
        .pr(px(10.))
        .child(
            ic("caret-right", 12., t.text3)
                .with_transformation(Transformation::rotate(radians(std::f32::consts::FRAC_PI_2 * open.clamp(0., 1.)))),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_baseline()
                .gap(px(8.))
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .text_color(t.text)
                        .child(SharedString::from(name.to_string())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(12.))
                        .text_color(t.text3)
                        .child(SharedString::from(dir.to_string())),
                ),
        )
        .children(actions)
        .child(counts(added, removed, t))
}

impl ConversationView {
    /// A turn's changed files (`blocks` are its diffs) as one list.
    pub(super) fn render_changes(
        &mut self,
        ix: usize,
        turn: usize,
        blocks: Range<usize>,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tn) = self.conversation.turns.get(turn) else {
            return div().into_any_element();
        };
        let tkey = tn.key;
        let start = blocks.start;
        let files: Vec<(usize, FileDiff)> = tn
            .blocks
            .get(blocks)
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(i, b)| match b {
                Block::Diff(d) => Some((i, d.clone())),
                _ => None,
            })
            .collect();
        let n = files.len();
        let all = self.changes_all.contains(&tkey);
        let show = shown(n, all);
        let added: u32 = files.iter().map(|(_, d)| d.added).sum();
        let removed: u32 = files.iter().map(|(_, d)| d.removed).sum();
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(34.))
            .pl(px(10.))
            .pr(px(10.))
            .bg(t.box_bg)
            .border_b_1()
            .border_color(t.line)
            .child(ic("pencil-simple-line", 14., t.text2))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.))
                    .text_color(t.text)
                    .font_weight(FontWeight::MEDIUM)
                    .child(if n == 1 { "Changed 1 file".to_string() } else { format!("Changed {n} files") }),
            )
            // One file's counts are on its own row just below.
            .when(n > 1, |d| d.child(counts(added, removed, t)));
        let mut rows: Vec<AnyElement> = Vec::with_capacity(show + 1);
        for (i, d) in files.iter().take(show) {
            rows.push(self.render_file(ix, tkey, *i, (turn, start + i), d, t, window, cx));
        }
        if n > SHOWN + 1 {
            let label = if all { "Show fewer".to_string() } else { format!("Show {} more", n - show) };
            rows.push(
                div()
                    .id("changes-more")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(ROW_H))
                    .pl(px(10.))
                    .border_t_1()
                    .border_color(t.line)
                    .text_size(px(12.5))
                    .text_color(t.text2)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text))
                    .child(ic(if all { "caret-up" } else { "caret-down" }, 12., t.text3))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.changes_all.remove(&tkey) {
                            this.changes_all.insert(tkey);
                        }
                        this.list.remeasure_items(ix..ix + 1);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        div()
            .border_1()
            .border_color(t.line)
            .rounded(px(12.))
            .overflow_hidden()
            .bg(t.canvas)
            .child(header)
            .children(rows)
            .into_any_element()
    }

    /// Opens the whole change of the diff at (turn, block) in the file sheet.
    pub(super) fn open_diff_at(&mut self, at: (usize, usize), cx: &mut Context<Self>) {
        if let Some(Block::Diff(d)) = self.conversation.turns.get(at.0).and_then(|t| t.blocks.get(at.1)) {
            self.sheet = Some(Sheet::File(Arc::new(d.clone())));
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_inside_the_session_is_relative_to_it() {
        let cwd = "/tmp/ns";
        assert_eq!(split_path("/tmp/ns/internal/server/nativeproxy.go", cwd), ("nativeproxy.go".into(), "internal/server".into()));
        assert_eq!(split_path("/tmp/ns/go.mod", cwd), ("go.mod".into(), String::new()));
        assert_eq!(split_path("/tmp/ns/internal/x.go", "/tmp/ns/"), ("x.go".into(), "internal".into()));
        // A sibling folder that only shares a prefix is not inside it.
        assert_eq!(split_path("/tmp/ns2/a.go", cwd), ("a.go".into(), "/tmp/ns2".into()));
        // Already relative stays as it is.
        assert_eq!(split_path("internal/session/ring.go", ""), ("ring.go".into(), "internal/session".into()));
    }

    #[test]
    fn a_home_outside_the_session_is_a_tilde() {
        assert_eq!(split_path("/home/me/.claude/settings.json", "/tmp/ns"), ("settings.json".into(), "~/.claude".into()));
        assert_eq!(split_path("/Users/me/notes.md", ""), ("notes.md".into(), "~".into()));
        assert_eq!(split_path("/etc/hosts", "/tmp/ns"), ("hosts".into(), "/etc".into()));
    }

    #[test]
    fn a_long_directory_keeps_its_end_and_never_cuts_the_name() {
        let path = "/srv/a/very/long/tree/of/folders/that/goes/on/internal/cliproxy/codex/resilience.go";
        let (name, dir) = split_path(path, "");
        assert_eq!(name, "resilience.go");
        assert!(dir.starts_with('\u{2026}') && dir.ends_with("internal/cliproxy/codex"), "{dir}");
        assert!(dir.chars().count() <= DIR_CHARS);
    }

    #[test]
    fn more_than_six_files_cut_to_six_unless_one_would_be_left() {
        assert_eq!(shown(2, false), 2);
        assert_eq!(shown(7, false), 7);
        assert_eq!(shown(8, false), 6);
        assert_eq!(shown(12, false), 6);
        assert_eq!(shown(12, true), 12);
    }
}
