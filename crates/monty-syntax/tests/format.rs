use monty_syntax::ast::*;
use monty_syntax::{format_source, parse};
use std::path::{Path, PathBuf};

mod shape;

fn fmt(src: &str) -> String {
    format_source(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}

/// Formats, and proves the result keeps the tree and is a fixed point.
fn check(src: &str) -> String {
    let once = fmt(src);
    assert_eq!(shape(&once), shape(src), "{src}\nformatted as\n{once}");
    assert_eq!(fmt(&once), once);
    once
}

fn shape(src: &str) -> String {
    shape::shape(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}

fn unchanged(src: &str) {
    assert_eq!(check(src), src);
}

#[test]
fn the_whole_surface() {
    let src = r#"
# analysis
fn choose(x:num,y:Dist[num])->num{
if not x>2 and true{
return y[0]+1*2
}else if x==2{return 0}else{return -1}
}
let result:{name:str,score:num}?={name:"car",score:.5}
for item in [1,2,3]{print(item)}
video("clip.mp4")[1s:2.5s].find("car",every:1s)
"#;
    let want = r#"# analysis
fn choose(x: num, y: Dist[num]) -> num {
  if not x > 2 and true {
    return y[0] + 1 * 2
  } else if x == 2 {
    return 0
  } else {
    return -1
  }
}
let result: {name: str, score: num}? = {name: "car", score: 0.5}
for item in [1, 2, 3] {
  print(item)
}
video("clip.mp4")[1s:2.5s].find("car", every: 1s)
"#;
    assert_eq!(check(src), want);
}

#[test]
fn a_two_key_subscript() {
    let src = "\nlet pixel=img[ 0 , 1 ]\nlet row=img[0:8,1]\nlet column=img[0,1:8]\nlet view=img[ : , : ]\nlet computed=img[a+1:b*2,3]\n";
    let want = "let pixel = img[0, 1]\nlet row = img[0:8, 1]\nlet column = img[0, 1:8]\nlet view = img[:, :]\nlet computed = img[a + 1:b * 2, 3]\n";
    assert_eq!(check(src), want);
}

#[test]
fn comments_survive() {
    unchanged("# before\nlet x = 1  # inline\n# between\nprint(\"# not a comment\", x)\n");
    unchanged("let a = \"x ${f(\"#y\")} z\"\nlet b = 2\n");
    unchanged("fn f() {\n  let a = 1\n  # done\n}\n");
}

#[test]
fn a_comment_stays_beside_the_first_line_of_what_it_describes() {
    unchanged("let grid = [  # rows\n  1, 2,\n  3, 4,\n]\n");
    unchanged("let a = match x {  # why\n  0 => 1\n  _ => 2\n}\n");
    unchanged("let a = b  # start\n  |> f()\n");
    let broken_in_a_string = check("let a = \"${match x { 0 => 1, _ => 2 }}\"  # why\n");
    assert!(broken_in_a_string.starts_with("# why\n"), "{broken_in_a_string}");
}

#[test]
fn a_long_case_table_keeps_its_comments() {
    let cases = (0..6).map(|i| format!("\"case number {i}\"")).collect::<Vec<_>>().join(", ");
    let src = format!("test \"t\" for c in [provide L {{\n  # kept\n  1\n}}, {cases}] {{\n}}\n");
    assert!(check(&src).contains("# kept"));
}

#[test]
fn single_blank_lines_survive() {
    let src = "let x=1\n\n\n# Explain y.\nlet y=2\n\nprint(x+y)\n";
    assert_eq!(check(src), "let x = 1\n\n# Explain y.\nlet y = 2\n\nprint(x + y)\n");
}

#[test]
fn a_confidence_groups_its_evidence() {
    assert_eq!(check("if x>2@.9 {print(x)}"), "if (x > 2) @ 0.9 {\n  print(x)\n}\n");
}

#[test]
fn code_cells_format_and_markdown_does_not() {
    let src = "# %% [markdown] intro\n# # Exact prose\n#\n# Keep  two spaces.\n\n# %% calculation\nlet   d=gauss(10,2)\nhist(d)\n";
    let want = "# %% [markdown] intro\n# # Exact prose\n#\n# Keep  two spaces.\n\n# %% calculation\nlet d = gauss(10, 2)\nhist(d)\n";
    assert_eq!(fmt(src), want);
    assert_eq!(fmt(want), want);
}

#[test]
fn a_gap_between_cells_is_one_line_or_none() {
    let src = "# %%\nlet a=1\n\n\n\n# %%\n\n# %%\nlet b=2\n# %%\nb\n\n\n";
    let want = "# %%\nlet a = 1\n\n# %%\n\n# %%\nlet b = 2\n# %%\nb\n";
    assert_eq!(format_source(src).unwrap(), want);
    assert_eq!(format_source(want).unwrap(), want);
}

#[test]
fn an_error_in_a_cell_reports_the_file_line() {
    let e = format_source("# %%\nlet a = 1\n\n# %%\nlet b = +\n").unwrap_err();
    assert_eq!(e.line, 5);
}

#[test]
fn ranges_stay_grouped() {
    unchanged("let d = (1 to 10) + 1\nlet e = 1 to 10 * 2\nlet f = p((20 to 40) > 35)\n");
}

// Written out from the grammar rather than read from the formatter's table,
// so the parser is checked against the language and the formatter against
// the parser.
const LEVELS: &[(&str, u8)] = &[
    ("|", 1), ("or", 2), ("and", 3), ("@", 4),
    ("==", 6), ("!=", 6), ("<", 6), ("<=", 6), (">", 6), (">=", 6), ("in", 6), ("near", 6),
    ("^", 7), ("&", 8), ("??", 9), ("~", 10), ("to", 11), ("<<", 12), (">>", 12),
    ("+", 13), ("-", 13), ("*", 14), ("/", 14), ("%", 14),
];

fn sexp(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Binary(op, a, b) => format!("({} {} {})", op.source(), sexp(a), sexp(b)),
        ExprKind::Near { left, right, within } => {
            let tail = within.as_ref().map(|w| format!(" within {}", sexp(w))).unwrap_or_default();
            format!("(near {} {}{tail})", sexp(left), sexp(right))
        }
        ExprKind::Unary(op, x) => format!("({op:?} {})", sexp(x)),
        // A dot and a pipe are the same suffix, so both read as a call on
        // their subject.
        ExprKind::Method(x, ..) => format!("(call {})", sexp(x)),
        ExprKind::Call(_, args) if args.piped != Pipe::None => format!("(call {})", sexp(&args.positional[0])),
        ExprKind::Num(n) => n.to_string(),
        other => format!("{other:?}").split(['(', ' ']).next().unwrap().to_string(),
    }
}

fn grouping(src: &str) -> String {
    let tree = parse(src).unwrap_or_else(|e| panic!("{src}\n{e}"));
    let [Stmt { kind: StmtKind::Expr(e), .. }] = tree.as_slice() else { panic!("{src} is not one expression") };
    sexp(e)
}

#[test]
fn every_operator_pair_groups_as_the_grammar_says() {
    for &(one, level_one) in LEVELS {
        for &(two, level_two) in LEVELS {
            let flat = format!("1 {one} 2 {two} 3");
            let left = format!("(1 {one} 2) {two} 3");
            let right = format!("1 {one} (2 {two} 3)");
            if one == "to" && two == "to" {
                assert!(parse(&flat).unwrap_err().message.contains("does not chain"));
            } else {
                let rightward = level_one < level_two || (level_one == level_two && one == "??");
                assert_eq!(grouping(&flat), grouping(if rightward { &right } else { &left }), "{flat}");
                check(&flat);
            }
            check(&left);
            check(&right);
        }
    }
}

#[test]
fn within_binds_to_its_near_and_nothing_else() {
    for &(op, level) in LEVELS {
        let src = format!("1 near 2 within 3 {op} 4");
        let want = match op {
            "near" => "(near (near 1 2 within 3) 4)".to_string(),
            _ if level > 6 => format!("(near 1 2 within ({op} 3 4))"),
            _ => format!("({op} (near 1 2 within 3) 4)"),
        };
        assert_eq!(grouping(&src), want, "{src}");
        check(&src);
    }
}

#[test]
fn near_at_its_edges() {
    assert_eq!(grouping("not 1 near 2"), "(Not (near 1 2))");
    check("(1 near 2) == (3 near 4)");
    assert_eq!(grouping("1 to 9 near 5 within 2"), "(near (to 1 9) 5 within 2)");
    assert!(check("1 to 9 near 5 within 2").contains("(1 to 9) near 5"));
    assert!(parse("1 near (2 within 3)").is_err());
    assert_eq!(parse("1 within 2").unwrap().len(), 3);
}

fn inline(body: &str) -> String {
    check(&format!("let f = fn() {{ {body} }}\n")).trim().to_string()
}

#[test]
fn an_anonymous_fn_puts_its_body_on_one_line() {
    for body in [
        "let a: num = 1 a = 2 return a",
        "yield 1",
        "assert true",
        "for x in xs { yield x }",
        "while x { break }",
        "if x { return 1 } else { return 2 }",
        "for {a} in xs { print(a) }",
    ] {
        assert_eq!(inline(body), format!("let f = fn() {{ {body} }}"));
    }
}

#[test]
fn statements_that_would_join_on_one_line_stay_apart() {
    unchanged("let f = fn() {\n  g()\n  [1, 2] |> h\n}\n");
    unchanged("let f = fn() {\n  let near = a\n  near = 2\n  return near\n}\n");
    check("let f = fn(x) {\n  if x {\n    g()\n    (1, 2)\n  }\n}\n");
}

#[test]
fn a_statement_with_no_one_line_form_is_refused() {
    let e = format_source("let f = fn() { type X = num }\n").unwrap_err();
    assert!(e.message.contains("cannot inline"), "{e}");
}

#[test]
fn small_shapes() {
    for (src, want) in [
        ("fn f(x){\n}\n", "fn f(x) {\n}\n"),
        ("match d{3s=>1}\n", "match d {\n  3s => 1\n}\n"),
        ("test \"t\" for c in [1,2] {\n}\n", "test \"t\" for c in [1, 2] {\n}\n"),
        ("let g = [\n  1,\n  2,\n]\n", "let g = [\n  1,\n  2,\n]\n"),
        ("let g = [1,2,3]\n", "let g = [1, 2, 3]\n"),
        ("let g = [\n  1, 2, 3,\n  4, 5, 6,\n]\n", "let g = [\n  1, 2, 3,\n  4, 5, 6,\n]\n"),
        ("let rows = [{name: \"a\",\n  score: 1}]\n", "let rows = [\n  {name: \"a\", score: 1},\n]\n"),
        ("let p=(1,-2)\n", "let p = (1, -2)\n"),
        ("let (a,b)=p\n", "let (a, b) = p\n"),
        ("match p{(0,_)=>1}\n", "match p {\n  (0, _) => 1\n}\n"),
        ("let a = (3).twice()\n", "let a = (3).twice()\n"),
        ("let a = (3).twice().twice()\n", "let a = (3).twice().twice()\n"),
        ("let a = (3).field\n", "let a = (3).field\n"),
        ("let a = (x).twice()\n", "let a = x.twice()\n"),
        ("", "\n"),
    ] {
        assert_eq!(check(src), want);
    }
}

#[test]
fn a_long_case_table_breaks_one_case_a_line() {
    let cases = (0..6).map(|i| format!("\"case number {i}\"")).collect::<Vec<_>>().join(", ");
    let out = check(&format!("test \"t\" for c in [{cases}] {{\n}}\n"));
    assert_eq!(out.matches('\n').count(), 9);
}

#[test]
fn a_pipe_groups_wherever_a_dot_groups() {
    for (op, _) in LEVELS {
        let piped = format!("a {op} b |> f()");
        assert_eq!(grouping(&piped), grouping(&format!("a {op} b.f()")));
        check(&piped);
    }
    assert_eq!(grouping("a |> f() |> g()"), grouping("a.f().g()"));
    assert_eq!(grouping("a |> f() ?? b"), grouping("a.f() ?? b"));
}

#[test]
fn a_pipe_keeps_the_shape_the_author_chose() {
    unchanged("let words = counting(1)\n  |> map_stream(f)\n  |> collect()\n");
    unchanged("let a = x |> f(1) |> g()\n");
    unchanged("let a = x |> f\n");
    unchanged("let a = x |> f()\n");
    unchanged("let a = x |> std.g\n");
    unchanged("fn go(x: num) -> num {\n  return x\n    |> f()\n    |> g()\n}\n");
    assert_eq!(
        check("let words = counting(1)\n  |> map_stream(f)\n  .take(4)\n  |> collect()\n"),
        "let words = counting(1)\n  |> map_stream(f).take(4)\n  |> collect()\n"
    );
}

#[test]
fn a_number_keeps_the_spelling_its_author_chose() {
    unchanged("let genome = 3_200_000_000\nlet e = 1e-6\nlet far = 1.5e+30\nlet s = 1_000s\n");
    unchanged("let x = \"${1e-6 + y}\"\n");
    assert_eq!(check("let x = 1E-6-y+.5\n"), "let x = 1e-6 - y + 0.5\n");
    assert_eq!(check("let x = 0.00000010\n"), "let x = 0.0000001\n");
    assert_eq!(check("type T = {a: num = 1e-7}\n"), "type T = {\n  a: num = 0.0000001,\n}\n");
}

#[test]
fn brackets_stay_where_dropping_them_changes_the_program() {
    for src in [
        "(if a { 1 } else { 2 }) + 3\n",
        "(fn(x) => x + 1)(3)\n",
        "let a = (fn(x) => x) ?? 3\n",
        "let a = (x as num) or y\n",
        "let a = (not x as bool) or y\n",
        "let a = (x as num) & 3\n",
        "let a = (x as num where it > 0) + 1\n",
        "let a = 1 near (x as num where it > 0) within 2\n",
        "let a = match x { 0 => ({a: 1}), _ => y }\n",
        "let a = match x { 1 => y, -1 => z, _ => 0 }\n",
        "let a = match x { [_] => y as num, [] => z, _ => 0 }\n",
        "let a = {\"two words\": 1, type: 2}\n",
        "let a = \"\\u0008 \\${x} $\"\n",
        "type A = (B where it > 0) & C\n",
        "type A = (B & C)[]\n",
        "type A = B & (C & D)\n",
        "type A = num in [1]\n",
        "type A = {t: dur = 90s, p: num = 3.14159265358979}\n",
        "let a = match d { 90s => 1, _ => 2 }\n",
    ] {
        check(src);
    }
}

#[test]
fn a_layout_settles_in_one_call() {
    check("let a = [match x { 0 => 1, _ => 2 }, 3]\n");
    check("let a = [1,\n2] |> f\n");
    check("let a = match x { 0 => 1, _ => 2 } |> f\n");
    check("let a = [provide A { 1 }, 3]\n");
}

#[test]
fn record_fields_keep_their_written_order() {
    assert_eq!(check("type P = {z: num, a: str = \"x\"}\n"), "type P = {\n  z: num,\n  a: str = \"x\",\n}\n");
    unchanged("let p: {z: num, a: str} = q\n");
}

#[test]
fn services_layers_and_attributes() {
    let src = r#"@derive( Row,Csv )
type User={id:num,name:str}
## People.
@http.prefix("/v1")
# why
@derive(Http) # served
service Users default Live{
## One user.
@get("/users/{id}")
fn get(id:num)->User needs{Net}

# Everybody.
@get("/users") fn all()->User[] # slow
# end
}
layer Live(url:str="x"):Users{
let cache:Map[num,User]=Map()
fn get(id:num)->User=>{id:id,name:"n"}
let hits=0 # count
@log
fn all()->User[] needs { } {
return []
# nothing yet
}
# last
}
layer Empty():Users{}
fn greet(id:num)->str needs{Users,net.Fs}=>"hello ${Users.get(id).name}"
test "greeting"{
provide Live( "Ada" ),Fixed{
# before
assert greet(1)=="hello Ada" # beside
# after
}
let v=provide Live(){greet(1)}
}
"#;
    let want = r#"@derive(Row, Csv)
type User = {
  id: num,
  name: str,
}
## People.
@http.prefix("/v1")
# why
@derive(Http)  # served
service Users default Live {
  ## One user.
  @get("/users/{id}")
  fn get(id: num) -> User needs { Net }

  # Everybody.
  @get("/users")  # slow
  fn all() -> User[]
  # end
}
layer Live(url: str = "x"): Users {
  let cache: Map[num, User] = Map()
  fn get(id: num) -> User => {id: id, name: "n"}
  let hits = 0  # count
  @log
  fn all() -> User[] needs {} {
    return []
    # nothing yet
  }
  # last
}
layer Empty: Users {
}
fn greet(id: num) -> str needs { Users, net.Fs } => "hello ${Users.get(id).name}"
test "greeting" {
  provide Live("Ada"), Fixed {
    # before
    assert greet(1) == "hello Ada"  # beside
    # after
  }
  let v = provide Live() {
    greet(1)
  }
}
"#;
    assert_eq!(check(src), want);
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if path.is_dir() {
            if !name.starts_with(['.', 't']) && !["node_modules", "build", "dist"].contains(&name.as_str())
                || name == "tests"
            {
                sources(&path, out);
            }
        } else if name.ends_with(".mt") {
            out.push(path);
        }
    }
}

#[test]
fn every_program_keeps_its_tree_and_reaches_a_fixed_point() {
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), &mut files);
    assert!(files.len() > 30, "found only {} programs", files.len());
    for path in files {
        let src = std::fs::read_to_string(&path).unwrap();
        println!("{}", path.display());
        if src.contains("\n# %%") || src.starts_with("# %%") {
            assert_eq!(fmt(&fmt(&src)), fmt(&src));
        } else {
            check(&src);
        }
    }
}

#[test]
fn a_function_block_the_author_broke_stays_broken() {
    let broken = "run(db, fn() {\n  clear(db)\n  stop()\n})\n";
    assert_eq!(format_source(broken).unwrap(), broken);
    let joined = "run(db, fn() { clear(db) stop() })\n";
    assert_eq!(format_source(joined).unwrap(), joined);
}

#[test]
fn a_raw_string_is_kept_as_written() {
    unchanged("let a = \"\"\"{\"n\": \"\\d ${x}\"}\"\"\"\n");
    unchanged("fn f() -> str {\n  return g(\"\"\"\n    {\"n\":\n\n   1}  \n    \"\"\", 2)\n}\n");
    assert_eq!(check("fn f() {\n      g( \"\"\"\n  a\n  \"\"\" )\n}"), "fn f() {\n  g(\"\"\"\n  a\n  \"\"\")\n}\n");
    assert_eq!(check("let a = \"${len( \"\"\"x\"y\"\"\" )}\""), "let a = \"${len(\"\"\"x\"y\"\"\")}\"\n");
    // A name for a test holds no source of its own to keep.
    assert_eq!(check("test \"\"\"a \"b\" c\"\"\" {\n}"), "test \"a \\\"b\\\" c\" {\n}\n");
}
