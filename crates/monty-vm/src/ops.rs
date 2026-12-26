//! What the operators mean.

use crate::cycle::Trail;
use crate::machine::Machine;
use crate::value::{Col, Json, List, Object};
use crate::trace::{spoil, untraceable};
use crate::{Error, Result, Value};
use monty_syntax::ast::BinOp;
use std::cmp::Ordering;
use std::rc::Rc;

/// One side of an operator that runs over many values.
pub enum Side {
    One(Value),
    Many(Col),
}

impl Side {
    pub fn len(&self) -> Option<usize> {
        match self {
            Side::One(_) => None,
            Side::Many(c) => Some(c.len()),
        }
    }

    pub fn at(&self, i: usize) -> Value {
        match self {
            Side::One(v) => v.clone(),
            Side::Many(c) => c.at(i),
        }
    }

    pub fn of(v: &Value) -> Side {
        match v {
            Value::Col(c) => Side::Many((**c).clone()),
            v => Side::One(v.clone()),
        }
    }

    fn nums(&self) -> Option<Nums<'_>> {
        match self {
            Side::One(Value::Num(n)) => Some(Nums::One(*n)),
            Side::Many(Col::Num(v)) => Some(Nums::Many(v)),
            _ => None,
        }
    }
}

enum Nums<'a> {
    One(f64),
    Many(&'a [f64]),
}

fn zip<T>(a: &Nums, b: &Nums, mut f: impl FnMut(f64, f64) -> T) -> Vec<T> {
    match (a, b) {
        (Nums::Many(a), Nums::Many(b)) => a.iter().zip(*b).map(|(x, y)| f(*x, *y)).collect(),
        (Nums::Many(a), Nums::One(y)) => a.iter().map(|x| f(*x, *y)).collect(),
        (Nums::One(x), Nums::Many(b)) => b.iter().map(|y| f(*x, *y)).collect(),
        (Nums::One(x), Nums::One(y)) => vec![f(*x, *y)],
    }
}

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

/// The remainder, with the sign of the divisor.
#[inline(always)]
pub fn rem(x: f64, y: f64) -> f64 {
    let m = x % y;
    if m == 0.0 {
        return 0f64.copysign(y);
    }
    if (m < 0.0) != (y < 0.0) { m + y } else { m }
}

/// Whether two values are the same. A bool is never a number.
pub fn eq(a: &Value, b: &Value) -> bool {
    same(a, b, &mut Trail::default())
}

fn same(a: &Value, b: &Value, trail: &mut Trail) -> bool {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) | (Value::Dur(x), Value::Dur(y)) => x == y,
        (Value::Sym(_), _) | (_, Value::Sym(_)) => {
            spoil();
            false
        }
        (Value::Str(x), Value::Str(y)) => Rc::ptr_eq(x, y) || x.as_str() == y.as_str(),
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Nil, Value::Nil) | (Value::Missing, Value::Missing) => true,
        (Value::List(x), Value::List(y)) => {
            if Rc::ptr_eq(x, y) || trail.again(x, y) {
                return true;
            }
            match (&*x.borrow(), &*y.borrow()) {
                (List::Nums(x), List::Nums(y)) => x == y,
                (x, y) => x.len() == y.len() && (0..x.len()).all(|i| same(&at(x, i), &at(y, i), trail)),
            }
        }
        (Value::Tuple(x), Value::Tuple(y)) => x.len() == y.len() && x.iter().zip(y.iter()).all(|(x, y)| same(x, y, trail)),
        (Value::Record(x), Value::Record(y)) => {
            if Rc::ptr_eq(x, y) || trail.again(x, y) {
                return true;
            }
            let (u, v) = (x.values.borrow(), y.values.borrow());
            if Rc::ptr_eq(&x.shape, &y.shape) {
                return u.iter().zip(v.iter()).all(|(x, y)| same(x, y, trail));
            }
            let field = |(name, value): (&Rc<str>, &Value)| {
                y.shape.index(name).is_some_and(|i| same(value, &v[i], trail))
            };
            u.len() == v.len() && x.shape.names.iter().zip(u.iter()).all(field)
        }
        (Value::Map(x), Value::Map(y)) => {
            if trail.again(x, y) {
                return true;
            }
            let (x, y) = (x.borrow(), y.borrow());
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w, trail)))
        }
        (Value::Set(x), Value::Set(y)) => {
            let (x, y) = (x.borrow(), y.borrow());
            x.len() == y.len() && x.iter().all(|k| y.contains(k))
        }
        (Value::Json(x), Value::Json(y)) => json_eq(x, y),
        (Value::Table(x), Value::Table(y)) => {
            if trail.again(x, y) {
                return true;
            }
            let (x, y) = (x.borrow(), y.borrow());
            if x.is_empty() || y.is_empty() {
                return x.len() == y.len();
            }
            let col = |(name, c): (&Rc<str>, &Col)| y.shape.index(name).is_some_and(|i| col_eq(c, &y.cols[i], trail));
            x.cols.len() == y.cols.len() && x.shape.names.iter().zip(&x.cols).all(col)
        }
        (Value::Col(x), Value::Col(y)) => col_eq(x, y, trail),
        (Value::Dist(x), Value::Dist(y)) => Rc::ptr_eq(x, y),
        (Value::Fn(x), Value::Fn(y)) => Rc::ptr_eq(x, y),
        (Value::Builtin(x), Value::Builtin(y)) => std::ptr::eq(*x, *y),
        (Value::Native(x), Value::Native(y)) => Rc::ptr_eq(x, y),
        (Value::Object(x), Value::Object(y)) => {
            let other: &dyn Object = &***y;
            Rc::ptr_eq(x, y) || x.equals(other)
        }
        _ => false,
    }
}

fn at(l: &List, i: usize) -> Value {
    l.get(i).unwrap_or(Value::Nil)
}

fn col_eq(x: &Col, y: &Col, trail: &mut Trail) -> bool {
    match (x, y) {
        (Col::Num(x), Col::Num(y)) => x == y,
        (Col::Bool(x), Col::Bool(y)) => x == y,
        _ => x.len() == y.len() && x.iter().zip(y.iter()).all(|(x, y)| same(&x, &y, trail)),
    }
}

fn json_eq(x: &Json, y: &Json) -> bool {
    match (x, y) {
        (Json::Number(x), Json::Number(y)) => x.as_f64() == y.as_f64(),
        (Json::Array(x), Json::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| json_eq(x, y)),
        (Json::Object(x), Json::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        (x, y) => x == y,
    }
}

/// How two values stand in order, or None when they have none between them.
/// A nan sorts after every number, so that a sort always has an answer.
pub fn order(a: &Value, b: &Value) -> Option<Ordering> {
    let numeric = |v: &Value| match v {
        Value::Num(n) | Value::Dur(n) => Some(*n),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    };
    if matches!(a, Value::Sym(_)) || matches!(b, Value::Sym(_)) {
        spoil();
    }
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => Some(x.as_str().cmp(y.as_str())),
        (Value::Tuple(x), Value::Tuple(y)) => orders(x.iter().cloned(), y.iter().cloned()),
        (Value::List(x), Value::List(y)) => orders(x.borrow().to_values().into_iter(), y.borrow().to_values().into_iter()),
        _ => {
            let (x, y) = (numeric(a)?, numeric(b)?);
            Some(x.partial_cmp(&y).unwrap_or_else(|| x.is_nan().cmp(&y.is_nan())))
        }
    }
}

fn orders(mut x: impl Iterator<Item = Value>, mut y: impl Iterator<Item = Value>) -> Option<Ordering> {
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Some(Ordering::Equal),
            (None, _) => return Some(Ordering::Less),
            (_, None) => return Some(Ordering::Greater),
            (Some(a), Some(b)) => match order(&a, &b)? {
                Ordering::Equal => {}
                settled => return Some(settled),
            },
        }
    }
}

fn holds(op: BinOp, o: Ordering) -> bool {
    match op {
        BinOp::Lt => o.is_lt(),
        BinOp::Le => o.is_le(),
        BinOp::Gt => o.is_gt(),
        _ => o.is_ge(),
    }
}

/// `x ** y`, when that is a real number.
fn pow(x: f64, y: f64) -> Option<f64> {
    if y == 2.0 {
        return Some(x * x);
    }
    let v = x.powf(y);
    let lost = v.is_nan() && !x.is_nan() && !y.is_nan();
    let divides_by_nothing = x == 0.0 && y < 0.0;
    (!lost && !divides_by_nothing).then_some(v)
}

fn is_arithmetic(op: BinOp) -> bool {
    matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem | BinOp::Pow)
}

impl Machine {
    /// Sorts by keys, keeping the order of equals whichever way it runs.
    pub(crate) fn sorted(&mut self, keys: &[Value], desc: bool) -> Result<Vec<usize>> {
        let mut spots: Vec<usize> = (0..keys.len()).collect();
        for k in keys.iter().skip(1) {
            if order(&keys[0], k).is_none() {
                let (a, b) = (self.pretty(&keys[0]), self.pretty(k));
                return err(format!("cannot compare {a} and {b}"));
            }
        }
        // A pair deep inside two tuples can still have no order. It counts
        // as a tie while the sort runs and stops the program after.
        let mut clash = None;
        spots.sort_by(|a, b| {
            let o = order(&keys[*a], &keys[*b]).unwrap_or_else(|| {
                clash = Some((*a, *b));
                Ordering::Equal
            });
            if desc { o.reverse() } else { o }
        });
        if let Some((a, b)) = clash {
            let (a, b) = (self.pretty(&keys[a]), self.pretty(&keys[b]));
            return err(format!("cannot compare {a} and {b}"));
        }
        Ok(spots)
    }

    pub(crate) fn truthy(&mut self, v: &Value) -> Result<bool> {
        match v {
            Value::Bool(b) => Ok(*b),
            Value::Dist(d) => {
                let shown = self.dist_text(d);
                Err(Error::new(format!("branching on a distribution ({shown}) without a confidence level"), 0)
                    .hint("if p(d) > 0.9 { } or if (d) @ 0.9 { }"))
            }
            v => {
                if let Some(e) = self.perceived(v) {
                    return Err(e);
                }
                let shown = self.pretty(v);
                err(format!("condition must be a bool, found {shown}"))
            }
        }
    }

    fn cannot<T>(&mut self, op: BinOp, a: &Value, b: &Value) -> Result<T> {
        let (a, b) = (self.pretty(a), self.pretty(b));
        err(format!("cannot {} {a} and {b}", op.source()))
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn binary(&mut self, op: BinOp, a: &Value, b: &Value) -> Result<Value> {
        if op != BinOp::In && (matches!(a, Value::Col(_)) || matches!(b, Value::Col(_))) {
            return self.columns(op, a, b);
        }
        match op {
            BinOp::At => return self.at_confidence(a, b),
            BinOp::Like => return self.likeness(a, b),
            BinOp::In => {
                return match self.within_media(a, b)? {
                    Some(v) => Ok(v),
                    None => self.contains(a, b).map(Value::Bool),
                };
            }
            BinOp::To => return self.estimate(a, b),
            BinOp::Bar if matches!(a, Value::Dist(_)) || matches!(b, Value::Dist(_) | Value::Bool(_)) => return self.given(a, b),
            BinOp::Bar | BinOp::BitAnd | BinOp::BitXor | BinOp::Shl | BinOp::Shr => return self.bitwise(op, a, b),
            _ => {}
        }
        if matches!(a, Value::Dist(_)) || matches!(b, Value::Dist(_)) {
            // Whether there is a distribution at all is not uncertain.
            if matches!(op, BinOp::Eq | BinOp::Ne) && (matches!(a, Value::Missing) || matches!(b, Value::Missing)) {
                return Ok(Value::Bool(op == BinOp::Ne));
            }
            return self.lift2(op, a, b);
        }
        self.plain(op, a, b)
    }

    /// An operator on two values that are not many values each.
    pub(crate) fn plain(&mut self, op: BinOp, a: &Value, b: &Value) -> Result<Value> {
        if matches!(a, Value::Sym(_)) || matches!(b, Value::Sym(_)) {
            return self.trace_binary(op, a, b);
        }
        if is_arithmetic(op) {
            return self.arithmetic(op, a, b);
        }
        match op {
            BinOp::Eq => Ok(Value::Bool(eq(a, b))),
            BinOp::Ne => Ok(Value::Bool(!eq(a, b))),
            BinOp::And => Ok(Value::Bool(self.truthy(a)? && self.truthy(b)?)),
            BinOp::Or => Ok(Value::Bool(self.truthy(a)? || self.truthy(b)?)),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                if let (Value::Num(x), Value::Num(y)) = (a, b) {
                    return Ok(Value::Bool(match op {
                        BinOp::Lt => x < y,
                        BinOp::Le => x <= y,
                        BinOp::Gt => x > y,
                        _ => x >= y,
                    }));
                }
                match order(a, b) {
                    Some(o) => Ok(Value::Bool(holds(op, o))),
                    None => {
                        let (a, b) = (self.pretty(a), self.pretty(b));
                        err(format!("cannot compare {a} and {b}"))
                    }
                }
            }
            _ => self.cannot(op, a, b),
        }
    }

    fn arithmetic(&mut self, op: BinOp, a: &Value, b: &Value) -> Result<Value> {
        match (a, b) {
            (Value::Num(x), Value::Num(y)) => {
                if *y == 0.0 && matches!(op, BinOp::Div | BinOp::Rem) {
                    return err("division by zero");
                }
                Ok(Value::Num(match op {
                    BinOp::Add => x + y,
                    BinOp::Sub => x - y,
                    BinOp::Mul => x * y,
                    BinOp::Div => x / y,
                    BinOp::Pow => match pow(*x, *y) {
                        Some(v) => v,
                        None => return err(format!("{} ** {} has no real answer", self.pretty(a), self.pretty(b))),
                    },
                    _ => rem(*x, *y),
                }))
            }
            (Value::Dur(x), Value::Dur(y)) => match op {
                BinOp::Add => Ok(Value::Dur(x + y)),
                BinOp::Sub => Ok(Value::Dur(x - y)),
                BinOp::Div if *y == 0.0 => err("division by zero"),
                BinOp::Div => Ok(Value::Num(x / y)),
                _ => self.cannot(op, a, b),
            },
            (Value::Dur(x), Value::Num(y)) if op == BinOp::Div => {
                if *y == 0.0 { err("division by zero") } else { Ok(Value::Dur(x / y)) }
            }
            (Value::Dur(x), Value::Num(y)) | (Value::Num(x), Value::Dur(y)) if op == BinOp::Mul => {
                Ok(Value::Dur(x * y))
            }
            (Value::Str(x), Value::Str(y)) if op == BinOp::Add => {
                let mut out = String::with_capacity(x.as_str().len() + y.as_str().len());
                out.push_str(x.as_str());
                out.push_str(y.as_str());
                Ok(Value::str(out))
            }
            (Value::List(x), Value::List(y)) if op == BinOp::Add => {
                if let (List::Nums(x), List::Nums(y)) = (&*x.borrow(), &*y.borrow()) {
                    return Ok(Value::nums([&x[..], y].concat()));
                }
                let mut out = x.borrow().to_values();
                out.extend(y.borrow().to_values());
                Ok(Value::list(out))
            }
            _ => self.cannot(op, a, b),
        }
    }

    fn bitwise(&mut self, op: BinOp, a: &Value, b: &Value) -> Result<Value> {
        let (x, y) = (self.bits(op.source(), a)?, self.bits(op.source(), b)?);
        if matches!(op, BinOp::Shl | BinOp::Shr) {
            if y < 0 {
                let shown = self.pretty(b);
                return err(format!("{} wants a shift of 0 or more, got {shown}", op.source()));
            }
            let by = 2f64.powi(y.min(i32::MAX as i128) as i32);
            return Ok(Value::Num(match op {
                BinOp::Shl if x == 0 => 0.0,
                BinOp::Shl => x as f64 * by,
                _ => (x as f64 / by).floor(),
            }));
        }
        let bits = match op {
            BinOp::Bar => x | y,
            BinOp::BitAnd => x & y,
            _ => x ^ y,
        };
        Ok(Value::Num(bits as f64))
    }

    /// A number as the bits it stands for. A fraction has none, so it is
    /// refused and not rounded into one.
    pub(crate) fn bits(&mut self, op: &str, v: &Value) -> Result<i128> {
        match v {
            Value::Num(n) if n.fract() == 0.0 && n.abs() < 1e38 => Ok(*n as i128),
            v => {
                let shown = self.pretty(v);
                err(format!("{op} wants whole numbers, got {shown}"))
            }
        }
    }

    fn at_confidence(&mut self, v: &Value, level: &Value) -> Result<Value> {
        let level_ok = match level {
            Value::Num(n) if (0.0..=1.0).contains(n) => *n,
            _ => return err("the right side of @ must be a number between 0 and 1"),
        };
        match v {
            Value::Bool(b) => Ok(Value::Bool(*b)),
            Value::Dist(_) => Ok(Value::Bool(self.prob(v)? >= level_ok)),
            Value::List(l) => {
                let items = l.borrow().to_values();
                let mut out = vec![];
                for item in items {
                    if let Value::Bool(true) = self.at_confidence(&item, level)? {
                        out.push(item);
                    }
                }
                Ok(Value::list(out))
            }
            v => {
                if let Some(clears) = self.clears(v, level_ok) {
                    return Ok(Value::Bool(clears));
                }
                let shown = self.pretty(v);
                err(format!("@ wants evidence on its left, found {shown}"))
            }
        }
    }

    fn contains(&mut self, item: &Value, container: &Value) -> Result<bool> {
        match container {
            Value::List(l) => Ok(match (&*l.borrow(), item) {
                (List::Nums(v), Value::Num(n)) => v.contains(n),
                (List::Nums(_), _) => false,
                (List::Any(v), item) => v.iter().any(|x| eq(item, x)),
            }),
            Value::Col(c) => Ok(c.iter().any(|x| eq(item, &x))),
            Value::Str(s) => match item {
                Value::Str(part) => Ok(s.as_str().contains(part.as_str())),
                item => {
                    let part = self.pretty(item);
                    Ok(s.as_str().contains(&part))
                }
            },
            Value::Record(r) => Ok(matches!(item, Value::Str(s) if r.shape.index(s.as_str()).is_some())),
            Value::Map(m) => Ok(m.borrow().contains_key(&self.key(item)?)),
            Value::Set(s) => Ok(s.borrow().contains(&self.key(item)?)),
            v => {
                let shown = self.pretty(v);
                err(format!("'in' cannot search {shown}"))
            }
        }
    }

    fn columns(&mut self, op: BinOp, a: &Value, b: &Value) -> Result<Value> {
        let (x, y) = (Side::of(a), Side::of(b));
        same_length(&x, &y)?;
        Ok(Value::Col(Rc::new(self.lift(op, &x, &y)?)))
    }

    /// An operator over each pair of values. A lone value pairs with every
    /// one on the other side.
    pub(crate) fn lift(&mut self, op: BinOp, x: &Side, y: &Side) -> Result<Col> {
        if let (Some(a), Some(b)) = (x.nums(), y.nums()) {
            let nums = |v| Ok(Col::Num(Rc::new(v)));
            let bools = |v| Ok(Col::Bool(Rc::new(v)));
            if matches!(op, BinOp::Div | BinOp::Rem) {
                let zero = match &b {
                    Nums::One(n) => *n == 0.0 && x.len() != Some(0),
                    Nums::Many(v) => v.contains(&0.0),
                };
                if zero {
                    return err("division by zero");
                }
            }
            if op == BinOp::Pow {
                // A power with no real answer falls to the walk below, which
                // names the numbers in its error.
                let mut real = true;
                let out = zip(&a, &b, |x, y| pow(x, y).unwrap_or_else(|| { real = false; 0.0 }));
                if real {
                    return nums(out);
                }
            }
            match op {
                BinOp::Add => return nums(zip(&a, &b, |x, y| x + y)),
                BinOp::Sub => return nums(zip(&a, &b, |x, y| x - y)),
                BinOp::Mul => return nums(zip(&a, &b, |x, y| x * y)),
                BinOp::Div => return nums(zip(&a, &b, |x, y| x / y)),
                BinOp::Rem => return nums(zip(&a, &b, rem)),
                BinOp::Eq => return bools(zip(&a, &b, |x, y| x == y)),
                BinOp::Ne => return bools(zip(&a, &b, |x, y| x != y)),
                BinOp::Lt => return bools(zip(&a, &b, |x, y| x < y)),
                BinOp::Le => return bools(zip(&a, &b, |x, y| x <= y)),
                BinOp::Gt => return bools(zip(&a, &b, |x, y| x > y)),
                BinOp::Ge => return bools(zip(&a, &b, |x, y| x >= y)),
                _ => {}
            }
        }
        let n = x.len().or(y.len()).unwrap_or(0);
        let out: Result<Vec<Value>> = (0..n).map(|i| self.plain(op, &x.at(i), &y.at(i))).collect();
        out.map(Col::from)
    }

    /// The right half of `and` and `or`, once the left did not settle it.
    #[cold]
    #[inline(never)]
    pub(crate) fn both(&mut self, and: bool, a: &Value, b: &Value) -> Result<Value> {
        let op = if and { BinOp::And } else { BinOp::Or };
        match (a, b) {
            (Value::Col(_), _) => self.columns(op, a, b),
            (Value::Dist(_), _) => self.lift2(op, a, b),
            // A plain left that got this far leaves the answer to the right.
            (_, Value::Dist(_)) => Ok(b.clone()),
            (_, b) => self.truthy(b).map(Value::Bool),
        }
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn negate(&mut self, v: &Value) -> Result<Value> {
        match v {
            Value::Num(n) => Ok(Value::Num(-n)),
            Value::Sym(_) => self.trace_negate(v),
            Value::Dist(_) | Value::Col(_) => self.binary(BinOp::Mul, v, &Value::Num(-1.0)),
            v => {
                let shown = self.pretty(v);
                err(format!("cannot negate {shown}"))
            }
        }
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn invert(&mut self, v: &Value) -> Result<Value> {
        match v {
            Value::Dist(_) => self.lift_with(v, None, &mut |_, x, _| Ok(Value::Bool(!matches!(x, Value::Bool(true))))),
            Value::Col(c) => match &**c {
                Col::Bool(v) => Ok(Value::Col(Rc::new(Col::Bool(Rc::new(v.iter().map(|b| !b).collect()))))),
                c => {
                    let out: Result<Vec<Value>> = c.iter().map(|x| Ok(Value::Bool(!self.truthy(&x)?))).collect();
                    Ok(Value::Col(Rc::new(out?.into())))
                }
            },
            v => Ok(Value::Bool(!self.truthy(v)?)),
        }
    }

    pub(crate) fn near(&mut self, a: &Value, b: &Value, within: &Value) -> Result<Value> {
        let within = (!matches!(within, Value::Nil)).then_some(within);
        if matches!(a, Value::Col(_)) || matches!(b, Value::Col(_)) {
            let (x, y) = (Side::of(a), Side::of(b));
            same_length(&x, &y)?;
            let n = x.len().or(y.len()).unwrap_or(0);
            let out: Result<Vec<Value>> =
                (0..n).map(|i| self.near_one(&x.at(i), &y.at(i), within).map(Value::Bool)).collect();
            return Ok(Value::Col(Rc::new(out?.into())));
        }
        if matches!(a, Value::Dist(_)) || matches!(b, Value::Dist(_)) {
            return self.lift_with(a, Some(b), &mut |_, x, y| match (x, y) {
                (Value::Num(x), Value::Num(y)) | (Value::Dur(x), Value::Dur(y)) => {
                    Ok(Value::Bool(close(*x, *y, within.and_then(seconds))))
                }
                _ => err("near wants a distribution of numbers"),
            });
        }
        self.near_one(a, b, within).map(Value::Bool)
    }

    fn near_one(&mut self, a: &Value, b: &Value, within: Option<&Value>) -> Result<bool> {
        if [Some(a), Some(b), within].iter().flatten().any(|v| matches!(v, Value::Sym(_))) {
            return untraceable();
        }
        match (a, b) {
            (Value::Num(x), Value::Num(y)) | (Value::Dur(x), Value::Dur(y)) => {
                Ok(close(*x, *y, within.and_then(seconds)))
            }
            (Value::Object(x), Value::Object(_)) => {
                let args = [b.clone(), within.cloned().unwrap_or(Value::Num(0.0))];
                x.clone().method(self, "near", &args)?.as_bool()
            }
            _ => {
                let (a, b) = (self.pretty(a), self.pretty(b));
                err(format!("near cannot compare {a} and {b}"))
            }
        }
    }
}

pub fn seconds(v: &Value) -> Option<f64> {
    match v {
        Value::Num(n) | Value::Dur(n) => Some(*n),
        _ => None,
    }
}

/// One part in a million by default, with an absolute floor so that a
/// comparison with zero does not demand exactness.
fn close(x: f64, y: f64, within: Option<f64>) -> bool {
    let tolerance = within.unwrap_or_else(|| (1e-6 * x.abs().max(y.abs())).max(1e-12));
    (x - y).abs() <= tolerance
}

fn same_length(x: &Side, y: &Side) -> Result<()> {
    match (x.len(), y.len()) {
        (Some(a), Some(b)) if a != b => err(format!("the columns differ in length, {a} and {b}")),
        _ => Ok(()),
    }
}
