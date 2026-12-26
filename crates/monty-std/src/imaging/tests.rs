//! What other libraries answer is in `testdata/scipy.json`, which
//! `testdata/make.py` writes with scipy 1.18.0 and OpenCV 5.0.0. Shapes whose
//! answer is known from geometry cover the rest.

use super::morph::{self, Element, Shape};
use super::plane::{Bits, Marks, Plane};
use super::{draw, file, filter, measure, profile, threshold};
use monty_vm::native::Host;
use monty_vm::{Result, Value};
use serde_json::Value as Json;
use std::f64::consts::PI;
use std::sync::OnceLock;

struct Desk;

impl Host for Desk {
    fn call(&mut self, _: &Value, _: &[Value]) -> Result<Value> {
        Ok(Value::Nil)
    }
    fn random(&mut self) -> f64 {
        0.5
    }
    fn samples(&self) -> usize {
        1
    }
    fn print(&mut self, _: &str) {}
}

fn scipy() -> &'static Json {
    static HELD: OnceLock<Json> = OnceLock::new();
    HELD.get_or_init(|| serde_json::from_str(include_str!("testdata/scipy.json")).unwrap())
}

fn list(name: &str) -> Vec<f64> {
    scipy()[name].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect()
}

fn one(name: &str) -> f64 {
    scipy()[name].as_f64().unwrap()
}

fn small() -> Plane {
    Plane::new(13, 11, list("small")).unwrap()
}

fn wide() -> Plane {
    Plane::new(40, 30, list("wide")).unwrap()
}

fn half() -> Bits {
    threshold::above(&wide(), one("median_value"))
}

#[track_caller]
fn close(got: &[f64], want: &[f64], within: f64) {
    assert_eq!(got.len(), want.len());
    for (i, (a, b)) in got.iter().zip(want).enumerate() {
        assert!((a - b).abs() <= within * b.abs().max(1.0), "at {i}: {a} against {b}");
    }
}

#[track_caller]
fn set(got: &Bits, name: &str) {
    let got: Vec<f64> = got.data.iter().map(|b| f64::from(u8::from(*b))).collect();
    close(&got, &list(name), 0.0);
}

/// Numbers with no pattern to them, the same on every run.
fn noise(width: usize, height: usize, most: u64) -> Plane {
    let mut state = 88172645463325252u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 20) % most
    };
    Plane::new(width, height, (0..width * height).map(|_| next() as f64).collect()).unwrap()
}

fn dark(width: usize, height: usize) -> Plane {
    Plane::new(width, height, vec![0.0; width * height]).unwrap()
}

fn lit(p: &Plane) -> Bits {
    threshold::above(p, 0.0)
}

#[test]
fn filters_match_scipy_ndimage() {
    let g = small();
    close(&filter::gaussian(&g, 1.3).data, &list("gaussian"), 1e-12);
    close(&filter::gaussian(&g, 6.0).data, &list("gaussian_wide"), 1e-12);
    close(&filter::laplacian(&g, 1.1).data, &list("laplacian"), 1e-9);
    close(&filter::gradient(&g, 0.9).data, &list("gradient_sigma"), 1e-10);
    close(&filter::gradient(&g, 0.0).data, &list("sobel"), 1e-10);
    close(&filter::mean(&g, 2).data, &list("mean"), 1e-12);
    close(&filter::median(&g, 2).data, &list("median"), 0.0);
    close(&filter::median(&g, 4).data, &list("median_wide"), 0.0);
    close(&filter::opening(&g, 2.5).data, &list("disc_opening"), 0.0);
}

/// Blocks and bands meet inside this image, where the small one has no seams.
#[test]
fn large_images_have_no_seams() {
    let p = noise(301, 143, 5000);
    let mirror = super::plane::mirrored;
    for r in [1usize, 3, 7] {
        let got = filter::median(&p, r);
        for (x, y) in [(0, 0), (300, 142), (31, 31), (32, 64), (255, 128), (256, 63), (150, 71)] {
            let span = -(r as isize)..=r as isize;
            let mut seen: Vec<f64> = span
                .clone()
                .flat_map(|dy| span.clone().map(move |dx| (dx, dy)))
                .map(|(dx, dy)| p.row(mirror(y as isize + dy, 143))[mirror(x as isize + dx, 301)])
                .collect();
            seen.sort_by(f64::total_cmp);
            assert_eq!(got.row(y)[x], seen[seen.len() / 2], "radius {r} at {x},{y}");
        }
    }
    for r in [1.0, 4.3, 12.0] {
        let got = filter::extreme(&p, r, false);
        for y in 0..143usize {
            for x in (0..301usize).step_by(if y % 16 == 0 { 1 } else { 37 }) {
                let near = |a: usize, b: usize| a.abs_diff(b).pow(2) as f64;
                let reach = r as usize;
                let rows = y.saturating_sub(reach)..(y + reach + 1).min(143);
                let least = rows
                    .flat_map(|j| (x.saturating_sub(reach)..(x + reach + 1).min(301)).map(move |i| (i, j)))
                    .filter(|(i, j)| near(*i, x) + near(*j, y) <= r * r)
                    .map(|(i, j)| p.row(j)[i])
                    .fold(f64::INFINITY, f64::min);
                assert_eq!(got.row(y)[x], least, "radius {r} at {x},{y}");
            }
        }
    }
    let flat = filter::gaussian(&Plane::new(1500, 70, vec![7.0; 105_000]).unwrap(), 3.0);
    assert!(flat.data.iter().all(|v| (v - 7.0).abs() < 1e-12));
}

/// A blurred spot of radius r answers most strongly where sigma is
/// r / sqrt(2), as Lindeberg 1998 shows.
#[test]
fn the_laplacian_finds_the_size_of_a_spot() {
    let p = draw::ellipse(&dark(121, 121), (60.0, 60.0), (12.0, 12.0), 0.0, 100.0);
    let answer = |s: f64| -filter::laplacian(&p, s).row(60)[60] * s * s;
    let best = (40..140).map(|s| f64::from(s) / 10.0).max_by(|a, b| answer(*a).total_cmp(&answer(*b))).unwrap();
    assert!((best - 12.0 / 2f64.sqrt()).abs() < 0.2, "{best}");
}

#[test]
fn a_ramp_has_the_slope_it_climbs_at() {
    let ramp = Plane::new(30, 20, (0..600).map(|i| (3 * (i % 30) + 4 * (i / 30)) as f64).collect()).unwrap();
    for sigma in [0.0, 1.0] {
        assert!((filter::gradient(&ramp, sigma).row(10)[15] - 5.0).abs() < 1e-3);
    }
}

#[test]
fn thresholds_match_opencv_and_the_least_cross_entropy() {
    let eight = Plane::new(40, 30, list("eight")).unwrap();
    assert_eq!(threshold::otsu(&eight).unwrap(), one("otsu8"));
    // The file has the best threshold found by trying every one. The two part
    // the pixels alike or nearly so.
    let (p, best) = (wide(), one("li"));
    let share = |t: f64| threshold::above(&p, t).count() as f64 / 1200.0;
    assert!((share(threshold::li(&p).unwrap()) - share(best)).abs() < 0.01);
    assert!(threshold::otsu(&dark(4, 4)).is_err());
    assert!(threshold::li(&dark(4, 4)).is_err());
}

#[test]
fn otsu_does_not_depend_on_scale() {
    let p = wide();
    let cut = threshold::above(&p, threshold::otsu(&p).unwrap()).count();
    let q = p.map(|v| v / 7.3 - 11.0).unwrap();
    let again = threshold::above(&q, threshold::otsu(&q).unwrap()).count();
    assert!(cut.abs_diff(again) <= 1, "{cut} and {again}");
}

#[test]
fn a_local_threshold_follows_uneven_light() {
    let mut p = dark(200, 50);
    for y in 0..50 {
        for x in 0..200 {
            let spot = x % 20 >= 8 && x % 20 < 12 && (20..24).contains(&y);
            p.data[y * 200 + x] = 5.0 * x as f64 + if spot { 100.0 } else { 0.0 };
        }
    }
    let found = |b: &Bits| morph::label(b, true).most;
    assert_eq!(found(&threshold::above_local(&p, 9, 40.0, 0.0)), 10);
    assert_ne!(found(&threshold::above(&p, threshold::otsu(&p).unwrap())), 10);
}

#[test]
fn shapes_match_scipy_ndimage() {
    let m = half();
    let distance: Vec<f64> = morph::squared_distance(&m, false).into_iter().map(f64::sqrt).collect();
    close(&distance, &list("distance"), 1e-14);
    set(&morph::erode(&m, 2.5, Shape::Disc), "erode_disc");
    set(&morph::dilate(&m, 2.0, Shape::Square), "dilate_square");
    set(&morph::erode(&m, 2.0, Shape::Diamond), "erode_diamond");
    set(&morph::fill_holes(&m, f64::MAX), "fill_holes");
    let element = Element::new(&[vec![1.0, 1.0, 0.0], vec![0.0, 1.0, 0.0], vec![0.0; 3]]).unwrap();
    set(&element.dilate(&m), "dilate_element");
    set(&element.erode(&m), "erode_element");
    assert!(Element::new(&[vec![1.0, 1.0]]).is_err());
}

#[test]
fn distances_are_exact_on_a_sparse_image() {
    let b = threshold::above(&noise(97, 61, 400), 398.0);
    let on: Vec<(i64, i64)> =
        (0..97 * 61).filter(|i| b.data[*i as usize]).map(|i| (i % 97, i / 97)).collect();
    assert!(on.len() > 3);
    for (i, d) in morph::squared_distance(&b, true).into_iter().enumerate() {
        let (x, y) = (i as i64 % 97, i as i64 / 97);
        let least = on.iter().map(|(a, b)| (a - x).pow(2) + (b - y).pow(2)).min().unwrap();
        assert_eq!(d, least as f64, "at {x},{y}");
    }
}

#[test]
fn labels_and_sums_match_scipy_ndimage() {
    let marks = morph::label(&half(), true);
    close(&marks.data.iter().map(|m| f64::from(*m)).collect::<Vec<_>>(), &list("labels"), 0.0);
    assert_eq!(morph::label(&half(), false).most as f64, one("count4"));
    let found = measure::objects(&marks, Some(&wide())).unwrap();
    let part = |f: fn(&measure::Found) -> f64| found.iter().map(f).collect::<Vec<_>>();
    close(&part(|o| o.area), &list("areas"), 0.0);
    close(&part(|o| o.total), &list("totals"), 0.0);
    close(&part(|o| o.greatest), &list("maxima"), 0.0);
    let centres = scipy()["centres"].as_array().unwrap();
    close(&part(|o| o.x), &centres.iter().map(|c| c[0].as_f64().unwrap()).collect::<Vec<_>>(), 1e-13);
    close(&part(|o| o.y), &centres.iter().map(|c| c[1].as_f64().unwrap()).collect::<Vec<_>>(), 1e-13);
}

#[test]
fn a_sweep_counts_what_labelling_counts() {
    let p = wide();
    let counts = |least| threshold::sweep(&p, &list("sweep_at"), least);
    close(&counts(1).iter().map(|c| c.0 as f64).collect::<Vec<_>>(), &list("sweep"), 0.0);
    let noisy = noise(80, 60, 300);
    for least in [1, 2, 5, 30] {
        for (limit, (count, area)) in [40.0, 180.0, 180.0, 290.0].iter().zip(threshold::sweep(&noisy, &[40.0, 180.0, 180.0, 290.0], least)) {
            let bits = threshold::above(&noisy, *limit);
            let marks = morph::label(&bits, true);
            let large = measure::objects(&marks, None).unwrap().iter().filter(|o| o.area >= least as f64).count();
            assert_eq!((count, area), (large, bits.count()), "above {limit}, at least {least}");
        }
    }
}

fn only(p: &Plane) -> measure::Found {
    let mut found = measure::objects(&morph::label(&lit(p), true), None).unwrap();
    assert_eq!(found.len(), 1);
    found.remove(0)
}

/// Against the circle and the ellipse themselves, with Ramanujan's perimeter
/// for the ellipse.
#[test]
fn round_shapes_measure_as_geometry_says() {
    let o = only(&draw::ellipse(&dark(201, 201), (100.3, 99.6), (60.0, 60.0), 0.0, 1.0));
    assert!((o.area / (PI * 3600.0) - 1.0).abs() < 2e-3, "{}", o.area);
    assert!((o.perimeter / (2.0 * PI * 60.0) - 1.0).abs() < 1e-2, "{}", o.perimeter);
    assert!((o.circularity - 1.0).abs() < 0.02, "{}", o.circularity);
    // Pixels leave the axes 1 part in 1000 apart, and that alone is 0.045.
    assert!(o.eccentricity < 0.06, "{}", o.eccentricity);
    assert!((o.x - 100.3).abs() < 0.05 && (o.y - 99.6).abs() < 0.05);
    for turn in [0.0, 30.0, 75.0, -50.0] {
        let o = only(&draw::ellipse(&dark(201, 201), (100.0, 100.0), (80.0, 40.0), turn, 1.0));
        let h = (40.0f64 / 120.0).powi(2);
        let around = PI * 120.0 * (1.0 + 3.0 * h / (10.0 + (4.0 - 3.0 * h).sqrt()));
        assert!((o.perimeter / around - 1.0).abs() < 0.02, "{} of {around} at {turn}", o.perimeter);
        assert!((o.orientation - turn).abs() < 0.3, "{} at {turn}", o.orientation);
        assert!((o.major - 160.0).abs() < 0.5 && (o.minor - 80.0).abs() < 0.5);
        assert!((o.eccentricity - 0.75f64.sqrt()).abs() < 0.005);
    }
}

/// A square of side n has a Crofton perimeter over 4 directions of
/// pi / 8 * (4 + 4 sqrt(2)) n, less a corner, and a second moment of n^2 / 12.
#[test]
fn a_square_shows_the_bias_of_four_directions() {
    let n = 100;
    let mut p = dark(140, 140);
    (0..n * n).for_each(|i| p.data[(20 + i / n) * 140 + 20 + i % n] = 1.0);
    let o = only(&p);
    let want = PI / 8.0 * (4.0 + 4.0 * 2f64.sqrt()) * 100.0 - PI / 8.0 * 4.0 / 2f64.sqrt();
    assert!((o.perimeter - want).abs() < 1e-9, "{} and {want}", o.perimeter);
    assert!((o.major - 4.0 * (10_000.0f64 / 12.0).sqrt()).abs() < 1e-9);
    assert_eq!((o.left, o.top, o.right, o.bottom, o.edge), (20, 20, 120, 120, false));
}

#[test]
fn an_object_at_the_edge_says_so() {
    let marks = morph::label(&lit(&draw::ellipse(&dark(40, 40), (0.0, 20.0), (5.0, 5.0), 0.0, 1.0)), true);
    assert!(measure::objects(&marks, None).unwrap()[0].edge);
}

#[test]
fn touching_discs_come_apart_at_the_neck() {
    let one = draw::ellipse(&dark(120, 80), (40.0, 40.0), (20.0, 20.0), 0.0, 1.0);
    let two = draw::ellipse(&one, (74.0, 40.0), (20.0, 20.0), 0.0, 1.0);
    assert_eq!(morph::label(&lit(&two), true).most, 1);
    let marks = morph::split(&lit(&two), 0.75);
    let found = measure::objects(&marks, None).unwrap();
    assert_eq!(found.len(), 2);
    assert!((found[0].area - found[1].area).abs() < 45.0, "{} and {}", found[0].area, found[1].area);
    // The neck stands half way, at x = 57.
    assert!(found[0].right.abs_diff(58) <= 1 && found[1].left.abs_diff(57) <= 1);
    // The half width at the neck is sqrt(20^2 - 17^2) = 10.5, so the peaks
    // stand 9.5 above it.
    assert_eq!(morph::split(&lit(&two), 9.0).most, 2);
    assert_eq!(morph::split(&lit(&two), 10.5).most, 1);
    assert_eq!(morph::split(&lit(&one), 0.75).most, 1);
}

#[test]
fn a_watershed_floods_from_its_seeds() {
    let valley = Plane::new(9, 3, [0.0, 1.0, 2.0, 3.0, 9.0, 3.0, 2.0, 1.0, 0.0].repeat(3)).unwrap();
    let mut seeds = Marks { width: 9, height: 3, data: vec![0; 27], most: 2 };
    (seeds.data[9], seeds.data[17]) = (1, 2);
    let out = morph::watershed(&valley, &seeds, None).unwrap();
    assert_eq!(out.data[9..13], [1, 1, 1, 1]);
    assert_eq!(out.data[14..18], [2, 2, 2, 2]);
    assert!(out.data.iter().all(|m| *m > 0));
    let gap = threshold::below(&valley, 5.0);
    assert_eq!(morph::watershed(&valley, &seeds, Some(&gap)).unwrap().data[13], 0);
}

#[test]
fn a_profile_matches_map_coordinates() {
    let (at, got) = profile::line(&wide(), (2.5, 3.0), (30.25, 20.5), 1).unwrap();
    close(&got, &list("profile"), 1e-12);
    assert!((at[at.len() - 1] - 27.75f64.hypot(17.5)).abs() < 1e-12);
    assert!(profile::line(&wide(), (0.0, 0.0), (40.0, 0.0), 1).is_err());
}

#[test]
fn peaks_match_scipy_signal() {
    let wave = list("wave");
    let found = profile::peaks(&wave, 3.0, f64::NEG_INFINITY, 4);
    let part = |f: fn(&profile::Peak) -> f64| found.iter().map(f).collect::<Vec<_>>();
    close(&part(|p| p.at as f64), &list("peaks"), 0.0);
    close(&part(|p| p.prominence), &list("prominences"), 1e-12);
    close(&part(|p| p.left), &list("peak_left"), 1e-12);
    close(&part(|p| p.right), &list("peak_right"), 1e-12);
    let flat = profile::peaks(&[0.0, 1.0, 1.0, 1.0, 0.0, 2.0, 2.0, 1.0, 5.0, 0.0], 0.0, f64::NEG_INFINITY, 1);
    close(&flat.iter().map(|p| p.at as f64).collect::<Vec<_>>(), &list("flat_peaks"), 0.0);
    close(&flat.iter().map(|p| p.prominence).collect::<Vec<_>>(), &list("flat_prominences"), 0.0);
}

/// The area under a Gaussian is height * sigma * sqrt(2 pi).
#[test]
fn a_band_holds_the_area_of_its_gaussian() {
    let bell = |x: f64, at: f64, h: f64, s: f64| h * (-0.5 * ((x - at) / s).powi(2)).exp();
    let v: Vec<f64> =
        (0..200).map(|i| f64::from(i)).map(|x| 20.0 + 0.1 * x + bell(x, 60.3, 100.0, 5.0) + bell(x, 130.0, 40.0, 4.0)).collect();
    let found = profile::bands(&v, 5.0, 1);
    assert_eq!(found.len(), 2);
    for (b, (at, h, s)) in found.iter().zip([(60.3, 100.0, 5.0), (130.0, 40.0, 4.0)]) {
        assert!((b.at - at).abs() < 0.1 && (b.height - h).abs() < 1.0, "{} {}", b.at, b.height);
        assert!((b.amount / (h * s * (2.0 * PI).sqrt()) - 1.0).abs() < 0.01, "{}", b.amount);
        assert!((b.width / (s * 2.3548) - 1.0).abs() < 0.03, "{}", b.width);
    }
}

#[test]
fn channels_compare_as_scipy_stats_and_manders_say() {
    let (a, b) = (wide(), Plane::new(40, 30, list("other")).unwrap());
    assert!((measure::pearson(&a, &b, None).unwrap() - one("pearson")).abs() < 1e-12);
    assert!((measure::pearson(&a, &b, Some(&half())).unwrap() - one("pearson_masked")).abs() < 1e-12);
    // Three quarters of the first channel's light and all of the second's.
    let a = Plane::new(4, 1, vec![1.0, 1.0, 1.0, 1.0]).unwrap();
    let b = Plane::new(4, 1, vec![5.0, 2.0, 3.0, 0.0]).unwrap();
    assert_eq!(measure::manders(&a, &b, (0.0, 0.0), None).unwrap(), (0.75, 1.0));
    assert!(measure::pearson(&a, &b, None).is_err());
}

fn read(name: &str, page: usize, channel: Option<usize>) -> Result<Plane> {
    let path = Value::str(testdata(name));
    let mut r = file::Reader::open(&mut Desk, &path)?;
    r.seek(name, page)?;
    r.read(name, channel)
}

fn testdata(name: &str) -> String {
    format!("{}/src/imaging/testdata/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// Files from Pillow, whose values are x * 9000 + y * 100, and two written by
/// hand from the TIFF 6.0 specification.
#[test]
fn files_keep_the_values_other_software_wrote() {
    let ramp: Vec<f64> = (0..35).map(|i| (i % 7 * 9000 + i / 7 * 100) as f64).collect();
    let scaled = |f: &dyn Fn(f64) -> f64| ramp.iter().map(|v| f(*v)).collect::<Vec<_>>();
    assert_eq!(read("ramp16.png", 0, None).unwrap().data, ramp);
    assert_eq!(read("ramp8.png", 0, None).unwrap().data, scaled(&|v| (v / 256.0).floor()));
    for page in 0..3 {
        let want = scaled(&|v| (v / (page + 1) as f64).floor());
        assert_eq!(read("stack16.tif", page, None).unwrap().data, want);
    }
    assert!(read("stack16.tif", 3, None).unwrap_err().message.contains("3 pages"));
    assert_eq!(read("float32.tif", 0, None).unwrap().data, scaled(&|v| f64::from(v as f32 / 7.0)));
    assert_eq!(read("colour.tif", 0, Some(1)).unwrap().data, scaled(&|v| (v / 512.0).floor()));
    assert!(read("colour.tif", 0, None).is_err());
    assert!(read("colour.tif", 0, Some(3)).is_err());
    assert_eq!(read("white_is_zero.tif", 0, None).unwrap().data, scaled(&|v| 65535.0 - v));
    assert_eq!(read("planar.tif", 0, Some(0)).unwrap().data, ramp);
    assert_eq!(read("planar.tif", 0, Some(1)).unwrap().data, scaled(&|v| (v / 2.0).floor()));
    assert!(read("make.py", 0, None).unwrap_err().message.contains("not a PNG or a TIFF"));
}

#[test]
fn what_is_saved_reads_back_the_same() {
    let dir = std::env::temp_dir().join(format!("monty-imaging-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pages = [noise(37, 20, 200), noise(37, 20, 60_000), noise(37, 20, 100).map(|v| v / 8.0 - 3.0).unwrap(), noise(37, 20, 100).map(|v| v / 3.0).unwrap()];
    let open = |path: &str| {
        let mut r = file::Reader::open(&mut Desk, &Value::str(path)).unwrap();
        (r.about(path).unwrap().bits, r.pixel_size(path).unwrap(), r.read(path, None).unwrap())
    };
    for (p, bits) in pages.iter().zip([8, 16, 32, 64]) {
        let path = dir.join("a.tif").display().to_string();
        file::save(&path, &[p], Some(0.065)).unwrap();
        let (got, size, back) = open(&path);
        assert_eq!((got, size.unwrap()), (bits, 0.065));
        assert_eq!(&back, p);
        let png = dir.join("a.png").display().to_string();
        assert_eq!(file::save(&png, &[p], None).is_ok(), bits <= 16);
        if bits <= 16 {
            assert_eq!((open(&png).0, &open(&png).2), (bits, p));
        }
    }
    let stack = dir.join("stack.tif").display().to_string();
    file::save(&stack, &[&pages[0], &pages[1]], None).unwrap();
    let mut r = file::Reader::open(&mut Desk, &Value::str(stack.as_str())).unwrap();
    assert_eq!(r.pages(&stack).unwrap(), 2);
    assert_eq!(r.read(&stack, None).unwrap(), pages[1]);
    assert!(file::save(&dir.join("a.jpg").display().to_string(), &[&pages[0]], None).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Every truncation of a good file, and every byte of one turned over, gives
/// an answer or an error.
#[test]
fn a_damaged_file_is_an_error_and_not_a_crash() {
    let dir = std::env::temp_dir().join(format!("monty-imaging-damage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("x").display().to_string();
    let attempt = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        let _ = (|| {
            let mut r = file::Reader::open(&mut Desk, &Value::str(path.as_str()))?;
            r.pixel_size(&path)?;
            r.read(&path, None)?;
            r.pages(&path)
        })();
    };
    for name in ["ramp16.png", "stack16.tif", "float32.tif", "planar.tif", "white_is_zero.tif", "colour.tif"] {
        let good = std::fs::read(testdata(name)).unwrap();
        (0..good.len()).for_each(|n| attempt(&good[..n]));
        for i in 0..good.len() {
            for flip in [0xff, 0x01, 0x80] {
                let mut bad = good.clone();
                bad[i] ^= flip;
                attempt(&bad);
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The mean and the variance of a Poisson count are both its mean.
#[test]
fn shot_noise_has_the_spread_of_a_count() {
    let mut state = 1u64;
    let mut random = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    for mean in [0.3, 4.0, 9.99, 10.0, 60.0, 5000.0] {
        let n = 200_000;
        let xs: Vec<f64> = (0..n).map(|_| draw::poisson(mean, &mut random)).collect();
        let got = xs.iter().sum::<f64>() / f64::from(n);
        let spread = xs.iter().map(|x| (x - got).powi(2)).sum::<f64>() / f64::from(n - 1);
        let error = (mean / f64::from(n)).sqrt();
        assert!((got - mean).abs() < 5.0 * error, "mean {got} for {mean}");
        assert!((spread / mean - 1.0).abs() < 0.03, "variance {spread} for {mean}");
    }
}

/// Seconds for each step on 20 megapixels:
///
///     cargo test --release -p monty-std imaging::tests::speed -- --ignored --nocapture
#[test]
#[ignore = "a measurement and not a check"]
fn speed() {
    let mut p = filter::gaussian(&noise(5472, 3648, 4096), 3.0);
    p.data.iter_mut().for_each(|v| *v = v.round());
    let time = |what: &str, f: &mut dyn FnMut()| {
        let start = std::time::Instant::now();
        f();
        println!("{what:24} {:.2} s", start.elapsed().as_secs_f64());
    };
    time("gaussian 2", &mut || drop(filter::gaussian(&p, 2.0)));
    time("gaussian 25", &mut || drop(filter::gaussian(&p, 25.0)));
    time("median 2", &mut || drop(filter::median(&p, 2)));
    time("median 25", &mut || drop(filter::median(&p, 25)));
    time("opening 50", &mut || drop(filter::opening(&p, 50.0)));
    time("otsu", &mut || drop(threshold::otsu(&p)));
    time("li", &mut || drop(threshold::li(&p)));
    let bits = threshold::above(&p, threshold::otsu(&p).unwrap());
    time("above_local 25", &mut || drop(threshold::above_local(&p, 25, 0.0, 0.5)));
    time("distance", &mut || drop(morph::squared_distance(&bits, false)));
    time("opening of a mask", &mut || drop(morph::erode(&bits, 3.0, Shape::Disc)));
    time("fill holes", &mut || drop(morph::fill_holes(&bits, f64::MAX)));
    time("label", &mut || drop(morph::label(&bits, true)));
    time("split", &mut || drop(morph::split(&bits, 0.75)));
    let marks = morph::split(&bits, 0.75);
    println!("{} objects", marks.most);
    time("measure", &mut || drop(measure::objects(&marks, Some(&p))));
    let seeds = morph::label(&morph::erode(&bits, 4.0, Shape::Disc), true);
    time("watershed", &mut || drop(morph::watershed(&p, &seeds, None)));
    time("sweep of 64", &mut || drop(threshold::sweep(&p, &(0..64).map(|i| 1900.0 + 4.0 * f64::from(i)).collect::<Vec<_>>(), 20)));
}
