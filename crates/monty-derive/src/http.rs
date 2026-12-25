use crate::module::{doc, fresh, list, snake, Module, Notes};
use crate::types::{kind_of, literal, unwritable, Bounds, Of, Shape, Types};
use crate::Ask;
use monty_syntax::ast::*;
use monty_syntax::format::{expression, number, string, type_source};
use monty_syntax::{Error, Result};

const METHODS: &[&str] = &["get", "post", "put", "delete"];

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Path,
    Query,
    Body,
}

struct Argument<'a> {
    name: &'a str,
    ty: &'a TypeExpr,
    default: Option<&'a Expr>,
    place: Place,
}

struct Operation<'a> {
    sig: &'a Signature,
    method: &'static str,
    path: &'a str,
    args: Vec<Argument<'a>>,
    reply: Shape,
}

/// The names inside the braces of a path.
fn holes(path: &str) -> Vec<&str> {
    path.split('{').skip(1).filter_map(|part| part.split_once('}').map(|(name, _)| name)).collect()
}

fn read<'a>(types: &Types, sig: &'a Signature) -> Result<Operation<'a>> {
    let line = sig.pos.line;
    let route = |a: &&Attribute| METHODS.contains(&a.name.as_str());
    let mut routes = sig.attrs.iter().filter(route);
    let example = || format!("@get(\"/{}\")", snake(&sig.name));
    let Some(attr) = routes.next() else {
        return Err(Error::new(format!("{} has no route, so Http cannot reach it", sig.name), line).hint(example()));
    };
    if routes.next().is_some() {
        return Err(Error::new(format!("{} has two routes", sig.name), line));
    }
    let method = METHODS.iter().find(|m| **m == attr.name).copied().unwrap_or("get");
    let [Expr { kind: ExprKind::Str(path), .. }] = attr.args.as_slice() else {
        return Err(Error::new(format!("@{method} wants a path"), attr.pos.line).hint(example()));
    };
    if !path.starts_with('/') || path.contains(['?', '#', ' ']) {
        return Err(Error::new(format!("{} is not a path", string(path)), attr.pos.line).hint(example()));
    }
    let holes = holes(path);
    if let Some(stray) = holes.iter().find(|h| !sig.params.iter().any(|p| p.name == **h)) {
        return Err(Error::new(format!("the path names {stray}, which is not an argument of {}", sig.name), attr.pos.line));
    }
    let mut args: Vec<Argument> = Vec::new();
    for p in &sig.params {
        let Some(ty) = &p.ty else { continue };
        if let Some(bad) = unwritable(types, ty, line)? {
            return Err(Error::new(format!("Http cannot carry {}, because {bad} has no JSON form", p.name), line));
        }
        let kind = kind_of(types, ty, false, line)?;
        let place = match kind.starts_with("json") {
            true if holes.contains(&p.name.as_str()) => {
                return Err(Error::new(format!("{} is in the path, so it has to be a num, str, bool or dur", p.name), line))
            }
            true => Place::Body,
            false if holes.contains(&p.name.as_str()) => Place::Path,
            false => Place::Query,
        };
        if place == Place::Body {
            if matches!(method, "get" | "delete") {
                return Err(Error::new(format!("a {} has no body to carry {}", method.to_uppercase(), p.name), line)
                    .hint(format!("@post(\"{path}\")")));
            }
            if let Some(other) = args.iter().find(|a| a.place == Place::Body) {
                return Err(Error::new(format!("{} and {} both want to be the body", other.name, p.name), line)
                    .hint("put them in one record"));
            }
        }
        args.push(Argument { name: &p.name, ty, default: p.default.as_ref(), place });
    }
    let reply = match &sig.ret {
        Some(ty) => types.shape(ty, line)?,
        None => Shape::Nil,
    };
    let carried = match reply.base() {
        Shape::Nil => None,
        Shape::Stream(_) if method != "get" => {
            return Err(Error::new(format!("{} gives a stream, which only a @get can", sig.name), line));
        }
        Shape::Stream(item) => Some(item),
        _ => sig.ret.as_ref(),
    };
    if let Some(bad) = carried.map(|t| unwritable(types, t, line)).transpose()?.flatten() {
        return Err(Error::new(format!("Http cannot carry what {} gives back, because {bad} has no JSON form", sig.name), line));
    }
    Ok(Operation { sig, method, path, args, reply })
}

/// A default a record type can state itself.
fn plain_default(e: &Expr) -> Option<Lit> {
    match &e.kind {
        ExprKind::Num(n) => Some(Lit::Num(*n)),
        ExprKind::Dur(n) => Some(Lit::Dur(*n)),
        ExprKind::Str(s) => Some(Lit::Str(s.clone())),
        ExprKind::Bool(b) => Some(Lit::Bool(*b)),
        _ => None,
    }
}

/// How an argument reads as the field of a record: its type there, whether
/// it may be left out, and how to get the argument back from `found`.
pub struct Field {
    pub declared: String,
    pub default: Option<Lit>,
    pub optional: bool,
    pub read: String,
}

pub fn field(types: &Types, name: &str, ty: &TypeExpr, default: Option<&Expr>, line: u32) -> Result<Field> {
    let source = type_source(ty);
    let missable = matches!(types.shape(ty, line)?, Shape::Opt(_));
    let absent = matches!(default.map(|e| &e.kind), Some(ExprKind::Missing));
    let read = format!("found.{name}");
    Ok(match default.filter(|_| !absent) {
        None => Field { declared: format!("{name}: {source}"), default: None, optional: missable, read },
        Some(e) => match plain_default(e) {
            Some(lit) if !missable => {
                Field { declared: format!("{name}: {source} = {}", literal(&lit)), default: Some(lit), optional: true, read }
            }
            _ => {
                let source = if missable { source } else { type_source(&TypeExpr::Opt(Box::new(ty.clone()))) };
                let read = format!("({read} ?? {})", expression(e)?);
                Field { declared: format!("{name}: {source}"), default: None, optional: true, read }
            }
        },
    })
}

/// `(name: str, page: num = 1) -> User[]`, or what a layer answers it with.
fn heading(sig: &Signature) -> Result<String> {
    let bare = Signature { doc: None, attrs: vec![], needs: None, ..sig.clone() };
    monty_syntax::format::signature(&bare)
}

fn handler(types: &Types, service: &str, op: &Operation) -> Result<String> {
    let line = op.sig.pos.line;
    let (mut kinds, mut declared, mut given) = (Vec::new(), Vec::new(), Vec::new());
    for a in &op.args {
        let f = field(types, a.name, a.ty, a.default, line)?;
        let kind = if a.place == Place::Body { "body".into() } else { kind_of(types, a.ty, f.optional, line)? };
        kinds.push(format!("{}: \"{kind}\"", a.name));
        declared.push(f.declared);
        given.push(f.read);
    }
    let call = format!("{service}.{}({})", op.sig.name, given.join(", "));
    let reply = match op.reply.base() {
        Shape::Nil => format!("  {call}\n  return http.empty()"),
        Shape::Opt(_) => format!("  return http.found({call})"),
        Shape::Stream(_) => format!("  return http.feed({call})"),
        _ => format!("  return http.json({call})"),
    };
    let name = &op.sig.name;
    Ok(if op.args.is_empty() {
        format!("fn _answer_{name}(_: http.Request) -> http.Response {{\n{reply}\n}}")
    } else {
        format!(
            "fn _answer_{name}(request: http.Request) -> http.Response {{\n  let found, issues = http.input(request, {{{}}}) as {{{}}}\n  \
             if found == missing {{\n    return http.invalid(issues)\n  }}\n{reply}\n}}",
            kinds.join(", "),
            declared.join(", ")
        )
    })
}

fn inside(text: &str) -> String {
    let quoted = string(text);
    quoted[1..quoted.len() - 1].to_string()
}

fn caller(op: &Operation, http: &str, base: &str) -> Result<String> {
    let mut url = format!("${{{base}}}");
    let mut rest = op.path;
    while let Some((before, (name, after))) = rest.split_once('{').and_then(|(b, r)| Some((b, r.split_once('}')?))) {
        url += &format!("{}${{{http}.encode({name})}}", inside(before));
        rest = after;
    }
    url += &inside(rest);
    let asked: Vec<String> =
        op.args.iter().filter(|a| a.place == Place::Query).map(|a| format!("{0}: {0}", a.name)).collect();
    if !asked.is_empty() {
        url += &format!("${{{http}.search({{{}}})}}", asked.join(", "));
    }
    let head = heading(op.sig)?;
    let body = op.args.iter().find(|a| a.place == Place::Body);
    let body = body.map_or(String::new(), |a| format!(", json_of({})", a.name));
    let call = format!("{http}.call(\"{}\", \"{url}\"{body})", op.method.to_uppercase());
    let line = match (op.reply.base(), &op.sig.ret) {
        (Shape::Stream(item), _) => {
            let line = fresh("line", &op.sig.params.iter().map(|p| p.name.as_str()).collect::<Vec<_>>());
            format!("return {http}.events(\"{url}\").map(fn({line}: str) => json_text({line}) as {})", type_source(item))
        }
        (Shape::Nil, _) | (_, None) => call,
        (_, Some(ty)) => format!("return {call} as {}", type_source(ty)),
    };
    Ok(format!("  fn {head} {{\n    {line}\n  }}"))
}

/// A JSON document, on its way to being a monty literal.
enum J {
    Object(Vec<(String, J)>),
    List(Vec<J>),
    Raw(String),
}

fn text(s: &str) -> J {
    J::Raw(string(s))
}

fn object(fields: impl IntoIterator<Item = (&'static str, J)>) -> J {
    J::Object(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

impl J {
    fn with(mut self, key: &str, value: J) -> J {
        if let J::Object(fields) = &mut self {
            fields.push((key.to_string(), value));
        }
        self
    }

    fn write(&self, room: usize) -> String {
        match self {
            J::Raw(s) => s.clone(),
            J::Object(fields) => {
                let key = |k: &str| {
                    let plain = k.starts_with(|c: char| c.is_ascii_alphabetic()) && k.bytes().all(|b| b.is_ascii_alphanumeric());
                    if plain && !RESERVED.contains(&k) { k.to_string() } else { string(k) }
                };
                let parts = |room: usize| -> Vec<String> {
                    fields.iter().map(|(k, v)| format!("{}: {}", key(k), v.write(room))).collect()
                };
                let line = format!("{{{}}}", parts(usize::MAX).join(", "));
                if line.len() <= room {
                    line
                } else {
                    format!("{{\n{}\n}}", parts(room.saturating_sub(2)).join(",\n"))
                }
            }
            // The items of a list share a type in monty, and these seldom do.
            J::List(items) => {
                let wrap = |j: &J, room| match j {
                    J::Raw(_) => j.write(room),
                    _ => format!("json_of({})", j.write(room)),
                };
                let line = format!("[{}]", items.iter().map(|j| wrap(j, usize::MAX)).collect::<Vec<_>>().join(", "));
                if line.len() <= room {
                    return line;
                }
                list(&items.iter().map(|j| wrap(j, room.saturating_sub(2))).collect::<Vec<_>>())
            }
        }
    }
}

/// Words the reader would take for the start of something else.
const RESERVED: &[&str] = &[
    "and", "as", "assert", "break", "continue", "else", "false", "fn", "for", "if", "in", "let", "match", "missing", "native",
    "nil", "not", "or", "return", "test", "true", "type", "use", "while", "yield",
];

struct Schemas<'a> {
    types: &'a Types<'a>,
    named: Vec<(String, Option<J>)>,
}

impl Schemas<'_> {
    fn of(&mut self, ty: &TypeExpr, line: u32) -> Result<J> {
        let Some(name) = self.types.record_name(ty) else { return self.inline(ty, line) };
        if !self.named.iter().any(|(n, _)| n == name) {
            self.named.push((name.to_string(), None));
            let made = self.inline(ty, line)?;
            if let Some(entry) = self.named.iter_mut().find(|(n, _)| n == name) {
                entry.1 = Some(made);
            }
        }
        Ok(object([("$ref", text(&format!("#/components/schemas/{name}")))]))
    }

    fn inline(&mut self, ty: &TypeExpr, line: u32) -> Result<J> {
        let shape = self.types.shape(ty, line)?;
        let preds = shape.preds();
        let (size, length) = (Bounds::read(preds, Of::It), Bounds::read(preds, Of::Len));
        let is = |t: &str| object([("type", text(t))]);
        Ok(match shape.base() {
            Shape::Num => edges(is(if size.whole { "integer" } else { "number" }), &size, ["minimum", "maximum"]),
            Shape::Dur => edges(is("number").with("description", text("seconds")), &size, ["minimum", "maximum"]),
            Shape::Bool => is("boolean"),
            Shape::Str => edges(is("string"), &length.closed(), ["minLength", "maxLength"]),
            Shape::Choice(lits) => {
                let options = lits.iter().map(|l| J::Raw(literal(l))).collect();
                object([("enum", J::List(options))])
            }
            Shape::List(inner) => {
                let items = self.of(inner, line)?;
                edges(is("array").with("items", items), &length.closed(), ["minItems", "maxItems"])
            }
            Shape::Opt(inner) => object([("anyOf", J::List(vec![self.of(inner, line)?, is("null")]))]),
            Shape::Record(fields) => {
                let (mut properties, mut required) = (Vec::new(), Vec::new());
                for f in fields {
                    let optional = match self.types.shape(&f.ty, line)? {
                        Shape::Opt(inner) => Some(inner),
                        _ => None,
                    };
                    let mut schema = self.of(optional.as_ref().unwrap_or(&f.ty), line)?;
                    match &f.default {
                        Some(d) => schema = schema.with("default", J::Raw(literal(d))),
                        None if optional.is_none() => required.push(text(&f.name)),
                        None => {}
                    }
                    properties.push((f.name.clone(), schema));
                }
                let out = is("object").with("properties", J::Object(properties));
                if required.is_empty() { out } else { out.with("required", J::List(required)) }
            }
            _ => J::Object(vec![]),
        })
    }
}

fn edges(mut out: J, bounds: &Bounds, [low, high]: [&str; 2]) -> J {
    let open = |key: &str, open: bool| match key {
        "minimum" if open => "exclusiveMinimum".to_string(),
        "maximum" if open => "exclusiveMaximum".to_string(),
        key => key.to_string(),
    };
    if let Some(n) = bounds.low {
        out = out.with(&open(low, bounds.low_open), J::Raw(number(n)));
    }
    if let Some(n) = bounds.high {
        out = out.with(&open(high, bounds.high_open), J::Raw(number(n)));
    }
    out
}

/// The document, after a constant for each operation and schema in it.
fn openapi(types: &Types, service: &ServiceDef, about: &str, ops: &[Operation], module: &mut Module) -> Result<String> {
    let mut schemas = Schemas { types, named: vec![] };
    let mut paths: Vec<(String, J)> = Vec::new();
    for op in ops {
        let line = op.sig.pos.line;
        let names: Vec<&str> = op.args.iter().map(|a| a.name).collect();
        let notes = Notes::read(op.sig.doc.as_ref(), &names);
        let mut entry = object([("operationId", text(&op.sig.name))]);
        if !notes.about.is_empty() {
            entry = entry.with("summary", text(notes.about.trim_end_matches('.')));
        }
        let (mut parameters, mut body) = (Vec::new(), None);
        for a in &op.args {
            let optional = field(types, a.name, a.ty, a.default, line)?.optional;
            let inner = match types.shape(a.ty, line)? {
                Shape::Opt(inner) => inner,
                _ => a.ty.clone(),
            };
            let mut schema = schemas.of(&inner, line)?;
            if a.place == Place::Body {
                body = Some(
                    object([("required", J::Raw((!optional).to_string()))])
                        .with("content", object([("application/json", object([("schema", schema)]))])),
                );
                continue;
            }
            if let Some(d) = a.default.and_then(plain_default) {
                schema = schema.with("default", J::Raw(literal(&d)));
            }
            let place = if a.place == Place::Path { "path" } else { "query" };
            let mut one = object([("name", text(a.name)), ("in", text(place)), ("required", J::Raw((!optional).to_string()))]);
            if !notes.of(a.name).is_empty() {
                one = one.with("description", text(notes.of(a.name)));
            }
            parameters.push(one.with("schema", schema));
        }
        if !parameters.is_empty() {
            entry = entry.with("parameters", J::List(parameters));
        }
        if let Some(body) = body {
            entry = entry.with("requestBody", body);
        }
        let holds = |kind: &'static str, schema| object([(kind, object([("schema", schema)]))]);
        let done = object([("description", text("Done"))]);
        let mut replies = match (op.reply.base(), &op.sig.ret) {
            (Shape::Nil, _) | (_, None) => object([("204", done)]),
            (Shape::Opt(inner), _) => {
                let content = holds("application/json", schemas.of(inner, line)?);
                object([("200", done.with("content", content)), ("404", object([("description", text("There is none"))]))])
            }
            (Shape::Stream(item), _) => object([("200", done.with("content", holds("text/event-stream", schemas.of(item, line)?)))]),
            (_, Some(ty)) => object([("200", done.with("content", holds("application/json", schemas.of(ty, line)?)))]),
        };
        if !op.args.is_empty() {
            replies = replies.with("400", object([("description", text("What did not fit, as a list of issues"))]));
        }
        entry = entry.with("responses", replies);
        let constant = format!("_{}_SPEC", op.sig.name.to_uppercase());
        module.add(format!("let {constant} = {}", entry.write(76)));
        let entry = J::Raw(constant);
        match paths.iter_mut().find(|(p, _)| p == op.path) {
            Some((_, J::Object(methods))) => methods.push((op.method.to_string(), entry)),
            _ => paths.push((op.path.to_string(), object([(op.method, entry)]))),
        }
    }
    let mut info = object([("title", text(&service.name)), ("version", text("1"))]);
    if !about.is_empty() {
        info = info.with("description", text(about));
    }
    let mut document = object([("openapi", text("3.1.0")), ("info", info)]).with("paths", J::Object(paths));
    let mut named: Vec<(String, J)> = Vec::new();
    for (name, schema) in schemas.named {
        let Some(schema) = schema else { continue };
        let constant = format!("_{}_SCHEMA", snake(&name).to_uppercase());
        module.add(format!("let {constant} = {}", schema.write(76)));
        named.push((name, J::Raw(constant)));
    }
    if !named.is_empty() {
        document = document.with("components", object([("schemas", J::Object(named))]));
    }
    Ok(document.write(76))
}

/// A path as the router compares them, where one hole is like another.
fn slots(path: &str) -> String {
    path.split('/').map(|part| if part.starts_with('{') { "{}" } else { part }).collect::<Vec<_>>().join("/")
}

pub fn derive(types: &Types, service: &ServiceDef, about: Option<&Doc>, ask: &Ask, module: &mut Module) -> Result<()> {
    let name = &service.name;
    let public = ["handle", "serve", "client", "openapi"];
    let mut ops: Vec<Operation> = Vec::new();
    for sig in &service.ops {
        if public.contains(&sig.name.as_str()) {
            return Err(Error::new(format!("Http writes {name}.{0}, so an operation cannot be called {0}", sig.name), sig.pos.line));
        }
        let op = read(types, sig)?;
        if let Some(twin) = ops.iter().find(|o| o.method == op.method && slots(o.path) == slots(op.path)) {
            return Err(Error::new(format!("{} and {} have the same route", twin.sig.name, sig.name), sig.pos.line));
        }
        ops.push(op);
    }
    module.uses("http", "http");
    module.uses_of(types, service);
    for name in public {
        module.claim(name, ask.line)?;
    }
    let routes: Vec<String> = ops
        .iter()
        .map(|o| format!("http.route({}, _answer_{})", string(&format!("{} {}", o.method.to_uppercase(), o.path)), o.sig.name))
        .collect();
    module.add(format!(
        "{}\nfn handle(request: http.Request) -> http.Response {{\n  if http.cross_site(request) {{\n    return http.error(403, \"that came from another site\")\n  }}\n  return http.dispatch(request, {})\n}}",
        doc(&format!("Answer one request with the {name} that is provided. A request that does not fit is a 400 listing every issue, and a change that another site asked for is a 403.")),
        list(&routes)
    ));
    module.add(format!(
        "{}\nfn serve(port: num, host: str = \"127.0.0.1\", names: str[] = []) -> nil {{\n  http.serve(port, handle, host, names: names)\n}}",
        doc("Answer requests until ctrl-c. Only this machine can reach it unless host says otherwise, and \"0.0.0.0\" opens it to the network. Behind a proxy on this machine, names holds the public name.")
    ));
    let every: Vec<&str> = service.ops.iter().flat_map(|o| o.params.iter().map(|p| p.name.as_str())).collect();
    let (client, base) = (fresh("http", &every), fresh("base", &every));
    if client != "http" {
        module.uses("http", &client);
    }
    let callers = ops.iter().map(|o| caller(o, &client, &base)).collect::<Result<Vec<_>>>()?;
    module.add(format!(
        "{}\nlayer client({base}: str): {name} {{\n{}\n}}",
        doc(&format!("The {name} that a server at this address answers for."))
            + &format!("\n##\n##     provide {name}.client(\"http://127.0.0.1:8080\") {{ ... }}"),
        callers.join("\n\n")
    ));
    let about = Notes::read(about, &[]).about;
    let document = openapi(types, service, &about, &ops, module)?;
    module.add(format!(
        "{}\nfn openapi() -> Json {{\n  return json_of({document})\n}}",
        doc("The OpenAPI description of this service.")
    ));
    for op in &ops {
        module.add(handler(types, name, op)?);
    }
    Ok(())
}
