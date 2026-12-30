//! What a script drew, in the shapes the page expects.

use crate::tested::{Alert, Tested};
use opentern_core::Bar;
use opentern_series::drawings::{self, NO_X, XLoc};
use opentern_series::study::{Display, FillBetween, Instance, LineStyle, Location, PlotSpec, PlotStyle, ShapeKind};
use serde::Serialize;
use std::collections::HashMap;

/// 0xRRGGBBAA as "#rrggbbaa".
pub(crate) fn color(c: u32) -> String {
    format!("#{c:08x}")
}

/// A colour, or nothing if it can't be seen.
fn seen(c: u32) -> Option<String> {
    (c & 0xFF != 0).then(|| color(c))
}

/// A colour per bar: an index into `palette`, -1 for none.
#[derive(Serialize, Default)]
pub struct Colors {
    palette: Vec<String>,
    at: Vec<i32>,
}

impl Colors {
    /// `None` in `each` is a bar without a colour.
    fn of(each: impl Iterator<Item = Option<u32>>) -> Colors {
        let mut known: HashMap<u32, i32> = HashMap::new();
        let mut out = Colors::default();
        for c in each {
            out.at.push(match c {
                None => -1,
                Some(c) => *known.entry(c).or_insert_with(|| {
                    out.palette.push(color(c));
                    out.palette.len() as i32 - 1
                }),
            });
        }
        out
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlotBase {
    title: &'static str,
    offset: i64,
    pane: bool,
    price_scale: bool,
    legend: bool,
    data_window: bool,
    overlay: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Plot {
    Line {
        #[serde(flatten)]
        base_: PlotBase,
        kind: &'static str,
        values: Vec<f64>,
        /// The line goes on across bars without a value.
        bridged: bool,
        color: String,
        colors: Option<Colors>,
        width: u8,
        dash: &'static str,
        base: f64,
    },
    Candle {
        #[serde(flatten)]
        base_: PlotBase,
        kind: &'static str,
        open: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        close: Vec<f64>,
        color: String,
        colors: Option<Colors>,
        wicks: Option<Colors>,
        borders: Option<Colors>,
    },
    Shape {
        #[serde(flatten)]
        base_: PlotBase,
        kind: &'static str,
        shape: &'static str,
        location: &'static str,
        text: String,
        size: &'static str,
        marks: Vec<Mark>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Mark {
    bar: usize,
    price: f64,
    color: Option<String>,
    text_color: Option<String>,
}

#[derive(Serialize)]
struct Level {
    title: &'static str,
    price: f64,
    color: String,
    dash: &'static str,
    width: u8,
    visible: bool,
}

#[derive(Serialize)]
struct Fill {
    title: &'static str,
    from: usize,
    to: usize,
    levels: bool,
    color: Option<String>,
    colors: Option<Colors>,
    gradient: Option<Gradient>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Gradient {
    top: Vec<f64>,
    bottom: Vec<f64>,
    top_colors: Colors,
    bottom_colors: Colors,
}

/// Colours behind bars, or of the chart's bars.
#[derive(Serialize)]
struct Tint {
    colors: Colors,
    offset: i64,
    overlay: bool,
}

#[derive(Serialize)]
struct Line {
    bars: bool,
    overlay: bool,
    x1: i64,
    y1: f64,
    x2: i64,
    y2: f64,
    extend: String,
    color: Option<String>,
    style: String,
    width: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PineBox {
    bars: bool,
    overlay: bool,
    left: i64,
    top: f64,
    right: i64,
    bottom: f64,
    extend: String,
    background: Option<String>,
    border: Option<String>,
    border_width: f64,
    border_style: String,
    text: String,
    text_color: Option<String>,
    text_size: &'static str,
    h_align: String,
    v_align: String,
    wrap: bool,
    bold: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Label {
    bars: bool,
    overlay: bool,
    x: i64,
    y: f64,
    yloc: String,
    text: String,
    style: String,
    color: Option<String>,
    text_color: Option<String>,
    size: &'static str,
    align: String,
    tooltip: String,
    bold: bool,
}

#[derive(Serialize)]
struct Polyline {
    bars: bool,
    overlay: bool,
    points: Vec<(i64, f64)>,
    curved: bool,
    closed: bool,
    color: Option<String>,
    fill: Option<String>,
    style: String,
    width: f64,
}

#[derive(Serialize)]
struct Linefill {
    a: Line,
    b: Line,
    color: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Cell {
    text: String,
    color: Option<String>,
    background: Option<String>,
    h_align: String,
    v_align: String,
    size: &'static str,
    tooltip: String,
    bold: bool,
    width: f64,
    height: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Table {
    overlay: bool,
    position: String,
    columns: usize,
    rows: usize,
    background: Option<String>,
    frame: Option<String>,
    frame_width: f64,
    border: Option<String>,
    border_width: f64,
    cells: Vec<Cell>,
    merged: Vec<(usize, usize, usize, usize)>,
}

/// Everything one run of a script drew.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    plots: Vec<Plot>,
    levels: Vec<Level>,
    fills: Vec<Fill>,
    backgrounds: Vec<Tint>,
    bar_colors: Vec<Tint>,
    lines: Vec<Line>,
    boxes: Vec<PineBox>,
    labels: Vec<Label>,
    polylines: Vec<Polyline>,
    linefills: Vec<Linefill>,
    tables: Vec<Table>,
    warnings: Vec<String>,
    /// Of a strategy: how it would have traded.
    pub(crate) tested: Option<Tested>,
    pub(crate) alerts: Vec<Alert>,
    /// What it wrote with `log.*`, newest last.
    pub(crate) logs: Vec<String>,
}

impl RunResult {
    pub(crate) fn of(study: &Instance, candles: &[Bar], warnings: Vec<String>) -> RunResult {
        let bars = candles.len();
        let mut out = RunResult { warnings, ..RunResult::default() };
        // Where each of the engine's plots went.
        let mut places = vec![None; study.meta.plots.len()];
        for (i, place) in places.iter_mut().enumerate() {
            let read = Reader { study, spec: study.plot_spec(i), i, candles };
            match read.spec.style {
                PlotStyle::Hidden => {}
                PlotStyle::Background => out.backgrounds.push(read.tint()),
                PlotStyle::BarColor => out.bar_colors.push(read.tint()),
                _ => {
                    *place = Some(out.plots.len());
                    out.plots.push(read.plot());
                }
            }
        }

        let moved = study.levels();
        for (i, h) in study.meta.hlines.iter().enumerate() {
            let (price, own) = moved.get(i).copied().unwrap_or((h.value, None));
            let c = own.unwrap_or(h.color.0);
            let visible = h.visible && price.is_finite() && c & 0xFF != 0;
            out.levels.push(Level {
                title: h.title,
                price,
                color: color(c),
                dash: dash(h.style),
                width: h.width,
                visible,
            });
        }

        for (i, f) in study.meta.fills.iter().enumerate() {
            if !study.fill_visible(i) {
                continue;
            }
            let (from, to, levels) = match f.between {
                FillBetween::HLines(a, b) => (a, b, true),
                FillBetween::Plots(a, b) => match (places.get(a), places.get(b)) {
                    (Some(Some(a)), Some(Some(b))) => (*a, *b, false),
                    _ => continue,
                },
            };
            let first = f.show_last.map_or(0, |n| bars.saturating_sub(n));
            let palette: Vec<u32> = f.colors.iter().map(|c| c.1.0).collect();
            let each = (0..bars).map(|b| {
                let c = pick(study.out.fill_raw[i][b], &palette, study.out.fills[i][b]);
                (b >= first && c & 0xFF != 0).then_some(c)
            });
            let gradient = f.gradient.map(|[top, bottom]| {
                let read = |i| Reader { study, spec: study.plot_spec(i), i, candles };
                let values = |i: usize| cut(&study.out.plots[i], first);
                Gradient {
                    top: values(top),
                    bottom: values(bottom),
                    top_colors: Colors::of((0..bars).map(|b| Some(read(top).color(b)))),
                    bottom_colors: Colors::of((0..bars).map(|b| Some(read(bottom).color(b)))),
                }
            });
            let colors = Colors::of(each);
            let flat = first == 0 && colors.palette.len() == 1 && !colors.at.contains(&-1);
            out.fills.push(Fill {
                title: f.title,
                from,
                to,
                levels,
                color: flat.then(|| colors.palette[0].clone()),
                colors: (!flat && gradient.is_none()).then_some(colors),
                gradient,
            });
        }

        if let Some(d) = &study.drawings {
            out.draw(d, candles.last().map_or(0.0, |b| b.close));
        }
        out
    }

    fn draw(&mut self, d: &drawings::Drawings, close: f64) {
        self.lines = d.lines.iter().filter_map(line).collect();
        self.linefills = d
            .linefills
            .iter()
            .filter_map(|f| Some(Linefill { a: line(&f.a)?, b: line(&f.b)?, color: seen(f.color) }))
            .collect();
        self.boxes = d
            .boxes
            .iter()
            .filter(|b| b.left != NO_X && b.right != NO_X && b.top.is_finite() && b.bottom.is_finite())
            .map(|b| PineBox {
                bars: b.xloc == XLoc::BarIndex,
                overlay: b.overlay,
                left: b.left,
                top: b.top,
                right: b.right,
                bottom: b.bottom,
                extend: b.extend.to_string(),
                background: seen(b.bgcolor),
                border: seen(b.border_color),
                border_width: b.border_width,
                border_style: b.border_style.to_string(),
                text: b.text.to_string(),
                text_color: seen(b.text_color),
                text_size: size(&b.text_size),
                h_align: b.text_halign.to_string(),
                v_align: b.text_valign.to_string(),
                wrap: b.wrap,
                bold: b.bold,
            })
            .collect();
        self.labels = d
            .labels
            .iter()
            .filter(|l| l.x != NO_X && (l.y.is_finite() || &*l.yloc != "price"))
            .map(|l| Label {
                bars: l.xloc == XLoc::BarIndex,
                overlay: l.overlay,
                x: l.x,
                y: if l.y.is_finite() { l.y } else { close },
                yloc: l.yloc.to_string(),
                text: l.text.to_string(),
                style: l.style.to_string(),
                color: seen(l.color),
                text_color: seen(l.textcolor),
                size: size(&l.size),
                align: l.textalign.to_string(),
                tooltip: l.tooltip.to_string(),
                bold: l.bold,
            })
            .collect();
        self.polylines = d
            .polylines
            .iter()
            .map(|p| Polyline {
                bars: p.xloc == XLoc::BarIndex,
                overlay: p.overlay,
                points: p.points.iter().copied().filter(|(x, y)| *x != NO_X && y.is_finite()).collect(),
                curved: p.curved,
                closed: p.closed,
                color: seen(p.line_color),
                fill: seen(p.fill_color),
                style: p.line_style.to_string(),
                width: p.line_width,
            })
            .collect();
        self.tables = d
            .tables
            .iter()
            .map(|t| Table {
                overlay: t.overlay,
                position: t.position.to_string(),
                columns: t.columns,
                rows: t.rows,
                background: seen(t.bgcolor),
                frame: seen(t.frame_color),
                frame_width: t.frame_width,
                border: seen(t.border_color),
                border_width: t.border_width,
                cells: t
                    .cells
                    .iter()
                    .map(|c| Cell {
                        text: c.text.to_string(),
                        color: seen(c.text_color),
                        background: seen(c.bgcolor),
                        h_align: c.text_halign.to_string(),
                        v_align: c.text_valign.to_string(),
                        size: size(&c.text_size),
                        tooltip: c.tooltip.to_string(),
                        bold: c.bold,
                        width: c.width,
                        height: c.height,
                    })
                    .collect(),
                merged: t.merged.clone(),
            })
            .collect();
    }
}

/// A script's own colour for a bar, or else the one from its palette.
fn pick(raw: u32, palette: &[u32], at: u8) -> u32 {
    if raw != 0 { raw } else { palette.get(at as usize).or(palette.first()).copied().unwrap_or(0) }
}

/// The values from bar `first` on, and nothing before.
fn cut(values: &[f64], first: usize) -> Vec<f64> {
    values.iter().enumerate().map(|(i, v)| if i < first { f64::NAN } else { *v }).collect()
}

/// Reads one plot of a study that has run.
struct Reader<'a> {
    study: &'a Instance,
    spec: &'a PlotSpec,
    i: usize,
    candles: &'a [Bar],
}

impl Reader<'_> {
    fn color(&self, bar: usize) -> u32 {
        let out = &self.study.out;
        let at = out.colors[self.i][bar] as usize;
        let palette = &self.spec.colors;
        match out.raw[self.i][bar] {
            0 => palette.get(at).or(palette.first()).map_or(0, |c| c.1.0),
            raw => raw,
        }
    }

    /// Nothing if one colour does for all bars.
    fn colors(&self) -> (String, Option<Colors>) {
        let colors = Colors::of((0..self.candles.len()).map(|b| Some(self.color(b))));
        match colors.palette.as_slice() {
            [one] => (one.clone(), None),
            _ => (color(self.spec.colors.first().map_or(0, |c| c.1.0)), Some(colors)),
        }
    }

    fn auxiliary(&self, channel: usize) -> Option<Colors> {
        let each = self.study.out.auxiliary[self.i].as_ref()?;
        let given = Colors::of(each.iter().map(|c| (c[channel] != 0).then_some(c[channel])));
        (!given.palette.is_empty()).then_some(given)
    }

    fn overlay(&self) -> bool {
        self.spec.options.as_ref().is_some_and(|o| o.force_overlay)
    }

    fn first(&self) -> usize {
        let last = self.spec.options.as_ref().and_then(|o| o.show_last);
        last.map_or(0, |n| self.candles.len().saturating_sub(n.value(&self.study.inputs).max(0) as usize))
    }

    fn tint(&self) -> Tint {
        let first = self.first();
        let values = &self.study.out.plots[self.i];
        let shown = self.spec.display().contains(Display::PANE);
        let each = (0..self.candles.len()).map(|b| (shown && b >= first && !values[b].is_nan()).then(|| self.color(b)));
        Tint { colors: Colors::of(each), offset: self.study.plot_offset(self.i), overlay: self.overlay() }
    }

    fn plot(&self) -> Plot {
        let display = self.spec.display();
        let base_ = PlotBase {
            title: self.spec.title,
            offset: self.study.plot_offset(self.i),
            pane: display.contains(Display::PANE),
            price_scale: display.contains(Display::PRICE_SCALE),
            legend: display.contains(Display::STATUS_LINE),
            data_window: display.contains(Display::DATA_WINDOW),
            overlay: self.overlay(),
        };
        let first = self.first();
        let values = |i: usize| cut(&self.study.out.plots[i], first);
        let options = self.spec.options.as_ref();
        let kind = match self.spec.style {
            PlotStyle::Candle | PlotStyle::OhlcBar => {
                let (color, colors) = self.colors();
                return Plot::Candle {
                    base_,
                    kind: if self.spec.style == PlotStyle::Candle { "candle" } else { "bar" },
                    open: values(self.i),
                    high: values(self.i + 1),
                    low: values(self.i + 2),
                    close: values(self.i + 3),
                    color,
                    colors,
                    wicks: self.auxiliary(0),
                    borders: self.auxiliary(1),
                };
            }
            PlotStyle::Shape => return self.shape(base_, &values(self.i)),
            PlotStyle::StepLine | PlotStyle::StepLineDiamond | PlotStyle::StepLineBr => "step",
            PlotStyle::Histogram => "histogram",
            PlotStyle::Columns => "columns",
            PlotStyle::Area | PlotStyle::AreaBr => "area",
            PlotStyle::Circles => "circles",
            PlotStyle::Cross => "cross",
            _ => "line",
        };
        let (color, colors) = self.colors();
        Plot::Line {
            base_,
            kind,
            values: values(self.i),
            bridged: matches!(
                self.spec.style,
                PlotStyle::Line | PlotStyle::StepLine | PlotStyle::StepLineDiamond | PlotStyle::Area
            ),
            color,
            colors,
            width: self.spec.width,
            dash: options.map_or("solid", |o| dash(o.linestyle)),
            base: self.spec.base,
        }
    }

    fn shape(&self, base_: PlotBase, values: &[f64]) -> Plot {
        let options = self.spec.options.as_ref();
        let arrow = options.and_then(|o| o.arrow);
        let shape = self.spec.shape.as_ref();
        let location = shape.map_or(Location::AboveBar, |s| s.location);
        // `false` is 0. At a price of its own, 0 is a height like any other.
        let shown = |v: f64| !v.is_nan() && (v != 0.0 || location == Location::Absolute);
        let marks = values
            .iter()
            .enumerate()
            .filter(|(_, v)| shown(**v))
            .map(|(bar, v)| Mark {
                bar,
                // The chart keeps every height in view, also where it goes by the bar.
                price: match location {
                    Location::Absolute => *v,
                    Location::BelowBar => self.candles[bar].low,
                    Location::AboveBar => self.candles[bar].high,
                    Location::Top | Location::Bottom => self.candles[bar].close,
                },
                color: seen(self.color(bar)),
                text_color: self.study.out.auxiliary[self.i]
                    .as_ref()
                    .and_then(|a| a.get(bar))
                    .filter(|c| c[0] != 0)
                    .map(|c| color(c[0])),
            })
            .collect();
        let kind = shape.map_or(ShapeKind::XCross, |s| s.kind);
        let mut text = shape.map_or("", |s| s.text).to_string();
        if let Some(c) = options.and_then(|o| o.character.as_deref()).filter(|_| kind == ShapeKind::Char) {
            text = if text.is_empty() || text == c { c.to_string() } else { format!("{c}\n{text}") };
        }
        Plot::Shape {
            base_,
            kind: "shape",
            shape: match kind {
                ShapeKind::TriangleUp => "triangleup",
                ShapeKind::TriangleDown => "triangledown",
                ShapeKind::ArrowUp => "arrowup",
                ShapeKind::ArrowDown => "arrowdown",
                ShapeKind::Circle => "circle",
                ShapeKind::Cross => "cross",
                ShapeKind::XCross => "xcross",
                ShapeKind::Diamond => "diamond",
                ShapeKind::Square => "square",
                ShapeKind::LabelUp => "label_up",
                ShapeKind::LabelDown => "label_down",
                ShapeKind::Flag => "flag",
                ShapeKind::Char => "none",
            },
            location: match location {
                Location::AboveBar => "abovebar",
                Location::BelowBar => "belowbar",
                Location::Top => "top",
                Location::Bottom => "bottom",
                Location::Absolute => "price",
            },
            text,
            size: match shape.map_or(8.0, |s| s.size) {
                _ if arrow.is_some() => "normal",
                s if s <= 6.0 => "tiny",
                s if s <= 9.0 => "small",
                s if s <= 13.0 => "normal",
                s if s <= 19.0 => "large",
                _ => "huge",
            },
            marks,
        }
    }
}

fn line(l: &drawings::Line) -> Option<Line> {
    if l.x1 == NO_X || l.x2 == NO_X || !l.y1.is_finite() || !l.y2.is_finite() {
        return None;
    }
    Some(Line {
        bars: l.xloc == XLoc::BarIndex,
        overlay: l.overlay,
        x1: l.x1,
        y1: l.y1,
        x2: l.x2,
        y2: l.y2,
        extend: l.extend.to_string(),
        color: seen(l.color),
        style: l.style.to_string(),
        width: l.width,
    })
}

fn dash(s: LineStyle) -> &'static str {
    match s {
        LineStyle::Solid => "solid",
        LineStyle::Dashed => "dashed",
        LineStyle::Dotted => "dotted",
    }
}

/// The chart has six text sizes; Pine also takes points.
fn size(text: &str) -> &'static str {
    match text {
        "tiny" => "tiny",
        "small" => "small",
        "normal" => "normal",
        "large" => "large",
        "huge" => "huge",
        _ => match text.parse::<f64>() {
            Ok(p) if p <= 0.0 => "auto",
            Ok(p) if p <= 9.0 => "tiny",
            Ok(p) if p <= 12.0 => "small",
            Ok(p) if p <= 17.0 => "normal",
            Ok(p) if p <= 28.0 => "large",
            Ok(_) => "huge",
            Err(_) => "auto",
        },
    }
}
