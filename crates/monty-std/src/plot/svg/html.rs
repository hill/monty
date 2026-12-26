//! Include the plotted coordinates alongside the SVG. Both use the same layout.
use super::{escape, layout, tone, Chart, Mark};
use serde_json::json;

pub(crate) fn render(chart: &Chart) -> String {
    let page = layout(chart, false);
    let title = if chart.title.is_empty() { "Chart" } else { &chart.title };
    let mut marks = Vec::new();
    for layer in &chart.layers {
        let name = chart.legend.iter().find(|(_, t)| *t == layer.tone)
            .map(|(name, _)| name.as_str()).filter(|name| !name.is_empty())
            .unwrap_or(if chart.y.label.is_empty() { "Value" } else { &chart.y.label });
        let colour = tone(layer.tone);
        let mut add = |x: f64, y: f64, label: &str, value: String| {
            let key = chart.x.categories.get(x as usize).cloned().unwrap_or_else(|| x.to_string());
            marks.push((page.x(x), page.y(y), key, label.to_owned(), value, colour.clone()));
        };
        match &layer.mark {
            Mark::Line(points) | Mark::Points(points) => {
                for &(x, y) in points {
                    add(x, y, name, y.to_string());
                }
            }
            Mark::Bars(bars) => {
                for &(left, right, y) in bars {
                    let bin = format!("{left} … {right}");
                    add((left + right) / 2.0, y, if chart.x.categories.is_empty() { &bin } else { name }, y.to_string());
                }
            }
            Mark::Band(ranges) | Mark::Errors(ranges) => {
                for &(x, low, high) in ranges {
                    add(x, (low + high) / 2.0, "Interval", format!("{low} … {high}"));
                }
            }
            Mark::Boxes(boxes) => {
                for b in boxes {
                    add(b.at, b.median, "Median", b.median.to_string());
                    add(b.at, b.q1, "Lower quartile", b.q1.to_string());
                    add(b.at, b.q3, "Upper quartile", b.q3.to_string());
                }
            }
        }
    }
    marks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let heat = chart.heat.as_ref().map(|h| json!({
        "values": h.rows, "rows": h.row_names, "columns": h.column_names
    }));
    let data = json!({
        "marks": marks, "heat": heat, "axis": chart.x.label,
        "bounds": [page.left, page.top, page.right, page.bottom]
    });
    // A label containing </script> must remain data, even in a JSON script.
    let data = data.to_string().replace('<', "\\u003c");
    let title = escape(title);
    let svg = page.out;
    let (head, tail) = include_str!("page.html").split_once("<!-- chart -->").unwrap();
    let head = head.replace("{{title}}", &title);
    format!("{head}{svg}<script type=\"application/json\" id=\"data\">{data}</script>{tail}")
}
