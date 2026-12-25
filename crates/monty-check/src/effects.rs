//! Which services each function reaches. Checking a body records what it
//! mentions, and the answer comes from the whole graph afterwards, since a
//! function may call one declared below it.

use crate::algebra::short;
use crate::types::Name;
use crate::writes::Writes;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeMap;

pub type DefId = usize;

/// The program's top level, which nothing can call and everything ends at.
pub const TOP: DefId = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: u32,
    pub col: u32,
    pub end: u32,
}

#[derive(Debug, Clone)]
enum Reach {
    Service(Name),
    Def(DefId),
}

#[derive(Debug, Clone)]
struct Event {
    reach: Reach,
    /// A function from elsewhere that does the reaching.
    via: Option<Name>,
    /// Services provided around the mention.
    provided: Vec<Name>,
    span: Span,
}

#[derive(Debug, Default)]
struct Def {
    /// Empty for an anonymous function.
    name: String,
    events: Vec<Event>,
    /// What a written `needs` lists, and where. Callers go by the list.
    declared: Option<(Vec<Name>, Span)>,
    /// What the body writes by itself.
    writes: Writes,
    /// The body runs as somebody takes from a stream.
    waits: bool,
}

/// Keyed by service, the event that reaches it first.
type Needs = BTreeMap<Name, usize>;

#[derive(Default)]
pub struct Effects {
    defs: Vec<Def>,
    /// A declaration is checked more than once, and keeps its id by where it
    /// is written.
    at: FxHashMap<(u32, u32, u32), DefId>,
    /// The line of the derive whose module is being checked, or 0. A module's
    /// own positions start again from 1.
    pub region: u32,
    solved: Vec<Needs>,
    /// The layers that answer each service.
    layers: Vec<(Name, DefId)>,
}

/// A service reached where nothing answers it.
pub struct Unmet {
    pub service: Name,
    /// The functions between, outermost first.
    pub path: Vec<String>,
    /// Every service provided somewhere along that path.
    pub provided: Vec<Name>,
    pub span: Span,
}

impl Effects {
    pub fn new() -> Self {
        Effects { defs: vec![Def::default()], ..Default::default() }
    }

    /// The function written at a position, with nothing recorded yet.
    pub fn enter(&mut self, name: &str, line: u32, col: u32) -> DefId {
        let id = self.def_at(line, col);
        self.defs[id] = Def { name: name.into(), ..Default::default() };
        id
    }

    pub fn def_at(&mut self, line: u32, col: u32) -> DefId {
        let next = self.defs.len();
        let id = *self.at.entry((self.region, line, col)).or_insert(next);
        if id == next {
            self.defs.push(Def::default());
        }
        id
    }

    /// Drops what each body reached and keeps the ids.
    pub fn forget(&mut self) {
        self.defs.iter_mut().for_each(|d| *d = Def::default());
        self.solved.clear();
        self.layers.clear();
    }

    pub fn declare(&mut self, id: DefId, needs: Vec<Name>, span: Span) {
        self.defs[id].declared = Some((needs, span));
    }

    pub(crate) fn writes(&mut self, id: DefId) -> &mut Writes {
        &mut self.defs[id].writes
    }

    pub(crate) fn waits(&mut self, id: DefId) {
        self.defs[id].waits = true;
    }

    pub(crate) fn answers(&mut self, service: Name, id: DefId) {
        self.layers.push((service, id));
    }

    /// Everything each function can write, calls followed. `services` and
    /// `streams` arrive holding what other modules add to them.
    pub(crate) fn solve_writes(&self, services: &mut FxHashMap<Name, Writes>, streams: &mut Writes) -> Vec<Writes> {
        let mut out: Vec<Writes> = self.defs.iter().map(|d| d.writes.clone()).collect();
        let quiet = Writes::default();
        if *streams == quiet && services.values().chain(&out).all(|w| *w == quiet) {
            return out;
        }
        loop {
            let mut grew = false;
            for (service, id) in &self.layers {
                grew |= services.entry(service.clone()).or_default().merge(&out[*id]);
            }
            for (id, _) in self.defs.iter().enumerate().filter(|(_, d)| d.waits) {
                grew |= streams.merge(&out[id]);
            }
            for (id, def) in self.defs.iter().enumerate() {
                let mut own = std::mem::take(&mut out[id]);
                let mut met = FxHashSet::default();
                for event in &def.events {
                    match &event.reach {
                        Reach::Def(d) if *d != id && met.insert(*d) => grew |= own.merge_call(&out[*d], id),
                        Reach::Service(s) => grew |= services.get(s).is_some_and(|w| own.merge_call(w, id)),
                        Reach::Def(_) => {}
                    }
                }
                if own.streams {
                    grew |= own.merge_call(streams, id);
                }
                out[id] = own;
            }
            if !grew {
                return out;
            }
        }
    }

    pub fn reach_service(&mut self, from: DefId, service: Name, via: Option<Name>, provided: &[Name], span: Span) {
        let event = Event { reach: Reach::Service(service), via, provided: provided.to_vec(), span };
        self.defs[from].events.push(event);
    }

    pub fn reach_def(&mut self, from: DefId, to: DefId, provided: &[Name], span: Span) {
        let event = Event { reach: Reach::Def(to), via: None, provided: provided.to_vec(), span };
        self.defs[from].events.push(event);
    }

    /// Works out every function's needs. Each round sees only the answers of
    /// the one before, so the first path found is a shortest one.
    pub fn solve(&mut self) {
        self.solved = self.defs.iter().map(|_| Needs::new()).collect();
        loop {
            let mut found = Vec::new();
            for (id, def) in self.defs.iter().enumerate() {
                for (i, event) in def.events.iter().enumerate() {
                    for service in self.reached(event) {
                        if !event.provided.contains(&service) && !self.solved[id].contains_key(&service) {
                            found.push((id, service, i));
                        }
                    }
                }
            }
            if found.is_empty() {
                return;
            }
            for (id, service, i) in found {
                self.solved[id].entry(service).or_insert(i);
            }
        }
    }

    fn reached(&self, event: &Event) -> Vec<Name> {
        match &event.reach {
            Reach::Service(s) => vec![s.clone()],
            Reach::Def(d) => self.needs(*d),
        }
    }

    /// What calling a function asks of its caller.
    pub fn needs(&self, id: DefId) -> Vec<Name> {
        match &self.defs[id].declared {
            Some((list, _)) => list.clone(),
            None => self.solved.get(id).map(|n| n.keys().cloned().collect()).unwrap_or_default(),
        }
    }

    fn path(&self, event: &Event, service: &Name) -> (Vec<String>, Vec<Name>) {
        let mut out = Vec::new();
        let mut provided = Vec::new();
        let mut event = event;
        loop {
            provided.extend(event.provided.iter().cloned());
            match &event.reach {
                Reach::Service(_) => {
                    out.extend(event.via.iter().map(|v| v.to_string()));
                    return (out, provided);
                }
                Reach::Def(d) => {
                    if !self.defs[*d].name.is_empty() {
                        out.push(self.defs[*d].name.clone());
                    }
                    // A declared list can name a service the body never
                    // reaches, and the path ends there.
                    match self.solved[*d].get(service) {
                        Some(i) if out.len() <= self.defs.len() => event = &self.defs[*d].events[*i],
                        _ => return (out, provided),
                    }
                }
            }
        }
    }

    /// Everything the top level reaches that nothing around it provides.
    pub fn unmet(&self) -> Vec<Unmet> {
        let mut out = Vec::new();
        for event in &self.defs[TOP].events {
            for service in self.reached(event) {
                if !event.provided.contains(&service) {
                    let (path, provided) = self.path(event, &service);
                    out.push(Unmet { service, path, provided, span: event.span });
                }
            }
        }
        out
    }

    /// Functions whose body reaches more than their `needs` admits, as the
    /// mistake and the list that would fix it.
    pub fn undeclared(&self) -> Vec<(Span, String, String)> {
        let mut out = Vec::new();
        for (id, def) in self.defs.iter().enumerate() {
            let Some((list, span)) = &def.declared else { continue };
            let extra: Vec<_> = self.solved[id].iter().filter(|(s, _)| !list.contains(s)).collect();
            for (service, i) in &extra {
                let (path, _) = self.path(&def.events[**i], service);
                let through = if path.is_empty() { String::new() } else { format!(" through {}", path.join(" -> ")) };
                let message = format!("{} reaches {}{through}, and its needs does not list it", def.name, short(service));
                let mut all: Vec<&str> = list.iter().chain(extra.iter().map(|(s, _)| *s)).map(|s| short(s)).collect();
                all.sort_unstable();
                out.push((*span, message, format!("needs {{ {} }}", all.join(", "))));
            }
        }
        out
    }
}
