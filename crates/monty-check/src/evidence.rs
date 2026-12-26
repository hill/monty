//! Follow paired draws through expressions and names. A call to an unknown
//! function or a write to a name leaves too little evidence for a warning.

use crate::{Callee, Checker, Type};
use monty_syntax::ast::{BinOp, Expr, ExprKind, NodeId, Pos};
use rustc_hash::{FxHashMap, FxHashSet};

type Site = (u32, u32);

enum Source {
    Fresh,
    Name(Site),
    One(NodeId),
    Both(NodeId, NodeId),
}

#[derive(Default)]
pub(crate) struct Evidence {
    sources: FxHashMap<NodeId, Source>,
    pub bindings: FxHashMap<Site, NodeId>,
    pub assigned: FxHashSet<Site>,
    conditions: Vec<(NodeId, NodeId, Pos)>,
}

impl Checker {
    pub(crate) fn distribution_source(&mut self, e: &Expr) {
        let distribution = |x: &Expr| matches!(self.w.out.types.get(&x.id).map(|t| &**t), Some(Type::Dist(_)));
        let source = match &e.kind {
            ExprKind::Name(name) => {
                let Some(b) = self.lookup(name) else { return };
                Source::Name((b.line, b.col))
            }
            ExprKind::Unary(_, x) | ExprKind::As { expr: x, .. } => Source::One(x.id),
            ExprKind::Binary(BinOp::To, _, _) => Source::Fresh,
            ExprKind::Binary(BinOp::Bar, a, b) => self.w.evidence.condition(a, b),
            ExprKind::Binary(_, a, b) => match (distribution(a), distribution(b)) {
                (true, true) => Source::Both(a.id, b.id),
                (true, false) => Source::One(a.id),
                (false, true) => Source::One(b.id),
                _ => return,
            },
            ExprKind::Call(_, args) => match (self.w.out.calls.get(&e.id), &args.positional[..]) {
                (Some(Callee::Builtin("gauss" | "uniform" | "bernoulli" | "choice")), _) => Source::Fresh,
                (Some(Callee::Builtin("observe")), [x, _]) => Source::One(x.id),
                (Some(Callee::Builtin("given")), [a, b]) => self.w.evidence.condition(a, b),
                _ => return,
            },
            _ => return,
        };
        self.w.evidence.sources.insert(e.id, source);
    }
}

impl Evidence {
    fn condition(&mut self, prior: &Expr, evidence: &Expr) -> Source {
        self.conditions.push((prior.id, evidence.id, evidence.pos));
        Source::Both(prior.id, evidence.id)
    }

    fn draws(&self, root: NodeId) -> Option<FxHashSet<NodeId>> {
        let mut draws = FxHashSet::default();
        let mut seen = FxHashSet::default();
        let mut todo = vec![root];
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            match self.sources.get(&id)? {
                Source::Fresh => { draws.insert(id); }
                Source::Name(site) if self.assigned.contains(site) => return None,
                Source::Name(site) => todo.push(*self.bindings.get(site)?),
                Source::One(x) => todo.push(*x),
                Source::Both(x, y) => todo.extend([*x, *y]),
            }
        }
        (!draws.is_empty()).then_some(draws)
    }

    pub fn disconnected(&self) -> Vec<Pos> {
        self.conditions.iter().filter_map(|&(a, b, pos)| {
            self.draws(a)?.is_disjoint(&self.draws(b)?).then_some(pos)
        }).collect()
    }
}
