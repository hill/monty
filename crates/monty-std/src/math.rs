//! The native half of `math`.

pub mod special;

use monty_vm::native::{Host, NativeFn, Package};
use monty_vm::{Error, Result, Value};

pub static PACKAGE: Package = Package {
    name: "math",
    source: include_str!("../packages/math.mt"),
    through: &[],
    natives: &[
        ("pow", (|h, a| binary(h, a, pow)) as NativeFn),
        ("sqrt", |h, a| unary(h, a, sqrt)),
        ("exp", |h, a| unary(h, a, exp)),
        ("log", |h, a| unary(h, a, log)),
        ("log1p", |h, a| unary(h, a, log1p)),
        ("expm1", |h, a| unary(h, a, |x| finite(x.exp_m1(), || format!("expm1({x})")))),
        ("cbrt", |h, a| unary(h, a, |x| Ok(x.cbrt()))),
        ("log2", |h, a| unary(h, a, |x| log(x).map(|_| x.log2()))),
        ("log10", |h, a| unary(h, a, |x| log(x).map(|_| x.log10()))),
        ("hypot", |h, a| binary(h, a, |x, y| Ok(x.hypot(y)))),
        ("radians", |h, a| unary(h, a, |x| Ok(x * std::f64::consts::PI / 180.0))),
        ("degrees", |h, a| unary(h, a, |x| Ok(x * 180.0 / std::f64::consts::PI))),
        // Adding 0 turns -0 into 0.
        ("ceil", |h, a| unary(h, a, |x| Ok(x.ceil() + 0.0))),
        ("tan", |h, a| unary(h, a, |x| circular("tan", x, f64::tan))),
        ("sin", |h, a| unary(h, a, |x| circular("sin", x, f64::sin))),
        ("cos", |h, a| unary(h, a, |x| circular("cos", x, f64::cos))),
        ("asin", |h, a| unary(h, a, |x| arc("asin", x, f64::asin))),
        ("acos", |h, a| unary(h, a, |x| arc("acos", x, f64::acos))),
        ("atan", |h, a| unary(h, a, |x| Ok(x.atan()))),
        ("atan2", |h, a| binary(h, a, |y, x| Ok(y.atan2(x)))),
        ("gamma", |h, a| unary(h, a, gamma)),
        ("lgamma", |h, a| unary(h, a, lgamma)),
        ("digamma", |h, a| unary(h, a, |x| positive("digamma", x).map(|_| special::digamma(x)))),
        ("beta", |h, a| binary(h, a, beta)),
        ("erf", |h, a| unary(h, a, |x| Ok(libm::erf(x)))),
        ("erfc", |h, a| unary(h, a, |x| Ok(libm::erfc(x)))),
        ("erfinv", |h, a| unary(h, a, erfinv)),
        ("comb", |_, a| comb(a)),
        ("factorial", |_, a| factorial(a)),
    ],
};

fn unary(host: &mut dyn Host, args: &[Value], f: impl Fn(f64) -> Result<f64>) -> Result<Value> {
    host.each(&args[..1], &mut |x, _| f(x))
}

fn binary(host: &mut dyn Host, args: &[Value], f: impl Fn(f64, f64) -> Result<f64>) -> Result<Value> {
    host.each(&args[..2], &mut |x, y| f(x, y))
}

fn fail<T>(message: String) -> Result<T> {
    Err(Error::new(message, 0))
}

fn finite(value: f64, call: impl Fn() -> String) -> Result<f64> {
    if value.is_finite() { Ok(value) } else { fail(format!("{} is too large for a number", call())) }
}

fn positive(name: &str, x: f64) -> Result<()> {
    if x > 0.0 { Ok(()) } else { fail(format!("{name}({x}) wants a value above 0")) }
}

fn pow(x: f64, y: f64) -> Result<f64> {
    if (x < 0.0 && y.fract() != 0.0) || (x == 0.0 && y < 0.0) {
        return fail(format!("pow({x}, {y}) has no real answer"));
    }
    finite(x.powf(y), || format!("pow({x}, {y})"))
}

fn sqrt(x: f64) -> Result<f64> {
    if x < 0.0 { fail(format!("sqrt({x}) has no real answer")) } else { Ok(x.sqrt()) }
}

fn exp(x: f64) -> Result<f64> {
    finite(x.exp(), || format!("exp({x})"))
}

fn log(x: f64) -> Result<f64> {
    if x > 0.0 { Ok(x.ln()) } else { fail(format!("log({x}) is undefined")) }
}

fn log1p(x: f64) -> Result<f64> {
    if x > -1.0 { Ok(x.ln_1p()) } else { fail(format!("log1p({x}) is undefined")) }
}

fn circular(name: &str, x: f64, f: fn(f64) -> f64) -> Result<f64> {
    if x.is_finite() { Ok(f(x)) } else { fail(format!("{name}({x}) is undefined")) }
}

fn arc(name: &str, x: f64, f: fn(f64) -> f64) -> Result<f64> {
    if (-1.0..=1.0).contains(&x) { Ok(f(x)) } else { fail(format!("{name}({x}) wants a value from -1 to 1")) }
}

fn is_pole(x: f64) -> bool {
    x <= 0.0 && x.fract() == 0.0
}

fn gamma(x: f64) -> Result<f64> {
    if is_pole(x) {
        return fail(format!("gamma({x}) is undefined"));
    }
    finite(libm::tgamma(x), || format!("gamma({x})"))
}

fn lgamma(x: f64) -> Result<f64> {
    if is_pole(x) {
        return fail(format!("lgamma({x}) is undefined"));
    }
    finite(special::lgamma(x), || format!("lgamma({x})"))
}

fn beta(a: f64, b: f64) -> Result<f64> {
    if !(a > 0.0 && b > 0.0) {
        return fail(format!("beta({a}, {b}) wants two values above 0"));
    }
    finite(special::lbeta(a, b).exp(), || format!("beta({a}, {b})"))
}

fn erfinv(x: f64) -> Result<f64> {
    if x.abs() < 1.0 { Ok(special::erfinv(x)) } else { fail(format!("erfinv({x}) wants a value between -1 and 1")) }
}

fn comb(args: &[Value]) -> Result<Value> {
    let n = args[0].as_count("the n in comb")? as f64;
    let k = args[1].as_count("the k in comb")? as f64;
    finite(special::comb(n, k), || format!("comb({n}, {k})")).map(Value::Num)
}

fn factorial(args: &[Value]) -> Result<Value> {
    let n = args[0].as_count("the n in factorial")?;
    let product = (2..=n.min(171)).fold(1.0, |acc, k| acc * k as f64);
    finite(product, || format!("factorial({n})")).map(Value::Num)
}

#[cfg(test)]
mod tests {
    use super::special::*;

    #[track_caller]
    fn near(got: f64, want: f64, rel: f64) {
        assert!((got - want).abs() <= rel * want.abs().max(1e-300), "got {got:e}, want {want:e}");
    }

    /// Abramowitz and Stegun, tables 6.1, 6.3 and 7.1.
    #[test]
    fn matches_abramowitz_and_stegun() {
        near(libm::tgamma(1.5), 0.886_226_925_452_758, 1e-14);
        near(digamma(1.0), -0.577_215_664_901_532_9, 1e-14);
        near(trigamma(1.0), std::f64::consts::PI.powi(2) / 6.0, 1e-14);
        near(libm::erf(1.0), 0.842_700_792_949_715, 1e-14);
        near(libm::erfc(2.0), 0.004_677_734_981_047_266, 1e-13);
    }

    #[test]
    fn erfinv_undoes_erf() {
        for x in [1e-12, 0.01, 0.3, 0.5, 0.9, 0.999, 1.0 - 1e-12] {
            near(libm::erf(erfinv(x)), x, 1e-15);
            assert_eq!(erfinv(-x), -erfinv(x));
        }
        // scipy.special.erfinv(0.5)
        near(erfinv(0.5), 0.476_936_276_204_469_9, 1e-14);
    }

    /// Pascal's triangle, and Python's math.comb for the large ones.
    #[test]
    fn combinations_are_exact() {
        assert_eq!(comb(5.0, 2.0), 10.0);
        assert_eq!(comb(52.0, 5.0), 2_598_960.0);
        assert_eq!(comb(3.0, 4.0), 0.0);
        assert_eq!(comb(1e6, 1.0), 1e6);
        near(comb(1e15, 12.0), 2.087675698786672e171, 1e-13);
        near(lbeta(1e15, 0.5).exp(), 5.604991216397929e-8, 1e-14);
        near(comb(1000.0, 500.0), 2.702_882_409_454_365_7e299, 1e-11);
    }
}
