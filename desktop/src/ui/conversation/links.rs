// Bare URLs in a reply, made into links.
//
// pulldown-cmark links only `[text](url)` and `<url>`; a model mostly writes
// the address as it is, in prose or in code, and that came out as plain text
// the reader had to select and copy by hand. So every inline and every code
// block is scanned once, when the reply is parsed, for http://, https:// and
// www. addresses, and each one found is given the same click a Markdown link
// has. What is already inside a Markdown link is left alone.

use crate::theme;
use gpui::{Hsla, TextRun, UnderlineStyle, px};
use std::ops::Range;

/// Characters that end a sentence or a clause rather than an address, when
/// they come last: "see https://x.y/z." links https://x.y/z.
const TRAILING: &[char] = &['.', ',', ':', ';', '!', '?', '\'', '"', '\u{2019}', '\u{201d}', '*'];

/// Every bare URL in `text`: its byte range and the address to open.
pub fn find_urls(text: &str) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let lower = |n: usize| rest.get(..n).map(|s| s.to_ascii_lowercase());
        let scheme = if lower(8).as_deref() == Some("https://") {
            Some(8)
        } else if lower(7).as_deref() == Some("http://") {
            Some(7)
        } else if lower(4).as_deref() == Some("www.") {
            Some(4)
        } else {
            None
        };
        let boundary = text[..i].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '.' | '/' | '@' | '-' | '_')));
        if let (Some(head), true) = (scheme, boundary) {
            let len = rest.find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '`')).unwrap_or(rest.len());
            let end = i + trim_end(&rest[..len]);
            let body = text.get(i + head..end).unwrap_or("");
            // "https://" alone, or "www." with no host after it, is not an address.
            let real = if head == 4 { body.contains('.') && !body.starts_with('.') } else { !body.is_empty() };
            if real {
                let shown = &text[i..end];
                let url = if head == 4 { format!("https://{shown}") } else { shown.to_string() };
                out.push((i..end, url));
                i = end;
                continue;
            }
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// How much of `candidate` is the address: trailing punctuation dropped, and
/// a closing bracket dropped only when it has no opener inside, so a
/// Wikipedia `.../Rust_(language)` keeps its paren and "(see https://x.y)"
/// does not.
fn trim_end(candidate: &str) -> usize {
    let mut s = candidate;
    loop {
        let Some(last) = s.chars().next_back() else { return 0 };
        let pair = match last {
            ')' => Some('('),
            ']' => Some('['),
            '}' => Some('{'),
            _ => None,
        };
        let drop = match pair {
            Some(open) => s.matches(open).count() < s.matches(last).count(),
            None => TRAILING.contains(&last),
        };
        if !drop {
            return s.len();
        }
        s = &s[..s.len() - last.len_utf8()];
    }
}

/// Adds the bare URLs in `text` to `links`, skipping any that overlap a link
/// already there (a Markdown link's text is often its own address).
pub fn add_bare(text: &str, links: &mut Vec<(Range<usize>, String)>) {
    for (r, url) in find_urls(text) {
        if !links.iter().any(|(l, _)| l.start < r.end && r.start < l.end) {
            links.push((r, url));
        }
    }
}

/// Splits `runs` at the edges of `links` and styles what falls inside: prose
/// takes the link colour and underline a Markdown link has; code keeps its
/// own look and gains a plain underline in its own colour.
pub fn style_links(runs: Vec<TextRun>, links: &[Range<usize>], link: Hsla) -> Vec<TextRun> {
    if links.is_empty() {
        return runs;
    }
    let inside = |at: usize| links.iter().any(|r| r.contains(&at));
    let mut cuts: Vec<usize> = links.iter().flat_map(|r| [r.start, r.end]).collect();
    cuts.sort_unstable();
    let mut out = Vec::with_capacity(runs.len() + cuts.len());
    let mut at = 0;
    for run in runs {
        let end = at + run.len;
        let mut from = at;
        for &c in cuts.iter().filter(|&&c| c > at && c < end).chain(std::iter::once(&end)) {
            let mut piece = TextRun { len: c - from, ..run.clone() };
            if inside(from) {
                if piece.font.family.as_ref() == theme::MONO {
                    piece.underline = Some(UnderlineStyle { color: Some(piece.color.opacity(0.55)), thickness: px(1.), wavy: false });
                } else {
                    piece.color = link;
                    piece.underline = Some(UnderlineStyle { color: Some(link.opacity(0.4)), thickness: px(1.), wavy: false });
                }
            }
            if piece.len > 0 {
                out.push(piece);
            }
            from = c;
        }
        at = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        find_urls(text).into_iter().map(|(r, _)| &text[r]).collect()
    }

    #[test]
    fn a_url_in_prose() {
        assert_eq!(found("The PR is https://github.com/a/b/pull/54 now"), ["https://github.com/a/b/pull/54"]);
        assert_eq!(found("plain http://x.y"), ["http://x.y"]);
        assert!(found("no address here, nor https:// alone").is_empty());
    }

    #[test]
    fn trailing_punctuation_is_not_part_of_it() {
        assert_eq!(found("See https://x.y/z."), ["https://x.y/z"]);
        assert_eq!(found("at https://x.y/z, then"), ["https://x.y/z"]);
        assert_eq!(found("one: https://x.y/z: two"), ["https://x.y/z"]);
        assert_eq!(found("\"https://x.y/z\";"), ["https://x.y/z"]);
        assert_eq!(found("**https://x.y/z**"), ["https://x.y/z"]);
    }

    #[test]
    fn parens_balance() {
        assert_eq!(found("(see https://x.y/z)"), ["https://x.y/z"]);
        assert_eq!(found("https://en.wikipedia.org/wiki/Rust_(language)"), ["https://en.wikipedia.org/wiki/Rust_(language)"]);
        assert_eq!(found("(https://en.wikipedia.org/wiki/Rust_(language))."), ["https://en.wikipedia.org/wiki/Rust_(language)"]);
    }

    #[test]
    fn two_in_one_line_and_www() {
        let text = "a https://one.example/x and www.two.example/y.";
        assert_eq!(found(text), ["https://one.example/x", "www.two.example/y"]);
        assert_eq!(find_urls(text)[1].1, "https://www.two.example/y");
        assert!(found("www. is not one, nor awww.x.y").is_empty());
    }

    #[test]
    fn a_markdown_link_is_not_linked_twice() {
        let text = "https://x.y and https://z.w";
        let mut links = vec![(0..11, "https://x.y".to_string())];
        add_bare(text, &mut links);
        assert_eq!(links, vec![(0..11, "https://x.y".to_string()), (16..27, "https://z.w".to_string())]);
    }

    #[test]
    fn runs_split_at_link_edges() {
        let f = |family: &'static str| gpui::font(family);
        let run = |len, family| TextRun { len, font: f(family), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
        let link = gpui::blue();
        let out = style_links(vec![run(10, theme::SERIF), run(10, theme::MONO)], &[5..15], link);
        assert_eq!(out.iter().map(|r| r.len).collect::<Vec<_>>(), vec![5, 5, 5, 5]);
        assert!(out[0].underline.is_none() && out[3].underline.is_none());
        assert_eq!(out[1].color, link);
        assert!(out[2].underline.is_some() && out[2].color == gpui::black());
    }
}
