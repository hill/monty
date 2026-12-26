"""The Mentat static-analysis service and its agent-facing protocol."""

import json
import subprocess
import sys
from pathlib import Path

import pytest

from monty import cli
from monty.errors import MontyError
from monty.format import format_source
from monty.interp import Interpreter
from monty.mentat import QUERY_DOCS, Mentat, analyse_source, semantic_diff

HOLE_SOURCE = """\
type Order = {total: num, tax: num}

fn owed(order: Order) -> num {
  return order.total + ?
}
"""

ROOT = Path(__file__).parent.parent


def test_agent_guidance_covers_the_complete_mentat_protocol():
    skill = (ROOT / "skills" / "use-monty-mentat" / "SKILL.md").read_text()
    reference = (
        ROOT / "skills" / "use-monty-mentat" / "references" / "protocol-and-examples.md"
    ).read_text()
    discovery = (ROOT / "llms.txt").read_text()

    for query in QUERY_DOCS:
        assert f"`{query}`" in skill
    assert "monty_ask" in skill
    assert "monty mentat" in skill
    assert "monty ask" in skill
    assert "source hash" in skill.lower()
    assert "## Contents" in reference
    assert "skills/use-monty-mentat/SKILL.md" in discovery


def test_a_hole_checks_and_keeps_its_expected_type():
    analysis = analyse_source(HOLE_SOURCE)

    assert analysis.diagnostics == []
    assert len(analysis.holes) == 1
    hole = analysis.holes[0]
    assert hole.address == "owed/body/0/value/right"
    assert hole.required == "num"


def test_holes_round_trip_through_the_formatter():
    assert format_source("fn answer()->num{return ?}\n") == (
        "fn answer() -> num {\n  return ?\n}\n"
    )


def test_a_program_with_an_unreached_hole_never_runs():
    with pytest.raises(MontyError, match="typed hole"):
        Interpreter().run("fn unfinished() -> num { return ? }\nprint(\"should not run\")\n")


def test_lint_reports_a_typed_hole_as_incomplete(monkeypatch, tmp_path, capsys):
    (tmp_path / "main.mt").write_text("fn unfinished() -> num { return ? }\n")
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit) as exit_:
        cli.main(["lint"])

    assert exit_.value.code == 1
    assert "typed hole" in capsys.readouterr().err


def test_fits_ranks_local_fields_before_calls():
    answer = Mentat.from_source(HOLE_SOURCE).ask(
        {"ask": "fits", "path": "main.mt", "at": "owed/body/0/value/right"}
    )

    assert answer["ok"] is True
    assert answer["required"] == "num"
    expressions = [candidate["expression"] for candidate in answer["candidates"]]
    assert expressions[:2] == ["order.tax", "order.total"]


def test_surface_is_structured_and_excludes_private_names():
    source = """\
type Order = {total: num}
fn total(order: Order) -> num { return order.total }
fn _helper() -> num { return 1 }
"""
    answer = Mentat.from_source(source).ask({"ask": "surface", "path": "main.mt"})

    assert answer["ok"] is True
    assert [
        {key: definition[key] for key in ("kind", "name", "type")}
        for definition in answer["definitions"]
    ] == [
        {"kind": "type", "name": "Order", "type": "{total: num}"},
        {"kind": "function", "name": "total", "type": "fn(order: Order) -> num"},
    ]
    assert answer["definitions"][1]["type_data"]["kind"] == "function"


def test_path_finds_a_short_pure_composition():
    source = """\
type Order = {total: num}
fn decode(raw: Json) -> Order { return raw as Order }
fn total(order: Order) -> num { return order.total }
fn report(raw: Json) -> num { return ? }
"""
    answer = Mentat.from_source(source).ask(
        {"ask": "path", "path": "main.mt", "at": "report/body/0/value"}
    )

    assert answer["ok"] is True
    assert answer["paths"][0]["expression"] == "total(decode(raw))"
    assert answer["paths"][0]["steps"] == 2


def test_holes_query_discovers_stable_addresses_and_types():
    source = "fn pair() -> (num, str) { return (?, ?) }\n"

    answer = Mentat.from_source(source).ask({"ask": "holes", "path": "main.mt"})

    assert answer["ok"] is True
    assert answer["holes"] == [
        {
            "address": "pair/body/0/value/items/0",
            "definition": "pair",
            "inferred": "num",
            "location": {"col": 35, "line": 1},
            "required": "num",
            "type_data": {"display": "num", "kind": "primitive", "name": "num"},
        },
        {
            "address": "pair/body/0/value/items/1",
            "definition": "pair",
            "inferred": "str",
            "location": {"col": 38, "line": 1},
            "required": "str",
            "type_data": {"display": "str", "kind": "primitive", "name": "str"},
        },
    ]


def test_describe_makes_the_protocol_self_describing():
    answer = Mentat.from_source("").ask({"ask": "describe"})

    assert answer["ok"] is True
    assert answer["protocol"] == "monty-mentat/1"
    assert "holes" in answer["queries"]
    assert answer["queries"]["impact"]["runs_code"] is False


def test_type_at_returns_a_machine_readable_type():
    answer = Mentat.from_source(HOLE_SOURCE).ask(
        {"ask": "type-at", "path": "main.mt", "at": "owed/body/0/value/right"}
    )

    assert answer["type_data"] == {
        "display": "num",
        "kind": "primitive",
        "name": "num",
    }


def test_fit_candidates_include_machine_applicable_edits():
    answer = Mentat.from_source(HOLE_SOURCE).ask(
        {"ask": "fits", "path": "main.mt", "at": "owed/body/0/value/right"}
    )

    assert answer["candidates"][0]["edit"] == {
        "at": "owed/body/0/value/right",
        "kind": "replace-expression",
        "text": "order.tax",
    }


def test_definition_fingerprints_ignore_comments_formatting_and_local_names():
    before = "fn twice(value: num) -> num { let result = value * 2\n return result }\n"
    after = """\
# the public explanation changed
fn twice(number: num) -> num {
  let answer = number * 2
  return answer
}
"""

    left = analyse_source(before).definition("twice")
    right = analyse_source(after).definition("twice")

    assert left.structure_hash == right.structure_hash
    assert left.source_hash != right.source_hash
    assert left.interface_hash == right.interface_hash


def test_definition_fingerprints_change_with_meaning():
    before = analyse_source("fn rate(x: num) -> num { return x * 0.1 }\n").definition("rate")
    after = analyse_source("fn rate(x: num) -> num { return x * 0.2 }\n").definition("rate")

    assert before.structure_hash != after.structure_hash


def test_source_fingerprint_covers_the_complete_definition_text():
    before = analyse_source("fn value() -> num {\n  return 1\n}\n").definition("value")
    after = analyse_source("fn value() -> num {\n  return 1\n  }\n").definition("value")

    assert before.source_hash != after.source_hash
    assert before.structure_hash == after.structure_hash


def test_unrelated_definitions_do_not_change_existing_fingerprints():
    before = analyse_source("fn fee(x: num) -> num { return x * 0.1 }\n").definition("fee")
    after = analyse_source(
        "fn unrelated() -> str { return \"hello\" }\n"
        "fn fee(x: num) -> num { return x * 0.1 }\n"
    ).definition("fee")

    assert before.structure_hash == after.structure_hash
    assert before.interface_hash == after.interface_hash
    assert before.closure_hash == after.closure_hash


def test_a_dependency_change_is_distinct_from_a_body_change():
    before = """\
fn rate() -> num { return 0.1 }
fn fee(total: num) -> num { return total * rate() }
"""
    after = before.replace("0.1", "0.2")

    changes = {item["after"]: item["change"] for item in semantic_diff(before, after)["definitions"]}

    assert changes == {"fee": "dependency", "rate": "implementation"}


def test_semantic_diff_separates_spelling_body_and_interface_changes():
    spelling = semantic_diff(
        "fn fee(total: num) -> num { return total * 0.1 }\n",
        "# note\nfn fee(value: num) -> num { return value * 0.1 }\n",
    )
    body = semantic_diff(
        "fn fee(total: num) -> num { return total * 0.1 }\n",
        "fn fee(total: num) -> num { return total * 0.2 }\n",
    )
    interface = semantic_diff(
        "fn fee(total: num) -> num { return total * 0.1 }\n",
        "fn fee(total: str) -> num { return 0 }\n",
    )

    assert spelling["definitions"][0]["change"] == "spelling"
    assert body["definitions"][0]["change"] == "implementation"
    assert interface["definitions"][0]["change"] == "interface"


def test_dependents_come_from_resolved_references(tmp_path, monkeypatch):
    # The answer covers every monty file under the working directory.
    monkeypatch.chdir(tmp_path)
    source = """\
fn base(x: num) -> num { return x * 2 }
fn middle(x: num) -> num { return base(x) }
fn top(x: num) -> num { return middle(x) }
fn unrelated() -> num { return 0 }
"""
    answer = Mentat.from_source(source).ask(
        {"ask": "dependents", "path": "main.mt", "of": "base", "transitive": True}
    )

    assert answer["ok"] is True
    assert answer["dependents"] == ["middle", "top"]


def test_dependents_include_importing_definitions(tmp_path):
    (tmp_path / "fees.mt").write_text(
        "fn fee(total: num) -> num { return total * 0.1 }\n"
    )
    (tmp_path / "main.mt").write_text(
        'use "./fees"\n'
        "fn invoice(total: num) -> num { return fees.fee(total) }\n"
        "fn report(total: num) -> num { return invoice(total) }\n"
    )

    answer = Mentat(tmp_path).ask(
        {
            "ask": "dependents",
            "path": "fees.mt",
            "of": "fee",
            "transitive": True,
        }
    )

    assert answer["ok"] is True
    assert answer["dependents"] == ["main.mt::invoice", "main.mt::report"]
    assert answer["sites"][0] == {"definition": "invoice", "path": "main.mt"}


def test_impact_checks_an_unsaved_replacement(tmp_path):
    path = tmp_path / "main.mt"
    path.write_text(
        "fn fee(total: num) -> num { return total * 0.1 }\n"
        "fn invoice(total: num) -> num { return fee(total) }\n"
    )
    proposed = (
        "fn fee(total: str) -> num { return 0 }\n"
        "fn invoice(total: num) -> num { return fee(total) }\n"
    )

    answer = Mentat(tmp_path).ask(
        {"ask": "impact", "path": "main.mt", "source": proposed}
    )

    assert answer["ok"] is True
    assert answer["interface_changes"] == ["fee"]
    assert answer["diagnostics"][0]["definition"] == "invoice"
    assert "argument" in answer["diagnostics"][0]["message"]


def test_impact_rechecks_importing_files_without_writing_the_change(tmp_path):
    library = tmp_path / "fees.mt"
    library.write_text("fn fee(total: num) -> num { return total * 0.1 }\n")
    (tmp_path / "main.mt").write_text(
        'use "./fees"\n'
        "fn invoice(total: num) -> num { return fees.fee(total) }\n"
    )
    proposed = "fn fee(total: str) -> num { return 0 }\n"

    answer = Mentat(tmp_path).ask(
        {"ask": "impact", "path": "fees.mt", "source": proposed}
    )

    assert answer["ok"] is True
    assert library.read_text() != proposed
    diagnostic = next(item for item in answer["diagnostics"] if item["path"] == "main.mt")
    assert diagnostic["definition"] == "invoice"
    assert "argument" in diagnostic["message"]


@pytest.mark.skip(reason="docs/mentat.md describes version 2 of the protocol, which the Rust build speaks")
def test_impact_documentation_uses_the_live_diagnostic(tmp_path):
    (tmp_path / "fees.mt").write_text(
        "fn fee(total: num) -> num { return total * 0.1 }\n"
    )
    (tmp_path / "main.mt").write_text(
        'use "./fees"\n'
        "fn invoice(total: num) -> num { return fees.fee(total) }\n"
    )

    answer = Mentat(tmp_path).ask(
        {
            "ask": "impact",
            "path": "fees.mt",
            "source": "fn fee(total: str) -> num { return 0 }\n",
        }
    )
    message = answer["diagnostics"][0]["message"]
    documentation = (ROOT / "docs" / "mentat.md").read_text()

    assert f'"message": "{message}"' in documentation


def test_budget_shortens_ranked_results_and_says_so():
    answer = Mentat.from_source(HOLE_SOURCE).ask(
        {
            "ask": "fits",
            "path": "main.mt",
            "at": "owed/body/0/value/right",
            "budget": 170,
        }
    )

    assert answer["complete"] is False
    assert len(json.dumps(answer, separators=(",", ":"))) <= 260


def test_a_warm_server_bounds_unsaved_source_cache_growth():
    mentat = Mentat.from_source("fn value() -> num { return 0 }\n")

    for value in range(140):
        reply = mentat.ask(
            {
                "ask": "surface",
                "path": "main.mt",
                "source": f"fn value() -> num {{ return {value} }}\n",
            }
        )
        assert reply["ok"] is True

    assert len(mentat.cache) == 128


def test_mentat_process_speaks_json_lines(tmp_path):
    (tmp_path / "main.mt").write_text(HOLE_SOURCE)
    process = subprocess.run(
        [sys.executable, "-m", "monty.cli", "mentat", str(tmp_path)],
        input=(
            json.dumps({"ask": "surface", "path": "main.mt"})
            + "\n"
            + json.dumps(
                {"ask": "type-at", "path": "main.mt", "at": "owed/body/0/value/right"}
            )
            + "\n"
        ),
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )

    replies = [json.loads(line) for line in process.stdout.splitlines()]
    assert process.returncode == 0
    assert replies[0]["ok"] is True
    assert replies[1]["required"] == "num"
    assert process.stderr == ""


def test_malformed_mentat_requests_do_not_stop_the_server(tmp_path):
    process = subprocess.run(
        [sys.executable, "-m", "monty.cli", "mentat", str(tmp_path)],
        input='"bad"\n{"ask":"unknown"}\n',
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )

    replies = [json.loads(line) for line in process.stdout.splitlines()]
    assert replies[0]["ok"] is False
    assert replies[1]["ok"] is False
    assert replies[1]["error"]["code"] == "unknown-query"


def test_one_shot_ask_command_returns_the_protocol_response(tmp_path):
    (tmp_path / "main.mt").write_text(HOLE_SOURCE)
    request = json.dumps({"ask": "holes", "path": "main.mt"})

    process = subprocess.run(
        [sys.executable, "-m", "monty.cli", "ask", request, str(tmp_path)],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )

    reply = json.loads(process.stdout)
    assert process.returncode == 0
    assert reply["ok"] is True
    assert reply["holes"][0]["required"] == "num"


def test_diff_command_has_json_for_agent_workflows(tmp_path):
    before = tmp_path / "before.mt"
    after = tmp_path / "after.mt"
    before.write_text("fn rate() -> num { return 0.1 }\n")
    after.write_text("fn rate() -> num { return 0.2 }\n")

    process = subprocess.run(
        [sys.executable, "-m", "monty.cli", "diff", str(before), str(after), "--json"],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )

    reply = json.loads(process.stdout)
    assert process.returncode == 1
    assert reply["definitions"][0]["change"] == "implementation"
