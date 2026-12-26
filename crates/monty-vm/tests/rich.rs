//! What a value shows on a page.

use monty_vm::{Cell, Domain, Program, Rich, Shown};

fn show(source: &str) -> Shown {
    let mut p = Program::new(None, monty_std::PACKAGES);
    p.machine().seed(7);
    match p.run(source) {
        Ok(v) => p.machine().show(&v.unwrap()),
        Err(stop) => panic!("{source}\n{stop}"),
    }
}

fn rows(shown: Shown) -> (Vec<(String, bool)>, Vec<Vec<String>>, usize) {
    let Some(Rich::Table(t)) = shown.rich else { panic!("no table in {}", shown.text) };
    let cell = |c: Cell| match c {
        Cell::Text(t) => t,
        Cell::Missing => "?".into(),
    };
    (t.columns, t.rows.into_iter().map(|r| r.into_iter().map(cell).collect()).collect(), t.total)
}

#[test]
fn a_table_lines_its_numbers_up() {
    let (columns, cells, total) = rows(show("Table({name: [\"a\", \"b\"], x: [1.5, 20]})"));
    assert_eq!(columns, [("name".to_string(), false), ("x".into(), true)]);
    assert_eq!((cells, total), (vec![vec!["a".to_string(), "1.5".into()], vec!["b".into(), "20.0".into()]], 2));
}

#[test]
fn a_long_table_says_how_long() {
    let (_, cells, total) = rows(show("Table({n: range(5000)})"));
    assert_eq!((cells.len(), total), (200, 5000));
    let (columns, cells, _) = rows(show("Column(range(3))"));
    assert_eq!((columns, cells.len()), (vec![("value".to_string(), true)], 3));
}

#[test]
fn records_alike_are_a_table() {
    let (columns, cells, _) = rows(show("[{a: 1, b: \"x\"}, {a: 2, b: \"y\"}]"));
    assert_eq!((columns.len(), cells[1][1].as_str()), (2, "y"));
}

#[test]
fn a_distribution_brings_its_shape() {
    let Some(Rich::Dist(d)) = show("boxplot(gauss(10, 2))").rich else { panic!() };
    let s = d.summary.unwrap();
    assert!((s.mean - 10.0).abs() < 0.2 && (s.sd - 2.0).abs() < 0.2 && s.quantiles.is_sorted());
    assert_eq!(d.preferred, Some("boxplot"));
    let Domain::Continuous(bins) = d.domain else { panic!() };
    assert!((bins.iter().map(|b| b.2).sum::<f64>() - 1.0).abs() < 1e-9);
    let Some(Rich::Dist(die)) = show("choice([1, 2, 3])").rich else { panic!() };
    assert!(matches!(die.domain, Domain::Discrete(parts) if parts.len() == 3));
    let Some(Rich::Dist(coin)) = show("gauss(0, 1) > 0").rich else { panic!() };
    assert!(matches!(coin.domain, Domain::Boolean(p) if (p - 0.5).abs() < 0.05));
}

#[test]
fn a_fitted_model_reads_as_its_terms() {
    let Some(Rich::Fields(fields)) = show("use \"stats\"\nstats.ols([1, 2, 3.5, 4], {x: [1, 2, 3, 4]}, using: [\"x\"])").rich else {
        panic!()
    };
    let (name, terms) = fields.into_iter().next().unwrap();
    let (columns, cells, _) = rows(terms);
    assert_eq!((name.as_str(), columns[0].0.as_str(), columns[1].0.as_str(), cells.len()), ("terms", "name", "estimate", 2));
}

#[test]
fn plots_and_colours_are_drawn_and_plain_values_are_text() {
    assert!(matches!(show("use \"plot\"\nplot.line([1, 2], [3, 4])").rich, Some(Rich::Chart(svg)) if svg.starts_with("<svg")));
    assert!(matches!(show("colour(\"#ff0080\")").rich, Some(Rich::Colour([255, 0, 128, 255]))));
    assert!(matches!(show("[rgb(1, 2, 3), rgb(4, 5, 6)]").rich, Some(Rich::Colours(c)) if c.len() == 2));
    for plain in ["1", "\"a\"", "[1, 2, 3]", "true"] {
        assert!(show(plain).rich.is_none(), "{plain}");
    }
}

#[test]
fn a_fit_shows_its_trouble_before_its_parameters() {
    let source = "use \"fit\"
fit.curve(fn(p: {a: num, b: num, c: num}, x: num) => p.a * p.b * x + p.c, [1, 2, 3, 4], [2.1, 3.9, 6.2, 7.8], {a: 1, b: 1, c: 0})";
    let Some(Rich::Fields(fields)) = show(source).rich else { panic!() };
    let names: Vec<&str> = fields.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, ["trouble", "parameters", "residuals"]);
    assert!(fields[0].1.text.contains("do not pin down a, b"), "{}", fields[0].1.text);
    let mut fields = fields.into_iter().skip(1);
    let (_, cells, _) = rows(fields.next().unwrap().1);
    assert_eq!((cells[0][0].as_str(), cells[0][1].as_str()), ("a", "?"));
    assert_eq!(cells[2][0], "c");
    assert_ne!(cells[2][1], "?");
    assert!(matches!(fields.next().unwrap().1.rich, Some(Rich::Chart(svg)) if svg.starts_with("<svg")));
}

#[test]
fn a_posterior_shows_each_of_its_parameters() {
    let source = "use \"infer\"\ntype P = {mu: num, s: num}
let priors: Dist[P] = {mu: gauss(0, 5), s: infer.half_normal(3)}
let y = [1, 2, 4, 3]
let found = infer.posterior(priors, fn(p: P) => y.map(fn(v) => gauss(p.mu, p.s)), y)\n";
    let Some(Rich::Fields(fields)) = show(&format!("{source}found")).rich else { panic!() };
    let (columns, cells, _) = rows(fields.into_iter().last().unwrap().1);
    assert_eq!((columns.len(), cells.len(), cells[0][0].as_str()), (8, 2, "mu"));
    let shown = show(&format!("{source}infer.trusted(found)"));
    assert!(shown.text.starts_with("dist of {mu: dist(mean 2."), "{}", shown.text);
    let Some(Rich::Fields(parts)) = shown.rich else { panic!() };
    assert!(parts.len() == 2 && matches!(parts[0].1.rich, Some(Rich::Dist(_))));
}
