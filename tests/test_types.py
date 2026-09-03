"""The type algebra on its own.

`assignable` decides what the checker lets through, `pretty_type` decides
what every error message says, and `resolve_named` is where a declared
name becomes a structure. All three are reached from the language, but
only through whatever program happens to be written. Here they are
called directly, one rule at a time.
"""

import pytest

from monty import types as T
from monty.parser import parse
from monty.values import Duration


def pred(src: str):
    return parse(src)[0].expr


def refined(base: T.Type, src: str) -> T.RefinedT:
    return T.RefinedT(base, pred(src))


def fits(src: T.Type, dst: T.Type) -> bool:
    return T.assignable(src, dst, {})


def pretty(t: T.Type, **kw) -> str:
    return T.pretty_type(t, **kw)


CURRENCY = T.UnionT((T.lit("USD"), T.lit("AUD"), T.lit("EUR")))
NON_NEGATIVE = refined(T.NUM, "it >= 0")


# ---- widen -----------------------------------------------------------


@pytest.mark.parametrize(
    ("t", "want"),
    [
        (T.NUM, T.NUM),
        (NON_NEGATIVE, T.NUM),
        (refined(NON_NEGATIVE, "it <= 9"), T.NUM),
        (CURRENCY, T.STR),
        (T.lit(1), T.NUM),
        (T.lit(True), T.BOOL),
        (T.ListT(T.NUM), T.ListT(T.NUM)),
    ],
)
def test_widen_reaches_the_underlying_primitive(t, want):
    assert T.widen(t) == want


# ---- type_refs -------------------------------------------------------


def refs(t: T.Type) -> list[str]:
    return list(T.type_refs(t))


def test_a_bare_name_is_a_reference():
    assert refs(T.NamedT("Order")) == ["Order"]


def test_an_application_names_itself_and_its_arguments():
    assert refs(T.AppT("Pair", (T.NamedT("A"), T.NamedT("B")))) == ["Pair", "A", "B"]


@pytest.mark.parametrize("wrap", [T.ListT, T.StreamT, T.DistT, T.OptT])
def test_a_container_passes_the_reference_through(wrap):
    assert refs(wrap(T.NamedT("Order"))) == ["Order"]


def test_a_function_type_names_its_parameters_and_its_return():
    t = T.FnT((T.NamedT("A"), T.NUM), T.NamedT("B"))
    assert refs(t) == ["A", "B"]


def test_a_record_names_every_field_type():
    assert refs(T.record({"a": T.NamedT("A"), "b": T.NamedT("B")})) == ["A", "B"]


def test_a_refinement_names_its_base():
    assert refs(T.RefinedT(T.NamedT("Money"), pred("it >= 0"))) == ["Money"]


def test_a_composition_names_both_sides():
    assert refs(T.AndT(T.NamedT("A"), T.NamedT("B"))) == ["A", "B"]


def test_a_type_with_no_names_yields_nothing():
    assert refs(T.NUM) == []
    assert refs(T.record({"a": T.NUM})) == []


def test_references_nest():
    t = T.ListT(T.record({"items": T.ListT(T.NamedT("Item"))}))
    assert refs(t) == ["Item"]


# ---- merge_records ---------------------------------------------------


def merge(left, right):
    return T.merge_records(left, right)


def test_composition_takes_the_union_of_the_fields():
    got = merge(T.record({"a": T.NUM}), T.record({"b": T.STR}))
    assert got == T.record({"a": T.NUM, "b": T.STR})


def test_a_shared_field_may_repeat_itself():
    assert merge(T.record({"a": T.NUM}), T.record({"a": T.NUM})) == T.record({"a": T.NUM})


def test_a_shared_field_that_disagrees_is_refused():
    with pytest.raises(ValueError, match="'a' is num on one side of & and str on the other"):
        merge(T.record({"a": T.NUM}), T.record({"a": T.STR}))


def test_two_constraints_on_one_base_both_apply():
    got = merge(
        T.record({"n": refined(T.NUM, "it >= 0")}),
        T.record({"n": refined(T.NUM, "it <= 9")}),
    )
    label = dict(got.fields)["n"].label
    assert label == "it >= 0 and it <= 9"


def test_a_constraint_composes_with_the_bare_base():
    got = merge(T.record({"n": NON_NEGATIVE}), T.record({"n": T.NUM}))
    assert dict(got.fields)["n"].label == "it >= 0"


def test_defaults_from_the_right_win():
    got = merge(
        T.record({"c": T.STR}, {"c": "AUD"}),
        T.record({"c": T.STR}, {"c": "USD"}),
    )
    assert dict(got.defaults)["c"] == "USD"


@pytest.mark.parametrize("other", [T.NUM, T.ListT(T.NUM)])
def test_composing_something_that_is_not_a_record_is_refused(other):
    with pytest.raises(ValueError, match="& composes records"):
        merge(T.record({"a": T.NUM}), other)


# ---- substitute and instantiate --------------------------------------


A = T.TVar("A")


@pytest.mark.parametrize("wrap", [T.ListT, T.StreamT, T.DistT, T.OptT])
def test_substitution_reaches_inside_a_container(wrap):
    assert T.substitute(wrap(A), {"A": T.NUM}) == wrap(T.NUM)


def test_substitution_reaches_a_function_type():
    t = T.FnT((A,), A)
    assert T.substitute(t, {"A": T.NUM}) == T.FnT((T.NUM,), T.NUM)


def test_a_function_s_own_type_parameters_shadow_the_substitution():
    """`fn[A](x: A) -> A` binds its own A, so an outer A does not reach in."""
    t = T.FnT((A,), A, ("A",))
    assert T.substitute(t, {"A": T.NUM}) == t


def test_substitution_reaches_a_record_and_a_refinement():
    assert T.substitute(T.record({"x": A}), {"A": T.NUM}) == T.record({"x": T.NUM})
    assert T.substitute(T.RefinedT(A, pred("it >= 0")), {"A": T.NUM}).base == T.NUM


def test_an_unmentioned_variable_is_left_alone():
    assert T.substitute(A, {"B": T.NUM}) == A
    assert T.substitute(T.NUM, {"A": T.STR}) == T.NUM


def test_instantiating_a_generic_replaces_its_parameters_with_fresh_vars():
    got = T.instantiate(T.FnT((A,), A, ("A",)))
    assert got.tyvars == ()
    assert isinstance(got.params[0], T.Var)
    assert got.params[0] is got.ret


def test_two_instantiations_do_not_share_a_variable():
    t = T.FnT((A,), A, ("A",))
    assert T.instantiate(t).params[0].id != T.instantiate(t).params[0].id


@pytest.mark.parametrize("t", [T.NUM, T.FnT((T.NUM,), T.NUM)])
def test_instantiating_something_ungeneric_returns_it_unchanged(t):
    assert T.instantiate(t) is t


# ---- contains_tvar ---------------------------------------------------


@pytest.mark.parametrize(
    "t",
    [A, T.ListT(A), T.StreamT(A), T.DistT(A), T.OptT(A), T.FnT((A,), T.NUM),
     T.FnT((T.NUM,), A), T.record({"x": A}), T.RefinedT(A, pred("it >= 0"))],
)
def test_a_type_parameter_is_found_wherever_it_sits(t):
    assert T.contains_tvar(t)


@pytest.mark.parametrize("t", [T.NUM, T.ListT(T.NUM), T.record({"x": T.NUM}), T.Var()])
def test_a_type_without_parameters_says_so(t):
    assert not T.contains_tvar(t)


# ---- resolve_named ---------------------------------------------------


ORDER = T.record({"id": T.NUM})
NAMES = {"Order": ORDER, "Pair": T.AliasScheme(("A",), T.record({"a": A, "b": A}))}


def resolved(t: T.Type, tyvars=None) -> T.Type:
    return T.resolve_named(t, NAMES, tyvars)


def test_a_name_becomes_its_declared_type():
    assert resolved(T.NamedT("Order")) == ORDER


def test_a_type_parameter_in_scope_beats_a_declared_name():
    assert resolved(T.NamedT("Order"), {"Order": T.NUM}) == T.NUM


def test_an_unknown_name_is_refused():
    with pytest.raises(ValueError, match="unknown type 'Nope'"):
        resolved(T.NamedT("Nope"))
    with pytest.raises(ValueError, match="unknown type 'Nope'"):
        resolved(T.AppT("Nope", (T.NUM,)))


def test_a_generic_used_bare_says_what_it_wants():
    with pytest.raises(ValueError, match=r"Pair wants 1 type argument, as in Pair\[num\]"):
        resolved(T.NamedT("Pair"))


def test_the_plural_follows_the_count():
    names = {"Triple": T.AliasScheme(("A", "B"), T.NUM)}
    with pytest.raises(ValueError, match=r"wants 2 type arguments, as in Triple\[num, num\]"):
        T.resolve_named(T.NamedT("Triple"), names)


def test_applying_type_arguments_to_something_ungeneric_is_refused():
    with pytest.raises(ValueError, match="Order is not generic and takes no type arguments"):
        resolved(T.AppT("Order", (T.NUM,)))


def test_the_wrong_number_of_type_arguments_is_refused():
    with pytest.raises(ValueError, match="Pair wants 1 type arguments, got 2"):
        resolved(T.AppT("Pair", (T.NUM, T.STR)))


def test_an_application_substitutes_into_the_alias_body():
    assert resolved(T.AppT("Pair", (T.STR,))) == T.record({"a": T.STR, "b": T.STR})


def test_an_argument_is_itself_resolved_first():
    assert resolved(T.AppT("Pair", (T.NamedT("Order"),))) == T.record({"a": ORDER, "b": ORDER})


def test_a_composition_resolves_both_sides_then_merges():
    got = resolved(T.AndT(T.NamedT("Order"), T.record({"seen": T.DUR})))
    assert got == T.record({"id": T.NUM, "seen": T.DUR})


@pytest.mark.parametrize("wrap", [T.ListT, T.StreamT, T.DistT, T.OptT])
def test_resolution_reaches_inside_a_container(wrap):
    assert resolved(wrap(T.NamedT("Order"))) == wrap(ORDER)


def test_resolution_reaches_a_function_type():
    got = resolved(T.FnT((T.NamedT("Order"),), T.NamedT("Order")))
    assert got == T.FnT((ORDER,), ORDER)


def test_resolution_reaches_a_record_and_keeps_its_defaults():
    t = T.record({"o": T.NamedT("Order"), "n": T.NUM}, {"n": 1.0})
    got = resolved(t)
    assert dict(got.fields)["o"] == ORDER
    assert got.defaults == (("n", 1.0),)


def test_resolution_reaches_a_refinement_and_keeps_its_predicate():
    t = T.RefinedT(T.NamedT("Order"), pred("it.id >= 0"))
    got = resolved(t)
    assert got.base == ORDER and got.label == "it.id >= 0"


def test_a_type_with_no_names_comes_back_unchanged():
    assert resolved(T.NUM) is T.NUM


# ---- resolve ---------------------------------------------------------


def test_resolve_follows_a_chain_of_variables():
    a, b = T.Var(), T.Var()
    assert T.resolve(a, {a.id: b, b.id: T.NUM}) == T.NUM


def test_resolve_leaves_an_unbound_variable_alone():
    a = T.Var()
    assert T.resolve(a, {}) is a


@pytest.mark.parametrize("wrap", [T.ListT, T.StreamT, T.DistT, T.OptT])
def test_resolve_reaches_inside_a_container(wrap):
    a = T.Var()
    assert T.resolve(wrap(a), {a.id: T.NUM}) == wrap(T.NUM)


def test_resolve_reaches_a_function_type_and_a_record():
    a = T.Var()
    assert T.resolve(T.FnT((a,), a), {a.id: T.NUM}) == T.FnT((T.NUM,), T.NUM)
    assert T.resolve(T.record({"x": a}), {a.id: T.NUM}) == T.record({"x": T.NUM})


def test_resolve_leaves_a_refinement_whole():
    """Resolving inside would drop the predicate, which is the only thing
    that distinguishes the type from its base."""
    assert T.resolve(NON_NEGATIVE, {}) is NON_NEGATIVE


# ---- assignable ------------------------------------------------------


def test_a_type_flows_into_itself():
    assert fits(T.NUM, T.NUM)
    assert fits(T.record({"a": T.NUM}), T.record({"a": T.NUM}))


def test_unrelated_primitives_do_not_flow():
    assert not fits(T.NUM, T.STR)
    assert not fits(T.NUM, T.ListT(T.NUM))


def test_a_variable_on_either_side_binds():
    subst: dict = {}
    a = T.Var()
    assert T.assignable(T.NUM, a, subst) and subst[a.id] == T.NUM
    b = T.Var()
    assert T.assignable(b, T.STR, subst) and subst[b.id] == T.STR


def test_a_bound_variable_is_followed_before_it_is_compared():
    a = T.Var()
    subst = {a.id: T.NUM}
    assert T.assignable(a, T.NUM, subst)
    assert not T.assignable(a, T.STR, subst)


def test_a_value_flows_into_an_optional_of_its_type():
    assert fits(T.NUM, T.OptT(T.NUM))
    assert not fits(T.STR, T.OptT(T.NUM))


def test_missing_flows_into_any_optional():
    assert fits(T.MISSING, T.OptT(T.NUM))
    assert not fits(T.MISSING, T.NUM)


def test_an_optional_flows_into_an_optional_of_a_wider_type():
    assert fits(T.OptT(T.REGION), T.OptT(T.IMAGE))
    assert not fits(T.OptT(T.NUM), T.OptT(T.STR))


def test_an_optional_does_not_flow_into_a_bare_type():
    assert not fits(T.OptT(T.NUM), T.NUM)


def test_a_refinement_flows_in_as_its_base():
    assert fits(NON_NEGATIVE, T.NUM)


def test_a_base_does_not_flow_into_a_refinement_unchecked():
    assert not fits(T.NUM, NON_NEGATIVE)


def test_a_literal_flows_into_the_same_literal_and_no_other():
    assert fits(T.lit("USD"), T.lit("USD"))
    assert not fits(T.lit("AUD"), T.lit("USD"))


def test_a_literal_flows_into_a_union_that_lists_it():
    assert fits(T.lit("USD"), CURRENCY)
    assert not fits(T.lit("GBP"), CURRENCY)


def test_a_literal_flows_into_its_own_primitive():
    assert fits(T.lit("USD"), T.STR)
    assert not fits(T.lit("USD"), T.NUM)


def test_a_union_flows_into_a_union_that_covers_it():
    assert fits(T.UnionT((T.lit("USD"),)), CURRENCY)
    assert not fits(T.UnionT((T.lit("USD"), T.lit("GBP"))), CURRENCY)


def test_a_union_flows_into_its_own_primitive():
    assert fits(CURRENCY, T.STR)
    assert not fits(CURRENCY, T.NUM)


def test_an_opaque_type_flows_into_its_supertype_only():
    assert fits(T.REGION, T.IMAGE)
    assert fits(T.CLIP, T.VIDEO)
    assert not fits(T.IMAGE, T.REGION)
    assert not fits(T.IMAGE, T.AUDIO)


@pytest.mark.parametrize("wrap", [T.StreamT, T.DistT])
def test_an_immutable_container_flows_when_its_element_does(wrap):
    assert fits(wrap(T.REGION), wrap(T.IMAGE))
    assert not fits(wrap(T.NUM), wrap(T.STR))


def test_mutable_containers_are_invariant():
    assert not fits(T.ListT(T.REGION), T.ListT(T.IMAGE))
    assert not fits(T.MapT(T.STR, T.REGION), T.MapT(T.STR, T.IMAGE))
    assert not fits(T.SetT(T.REGION), T.SetT(T.IMAGE))


def test_invariant_generic_elements_do_not_bind_a_variable_to_itself():
    left, right = T.Var(), T.Var()
    subst = {}
    assert T.assignable(T.ListT(left), T.ListT(right), subst)
    assert T.resolve(left, subst) == T.resolve(right, subst)


def test_a_record_may_have_more_fields_than_its_destination():
    assert fits(T.record({"a": T.NUM, "b": T.STR}), T.record({"a": T.NUM}))
    assert not fits(T.record({"a": T.NUM}), T.record({"a": T.NUM, "b": T.NUM}))
    assert not fits(T.record({"a": T.NUM}), T.record({"b": T.NUM}))


def test_mutable_record_fields_are_invariant():
    assert not fits(T.record({"a": T.REGION}), T.record({"a": T.IMAGE}))
    assert not fits(T.record({"a": T.NUM}), T.record({"a": T.STR}))


def test_a_function_needs_the_same_number_of_parameters():
    assert not fits(T.FnT((T.NUM,), T.NUM), T.FnT((), T.NUM))


def test_a_function_s_parameters_go_the_other_way():
    """A function that takes an Image can stand in where one taking a
    Region is wanted. It accepts everything the slot will send it."""
    assert fits(T.FnT((T.IMAGE,), T.NUM), T.FnT((T.REGION,), T.NUM))
    assert not fits(T.FnT((T.REGION,), T.NUM), T.FnT((T.IMAGE,), T.NUM))


def test_a_function_s_return_goes_the_usual_way():
    assert fits(T.FnT((), T.REGION), T.FnT((), T.IMAGE))
    assert not fits(T.FnT((), T.IMAGE), T.FnT((), T.REGION))


# ---- pretty_type -----------------------------------------------------


@pytest.mark.parametrize(
    ("t", "want"),
    [
        (T.NUM, "num"),
        (T.IMAGE, "Image"),
        (T.ListT(T.NUM), "num[]"),
        (T.ListT(T.ListT(T.NUM)), "num[][]"),
        (T.DistT(T.NUM), "Dist[num]"),
        (T.StreamT(T.NUM), "Stream[num]"),
        (T.OptT(T.NUM), "num?"),
        (T.record({"a": T.NUM}), "{a: num}"),
        (T.record({"b": T.STR, "a": T.NUM}), "{a: num, b: str}"),
        (T.lit("USD"), '"USD"'),
        (T.lit(1), "1"),
        (T.lit(True), "true"),
        (CURRENCY, '"USD" or "AUD" or "EUR"'),
        (NON_NEGATIVE, "num where it >= 0"),
        (T.TVar("A"), "A"),
        (T.NamedT("Order"), "Order"),
        (T.AppT("Pair", (T.NUM, T.STR)), "Pair[num, str]"),
        (T.AliasScheme(("A",), T.ListT(T.TVar("A"))), "[A] A[]"),
        (T.AndT(T.NamedT("A"), T.NamedT("B")), "A & B"),
        (T.Var(), "?"),
        (T.FnT((T.NUM,), T.STR), "fn(num) -> str"),
        (T.FnT((), T.NUM), "fn() -> num"),
    ],
)
def test_how_a_type_reads(t, want):
    assert pretty(t) == want


@pytest.mark.parametrize(
    "inner", [T.FnT((), T.NUM), CURRENCY, NON_NEGATIVE]
)
def test_a_type_that_would_read_ambiguously_is_bracketed(inner):
    assert pretty(T.ListT(inner)) == f"({pretty(inner)})[]"
    assert pretty(T.OptT(inner)) == f"({pretty(inner)})?"


def test_a_long_union_reads_as_a_membership():
    long = T.UnionT(tuple(T.lit(c) for c in "abcd"))
    assert pretty(long) == 'str in ["a", "b", "c", "d"]'


def test_a_named_function_parameter_reads_with_its_name():
    t = T.FnT((T.NUM, T.STR), T.NUM, (), (), ("x", "label"))
    assert pretty(t) == "fn(x: num, label: str) -> num"


def test_an_optional_parameter_says_it_has_a_default():
    t = T.FnT((T.NUM, T.STR), T.NUM, (), (), ("x", "label"), 1)
    assert pretty(t) == "fn(x: num, label: str = ...) -> num"


def test_a_generic_function_lists_its_type_parameters():
    t = T.FnT((T.TVar("A"),), T.TVar("A"), ("A",))
    assert pretty(t) == "fn[A](A) -> A"


def test_a_record_default_is_shown():
    assert pretty(T.record({"c": T.STR}, {"c": "AUD"})) == '{c: str = "AUD"}'
    assert pretty(T.record({"d": T.DUR}, {"d": Duration(3.0)})) == "{d: dur = 3s}"


def test_a_variable_is_resolved_before_it_is_rendered():
    a = T.Var()
    assert pretty(T.ListT(a), subst={a.id: T.NUM}) == "num[]"


def test_an_optional_of_an_unbound_variable_reads_as_missing():
    """`missing` is all that is known about it, and `?` on its own says
    nothing at all."""
    assert pretty(T.OptT(T.Var()), subst={}) == "missing"


def test_a_declared_name_is_preferred_over_the_structure():
    order = T.record({"id": T.NUM})
    assert pretty(order, names={order: "Order"}) == "Order"
    assert pretty(T.ListT(order), names={order: "Order"}) == "Order[]"


def test_a_primitive_keeps_its_own_name():
    assert pretty(T.NUM, names={T.NUM: "Weird"}) == "num"


def test_a_type_that_cannot_be_looked_up_falls_back_to_its_structure():
    """The name table is keyed on the type, and a malformed one need not
    be hashable. Rendering it is how the error saying so gets written."""
    unhashable = T.FnT(([],), T.NUM)
    assert pretty(unhashable, names={T.NUM: "n"}) == "fn([]) -> num"
