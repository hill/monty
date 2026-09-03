import os
import pty
import re
import select
import subprocess
import sys
import time

import pytest

from monty import repl as R
from monty.lineedit import Decoder, Editor


def keys(*chunks: bytes) -> list[tuple[str, str]]:
    decoder = Decoder()
    for chunk in chunks:
        decoder.feed(chunk)
    return decoder.keys


def editor(text: str = "", col: int | None = None, **kwargs) -> Editor:
    e = Editor(**kwargs)
    e.load(text)
    if col is not None:
        e.col = col
    return e


# decoding


def test_printable_and_control_bytes_become_keys():
    assert keys(b"ab") == [("char", "a"), ("char", "b")]
    assert keys(b"\r\t\x7f") == [("enter", ""), ("tab", ""), ("backspace", "")]
    assert keys(b"\x03\x04\x0c") == [("interrupt", ""), ("eof", ""), ("clear", "")]
    assert keys(b"\x01\x05\x0b\x15\x17") == [
        ("home", ""),
        ("end", ""),
        ("kill-line", ""),
        ("kill-start", ""),
        ("kill-word", ""),
    ]


def test_escape_sequences_become_names():
    assert keys(b"\x1b[A\x1b[B\x1b[C\x1b[D") == [
        ("up", ""),
        ("down", ""),
        ("right", ""),
        ("left", ""),
    ]
    assert keys(b"\x1b[3~") == [("delete", "")]
    assert keys(b"\x1b[Z") == [("backtab", "")]
    assert keys(b"\x1b[1;3D\x1b[1;5C") == [("word-left", ""), ("word-right", "")]


def test_every_binding_that_opens_a_line():
    for sequence in (b"\n", b"\x1b\r", b"\x1b\n", b"\x1b[13;2u", b"\x1b[13;5u", b"\x1b[27;2;13~"):
        assert keys(sequence) == [("newline", "")], sequence


def test_a_sequence_split_across_reads_waits_for_the_rest():
    decoder = Decoder()
    decoder.feed(b"\x1b")
    decoder.feed(b"[")
    assert decoder.keys == []
    decoder.feed(b"A")
    assert decoder.keys == [("up", "")]


def test_a_character_split_across_reads_waits_for_the_rest():
    decoder = Decoder()
    decoder.feed("€".encode()[:2])
    assert decoder.keys == []
    decoder.feed("€".encode()[2:])
    assert decoder.keys == [("char", "€")]


def test_an_unbound_sequence_is_dropped_whole():
    assert keys(b"\x1b[200~x") == [("char", "x")]


def test_an_alt_key_nothing_is_bound_to_is_dropped():
    assert keys(b"\x1bqx") == [("char", "x")]


def test_a_control_byte_nothing_is_bound_to_is_dropped():
    assert keys(b"\x07x") == [("char", "x")]


def test_characters_of_every_width_decode():
    assert keys("é€𝄞".encode()) == [("char", "é"), ("char", "€"), ("char", "𝄞")]


def test_a_byte_that_is_not_utf8_is_dropped_one_at_a_time():
    assert keys(b"\xc3(") == [("char", "(")]


def test_keys_pop_in_order():
    decoder = Decoder()
    decoder.feed(b"hi")
    assert decoder.next() == ("char", "h")
    assert decoder.next() == ("char", "i")
    assert decoder.next() is None


# editing


def test_enter_submits_a_finished_entry_and_opens_a_line_otherwise():
    done = editor("let x = 1", accept=lambda text: True)
    assert done.key("enter") == "submit"

    open_block = editor("type R = {", accept=lambda text: False)
    assert open_block.key("enter") is None
    assert open_block.lines == ["type R = {", "  "]


def test_the_newline_key_opens_a_line_even_when_the_entry_is_finished():
    e = editor("let x = 1", accept=lambda text: True)
    assert e.key("newline") is None
    assert e.lines == ["let x = 1", ""]


def test_a_new_line_copies_the_indent_and_deepens_after_an_opener():
    e = editor("  let xs = [")
    e.key("newline")
    assert e.lines[1] == "    "
    e.key("newline")
    assert e.lines[2] == "    "  # no opener at the end, so the depth holds


def test_a_closing_bracket_typed_on_a_blank_line_dedents():
    e = editor("type R = {\n  ")
    e.key("char", "}")
    assert e.lines == ["type R = {", "}"]
    assert e.col == 1


def test_a_closing_bracket_after_code_is_left_alone():
    e = editor("  f(1")
    e.key("char", ")")
    assert e.lines == ["  f(1)"]


def test_tab_indents_where_only_whitespace_precedes_it():
    e = editor("")
    e.key("tab")
    assert e.lines == ["  "]
    e.key("tab")
    assert e.lines == ["    "]


def test_tab_lands_on_a_multiple_of_the_indent():
    e = editor(" ")
    e.key("tab")
    assert e.lines == ["  "]


def test_backspace_over_indent_removes_a_whole_level():
    e = editor("    ")
    e.key("backspace")
    assert e.lines == ["  "]
    e.key("backspace")
    assert e.lines == [""]


def test_shift_tab_removes_a_level():
    e = editor("    x", col=5)
    e.key("backtab")
    assert e.lines == ["  x"]
    assert e.col == 3


def test_tab_completes_where_a_word_precedes_it():
    e = editor("cro", complete=lambda word, prefix: ["crowd"])
    e.key("tab")
    assert e.lines == ["crowd"]
    assert e.col == 5


def test_tab_inserts_only_what_the_candidates_share():
    e = editor("st", complete=lambda word, prefix: ["stream", "strict"])
    e.key("tab")
    assert e.lines == ["str"]
    assert e.listing is None


def test_tab_that_cannot_narrow_offers_the_candidates():
    e = editor("str", complete=lambda word, prefix: ["stream", "strict"])
    e.key("tab")
    assert e.lines == ["str"]
    assert e.listing == ["stream", "strict"]
    e.key("char", "i")
    assert e.listing is None


def test_completion_keeps_the_text_after_the_cursor():
    e = editor("cro)", col=3, complete=lambda word, prefix: ["crowd"])
    e.key("tab")
    assert e.lines == ["crowd)"]


def test_backspace_at_the_start_of_a_line_joins_it_to_the_one_above():
    e = editor("let x = 1\nlet y = 2")
    e.col = 0
    e.key("backspace")
    assert e.lines == ["let x = 1let y = 2"]
    assert e.col == 9


def test_killing_by_line_word_and_start():
    e = editor("let x = 1", col=4)
    e.key("kill-line")
    assert e.lines == ["let "]

    e = editor("let x = 1", col=9)
    e.key("kill-word")
    assert e.lines == ["let x = "]

    e = editor("let x = 1", col=4)
    e.key("kill-start")
    assert e.lines == ["x = 1"]
    assert e.col == 0


def test_ctrl_d_leaves_an_empty_entry_and_deletes_forward_otherwise():
    assert editor("").key("eof") == "eof"
    e = editor("abc", col=0)
    assert e.key("eof") is None
    assert e.lines == ["bc"]


def test_up_and_down_move_inside_a_block_before_reaching_history():
    e = editor("one\ntwo", history=["past"])
    assert (e.row, e.col) == (1, 3)
    e.key("up")
    assert (e.row, e.col) == (0, 3)
    e.key("up")
    assert e.text == "past"


def test_history_walks_back_and_restores_the_draft():
    e = editor("draft", history=["first", "second"])
    e.key("up")
    assert e.text == "second"
    e.key("up")
    assert e.text == "first"
    e.key("up")
    assert e.text == "first"  # nothing older
    e.key("down")
    assert e.text == "second"
    e.key("down")
    assert e.text == "draft"


def test_a_recalled_block_arrives_whole():
    e = editor("", history=["type R = {\n  a: num\n}"])
    e.key("up")
    assert e.lines == ["type R = {", "  a: num", "}"]
    assert (e.row, e.col) == (2, 1)


def test_down_at_the_end_of_an_entry_without_history_stays_put():
    e = editor("only")
    e.key("down")
    assert e.text == "only"


def test_down_moves_inside_a_block():
    e = editor("one\ntwolong")
    e.row, e.col = 0, 3
    e.key("down")
    assert (e.row, e.col) == (1, 3)

    e.row, e.col = 1, 7
    e.key("up")
    assert (e.row, e.col) == (0, 3)  # the shorter line ends sooner


def test_ctrl_c_asks_to_abandon_the_entry():
    assert editor("half a th").key("interrupt") == "interrupt"


def test_left_and_right_step_over_the_line_break():
    e = editor("ab\ncd")
    e.row, e.col = 0, 2
    e.key("right")
    assert (e.row, e.col) == (1, 0)
    e.key("right")
    assert (e.row, e.col) == (1, 1)
    e.key("left")
    e.key("left")
    assert (e.row, e.col) == (0, 2)


def test_left_at_the_start_and_right_at_the_end_do_nothing():
    e = editor("ab", col=0)
    e.key("left")
    assert (e.row, e.col) == (0, 0)

    e.col = 2
    e.key("right")
    assert (e.row, e.col) == (0, 2)


def test_backspace_at_the_very_start_does_nothing():
    e = editor("ab", col=0)
    e.key("backspace")
    assert e.lines == ["ab"]


def test_delete_at_the_end_of_a_line_pulls_the_next_one_up():
    e = editor("ab\ncd")
    e.row, e.col = 0, 2
    e.key("delete")
    assert e.lines == ["abcd"]

    e.col = 4
    e.key("delete")
    assert e.lines == ["abcd"]


def test_the_word_keys_cross_the_space_between_words():
    e = editor("let x = 1", col=9)
    e.key("word-left")
    assert e.col == 8
    e.key("word-left")
    assert e.col == 6
    e.key("word-right")
    assert e.col == 7
    e.key("word-right")
    assert e.col == 9


def test_home_and_end_reach_the_edges_of_the_line():
    e = editor("  let x = 1", col=5)
    e.key("home")
    assert e.col == 0
    e.key("end")
    assert e.col == 11


def test_shift_tab_on_a_line_with_no_indent_does_nothing():
    e = editor("let x = 1", col=3)
    e.key("backtab")
    assert e.lines == ["let x = 1"]
    assert e.col == 3


def test_tab_with_nothing_to_complete_leaves_the_line_alone():
    e = editor("wobble", complete=lambda word, prefix: [])
    e.key("tab")
    assert e.lines == ["wobble"]


def test_tab_on_a_word_that_is_already_whole_offers_nothing():
    e = editor("crowd", complete=lambda word, prefix: ["crowd"])
    e.key("tab")
    assert e.lines == ["crowd"]
    assert e.listing is None


def test_a_key_the_editor_has_no_use_for_leaves_the_entry_alone():
    e = editor("let x = 1", col=4)
    assert e.key("clear") is None
    assert e.lines == ["let x = 1"]
    assert e.col == 4


def test_reset_empties_the_buffer_and_forgets_the_draft():
    e = editor("draft", history=["past"])
    e.key("up")
    e.reset()
    assert e.lines == [""]
    assert (e.row, e.col) == (0, 0)
    assert e.hindex is None
    assert e.draft == ""


# rendering


def test_a_short_entry_draws_one_row_and_places_the_cursor():
    frame, crow = editor("let x = 1").render(40)
    assert frame == "\r\x1b[J let x = 1\r\x1b[10C"
    assert crow == 0


def test_a_long_line_wraps_short_of_the_terminal_edge():
    e = editor("a" * 50)
    rows = e.wrap(20)
    assert rows == [(0, 0, 18), (0, 18, 36), (0, 36, 50)]
    assert e.cursor(rows) == (2, 15)
    frame, crow = e.render(20)
    assert frame == (
        "\r\x1b[J"
        " " + "a" * 18 + "\r\n"
        " " + "a" * 18 + "\r\n"
        " " + "a" * 14 + "\r\x1b[15C"
    )
    assert crow == 2


def test_the_redraw_climbs_back_over_the_previous_drawing():
    frame, _ = editor("x").render(40, above=3)
    assert frame.startswith("\x1b[3A\r\x1b[J")


def test_the_cursor_returns_to_a_row_above_the_last():
    e = editor("one\ntwo\nthree")
    e.row, e.col = 0, 1
    frame, crow = e.render(40)
    assert crow == 0
    assert frame.endswith("\x1b[2A\r\x1b[2C")


def test_colour_is_clipped_to_the_row_it_lands_on():
    e = Editor(spans=lambda line: [(0, 6, "\x1b[35m")])
    e.load("abcdef")
    assert e._paint("abcdef", 0, 3) == "\x1b[35mabc\x1b[0m"
    assert e._paint("abcdef", 3, 6) == "\x1b[35mdef\x1b[0m"


def test_colour_that_lands_on_another_row_is_left_out():
    e = Editor(spans=lambda line: [(0, 3, "\x1b[35m")])
    e.load("abcdef")
    assert e._paint("abcdef", 3, 6) == "def"


def test_candidates_print_in_columns_that_fit_the_terminal():
    from monty.lineedit import _columns

    assert _columns(["ab", "cd", "ef"], 12) == "ab  cd\nef\n"


def test_the_raw_editor_stands_aside_for_a_pipe_or_a_dumb_terminal(monkeypatch):
    import sys as S

    from monty.lineedit import usable

    class Tty:
        def isatty(self):
            return True

    monkeypatch.setenv("TERM", "xterm")
    monkeypatch.delenv("NO_COLOR", raising=False)
    monkeypatch.setattr(S.stdout, "isatty", lambda: True, raising=False)
    assert usable(Tty()) is True

    monkeypatch.setenv("TERM", "dumb")
    assert usable(Tty()) is False

    monkeypatch.setenv("TERM", "xterm")
    monkeypatch.setenv("NO_COLOR", "1")
    assert usable(Tty()) is True

    monkeypatch.delenv("NO_COLOR")
    monkeypatch.setitem(S.modules, "termios", None)
    assert usable(Tty()) is False


def test_the_repl_paints_keywords_strings_and_comments_as_it_types():
    e = Editor(spans=R.spans)
    e.load('let s = "x"  # note')
    frame, _ = e.render(60)
    assert "\x1b[35mlet\x1b[0m" in frame
    assert '\x1b[32m"x"\x1b[0m' in frame
    assert "\x1b[2m# note\x1b[0m" in frame


def test_an_interpolation_gets_its_own_colour_inside_a_string():
    found = R.spans('"hi ${name} and $5"')
    assert (4, 11, R.TOKEN_COLORS["interpolation"]) in found
    assert (0, 4, R.TOKEN_COLORS["string"]) in found
    assert (11, 19, R.TOKEN_COLORS["string"]) in found
    # An escaped dollar stays string-coloured.
    assert R.spans(r'"say \${quiet}"') == [(0, 15, R.TOKEN_COLORS["string"])]


# the banner and history file


def test_the_banner_draws_a_curve_and_says_nothing_about_quitting():
    assert R.banner(False) == "▁▂▃▅▇█▇▅▃▂▁  monty 0.1"
    assert "ctrl" not in R.banner(True)
    assert "\x1b[38;5;238m▁" in R.banner(True)


def test_the_rule_opens_an_entry():
    assert R.rule(False).startswith("monty ─")
    assert R.rule(True).startswith("\x1b[2mmonty ─")


def test_history_round_trips_a_block_and_a_backslash(tmp_path, monkeypatch):
    monkeypatch.setattr(R, "HISTORY", tmp_path / "history")
    entries = ["let x = 1", 'type R = {\n  a: num\n}', 'print("a\\nb")']
    R.save_history(entries)
    assert R.load_history() == entries


def test_an_old_libedit_history_file_still_loads(tmp_path, monkeypatch):
    path = tmp_path / "history"
    path.write_text("_HiStOrY_V2_\nlet x = 1\n")
    monkeypatch.setattr(R, "HISTORY", path)
    assert R.load_history() == ["let x = 1"]


# end to end


def _drain(fd, seconds=1.5) -> bytes:
    out = b""
    deadline = time.time() + seconds
    while time.time() < deadline:
        if select.select([fd], [], [], 0.1)[0]:
            try:
                chunk = os.read(fd, 65536)
            except OSError:
                break
            if not chunk:
                break
            out += chunk
            deadline = time.time() + 0.4
    return out


@pytest.mark.skipif(sys.platform == "win32", reason="no pty")
def test_a_block_types_without_a_continuation_prompt():
    parent, child = pty.openpty()
    process = subprocess.Popen(
        [sys.executable, "-c", "from monty.cli import main; main([])"],
        stdin=child,
        stdout=child,
        stderr=child,
        env={**os.environ, "TERM": "xterm-256color", "MONTY_FAKE": "1", "COLUMNS": "80"},
    )
    os.close(child)
    try:
        out = _drain(parent, 3)
        for chunk in (
            b"type Repo = {\r",
            b'name: str\r',
            b"}\r",
            b'let r: Repo = json_of({name: "cpython"})\r',
            b"r.name\r",
        ):
            os.write(parent, chunk)
            time.sleep(0.4)
            out += _drain(parent, 0.3)
        os.write(parent, b"\x04")
        out = (out + _drain(parent, 3)).decode(errors="replace")
    finally:
        process.kill()
        process.wait(timeout=5)
        os.close(parent)

    plain = re.sub(r"\x1b\[[\x30-\x3f]*[\x20-\x2f]*[\x40-\x7e]", "", out)
    assert "▁▂▃▅▇█" in plain  # the banner curve
    assert "monty ─" in plain  # the rule that opens an entry
    assert "..." not in plain  # no continuation prompt
    assert "type Repo = {\r\n   name: str" in plain  # the block indented itself
    assert " r.name" in plain  # a pasted entry is drawn before its result
    assert "cpython" in plain  # the annotated let converted the Json
    assert "\x1b[35mtype\x1b[0m" in out  # keywords coloured while typing
