// The chart an agent drew, read from its render_chart tool input, and what a
// renderer derives from it before drawing: the order of the series and the
// categories, and the scales.
//
// The server has already validated the spec (internal/chart/spec.go) and the
// model was told "rendered", so this does not repeat the rules; it reads
// defensively and returns None for anything it cannot draw, and that call then
// stays an ordinary tool step. The derivation is the twin of
// internal/chart/derive.go, and the tests read the same fixtures the Go tests
// do, which is what stops the desktop drawing a different chart from the web.

use super::scale::{self, Scale};
use serde_json::{Map, Value};

/// kunai's own chart tool, as the CLI names it.
pub const TOOL: &str = "mcp__kunai__render_chart";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Bar,
    Line,
    Area,
    Scatter,
    Pie,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum XType {
    Nominal,
    Ordinal,
    Quantitative,
    Temporal,
}

impl XType {
    fn parse(s: &str) -> Option<XType> {
        Some(match s {
            "nominal" => XType::Nominal,
            "ordinal" => XType::Ordinal,
            "quantitative" => XType::Quantitative,
            "temporal" => XType::Temporal,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            XType::Nominal => "nominal",
            XType::Ordinal => "ordinal",
            XType::Quantitative => "quantitative",
            XType::Temporal => "temporal",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Axis {
    pub field: String,
    pub label: String,
    pub unit: String,
}

impl Axis {
    pub fn title(&self) -> String {
        scale::axis_title(&self.label, &self.field, &self.unit)
    }
}

/// A chart spec, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub kind: Kind,
    pub title: String,
    pub x: Axis,
    pub x_type: XType,
    pub y: Axis,
    /// The field naming each row's series, and its label.
    pub series: Option<(String, String)>,
    pub stack: bool,
    pub rows: Vec<Map<String, Value>>,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

fn axis(v: &Value) -> Option<(Axis, Option<XType>)> {
    let field = s(v, "field");
    if field.is_empty() {
        return None;
    }
    let t = v.get("type").and_then(Value::as_str).and_then(XType::parse);
    Some((Axis { field, label: s(v, "label"), unit: s(v, "unit") }, t))
}

/// Reads a tool input as a chart, or None when it is not one this can draw.
pub fn parse(input: &Value) -> Option<Spec> {
    let kind = match input.get("type")?.as_str()? {
        "bar" => Kind::Bar,
        "line" => Kind::Line,
        "area" => Kind::Area,
        "scatter" => Kind::Scatter,
        "pie" => Kind::Pie,
        _ => return None,
    };
    let (x, xt) = axis(input.get("x")?)?;
    let (y, _) = axis(input.get("y")?)?;
    let series = input.get("series").filter(|v| v.is_object()).map(|v| (s(v, "field"), s(v, "label"))).filter(|(f, _)| !f.is_empty());
    let rows: Vec<Map<String, Value>> =
        input.get("rows")?.as_array()?.iter().map(|r| r.as_object().cloned()).collect::<Option<_>>()?;
    if rows.is_empty() {
        return None;
    }
    let mut spec = Spec {
        kind,
        title: s(input, "title"),
        x,
        x_type: XType::Nominal,
        y,
        series: if kind == Kind::Pie { None } else { series },
        stack: input.get("stack").and_then(Value::as_bool).unwrap_or(false) && matches!(kind, Kind::Bar | Kind::Area),
        rows,
    };
    spec.x_type = xt.unwrap_or_else(|| resolve_x_type(&spec));
    // Every row must carry what the renderer reads; the server refused
    // anything else, so a miss here means a spec from somewhere else.
    for r in &spec.rows {
        let yv = r.get(&spec.y.field)?.as_f64()?;
        if !yv.is_finite() {
            return None;
        }
        let xv = r.get(&spec.x.field)?;
        match spec.x_type {
            XType::Quantitative if !categorical(&spec) => {
                xv.as_f64()?;
            }
            XType::Temporal => {
                scale::time_of(xv)?;
            }
            _ => {
                if key(xv).is_none() {
                    return None;
                }
            }
        }
        if let Some((f, _)) = &spec.series {
            key(r.get(f)?)?;
        }
    }
    if spec.series.is_none() && spec.stack {
        spec.stack = false;
    }
    Some(spec)
}

/// What x is when the spec does not say (spec.go resolveXType).
fn resolve_x_type(s: &Spec) -> XType {
    match s.kind {
        Kind::Bar | Kind::Pie => return XType::Nominal,
        Kind::Scatter => return XType::Quantitative,
        _ => {}
    }
    let (mut all_num, mut all_time) = (true, true);
    for r in &s.rows {
        match r.get(&s.x.field) {
            Some(Value::Number(_)) => all_time = false,
            Some(Value::String(t)) => {
                all_num = false;
                if scale::parse_time(t).is_none() {
                    all_time = false;
                }
            }
            _ => {
                all_num = false;
                all_time = false;
            }
        }
    }
    if all_num {
        XType::Quantitative
    } else if all_time {
        XType::Temporal
    } else {
        XType::Ordinal
    }
}

/// The string a value is grouped and labelled by: a number prints the
/// shortest way that round-trips, so 2024 is "2024".
pub fn key(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => n.as_f64().map(|f| format!("{f}")),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// x drawn as bands or points in a fixed order rather than on a continuous axis.
pub fn categorical(s: &Spec) -> bool {
    matches!(s.kind, Kind::Bar | Kind::Pie) || matches!(s.x_type, XType::Nominal | XType::Ordinal)
}

/// One plotted value.
#[derive(Clone, Debug, PartialEq)]
pub struct Datum {
    /// The x value as written, for labels and tooltips.
    pub label: String,
    /// The category index, for categorical x; the number or time otherwise.
    pub x: f64,
    pub y: f64,
}

/// Everything the renderer reads, derived once per spec.
#[derive(Clone, Debug, PartialEq)]
pub struct Data {
    /// Series names in first-appearance order; one empty name for a chart
    /// with no series.
    pub series: Vec<String>,
    pub categories: Vec<String>,
    /// Per series, its points in x order.
    pub points: Vec<Vec<Datum>>,
    pub y: Option<Scale>,
    pub y_ticks: Vec<String>,
    /// For continuous x: the scale (quantitative) or the [min, max] (temporal).
    pub x: Option<Scale>,
    pub x_ticks: Vec<String>,
    pub x_domain: Option<(f64, f64)>,
}

/// The derivation (derive.go Derive).
pub fn derive(s: &Spec) -> Data {
    let mut series: Vec<String> = Vec::new();
    if let Some((f, _)) = &s.series {
        for r in &s.rows {
            let k = r.get(f).and_then(key).unwrap_or_default();
            if !series.contains(&k) {
                series.push(k);
            }
        }
    }
    let named = !series.is_empty();
    if !named {
        series.push(String::new());
    }
    let cat = categorical(s);
    let categories = if cat { categories(s) } else { Vec::new() };

    let mut points: Vec<Vec<Datum>> = vec![Vec::new(); series.len()];
    for r in &s.rows {
        let si = match &s.series {
            Some((f, _)) => {
                let k = r.get(f).and_then(key).unwrap_or_default();
                series.iter().position(|n| *n == k).unwrap_or(0)
            }
            None => 0,
        };
        let xv = &r[&s.x.field];
        let label = key(xv).unwrap_or_default();
        let x = if cat {
            categories.iter().position(|c| *c == label).unwrap_or(0) as f64
        } else if s.x_type == XType::Temporal {
            scale::time_of(xv).unwrap_or(0.)
        } else {
            xv.as_f64().unwrap_or(0.)
        };
        points[si].push(Datum { label, x, y: r[&s.y.field].as_f64().unwrap_or(0.) });
    }
    if s.kind != Kind::Scatter {
        for p in &mut points {
            p.sort_by(|a, b| a.x.total_cmp(&b.x));
        }
    }

    let mut d = Data {
        series: if named { series } else { vec![String::new()] },
        categories,
        points,
        y: None,
        y_ticks: Vec::new(),
        x: None,
        x_ticks: Vec::new(),
        x_domain: None,
    };
    if s.kind == Kind::Pie {
        return d;
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    if s.stack {
        let mut sums: Vec<(String, f64)> = Vec::new();
        for r in &s.rows {
            let k = key(&r[&s.x.field]).unwrap_or_default();
            let v = r[&s.y.field].as_f64().unwrap_or(0.);
            match sums.iter_mut().find(|(c, _)| *c == k) {
                Some((_, t)) => *t += v,
                None => sums.push((k, v)),
            }
        }
        for (_, v) in sums {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    } else {
        for r in &s.rows {
            let v = r[&s.y.field].as_f64().unwrap_or(0.);
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    let ys = scale::nice_scale(lo, hi, matches!(s.kind, Kind::Bar | Kind::Area));
    d.y_ticks = scale::tick_labels(&ys, &s.y.unit);
    d.y = Some(ys);
    if !cat && s.x_type == XType::Quantitative {
        let (lo, hi) = d.points.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| (l.min(p.x), h.max(p.x)));
        let xs = scale::nice_scale(lo, hi, false);
        d.x_ticks = scale::tick_labels(&xs, &s.x.unit);
        d.x_domain = Some((xs.lo, xs.hi));
        d.x = Some(xs);
    }
    if !cat && s.x_type == XType::Temporal {
        let (lo, hi) = d.points.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| (l.min(p.x), h.max(p.x)));
        d.x_domain = Some((lo, hi));
    }
    d
}

/// x's distinct values in drawing order: as the rows give them for nominal
/// and ordinal x (the model chose that order), ascending for numbers and dates.
fn categories(s: &Spec) -> Vec<String> {
    let mut cs: Vec<(String, f64)> = Vec::new();
    for r in &s.rows {
        let v = &r[&s.x.field];
        let k = key(v).unwrap_or_default();
        if cs.iter().any(|(c, _)| *c == k) {
            continue;
        }
        let n = match s.x_type {
            XType::Quantitative => v.as_f64().unwrap_or(0.),
            XType::Temporal => scale::time_of(v).unwrap_or(0.),
            _ => 0.,
        };
        cs.push((k, n));
    }
    if matches!(s.x_type, XType::Quantitative | XType::Temporal) {
        cs.sort_by(|a, b| a.1.total_cmp(&b.1));
    }
    cs.into_iter().map(|(k, _)| k).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> Vec<(String, Value)> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../internal/chart/testdata/fixtures");
        let mut out: Vec<(String, Value)> = std::fs::read_dir(dir)
            .expect("fixtures dir")
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .map(|p| (p.file_name().unwrap().to_string_lossy().to_string(), serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap()))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn strs(v: &Value) -> Vec<String> {
        v.as_array().map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect()).unwrap_or_default()
    }

    fn nums(v: &Value) -> Option<(f64, f64)> {
        v.as_array().map(|a| (a[0].as_f64().unwrap(), a[1].as_f64().unwrap()))
    }

    // The same answers as the Go reference, for every valid fixture.
    #[test]
    fn every_fixture_derives_the_reference_model() {
        let all = fixtures();
        assert!(all.len() >= 10, "only {} fixtures", all.len());
        let mut checked = 0;
        for (name, fx) in all {
            if !fx["valid"].as_bool().unwrap() {
                continue;
            }
            let spec = parse(&fx["spec"]).unwrap_or_else(|| panic!("{name}: not drawable"));
            let d = derive(&spec);
            let m = &fx["model"];
            assert_eq!(spec.x_type.name(), m["xType"].as_str().unwrap(), "{name} xType");
            let series: Vec<String> = d.series.iter().filter(|s| !s.is_empty()).cloned().collect();
            assert_eq!(series, strs(&m["series"]), "{name} series");
            assert_eq!(d.categories, strs(&m["categories"]), "{name} categories");
            assert_eq!(d.y.as_ref().map(|y| (y.lo, y.hi)), nums(&m["yDomain"]), "{name} yDomain");
            assert_eq!(d.y_ticks, strs(&m["yTicks"]), "{name} yTicks");
            assert_eq!(d.x_domain, nums(&m["xDomain"]), "{name} xDomain");
            assert_eq!(d.x_ticks, strs(&m["xTicks"]), "{name} xTicks");
            checked += 1;
        }
        assert!(checked >= 10);
    }

    #[test]
    fn a_spec_it_cannot_draw_is_none() {
        assert!(parse(&serde_json::json!({"type": "donut", "x": {"field": "a"}, "y": {"field": "b"}, "rows": [{"a": "x", "b": 1}]})).is_none());
        assert!(parse(&serde_json::json!({"type": "bar", "x": {"field": "a"}, "y": {"field": "b"}, "rows": [{"a": "x", "b": "1"}]})).is_none());
        assert!(parse(&serde_json::json!({"type": "bar", "x": {"field": "a"}, "y": {"field": "b"}, "rows": []})).is_none());
    }
}
