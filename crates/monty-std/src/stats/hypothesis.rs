//! Hypothesis tests. Each answers with a statistic, a p-value, and an effect
//! with its interval. Input is checked for finite numbers before it gets here,
//! and what remains to refuse is data a test has no answer for.

use super::describe::{kendall, mean, pearson, ranks, sd, sorted, spearman, variance};
use super::dist::{self, Urn};
use super::{fail, need, Estimate, Test};
use monty_vm::{Error, Result};

/// The normal deviate that leaves half of 1 - level in each tail.
pub fn critical(level: f64) -> f64 {
    dist::normal_quantile(0.5 + level / 2.0)
}

fn some_spread(sd: f64, what: &str) -> Result<()> {
    if sd > 0.0 { Ok(()) } else { fail(format!("{what} has no spread, so there is nothing to test against")) }
}

pub fn t_one_sample(xs: &[f64], mu: f64, level: f64) -> Result<Test> {
    need(xs, 2, "a t-test")?;
    let n = xs.len() as f64;
    let (m, s) = (mean(xs), sd(xs));
    some_spread(s, "the sample")?;
    let se = s / n.sqrt();
    let t = (m - mu) / se;
    let half = dist::t_quantile(0.5 + level / 2.0, n - 1.0) * se;
    Ok(Test {
        name: "One-sample t-test",
        statistic: t,
        df: Some(n - 1.0),
        p: dist::t_two_sided(t, n - 1.0),
        effect: Estimate::new("mean difference", m - mu, m - mu - half, m - mu + half, level),
        standard: Some((m - mu) / s),
    })
}

pub fn t_paired(a: &[f64], b: &[f64], level: f64) -> Result<Test> {
    same_length(a, b, "a paired t-test")?;
    let gaps: Vec<f64> = a.iter().zip(b).map(|(x, y)| x - y).collect();
    Ok(Test { name: "Paired t-test", ..t_one_sample(&gaps, 0.0, level)? })
}

/// Welch's test, or Student's when `pooled` asserts that the two groups share
/// one variance.
pub fn t_two_sample(a: &[f64], b: &[f64], pooled: bool, level: f64) -> Result<Test> {
    need(a, 2, "each group of a t-test")?;
    need(b, 2, "each group of a t-test")?;
    let (na, nb) = (a.len() as f64, b.len() as f64);
    let (va, vb) = (variance(a), variance(b));
    let shared = ((na - 1.0) * va + (nb - 1.0) * vb) / (na + nb - 2.0);
    some_spread(shared, "each group")?;
    let (se, df) = if pooled {
        ((shared * (1.0 / na + 1.0 / nb)).sqrt(), na + nb - 2.0)
    } else {
        let (qa, qb) = (va / na, vb / nb);
        let total = qa + qb;
        // Shares of the total, since squaring a variance can underflow.
        let (sa, sb) = (qa / total, qb / total);
        (total.sqrt(), 1.0 / (sa * sa / (na - 1.0) + sb * sb / (nb - 1.0)))
    };
    let gap = mean(a) - mean(b);
    let half = dist::t_quantile(0.5 + level / 2.0, df) * se;
    Ok(Test {
        name: if pooled { "Student's two-sample t-test" } else { "Welch's two-sample t-test" },
        statistic: gap / se,
        df: Some(df),
        p: dist::t_two_sided(gap / se, df),
        effect: Estimate::new("mean difference", gap, gap - half, gap + half, level),
        standard: Some(gap / shared.sqrt()),
    })
}

pub fn same_length(a: &[f64], b: &[f64], what: &str) -> Result<()> {
    if a.len() == b.len() {
        Ok(())
    } else {
        fail(format!("{what} pairs two lists, and these hold {} and {} numbers", a.len(), b.len()))
    }
}

// ── rank tests ─────────────────────────────────────────────────────────

/// The chance of every value of the Mann-Whitney statistic, by a recurrence
/// on probabilities so that no count has to fit in a number.
fn mann_whitney_mass(m: usize, n: usize) -> Vec<f64> {
    let mut previous: Vec<Vec<f64>> = (0..=n).map(|_| vec![1.0]).collect();
    for i in 1..=m {
        let mut current = vec![vec![1.0]];
        for j in 1..=n {
            let share = i as f64 / (i + j) as f64;
            let mut mass = vec![0.0; i * j + 1];
            for (u, p) in previous[j].iter().enumerate() {
                mass[u + j] += share * p;
            }
            for (u, p) in current[j - 1].iter().enumerate() {
                mass[u] += (1.0 - share) * p;
            }
            current.push(mass);
        }
        previous = current;
    }
    previous.swap_remove(n)
}

/// The chance of every value of the signed-rank statistic.
fn signed_rank_mass(n: usize) -> Vec<f64> {
    let mut mass = vec![1.0];
    for rank in 1..=n {
        let mut next = vec![0.0; mass.len() + rank];
        for (u, p) in mass.iter().enumerate() {
            next[u] += p / 2.0;
            next[u + rank] += p / 2.0;
        }
        mass = next;
    }
    mass
}

fn exact_two_sided(mass: &[f64], observed: f64) -> f64 {
    let at = observed as usize;
    let lower: f64 = mass[..=at].iter().sum();
    let upper: f64 = mass[at..].iter().sum();
    (2.0 * lower.min(upper)).min(1.0)
}

/// How many ordered differences to leave out at each end of the interval.
fn exact_rank_cut(mass: &[f64], level: f64) -> f64 {
    let alpha = (1.0 - level) / 2.0;
    let mut sum = 0.0;
    let cut = mass.iter().position(|p| {
        sum += p;
        sum >= alpha
    });
    (cut.unwrap_or(0) as f64).max(1.0)
}

/// Normal approximation with a continuity correction.
fn rank_deviate(observed: f64, centre: f64, spread: f64) -> f64 {
    let gap = observed - centre;
    if gap == 0.0 { 0.0 } else { (gap - 0.5_f64.copysign(gap)) / spread }
}

/// Maps a float to an integer in the same order, so that a search can halve
/// the range between any two floats.
fn ordered(x: f64) -> i64 {
    let bits = x.to_bits() as i64;
    if bits < 0 { i64::MIN - bits } else { bits }
}

fn unordered(k: i64) -> f64 {
    f64::from_bits(if k < 0 { i64::MIN - k } else { k } as u64)
}

/// The kth smallest number, from 1, of a set known only by how many of its
/// members are at or below a value. The sets here have m times n members, so
/// they are never written out.
fn kth(k: f64, low: f64, high: f64, count_to: impl Fn(f64) -> f64) -> f64 {
    let (mut low, mut high) = (ordered(low), ordered(high));
    while low < high {
        let middle = (low as i128 + (high as i128 - low as i128) / 2) as i64;
        if count_to(unordered(middle)) >= k { high = middle } else { low = middle + 1 }
    }
    unordered(low)
}

/// The kth smallest a - b over every pair of two sorted lists.
fn kth_difference(a: &[f64], b: &[f64], k: f64) -> f64 {
    let count = |v: f64| {
        let mut j = 0;
        let mut total = 0;
        for x in a {
            while j < b.len() && x - b[j] > v {
                j += 1;
            }
            total += b.len() - j;
        }
        total as f64
    };
    kth(k, a[0] - b[b.len() - 1], a[a.len() - 1] - b[0], count)
}

/// The kth smallest average of two members of a sorted list, a member paired
/// with itself included.
fn kth_average(v: &[f64], k: f64) -> f64 {
    let count = |x: f64| {
        let mut j = v.len();
        let mut total = 0;
        for (i, a) in v.iter().enumerate() {
            while j > i && (a + v[j - 1]) / 2.0 > x {
                j -= 1;
            }
            if j <= i {
                break;
            }
            total += j - i;
        }
        total as f64
    };
    kth(k, v[0], v[v.len() - 1], count)
}

fn middle_of(count: f64, kth: impl Fn(f64) -> f64) -> f64 {
    let half = (count / 2.0).floor();
    if count % 2.0 == 1.0 { kth(half + 1.0) } else { (kth(half) + kth(half + 1.0)) / 2.0 }
}

pub fn mann_whitney(a: &[f64], b: &[f64], level: f64) -> Result<Test> {
    need(a, 1, "each group of a Mann-Whitney test")?;
    need(b, 1, "each group of a Mann-Whitney test")?;
    let (m, n) = (a.len() as f64, b.len() as f64);
    let pooled: Vec<f64> = a.iter().chain(b).copied().collect();
    let (rank, ties) = ranks(&pooled);
    let u = rank[..a.len()].iter().sum::<f64>() - m * (m + 1.0) / 2.0;
    let total = m + n;
    let tie_loss: f64 = ties.iter().map(|t| t * t * t - t).sum();
    let spread = (m * n / 12.0 * (total + 1.0 - tie_loss / (total * (total - 1.0)))).sqrt();
    let (p, cut) = if a.len() < 50 && b.len() < 50 && ties.is_empty() {
        let mass = mann_whitney_mass(a.len(), b.len());
        (exact_two_sided(&mass, u), exact_rank_cut(&mass, level))
    } else {
        some_spread(spread, "the pooled sample")?;
        (
            dist::normal_two_sided(rank_deviate(u, m * n / 2.0, spread)),
            (m * n / 2.0 - critical(level) * spread).round().max(1.0),
        )
    };
    let (sa, sb) = (sorted(a), sorted(b));
    let at = |k| kth_difference(&sa, &sb, k);
    Ok(Test {
        name: "Mann-Whitney U test",
        statistic: u,
        df: None,
        p,
        effect: Estimate::new("location shift", middle_of(m * n, at), at(cut), at(m * n + 1.0 - cut), level),
        standard: Some(2.0 * u / (m * n) - 1.0),
    })
}

pub fn wilcoxon(xs: &[f64], mu: f64, level: f64) -> Result<Test> {
    let gaps: Vec<f64> = xs.iter().map(|x| x - mu).filter(|d| *d != 0.0).collect();
    if gaps.is_empty() {
        return fail("a Wilcoxon test needs at least one difference that is not 0");
    }
    let n = gaps.len() as f64;
    let (rank, ties) = ranks(&gaps.iter().map(|d| d.abs()).collect::<Vec<_>>());
    let v: f64 = gaps.iter().zip(&rank).filter(|(d, _)| **d > 0.0).map(|(_, r)| r).sum();
    let count = n * (n + 1.0) / 2.0;
    let tie_loss: f64 = ties.iter().map(|t| t * t * t - t).sum();
    let spread = (n * (n + 1.0) * (2.0 * n + 1.0) / 24.0 - tie_loss / 48.0).sqrt();
    let (p, cut) = if gaps.len() < 50 && ties.is_empty() && gaps.len() == xs.len() {
        let mass = signed_rank_mass(gaps.len());
        (exact_two_sided(&mass, v), exact_rank_cut(&mass, level))
    } else {
        (
            dist::normal_two_sided(rank_deviate(v, count / 2.0, spread)),
            (count / 2.0 - critical(level) * spread).round().max(1.0),
        )
    };
    let sorted = sorted(&gaps);
    let at = |k| kth_average(&sorted, k);
    Ok(Test {
        name: "Wilcoxon signed-rank test",
        statistic: v,
        df: None,
        p,
        effect: Estimate::new("location shift", middle_of(count, at), at(cut), at(count + 1.0 - cut), level),
        standard: Some(2.0 * v / count - 1.0),
    })
}

pub fn kruskal(groups: &[Vec<f64>], level: f64) -> Result<Test> {
    several_groups(groups, 1, "a Kruskal-Wallis test")?;
    let pooled: Vec<f64> = groups.iter().flatten().copied().collect();
    let n = pooled.len() as f64;
    let (rank, ties) = ranks(&pooled);
    let mut start = 0;
    let mut between = 0.0;
    for g in groups {
        let sum: f64 = rank[start..start + g.len()].iter().sum();
        between += sum * sum / g.len() as f64;
        start += g.len();
    }
    let correction = 1.0 - ties.iter().map(|t| t * t * t - t).sum::<f64>() / (n * n * n - n);
    some_spread(correction, "the pooled sample")?;
    let h = ((12.0 / (n * (n + 1.0)) * between - 3.0 * (n + 1.0)) / correction).max(0.0);
    let df = groups.len() as f64 - 1.0;
    let (low, high) = dist::shift_interval(level, |s| dist::noncentral_chi_squared(h, df, s));
    let share = |x: f64| (x / (n - 1.0)).min(1.0);
    Ok(Test {
        name: "Kruskal-Wallis test",
        statistic: h,
        df: Some(df),
        p: dist::chi_squared(h, df).1,
        effect: Estimate::new("epsilon squared", share(h), share(low), share(high), level),
        standard: None,
    })
}

fn several_groups(groups: &[Vec<f64>], least: usize, what: &str) -> Result<()> {
    if groups.len() < 2 {
        return fail(format!("{what} compares two or more groups, and there is {}", groups.len()));
    }
    groups.iter().try_for_each(|g| need(g, least, &format!("each group of {what}")))
}

// ── analysis of variance ───────────────────────────────────────────────

pub struct Pair {
    pub a: String,
    pub b: String,
    pub p: f64,
    pub effect: Estimate,
}

pub struct Anova {
    pub f: f64,
    pub df_between: f64,
    pub df_within: f64,
    pub p: f64,
    pub effect: Estimate,
    pub omega_squared: f64,
    pub pairs: Vec<Pair>,
}

/// One-way analysis of variance, then Tukey's honest differences between
/// every pair, by Kramer's form for groups of unequal size.
pub fn anova(names: &[String], groups: &[Vec<f64>], level: f64) -> Result<Anova> {
    several_groups(groups, 1, "an analysis of variance")?;
    let pooled: Vec<f64> = groups.iter().flatten().copied().collect();
    let (n, k) = (pooled.len() as f64, groups.len() as f64);
    if n <= k {
        return fail("an analysis of variance needs a group with more than one number");
    }
    let grand = mean(&pooled);
    let means: Vec<f64> = groups.iter().map(|g| mean(g)).collect();
    let between: f64 = groups.iter().zip(&means).map(|(g, m)| g.len() as f64 * (m - grand).powi(2)).sum();
    let within: f64 = groups.iter().zip(&means).map(|(g, m)| g.iter().map(|x| (x - m).powi(2)).sum::<f64>()).sum();
    some_spread(within, "every group")?;
    let (df1, df2) = (k - 1.0, n - k);
    let noise = within / df2;
    let f = between / df1 / noise;
    let (low, high) = dist::shift_interval(level, |s| dist::noncentral_f(f, df1, df2, s));
    let share = |s: f64| s / (s + n);
    let critical = dist::studentised_range_critical(1.0 - level, k, df2);
    let mut pairs = Vec::new();
    for i in 0..groups.len() {
        for j in i + 1..groups.len() {
            let gap = means[i] - means[j];
            let se = (noise / 2.0 * (1.0 / groups[i].len() as f64 + 1.0 / groups[j].len() as f64)).sqrt();
            let half = critical * se;
            pairs.push(Pair {
                a: names[i].clone(),
                b: names[j].clone(),
                p: dist::studentised_range_upper(gap.abs() / se, k, df2),
                effect: Estimate::new("mean difference", gap, gap - half, gap + half, level),
            });
        }
    }
    Ok(Anova {
        f,
        df_between: df1,
        df_within: df2,
        p: dist::f(f, df1, df2).1,
        effect: Estimate::new("eta squared", between / (between + within), share(low), share(high), level),
        omega_squared: ((between - df1 * noise) / (between + within + noise)).max(0.0),
        pairs,
    })
}

// ── counts ─────────────────────────────────────────────────────────────

fn counts(xs: &[f64], what: &str) -> Result<()> {
    if xs.iter().any(|x| *x < 0.0 || x.fract() != 0.0) {
        return fail(format!("{what} wants whole counts, 0 or more"));
    }
    Ok(())
}

pub fn chi_squared(table: &[Vec<f64>], yates: bool, level: f64) -> Result<Test> {
    let what = "a chi-squared test";
    let columns = table.first().map_or(0, Vec::len);
    if table.len() < 2 || columns < 2 {
        return fail(format!("{what} wants a table with two or more rows and columns"));
    }
    if table.iter().any(|r| r.len() != columns) {
        return fail(format!("{what} wants rows of one length"));
    }
    table.iter().try_for_each(|r| counts(r, what))?;
    let rows: Vec<f64> = table.iter().map(|r| r.iter().sum()).collect();
    let cols: Vec<f64> = (0..columns).map(|j| table.iter().map(|r| r[j]).sum()).collect();
    if rows.iter().chain(&cols).any(|t| *t == 0.0) {
        return fail(format!("{what} cannot use a row or column that is all 0"));
    }
    let n: f64 = rows.iter().sum();
    let yates = yates && rows.len() == 2 && columns == 2;
    let mut statistic = 0.0;
    for (r, row) in rows.iter().zip(table) {
        for (c, seen) in cols.iter().zip(row) {
            let expected = r * c / n;
            let gap = (seen - expected).abs();
            let gap = if yates { gap - gap.min(0.5) } else { gap };
            statistic += gap * gap / expected;
        }
    }
    let df = (rows.len() as f64 - 1.0) * (columns as f64 - 1.0);
    let smaller = (rows.len().min(columns) - 1) as f64;
    Ok(chi_squared_result("Chi-squared test of independence", "Cramer's V", statistic, df, n * smaller, level))
}

fn chi_squared_result(name: &'static str, effect: &'static str, x: f64, df: f64, scale: f64, level: f64) -> Test {
    let (low, high) = dist::shift_interval(level, |s| dist::noncentral_chi_squared(x, df, s));
    Test {
        name,
        statistic: x,
        df: Some(df),
        p: dist::chi_squared(x, df).1,
        effect: Estimate::new(
            effect,
            (x / scale).sqrt(),
            (low / scale).sqrt(),
            (high / scale).sqrt(),
            level,
        ),
        standard: None,
    }
}

/// Observed counts against expected proportions, which need not sum to 1.
pub fn goodness_of_fit(observed: &[f64], expected: &[f64], level: f64) -> Result<Test> {
    let what = "a goodness-of-fit test";
    same_length(observed, expected, what)?;
    need(observed, 2, what)?;
    counts(observed, what)?;
    if expected.iter().any(|e| *e <= 0.0) {
        return fail(format!("{what} wants every expected value above 0"));
    }
    let n: f64 = observed.iter().sum();
    if n == 0.0 {
        return fail(format!("{what} needs at least one observation"));
    }
    let scale = n / expected.iter().sum::<f64>();
    let statistic = observed.iter().zip(expected).map(|(o, e)| (o - e * scale).powi(2) / (e * scale)).sum();
    Ok(chi_squared_result(
        "Chi-squared goodness-of-fit test",
        "Cohen's w",
        statistic,
        observed.len() as f64 - 1.0,
        n,
        level,
    ))
}

/// Fisher's exact test on [[a, b], [c, d]], with the conditional estimate of
/// the odds ratio and its exact interval.
pub fn fisher(table: &[Vec<f64>], level: f64) -> Result<Test> {
    if table.len() != 2 || table.iter().any(|r| r.len() != 2) {
        return fail("Fisher's exact test wants a table of 2 rows and 2 columns");
    }
    table.iter().try_for_each(|r| counts(r, "Fisher's exact test"))?;
    let (a, b, c, d) = (table[0][0], table[0][1], table[1][0], table[1][1]);
    let urn = Urn { population: a + b + c + d, successes: a + c, draws: a + b };
    if urn.population == 0.0 {
        return fail("Fisher's exact test needs at least one observation");
    }
    let (lowest, highest) = (urn.lowest(), urn.highest());
    if highest - lowest > 100_000.0 {
        return Err(Error::new(
            format!("Fisher's exact test goes through every table with these totals, and {} are too many", highest - lowest + 1.0),
            0,
        )
        .hint("chi_squared_test suits counts this large"));
    }
    let support: Vec<f64> = (0..=(highest - lowest) as usize).map(|i| lowest + i as f64).collect();
    let log_mass: Vec<f64> = support.iter().map(|&k| urn.pmf(k).ln()).collect();
    let seen = log_mass[(a - lowest) as usize];
    // Tables as unlikely as the one seen count too, give or take rounding.
    let p = log_mass.iter().filter(|m| **m <= seen + 1e-7).map(|m| m.exp()).sum::<f64>().min(1.0);

    // The table's law under an odds ratio of e^s tilts the null one by k s.
    let tilted = |s: f64| {
        let logs: Vec<f64> = support.iter().zip(&log_mass).map(|(k, m)| m + k * s).collect();
        let top = logs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mass: Vec<f64> = logs.iter().map(|l| (l - top).exp()).collect();
        let total: f64 = mass.iter().sum();
        mass.into_iter().map(|m| m / total).collect::<Vec<_>>()
    };
    let expected = |s: f64| tilted(s).iter().zip(&support).map(|(m, k)| m * k).sum::<f64>();
    let at_or_above = |s: f64| tilted(s).iter().zip(&support).filter(|(_, k)| **k >= a).map(|(m, _)| m).sum::<f64>();
    let at_or_below = |s: f64| tilted(s).iter().zip(&support).filter(|(_, k)| **k <= a).map(|(m, _)| m).sum::<f64>();
    let alpha = (1.0 - level) / 2.0;
    // Each of these rises with s, so halving finds the crossing.
    let root = |f: &dyn Fn(f64) -> bool| {
        let (mut low, mut high) = (-700.0, 700.0);
        for _ in 0..80 {
            let middle = (low + high) / 2.0;
            if f(middle) { high = middle } else { low = middle }
        }
        ((low + high) / 2.0_f64).exp()
    };
    let (at_bottom, at_top) = (a == lowest, a == highest);
    let ratio = match (at_bottom, at_top) {
        (true, true) => return fail("Fisher's exact test cannot use a row or column that is all 0"),
        (true, false) => 0.0,
        (false, true) => f64::INFINITY,
        _ => root(&|s| expected(s) >= a),
    };
    let low = if at_bottom { 0.0 } else { root(&|s| at_or_above(s) >= alpha) };
    let high = if at_top { f64::INFINITY } else { root(&|s| at_or_below(s) <= alpha) };
    Ok(Test {
        name: "Fisher's exact test",
        statistic: a,
        df: None,
        p,
        effect: Estimate::new("odds ratio", ratio, low, high, level),
        standard: None,
    })
}

/// An exact test of a proportion, with the Clopper-Pearson interval.
pub fn proportion(successes: f64, trials: f64, expected: f64, level: f64) -> Result<Test> {
    if trials < 1.0 || successes > trials {
        return fail(format!("{successes} successes do not fit in {trials} trials"));
    }
    if !(0.0..=1.0).contains(&expected) {
        return fail("the expected proportion wants a value from 0 to 1");
    }
    let seen = dist::binomial_pmf(successes, trials, expected);
    let mean = trials * expected;
    let as_rare = |k: f64| dist::binomial_pmf(k, trials, expected) <= seen * (1.0 + 1e-7);
    // The mass falls away from the mean on both sides, so the far tail starts
    // at one crossing that halving can find.
    let (lower, upper) = dist::binomial(successes, trials, expected);
    let p = if successes == mean {
        1.0
    } else if successes < mean {
        let (mut low, mut high) = (mean.ceil(), trials + 1.0);
        while low < high {
            let middle = ((low + high) / 2.0).floor();
            if as_rare(middle) { high = middle } else { low = middle + 1.0 }
        }
        lower + dist::binomial(low - 1.0, trials, expected).1
    } else {
        let (mut low, mut high) = (-1.0, mean.floor());
        while low < high {
            let middle = ((low + high) / 2.0).ceil();
            if as_rare(middle) { low = middle } else { high = middle - 1.0 }
        }
        upper + seen + dist::binomial(low, trials, expected).0
    };
    let alpha = (1.0 - level) / 2.0;
    let low = if successes == 0.0 { 0.0 } else { dist::beta_quantile(alpha, successes, trials - successes + 1.0) };
    let high =
        if successes == trials { 1.0 } else { dist::beta_quantile(1.0 - alpha, successes + 1.0, trials - successes) };
    Ok(Test {
        name: "Exact binomial test",
        statistic: successes,
        df: None,
        p: p.min(1.0),
        effect: Estimate::new("proportion", successes / trials, low, high, level),
        standard: None,
    })
}

// ── shape of a distribution ────────────────────────────────────────────

/// Royston's algorithm AS R94. W has no accepted interval, so the effect is
/// the skewness, with the interval its standard error gives under normality.
pub fn shapiro(xs: &[f64], level: f64) -> Result<Test> {
    need(xs, 3, "a Shapiro-Wilk test")?;
    if xs.len() > 5000 {
        return fail("a Shapiro-Wilk test is calibrated for up to 5000 numbers");
    }
    let v = sorted(xs);
    some_spread(v[v.len() - 1] - v[0], "the sample")?;
    let n = v.len() as f64;
    let poly = |c: &[f64], x: f64| c.iter().rev().fold(0.0, |acc, k| acc * x + k);
    let half = v.len() / 2;
    let mut a = vec![0.0; half];
    if v.len() == 3 {
        a[0] = std::f64::consts::FRAC_1_SQRT_2;
    } else {
        let m: Vec<f64> = (0..half).map(|i| dist::normal_quantile((i as f64 + 0.625) / (n + 0.25))).collect();
        let squares = 2.0 * m.iter().map(|x| x * x).sum::<f64>();
        let length = squares.sqrt();
        let u = 1.0 / n.sqrt();
        let first = poly(&[0.0, 0.221157, -0.147981, -2.07119, 4.434685, -2.706056], u) - m[0] / length;
        let (fixed, scale) = if v.len() > 5 {
            let second = poly(&[0.0, 0.042981, -0.293762, -1.752461, 5.682633, -3.582633], u) - m[1] / length;
            a[1] = second;
            let left = squares - 2.0 * m[0] * m[0] - 2.0 * m[1] * m[1];
            (2, (left / (1.0 - 2.0 * first * first - 2.0 * second * second)).sqrt())
        } else {
            (1, ((squares - 2.0 * m[0] * m[0]) / (1.0 - 2.0 * first * first)).sqrt())
        };
        a[0] = first;
        for i in fixed..half {
            a[i] = -m[i] / scale;
        }
    }
    let centre = mean(&v);
    let total: f64 = v.iter().map(|x| (x - centre).powi(2)).sum();
    let slope: f64 = a.iter().enumerate().map(|(i, w)| w * (v[v.len() - 1 - i] - v[i])).sum();
    let w = (slope * slope / total).min(1.0);
    let p = if v.len() == 3 {
        let least = 0.75_f64.sqrt().asin();
        (6.0 / std::f64::consts::PI * (w.sqrt().asin() - least)).clamp(0.0, 1.0)
    } else {
        let log_n = n.ln();
        let y = (1.0 - w).ln();
        let (y, m, s) = if v.len() <= 11 {
            let gamma = poly(&[-2.273, 0.459], n);
            if y >= gamma {
                (f64::INFINITY, 0.0, 1.0)
            } else {
                (
                    -(gamma - y).ln(),
                    poly(&[0.544, -0.39978, 0.025054, -6.714e-4], n),
                    poly(&[1.3822, -0.77857, 0.062767, -0.0020322], n).exp(),
                )
            }
        } else {
            (
                y,
                poly(&[-1.5861, -0.31082, -0.083751, 0.0038915], log_n),
                poly(&[-0.4803, -0.082676, 0.0030302], log_n).exp(),
            )
        };
        dist::normal((y - m) / s).1
    };
    let skew = super::describe::skew(&v);
    let se = (6.0 * (n - 2.0) / ((n + 1.0) * (n + 3.0))).sqrt();
    let reach = critical(level) * se;
    Ok(Test {
        name: "Shapiro-Wilk test",
        statistic: w,
        df: None,
        p,
        effect: Estimate::new("skewness", skew, skew - reach, skew + reach, level),
        standard: None,
    })
}

/// The chance that the Kolmogorov distance of n points reaches d.
fn kolmogorov_upper(d: f64, n: usize) -> f64 {
    let root = (n as f64).sqrt();
    // Past this point their own tail formula holds to seven digits.
    let s = n as f64 * d * d;
    if n <= 140 && s > 7.24 {
        return 2.0 * (-(2.000071 + 0.331 / root + 1.409 / n as f64) * s).exp();
    }
    if n > 140 {
        return kolmogorov_limit(root * d);
    }
    // Marsaglia, Tsang and Wang's matrix power.
    let k = (n as f64 * d) as usize + 1;
    let m = 2 * k - 1;
    let h = k as f64 - n as f64 * d;
    let at = |i: usize, j: usize| i * m + j;
    let mut step = vec![0.0; m * m];
    for i in 0..m {
        for j in 0..m {
            if i + 1 >= j {
                step[at(i, j)] = 1.0;
            }
        }
    }
    for i in 0..m {
        step[at(i, 0)] -= h.powi(i as i32 + 1);
        step[at(m - 1, i)] -= h.powi((m - i) as i32);
    }
    if 2.0 * h - 1.0 > 0.0 {
        step[at(m - 1, 0)] += (2.0 * h - 1.0).powi(m as i32);
    }
    for i in 0..m {
        for j in 0..m {
            if i + 1 > j {
                for g in 1..=(i + 1 - j) {
                    step[at(i, j)] /= g as f64;
                }
            }
        }
    }
    let times = |a: &[f64], b: &[f64]| {
        let mut out = vec![0.0; m * m];
        for i in 0..m {
            for l in 0..m {
                let x = a[at(i, l)];
                for j in 0..m {
                    out[at(i, j)] += x * b[at(l, j)];
                }
            }
        }
        out
    };
    let mut power: Option<Vec<f64>> = None;
    let mut square = step;
    let mut left = n;
    while left > 0 {
        if left & 1 == 1 {
            power = Some(power.map_or_else(|| square.clone(), |p| times(&p, &square)));
        }
        square = times(&square, &square);
        left >>= 1;
    }
    let mut lower = power.map_or(1.0, |p| p[at(k - 1, k - 1)]);
    for i in 1..=n {
        lower *= i as f64 / n as f64;
    }
    (1.0 - lower).clamp(0.0, 1.0)
}

fn kolmogorov_limit(x: f64) -> f64 {
    if x < 0.2 {
        return 1.0;
    }
    if x < 1.0 {
        let pi = std::f64::consts::PI;
        let sum: f64 = (0..5).map(|j| (-(2.0 * j as f64 + 1.0).powi(2) * pi * pi / (8.0 * x * x)).exp()).sum();
        return 1.0 - (2.0 * pi).sqrt() / x * sum;
    }
    let sum: f64 = (1..=6).map(|j| if j % 2 == 1 { 1.0 } else { -1.0 } * (-2.0 * (j * j) as f64 * x * x).exp()).sum();
    (2.0 * sum).clamp(0.0, 1.0)
}

/// How far an empirical distribution of n points may sit from the true one,
/// by the Dvoretzky-Kiefer-Wolfowitz bound with Massart's constant.
fn band(n: f64, alpha: f64) -> f64 {
    ((2.0 / alpha).ln() / (2.0 * n)).sqrt()
}

/// One sample against a distribution, given the cdf at each sorted value.
pub fn ks_one_sample(at: &[f64], level: f64) -> Result<Test> {
    need(at, 1, "a Kolmogorov-Smirnov test")?;
    let n = at.len() as f64;
    let mut d: f64 = 0.0;
    for (i, f) in at.iter().enumerate() {
        if !(0.0..=1.0).contains(f) {
            return fail(format!("a Kolmogorov-Smirnov test wants a cdf with values from 0 to 1, not {f}"));
        }
        d = d.max((i + 1) as f64 / n - f).max(f - i as f64 / n);
    }
    let reach = band(n, 1.0 - level);
    Ok(ks_result("One-sample Kolmogorov-Smirnov test", d, kolmogorov_upper(d, at.len()), reach, level))
}

fn ks_result(name: &'static str, d: f64, p: f64, reach: f64, level: f64) -> Test {
    Test {
        name,
        statistic: d,
        df: None,
        p,
        effect: Estimate::new("largest gap", d, (d - reach).max(0.0), (d + reach).min(1.0), level),
        standard: None,
    }
}

pub fn ks_two_sample(a: &[f64], b: &[f64], level: f64) -> Result<Test> {
    need(a, 1, "each group of a Kolmogorov-Smirnov test")?;
    need(b, 1, "each group of a Kolmogorov-Smirnov test")?;
    let (sa, sb) = (sorted(a), sorted(b));
    let (m, n) = (sa.len(), sb.len());
    let (mf, nf) = (m as f64, n as f64);
    let (mut i, mut j) = (0, 0);
    let mut d: f64 = 0.0;
    // Whether a new value starts after the first k pooled values. A gap may
    // only be read there.
    let mut ends = vec![false; m + n + 1];
    while i < m || j < n {
        let x = match (sa.get(i), sb.get(j)) {
            (Some(x), Some(y)) => x.min(*y),
            (Some(x), None) => *x,
            (None, Some(y)) => *y,
            (None, None) => break,
        };
        while i < m && sa[i] == x {
            i += 1;
        }
        while j < n && sb[j] == x {
            j += 1;
        }
        ends[i + j] = true;
        d = d.max((i as f64 / mf - j as f64 / nf).abs());
    }
    let p = if m * n < 10_000 {
        // The chance that a random interleaving reaches a gap of d, carried
        // over the lattice of how many of each group have been seen.
        let reached =
            |i: usize, j: usize| ends[i + j] && (i as f64 / mf - j as f64 / nf).abs() >= d - 1e-12 && d > 0.0;
        let mut row = vec![0.0; n + 1];
        for i in 0..=m {
            for j in 0..=n {
                row[j] = if reached(i, j) {
                    1.0
                } else if i + j == 0 {
                    0.0
                } else {
                    let from_a = if i > 0 { i as f64 * row[j] } else { 0.0 };
                    let from_b = if j > 0 { j as f64 * row[j - 1] } else { 0.0 };
                    (from_a + from_b) / (i + j) as f64
                };
            }
        }
        if d == 0.0 { 1.0 } else { row[n] }
    } else {
        kolmogorov_limit((mf * nf / (mf + nf)).sqrt() * d)
    };
    let alpha = (1.0 - level) / 2.0;
    let reach = band(mf, alpha) + band(nf, alpha);
    Ok(ks_result("Two-sample Kolmogorov-Smirnov test", d, p, reach, level))
}

// ── association ────────────────────────────────────────────────────────

pub fn correlation(xs: &[f64], ys: &[f64], method: &str) -> Result<f64> {
    same_length(xs, ys, "a correlation")?;
    need(xs, 2, "a correlation")?;
    let varies = |v: &[f64]| v.iter().any(|x| *x != v[0]);
    if !varies(xs) || !varies(ys) {
        return fail("a correlation needs both lists to vary");
    }
    match method {
        "pearson" => Ok(pearson(xs, ys)),
        "spearman" => Ok(spearman(xs, ys)),
        "kendall" => Ok(kendall(xs, ys).tau),
        _ => fail(format!("unknown correlation '{method}', use pearson, spearman or kendall")),
    }
}

/// The interval is on Fisher's z scale, with the standard errors of Bonett
/// and Wright for Spearman and Fieller for Kendall.
pub fn correlation_test(xs: &[f64], ys: &[f64], method: &str, level: f64) -> Result<Test> {
    let r = correlation(xs, ys, method)?;
    need(xs, 5, "a test of correlation")?;
    let n = xs.len() as f64;
    let (name, what, statistic, df, p, se) = if method == "kendall" {
        let k = kendall(xs, ys);
        let z = k.score / k.variance.sqrt();
        ("Kendall's correlation test", "tau", z, None, dist::normal_two_sided(z), (0.437 / (n - 4.0)).sqrt())
    } else {
        let df = n - 2.0;
        let t = r * (df / ((1.0 - r) * (1.0 + r))).sqrt();
        let p = if t.is_infinite() { 0.0 } else { dist::t_two_sided(t, df) };
        if method == "pearson" {
            ("Pearson's correlation test", "r", t, Some(df), p, 1.0 / (n - 3.0).sqrt())
        } else {
            let se = ((1.0 + r * r / 2.0) / (n - 3.0)).sqrt();
            ("Spearman's correlation test", "rho", t, Some(df), p, se)
        }
    };
    let (z, reach) = (r.atanh(), critical(level) * se);
    let (low, high) = if z.is_infinite() { (r, r) } else { ((z - reach).tanh(), (z + reach).tanh()) };
    Ok(Test { name, statistic, df, p, effect: Estimate::new(what, r, low, high, level), standard: None })
}

// ── many tests at once ─────────────────────────────────────────────────

pub fn check_p_values(ps: &[f64]) -> Result<()> {
    match ps.iter().find(|p| !(0.0..=1.0).contains(*p)) {
        Some(p) => fail(format!("a p-value runs from 0 to 1, not {p}")),
        None => Ok(()),
    }
}

/// Orders of the p-values from smallest to largest.
fn by_size(ps: &[f64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..ps.len()).collect();
    order.sort_unstable_by(|&a, &b| ps[a].total_cmp(&ps[b]));
    order
}

pub fn holm(ps: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; ps.len()];
    let mut most: f64 = 0.0;
    for (i, &k) in by_size(ps).iter().enumerate() {
        most = most.max(ps[k] * (ps.len() - i) as f64).min(1.0);
        out[k] = most;
    }
    out
}

pub fn benjamini_hochberg(ps: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; ps.len()];
    let mut least: f64 = 1.0;
    for (i, &k) in by_size(ps).iter().enumerate().rev() {
        least = least.min(ps[k] * ps.len() as f64 / (i + 1) as f64);
        out[k] = least;
    }
    out
}
