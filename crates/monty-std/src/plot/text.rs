//! Charts as characters, for a terminal and for a plot shown as a value.

use super::svg::heat_step;
use super::{Chart, Heat, Mark, Tone};
use crate::linalg::brief;

const COLUMNS: usize = 64;
const ROWS: usize = 16;

/// One glyph for each group, once there is more than one.
const GLYPHS: [char; 8] = ['●', '+', '×', '○', '▲', '□', '◆', '▽'];
const EIGHTHS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

pub fn render(chart: &Chart) -> String {
    let mut out: Vec<String> = Vec::new();
    if !chart.title.is_empty() {
        out.push(chart.title.clone());
        out.push(String::new());
    }
    if let Some(heat) = &chart.heat {
        draw_heat(&mut out, heat);
    } else if !chart.x.categories.is_empty() {
        draw_categories(&mut out, chart);
    } else {
        draw_grid(&mut out, chart);
    }
    out.iter().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n")
}

fn fit(name: &str, width: usize) -> String {
    let n = name.chars().count();
    if n > width {
        return name.chars().take(width - 1).chain(['…']).collect();
    }
    format!("{name}{}", " ".repeat(width - n))
}

fn name_width<'a>(names: impl Iterator<Item = &'a String>) -> usize {
    names.map(|n| n.chars().count()).max().unwrap_or(0).min(20)
}

/// A canvas of dots, two across and four down in each character.
struct Dots {
    cells: Vec<u8>,
}

impl Dots {
    fn set(&mut self, x: f64, y: f64) {
        let (across, down) = ((COLUMNS * 2) as f64, (ROWS * 4) as f64);
        let column = (x * (across - 1.0)).round();
        let row = ((1.0 - y) * (down - 1.0)).round();
        if !(0.0..across).contains(&column) || !(0.0..down).contains(&row) {
            return;
        }
        let (column, row) = (column as usize, row as usize);
        const BITS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
        self.cells[row / 4 * COLUMNS + column / 2] |= BITS[row % 4][column % 2];
    }
}

fn draw_grid(out: &mut Vec<String>, chart: &Chart) {
    let (x, y) = (chart.x.span(), chart.y.span());
    let across = |v: f64| (v - x.0) / (x.1 - x.0);
    let up = |v: f64| (v - y.0) / (y.1 - y.0);
    let mut grid = vec![vec![' '; COLUMNS]; ROWS];
    let cell = |fx: f64, fy: f64| {
        let column = (fx * (COLUMNS - 1) as f64).round().clamp(0.0, (COLUMNS - 1) as f64) as usize;
        let row = ((1.0 - fy) * (ROWS - 1) as f64).round().clamp(0.0, (ROWS - 1) as f64) as usize;
        (row, column)
    };
    for rule in &chart.rules {
        if rule.across {
            let row = cell(0.0, up(rule.at)).0;
            grid[row].iter_mut().for_each(|c| *c = '╌');
        } else {
            let column = cell(across(rule.at), 0.0).1;
            grid.iter_mut().for_each(|r| r[column] = '╎');
        }
    }
    let several = chart.legend.len() > 1;
    let glyph = |tone: Tone| match tone {
        Tone::Series(i) => GLYPHS[i % GLYPHS.len()],
        _ => '·',
    };
    for layer in &chart.layers {
        let mut dots = Dots { cells: vec![0; COLUMNS * ROWS] };
        let mut plot = |fx: f64, fy: f64, grid: &mut Vec<Vec<char>>| {
            if several {
                let (r, c) = cell(fx, fy);
                grid[r][c] = glyph(layer.tone);
            } else {
                dots.set(fx, fy);
            }
        };
        match &layer.mark {
            Mark::Points(points) => points.iter().for_each(|(a, b)| plot(across(*a), up(*b), &mut grid)),
            Mark::Line(points) => {
                for w in points.windows(2) {
                    let (from, to) = ((across(w[0].0), up(w[0].1)), (across(w[1].0), up(w[1].1)));
                    let steps = ((to.0 - from.0).abs() * 128.0).max((to.1 - from.1).abs() * 64.0).ceil().max(1.0);
                    for i in 0..=steps as usize {
                        let t = i as f64 / steps;
                        plot(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t, &mut grid);
                    }
                }
            }
            Mark::Band(rows) | Mark::Errors(rows) => {
                for (at, low, high) in rows {
                    plot(across(*at), up(*low), &mut grid);
                    plot(across(*at), up(*high), &mut grid);
                }
            }
            Mark::Bars(bars) => {
                for column in 0..COLUMNS {
                    let at = x.0 + (column as f64 + 0.5) / COLUMNS as f64 * (x.1 - x.0);
                    let Some(bar) = bars.iter().find(|b| at >= b.0 && at < b.1) else { continue };
                    let eighths = (up(bar.2) * (ROWS * 8) as f64).round() as usize;
                    // A count too small for an eighth still shows.
                    let eighths = if bar.2 > 0.0 { eighths.max(1) } else { 0 };
                    for (k, row) in grid.iter_mut().rev().enumerate() {
                        let part = eighths.saturating_sub(k * 8).min(8);
                        if part > 0 {
                            row[column] = EIGHTHS[part];
                        }
                    }
                }
            }
            Mark::Boxes(_) => {}
        }
        for (i, bits) in dots.cells.iter().enumerate().filter(|(_, b)| **b != 0) {
            grid[i / COLUMNS][i % COLUMNS] = char::from_u32(0x2800 + u32::from(*bits)).unwrap_or('•');
        }
    }
    if several {
        let names: Vec<String> = chart.legend.iter().map(|(n, t)| format!("{} {n}", glyph(*t))).collect();
        out.push(names.join("   "));
    }
    if !chart.y.label.is_empty() {
        out.push(chart.y.label.clone());
    }
    let ticks = chart.y.ticks(4);
    let gutter = name_width(ticks.iter().map(|(_, n)| n));
    let mut names = vec![String::new(); ROWS];
    for (at, name) in ticks {
        names[cell(0.0, up(at)).0] = name;
    }
    for (row, name) in grid.iter().zip(&names) {
        let edge = if name.is_empty() { '│' } else { '┤' };
        out.push(format!("{name:>gutter$} {edge}{}", row.iter().collect::<String>()));
    }
    out.push(format!("{} └{}", " ".repeat(gutter), "─".repeat(COLUMNS)));
    let mut foot = vec![' '; gutter + 2 + COLUMNS + 8];
    let mut free = 0;
    for (at, name) in chart.x.ticks(6) {
        let wide = name.chars().count();
        let start = (gutter + 2 + cell(across(at), 0.0).1).saturating_sub(wide / 2);
        if start >= free && start + wide <= foot.len() {
            name.chars().enumerate().for_each(|(i, c)| foot[start + i] = c);
            free = start + wide + 1;
        }
    }
    out.push(foot.into_iter().collect());
    if !chart.x.label.is_empty() {
        out.push(format!("{:>1$}", chart.x.label, (gutter + 2 + (COLUMNS + chart.x.label.chars().count()) / 2)));
    }
}

/// Bars and boxes lie on their side, where a name has a whole line.
fn draw_categories(out: &mut Vec<String>, chart: &Chart) {
    let gutter = name_width(chart.x.categories.iter());
    let (low, high) = chart.y.span();
    let width = 48;
    let at = |v: f64| ((v - low) / (high - low) * (width - 1) as f64).round().clamp(0.0, (width - 1) as f64) as usize;
    if !chart.y.label.is_empty() {
        out.push(format!("{} {}", " ".repeat(gutter), chart.y.label));
    }
    let mut lines: Vec<(Vec<char>, String)> =
        chart.x.categories.iter().map(|_| (vec![' '; width], String::new())).collect();
    for layer in &chart.layers {
        match &layer.mark {
            Mark::Bars(bars) => {
                for ((line, note), (_, _, v)) in lines.iter_mut().zip(bars) {
                    let (a, b) = (at(v.min(0.0)), at(v.max(0.0)));
                    line[a..=b].iter_mut().for_each(|c| *c = if *v == 0.0 { '▏' } else { '█' });
                    *note = brief(*v);
                }
            }
            Mark::Errors(rows) => {
                for ((_, note), (_, l, h)) in lines.iter_mut().zip(rows) {
                    note.push_str(&format!(" [{}, {}]", brief(*l), brief(*h)));
                }
            }
            Mark::Boxes(boxes) => {
                for ((line, note), b) in lines.iter_mut().zip(boxes) {
                    line[at(b.low)..=at(b.high)].iter_mut().for_each(|c| *c = '─');
                    line[at(b.low)] = '├';
                    line[at(b.high)] = '┤';
                    line[at(b.q1)..=at(b.q3)].iter_mut().for_each(|c| *c = '▒');
                    line[at(b.median)] = '┃';
                    b.outliers.iter().for_each(|o| line[at(*o)] = '∘');
                    *note = brief(b.median);
                }
            }
            Mark::Points(points) => {
                for (x, y) in points {
                    if let Some((line, _)) = lines.get_mut(x.round().max(0.0) as usize) {
                        line[at(*y)] = '●';
                    }
                }
            }
            Mark::Line(_) | Mark::Band(_) => {}
        }
    }
    for (name, (line, note)) in chart.x.categories.iter().zip(lines) {
        let line: String = line.into_iter().collect();
        out.push(format!("{} {line} {note}", fit(name, gutter)));
    }
}

fn draw_heat(out: &mut Vec<String>, heat: &Heat) {
    const SHADES: [&str; 5] = ["  ", "░░", "▒▒", "▓▓", "██"];
    let gutter = name_width(heat.row_names.iter());
    let (rows, columns) = (heat.rows.len().min(40), heat.rows[0].len().min(40));
    for (i, row) in heat.rows.iter().take(rows).enumerate() {
        let cells: String = row
            .iter()
            .take(columns)
            .map(|v| {
                let step = heat_step(heat, *v);
                if !heat.diverging {
                    return SHADES[(step * 5 / 13).min(4)].to_string();
                }
                // Size as the shade and sign as a mark, since there is no hue.
                let size = step.abs_diff(6);
                let sign = if step < 6 { '-' } else { '+' };
                if size == 0 { "  ".into() } else { format!("{sign}{}", ['░', '▒', '▓'][(size - 1) / 2]) }
            })
            .collect();
        out.push(format!("{} {cells}", fit(heat.row_names.get(i).map_or("", String::as_str), gutter.max(1))));
    }
    if rows < heat.rows.len() || columns < heat.rows[0].len() {
        out.push(format!("the first {rows} rows and {columns} columns of {} x {}", heat.rows.len(), heat.rows[0].len()));
    }
    out.push(format!("{} to {}", brief(heat.low), brief(heat.high)));
}
