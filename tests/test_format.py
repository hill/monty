from monty.format import format_source


def test_formats_complete_language_surface():
    source = """
# analysis
fn choose(x:num,y:Dist[num])->num{
if not x>2 and true{
return y[0]+1*2
}else if x==2{return 0}else{return -1}
}
let result:{name:str,score:num}?={name:"car",score:.5}
for item in [1,2,3]{print(item)}
video("clip.mp4")[1s:2.5s].find("car",every:1s)
"""

    assert format_source(source) == """# analysis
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
"""


def test_formats_a_two_key_subscript():
    source = """
let pixel=img[ 0 , 1 ]
let row=img[0:8,1]
let column=img[0,1:8]
let view=img[ : , : ]
let computed=img[a+1:b*2,3]
"""

    assert format_source(source) == """let pixel = img[0, 1]
let row = img[0:8, 1]
let column = img[0, 1:8]
let view = img[:, :]
let computed = img[a + 1:b * 2, 3]
"""


def test_formatting_is_idempotent_and_preserves_comments():
    source = """# before
let x = 1  # inline
# between
print("# not a comment", x)
"""

    formatted = format_source(source)

    assert format_source(formatted) == formatted
    assert formatted == source


def test_a_hash_inside_an_interpolation_is_not_a_comment():
    source = 'let a = "x ${f("#y")} z"\nlet b = 2\n'

    formatted = format_source(source)

    assert formatted == source
    assert format_source(formatted) == formatted


def test_a_record_written_across_lines_keeps_its_list_broken():
    source = 'let rows = [{name: "a",\n  score: 1}]\n'

    assert format_source(source) == """let rows = [
  {name: "a", score: 1},
]
"""


def test_a_comment_above_a_closing_brace_stays_in_the_block():
    source = """fn f() {
  let a = 1
  # done
}
"""

    assert format_source(source) == source


def test_preserves_single_blank_lines_between_logical_sections():
    source = """let x=1


# Explain y.
let y=2

print(x+y)
"""

    assert format_source(source) == """let x = 1

# Explain y.
let y = 2

print(x + y)
"""


def test_confidence_operator_keeps_evidence_visibly_grouped():
    assert format_source("if x>2@.9 {print(x)}") == """if (x > 2) @ 0.9 {
  print(x)
}
"""


def test_formats_code_cells_without_rewriting_markdown():
    source = """# %% [markdown] intro
# # Exact prose
#
# Keep  two spaces.

# %% calculation
let   d=gauss(10,2)
hist(d)
"""

    assert format_source(source) == """# %% [markdown] intro
# # Exact prose
#
# Keep  two spaces.

# %% calculation
let d = gauss(10, 2)
hist(d)
"""


def test_estimate_operator_precedence():
    source = "let d = (1 to 10) + 1\nlet e = 1 to 10 * 2\nlet f = p((20 to 40) > 35)\n"
    assert format_source(source) == source


# operator precedence, exhaustively. The expectation table below is written
# out by hand from the grammar, deliberately not imported from
# format.PRECEDENCE, so the parser is checked against the spec and the
# formatter against the parser.

_LEVELS = {
    "|": 1,
    "or": 2,
    "and": 3,
    "@": 4,
    "==": 6, "!=": 6, "<": 6, "<=": 6, ">": 6, ">=": 6, "in": 6, "near": 6,
    "??": 7,
    "~": 8,
    "to": 9,
    "+": 10, "-": 10,
    "*": 11, "/": 11, "%": 11,
}
_RIGHT_ASSOC = {"??"}


def _sexp(node):
    from monty import ast as A

    if isinstance(node, A.Binary):
        return f"({node.op} {_sexp(node.left)} {_sexp(node.right)})"
    if isinstance(node, A.Near):
        tail = f" within {_sexp(node.within)}" if node.within is not None else ""
        return f"(near {_sexp(node.left)} {_sexp(node.right)}{tail})"
    if isinstance(node, A.Unary):
        return f"({node.op} {_sexp(node.operand)})"
    # A dot and a pipe are the same suffix, so both render as a call on
    # their subject and a grouping test can compare the two directly.
    if isinstance(node, A.Method):
        return f"(call {_sexp(node.obj)})"
    if isinstance(node, A.Call) and node.piped:
        return f"(call {_sexp(node.args[0])})"
    if isinstance(node, A.Num):
        return str(int(node.value))
    return type(node).__name__


def _expr_sexp(src):
    from monty import ast as A
    from monty.parser import parse

    stmt = parse(src)[0]
    assert isinstance(stmt, A.ExprStmt), f"{src!r} did not parse as an expression"
    return _sexp(stmt.expr)


def _round_trips(src):
    """format(parse(src)) parses back to the same tree, and formatting is
    idempotent."""
    once = format_source(src)
    assert _expr_sexp(once) == _expr_sexp(src), f"{src!r} formatted as {once!r}"
    assert format_source(once) == once, f"{src!r} formatting is not idempotent"


def test_every_operator_pair_groups_as_the_grammar_says():
    from monty.errors import MontyError

    checked = 0
    for one, level_one in _LEVELS.items():
        for two, level_two in _LEVELS.items():
            flat = f"1 {one} 2 {two} 3"
            left = f"(1 {one} 2) {two} 3"
            right = f"1 {one} (2 {two} 3)"
            if one == two == "to":
                import pytest

                with pytest.raises(MontyError, match="does not chain"):
                    _expr_sexp(flat)
            else:
                if level_one < level_two:
                    want = right
                elif level_one > level_two:
                    want = left
                else:
                    want = right if one in _RIGHT_ASSOC else left
                got = _expr_sexp(flat)
                assert got == _expr_sexp(want), (
                    f"{flat!r} parsed as {got}, wanted the grouping of {want!r}"
                )
                _round_trips(flat)
            _round_trips(left)
            _round_trips(right)
            checked += 1
    assert checked == len(_LEVELS) ** 2


def test_within_binds_to_its_near_and_nothing_else():
    # The within operand sits at coalesce level, so operators tighter than
    # a comparison stay inside the tolerance and everything looser applies
    # to the whole verdict.
    inside = {"??", "~", "to", "+", "-", "*", "/", "%"}
    for op in list(_LEVELS):
        src = f"1 near 2 within 3 {op} 4"
        got = _expr_sexp(src)
        if op in inside:
            want = f"(near 1 2 within ({op} 3 4))"
        elif op == "near":
            want = "(near (near 1 2 within 3) 4)"
        else:
            want = f"({op} (near 1 2 within 3) 4)"
        assert got == want, f"{src!r} parsed as {got}, wanted {want}"
        _round_trips(src)


def test_near_grouping_edge_cases():
    import pytest

    from monty.errors import MontyError

    # not binds looser than the whole verdict.
    assert _expr_sexp("not 1 near 2") == "(not (near 1 2))"
    # A parenthesised verdict on either side of == survives the formatter.
    _round_trips("(1 near 2) == (3 near 4)")
    # to groups under near and the formatter keeps it readable.
    assert _expr_sexp("1 to 9 near 5 within 2") == "(near (to 1 9) 5 within 2)"
    assert "(1 to 9) near 5" in format_source("1 to 9 near 5 within 2")
    # within is only a clause of near, never an operator of its own.
    with pytest.raises(MontyError):
        _expr_sexp("1 near (2 within 3)")
    # Away from a near it is an ordinary name, so this is three statements.
    from monty.parser import parse

    assert len(parse("1 within 2")) == 3


def test_near_grouping_is_visible_in_results(run):
    assert run("1 + 2 near 4 - 1") is True
    assert run("2 * 3 near 7 within 1 + 1") is True
    assert run("2 * 3 near 7 within 1 - 1") is False
    assert run("1 near 2 or 3 near 3") is True
    assert run("not 1 near 2") is True
    assert run("1 near 1 == true") is True
    assert run("p((1 to 9) near 5 within 100) == 1") is True


# an fn expression puts its whole body on one line


def _inline(body: str) -> str:
    """The one-line rendering of an anonymous fn body."""
    return format_source(f"let f = fn() {{ {body} }}\n").strip()


def test_every_statement_an_fn_expression_can_hold_renders_inline():
    assert _inline("let a: num = 1 a = 2 return a") == (
        "let f = fn() { let a: num = 1 a = 2 return a }"
    )
    assert _inline("yield 1") == "let f = fn() { yield 1 }"
    assert _inline("assert true") == "let f = fn() { assert true }"
    assert _inline("for x in xs { yield x }") == "let f = fn() { for x in xs { yield x } }"
    assert _inline("while x { break }") == "let f = fn() { while x { break } }"


def test_an_inline_if_keeps_its_else():
    assert _inline("if x { return 1 } else { return 2 }") == (
        "let f = fn() { if x { return 1 } else { return 2 } }"
    )


def test_an_inline_for_may_destructure():
    assert _inline("for {a} in xs { print(a) }") == (
        "let f = fn() { for {a} in xs { print(a) } }"
    )


def test_a_statement_with_no_one_line_form_is_refused():
    import pytest

    with pytest.raises(TypeError, match="cannot inline"):
        format_source("let f = fn() { type X = num }\n")


# the shapes reached only from an unusual program


def test_a_parameter_without_an_annotation_formats():
    assert format_source("fn f(x){\n}\n") == "fn f(x) {\n}\n"


def test_a_duration_pattern_formats():
    assert format_source("match d{3s=>1}\n") == 'match d {\n  3s => 1\n}\n'


def test_a_short_case_table_stays_on_its_line():
    assert format_source('test "t" for c in [1,2] {\n}\n') == 'test "t" for c in [1, 2] {\n}\n'


def test_a_long_case_table_breaks_one_case_per_line():
    cases = ", ".join(f'"case number {i}"' for i in range(6))
    out = format_source(f'test "t" for c in [{cases}] {{\n}}\n')
    assert out.count("\n") == 9


def test_a_list_the_author_broke_stays_broken():
    grid = "let g = [\n  1, 2, 3,\n  4, 5, 6,\n]\n"
    assert format_source(grid) == grid
    assert format_source("let g = [\n  1,\n  2,\n]\n") == "let g = [\n  1,\n  2,\n]\n"


def test_a_list_on_one_line_stays_on_one_line():
    assert format_source("let g = [1,2,3]\n") == "let g = [1, 2, 3]\n"


def test_a_tuple_formats():
    assert format_source("let p=(1,-2)\n") == "let p = (1, -2)\n"
    assert format_source("let (a,b)=p\n") == "let (a, b) = p\n"
    assert format_source("match p{(0,_)=>1}\n") == "match p {\n  (0, _) => 1\n}\n"


def test_an_error_in_a_notebook_cell_reports_the_file_line():
    import pytest

    from monty.errors import MontyError

    src = "# %%\nlet a = 1\n\n# %%\nlet b = +\n"
    with pytest.raises(MontyError) as caught:
        format_source(src)
    assert caught.value.line == 5


def test_a_node_the_formatter_does_not_know():
    import pytest

    from monty import ast as A
    from monty.format import Formatter

    formatter = Formatter("")
    with pytest.raises(TypeError, match="cannot format statement"):
        formatter.statement(A.Num(1.0, line=1), 0)
    with pytest.raises(TypeError, match="cannot format expression"):
        formatter.expression(A.Break(line=1))
    with pytest.raises(TypeError, match="cannot format pattern"):
        formatter.pattern_source(A.Name("x", line=1))
    with pytest.raises(TypeError, match="cannot inline"):
        formatter.inline_statement(A.Foreign("c", [], line=1))
    assert A.last_line("not a node") == 0


def test_a_cell_error_with_no_line_gets_no_line(monkeypatch):
    """Offsetting line 0 would invent a location the error never had."""
    import pytest

    from monty import format as F
    from monty.errors import MontyError

    def explode(_src):
        raise MontyError("no idea where")

    monkeypatch.setattr(F, "parse", explode)
    with pytest.raises(MontyError) as caught:
        F.format_source("# %%\nlet a = 1\n")
    assert not caught.value.line


def test_a_pipe_groups_wherever_a_dot_groups():
    """The whole design claim of |>, stated as a test. It is a suffix at
    dot precedence, so no operator can come between a value and the
    function piped onto it."""
    for op in _LEVELS:
        piped = f"a {op} b |> f()"
        dotted = f"a {op} b.f()"
        assert _expr_sexp(piped) == _expr_sexp(dotted), piped
        _round_trips(piped)
    assert _expr_sexp("a |> f() |> g()") == _expr_sexp("a.f().g()")
    assert _expr_sexp("a |> f() ?? b") == _expr_sexp("a.f() ?? b")


def test_a_pipe_chain_the_author_broke_stays_broken():
    source = """let words = counting(1)
  |> map_stream(f)
  |> collect()
"""
    assert format_source(source) == source


def test_a_dot_step_joins_the_pipe_step_it_follows():
    """Only the pipe carries the author's line breaks. A dot never has,
    and one chain cannot follow two rules."""
    source = """let words = counting(1)
  |> map_stream(f)
  .take(4)
  |> collect()
"""
    once = format_source(source)
    assert once == """let words = counting(1)
  |> map_stream(f).take(4)
  |> collect()
"""
    assert format_source(once) == once


def test_a_pipe_chain_written_on_one_line_stays_on_one_line():
    assert format_source("let a = x |> f(1) |> g()\n") == "let a = x |> f(1) |> g()\n"


def test_a_pipe_keeps_the_brackets_the_author_chose():
    assert format_source("let a = x |> f\n") == "let a = x |> f\n"
    assert format_source("let a = x |> f()\n") == "let a = x |> f()\n"
    assert format_source("let a = x |> std.g\n") == "let a = x |> std.g\n"


def test_a_broken_pipe_inside_a_block_indents_from_the_block():
    source = """fn go(x: num) -> num {
  return x
    |> f()
    |> g()
}
"""
    assert format_source(source) == source


def test_a_number_before_a_dot_keeps_its_brackets():
    """3.twice() lexes as the number 3. and a name, so dropping the
    brackets would print something that will not read back."""
    assert format_source("let a = (3).twice()\n") == "let a = (3).twice()\n"
    assert format_source("let a = (3).twice().twice()\n") == "let a = (3).twice().twice()\n"
    assert format_source("let a = (3).field\n") == "let a = (3).field\n"
    assert format_source("let a = (x).twice()\n") == "let a = x.twice()\n"


def test_a_small_number_keeps_a_form_the_lexer_reads():
    source = "let tiny = 0.0000001\nlet small = 0.000025\n"
    assert format_source(source) == source
