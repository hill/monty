import pytest

pytest.importorskip("pygls")


from monty.lsp import _analyze, _word_at


def test_valid_program_has_no_diagnostics():
    diags, result = _analyze("let x = 1\nprint(x)")
    assert diags == []
    assert result is not None


def test_parse_error_becomes_diagnostic():
    diags, result = _analyze("let x = ")
    assert len(diags) == 1
    assert "end of file" in diags[0].message
    assert result is None


def test_type_error_has_column_range():
    diags, _ = _analyze("let x = 1\nlet y: str = x")
    assert len(diags) == 1
    assert diags[0].range.start.line == 1
    assert "wants str" in diags[0].message


def test_unknown_name_diagnostic():
    diags, _ = _analyze("print(nope)")
    assert any("unknown name" in d.message for d in diags)


def test_occurrences_power_hover_and_definition():
    src = "let street = 1\nprint(street)"
    _, result = _analyze(src)
    uses = [o for o in result.occs if o.name == "street"]
    assert len(uses) == 2
    use = next(o for o in uses if o.line == 2)
    assert use.def_line == 1
    assert use.def_col == 5


def test_word_at():
    assert _word_at("print(gauss(1, 2))", 8) == "gauss"
    assert _word_at("a ~ b", 2) == "~"


from lsprotocol import types as lsp

from monty.lsp import Program, _analyze_program, _definition_location, _occ_at


def test_notebook_cells_check_as_one_program():
    program = Program.from_cells([("cell:1", "let street = 1"), ("cell:2", "print(street)\nprint(nope)")])
    per_cell, result = _analyze_program(program)

    assert per_cell["cell:1"] == []
    assert [d.range.start.line for d in per_cell["cell:2"]] == [1]
    assert "unknown name" in per_cell["cell:2"][0].message
    assert result is not None


def test_parse_error_lands_in_the_cell_that_has_it():
    program = Program.from_cells([("cell:1", "let a = 1\n"), ("cell:2", "let b = ")])
    per_cell, result = _analyze_program(program)

    assert per_cell["cell:1"] == []
    assert per_cell["cell:2"][0].range.start.line == 0
    assert result is None


def test_definition_maps_back_to_the_defining_cell():
    program = Program.from_cells([("cell:1", "let street = 1"), ("cell:2", "print(street)")])
    _, result = _analyze_program(program)

    occ = _occ_at(result, lsp.Position(line=0, character=7), program.offset("cell:2"))
    location = _definition_location("cell:2", program, occ)

    assert occ.name == "street"
    assert location.uri == "cell:1"
    assert location.range.start.line == 0


def test_type_occurrences_have_kind_and_definition():
    src = 'type Order = {n: num}\nlet o = json_text("{}") as? Order'
    _, result = _analyze(src)
    types = [o for o in result.occs if o.kind == "type"]
    assert [o.line for o in types] == [1, 2]
    use = types[1]
    assert use.name == "Order"
    assert use.def_line == 1


def test_type_hover_expands_the_declaration():
    from monty.lsp import _type_decl_source

    src = 'type Currency = "USD" or "AUD"\ntype Order = {c: Currency = "USD", n: num where it >= 0, tag: str?}'
    _, result = _analyze(src)
    occ = next(o for o in result.occs if o.name == "Order")
    text = _type_decl_source(occ.name, occ.type)
    assert text.splitlines()[0] == "type Order = {"
    assert '  c: "USD" or "AUD" = "USD",' in text
    assert "  n: num where it >= 0," in text
    assert "  tag: str?," in text
    assert text.splitlines()[-1] == "}"
    alias = next(o for o in result.occs if o.name == "Currency" and o.line == 1)
    assert _type_decl_source(alias.name, alias.type) == 'type Currency = "USD" or "AUD"'


def test_record_field_access_hovers_with_its_type():
    src = (
        "type Order = {id: str, total: num where it >= 0, tax: num?}\n"
        'let orders = json_text("[]") @ Order[]\n'
        "for o in orders {\n"
        "  print(o.id, o.tax)\n"
        "}"
    )
    _, result = _analyze(src)
    fields = {o.name: o for o in result.occs if o.line == 4 and o.name in ("id", "tax")}
    from monty.types import pretty_type

    assert pretty_type(fields["id"].type) == "str"
    assert pretty_type(fields["tax"].type) == "num?"
    # the occurrence covers exactly the field name, after the dot
    assert fields["id"].col == 11 and fields["id"].end == 13


def test_value_hovers_use_alias_names():
    from monty.types import pretty_type

    src = (
        'type Currency = "USD" or "AUD"\n'
        "type Order = {currency: Currency, total: num where it >= 0}\n"
        "fn owed(o: Order) -> num {\n"
        "  return o.total\n"
        "}\n"
        'let orders = json_text("[]") @ Order[]'
    )
    _, result = _analyze(src)
    names = result.type_names
    by_name = {}
    for occ in result.occs:
        by_name.setdefault(occ.name, occ)
    assert pretty_type(by_name["owed"].type, names=names) == "fn(o: Order) -> num"
    assert pretty_type(by_name["orders"].type, names=names) == "Order[]"
    assert pretty_type(by_name["o"].type, names=names) == "Order"
    # the type declaration itself still expands
    from monty.lsp import _type_decl_source

    decl = _type_decl_source("Order", by_name["Order"].type)
    assert "total: num where it >= 0," in decl


def test_doc_comments_attach_to_definitions():
    from monty.lsp import _doc_comment

    src = (
        "type Order = {id: str, total: num}\n"
        "\n"
        "## How much is owed for an order,\n"
        "## including discount if present.\n"
        "fn owed(o: Order) -> num {\n"
        "  return o.total\n"
        "}\n"
        "\n"
        "# a plain comment, not a doc\n"
        'let orders = json_text("[]") @ Order[]\n'
        "let x = owed({id: \"a\", total: 1})\n"
    )
    _, result = _analyze(src)
    use = next(o for o in result.occs if o.name == "owed" and o.line == 11)
    assert use.def_line == 5
    assert _doc_comment(src, use.def_line) == (
        "How much is owed for an order,\nincluding discount if present."
    )
    orders = next(o for o in result.occs if o.name == "orders")
    assert _doc_comment(src, orders.def_line) == ""


def test_named_parameter_completion():
    from monty.lsp import _argument_position, _enclosing_call, _param_items

    assert _enclosing_call("total(100, ") == ("total", "100, ")
    assert _enclosing_call("f(g(1), ") == ("f", "g(1), ")
    assert _enclosing_call('f("a(b", ') == ("f", '"a(b", ')
    assert _enclosing_call("f(x, {a: ") is None  # a record literal, not arguments
    assert _argument_position("100, rate: 0.5, ") == (2, {"rate"}, 1)

    src = (
        "fn total(base: num, rate: num = 0, bonus: num = 1) -> num {\n"
        "  return base\n"
        "}\n"
        "total(100)"
    )
    _, result = _analyze(src)
    labels = [i.label for i in _param_items(result, "total", "100, ")]
    assert labels == ["rate:", "bonus:"]  # base is already filled positionally
    assert [i.label for i in _param_items(result, "total", "100, rate: 1, ")] == ["bonus:"]
    details = {i.label: i.detail for i in _param_items(result, "total", "")}
    assert details["rate:"] == "num = ..."
    assert details["base:"] == "num"


def test_builtin_named_arguments_complete():
    from monty.lsp import _param_items

    _, result = _analyze("slider(0, 1)")
    labels = {i.label for i in _param_items(result, "slider", "0, 1, ")}
    assert labels == {"value:", "step:", "label:"}


def test_to_operator_has_hover_docs():
    from monty.lsp import KEYWORDS, OPERATOR_DOCS

    assert "to" in KEYWORDS
    assert "90% interval" in OPERATOR_DOCS["to"]


def test_a_method_name_hovers_as_the_receiver_it_was_called_on():
    from monty.lsp import _method_doc, _receiver_label

    _, result = _analyze('let xs = [1, 2]\nlet s = "ab"\nlet n = xs.count(fn(v: num) => true)')
    assert _receiver_label(result, "xs.co") == "T[]"
    assert _receiver_label(result, "s.co") == "str"
    assert "fn(T) -> bool" in _method_doc("count", "T[]")
    assert "part: str" in _method_doc("count", "str")
    assert "Dist[num]" in _method_doc("count", "Image")


def test_a_method_name_with_no_receiver_shows_every_meaning():
    from monty.lsp import _method_doc

    text = _method_doc("count")
    assert "T[].count" in text and "str.count" in text and "Image.count" in text


def test_an_unknown_receiver_narrows_to_nothing():
    from monty.lsp import _receiver_label

    _, result = _analyze("let x = 1")
    assert _receiver_label(result, "nope.fo") == ""


def test_a_dot_onto_a_function_points_at_its_declaration():
    src = "fn twice(n: num) -> num {\n  return n * 2\n}\nprint((3).twice())"
    _, result = _analyze(src)
    use = next(o for o in result.occs if o.name == "twice" and o.line == 4)
    assert use.def_line == 1
    assert result.diags == []


def test_a_receiver_is_recorded_once():
    """The fallback is given the receiver's type rather than the node, so
    a name before the dot is not counted a second time."""
    src = "fn twice(n: num) -> num {\n  return n * 2\n}\nlet x = 3\nprint(x.twice())"
    _, result = _analyze(src)
    assert len([o for o in result.occs if o.name == "x" and o.line == 5]) == 1


def test_dot_completion_offers_a_declared_function():
    from monty.lsp import _declared_names

    src = "fn twice(n: num) -> num {\n  return n * 2\n}\n"
    names = {name for name, _ in _declared_names(src)}
    assert "twice" in names
