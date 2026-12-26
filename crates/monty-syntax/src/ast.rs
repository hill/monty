//! The syntax tree. Every expression carries an id, unique within one parse,
//! which is how the checker hands types to the compiler.

pub type NodeId = u32;
pub type Block = Vec<Stmt>;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
    /// The line of the brace that closes the node, or 0. The formatter needs
    /// it to keep a comment above the brace inside the block.
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub id: NodeId,
    pub pos: Pos,
    pub kind: ExprKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Lit {
    Num(f64),
    Str(String),
    Bool(bool),
    Dur(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add, Sub, Mul, Div, Rem,
    /// `**`, to the power of.
    Pow,
    Eq, Ne, Lt, Le, Gt, Ge,
    And, Or, In,
    /// `~`, similarity.
    Like,
    /// `@`, evidence collapsed at a confidence.
    At,
    /// `to`, a 90% interval.
    To,
    Coalesce,
    /// `|` conditions a distribution, and is bitwise or on numbers.
    Bar,
    BitAnd, BitXor, Shl, Shr,
}

impl BinOp {
    pub fn source(self) -> &'static str {
        use BinOp::*;
        match self {
            Add => "+", Sub => "-", Mul => "*", Div => "/", Rem => "%", Pow => "**",
            Eq => "==", Ne => "!=", Lt => "<", Le => "<=", Gt => ">", Ge => ">=",
            And => "and", Or => "or", In => "in", Like => "~", At => "@", To => "to",
            Coalesce => "??", Bar => "|", BitAnd => "&", BitXor => "^", Shl => "<<", Shr => ">>",
        }
    }
    pub fn is_comparison(self) -> bool {
        use BinOp::*;
        matches!(self, Eq | Ne | Lt | Le | Gt | Ge)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
    BitNot,
}

/// How a call was written. The formatter gives the spelling back unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pipe {
    #[default]
    None,
    /// `x |> f(...)`
    Call,
    /// `x |> f`
    Bare,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Args {
    pub positional: Vec<Expr>,
    pub named: Vec<(String, Expr)>,
    pub piped: Pipe,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FPart {
    Text(String),
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecordItem {
    Field(String, Expr),
    Spread(Expr),
}

/// One axis of a two-key subscript.
#[derive(Debug, Clone, PartialEq)]
pub enum Axis {
    At(Expr),
    Span(Option<Expr>, Option<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArmBody {
    Expr(Expr),
    Block(Block),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arm {
    pub pos: Pos,
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: ArmBody,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnExpr {
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub body: Block,
    /// Written `fn(x) => e`. The body is then one return.
    pub arrow: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Num(f64),
    Dur(f64),
    Str(String),
    Bool(bool),
    Missing,
    /// `?`, a typed gap that analysis accepts and execution refuses.
    Hole,
    FString(Vec<FPart>),
    Fn(Box<FnExpr>),
    Name(String),
    List(Vec<Expr>),
    Tuple(Vec<Expr>),
    Record(Vec<RecordItem>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Near { left: Box<Expr>, right: Box<Expr>, within: Option<Box<Expr>> },
    Call(Box<Expr>, Args),
    Method(Box<Expr>, String, Args),
    Attr(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    /// The `x?` of `x?.f` and `x?.f()`, and only ever the receiver of an
    /// `Attr` or a `Method`. When x is missing that node is missing too, and
    /// its arguments are never evaluated.
    Maybe(Box<Expr>),
    Slice(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>),
    Pick(Box<Expr>, Box<Axis>, Box<Axis>),
    As { expr: Box<Expr>, ty: TypeExpr, optional: bool },
    If { cond: Box<Expr>, then: Box<Expr>, other: Box<Expr> },
    Match(Box<Expr>, Vec<Arm>),
    /// `provide A, B(x) { ... }`. Runs the block with services answered by
    /// those layers, and has the value of its trailing expression.
    Provide(Vec<Expr>, Block),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub pos: Pos,
    pub kind: PatternKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rest {
    pub pos: Pos,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatternKind {
    Wild,
    Bind(String),
    Lit(Lit),
    Missing,
    Or(Vec<Pattern>),
    Record(Vec<(String, Pattern)>, Option<Rest>),
    List(Vec<Pattern>, Option<Rest>),
    Tuple(Vec<Pattern>),
}

impl Pattern {
    /// Every name the pattern binds.
    pub fn names(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.collect_names(&mut out);
        out
    }

    fn collect_names<'a>(&'a self, out: &mut Vec<&'a str>) {
        match &self.kind {
            PatternKind::Wild | PatternKind::Lit(_) | PatternKind::Missing => {}
            PatternKind::Bind(n) => out.push(n),
            // Every option binds the same names, so the first speaks for all.
            PatternKind::Or(options) => {
                if let Some(first) = options.first() {
                    first.collect_names(out);
                }
            }
            PatternKind::Record(fields, rest) => {
                fields.iter().for_each(|(_, p)| p.collect_names(out));
                out.extend(rest.iter().map(|r| r.name.as_str()));
            }
            PatternKind::List(items, rest) => {
                items.iter().for_each(|p| p.collect_names(out));
                out.extend(rest.iter().map(|r| r.name.as_str()));
            }
            PatternKind::Tuple(items) => items.iter().for_each(|p| p.collect_names(out)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub pos: Pos,
    /// Empty when a pattern takes its place.
    pub name: String,
    pub ty: Option<TypeExpr>,
    pub default: Option<Expr>,
    pub pattern: Option<Pattern>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Doc {
    pub text: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TyVars {
    pub names: Vec<String>,
    /// (parameter, bound) for the ones written `T: ord`, `T: lit`, `T: nums` or
    /// `T: numeric`.
    pub bounds: Vec<(String, String)>,
}

/// `@name(args)` above a declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    pub pos: Pos,
    /// Dotted when it comes from a package, as in `http.get`.
    pub name: String,
    pub args: Vec<Expr>,
    pub named: Vec<(String, Expr)>,
}

/// A function's shape without its body: a native declaration, a service
/// operation, or the head of an ordinary function.
#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub pos: Pos,
    pub name: String,
    pub tyvars: TyVars,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    /// `needs { Fs, Users }`. None leaves the checker to infer it.
    pub needs: Option<Vec<(String, Pos)>>,
    pub doc: Option<Doc>,
    pub attrs: Vec<Attribute>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnDef {
    pub sig: Signature,
    pub body: Block,
    pub arrow: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ServiceDef {
    pub name: String,
    /// The layer that answers when nothing provides another.
    pub default: Option<String>,
    pub ops: Vec<Signature>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayerDef {
    pub name: String,
    pub service: String,
    pub params: Vec<Param>,
    /// Bindings evaluated once, when the layer is provided.
    pub state: Vec<Stmt>,
    pub ops: Vec<FnDef>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CType {
    Scalar(String),
    Struct(String, Vec<(String, CType)>),
    Callback(Vec<CType>, Box<CType>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ForeignDecl {
    Struct { pos: Pos, name: String, fields: Vec<(String, CType)> },
    Fn { pos: Pos, name: String, params: Vec<(String, CType)>, ret: CType },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub pos: Pos,
    pub kind: StmtKind,
    pub doc: Option<Doc>,
    pub attrs: Vec<Attribute>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    Let { name: String, ty: Option<TypeExpr>, value: Expr },
    LetPattern { pattern: Pattern, value: Expr },
    /// `let value, issues = raw as T`. The value is always an `As`.
    LetPair { first: String, second: String, second_col: u32, value: Expr },
    Assign { target: Expr, value: Expr },
    Fn(Box<FnDef>),
    Type { name: String, tyvars: Vec<String>, ty: TypeExpr },
    Service(Box<ServiceDef>),
    Layer(Box<LayerDef>),
    If { cond: Expr, then: Block, other: Option<Block> },
    For { target: Pattern, iter: Expr, body: Block },
    While { cond: Expr, body: Block },
    Break,
    Continue,
    Return(Option<Expr>),
    Yield(Expr),
    Test { name: String, cases: Option<(Pattern, Expr)>, body: Block },
    Before(Block),
    After(Block),
    Assert(Expr),
    AssertFails(Block),
    Use { path: String, alias: String },
    /// What the derives above a declaration wrote, reached through its name.
    /// No source spells this. Its body sees the file's own names, and its
    /// position is the attribute's, which is where any mistake inside belongs.
    Module { name: String, body: Block },
    NativeType { name: String },
    NativeFn(Box<Signature>),
    Foreign { lib: String, decls: Vec<ForeignDecl> },
    Expr(Expr),
}

/// A type as written, before any name is resolved. Record fields keep the
/// order they were written in, since that order is a table's column order.
#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    Named(String, Pos),
    App(String, Vec<TypeExpr>, Pos),
    /// `num[m/s^2]`, as (unit, signed power) in the order written.
    Quantity(Vec<(String, i32)>),
    List(Box<TypeExpr>),
    Opt(Box<TypeExpr>),
    Tuple(Vec<TypeExpr>),
    Fn(Vec<TypeExpr>, Box<TypeExpr>),
    Record(Vec<TypeField>),
    Lit(Lit),
    Union(Vec<Lit>),
    Refined(Box<TypeExpr>, Box<Expr>),
    And(Box<TypeExpr>, Box<TypeExpr>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeField {
    pub name: String,
    pub ty: TypeExpr,
    pub default: Option<Lit>,
}

/// Whether a body yields, which makes its function a generator. A nested
/// function's yields are its own.
pub fn has_yield(body: &[Stmt]) -> bool {
    body.iter().any(|s| match &s.kind {
        StmtKind::Yield(_) => true,
        StmtKind::If { then, other, .. } => {
            has_yield(then) || other.as_ref().is_some_and(|b| has_yield(b))
        }
        StmtKind::For { body, .. } | StmtKind::While { body, .. } => has_yield(body),
        _ => false,
    })
}
