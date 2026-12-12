// A chart the agent drew with kunai's render_chart tool, drawn natively in the
// reply where it was called rather than as a step behind a click.
//
// The tool's input IS the chart: the server validated it and told the model it
// rendered, and the same input is in the transcript, so a resumed session
// draws its old charts with nothing new on the wire. spec.rs reads it,
// scale.rs is the shared arithmetic (pinned to the Go and web twins by the
// fixtures in internal/chart/testdata), layout.rs places the marks and
// paint.rs draws them with the hover layer.

pub mod layout;
pub mod paint;
pub mod palette;
pub mod scale;
pub mod spec;

use crate::theme::{self, Theme};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px};
use spec::{Data, Kind, Spec};
use std::sync::Arc;

pub use paint::OnHover;

/// The plot's height: tall enough to read a slope, short enough that a
/// chart does not push the reply it belongs to off the screen.
pub const PLOT_H: f32 = 240.;
const PIE: f32 = 200.;

/// A chart ready to draw: the spec, what was derived from it, and the input
/// as the model wrote it (for the spec disclosure).
#[derive(Debug)]
pub struct Chart {
    pub id: String,
    pub spec: Spec,
    pub data: Data,
    pub json: String,
}

impl Chart {
    /// A render_chart call as a chart, or None when it is not one to draw.
    pub fn from_input(id: &str, input: &serde_json::Value) -> Option<Chart> {
        let spec = spec::parse(input)?;
        let data = spec::derive(&spec);
        Some(Chart { id: id.to_string(), spec, data, json: serde_json::to_string_pretty(input).unwrap_or_default() })
    }
}

fn swatch(kind: Kind, i: usize) -> impl IntoElement {
    let c = palette::series(i);
    match kind {
        Kind::Line => div().w(px(12.)).h(px(2.)).rounded(px(1.)).bg(c),
        Kind::Scatter => div().size(px(8.)).rounded_full().bg(c),
        _ => div().size(px(9.)).rounded(px(2.)).bg(c),
    }
}

fn legend(c: &Chart, t: &Theme) -> Option<AnyElement> {
    let names: Vec<String> = c.data.series.iter().filter(|s| !s.is_empty()).cloned().collect();
    if c.spec.kind == Kind::Pie || names.len() < 2 {
        return None;
    }
    let mut row = div().flex().flex_wrap().gap_x(px(16.)).gap_y(px(4.)).mt(px(8.));
    for (i, n) in names.iter().enumerate() {
        row = row.child(
            div().flex().items_center().gap(px(6.)).text_size(px(12.)).text_color(t.text2).child(swatch(c.spec.kind, i)).child(SharedString::from(n.clone())),
        );
    }
    Some(row.into_any_element())
}

/// A pie's legend lists every slice with its share, which is the number a
/// pie is drawn to say and the one it says least exactly.
fn pie_legend(c: &Chart, t: &Theme) -> AnyElement {
    let slices = c.data.points.first().cloned().unwrap_or_default();
    let total: f64 = slices.iter().map(|s| s.y.max(0.)).sum();
    let mut col = div().flex().flex_col().gap(px(7.)).justify_center();
    for (i, s) in slices.iter().enumerate() {
        let share = if total > 0. { s.y / total * 100. } else { 0. };
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.5))
                .child(swatch(Kind::Pie, i))
                .child(div().text_color(t.text2).min_w(px(80.)).child(SharedString::from(s.label.clone())))
                .child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text).child(format!("{}%", scale::format_value(share, ""))))
                .child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(scale::format_value(s.y, &c.spec.y.unit))),
        );
    }
    col.into_any_element()
}

/// The chart: its title, the plot with its axis titles, and the legend.
pub fn view(c: Arc<Chart>, hover: Option<usize>, on_hover: OnHover, t: &Theme) -> AnyElement {
    let spec = Arc::new(c.spec.clone());
    let data = Arc::new(c.data.clone());
    let title = div()
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.text)
        .mb(px(6.))
        .child(SharedString::from(c.spec.title.clone()));
    let mut out = div().flex().flex_col().w_full().child(title);
    if c.spec.kind == Kind::Pie {
        let plot = paint::chart_canvas(spec, data, hover, on_hover).size(px(PIE)).flex_none();
        return out.child(div().flex().items_center().gap(px(28.)).child(plot).child(pie_legend(&c, t))).into_any_element();
    }
    let y_title = c.spec.y.title();
    let x_title = c.spec.x.title();
    out = out
        .child(div().text_size(px(11.5)).text_color(t.text3).mb(px(2.)).child(SharedString::from(y_title)))
        .child(paint::chart_canvas(spec, data, hover, on_hover).w_full().h(px(PLOT_H)))
        .child(div().flex().justify_center().text_size(px(11.5)).text_color(t.text3).child(SharedString::from(x_title)));
    if let Some(l) = legend(&c, t) {
        out = out.child(l);
    }
    out.into_any_element()
}
