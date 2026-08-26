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


def test_formatting_is_idempotent_and_preserves_comments():
    source = """# before
let x = 1  # inline
# between
print("# not a comment", x)
"""

    formatted = format_source(source)

    assert format_source(formatted) == formatted
    assert formatted == source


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
    with pytest.raises(MontyError):
        _expr_sexp("1 within 2")


def test_near_grouping_is_visible_in_results(run):
    assert run("1 + 2 near 4 - 1") is True
    assert run("2 * 3 near 7 within 1 + 1") is True
    assert run("2 * 3 near 7 within 1 - 1") is False
    assert run("1 near 2 or 3 near 3") is True
    assert run("not 1 near 2") is True
    assert run("1 near 1 == true") is True
    assert run("p((1 to 9) near 5 within 100) == 1") is True
