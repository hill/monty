//! The native half of `linalg`: a dense matrix of numbers, factorised by
//! `faer`.

use crate::stats::{fail, record};
use faer::linalg::solvers::{DenseSolveCore, Solve, SolveLstsq};
use faer::{Mat, Side};
use monty_vm::native::{Host, NativeFn, Package};
use monty_vm::value::Object;
use monty_vm::{Error, Result, Value};
use std::any::Any;

pub static PACKAGE: Package = Package {
    name: "linalg",
    source: include_str!("../packages/linalg.mt"),
    through: &[],
    natives: &[
        ("matrix", (|_, a| from_rows(&a[0]).map(value)) as NativeFn),
        ("from_columns", |_, a| from_rows(&a[0]).map(|m| value(m.transpose().to_owned()))),
        ("identity", |_, a| {
            let n = size(&a[0], "the size of an identity matrix")?;
            holds(n, n)?;
            Ok(value(Mat::from_fn(n, n, |i, j| if i == j { 1.0 } else { 0.0 })))
        }),
        ("fill", |_, a| {
            let (n, m, x) = (size(&a[0], "the row count")?, size(&a[1], "the column count")?, a[2].as_num()?);
            holds(n, m)?;
            Ok(value(Mat::from_fn(n, m, |_, _| x)))
        }),
        ("shape", |_, a| {
            let m = mat(&a[0])?;
            Ok(Value::Tuple(std::rc::Rc::new(vec![count(m.nrows()), count(m.ncols())])))
        }),
        ("rows", |_, a| {
            let m = mat(&a[0])?;
            Ok(Value::list((0..m.nrows()).map(|i| row(m, i)).collect()))
        }),
        ("at", |_, a| {
            let m = mat(&a[0])?;
            Ok(Value::Num(m[(index(&a[1], m.nrows(), "row")?, index(&a[2], m.ncols(), "column")?)]))
        }),
        ("row", |_, a| {
            let m = mat(&a[0])?;
            Ok(row(m, index(&a[1], m.nrows(), "row")?))
        }),
        ("column", |_, a| {
            let m = mat(&a[0])?;
            let j = index(&a[1], m.ncols(), "column")?;
            Ok(Value::nums((0..m.nrows()).map(|i| m[(i, j)]).collect()))
        }),
        ("add", |_, a| elementwise(a, "add", |x, y| x + y)),
        ("sub", |_, a| elementwise(a, "subtract", |x, y| x - y)),
        ("scale", |_, a| {
            let (m, k) = (mat(&a[0])?, a[1].as_num()?);
            Ok(value(Mat::from_fn(m.nrows(), m.ncols(), |i, j| m[(i, j)] * k)))
        }),
        ("mul", |_, a| {
            let (m, n) = (mat(&a[0])?, mat(&a[1])?);
            if m.ncols() != n.nrows() {
                return fail(format!("cannot multiply {} by {}, the inner sizes differ", shape(m), shape(n)));
            }
            holds(m.nrows(), n.ncols())?;
            Ok(value(m * n))
        }),
        ("apply", |_, a| {
            let m = mat(&a[0])?;
            let v = vector(&a[1], m.ncols(), "column")?;
            Ok(Value::nums(list(&(m * v))))
        }),
        ("transpose", |_, a| Ok(value(mat(&a[0])?.transpose().to_owned()))),
        ("trace", |_, a| {
            let m = square(&a[0], "a trace")?;
            Ok(Value::Num((0..m.nrows()).map(|i| m[(i, i)]).sum()))
        }),
        ("norm", |_, a| Ok(Value::Num(mat(&a[0])?.norm_l2()))),
        ("det", |_, a| Ok(Value::Num(square(&a[0], "a determinant")?.determinant()))),
        ("rank", |_, a| {
            let m = mat(&a[0])?;
            let s = singular_values(m)?;
            let floor = s[0] * f64::EPSILON * m.nrows().max(m.ncols()) as f64;
            Ok(count(s.iter().filter(|x| **x > floor).count()))
        }),
        ("condition", |_, a| {
            let s = singular_values(mat(&a[0])?)?;
            let least = s[s.len() - 1];
            if least == 0.0 { fail("a singular matrix has no condition number") } else { Ok(Value::Num(s[0] / least)) }
        }),
        ("inverse", |_, a| Ok(value(invertible(&a[0])?.inverse()))),
        ("solve", |_, a| {
            let lu = invertible(&a[0])?;
            let b = vector(&a[1], mat(&a[0])?.nrows(), "row")?;
            Ok(Value::nums(list(&lu.solve(b))))
        }),
        ("solve_all", |_, a| {
            let lu = invertible(&a[0])?;
            let (m, b) = (mat(&a[0])?, mat(&a[1])?);
            if m.nrows() != b.nrows() {
                return fail(format!("cannot solve {} against {}, the row counts differ", shape(m), shape(b)));
            }
            Ok(value(lu.solve(b)))
        }),
        ("least_squares", |_, a| {
            let m = mat(&a[0])?;
            let b = vector(&a[1], m.nrows(), "row")?;
            let names: Vec<String> = (0..m.ncols()).map(|j| format!("column {j}")).collect();
            Ok(Value::nums(least_squares(m, &b, &names)?.beta))
        }),
        ("cholesky", |_, a| {
            let m = symmetric(&a[0], "a Cholesky factor")?;
            match m.llt(Side::Lower) {
                Ok(f) => Ok(value(f.L().to_owned())),
                Err(_) => fail("a Cholesky factor needs a positive definite matrix, and this one is not"),
            }
        }),
        ("qr", |_, a| {
            let f = mat(&a[0])?.qr();
            Ok(record(&["q", "r"], vec![value(f.compute_thin_Q()), value(f.thin_R().to_owned())]))
        }),
        ("svd", |_, a| {
            let (u, s, v) = svd(mat(&a[0])?)?;
            Ok(record(&["u", "s", "v"], vec![value(u), Value::nums(s), value(v)]))
        }),
        ("eigen", |_, a| {
            let m = symmetric(&a[0], "eigen")?;
            let n = m.nrows();
            let f = m.self_adjoint_eigen(Side::Lower).map_err(|_| Error::new("the eigenvalues did not converge", 0))?;
            let values = (0..n).map(|i| f.S()[n - 1 - i]).collect();
            let mut vectors = Mat::from_fn(n, n, |i, j| f.U()[(i, n - 1 - j)]);
            settle_signs(&mut vectors, None);
            Ok(record(&["values", "vectors"], vec![Value::nums(values), value(vectors)]))
        }),
    ],
};

/// Dense, column by column.
pub struct Matrix(pub Mat<f64>);

impl Object for Matrix {
    fn type_name(&self) -> &str {
        "Matrix"
    }

    /// Rows of right-aligned columns, cut short when the matrix is large.
    fn present(&self) -> String {
        const MOST: usize = 10;
        let m = &self.0;
        let (rows, cols) = (m.nrows().min(MOST), m.ncols().min(MOST));
        let cells: Vec<Vec<String>> =
            (0..cols).map(|j| (0..rows).map(|i| brief(m[(i, j)])).collect()).collect();
        let widths: Vec<usize> = cells.iter().map(|c| c.iter().map(String::len).max().unwrap_or(0)).collect();
        let mut out = format!("matrix {}", shape(m));
        for i in 0..rows {
            out.push_str("\n ");
            for (column, w) in cells.iter().zip(&widths) {
                out.push_str(&format!(" {:>w$}", column[i]));
            }
            if m.ncols() > cols {
                out.push_str(" ...");
            }
        }
        if m.nrows() > rows {
            out.push_str("\n  ...");
        }
        out
    }

    fn attr(&self, _name: &str) -> Option<Value> {
        None
    }

    fn method(&self, _host: &mut dyn Host, name: &str, _args: &[Value]) -> Result<Value> {
        fail(format!("Matrix has no method '{name}'"))
    }

    fn equals(&self, other: &dyn Object) -> bool {
        other.as_any().downcast_ref::<Matrix>().is_some_and(|o| o.0 == self.0)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Six significant digits.
pub fn brief(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let size = x.abs().log10().floor();
    if !(-5.0..15.0).contains(&size) {
        let text = format!("{x:.5e}");
        let (digits, power) = text.split_once('e').unwrap_or((&text, "0"));
        return format!("{}e{power}", trim_zeros(digits));
    }
    let places = (5.0 - size).max(0.0) as usize;
    trim_zeros(&format!("{x:.places$}")).to_string()
}

fn trim_zeros(text: &str) -> &str {
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { text }
}

fn value(m: Mat<f64>) -> Value {
    Value::object(Matrix(m))
}

fn mat(v: &Value) -> Result<&Mat<f64>> {
    v.downcast::<Matrix>().map(|m| &m.0)
}

fn count(n: usize) -> Value {
    Value::Num(n as f64)
}

fn shape(m: &Mat<f64>) -> String {
    format!("{} x {}", m.nrows(), m.ncols())
}

fn size(v: &Value, what: &str) -> Result<usize> {
    match v.as_count(what)? {
        0 => fail(format!("{what} must be at least 1")),
        n if n > 100_000_000 => fail(format!("{what} is too large, at {n}")),
        n => Ok(n),
    }
}

/// Refuses a matrix past 2 GB before it is asked for.
fn holds(rows: usize, columns: usize) -> Result<()> {
    match rows.saturating_mul(columns) {
        n if n > 1 << 28 => {
            let gigabytes = (n as f64 * 8.0 / 1e9).ceil();
            fail(format!("a {rows} by {columns} matrix takes {gigabytes} GB, and the most one can take is 2 GB"))
        }
        _ => Ok(()),
    }
}

/// A negative index counts from the end, as it does on a list.
fn index(v: &Value, n: usize, what: &str) -> Result<usize> {
    let i = v.as_num()?;
    let at = if i < 0.0 { i + n as f64 } else { i };
    if at.fract() == 0.0 && at >= 0.0 && at < n as f64 {
        Ok(at as usize)
    } else {
        fail(format!("{what} {i} is out of range, the matrix has {n}"))
    }
}

fn row(m: &Mat<f64>, i: usize) -> Value {
    Value::nums((0..m.ncols()).map(|j| m[(i, j)]).collect())
}

fn list(column: &Mat<f64>) -> Vec<f64> {
    (0..column.nrows()).map(|i| column[(i, 0)]).collect()
}

/// Rows of one length, every entry finite.
pub fn from_rows(v: &Value) -> Result<Mat<f64>> {
    let rows = v.to_values()?.iter().map(Value::to_nums).collect::<Result<Vec<_>>>()?;
    let width = rows.first().map_or(0, Vec::len);
    if width == 0 {
        return fail("a matrix needs at least one row and one column");
    }
    if let Some((i, r)) = rows.iter().enumerate().find(|(_, r)| r.len() != width) {
        return fail(format!("the rows of a matrix have one length, and row {i} has {} where row 0 has {width}", r.len()));
    }
    if let Some((i, j)) = rows.iter().enumerate().find_map(|(i, r)| r.iter().position(|x| !x.is_finite()).map(|j| (i, j))) {
        return fail(format!("the entry at row {i}, column {j} is not a finite number"));
    }
    Ok(Mat::from_fn(rows.len(), width, |i, j| rows[i][j]))
}

fn vector(v: &Value, n: usize, side: &str) -> Result<Mat<f64>> {
    let xs = v.to_nums()?;
    if xs.len() != n {
        return fail(format!("the matrix has {n} {side}s and the list has {} numbers", xs.len()));
    }
    Ok(Mat::from_fn(n, 1, |i, _| xs[i]))
}

fn elementwise(a: &[Value], verb: &str, f: fn(f64, f64) -> f64) -> Result<Value> {
    let (m, n) = (mat(&a[0])?, mat(&a[1])?);
    if (m.nrows(), m.ncols()) != (n.nrows(), n.ncols()) {
        return fail(format!("cannot {verb} {} and {}, the sizes differ", shape(m), shape(n)));
    }
    Ok(value(Mat::from_fn(m.nrows(), m.ncols(), |i, j| f(m[(i, j)], n[(i, j)]))))
}

fn square<'a>(v: &'a Value, what: &str) -> Result<&'a Mat<f64>> {
    let m = mat(v)?;
    if m.nrows() == m.ncols() { Ok(m) } else { fail(format!("{what} needs a square matrix, and this one is {}", shape(m))) }
}

fn symmetric<'a>(v: &'a Value, what: &str) -> Result<&'a Mat<f64>> {
    let m = square(v, what)?;
    let largest = m.norm_max();
    for j in 0..m.ncols() {
        for i in 0..j {
            if (m[(i, j)] - m[(j, i)]).abs() > 1e-8 * largest {
                return fail(format!("{what} needs a symmetric matrix, and this one differs across the diagonal at {i}, {j}"));
            }
        }
    }
    Ok(m)
}

fn invertible(v: &Value) -> Result<faer::linalg::solvers::PartialPivLu<f64>> {
    let m = square(v, "an inverse or a solution")?;
    let lu = m.partial_piv_lu();
    let pivots: Vec<f64> = (0..m.nrows()).map(|i| lu.U()[(i, i)].abs()).collect();
    let largest = pivots.iter().copied().fold(0.0, f64::max);
    let floor = largest * f64::EPSILON * m.nrows() as f64;
    if pivots.iter().any(|p| *p <= floor || !p.is_finite()) {
        return Err(Error::new("the matrix is singular, so it has no inverse", 0)
            .hint("linalg.least_squares gives the closest answer when the columns are independent"));
    }
    Ok(lu)
}

fn singular_values(m: &Mat<f64>) -> Result<Vec<f64>> {
    m.singular_values().map_err(|_| Error::new("the singular values did not converge", 0))
}

/// The thin decomposition, with largest singular values first.
pub fn svd(m: &Mat<f64>) -> Result<(Mat<f64>, Vec<f64>, Mat<f64>)> {
    let f = m.thin_svd().map_err(|_| Error::new("the singular values did not converge", 0))?;
    let s = (0..m.nrows().min(m.ncols())).map(|i| f.S()[i]).collect();
    let (mut u, mut v) = (f.U().to_owned(), f.V().to_owned());
    settle_signs(&mut v, Some(&mut u));
    Ok((u, s, v))
}

/// A singular vector is only known up to its sign. Making the largest entry
/// positive gives every run and every machine the same answer.
fn settle_signs(vectors: &mut Mat<f64>, mut partner: Option<&mut Mat<f64>>) {
    for j in 0..vectors.ncols() {
        let largest = (0..vectors.nrows()).map(|i| vectors[(i, j)]).fold(0.0_f64, |a, b| {
            // Entries that tie but for rounding keep the first one's sign.
            if b.abs() > a.abs() * (1.0 + 1e-9) { b } else { a }
        });
        if largest < 0.0 {
            (0..vectors.nrows()).for_each(|i| vectors[(i, j)] *= -1.0);
            if let Some(p) = partner.as_deref_mut() {
                (0..p.nrows()).for_each(|i| p[(i, j)] *= -1.0);
            }
        }
    }
}

pub struct LeastSquares {
    pub beta: Vec<f64>,
    /// The inverse of X'X, whose diagonal gives the standard errors.
    pub unscaled: Vec<Vec<f64>>,
}

/// Minimises |Xb - y| by QR. A column the ones before it already determine is
/// refused by name.
pub fn least_squares(x: &Mat<f64>, y: &Mat<f64>, names: &[String]) -> Result<LeastSquares> {
    let (n, p) = (x.nrows(), x.ncols());
    if n < p {
        return fail(format!("{p} coefficients need at least {p} observations, and there are {n}"));
    }
    let f = x.qr();
    let r = f.thin_R();
    for j in 0..p {
        let length = x.col(j).norm_l2();
        if length == 0.0 {
            return fail(format!("'{}' is 0 throughout, so it has no coefficient", names[j]));
        }
        if r[(j, j)].abs() <= 1e-7 * length {
            return fail(format!("'{}' is a combination of the terms before it, so it has no coefficient of its own", names[j]));
        }
    }
    let solved = f.solve_lstsq(y);
    let mut inverse = vec![vec![0.0; p]; p];
    for j in 0..p {
        for i in (0..=j).rev() {
            let known: f64 = (i + 1..=j).map(|k| r[(i, k)] * inverse[k][j]).sum();
            inverse[i][j] = (if i == j { 1.0 } else { 0.0 } - known) / r[(i, i)];
        }
    }
    let unscaled = (0..p)
        .map(|i| (0..p).map(|j| (i.max(j)..p).map(|k| inverse[i][k] * inverse[j][k]).sum()).collect())
        .collect();
    Ok(LeastSquares { beta: (0..p).map(|i| solved[(i, 0)]).collect(), unscaled })
}

/// Solves a small symmetric positive definite system and returns the solution
/// with the inverse, or None when the system is singular.
pub fn solve_definite(a: &[Vec<f64>], b: &[f64]) -> Option<(Vec<f64>, Vec<Vec<f64>>)> {
    let n = b.len();
    // Scaling to a unit diagonal lets one tolerance judge covariates measured
    // in different units.
    let scale: Vec<f64> = (0..n).map(|i| a[i][i].sqrt()).collect();
    if scale.iter().any(|s| *s <= 0.0 || !s.is_finite()) {
        return None;
    }
    let m = Mat::from_fn(n, n, |i, j| a[i][j] / (scale[i] * scale[j]));
    let f = m.llt(Side::Lower).ok()?;
    if (0..n).any(|i| f.L()[(i, i)] < 1e-7) {
        return None;
    }
    let x = f.solve(Mat::from_fn(n, 1, |i, _| b[i] / scale[i]));
    let inverse = f.inverse();
    Some((
        (0..n).map(|i| x[(i, 0)] / scale[i]).collect(),
        (0..n).map(|i| (0..n).map(|j| inverse[(i, j)] / (scale[i] * scale[j])).collect()).collect(),
    ))
}

#[cfg(test)]
mod tests {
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

    fn matrix(rows: &[&[f64]]) -> Value {
        call("matrix", &[Value::list(rows.iter().map(|r| Value::nums(r.to_vec())).collect())]).unwrap()
    }

    fn part(v: &Value, name: &str) -> Value {
        let Value::Record(r) = v else { panic!("not a record") };
        r.get(name).unwrap()
    }

    #[track_caller]
    fn near(got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len());
        got.iter().zip(want).for_each(|(g, w)| assert!((g - w).abs() < 1e-12 * w.abs().max(1.0), "got {g}, want {w}"));
    }

    fn entries(v: &Value) -> Vec<f64> {
        let m = mat(v).unwrap();
        (0..m.nrows()).flat_map(|i| (0..m.ncols()).map(move |j| m[(i, j)])).collect()
    }

    /// From Strang, Introduction to Linear Algebra. The second
    /// difference matrix has eigenvalues 2 - 2 cos(k pi / (n + 1)).
    #[test]
    fn a_matrix_too_big_to_hold_is_refused() {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let n = |x: f64| Value::Num(x);
            let tall = call("fill", &[n(1e5), n(1.0), n(1.0)]).unwrap();
            let wide = call("transpose", std::slice::from_ref(&tall)).unwrap();
            let _ = done.send(
                [
                    call("identity", &[n(1e6)]),
                    call("fill", &[n(65536.0), n(65536.0), n(1e15)]),
                    call("mul", &[tall, wide]),
                ]
                .map(|r| r.err().expect("too big").message),
            );
        });
        let found = wait.recv_timeout(std::time::Duration::from_secs(10)).expect("the calls end");
        assert_eq!(found[0], "a 1000000 by 1000000 matrix takes 8000 GB, and the most one can take is 2 GB");
        assert!(found[1].contains("65536 by 65536") && found[2].contains("100000 by 100000"));
    }

    #[test]
    fn eigenvalues_of_the_second_difference() {
        let m = matrix(&[&[2.0, -1.0, 0.0], &[-1.0, 2.0, -1.0], &[0.0, -1.0, 2.0]]);
        let e = call("eigen", &[m.clone()]).unwrap();
        let root = 2.0_f64.sqrt();
        near(&part(&e, "values").to_nums().unwrap(), &[2.0 + root, 2.0, 2.0 - root]);
        near(&[call("det", &[m.clone()]).unwrap().as_num().unwrap()], &[4.0]);
        near(&entries(&call("inverse", &[m]).unwrap()), &[0.75, 0.5, 0.25, 0.5, 1.0, 0.5, 0.25, 0.5, 0.75]);
    }

    /// The worked example of a Cholesky factor on Wikipedia.
    #[test]
    fn cholesky_of_a_textbook_matrix() {
        let m = matrix(&[&[4.0, 12.0, -16.0], &[12.0, 37.0, -43.0], &[-16.0, -43.0, 98.0]]);
        near(&entries(&call("cholesky", &[m]).unwrap()), &[2.0, 0.0, 0.0, 6.0, 1.0, 0.0, -8.0, 5.0, 3.0]);
    }

    /// The worked example of a singular value decomposition on Wikipedia,
    /// whose singular values are 3, sqrt 5, 2 and 0.
    #[test]
    fn singular_values_of_a_textbook_matrix() {
        let m = matrix(&[
            &[1.0, 0.0, 0.0, 0.0, 2.0],
            &[0.0, 0.0, 3.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0, 0.0, 0.0],
            &[0.0, 2.0, 0.0, 0.0, 0.0],
        ]);
        let f = call("svd", &[m.clone()]).unwrap();
        near(&part(&f, "s").to_nums().unwrap(), &[3.0, 5.0_f64.sqrt(), 2.0, 0.0]);
        near(&[call("rank", &[m]).unwrap().as_num().unwrap()], &[3.0]);
    }

    /// The worked example of a QR factor on Wikipedia, up to signs.
    #[test]
    fn qr_of_a_textbook_matrix() {
        let m = matrix(&[&[12.0, -51.0, 4.0], &[6.0, 167.0, -68.0], &[-4.0, 24.0, -41.0]]);
        let f = call("qr", &[m.clone()]).unwrap();
        let r: Vec<f64> = entries(&part(&f, "r")).iter().map(|x| x.abs()).collect();
        near(&r, &[14.0, 21.0, 14.0, 0.0, 175.0, 70.0, 0.0, 0.0, 35.0]);
        near(&entries(&call("mul", &[part(&f, "q"), part(&f, "r")]).unwrap()), &entries(&m));
    }

    #[test]
    fn what_has_no_answer_is_an_error() {
        let singular = matrix(&[&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0], &[7.0, 8.0, 9.0]]);
        assert!(call("inverse", &[singular.clone()]).err().unwrap().message.contains("singular"));
        assert!(call("solve", &[singular.clone(), Value::nums(vec![1.0; 3])]).is_err());
        assert!(call("cholesky", &[singular.clone()]).is_err());
        assert!(call("at", &[singular.clone(), Value::Num(3.0), Value::Num(0.0)]).is_err());
        assert!(call("mul", &[singular, matrix(&[&[1.0, 2.0]])]).is_err());
        assert!(call("matrix", &[Value::list(vec![Value::nums(vec![f64::NAN])])]).is_err());
    }

    #[test]
    fn a_matrix_prints_in_columns() {
        let m = matrix(&[&[1.0, -2.5], &[100.0, 1.0 / 3.0]]);
        let m: &Matrix = m.downcast().unwrap();
        assert_eq!(m.present(), "matrix 2 x 2\n    1     -2.5\n  100 0.333333");
        assert_eq!((brief(1.5e-9), brief(123456.7), brief(6.02214e23)), ("1.5e-9".into(), "123457".into(), "6.02214e23".into()));
    }
}
