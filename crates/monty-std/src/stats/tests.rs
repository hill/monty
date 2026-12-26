//! Every reference value here comes from scipy 1.18.1, statsmodels 0.15.0 or
//! lifelines, unless a test names a book or a paper.

use super::regression::*;
use super::{cluster, describe, dist, hypothesis, record, PACKAGE};
use monty_vm::native::Host;
use monty_vm::{Result, Value};

#[track_caller]
fn near(got: f64, want: f64, rel: f64) {
    assert!((got - want).abs() <= rel * want.abs().max(1e-300), "got {got:e}, want {want:e}");
}

#[track_caller]
fn all_near(got: &[f64], want: &[f64], rel: f64) {
    assert_eq!(got.len(), want.len());
    got.iter().zip(want).for_each(|(g, w)| near(*g, *w, rel));
}

const A: [f64; 8] = [5.1, 4.9, 6.2, 5.8, 6.0, 5.5, 7.1, 6.6];
const B: [f64; 7] = [4.1, 5.0, 4.4, 5.2, 3.9, 4.7, 5.3];

fn table<const N: usize>(rows: &[[f64; N]]) -> Vec<Vec<f64>> {
    rows.iter().map(|r| r.to_vec()).collect()
}

// ── distributions ──────────────────────────────────────────────────────

#[test]
fn continuous_tails_match_scipy() {
    near(dist::t(2.5, 7.0).0, 0.9795038907071235, 1e-13);
    near(dist::t(40.0, 5.0).1, 9.205981085886474e-08, 1e-12);
    near(dist::chi_squared(100.0, 3.0).1, 1.5541594313896026e-21, 1e-12);
    near(dist::f(12.3, 3.0, 17.0).1, 0.00015989210025940515, 1e-12);
    near(dist::beta(0.2, 2.5, 7.0).0, 0.36749651990402316, 1e-13);
    near(dist::gamma(3.0, 2.5, 1.0).0, 0.6937810815867218, 1e-13);
    // mpmath, 1 - Phi(37).
    near(dist::normal(37.0).1, 5.725571222524e-300, 1e-11);
}

#[test]
fn incomplete_functions_hold_for_large_shapes() {
    use crate::math::special::{beta_tails, gamma_tails};
    near(gamma_tails(1e5, 1e5 + 300.0).0, 0.8286363112512075, 1e-11);
    near(gamma_tails(50.0, 120.0).1, 1.600822679334496e-13, 1e-12);
    near(beta_tails(1e4, 2e4, 0.33, 0.67).0, 0.11020551912747781, 1e-11);
}

/// mpmath at 40 digits, since scipy itself drifts here. Its Poisson tail for
/// 332348475264 is a fiftieth of the true one.
#[test]
fn tails_of_huge_shapes_match_mpmath() {
    use crate::math::special::{beta_tails, gamma_tails};
    near(gamma_tails(6074083.44765623, 6062224.843557244).0, 7.373262043757919e-7, 1e-12);
    near(dist::poisson(332351536182.0, 332348475264.3344).1, 5.49609604431961e-8, 1e-12);
    near(dist::beta(0.6288256385674366, 233023492.0354763, 137518302.947111).0, 3.133769056509406e-2, 1e-10);
    near(beta_tails(1e12, 3.5, 1.0 - 5e-12, 5e-12).0, 0.18857346751132501, 1e-12);
    near(dist::beta(3e-9, 2.0, 1e9).0, 0.8008517274247114, 1e-12);
    near(dist::t(3.0, 1e6).1, 0.0013499312707108985, 1e-12);
    near(dist::t(1.5, 1e300).0, dist::normal(1.5).0, 1e-14);
    let urn = dist::Urn { population: 1e8, successes: 4e7, draws: 3e7 };
    near(urn.cdf(12005000.0).1, 0.01296107010945651, 1e-11);
}

#[test]
fn quantiles_match_scipy() {
    near(dist::t_quantile(0.975, 10.0), 2.228138851986274, 1e-13);
    near(dist::chi_squared_quantile(0.95, 4.0), 9.487729036781154, 1e-13);
    near(dist::f_quantile(0.99, 2.0, 9.0), 8.021517309932058, 1e-13);
    near(dist::beta_quantile(0.3, 0.5, 0.5), 0.20610737385376346, 1e-13);
    near(dist::gamma_quantile(0.1, 0.3, 1.0), 0.0003237246218234327, 1e-12);
    near(dist::normal_quantile(1e-300), -37.0470962993612, 1e-14);
    near(dist::normal_quantile(0.975), 1.959963984540054, 1e-15);
}

#[test]
fn densities_match_scipy() {
    near(dist::t_pdf(1.3, 4.0), 0.15538195452212658, 1e-13);
    near(dist::f_pdf(1.7, 3.0, 8.0), 0.19562967800274056, 1e-13);
    near(dist::beta_pdf(0.4, 2.0, 3.5), 1.7567852458396853, 1e-13);
    near(dist::gamma_pdf(2.0, 0.7, 2.0), 0.018618336057563353, 1e-13);
    near(dist::chi_squared_pdf(3.0, 5.0), 0.15418032980376928, 1e-13);
    near(dist::binomial_pmf(500.0, 1000.0, 0.5), 0.025225018178360797, 1e-12);
    // mpmath, since scipy loses the last four digits of this one.
    near(dist::poisson_pmf(1000.0, 1000.0), 0.0126146113487214997, 1e-14);
}

#[test]
fn a_density_is_the_slope_of_its_tail() {
    let slope = |f: &dyn Fn(f64) -> f64, x: f64| (f(x + 1e-5) - f(x - 1e-5)) / 2e-5;
    near(slope(&|x| dist::beta(x, 2.0, 3.0).0, 0.3), dist::beta_pdf(0.3, 2.0, 3.0), 1e-8);
    near(slope(&|x| dist::gamma(x, 0.4, 2.0).0, 0.3), dist::gamma_pdf(0.3, 0.4, 2.0), 1e-7);
    assert_eq!(dist::beta_pdf(0.0, 1.0, 3.0), 3.0);
    assert_eq!(dist::beta_pdf(1.0, 3.0, 1.0), 3.0);
}

#[test]
fn counts_match_scipy() {
    near(dist::binomial(7.0, 20.0, 0.3).0, 0.7722717974181608, 1e-13);
    near(dist::binomial(40.0, 50.0, 0.3).1, 4.0551448958679654e-14, 1e-12);
    near(dist::poisson(30.0, 8.5).1, 2.177232874031524e-09, 1e-12);
    near(dist::negative_binomial(12.0, 3.5, 0.25).0, 0.6815381335165359, 1e-13);
    near(dist::negative_binomial_pmf(4.0, 3.5, 0.25), 0.057993650436401395, 1e-13);
    let urn = dist::Urn { population: 100.0, successes: 20.0, draws: 25.0 };
    near(urn.cdf(9.0).1, 0.006284559785288751, 1e-12);
    near(urn.cdf(3.0).0, 0.19573066146981516, 1e-12);
    near(urn.pmf(5.0), 0.22600901582816033, 1e-12);
    let q = |p, tails: &dyn Fn(f64) -> dist::Tails| dist::count_quantile(p, 0.0, f64::INFINITY, tails);
    assert_eq!(q(0.9, &|k| dist::binomial(k, 20.0, 0.3)), 9.0);
    assert_eq!(q(0.5, &|k| dist::poisson(k, 8.5)), 8.0);
    assert_eq!(q(0.8, &|k| dist::negative_binomial(k, 3.5, 0.25)), 15.0);
    for k in 0..20 {
        let k = k as f64;
        assert_eq!(q(dist::poisson(k, 8.5).0, &|k| dist::poisson(k, 8.5)), k);
    }
}

#[test]
fn shifted_and_range_distributions_match_scipy() {
    near(dist::noncentral_chi_squared(20.0, 4.0, 10.0), 0.818311919517101, 1e-10);
    near(dist::noncentral_f(5.0, 3.0, 20.0, 8.0), 0.7178904877311163, 1e-10);
    near(dist::noncentral_chi_squared(3.002e6, 4.0, 3e6), 0.7178235890855973, 1e-9);
    near(dist::noncentral_f(3e4, 3.0, 200.0, 9e4), 0.4866569117323339, 1e-9);
    near(dist::noncentral_f(1.05e6, 3.0, 30.0, 3e6), 0.5401819842872723, 1e-9);
    near(dist::studentised_range_upper(3.5, 3.0, 10.0), 0.07710331083841038, 1e-8);
    near(dist::studentised_range_upper(12.0, 5.0, 4.0), 0.004988184690250641, 1e-8);
    near(dist::studentised_range_critical(0.05, 4.0, 20.0), 3.958293560945384, 1e-8);
}

// ── summaries ──────────────────────────────────────────────────────────

#[test]
fn summaries_match_scipy() {
    near(describe::skew(&A), 0.1962088805449098, 1e-12);
    near(describe::kurtosis(&A), -0.9615885416666679, 1e-12);
    near(describe::mad(&A), 0.55, 1e-12);
    near(describe::quantile_sorted(&describe::sorted(&A), 0.1), 5.04, 1e-14);
    near(describe::variance(&A), 0.5485714285714284, 1e-13);
}

#[test]
fn a_mean_survives_a_large_offset() {
    // NIST StRD, NumAcc4: mean 10000000.2, sd 0.1.
    let xs: Vec<f64> =
        std::iter::once(10000000.2).chain((0..1000).map(|i| if i % 2 == 0 { 10000000.1 } else { 10000000.3 })).collect();
    near(describe::mean(&xs), 10000000.2, 1e-16);
    near(describe::sd(&xs), 0.1, 1e-8);
}

#[test]
fn correlations_match_scipy() {
    let u = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let v = [2.0, 1.0, 4.0, 3.0, 7.0, 8.0, 6.0, 5.0];
    let w = [1.0, 2.0, 2.0, 3.0, 5.0, 5.0, 5.0, 8.0];
    let r = hypothesis::correlation_test(&u, &v, "pearson", 0.95).unwrap();
    all_near(&[r.effect.value, r.p, r.effect.low, r.effect.high],
        &[0.7380952380952379, 0.03655276105286091, 0.06964660429650706, 0.9491173173934558], 1e-11);
    let s = hypothesis::correlation_test(&u, &v, "spearman", 0.95).unwrap();
    all_near(&[s.effect.value, s.p], &[0.7380952380952381, 0.03655276105286082], 1e-11);
    let k = hypothesis::correlation_test(&u, &w, "kendall", 0.95).unwrap();
    all_near(&[k.effect.value, k.p], &[0.9258200997725515, 0.002060881202089704], 1e-11);
}

#[test]
fn kendall_agrees_with_counting_every_pair() {
    let xs: Vec<f64> = (0..60).map(|i| ((i * 37) % 11) as f64).collect();
    let ys: Vec<f64> = (0..60).map(|i| ((i * 53) % 13) as f64).collect();
    let mut score = 0.0;
    for i in 0..60 {
        for j in 0..i {
            let s = (xs[i] - xs[j]) * (ys[i] - ys[j]);
            score += if s > 0.0 { 1.0 } else if s < 0.0 { -1.0 } else { 0.0 };
        }
    }
    assert_eq!(describe::kendall(&xs, &ys).score, score);
}

// ── tests ──────────────────────────────────────────────────────────────

#[test]
fn t_tests_match_scipy() {
    let w = hypothesis::t_two_sample(&A, &B, false, 0.95).unwrap();
    all_near(&[w.statistic, w.p, w.df.unwrap(), w.effect.low, w.effect.high],
        &[3.732381926682449, 0.0026159013895009384, 12.674074333198705, 0.5215843659622792, 1.9641299197520083], 1e-11);
    let s = hypothesis::t_two_sample(&A, &B, true, 0.95).unwrap();
    all_near(&[s.statistic, s.p, s.effect.low, s.effect.high],
        &[3.6532848692248243, 0.002918962444295207, 0.5078940310264486, 1.977820254687839], 1e-11);
    let o = hypothesis::t_one_sample(&A, 5.0, 0.95).unwrap();
    all_near(&[o.statistic, o.p, o.effect.low + 5.0, o.effect.high + 5.0],
        &[3.4369317712168823, 0.010882377965254118, 5.280796021539873, 6.519203978460128], 1e-11);
    let p = hypothesis::t_paired(&A[..7], &B, 0.95).unwrap();
    all_near(&[p.statistic, p.p], &[3.8210941438642627, 0.008749531478398546], 1e-11);
}

/// The sleep data of Student (1908), from R's documentation of `t.test`.
#[test]
fn welch_matches_r_on_the_sleep_data() {
    let one = [0.7, -1.6, -0.2, -1.2, -0.1, 3.4, 3.7, 0.8, 0.0, 2.0];
    let two = [1.9, 0.8, 1.1, 0.1, -0.1, 4.4, 5.5, 1.6, 4.6, 3.4];
    let t = hypothesis::t_two_sample(&one, &two, false, 0.95).unwrap();
    near(t.statistic, -1.8608, 1e-4);
    near(t.df.unwrap(), 17.776, 1e-4);
    near(t.p, 0.07939, 1e-4);
    near(t.effect.low, -3.3654832, 1e-7);
    near(t.effect.high, 0.2054832, 1e-6);
}

#[test]
fn rank_tests_match_scipy() {
    let u = hypothesis::mann_whitney(&A, &B, 0.95).unwrap();
    all_near(&[u.statistic, u.p], &[51.0, 0.005905205905205905], 1e-12);
    let t = hypothesis::mann_whitney(&[1.0, 2.0, 2.0, 3.0, 4.0, 4.0, 5.0], &[3.0, 4.0, 5.0, 5.0, 6.0, 7.0], 0.95).unwrap();
    all_near(&[t.statistic, t.p], &[6.5, 0.04255495530639129], 1e-11);
    let w = hypothesis::wilcoxon(&A.map(|x| x - 5.05), 0.0, 0.95).unwrap();
    near(w.p, 0.0234375, 1e-13);
}

/// Hollander and Wolfe's depression data, with the interval R's `wilcox.test`
/// documentation computes from it.
#[test]
// One of the measurements happens to be 3.14.
#[allow(clippy::approx_constant)]
fn signed_rank_interval_matches_the_textbook() {
    let first = [1.83, 0.50, 1.62, 2.48, 1.68, 1.88, 1.55, 3.06, 1.30];
    let second = [0.878, 0.647, 0.598, 2.05, 1.06, 1.29, 1.06, 3.14, 1.29];
    let gaps: Vec<f64> = first.iter().zip(second).map(|(a, b)| a - b).collect();
    let w = hypothesis::wilcoxon(&gaps, 0.0, 0.95).unwrap();
    assert_eq!(w.statistic, 40.0);
    near(w.p, 0.0390625, 1e-13);
    near(w.effect.value, 0.46, 1e-12);
}

#[test]
fn shift_estimates_agree_with_writing_out_every_pair() {
    let test = hypothesis::mann_whitney(&A, &B, 0.95).unwrap();
    let gaps = describe::sorted(&A.iter().flat_map(|a| B.iter().map(move |b| a - b)).collect::<Vec<_>>());
    assert_eq!(test.effect.value, (gaps[27] + gaps[28]) / 2.0);
    // R's qwilcox(0.025, 8, 7) is 11.
    assert_eq!((test.effect.low, test.effect.high), (gaps[10], gaps[45]));
    let xs = [-3.0, 1.0, 2.5, 4.0, 7.0];
    let mut averages = Vec::new();
    for i in 0..5 {
        averages.extend((i..5).map(|j| (xs[i] + xs[j]) / 2.0));
    }
    let averages = describe::sorted(&averages);
    assert_eq!(hypothesis::wilcoxon(&xs, 0.0, 0.95).unwrap().effect.value, averages[7]);
}

#[test]
fn count_tests_match_scipy() {
    let c = hypothesis::chi_squared(&table(&[[12.0, 5.0, 7.0], [3.0, 9.0, 14.0]]), false, 0.95).unwrap();
    all_near(&[c.statistic, c.p, c.df.unwrap()], &[8.810286935286934, 0.012214353924559529, 2.0], 1e-12);
    assert!(c.effect.low < c.effect.value && c.effect.value < c.effect.high);
    let square = table(&[[12.0, 5.0], [3.0, 9.0]]);
    let y = hypothesis::chi_squared(&square, true, 0.95).unwrap();
    all_near(&[y.statistic, y.p], &[4.171457749766574, 0.041110414194307], 1e-12);
    let g = hypothesis::goodness_of_fit(&[16.0, 18.0, 16.0, 14.0, 12.0, 12.0], &[1.0; 6], 0.95).unwrap();
    all_near(&[g.statistic, g.p], &[2.0, 0.8491450360846096], 1e-12);
    let f = hypothesis::fisher(&square, 0.95).unwrap();
    all_near(&[f.p, f.effect.value, f.effect.low, f.effect.high],
        &[0.02532768703367614, 6.654383368205623, 1.0761184518012417, 55.70560237079637], 1e-9);
    // Fisher's tea taster, as in R's documentation of `fisher.test`.
    let tea = hypothesis::fisher(&table(&[[3.0, 1.0], [1.0, 3.0]]), 0.95).unwrap();
    all_near(&[tea.p, tea.effect.value, tea.effect.low, tea.effect.high],
        &[0.48571428571428565, 6.408319658199665, 0.21173559544657966, 626.2435305888141], 1e-9);
}

#[test]
fn proportions_match_scipy() {
    let b = hypothesis::proportion(7.0, 20.0, 0.5, 0.95).unwrap();
    all_near(&[b.p, b.effect.low, b.effect.high], &[0.26317596435546875, 0.15390920478454118, 0.592188534532828], 1e-11);
    let c = hypothesis::proportion(235.0, 1000.0, 1.0 / 6.0, 0.95).unwrap();
    all_near(&[c.p, c.effect.low, c.effect.high], &[3.075350181049238e-08, 0.20903235804462164, 0.2625376654313542], 1e-9);
    assert_eq!(hypothesis::proportion(0.0, 10.0, 0.0, 0.95).unwrap().p, 1.0);
}

#[test]
fn shapiro_matches_scipy() {
    let squares: Vec<f64> = (1..=30).map(|i| (i * i) as f64).collect();
    let cases: [(&[f64], f64, f64); 5] = [
        (&A, 0.9795603949676107, 0.9606960725778907),
        // The men's weights of Shapiro and Wilk (1965), where W is 0.79.
        (&[148.0, 154.0, 158.0, 160.0, 161.0, 162.0, 166.0, 170.0, 182.0, 195.0, 236.0], 0.788814694835387, 0.006703814056502899),
        (&squares, 0.9014205348191022, 0.009099787471390024),
        (&[1.0, 2.0, 4.0], 0.9642857142857144, 0.6368868450289701),
        (&[1.0, 2.0, 4.0, 9.0, 9.5], 0.8659202965343346, 0.2502940789356033),
    ];
    for (xs, w, p) in cases {
        let t = hypothesis::shapiro(xs, 0.95).unwrap();
        near(t.statistic, w, 1e-7);
        near(t.p, p, 1e-6);
    }
}

#[test]
fn kolmogorov_smirnov_matches_scipy() {
    let at: Vec<f64> = describe::sorted(&A).iter().map(|x| dist::normal(x - 5.5).0).collect();
    let one = hypothesis::ks_one_sample(&at, 0.95).unwrap();
    all_near(&[one.statistic, one.p], &[0.27425311775007366, 0.5005285081226358], 1e-10);
    let two = hypothesis::ks_two_sample(&A, &B, 0.95).unwrap();
    all_near(&[two.statistic, two.p], &[0.75, 0.013053613053613054], 1e-11);
    let many: Vec<f64> = (0..300).map(|i| (0.001 + i as f64 * 0.998 / 299.0_f64).powf(1.2)).collect();
    let limit = hypothesis::ks_one_sample(&many, 0.95).unwrap();
    all_near(&[limit.statistic, limit.p], &[0.06877889242108276, 0.11702415515735398], 1e-9);
}

#[test]
fn group_comparisons_match_scipy() {
    let g = table(&[[24.5, 23.5, 26.4, 27.1, 29.9], [28.4, 34.2, 29.5, 32.2, 30.1], [26.1, 28.3, 24.3, 26.2, 27.8]]);
    let names = ["a", "b", "c"].map(String::from);
    let found = hypothesis::anova(&names, &g, 0.95).unwrap();
    all_near(&[found.f, found.p], &[7.137827822120871, 0.00907331746856305], 1e-11);
    let ab = &found.pairs[0];
    all_near(&[ab.effect.value, ab.p, ab.effect.low, ab.effect.high],
        &[-4.600000000000001, 0.014448326736404171, -8.249159003581331, -0.9508409964186719], 1e-7);
    all_near(&[found.pairs[1].p, found.pairs[2].p], &[0.9803107240941081, 0.020331136739718314], 1e-7);
    let k = hypothesis::kruskal(&g, 0.95).unwrap();
    all_near(&[k.statistic, k.p], &[7.939999999999998, 0.018873433135151513], 1e-11);
}

#[test]
fn adjusted_p_values_match_statsmodels() {
    let ps = [0.01, 0.02, 0.03, 0.04, 0.005];
    all_near(&hypothesis::holm(&ps), &[0.04, 0.06, 0.06, 0.06, 0.025], 1e-12);
    all_near(&hypothesis::benjamini_hochberg(&ps), &[0.025, 0.1 / 3.0, 0.0375, 0.04, 0.025], 1e-12);
}

// ── models ─────────────────────────────────────────────────────────────

fn design(columns: &[(&str, &[f64])], intercept: bool) -> Design {
    let n = columns[0].1.len();
    Design::new(columns.iter().map(|(n, c)| (n.to_string(), c.to_vec())).collect(), n, intercept).unwrap()
}

fn estimates(ts: &[Term]) -> Vec<f64> {
    ts.iter().map(|t| t.estimate).collect()
}

fn errors(ts: &[Term]) -> Vec<f64> {
    ts.iter().map(|t| t.se).collect()
}

#[test]
fn least_squares_matches_statsmodels() {
    let y = [2.1, 3.9, 6.2, 7.8, 10.1, 12.2, 13.8, 16.1];
    let x = design(
        &[("x1", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]), ("x2", &[1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0])],
        true,
    );
    let m = ols(&y, &x, 0, 0.95).unwrap();
    all_near(&estimates(&m.terms), &[-0.025, 2.0, 0.1], 1e-10);
    all_near(&errors(&m.terms), &[0.16666917668792602, 0.02904089347757566, 0.13308209261013984], 1e-10);
    near(m.terms[1].p, 1.2224276537928965e-08, 1e-9);
    near(m.terms[1].high, 2.074651993264103, 1e-10);
    all_near(&[m.r_squared, m.adjusted, m.f.unwrap().0, m.f.unwrap().1, m.log_likelihood, m.sigma],
        &[0.9989570606990673, 0.9985398849786943, 2394.571428571444, 3.512752754956653e-08, 3.9381351213164795, 0.18708286933869647], 1e-9);
    near(m.aic, 0.12372975736704106, 1e-8);
}

/// statsmodels' `get_robustcov_results('HAC', maxlags=2, use_correction=True,
/// use_t=True)`, on the data above.
#[test]
fn related_errors_match_statsmodels() {
    let y = [2.1, 3.9, 6.2, 7.8, 10.1, 12.2, 13.8, 16.1];
    let x = design(
        &[("x1", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]), ("x2", &[1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0])],
        true,
    );
    let m = ols(&y, &x, 2, 0.95).unwrap();
    all_near(&estimates(&m.terms), &[-0.025, 2.0, 0.1], 1e-10);
    all_near(&errors(&m.terms), &[0.12017709932031191, 0.015366366642335845, 0.14499271267078492], 1e-10);
    all_near(&[m.f.unwrap().0, m.f.unwrap().1, m.autocorrelation], &[14104.197918197859, 4.1810619802907075e-10, -0.6178571428571483], 1e-9);
    assert!(ols(&y, &x, 8, 0.95).is_err_and(|e| e.message.contains("8 lags")));
}

/// NIST StRD, the Longley data, whose predictors are nearly collinear.
#[test]
fn least_squares_holds_the_longley_digits() {
    let y = [60323.0, 61122.0, 60171.0, 61187.0, 63221.0, 63639.0, 64989.0, 63761.0, 66019.0, 67857.0, 68169.0, 66513.0,
        68655.0, 69564.0, 69331.0, 70551.0];
    let x = design(&[
        ("deflator", &[83.0, 88.5, 88.2, 89.5, 96.2, 98.1, 99.0, 100.0, 101.2, 104.6, 108.4, 110.8, 112.6, 114.2, 115.7, 116.9]),
        ("gnp", &[234289.0, 259426.0, 258054.0, 284599.0, 328975.0, 346999.0, 365385.0, 363112.0, 397469.0, 419180.0,
            442769.0, 444546.0, 482704.0, 502601.0, 518173.0, 554894.0]),
        ("unemployed", &[2356.0, 2325.0, 3682.0, 3351.0, 2099.0, 1932.0, 1870.0, 3578.0, 2904.0, 2822.0, 2936.0, 4681.0,
            3813.0, 3931.0, 4806.0, 4007.0]),
        ("armed", &[1590.0, 1456.0, 1616.0, 1650.0, 3099.0, 3594.0, 3547.0, 3350.0, 3048.0, 2857.0, 2798.0, 2637.0, 2552.0,
            2514.0, 2572.0, 2827.0]),
        ("population", &[107608.0, 108632.0, 109773.0, 110929.0, 112075.0, 113270.0, 115094.0, 116219.0, 117388.0, 118734.0,
            120445.0, 121950.0, 123366.0, 125368.0, 127852.0, 130081.0]),
        ("year", &[1947.0, 1948.0, 1949.0, 1950.0, 1951.0, 1952.0, 1953.0, 1954.0, 1955.0, 1956.0, 1957.0, 1958.0, 1959.0,
            1960.0, 1961.0, 1962.0]),
    ], true);
    let m = ols(&y, &x, 0, 0.95).unwrap();
    all_near(&estimates(&m.terms),
        &[-3482258.63459582, 15.0618722713733, -0.358191792925910e-1, -2.02022980381683, -1.03322686717359,
          -0.511041056535807e-1, 1829.15146461355], 1e-7);
    all_near(&errors(&m.terms),
        &[890420.383607373, 84.9149257747669, 0.334910077722432e-1, 0.488399681651699, 0.214274163161675, 0.226073200069370,
          455.478499142212], 1e-7);
}

#[test]
fn logistic_matches_statsmodels() {
    // Hours of study against passing, from Wikipedia's article on the model.
    let hours = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 1.75, 2.0, 2.25, 2.5, 2.75, 3.0, 3.25, 3.5, 4.0, 4.25, 4.5, 4.75, 5.0, 5.5];
    let pass = [0., 0., 0., 0., 0., 0., 1., 0., 1., 0., 1., 0., 1., 0., 1., 1., 1., 1., 1., 1.];
    let m = glm(&pass, &design(&[("hours", &hours)], true), &[0.0; 20], Family::Binomial, 0.95).unwrap();
    all_near(&estimates(&m.terms), &[-4.077713431087632, 1.5046454283733344], 1e-9);
    all_near(&errors(&m.terms), &[1.760994314084708, 0.6287208459139677], 1e-7);
    all_near(&[m.deviance, m.null_deviance, m.log_likelihood],
        &[16.05975692868935, 27.72588722239781, -8.029878464344675], 1e-10);
}

/// Dobson's randomised trial, the example in R's documentation of `glm`.
#[test]
fn poisson_matches_statsmodels() {
    let counts = [18.0, 17.0, 15.0, 20.0, 10.0, 20.0, 25.0, 13.0, 12.0];
    let is = |k: usize, by: fn(usize) -> usize| -> Vec<f64> { (0..9).map(|i| f64::from(by(i) == k)).collect() };
    let x = design(&[("o2", &is(1, |i| i % 3)), ("o3", &is(2, |i| i % 3)), ("t2", &is(1, |i| i / 3)), ("t3", &is(2, |i| i / 3))], true);
    let m = glm(&counts, &x, &[0.0; 9], Family::Poisson, 0.95).unwrap();
    all_near(&estimates(&m.terms)[..3], &[3.0445224377234275, -0.4542552722775973, -0.29298712468147536], 1e-9);
    assert!(m.terms[3].estimate.abs() < 1e-9 && m.terms[4].estimate.abs() < 1e-9);
    all_near(&errors(&m.terms), &[0.17089865185644187, 0.20217075919384575, 0.1927423451597931, 0.2, 0.2], 1e-8);
    all_near(&[m.deviance, m.log_likelihood], &[5.129141077001144, -23.380659200978833], 1e-10);
}

#[test]
fn negative_binomial_matches_statsmodels() {
    let y = [0.0, 3.0, 1.0, 8.0, 2.0, 14.0, 0.0, 5.0, 22.0, 7.0, 3.0, 1.0, 30.0, 12.0, 4.0, 2.0];
    let group: Vec<f64> = (0..16).map(|i| f64::from(i >= 8)).collect();
    let x = design(&[("group", &group)], true);
    let m = negative_binomial(&y, &x, &[0.0; 16], 0.95).unwrap();
    all_near(&estimates(&m.terms), &[1.4170660197866443, 0.8979415932059585], 1e-6);
    near(m.dispersion.unwrap(), 0.9934060603877194, 1e-5);
    all_near(&errors(&m.terms), &[0.3930378962027648, 0.5394443663736845], 1e-5);
    all_near(&[m.log_likelihood, m.deviance], &[-47.13877014109866, 18.003743597297944], 1e-5);
    let calm = [4.0, 5.0, 4.0, 5.0, 6.0, 5.0, 4.0, 5.0, 9.0, 8.0, 9.0, 10.0, 9.0, 8.0, 9.0, 10.0];
    assert_eq!(negative_binomial(&calm, &x, &[0.0; 16], 0.95).unwrap().dispersion, Some(0.0));
}

#[test]
fn models_without_an_answer_are_refused() {
    let line = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let twice = line.map(|x| 2.0 * x);
    let message = |r: Result<()>| r.unwrap_err().message;
    let y = [1.0, 3.0, 2.0, 5.0, 4.0, 6.0];
    let both = design(&[("a", &line), ("b", &twice)], true);
    assert!(message(ols(&y, &both, 0, 0.95).map(|_| ())).contains("'b'"));
    assert!(message(ols(&twice, &design(&[("a", &line)], true), 0, 0.95).map(|_| ())).contains("exactly"));
    let split = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let m = glm(&split, &design(&[("a", &line)], true), &[0.0; 6], Family::Binomial, 0.95);
    assert!(message(m.map(|_| ())).contains("separate"));
}

// ── survival ───────────────────────────────────────────────────────────

/// Remission times of leukaemia patients, Freireich and others (1963).
fn leukaemia() -> (Vec<f64>, Vec<bool>, Vec<bool>) {
    let treated = [6., 6., 6., 6., 7., 9., 10., 10., 11., 13., 16., 17., 19., 20., 22., 23., 25., 32., 32., 34., 35.];
    let ended = [1, 1, 1, 0, 1, 0, 1, 0, 0, 1, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0];
    let control = [1., 1., 2., 2., 3., 4., 4., 5., 5., 8., 8., 8., 8., 11., 11., 12., 12., 15., 17., 22., 23.];
    (
        treated.iter().chain(&control).copied().collect(),
        ended.iter().map(|e| *e == 1).chain([true; 21]).collect(),
        (0..42).map(|i| i < 21).collect(),
    )
}

#[test]
fn cox_matches_statsmodels() {
    let (time, event, treated) = leukaemia();
    let g: Vec<f64> = treated.iter().map(|&t| f64::from(t)).collect();
    let z: Vec<f64> = (0..42).map(|i| ((i * 7) % 11) as f64 / 3.0).collect();
    // The concordance is from lifelines.
    let one = cox(&time, &event, &design(&[("treated", &g)], false), 0.95).unwrap();
    all_near(&[one.terms[0].estimate, one.terms[0].se, one.log_likelihood, one.concordance],
        &[-1.572125148829067, 0.41239671770945563, -85.00842457737163, 0.6900420757363254], 1e-10);
    let two = cox(&time, &event, &design(&[("treated", &g), ("z", &z)], false), 0.95).unwrap();
    all_near(&estimates(&two.terms), &[-1.596943308314562, 0.10395787624921772], 1e-10);
    all_near(&errors(&two.terms), &[0.41662863877685624, 0.17362549301899596], 1e-10);
    near(two.log_likelihood, -84.82918721244731, 1e-10);
}

#[test]
fn kaplan_meier_and_log_rank_match_lifelines() {
    let (time, event, treated) = leukaemia();
    let k = kaplan_meier(&time[..21], &event[..21], 0.95);
    all_near(&k.survival[..3], &[0.857142857142857, 0.8067226890756299, 0.8067226890756299], 1e-12);
    all_near(&[k.low[1], k.high[1]], &[0.5631465646222333, 0.9228090192028802], 1e-10);
    near(*k.survival.last().unwrap(), 0.44817927170868327, 1e-12);
    assert_eq!(k.median, Some(23.0));
    let r = log_rank(&time, &event, &treated, 0.95).unwrap();
    all_near(&[r.statistic, r.p], &[16.79294098921654, 4.1688091093345315e-05], 1e-11);
    assert!(r.effect.high < 1.0);
}

// ── clusters and components ────────────────────────────────────────────

const POINTS: [[f64; 2]; 8] =
    [[0.0, 0.0], [1.0, 0.2], [0.3, 1.1], [5.0, 5.0], [6.0, 5.5], [5.2, 6.4], [10.0, 0.0], [11.5, 0.4]];

#[test]
fn linkages_match_scipy() {
    let rows = table(&POINTS);
    let heights = |l| cluster::hierarchical(&rows, l).unwrap().iter().map(|m| m.height).collect::<Vec<_>>();
    all_near(&heights("single"), &[1.019803902718557, 1.118033988749895, 1.140175425099138, 1.2041594578792296,
        1.5524174696260025, 6.107372593840989, 6.800735254367722], 1e-12);
    all_near(&heights("complete"), &[1.019803902718557, 1.118033988749895, 1.140175425099138, 1.4142135623730956,
        1.5524174696260025, 8.246211251235321, 11.506954418958998], 1e-12);
    all_near(&heights("average"), &[1.019803902718557, 1.118033988749895, 1.140175425099138, 1.3091865101261626,
        1.5524174696260025, 7.22288174036007, 9.002551320733245], 1e-12);
    all_near(&heights("ward"), &[1.019803902718557, 1.118033988749895, 1.1775681155103797, 1.3723459233492605,
        1.5524174696260025, 11.812902550460096, 14.958119311375121], 1e-12);
    let tree = cluster::hierarchical(&rows, "average").unwrap();
    let pairs: Vec<_> = tree.iter().map(|m| (m.a, m.b)).collect();
    assert_eq!(cluster::cut(&pairs, 3).unwrap(), [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0]);
    assert_eq!(tree[6].size, 8);
    let mut leaves = cluster::leaf_order(&tree);
    leaves.sort_unstable();
    assert_eq!(leaves, (0..8).collect::<Vec<_>>());
}

#[test]
fn kmeans_finds_separate_groups() {
    let mut machine = Seeded(7);
    let found = cluster::kmeans(&table(&POINTS), 3, 5, &mut || machine.random()).unwrap();
    assert_eq!(found.labels, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0]);
    // Two rows a distance d apart lie d^2 / 2 from their centre in total.
    let pair = cluster::distance_squared(&POINTS[6], &POINTS[7]) / 2.0;
    assert!(found.inertia > pair);
    let same = vec![vec![1.0]; 4];
    assert_eq!(cluster::kmeans(&same, 2, 1, &mut || machine.random()).unwrap().inertia, 0.0);
}

#[test]
fn components_match_numpy() {
    let found = cluster::pca(&table(&POINTS), None, false).unwrap();
    all_near(&found.variance, &[18.81149399898963, 7.707077429581807], 1e-12);
    all_near(&found.explained, &[0.7093705650645229, 0.2906294349354772], 1e-12);
    all_near(&found.loadings[0], &[0.9972595088493382, -0.07398291701181321], 1e-11);
}

// ── through the native boundary ────────────────────────────────────────

struct Seeded(u64);

impl Host for Seeded {
    /// Applies the one function the tests here pass, a mean of each list and
    /// their difference when there are two.
    fn call(&mut self, _: &Value, args: &[Value]) -> Result<Value> {
        let means: Vec<f64> = args.iter().map(|a| a.to_nums().map(|x| describe::mean(&x))).collect::<Result<_>>()?;
        Ok(Value::Num(if means.len() == 2 { means[0] - means[1] } else { means[0] }))
    }
    /// SplitMix64.
    fn random(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
    fn samples(&self) -> usize {
        20_000
    }
    fn print(&mut self, _: &str) {}
}

fn call(name: &str, args: &[Value]) -> Result<Value> {
    let (_, f) = PACKAGE.natives.iter().find(|(n, _)| *n == name).expect("the native exists");
    f(&mut Seeded(1), args)
}

fn field(v: &Value, name: &str) -> Value {
    let Value::Record(r) = v else { panic!("not a record") };
    r.get(name).expect("the field exists")
}

fn get(v: &Value, path: &str) -> f64 {
    path.split('.').fold(v.clone(), |v, name| field(&v, name)).as_num().unwrap()
}

#[test]
fn resampled_intervals_sit_near_the_exact_ones() {
    let level = Value::Num(0.95);
    let rounds = Value::Num(5000.0);
    let b = call("bootstrap", &[Value::nums(A.to_vec()), Value::Nil, rounds.clone(), level.clone()]).unwrap();
    assert_eq!(get(&b, "value"), describe::mean(&A));
    // scipy.stats.bootstrap with 200,000 rounds of BCa gives 5.45 to 6.40.
    near(get(&b, "low"), 5.45, 0.01);
    near(get(&b, "high"), 6.40, 0.01);
    let t = call("permutation_test", &[Value::nums(A.to_vec()), Value::nums(B.to_vec()), Value::Nil, rounds, level]).unwrap();
    // scipy.stats.permutation_test over every arrangement gives 0.00373.
    assert!(get(&t, "p") > 0.001 && get(&t, "p") < 0.008);
}

#[test]
fn posteriors_have_the_moments_of_their_laws() {
    let samples = |v: Value| match &v {
        Value::Dist(d) => match &d.samples {
            monty_vm::value::DistSamples::Num(v) => v.to_vec(),
            _ => panic!("not numbers"),
        },
        _ => panic!("not a distribution"),
    };
    let one = Value::Num(1.0);
    let p = samples(call("posterior_proportion", &[Value::Num(7.0), Value::Num(20.0), one.clone(), one.clone()]).unwrap());
    // Beta(8, 14) has mean a/(a+b) and variance ab/((a+b)^2 (a+b+1)).
    near(describe::mean(&p), 8.0 / 22.0, 0.01);
    near(describe::variance(&p), 112.0 / (484.0 * 23.0), 0.04);
    let r = samples(call("posterior_rate", &[Value::Num(0.0), Value::Num(2.0)]).unwrap());
    near(describe::mean(&r), 0.25, 0.04);
    let m = samples(call("posterior_mean", &[Value::nums(A.to_vec())]).unwrap());
    let t = hypothesis::t_one_sample(&A, 0.0, 0.95).unwrap();
    near(describe::quantile_sorted(&describe::sorted(&m), 0.025), t.effect.low, 0.01);
}

#[test]
fn a_model_labels_its_predictors() {
    let words = |ws: &[&str]| Value::list(ws.iter().map(|w| Value::str(*w)).collect());
    let x = record(
        &["dose", "strain"],
        vec![Value::nums(vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), words(&["wt", "ko", "wt", "ko", "wt", "ko"])],
    );
    let y = Value::nums(vec![1.0, 2.5, 3.1, 4.4, 4.9, 6.2]);
    let m = call("ols", &[y.clone(), x, Value::list(vec![]), Value::Bool(true), Value::Num(0.0), Value::Num(0.95)]).unwrap();
    let names: Vec<String> =
        field(&m, "terms").to_values().unwrap().iter().map(|t| field(t, "name").as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["intercept", "dose", "strain[wt]"]);
    let short = record(&["dose"], vec![Value::nums(vec![1.0])]);
    let error = call("ols", &[y, short, Value::list(vec![]), Value::Bool(true), Value::Num(0.0), Value::Num(0.95)]).err().unwrap();
    assert!(error.message.contains("'dose'"));
}

fn all_of(v: &Value, i: usize) -> [f64; 3] {
    ["value", "low", "high"].map(|name| field(v, name).to_nums().unwrap()[i])
}

/// The intervals are from statsmodels' `get_prediction`.
#[test]
fn predictions_match_statsmodels() {
    let nums = |v: &[f64]| Value::nums(v.to_vec());
    let words = |ws: &[&str]| Value::list(ws.iter().map(|w| Value::str(*w)).collect());
    let (none, level) = (|| Value::list(vec![]), || Value::Num(0.95));
    let predict = |m: &Value, x: Value, exposure: Value, single: bool| {
        call("predict", &[m.clone(), x, exposure, Value::Bool(single), level()])
    };
    let x = record(&["dose", "strain"], vec![nums(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), words(&["wt", "ko", "wt", "ko", "wt", "ko"])]);
    let m = call("ols", &[nums(&[1.0, 2.5, 3.1, 4.4, 4.9, 6.2]), x, none(), Value::Bool(true), Value::Num(0.0), level()]).unwrap();
    let new = |strains: &[&str]| record(&["strain", "dose"], vec![words(strains), nums(&[7.0, 2.5])]);
    let mean = predict(&m, new(&["wt", "ko"]), none(), false).unwrap();
    all_near(&all_of(&mean, 0), &[6.800000000000005, 6.453539129699975, 7.146460870300035], 1e-10);
    all_near(&all_of(&mean, 1), &[2.941666666666666, 2.735102537956522, 3.14823079537681], 1e-10);
    let single = predict(&m, new(&["wt", "ko"]), none(), true).unwrap();
    all_near(&all_of(&single, 0), &[6.800000000000005, 6.341675349085564, 7.258324650914446], 1e-10);
    assert!(predict(&m, new(&["wt", "other"]), none(), false).err().unwrap().message.contains("'other'"));
    assert!(predict(&m, record(&["dose"], vec![nums(&[1.0])]), none(), false).is_err());

    let hours = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 1.75, 2.0, 2.25, 2.5, 2.75, 3.0, 3.25, 3.5, 4.0, 4.25, 4.5, 4.75, 5.0, 5.5];
    let pass = [0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 1, 1, 1].map(|p| Value::Bool(p == 1)).to_vec();
    let studied = nums(&hours);
    let hours = |v: Value| record(&["hours"], vec![v]);
    let m = call("logistic", &[Value::list(pass), hours(studied), none(), level()]).unwrap();
    let chance = predict(&m, hours(nums(&[2.0, 4.0])), none(), false).unwrap();
    all_near(&all_of(&chance, 0), &[0.25570318264090997, 0.07485840602093836, 0.5932707744614868], 1e-7);

    let x = |v: &[f64]| record(&["x"], vec![nums(v)]);
    let counts = nums(&[18.0, 17.0, 15.0, 20.0, 10.0, 20.0]);
    let over = nums(&[1.0, 2.0, 1.0, 3.0, 1.0, 2.0]);
    let m = call("poisson", &[counts, x(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0]), none(), over, level()]).unwrap();
    let count = predict(&m, x(&[2.5]), nums(&[4.0]), false).unwrap();
    all_near(&all_of(&count, 0), &[40.300204041042456, 33.12626034843222, 49.02776313012101], 1e-7);
}

#[test]
fn a_relative_hazard_is_one_at_the_average() {
    let (time, event, treated) = leukaemia();
    let bools = |v: &[bool]| Value::list(v.iter().map(|b| Value::Bool(*b)).collect());
    let none = || Value::list(vec![]);
    let data = record(&["treated"], vec![bools(&treated)]);
    let m = call("cox", &[Value::nums(time), bools(&event), data, none(), Value::Num(0.95)]).unwrap();
    let at = |v: f64| {
        let x = record(&["treated"], vec![Value::nums(vec![v])]);
        all_of(&call("predict", &[m.clone(), x, none(), Value::Bool(false), Value::Num(0.95)]).unwrap(), 0)
    };
    assert_eq!(at(0.5), [1.0; 3]);
    near(at(1.0)[0] / at(0.0)[0], (-1.572125148829067_f64).exp(), 1e-10);
}

#[test]
fn degenerate_input_is_an_error() {
    let level = || Value::Num(0.95);
    let nums = |v: &[f64]| Value::nums(v.to_vec());
    let cases: Vec<(&str, Vec<Value>)> = vec![
        ("mean", vec![nums(&[])]),
        ("mean", vec![nums(&[1.0, f64::NAN])]),
        ("variance", vec![nums(&[1.0])]),
        ("skew", vec![nums(&[2.0, 2.0, 2.0])]),
        ("quantile", vec![nums(&[1.0]), Value::Num(1.5)]),
        ("cor", vec![nums(&[1.0, 1.0]), nums(&[1.0, 2.0]), Value::str("pearson")]),
        ("t_test_two", vec![nums(&[1.0, 1.0]), nums(&[2.0, 2.0]), Value::Bool(false), level()]),
        ("mann_whitney", vec![nums(&[]), nums(&[1.0]), level()]),
        ("mann_whitney", vec![nums(&[1.0, 1.0]), nums(&[1.0, 1.0]), level()]),
        ("wilcoxon", vec![nums(&[0.0, 0.0]), Value::Num(0.0), level()]),
        ("shapiro_wilk", vec![nums(&[1.0, 1.0, 1.0]), level()]),
        ("anova", vec![Value::list(vec![nums(&[1.0, 2.0])]), level()]),
        ("anova", vec![Value::list(vec![nums(&[1.0, 1.0]), nums(&[2.0, 2.0])]), level()]),
        ("fisher_exact", vec![Value::list(vec![nums(&[0.0, 0.0]), nums(&[1.0, 2.0])]), level()]),
        ("chi_squared_test", vec![Value::list(vec![nums(&[0.0, 1.0]), nums(&[0.0, 2.0])]), Value::Bool(false), level()]),
        ("benjamini_hochberg", vec![nums(&[0.5, 1.5])]),
        ("normal_cdf", vec![Value::Num(0.0), Value::Num(0.0), Value::Num(0.0), Value::Bool(false)]),
        ("kmeans", vec![Value::list(vec![nums(&[1.0])]), Value::Num(2.0), Value::Num(1.0), Value::list(vec![])]),
        ("pca", vec![Value::list(vec![nums(&[1.0]), nums(&[1.0])]), Value::Missing, Value::Bool(false), Value::list(vec![])]),
        ("t_test", vec![nums(&[1.0, 2.0]), Value::Num(0.0), Value::Num(1.0)]),
    ];
    for (name, args) in cases {
        assert!(call(name, &args).is_err(), "{name} accepted degenerate input");
    }
}

#[test]
fn the_source_declares_every_native() {
    for package in [&PACKAGE, &crate::math::PACKAGE, &crate::linalg::PACKAGE, &crate::plot::PACKAGE] {
        let tree = monty_syntax::parse(package.source).unwrap_or_else(|e| panic!("{}: {e}", package.name));
        let mut declared: Vec<&str> = tree
            .iter()
            .filter_map(|s| match &s.kind {
                monty_syntax::ast::StmtKind::NativeFn(sig) => Some(sig.name.as_str()),
                _ => None,
            })
            .collect();
        let mut written: Vec<&str> = package.natives.iter().map(|(n, _)| *n).collect();
        declared.sort_unstable();
        written.sort_unstable();
        assert_eq!(declared, written, "{}", package.name);
    }
}
// ── limits ─────────────────────────────────────────────────────────────

/// Runs `work` on a thread of its own, so that a loop with no end fails the
/// test and does not hold it up.
fn within_seconds(limit: u64, work: impl FnOnce() + Send + 'static) {
    let (done, wait) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    match wait.recv_timeout(std::time::Duration::from_secs(limit)) {
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("still running after {limit} s"),
        _ => worker.join().expect("the work succeeds"),
    }
}

fn numbers(name: &str, args: &[f64]) -> Result<f64> {
    let mut args: Vec<Value> = args.iter().map(|x| Value::Num(*x)).collect();
    if name.ends_with("_cdf") {
        args.push(Value::Bool(false));
    }
    call(name, &args)?.as_num()
}

#[test]
fn a_parameter_that_is_not_finite_is_refused() {
    within_seconds(10, || {
        let endless = f64::INFINITY;
        for (name, args) in [
            ("beta_quantile", vec![0.5, 3.0, endless]),
            ("beta_cdf", vec![0.5, 0.5, endless]),
            ("gamma_cdf", vec![1.0, endless, 1.0]),
            ("gamma_quantile", vec![0.5, 2.0, endless]),
            ("f_quantile", vec![0.5, endless, 2.0]),
            ("chi_squared_quantile", vec![0.5, endless]),
            ("negative_binomial_cdf", vec![3.0, endless, 0.5]),
            ("poisson_quantile", vec![0.5, endless]),
            ("normal_cdf", vec![0.0, endless, 1.0]),
            ("t_cdf", vec![0.0, f64::NAN]),
            ("posterior_proportion", vec![1.0, 2.0, endless, 1.0]),
            ("posterior_rate", vec![1.0, endless]),
        ] {
            let e = numbers(name, &args).expect_err(name);
            assert!(e.message.contains("finite"), "{name}: {}", e.message);
        }
        assert_eq!(numbers("t_cdf", &[1.5, endless]).unwrap(), dist::normal(1.5).0);
        assert_eq!(numbers("t_quantile", &[0.9, endless]).unwrap(), dist::normal_quantile(0.9));
    });
}

#[test]
fn huge_counts_are_answered_or_refused_at_once() {
    within_seconds(20, || {
        let table = |rows: [[f64; 2]; 2]| Value::list(rows.map(|r| Value::nums(r.to_vec())).to_vec());
        let refused = |name: &str, args: &[Value], why: &str| {
            let e = call(name, args).err().expect(name);
            assert!(e.message.contains(why), "{name}: {}", e.message);
        };
        let level = Value::Num(0.95);
        refused("fisher_exact", &[table([[1e15, 2e14], [3e14, 1e15]]), level.clone()], "too many");
        let crossed = [table([[1e12, 2e11], [3e11, 1e12]]), Value::Bool(true), level.clone()];
        let found = call("chi_squared_test", &crossed).unwrap();
        assert!(get(&found, "effect.low") < get(&found, "effect.value"));
        assert!(get(&found, "effect.value") < get(&found, "effect.high"));
        assert!(get(&found, "effect.high") - get(&found, "effect.low") < 1e-5);

        let rounds = Value::Num(1e15);
        let sample = Value::nums(A.to_vec());
        refused("bootstrap", &[sample.clone(), Value::Missing, rounds.clone(), level.clone()], "rounds");
        refused("permutation_test", &[sample.clone(), sample, Value::Missing, rounds.clone(), level], "rounds");
        let points = Value::list(vec![Value::nums(vec![1.0]), Value::nums(vec![2.0])]);
        refused("kmeans", &[points, Value::Num(1.0), rounds, Value::list(vec![])], "starts");

        let half = numbers("hypergeometric_cdf", &[2e15, 8e15, 4e15, 4e15]).unwrap();
        near(half, 0.5, 1e-7);
        assert_eq!(numbers("hypergeometric_quantile", &[half, 8e15, 4e15, 4e15]).unwrap(), 2e15);
    });
}

#[test]
fn huge_shapes_take_no_longer_than_small_ones() {
    within_seconds(20, || {
        let sizes = [1e-300, 1e-9, 0.5, 1.0, 30.0, 9.9e4, 1.1e5, 1e7, 1.1e8, 1e13, 1e300, f64::MAX];
        for a in sizes {
            for b in sizes {
                for p in [1e-12, 0.3, 0.5, 0.999] {
                    for (name, args) in [
                        ("beta", vec![a, b]),
                        ("f", vec![a, b]),
                        ("gamma", vec![a, 1.0]),
                        ("t", vec![a]),
                        ("chi_squared", vec![a]),
                        ("poisson", vec![a]),
                        ("negative_binomial", vec![a, 0.3]),
                    ] {
                        let with = |x: f64| [&[x], &args[..]].concat();
                        // A quantile may lie past the largest number. No other
                        // refusal is allowed.
                        let x = match numbers(&format!("{name}_quantile"), &with(p)) {
                            Ok(x) => x,
                            Err(e) => {
                                assert!(e.message.contains("too large"), "{name} {args:?} {p}: {}", e.message);
                                continue;
                            }
                        };
                        let back = numbers(&format!("{name}_cdf"), &with(x)).unwrap();
                        assert!((0.0..=1.0).contains(&back), "{name} {args:?} {p}: {x:e} gives {back}");
                        // Below 1e6 the quantile resolves its own probability.
                        let smooth = !["poisson", "negative_binomial"].contains(&name);
                        if smooth && a.max(b) < 1e6 && a.min(b) >= 0.5 {
                            assert!((back / p - 1.0).abs() < 1e-7, "{name} {args:?} {p}: {x:e} gives {back}");
                        }
                    }
                }
            }
        }
    });
}

#[test]
fn zz_cases() {
    let Ok(path) = std::env::var("MONTY_CASES") else { return };
    let mut worst: std::collections::BTreeMap<String, Vec<(f64, f64, String)>> = Default::default();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let (l, r) = line.split_once(" = ").unwrap();
        let mut w = l.split(' ');
        let name = w.next().unwrap();
        let mut args: Vec<f64> = w.map(|x| x.parse().unwrap()).collect();
        let mut vals: Vec<Value> = Vec::new();
        if name.ends_with("cdf") { let u = args.pop().unwrap(); vals.push(Value::Bool(u == 1.0)); }
        let vals: Vec<Value> = args.iter().map(|x| Value::Num(*x)).chain(vals).collect();
        let t = std::time::Instant::now();
        let got = call(name, &vals).map(|v| v.as_num().unwrap()).unwrap_or(f64::NAN);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let want: f64 = r.parse().unwrap();
        let e = ((got - want) / want).abs();
        worst.entry(name.into()).or_default().push((if got.is_nan() { 9e99 } else if got == want { 0.0 } else { e }, ms, format!("{line} got {got:e}")));
    }
    for (n, mut v) in worst {
        let ms = v.iter().map(|x| x.1).fold(0.0, f64::max);
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("## {n} n={} median {:.1e} p99 {:.1e} slowest {ms:.2} ms", v.len(), v[v.len() / 2].0, v[v.len() / 100].0);
        for x in &v[..3] { println!("   {:.1e} {}", x.0, x.2); }
    }
}
