//! Checks compiled code against its own frame.
//!
//! The machine reads registers, constants and instructions without asking
//! whether they are there, so a mistake in the compiler would be a stray
//! read. A debug build looks at every operand once instead, as each function
//! is finished.

use crate::code::{Capture, Op, Proto, FAR};
use Use::*;

/// What one operand has to lie within.
enum Use {
    /// A run of registers from the first number.
    Regs(u16, usize),
    Const(u32),
    To(u32),
    /// An index into a side table, and the table's length.
    Side(u16, usize),
}

fn reg(r: u16) -> Use {
    Regs(r, 1)
}

/// Every operand of an instruction. There is no arm for the rest, so a new
/// instruction does not compile until it says here what it touches.
fn uses(op: Op, p: &Proto) -> Vec<Use> {
    match op {
        Op::Const { d, k } => vec![reg(d), Const(k)],
        Op::Move { d, s } | Op::Take { d, s } | Op::NewCell { d, s } => vec![reg(d), reg(s)],
        Op::GetGlobal { d: r, g } | Op::SetGlobal { s: r, g } => {
            vec![reg(r), Side(0, usize::from((g as usize) < p.module.names.borrow().len()))]
        }
        Op::EmptyCell { d } | Op::Me { d } => vec![reg(d)],
        Op::GetCell { d, c } => vec![reg(d), reg(c)],
        Op::SetCell { c, s } => vec![reg(c), reg(s)],
        Op::GetCap { d: r, i } | Op::GetCapCell { d: r, i } | Op::SetCapCell { i, s: r } => {
            vec![reg(r), Side(i, p.captures.len())]
        }
        Op::ModuleFn { d, i } => vec![reg(d), Side(i, p.module_fns.len())],

        Op::Add { d, a, b }
        | Op::Sub { d, a, b }
        | Op::Mul { d, a, b }
        | Op::Div { d, a, b }
        | Op::Rem { d, a, b }
        | Op::Bin { d, a, b, .. }
        | Op::Both { d, a, b, .. }
        | Op::Index { d, a, b } => vec![reg(d), reg(a), reg(b)],
        Op::AddK { d, a, k } | Op::SubK { d, a, k } | Op::MulK { d, a, k } | Op::DivK { d, a, k } | Op::RemK { d, a, k } => {
            vec![reg(d), reg(a), Const(k.into())]
        }
        Op::Neg { d, a } | Op::Not { d, a } | Op::BitNot { d, a } => vec![reg(d), reg(a)],
        Op::Near { d, s } | Op::Slice { d, s } => vec![reg(d), Regs(s, 3)],

        Op::Jump { to } | Op::Try { to } => vec![To(to)],
        Op::JFalse { c: r, to }
        | Op::JTrue { c: r, to }
        | Op::JMissing { s: r, to }
        | Op::JPresent { s: r, to }
        | Op::JSet { s: r, to }
        | Op::JUnset { s: r, to }
        | Op::JSettled { d: r, to }
        | Op::JSettledOr { d: r, to } => vec![reg(r), To(to)],
        Op::JLt { a, b, to }
        | Op::JLe { a, b, to }
        | Op::JGt { a, b, to }
        | Op::JGe { a, b, to }
        | Op::JEq { a, b, to }
        | Op::JNe { a, b, to } => vec![reg(a), reg(b), To(to.into())],
        Op::JLtK { a, k, to }
        | Op::JLeK { a, k, to }
        | Op::JGtK { a, k, to }
        | Op::JGeK { a, k, to }
        | Op::JEqK { a, k, to }
        | Op::JNeK { a, k, to } => vec![reg(a), Const(k.into()), To(to.into())],

        Op::List { d, s, n } | Op::Tuple { d, s, n } | Op::Text { d, s, n } => vec![reg(d), Regs(s, n.into())],
        Op::Record { d, s, i } => {
            let n = p.shapes.get(usize::from(i)).map_or(0, |shape| shape.names.len());
            vec![reg(d), Side(i, p.shapes.len()), Regs(s, n)]
        }
        Op::Spread { d, s, i } => {
            let n = p.spreads.get(usize::from(i)).map_or(0, Vec::len);
            vec![reg(d), Side(i, p.spreads.len()), Regs(s, n)]
        }
        Op::Closure { d, i } => {
            let mut all = vec![reg(d), Side(i, p.protos.len())];
            for c in p.protos.get(usize::from(i)).map_or(&[][..], |made| &made.captures) {
                match c {
                    Capture::Reg(r) => all.push(reg(*r)),
                    Capture::Outer(i) => all.push(Side(*i, p.captures.len())),
                    Capture::Me => {}
                }
            }
            all
        }

        Op::Field { d, s, i } | Op::TryField { d, s, i } => vec![reg(d), reg(s), Side(i, p.fields.len())],
        Op::FieldAt { d, a, i } => vec![reg(d), Regs(a, 2), Side(i, p.fields.len())],
        Op::Pick { d, s, .. } => vec![reg(d), Regs(s, 5)],
        Op::SetField { o, i, s } => vec![reg(o), reg(s), Side(i, p.fields.len())],
        Op::SetIndex { o, k, s } => vec![reg(o), reg(k), reg(s)],
        Op::SetAtField { o, i } | Op::SetFieldAt { o, i } => vec![Regs(o, 3), Side(i, p.fields.len())],
        Op::SetAtAt { o } => vec![Regs(o, 4)],

        Op::Call { s, n } | Op::Method { s, n, .. } | Op::CallGlobal { s, n, .. } => vec![Regs(s, usize::from(n) + 1)],
        Op::CallNamed { s, i } | Op::MethodNamed { s, i } => {
            let n = p.calls.get(usize::from(i)).map_or(0, |c| c.positional + c.names.len());
            vec![Side(i, p.calls.len()), Regs(s, n + 1)]
        }
        Op::Return { s } | Op::Yield { s } | Op::WantRecord { s } | Op::NoArm { s } | Op::Provide { s } => vec![reg(s)],
        Op::WantList { s, .. } | Op::WantTuple { s, .. } => vec![reg(s)],
        Op::CallNative { d, i } => vec![reg(d), Side(i, p.natives.len()), Regs(0, p.params.len())],
        Op::Guard => vec![Side(0, p.guards.len())],

        Op::Iter { s } => vec![Regs(s, 3)],
        Op::Next { s, d, to } | Op::RangeNext { s, d, to } => vec![Regs(s, 3), reg(d), To(to.into())],
        Op::RangeIter { s, n } => vec![Regs(s, usize::from(n).max(3))],

        Op::ListFits { d, s, .. }
        | Op::ListAtLeast { d, s, .. }
        | Op::TupleFits { d, s, .. }
        | Op::Element { d, s, .. }
        | Op::RestOfList { d, s, .. } => vec![reg(d), reg(s)],
        Op::RestOfRecord { d, s, i } => vec![reg(d), reg(s), Side(i, p.spreads.len())],

        Op::Cast { d, s, i } => vec![reg(d), reg(s), Side(i, p.casts.len())],
        Op::Annotate { s, i } => vec![reg(s), Side(i, p.casts.len())],
        Op::CastPair { d, s, i } => vec![Regs(d, 2), reg(s), Side(i, p.casts.len())],

        Op::Assert { s, i } | Op::AssertNot { s, i } => vec![reg(s), Side(i, p.texts.len())],
        Op::AssertCompare { s, i, .. } => vec![Regs(s, 2), Side(i, p.texts.len())],
        Op::AssertNear { s, i } => vec![Regs(s, 3), Side(i, p.texts.len())],

        Op::Use { i } => vec![Side(i, p.uses.len())],
        Op::Foreign { i } => vec![Side(i, p.foreign.len())],
        Op::Service { d, i } => vec![reg(d), Side(i, p.services.len())],
        Op::Layer { d, i } => vec![reg(d), Side(i, p.layers.len())],

        Op::ReturnNil
        | Op::DidNotFail
        | Op::Hole
        | Op::Untry
        | Op::Forget
        | Op::Rethrow
        | Op::Unprovide { .. } => vec![],
    }
}

/// Panics when an operand is out of bounds, which is a bug in the compiler.
pub fn verify(p: &Proto) {
    let regs = usize::from(p.regs);
    assert!(p.params.len() <= regs, "{} has more parameters than registers", p.name);
    assert_eq!(p.code.len(), p.lines.len(), "{} has a line for each instruction", p.name);
    let ends = matches!(
        p.code.last(),
        Some(Op::Return { .. } | Op::ReturnNil | Op::Jump { .. } | Op::DidNotFail | Op::Hole | Op::Rethrow | Op::NoArm { .. })
    );
    assert!(ends, "{} runs off its end at {:?}", p.name, p.code.last());
    for (at, op) in p.code.iter().enumerate() {
        for u in uses(*op, p) {
            let fits = match u {
                Regs(r, n) => usize::from(r) + n <= regs,
                Const(k) => (k as usize) < p.consts.len(),
                To(to) if to == u32::from(FAR) => p.far.get(&(at as u32)).is_some_and(|to| (*to as usize) < p.code.len()),
                To(to) => (to as usize) < p.code.len(),
                Side(i, len) => usize::from(i) < len,
            };
            assert!(fits, "{} at {at}: {op:?} is out of bounds, with {regs} registers", p.name);
        }
    }
}
