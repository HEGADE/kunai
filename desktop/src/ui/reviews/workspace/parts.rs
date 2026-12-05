// Small shared parts of the workspace: words and colours for phases,
// severities and verdicts, the diff panel, buttons and toggles.

use super::*;

/// What the review was doing when it stopped, in the running screen's words.
pub(super) fn phase_word(phase: &str) -> &'static str {
    match phase {
        "survey" => "reading the change",
        "verify" => "checking what it found",
        _ => "looking",
    }
}

pub(super) fn message(text: &str, t: &Theme) -> impl IntoElement {
    div().p(px(34.)).max_w(px(720.)).text_size(px(14.)).line_height(px(22.)).text_color(t.text2).child(text.to_string())
}

/// A finding's prose, rendered by the conversation's markdown. The selection
/// handle is a throwaway: this text is read, not copied out of a span.
pub(super) fn prose(text: &str, scope: usize) -> AnyElement {
    let sel: crate::ui::conversation::select::SelHandle = Default::default();
    let image = |_: &str, alt: &str| div().child(alt.to_string()).into_any_element();
    let copy = |_: gpui::ElementId, _: String| div().into_any_element();
    let mcx = markdown::MdCx { scope, sel: &sel, image: &image, copy: &copy };
    markdown::render(&markdown::parse(text), &mcx)
}

pub(super) fn severity_color(s: &str, t: &Theme) -> Rgba {
    match s {
        "blocker" => t.del,
        "major" => t.accent,
        _ => t.text2,
    }
}

pub(super) fn tag_text(v: Option<Verdict>, sev: &str) -> String {
    match v {
        Some(Verdict::Accept) => "ACCEPTED".into(),
        Some(Verdict::Dismiss) => "DISMISSED".into(),
        None => sev.to_uppercase(),
    }
}

pub(super) fn tag_color(v: Option<Verdict>, sev: &str, t: &Theme) -> Rgba {
    match v {
        Some(Verdict::Accept) => t.run,
        Some(Verdict::Dismiss) => t.text3,
        None => severity_color(sev, t),
    }
}

pub(super) fn chip(v: Option<Verdict>, sev: &str, t: &Theme) -> impl IntoElement {
    let c = tag_color(v, sev, t);
    div().px(px(7.)).py(px(2.)).rounded(px(6.)).border_1().border_color(c).font_family(theme::MONO).text_size(px(10.5)).text_color(c).child(tag_text(v, sev))
}

/// The diff lines a finding is about, so a card carries its own evidence.
pub(super) fn diff_panel(f: &ReviewFinding, hunk: &[HunkLine], t: &Theme) -> impl IntoElement {
    let base = f.file.rsplit('/').next().unwrap_or(&f.file).to_string();
    let lang = f.file.rsplit('.').next().filter(|e| *e != f.file).map(|e| e.to_uppercase()).unwrap_or_default();
    let mut lines = div().flex().flex_col().font_family(theme::MONO).text_size(px(11.5)).line_height(px(18.));
    for l in hunk {
        let num = if l.kind == "-" { l.old } else { l.new };
        let bg: Rgba = match l.kind.as_str() {
            "+" => t.run_soft,
            "-" => gpui::rgb(0xf6e4de),
            _ => t.box_bg,
        };
        lines = lines.child(
            div()
                .flex()
                .bg(bg)
                .border_l_2()
                .border_color(if l.focus { t.accent } else { gpui::transparent_black().into() })
                .child(div().w(px(44.)).flex_none().pr(px(8.)).flex().justify_end().text_color(t.text3).child(if num > 0 { num.to_string() } else { String::new() }))
                .child(div().w(px(14.)).flex_none().text_color(t.text3).child(l.kind.trim().to_string()))
                .child(div().flex_1().min_w_0().pr(px(8.)).child(l.text.clone())),
        );
    }
    div()
        .mt(px(14.))
        .max_w(px(760.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .justify_between()
                .px(px(10.))
                .py(px(6.))
                .bg(t.canvas)
                .border_b_1()
                .border_color(t.line)
                .font_family(theme::MONO)
                .text_size(px(11.))
                .text_color(t.text2)
                .child(base)
                .child(div().text_color(t.text3).child(format!("{} lines{}", hunk.len(), if lang.is_empty() { String::new() } else { format!(" \u{b7} {lang}") }))),
        )
        .child(lines)
}

#[derive(Clone, Copy)]
pub(super) enum Tone {
    Plain,
    Strong,
    Go,
    Danger,
}

pub(super) fn button(id: &str, label: &str, tone: Tone, t: &Theme) -> gpui::Stateful<gpui::Div> {
    let (bg, fg, border) = match tone {
        Tone::Plain => (t.box_bg, t.text, t.line),
        Tone::Strong => (t.text, t.box_bg, t.text),
        Tone::Go => (t.run, gpui::rgb(0xffffff), t.run),
        Tone::Danger => (t.box_bg, t.del, t.del),
    };
    div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(12.))
        .rounded(px(9.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|s| s.opacity(0.88))
        .child(label.to_string())
}

pub(super) fn icon_toggle(id: &str, name: &'static str, on: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.to_string()))
        .size(px(30.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(on, |d| d.bg(theme::calm().sunk))
        .hover(|d| d.bg(theme::calm().sunk))
        .child(ico(name, 16., if on { t.text } else { t.text3 }))
}
