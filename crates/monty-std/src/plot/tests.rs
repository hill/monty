use super::*;

struct Alone;

impl Host for Alone {
    fn call(&mut self, _: &Value, _: &[Value]) -> Result<Value> {
        fail("nothing here calls back")
    }
    fn random(&mut self) -> f64 {
        0.5
    }
    fn samples(&self) -> usize {
        1
    }
    fn print(&mut self, _: &str) {}
}

fn call(name: &str, args: &[Value]) -> Result<Value> {
    let (_, f) = PACKAGE.natives.iter().find(|(n, _)| *n == name).expect("the native exists");
    f(&mut Alone, args)
}

fn drawn(plot: &Value, how: &str) -> String {
    call(how, &[plot.clone()]).unwrap().as_str().unwrap().to_string()
}

fn list(v: &[f64]) -> Value {
    Value::nums(v.to_vec())
}

fn strs(v: &[&str]) -> Value {
    Value::list(v.iter().map(|s| Value::str(*s)).collect())
}

fn wave(i: usize) -> f64 {
    ((i as f64 * 12.9898).sin() * 43758.547).rem_euclid(1.0)
}

fn bell(i: usize) -> f64 {
    crate::stats::dist::normal_quantile(wave(i).clamp(1e-6, 1.0 - 1e-6))
}

/// One of every chart, with labels long enough to press on the layout.
fn gallery() -> Vec<(&'static str, Value)> {
    let s = Value::str;
    let n = 120;
    let x: Vec<f64> = (0..n).map(|i| wave(i) * 10.0).collect();
    let y: Vec<f64> = (0..n).map(|i| 3.0 * x[i] + bell(i + 500) * 4.0).collect();
    let by: Vec<&str> = (0..n).map(|i| ["wild type", "knockout", "rescue"][i % 3]).collect();
    let points = call("scatter", &[list(&x), list(&y), strs(&by), s("Growth against dose"), s("dose, mg"), s("growth, mm")]).unwrap();
    let steps: Vec<f64> = (0..20).map(f64::from).collect();
    let falls: Vec<f64> = steps.iter().map(|t| (-t / 9.0).exp()).collect();
    let curve = call("line", &[list(&steps), list(&falls), strs(&[]), s("Survival"), s("months"), s("alive"), Value::Bool(true)]).unwrap();
    let low: Vec<f64> = falls.iter().map(|f| f * 0.8).collect();
    let high: Vec<f64> = falls.iter().map(|f| (f * 1.2).min(1.0)).collect();
    let band = call("band", &[list(&steps), list(&low), list(&high), s("Survival"), s("months"), s("alive")]).unwrap();
    let both = call("over", &[band, curve]).unwrap();
    let ruled = call("rule", &[both, Value::Missing, Value::Num(0.5), s("median")]).unwrap();
    let sample: Vec<f64> = (0..2000).map(|i| 100.0 + 15.0 * bell(i)).collect();
    let genes = 6000;
    let effect: Vec<f64> = (0..genes).map(|i| bell(i) * 1.1).collect();
    let ps: Vec<f64> = (0..genes).map(|i| (wave(i + 9000) * (-effect[i].abs() * 2.5).exp()).clamp(1e-300, 1.0)).collect();
    let names: Vec<String> = (0..genes).map(|i| format!("GENE{i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let snps = 40_000;
    let chromosome: Vec<String> = (0..snps).map(|i| ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "X"][i * 13 / snps].into()).collect();
    let chromosome: Vec<&str> = chromosome.iter().map(String::as_str).collect();
    let place: Vec<f64> = (0..snps).map(|i| (i % (snps / 13)) as f64 * 40_000.0).collect();
    let scan: Vec<f64> = (0..snps).map(|i| if (12_300..12_340).contains(&i) { 10f64.powf(-12.0 * wave(i)) } else { wave(i).max(1e-6) }).collect();
    let tags: Vec<&str> = (0..snps).map(|i| if i == 12_316 { "rs429358" } else { "" }).collect();
    let grid: Vec<Value> = (0..12).map(|i| list(&(0..16).map(|j| bell(i * 16 + j)).collect::<Vec<_>>())).collect();
    let tissue = ["liver", "kidney", "heart", "lung", "brain", "spleen", "colon", "skin", "bone", "blood", "ovary", "testis"];
    let sample_names: Vec<String> = (0..16).map(|i| format!("sample {i}")).collect();
    let sample_names: Vec<&str> = sample_names.iter().map(String::as_str).collect();
    let groups = crate::stats::record(
        &["control", "low_dose", "high_dose"],
        (0..3).map(|g| list(&(0..40).map(|i| bell(g * 40 + i) + g as f64).collect::<Vec<_>>())).collect(),
    );
    vec![
        ("scatter", points),
        ("survival", ruled),
        ("histogram", call("histogram", &[list(&sample), Value::Missing, s("Scores"), s("score"), s("count")]).unwrap()),
        ("bar", call("bar", &[strs(&["control", "low dose", "high dose", "washout"]), list(&[12.0, 18.5, -7.2, 14.0]),
            list(&[10.0, 16.0, -9.0, 11.0]), list(&[14.0, 21.0, -5.0, 17.0]), s("Response"), s(""), s("change, %")]).unwrap()),
        ("box", call("box", &[groups, s("Expression"), s(""), s("log2 counts")]).unwrap()),
        ("heatmap", call("heatmap", &[Value::list(grid.clone()), strs(&tissue), strs(&sample_names), s("Relative expression"), strs(&[])]).unwrap()),
        ("volcano", call("volcano", &[list(&effect), list(&ps), strs(&names), Value::Num(0.001), Value::Num(1.0),
            s("Knockout against wild type"), s("log2 fold change"), s("-log10 p")]).unwrap()),
        ("manhattan", call("manhattan", &[strs(&chromosome), list(&place), list(&scan), strs(&tags), Value::Num(5e-8), s("Genome-wide scan")]).unwrap()),
    ]
}

#[test]
fn every_chart_draws_in_each_format() {
    let folder = std::env::var("PLOT_GALLERY").ok();
    for (name, plot) in gallery() {
        let picture = drawn(&plot, "svg");
        assert!(picture.starts_with("<svg") && picture.ends_with("</svg>\n"), "{name}");
        assert!(!picture.contains("NaN") && !picture.contains("inf"), "{name} has a coordinate that is not a number");
        assert!(picture.contains("prefers-color-scheme: dark"), "{name}");
        let words = drawn(&plot, "text");
        assert!(words.lines().count() > 3 && words.lines().all(|l| l.chars().count() < 100), "{name}");
        let page = drawn(&plot, "html");
        assert!(page.starts_with("<!doctype html>") && page.contains("<svg "), "{name}");
        assert!(page.contains("application/json") && !page.contains("<script src"), "{name}");
        if let Some(folder) = &folder {
            std::fs::write(format!("{folder}/{name}.html"), page).unwrap();
            std::fs::write(format!("{folder}/{name}.svg"), picture).unwrap();
            println!("{words}\n");
        }
    }
}

#[test]
fn a_large_scan_makes_a_small_file() {
    let plots = gallery();
    let (_, scan) = plots.iter().find(|(n, _)| *n == "manhattan").unwrap();
    assert!(drawn(scan, "svg").len() < 700_000);
}

#[test]
fn histogram_bins_hold_every_value() {
    let v: Vec<f64> = (0..500).map(bell).collect();
    let plot = call("histogram", &[list(&v), Value::Num(7.0), Value::str(""), Value::str(""), Value::str("")]).unwrap();
    let Mark::Bars(bars) = &chart(&plot).unwrap().layers[0].mark else { panic!("not bars") };
    assert_eq!(bars.len(), 7);
    assert_eq!(bars.iter().map(|b| b.2).sum::<f64>(), 500.0);
}

#[test]
fn ticks_are_round() {
    let names = |low, high| Axis::of(String::new(), [low, high]).ticks(5).into_iter().map(|t| t.1).collect::<Vec<_>>();
    assert_eq!(names(0.0, 1.0), ["0", "0.2", "0.4", "0.6", "0.8", "1.0"]);
    assert_eq!(names(0.0, 40_000.0), ["0", "10K", "20K", "30K", "40K"]);
    assert_eq!(names(-3.0, 3.0), ["-3", "-2", "-1", "0", "1", "2", "3"]);
    assert_eq!(names(5.0, 5.0), ["4.6", "4.8", "5.0", "5.2", "5.4"]);
}

#[test]
fn chromosomes_sort_as_a_karyotype() {
    let mut v = ["chrX", "chr10", "chr2", "chrM", "chrY", "chr1"];
    v.sort_by_key(|n| karyotype(n));
    assert_eq!(v, ["chr1", "chr2", "chr10", "chrX", "chrY", "chrM"]);
}

#[test]
fn markup_in_a_label_stays_text() {
    let plot = call("scatter", &[list(&[1.0]), list(&[1.0]), strs(&[]), Value::str("a <b> & \"c\""), Value::str(""), Value::str("")]).unwrap();
    assert!(drawn(&plot, "svg").contains("a &lt;b&gt; &amp; &quot;c&quot;"));
}

#[test]
fn what_cannot_be_drawn_is_an_error() {
    let s = Value::str;
    let blank = || [s(""), s(""), s("")];
    let with = |head: Vec<Value>| head.into_iter().chain(blank()).collect::<Vec<_>>();
    assert!(call("scatter", &with(vec![list(&[]), list(&[]), strs(&[])])).is_err());
    assert!(call("scatter", &with(vec![list(&[1.0]), list(&[f64::NAN]), strs(&[])])).is_err());
    let nine = strs(&["a", "b", "c", "d", "e", "f", "g", "h", "i"]);
    assert!(call("scatter", &with(vec![list(&[1.0; 9]), list(&[1.0; 9]), nine])).is_err());
    assert!(call("histogram", &with(vec![list(&[1.0]), Value::Num(0.0)])).is_err());
    assert!(call("bar", &with(vec![strs(&["a"]), list(&[1.0]), list(&[0.5]), list(&[])])).is_err());
}

#[test]
fn html_labels_cannot_close_the_data_script() {
    let label = "</script><script>alert(1)</script>";
    let s = Value::str;
    let plot = call("scatter", &[list(&[1.0]), list(&[2.0]), strs(&[label]), s(label), s(label), s(label)]).unwrap();
    let page = drawn(&plot, "html");
    assert!(!page.contains(label));
    assert!(page.contains(r"\u003c/script>"));
    assert!(page.contains("&lt;/script&gt;"));
}
