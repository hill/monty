"""Local, Git-first notebook runtime and web frontend."""

import json
import math
import os
import secrets
import tempfile
import threading
import webbrowser
from base64 import b64encode
from contextlib import redirect_stdout
from dataclasses import dataclass, field
from hashlib import sha256
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from io import StringIO
from pathlib import Path
from urllib.parse import parse_qs, urlparse

from . import dist as D
from . import typst
from .builtins import BUILTINS
from .cells import CellAnalysis, analyze_cell, notebook_errors, parse_notebook
from .display import Artifact, RenderBundle, Slider, render
from .errors import MontyError
from .interp import Interpreter
from .lexer import KEYWORDS
from .parser import TYPE_NAMES, WRAPPERS
from .runtime import runtime


def _read_source(path: Path) -> str:
    """Read UTF-8 without normalizing line endings."""
    return path.read_bytes().decode()


@dataclass
class CellState:
    status: str = "stale"
    outputs: list[RenderBundle] = field(default_factory=list)
    error: str | None = None
    operations: list[dict[str, str]] = field(default_factory=list)


class ArtifactStore:
    def __init__(self):
        self._artifacts: dict[str, Artifact] = {}

    def register(self, artifact: Artifact) -> str:
        path = str(Path(artifact.path).resolve())
        token = sha256(f"{path}\0{artifact.mime}".encode()).hexdigest()[:24]
        self._artifacts[token] = Artifact(path, artifact.mime)
        return token

    def get(self, token: str) -> Artifact | None:
        return self._artifacts.get(token)


class NotebookSession:
    def __init__(self, path: str | Path):
        self.path = Path(path).resolve()
        self.lock = threading.RLock()
        self.input_overrides: dict[str, float] = {}
        self.interpreter: Interpreter | None = None
        self.reload()

    def reload(self) -> None:
        self.load_source(_read_source(self.path))
        # What the file held when it was last read or written. Unsaved edits
        # move the document on and leave this where it is, so a save can
        # still tell an outside change from its own.
        self.saved_revision = self.document.revision

    def load_source(self, source: str) -> None:
        """Adopt a new notebook source, such as an editor's unsaved text."""
        self.document = parse_notebook(source)
        self.analyses = []
        parse_errors = {}
        for cell in self.document.cells:
            try:
                self.analyses.append(analyze_cell(cell))
            except MontyError as error:
                self.analyses.append(
                    CellAnalysis(frozenset(), frozenset(), False)
                )
                parse_errors[cell.index] = error.render()
        self.graph = self.document.dependencies(self.analyses)
        self.states = [
            CellState(
                status=(
                    "error"
                    if cell.index in parse_errors
                    else "ready"
                    if cell.kind == "markdown"
                    else "stale"
                ),
                error=parse_errors.get(cell.index),
            )
            for cell in self.document.cells
        ]
        self.structure_errors = notebook_errors(self.document, self.analyses)
        if any(line.startswith(("<<<<<<<", "=======", ">>>>>>>")) for line in source.splitlines()):
            self.structure_errors.insert(0, "resolve Git conflict markers before running or saving")

    def refresh(self) -> None:
        with self.lock:
            self.reload()

    def refresh_if_changed(self) -> bool:
        with self.lock:
            source = _read_source(self.path)
            if sha256(source.encode()).hexdigest() == self.saved_revision:
                return False
            self.reload()
            return True

    def _closure(self, requested: set[int]) -> set[int]:
        required = set(requested)
        pending = list(requested)
        while pending:
            cell = pending.pop()
            for dependency in self.graph.get(cell, ()):
                if dependency not in required:
                    required.add(dependency)
                    pending.append(dependency)
        return required

    def descendants(self, start: int) -> set[int]:
        reverse = {cell.index: set() for cell in self.document.cells}
        for cell, dependencies in self.graph.items():
            for dependency in dependencies:
                reverse[dependency].add(cell)
        found = set()
        pending = [start]
        while pending:
            current = pending.pop()
            for descendant in reverse[current]:
                if descendant not in found:
                    found.add(descendant)
                    pending.append(descendant)
        return found

    def _bind_inputs(self, cell_index: int, result):
        sliders = []
        assert self.interpreter is not None
        for name in self.analyses[cell_index].definitions:
            value = self.interpreter.globals.vars.get(name)
            if isinstance(value, Slider):
                value.binding = name
                if name in self.input_overrides:
                    value = value.with_value(self.input_overrides[name])
                    self.interpreter.globals.vars[name] = value
                sliders.append(value)
                if isinstance(result, Slider):
                    result = value
        if result is None and sliders:
            result = sliders[0] if len(sliders) == 1 else sliders
        return result

    def _refuse(self, message: str, on_plan, on_cell) -> list[int]:
        """A notebook whose structure is wrong runs nothing. The message
        lands on the first cell, which is where a reader starts."""
        self.states[0] = CellState(status="error", error=message)
        if on_plan:
            on_plan([0])
        if on_cell:
            on_cell(0)
        return [0]

    def _plan(self, requested: set[int] | None) -> list[int]:
        if requested is None:
            requested = {cell.index for cell in self.document.cells if cell.kind == "code"}
        required = self._closure(requested)
        return [
            cell.index
            for cell in self.document.cells
            if cell.kind != "markdown" and cell.index in required
        ]

    def _seed(self, cell) -> None:
        """Seed from the notebook's text and the cell's identity, so a
        stochastic cell gives the same answer whatever else ran first."""
        identity = cell.name or sha256(cell.source.encode()).hexdigest()
        seed = sha256(f"{self.document.revision}\0{identity}".encode()).hexdigest()
        D.set_seed(int(seed[:16], 16))

    def _bundles(self, cell_index: int, result, printed: str) -> list[RenderBundle]:
        bundles = []
        if printed:
            bundles.append(
                RenderBundle({"text/plain": printed.rstrip("\n")}, {"stream": "stdout"})
            )
        result = self._bind_inputs(cell_index, result)
        if result is not None:
            bundles.append(render(result))
        return bundles

    def _run_cell(self, cell) -> bool:
        """Execute one cell into its state. Returns whether it failed, so
        the cells after it can be blocked rather than run on stale names."""
        output = StringIO()
        runtime().take_events()
        try:
            self._seed(cell)
            with redirect_stdout(output):
                result = self.interpreter.run(cell.source)
            self.states[cell.index] = CellState(
                status="ready",
                outputs=self._bundles(cell.index, result, output.getvalue()),
                operations=runtime().take_events(),
            )
            return False
        except MontyError as error:
            message = error.render()
        except Exception as error:  # noqa: BLE001 - a cell is an execution boundary
            message = f"error: {error}"
        self.states[cell.index] = CellState(
            status="error", error=message, operations=runtime().take_events()
        )
        return True

    def run(self, requested: set[int] | None = None, on_plan=None, on_cell=None) -> list[int]:
        """Execute the requested cells and whatever they depend on, and
        return the indexes that ran in source order. None runs the notebook.

        on_plan receives the ordered indexes before execution starts, and
        on_cell receives each index as its state settles, so a frontend can
        show progress while the rest of the closure is still running.
        """
        with self.lock:
            if requested is not None and any(
                not isinstance(index, int) or not 0 <= index < len(self.document.cells)
                for index in requested
            ):
                raise ValueError("unknown cell")
            if self.structure_errors:
                return self._refuse("\n".join(self.structure_errors), on_plan, on_cell)
            planned = self._plan(requested)
            if on_plan:
                on_plan(planned)
            self.interpreter = Interpreter()
            failed = False
            for index in planned:
                if failed:
                    self.states[index] = CellState(
                        status="blocked", error="blocked by an earlier cell error"
                    )
                else:
                    failed = self._run_cell(self.document.cells[index])
                if on_cell:
                    on_cell(index)
            return planned

    def set_input(self, binding: str, value: float, on_plan=None, on_cell=None) -> list[int]:
        with self.lock:
            owner = next(
                (
                    cell.index
                    for cell, analysis in zip(self.document.cells, self.analyses)
                    if binding in analysis.definitions
                ),
                None,
            )
            if owner is None:
                raise KeyError(binding)
            if self.interpreter is None or not isinstance(
                self.interpreter.globals.vars.get(binding), Slider
            ):
                raise KeyError(binding)
            numeric_value = float(value)
            if not math.isfinite(numeric_value):
                raise ValueError("input value must be a finite number")
            self.input_overrides[binding] = numeric_value
            descendants = self.descendants(owner)
            safe = {owner}
            for index in sorted(descendants):
                closure = self._closure({index})
                if not any(self.analyses[dependency].effectful for dependency in closure):
                    safe.update(closure)
                else:
                    self.states[index].status = "stale"
            return self.run(requested=safe, on_plan=on_plan, on_cell=on_cell)

    def _with_sources(self, sources: dict[int, str]) -> str:
        if any(not 0 <= index < len(self.document.cells) for index in sources):
            raise ValueError("unknown cell")
        if any(not isinstance(source, str) for source in sources.values()):
            raise ValueError("cell source must be text")
        return self.document.replace_cells(sources) if sources else self.document.source

    def adopt(self, sources: dict[int, str], revision: str) -> None:
        """Take an editor's unsaved text for the cells it changed. Running
        is not saving, so nothing here touches the file."""
        with self.lock:
            if revision != self.saved_revision:
                raise RuntimeError("the notebook changed on disk; reload before running")
            updated = self._with_sources(sources)
            if updated != self.document.source:
                self.load_source(updated)

    def save_cells(self, sources: dict[int, str], revision: str) -> None:
        """Write the notebook, with any unsaved cell text applied first."""
        with self.lock:
            current_source = self._saved_source(revision)
            self._write(self._with_sources(sources), current_source)

    def restructure(self, sources: dict[int, str], revision: str, operation: dict) -> int | None:
        """Rename, insert or delete a cell, with any unsaved cell text
        applied first so an edit is not lost to the rebuild. Returns the
        index of an inserted cell, so the editor can put the cursor in it."""
        with self.lock:
            current_source = self._saved_source(revision)
            document = parse_notebook(self._with_sources(sources))
            kind = operation.get("op")
            inserted = None
            if kind == "rename":
                name = operation.get("name") or None
                updated = document.rename_cell(int(operation["index"]), name)
            elif kind == "insert":
                after = int(operation.get("after", -1))
                cell_kind = "markdown" if operation.get("kind") == "markdown" else "code"
                source = "# \n\n" if cell_kind == "markdown" else "\n"
                updated = document.insert_cell(after, cell_kind, source)
                inserted = after + 1
            elif kind == "delete":
                updated = document.delete_cell(int(operation["index"]))
            elif kind == "kind":
                updated = document.convert_cell(int(operation["index"]), operation.get("kind", "code"))
            else:
                raise ValueError(f"unknown structure operation {kind!r}")
            self._write(updated, current_source)
            return inserted

    def scratch(self, source: str) -> dict:
        """Evaluate a line in the notebook's interpreter and put its
        bindings back afterwards, so the terminal reads every cell's
        values and writes nothing into the notebook or its state."""
        with self.lock:
            if self.interpreter is None:
                self.run()
            interpreter = self.interpreter
            checker = interpreter.checker
            saved = (dict(interpreter.globals.vars), dict(checker.module), dict(checker.type_defs))
            output = StringIO()
            try:
                with redirect_stdout(output):
                    result = interpreter.run(source, autouse=True)
                outputs = []
                if output.getvalue():
                    outputs.append(RenderBundle({"text/plain": output.getvalue().rstrip("\n")}, {"stream": "stdout"}))
                if result is not None:
                    outputs.append(render(result))
                return {"outputs": outputs, "error": None}
            except MontyError as error:
                return {"outputs": [], "error": error.render()}
            except Exception as error:  # noqa: BLE001 - the terminal is an execution boundary
                return {"outputs": [], "error": f"error: {error}"}
            finally:
                for store, kept in zip((interpreter.globals.vars, checker.module, checker.type_defs), saved):
                    store.clear()
                    store.update(kept)

    def complete(self, text: str, line: str) -> list[str]:
        """Names that could finish the word being typed in the terminal."""
        from .repl import completion_candidates

        with self.lock:
            if self.interpreter is None:
                self.run()
            return completion_candidates(text, line, self.interpreter)

    def _saved_source(self, revision: str) -> str:
        current_source = _read_source(self.path)
        if parse_notebook(current_source).revision != revision:
            raise RuntimeError("the notebook changed on disk; reload before saving")
        if any(line.startswith("<<<<<<<") for line in current_source.splitlines()):
            raise RuntimeError("resolve Git conflict markers before saving")
        return current_source

    def _write(self, updated: str, current_source: str) -> None:
        with self.lock:
            if updated == current_source:
                return
            mode = self.path.stat().st_mode
            with tempfile.NamedTemporaryFile(
                "wb",
                dir=self.path.parent,
                prefix=f".{self.path.name}.",
                delete=False,
            ) as temporary:
                temporary.write(updated.encode())
                temporary_path = Path(temporary.name)
            os.chmod(temporary_path, mode)
            temporary_path.replace(self.path)
            self.reload()

    def cell_payload(self, index: int, artifact_url) -> dict:
        with self.lock:
            cell = self.document.cells[index]
            analysis = self.analyses[index]
            state = self.states[index]
            return {
                "index": cell.index,
                "kind": cell.kind,
                "name": cell.name,
                "marked": cell.marker is not None,
                "source": cell.display_source,
                "math": typst.render_all(cell.display_source) if cell.kind == "markdown" else {},
                "start_line": cell.start_line,
                "definitions": sorted(analysis.definitions),
                "references": sorted(analysis.references),
                "effectful": analysis.effectful,
                "status": state.status,
                "error": state.error,
                "operations": state.operations,
                "outputs": [bundle.serializable(artifact_url) for bundle in state.outputs],
            }

    def payload(self, artifact_url) -> dict:
        with self.lock:
            cells = [
                self.cell_payload(cell.index, artifact_url) for cell in self.document.cells
            ]
            return {
                "path": str(self.path),
                "name": self.path.name,
                "version": _version(),
                "vscode": f"vscode://file/{self.path.resolve()}",
                # What a later save is measured against: the file as it was
                # read, not the unsaved text the cells may be showing.
                "revision": self.saved_revision,
                "structure_errors": self.structure_errors,
                "cells": cells,
            }


def _frontend_script(static: bool) -> str:
    load = (
        "renderNotebook(window.__MONTY_DATA__);"
        if static
        else "api('/api/notebook').then(renderNotebook);"
    )
    words = json.dumps({
        "keywords": sorted(KEYWORDS | {"to", "near", "within", "where", "before", "after"}),
        "builtins": sorted(BUILTINS),
        "types": sorted(set(TYPE_NAMES) | set(WRAPPERS) | {"Map", "Set"}),
    })
    return (
        f"const WORDS = {words};\n"
        + r"""
const token = new URLSearchParams(location.search).get("token");
let notebook;

function esc(value) {
  return String(value ?? "").replace(/[&<>"']/g, c => (
    {"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]
  ));
}

function api(path, options = {}) {
  options.headers = {...(options.headers || {}), "X-Monty-Token": token, "Content-Type": "application/json"};
  return fetch(path, options).then(async response => {
    const body = await response.json();
    if (!response.ok) throw new Error(body.error || response.statusText);
    return body;
  }, () => {
    throw new Error("The notebook server is not running. Start it again with monty notebook and open the address it prints.");
  });
}

function notice(message) {
  const bar = document.querySelector("#notice");
  bar.textContent = message;
  bar.hidden = !message;
}

function headings(cells) {
  const found = [];
  for (const cell of cells) {
    if (cell.kind !== "markdown") continue;
    for (const line of cell.source.split("\n")) {
      const heading = line.match(/^(#{1,2}) (.*)$/);
      if (heading) found.push({index: cell.index, level: heading[1].length, text: heading[2].replace(/[`*]/g, "")});
    }
  }
  return found;
}

function renderContents(cells) {
  const list = headings(cells);
  const contents = document.querySelector("#contents");
  contents.innerHTML = list.map(item => `<a class="level-${item.level}" href="#cell-${item.index}" data-target="${item.index}">${esc(item.text)}</a>`).join("");
  contents.hidden = list.length === 0;
  document.querySelector("#contents-button").hidden = list.length === 0;
  const links = [...contents.querySelectorAll("a")];
  const observer = new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      const index = Number(entry.target.dataset.cell);
      const current = [...list].reverse().find(item => item.index <= index);
      links.forEach(link => link.classList.toggle("current", current != null && Number(link.dataset.target) === current.index));
    }
  }, {rootMargin: "-10% 0px -70% 0px"});
  document.querySelectorAll("section.cell").forEach(section => observer.observe(section));
}

let MATH = {};

function inline(text) {
  return esc(text)
    .replace(/\^\[([^\]]+)\]/g, '<span class=sidenote-ref></span><span class=sidenote>$1</span>')
    .replace(/\$\$([^$]+)\$\$|\$([^$\n]+)\$/g, (whole, block, span) => {
      const raw = (block != null ? block : span).trim().replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
      const key = (block != null ? "$$" : "$") + raw;
      const image = MATH[key];
      if (!image) return `<code class=math-source>${whole}</code>`;
      return `<span class="math${block != null ? " display" : ""}">${image}</span>`;
    })
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\[([^\]]+)\]\(([^\s)]+)\)/g, '<a href="$2">$1</a>')
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/\*([^*]+)\*/g, "<em>$1</em>");
}

function markdown(source) {
  const out = [];
  let paragraph = [];
  let list = [];
  const flush = () => {
    if (paragraph.length) out.push(`<p>${inline(paragraph.join(" "))}</p>`);
    if (list.length) out.push(`<ul>${list.map(item => `<li>${inline(item)}</li>`).join("")}</ul>`);
    paragraph = [];
    list = [];
  };
  for (const line of source.split("\n")) {
    const heading = line.match(/^(#{1,3}) (.*)$/);
    if (heading) {
      flush();
      out.push(`<h${heading[1].length}>${inline(heading[2])}</h${heading[1].length}>`);
    } else if (line.startsWith("- ")) {
      if (paragraph.length) flush();
      list.push(line.slice(2));
    } else if (!line.trim()) {
      flush();
    } else {
      if (list.length) flush();
      paragraph.push(line);
    }
  }
  flush();
  return out.join("");
}

function distribution(view) {
  const rows = view.values || view.bins || [];
  const max = Math.max(...rows.map(row => row.probability), 0.00001);
  const id = `distribution-${Math.random().toString(36).slice(2)}`;
  const bars = rows.map(row => {
    const label = "value" in row
      ? String(row.value)
      : `${Number(row.start).toPrecision(3)}–${Number(row.end).toPrecision(3)}`;
    return `<div class=bar-row><span>${esc(label)}</span><i style="width:${row.probability / max * 100}%"></i><b>${(row.probability * 100).toFixed(1)}%</b></div>`;
  }).join("");
  const summary = view.summary
    ? `<div class=summary><span>mean <b>${view.summary.mean.toPrecision(4)}</b></span><span>sd <b>${view.summary.sd.toPrecision(4)}</b></span><span>median <b>${view.summary.quantiles["0.5"].toPrecision(4)}</b></span><span>90% <b>${view.summary.quantiles["0.05"].toPrecision(4)}–${view.summary.quantiles["0.95"].toPrecision(4)}</b></span></div>`
    : "";
  const box = view.summary ? boxPlot(view.summary) : "";
  const density = view.bins ? densityPlot(view.bins) : "";
  const modes = ["histogram", ...(box ? ["boxplot"] : []), ...(density ? ["density"] : [])];
  const preferred = modes.includes(view.preferred) ? view.preferred : "histogram";
  const controls = modes.length > 1
    ? `<div class=view-tabs>${modes.map(mode => `<button class="${mode === preferred ? "selected" : ""}" onclick="selectDistribution('${id}','${mode}')">${mode === "boxplot" ? "Box plot" : mode[0].toUpperCase() + mode.slice(1)}</button>`).join("")}</div>`
    : "";
  const panel = (mode, content) => `<div class="distribution-panel ${mode === preferred ? "selected" : ""}" data-view="${mode}">${content}</div>`;
  return `<section class=distribution id=${id}><header>${esc(view.label || "Distribution")}${view.via ? `<small> via ${esc(view.via)}</small>` : ""}</header>${summary}${controls}${panel("histogram", `<div class=bars>${bars}</div>`)}${box ? panel("boxplot", box) : ""}${density ? panel("density", density) : ""}<footer>${view.sample_count} samples${view.effective_samples != null && view.effective_samples < view.sample_count ? ` (effective ${view.effective_samples})` : ""}</footer></section>`;
}

function boxPlot(summary) {
  const low = summary.min;
  const span = summary.max - low || 1;
  const position = value => (value - low) / span * 100;
  const q = summary.quantiles;
  return `<div class=boxplot><i class=whisker style="left:${position(low)}%;width:${position(summary.max)-position(low)}%"></i><i class=box style="left:${position(q["0.25"])}%;width:${position(q["0.75"])-position(q["0.25"])}%"></i><i class=median style="left:${position(q["0.5"])}%"></i></div><div class=box-labels><span>${low.toPrecision(4)}</span><span>${summary.max.toPrecision(4)}</span></div>`;
}

function densityPlot(bins) {
  const maximum = Math.max(...bins.map(bin => bin.probability), 0.00001);
  const points = bins.map((bin, index) => {
    const x = bins.length === 1 ? 50 : index / (bins.length - 1) * 100;
    return `${x},${100 - bin.probability / maximum * 90}`;
  }).join(" ");
  return `<svg class=density viewBox="0 0 100 100" preserveAspectRatio="none" aria-label="Estimated density"><polygon points="0,100 ${points} 100,100"></polygon><polyline points="${points}"></polyline></svg>`;
}

function selectDistribution(id, mode) {
  document.querySelectorAll(`#${id} .distribution-panel`).forEach(panel => {
    panel.classList.toggle("selected", panel.dataset.view === mode);
  });
  document.querySelectorAll(`#${id} .view-tabs button`).forEach(button => {
    button.classList.toggle("selected", button.textContent.toLowerCase().replace(" ", "") === mode);
  });
}

function imageView(view) {
  const regions = view.regions || (view.box ? [{box:view.box, label:"crop"}] : []);
  const id = `image-${Math.random().toString(36).slice(2)}`;
  setTimeout(() => {
    const image = document.querySelector(`#${id} img`);
    const canvas = document.querySelector(`#${id} canvas`);
    if (!image || !canvas) return;
    image.onload = () => {
      canvas.width = image.clientWidth;
      canvas.height = image.clientHeight;
      const sx = image.clientWidth / image.naturalWidth;
      const sy = image.clientHeight / image.naturalHeight;
      const context = canvas.getContext("2d");
      context.lineWidth = 2;
      context.font = "12px system-ui";
      for (const region of regions) {
        const [x1,y1,x2,y2] = region.box;
        context.strokeStyle = "#ff4d6d";
        context.fillStyle = "#ff4d6d";
        context.strokeRect(x1*sx,y1*sy,(x2-x1)*sx,(y2-y1)*sy);
        const label = `${region.label || "region"}${region.confidence == null ? "" : ` ${(region.confidence*100).toFixed(0)}%`}`;
        context.fillText(label, x1*sx+3, Math.max(12,y1*sy-4));
      }
    };
    if (image.complete) image.onload();
  }, 0);
  return `<section class=image-view id=${id}><div><img src="${esc(view.artifact.url)}"><canvas></canvas></div>${regions.length ? `<ul>${regions.map(r => `<li><b>${esc(r.label)}</b> ${r.confidence == null ? "" : `${(r.confidence*100).toFixed(1)}%`}</li>`).join("")}</ul>` : ""}</section>`;
}

function videoView(view) {
  const id = `video-${Math.random().toString(36).slice(2)}`;
  setTimeout(() => {
    const video = document.querySelector(`#${id} video`);
    if (!video) return;
    if (view.start) video.addEventListener("loadedmetadata", () => video.currentTime = view.start, {once:true});
    if (view.end != null) video.addEventListener("timeupdate", () => {
      if (video.currentTime >= view.end) video.pause();
    });
  }, 0);
  const clips = (view.clips || []).map(clip => `<button onclick="document.querySelector('#${id} video').currentTime=${clip.start};document.querySelector('#${id} video').play()">${esc(clip.label)} ${clip.start.toFixed(1)}s–${clip.end.toFixed(1)}s <b>${(clip.confidence*100).toFixed(0)}%</b></button>`).join("");
  return `<section class=media id=${id}><video controls src="${esc(view.artifact.url)}"></video><div class=clips>${clips}</div></section>`;
}

function audioView(view) {
  const id = `audio-${Math.random().toString(36).slice(2)}`;
  setTimeout(() => {
    const audio = document.querySelector(`#${id} audio`);
    if (!audio) return;
    if (view.start) audio.addEventListener("loadedmetadata", () => audio.currentTime = view.start, {once:true});
    if (view.end != null) audio.addEventListener("timeupdate", () => {
      if (audio.currentTime >= view.end) audio.pause();
    });
  }, 0);
  return `<section class=media id=${id}><audio controls src="${esc(view.artifact.url)}"></audio></section>`;
}

function transcriptView(view) {
  const id = `transcript-${Math.random().toString(36).slice(2)}`;
  const artifact = view.artifact;
  const player = artifact
    ? (artifact.mime.startsWith("video/")
      ? `<video controls src="${esc(artifact.url)}"></video>`
      : `<audio controls src="${esc(artifact.url)}"></audio>`)
    : "";
  const words = (view.words || []).length
    ? view.words.map(word => `<button class=word data-start="${word.start}" data-end="${word.end}" onclick="seekTranscript('${id}',${word.start})">${esc(word.word)}</button>`).join(" ")
    : esc(view.text);
  setTimeout(() => {
    const media = document.querySelector(`#${id} audio, #${id} video`);
    if (!media) return;
    if (view.start) media.addEventListener("loadedmetadata", () => media.currentTime = view.start, {once:true});
    media.addEventListener("timeupdate", () => {
      if (view.end != null && media.currentTime >= view.end) media.pause();
      document.querySelectorAll(`#${id} .word`).forEach(word => {
        word.classList.toggle(
          "active",
          Number(word.dataset.start) <= media.currentTime && Number(word.dataset.end) >= media.currentTime,
        );
      });
    });
  }, 0);
  return `<section class=transcript id=${id}>${player}<article>${words}</article>${view.via ? `<footer>via ${esc(view.via)}</footer>` : ""}</section>`;
}

function seekTranscript(id, time) {
  const media = document.querySelector(`#${id} audio, #${id} video`);
  if (media) { media.currentTime = time; media.play(); }
}

function inputView(view) {
  if (view.kind !== "slider") return "";
  return `<label class=input><span>${esc(view.label || view.binding || "Value")}</span><input type=range min="${view.minimum}" max="${view.maximum}" step="${view.step || "any"}" value="${view.value}" onchange="updateInput('${esc(view.binding)}', this.value)"><output>${view.value}</output><small>default ${view.default}</small></label>`;
}

function colourView(view) {
  const swatch = `<span class=swatch style="background:${esc(view.hex)}"></span>`;
  return `<div class=colour>${swatch}<code>${esc(view.hex)}</code><small>luma ${view.luma}</small></div>`;
}

function coloursView(view) {
  const cells = view.colours.map(hex => `<span class=swatch style="background:${esc(hex)}" title="${esc(hex)}"></span>`).join("");
  return `<div class=colours>${cells}</div>`;
}

function renderBundle(bundle) {
  const data = bundle.data;
  if (data["application/vnd.monty.input+json"]) return inputView(data["application/vnd.monty.input+json"]);
  if (data["application/vnd.monty.colours+json"]) return coloursView(data["application/vnd.monty.colours+json"]);
  if (data["application/vnd.monty.distribution+json"]) return distribution(data["application/vnd.monty.distribution+json"]);
  if (data["application/vnd.monty.colour+json"]) return colourView(data["application/vnd.monty.colour+json"]);
  if (data["application/vnd.monty.image+json"]) return imageView(data["application/vnd.monty.image+json"]);
  if (data["application/vnd.monty.video+json"]) return videoView(data["application/vnd.monty.video+json"]);
  if (data["application/vnd.monty.audio+json"]) {
    return audioView(data["application/vnd.monty.audio+json"]);
  }
  if (data["application/vnd.monty.transcript+json"]) {
    return transcriptView(data["application/vnd.monty.transcript+json"]);
  }
  if (data["application/vnd.monty.gallery+json"]) {
    return `<div class=gallery>${data["application/vnd.monty.gallery+json"].images.map(imageView).join("")}</div>`;
  }
  return `<pre>${esc(data["text/plain"])}</pre>`;
}

function renderNotebook(data, drafts = {}) {
  notebook = data;
  document.title = data.name;
  document.querySelector("#title").textContent = data.name;
  const root = document.querySelector("#notebook");
  notice("");
  const top = data.cells.length && data.cells[0].marked ? between(-1) : "";
  root.innerHTML = top + data.cells.map(cell => cellHtml(cell, drafts)).join("") + `<footer class=book><i>${esc(data.name)}</i><span>a monty notebook</span></footer>`;
  renderContents(data.cells);
  renderStatus();
}

function cellHtml(cell, drafts = {}) {
  {
    const editable = !window.__MONTY_STATIC__ && cell.marked;
    const name = editable
      ? `<code class="name${cell.name ? "" : " unnamed"}" title="Rename" onclick="renameCell(${cell.index})">${esc(cell.name || "unnamed")}</code>`
      : (cell.name ? `<code class=name>${esc(cell.name)}</code>` : "");
    const remove = editable ? icon("delete", "Delete cell", `deleteCell(${cell.index})`) : "";
    const source = Object.hasOwn(drafts, cell.index) ? drafts[cell.index] : cell.source;
    if (cell.kind === "markdown") {
      MATH = cell.math || {};
      const switchKind = editable ? icon("code", "Make this a code cell", `convertCell(${cell.index}, 'code')`) : "";
      const tools = window.__MONTY_STATIC__ ? "" : `<div class=tools>${icon("save", "Save", "saveChanges()")}${switchKind}${remove}</div>`;
      const editor = window.__MONTY_STATIC__ ? "" : `<div class=draft hidden>${editorHtml(source, true)}</div>`;
      return `<section class="cell markdown" id="cell-${cell.index}" data-cell=${cell.index}><aside>${name}${tools}</aside><div><div class=preview ondblclick="editText(${cell.index})">${markdown(source)}</div>${editor}</div></section>${between(cell.index)}`;
    }
    const outputs = cell.outputs.map(renderBundle).join("");
    const operations = cell.operations.length
      ? `<div class=provenance>${cell.operations.map(operation => `<span class="${operation.status}">${esc(operation.operation)}, ${esc(operation.status)}, ${esc(operation.provider)}, input ${esc(operation.input)}</span>`).join("")}</div>`
      : "";
    const switchKind = editable ? icon("text", "Make this a text cell", `convertCell(${cell.index}, 'markdown')`) : "";
    const controls = window.__MONTY_STATIC__ ? "" : `<div class=tools>${icon("run", "Run cell", `runCell(${cell.index})`)}${icon("save", "Save", "saveChanges()")}${switchKind}${remove}</div>`;
    const state = [cell.status, cell.effectful ? "waits for a run" : ""].filter(Boolean).join(", ");
    return `<section class="cell code ${cell.status}" id="cell-${cell.index}" data-cell=${cell.index}><aside>${name}<em>${esc(state)}</em>${controls}</aside><div>${editorHtml(source, false)}${cell.error ? `<pre class=error>${esc(cell.error)}</pre>` : ""}<div class=output>${outputs}${operations}</div></div></section>${between(cell.index)}`;
  }
}

// A run streams one line per cell as it settles. The page marks the
// planned cells as running, swaps each one in as its line arrives, and
// keeps a clock in the status bar, since a cell may be a long job.
let running = null;

function markRunning(indexes) {
  running = {planned: indexes, done: 0, started: performance.now()};
  for (const index of indexes) {
    const section = document.querySelector(`#cell-${index}`);
    if (!section) continue;
    section.classList.add("running");
    const state = section.querySelector("aside em");
    if (state) state.textContent = "running";
  }
  clearInterval(running.clock);
  running.clock = setInterval(renderStatus, 250);
  renderStatus();
}

function settle(cell, drafts) {
  notebook.cells[cell.index] = cell;
  const section = document.querySelector(`#cell-${cell.index}`);
  if (section) {
    const next = section.nextElementSibling;
    section.outerHTML = cellHtml(cell, drafts);
    if (next && next.classList.contains("between")) next.remove();
  }
  if (running) running.done += 1;
  renderStatus();
}

async function streamRun(request) {
  const drafts = request.sources;
  const response = await fetch("/api/run", {method:"POST", headers:{"X-Monty-Token": token, "Content-Type": "application/json"}, body:JSON.stringify(request)}).catch(() => {
    throw new Error("The notebook server is not running. Start it again with monty notebook and open the address it prints.");
  });
  if (!response.ok) throw new Error((await response.json()).error || response.statusText);
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffered = "";
  for (;;) {
    const {value, done} = await reader.read();
    if (done) break;
    buffered += decoder.decode(value, {stream:true});
    const lines = buffered.split("\n");
    buffered = lines.pop();
    for (const text of lines) {
      if (!text.trim()) continue;
      const event = JSON.parse(text);
      if (event.plan) markRunning(event.plan);
      else if (event.cell) settle(event.cell, drafts);
      else if (event.error) throw new Error(event.error);
      else if (event.notebook) {
        const finished = running ? {count: running.planned.length, seconds: (performance.now() - running.started) / 1000} : null;
        clearInterval(running && running.clock);
        running = null;
        renderNotebook(event.notebook, drafts);
        if (finished) lastRun = finished;
        renderStatus();
      }
    }
  }
}

let lastRun = null;


function renderStatus() {
  if (!notebook) return;
  const cells = notebook.cells.filter(cell => cell.kind === "code");
  const stale = cells.filter(cell => cell.status === "stale").length;
  const errors = cells.filter(cell => cell.status === "error" || cell.status === "blocked").length;
  const unsaved = Object.keys(changedSources()).length;
  const parts = [`${cells.length} code cells`];
  if (running) {
    const seconds = ((performance.now() - running.started) / 1000).toFixed(1);
    parts.push(`<span class=pulse></span>running ${Math.min(running.done + 1, running.planned.length)} of ${running.planned.length}, ${seconds}s`);
  } else if (lastRun) {
    parts.push(`ran ${lastRun.count} in ${lastRun.seconds.toFixed(1)}s`);
  }
  if (stale) parts.push(`${stale} stale`);
  if (errors) parts.push(`${errors} failed`);
  parts.push(unsaved ? `${unsaved} unsaved` : "saved");
  const left = document.querySelector("#status .left");
  left.textContent = notebook.path || notebook.name;
  left.onclick = window.__MONTY_STATIC__ ? null : () => api("/api/reveal", {method:"POST", body:"{}"}).catch(error => notice(error.message));
  left.classList.toggle("reveal", !window.__MONTY_STATIC__);
  document.querySelector("#status .middle").innerHTML = parts.join(", ");
  document.querySelector("#status .right").innerHTML = window.__MONTY_STATIC__ ? `monty ${esc(notebook.version || "")}` : [
    `<a href="${esc(notebook.vscode || "#")}">VS Code</a>`,
    icon("terminal", "Terminal", "toggleTerminal()"),
    `<span>monty ${esc(notebook.version || "")}</span>`,
  ].join("");
}

document.addEventListener("input", () => renderStatus());

// A text cell shows its rendering until a double click, then its editor
// until the editor is left, when the rendering catches up with the draft.
function editText(index) {
  const section = document.querySelector(`#cell-${index}`);
  const draft = section.querySelector(".draft");
  if (!draft) return;
  section.querySelector(".preview").hidden = true;
  draft.hidden = false;
  draft.querySelector("textarea").focus();
}

function leaveText(section) {
  const draft = section.querySelector(".draft");
  const preview = section.querySelector(".preview");
  MATH = notebook.cells[Number(section.dataset.cell)].math || {};
  preview.innerHTML = markdown(draft.querySelector("textarea").value);
  preview.hidden = false;
  draft.hidden = true;
}

document.addEventListener("focusout", event => {
  const section = event.target.closest ? event.target.closest("section.markdown") : null;
  if (section && event.target.matches("textarea")) leaveText(section);
});

function convertCell(index, kind) {
  structure({op:"kind", index, kind});
}

// The terminal: a line evaluated in the notebook's interpreter, with its
// bindings put back afterwards, so nothing typed here lands in the file
// or in the cells.
const history = [];
let historyAt = 0;

function toggleTerminal(open) {
  const panel = document.querySelector("#terminal");
  const show = open == null ? panel.hidden : open;
  panel.hidden = !show;
  document.body.classList.toggle("terminal-open", show);
  if (show) panel.querySelector("textarea").focus();
}

function terminalInput() {
  return document.querySelector("#terminal textarea");
}

function setTerminal(text) {
  const input = terminalInput();
  input.value = text;
  input.previousElementSibling.innerHTML = highlight(text);
  input.setSelectionRange(text.length, text.length);
}

let candidates = [];
let candidateAt = 0;

function showCandidates(found) {
  const list = document.querySelector("#terminal .candidates");
  candidates = found;
  candidateAt = 0;
  list.innerHTML = found.map((name, i) => `<li class="${i === 0 ? "selected" : ""}">${esc(name)}</li>`).join("");
  list.hidden = found.length < 2;
}

function acceptCandidate(name) {
  const input = terminalInput();
  const head = input.value.slice(0, input.selectionStart);
  const word = head.match(/[A-Za-z_][A-Za-z0-9_]*$/);
  const start = word ? head.length - word[0].length : head.length;
  setTerminal(input.value.slice(0, start) + name + input.value.slice(input.selectionStart));
  showCandidates([]);
}

async function completeTerminal() {
  const input = terminalInput();
  const head = input.value.slice(0, input.selectionStart);
  const word = head.match(/[A-Za-z_][A-Za-z0-9_]*$/);
  const text = word ? word[0] : "";
  try {
    const found = (await api("/api/complete", {method:"POST", body:JSON.stringify({text, line: head})})).candidates;
    if (found.length === 1) acceptCandidate(found[0]);
    else showCandidates(found);
  } catch (error) { notice(error.message); }
}

async function evaluate(source) {
  const log = document.querySelector("#terminal .log");
  const entry = document.createElement("div");
  entry.className = "entry";
  entry.innerHTML = `<pre class=prompt>${highlight(source)}</pre>`;
  log.append(entry);
  try {
    const found = await api("/api/eval", {method:"POST", body:JSON.stringify({source})});
    entry.insertAdjacentHTML("beforeend", found.outputs.map(renderBundle).join("") + (found.error ? `<pre class=error>${esc(found.error)}</pre>` : ""));
  } catch (error) {
    entry.insertAdjacentHTML("beforeend", `<pre class=error>${esc(error.message)}</pre>`);
  }
  log.scrollTop = log.scrollHeight;
}

document.addEventListener("keydown", event => {
  if ((event.metaKey || event.ctrlKey) && event.key === "j" && !window.__MONTY_STATIC__) {
    event.preventDefault();
    toggleTerminal();
    return;
  }
  const input = event.target.matches && event.target.matches("#terminal textarea") ? event.target : null;
  if (!input) return;
  const open = candidates.length > 1;
  if (event.key === "Escape") {
    event.preventDefault();
    if (open) showCandidates([]); else toggleTerminal(false);
  } else if (event.key === "Tab") {
    event.preventDefault();
    if (open) {
      candidateAt = (candidateAt + (event.shiftKey ? -1 : 1) + candidates.length) % candidates.length;
      document.querySelectorAll("#terminal .candidates li").forEach((item, i) => item.classList.toggle("selected", i === candidateAt));
    } else completeTerminal();
  } else if (event.key === "Enter" && !event.shiftKey) {
    event.preventDefault();
    if (open) { acceptCandidate(candidates[candidateAt]); return; }
    const source = input.value;
    if (!source.trim()) return;
    history.push(source);
    historyAt = history.length;
    setTerminal("");
    evaluate(source);
  } else if (event.key === "ArrowUp" && !open && historyAt > 0) {
    event.preventDefault();
    historyAt -= 1;
    setTerminal(history[historyAt]);
  } else if (event.key === "ArrowDown" && !open) {
    event.preventDefault();
    historyAt = Math.min(historyAt + 1, history.length);
    setTerminal(history[historyAt] || "");
  } else if (open && event.key.length === 1) {
    showCandidates([]);
  }
});

// Shift+enter runs the cell the cursor is in, cmd+s or ctrl+s saves every
// edit, and tab indents by two spaces the way the formatter does.
document.addEventListener("keydown", event => {
  const editor = event.target.closest ? event.target.closest("[data-cell] textarea") : null;
  if ((event.metaKey || event.ctrlKey) && event.key === "s" && !window.__MONTY_STATIC__) {
    event.preventDefault();
    saveChanges();
    return;
  }
  if (!editor) return;
  const section = editor.closest("[data-cell]");
  if (event.key === "Escape" && section.classList.contains("markdown")) {
    event.preventDefault();
    editor.blur();
    return;
  }
  if (event.key === "Enter" && event.shiftKey && section.classList.contains("code") && !window.__MONTY_STATIC__) {
    event.preventDefault();
    runCell(Number(section.dataset.cell));
  } else if (event.key === "Tab" && !event.shiftKey) {
    event.preventDefault();
    const at = editor.selectionStart;
    editor.setRangeText("  ", at, editor.selectionEnd, "end");
    editor.dispatchEvent(new Event("input"));
  } else if (event.key === "Enter" && !event.shiftKey && !event.metaKey && !event.ctrlKey) {
    const at = editor.selectionStart;
    const line = editor.value.slice(0, at).split("\n").pop();
    const indent = line.match(/^ */)[0] + (/[{[(]\s*$/.test(line) ? "  " : "");
    event.preventDefault();
    editor.setRangeText("\n" + indent, at, editor.selectionEnd, "end");
    editor.dispatchEvent(new Event("input"));
  }
});

function toggleContents() {
  const open = document.querySelector("#contents").classList.toggle("open");
  document.body.classList.toggle("contents-open", open);
}

const ICONS = {
  run: '<svg viewBox="0 0 16 16"><path d="M4 2.5v11l9-5.5z"/></svg>',
  save: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M3 2.5h8l2 2v9H3z"/><path d="M5 2.5v4h5v-4M5 13.5v-4h6v4"/></svg>',
  delete: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M3 4.5h10M6.5 4.5v-2h3v2M4.5 4.5l.7 9h5.6l.7-9"/></svg>',
  text: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M3 3.5h10M8 3.5v10M6 13.5h4"/></svg>',
  code: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M5.5 4.5 2 8l3.5 3.5M10.5 4.5 14 8l-3.5 3.5"/></svg>',
  terminal: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="2" y="3" width="12" height="10" rx="1"/><path d="m5 6.5 2 1.5-2 1.5M8.5 10h3"/></svg>',
};

function icon(name, label, onclick) {
  return `<button class=icon title="${label}" aria-label="${label}" onclick="${onclick}">${ICONS[name]}</button>`;
}

const TOKEN = /(#[^\n]*)|("(?:\\.|\$\{[^}]*\}|[^"\\])*"?)|(\b\d+(?:\.\d+)?s?\b)|([A-Za-z_][A-Za-z0-9_]*)|([^\s\w"#]+)|(\s+)/g;
const KEYWORDS = new Set(WORDS.keywords);
const BUILTINS = new Set(WORDS.builtins);
const TYPES = new Set(WORDS.types);

function highlight(text) {
  let out = "";
  for (const match of text.matchAll(TOKEN)) {
    const [whole, comment, string, number, word] = match;
    if (comment) out += `<span class=tk-comment>${esc(comment)}</span>`;
    else if (string) out += `<span class=tk-string>${esc(string)}</span>`;
    else if (number) out += `<span class=tk-number>${esc(number)}</span>`;
    else if (word && KEYWORDS.has(word)) out += `<span class=tk-keyword>${esc(word)}</span>`;
    else if (word && (BUILTINS.has(word) || TYPES.has(word))) out += `<span class=tk-builtin>${esc(word)}</span>`;
    else out += esc(whole);
  }
  // A trailing newline needs a character after it, or the last line has no height.
  return out + (text.endsWith("\n") || !text ? " " : "");
}

function editorHtml(source, spellcheck) {
  return `<div class=editor><pre class=highlight aria-hidden=true>${highlight(source)}</pre><textarea spellcheck=${spellcheck}>${esc(source)}</textarea></div>`;
}

document.addEventListener("input", event => {
  const editor = event.target.closest ? event.target.closest(".editor textarea") : null;
  if (editor) editor.previousElementSibling.innerHTML = highlight(editor.value);
});

async function structure(operation) {
  const request = {sources:changedSources(), revision:notebook.revision, operation};
  try {
    const data = await api("/api/structure", {method:"POST", body:JSON.stringify(request)});
    renderNotebook(data);
    if (data.inserted != null) {
      const editor = document.querySelector(`#cell-${data.inserted} textarea`);
      if (editor) editor.focus();
    }
  } catch (error) { notice(error.message); }
}

function insertCell(after, kind) {
  structure({op:"insert", after, kind});
}

function deleteCell(index) {
  if (!confirm("Delete this cell?")) return;
  structure({op:"delete", index});
}

function renameCell(index) {
  const label = document.querySelector(`#cell-${index} aside .name`);
  if (!label || label.querySelector("input")) return;
  const current = notebook.cells[index].name || "";
  const input = document.createElement("input");
  input.value = current;
  input.placeholder = "name";
  input.className = "rename";
  const finish = commit => {
    const name = input.value.trim();
    if (commit && name !== current) structure({op:"rename", index, name});
    else renderNotebook(notebook, changedSources());
  };
  input.addEventListener("keydown", event => {
    if (event.key === "Enter") { event.preventDefault(); finish(true); }
    if (event.key === "Escape") { event.preventDefault(); finish(false); }
  });
  input.addEventListener("blur", () => finish(true));
  label.replaceChildren(input);
  input.focus();
  input.select();
}

function between(after) {
  if (window.__MONTY_STATIC__) return "";
  return `<div class=between><button title="Add a block" aria-label="Add a block" onclick="insertCell(${after},'code')">+</button></div>`;
}

function changedSources() {
  const changed = {};
  document.querySelectorAll("[data-cell] textarea").forEach(editor => {
    const index = Number(editor.closest("[data-cell]").dataset.cell);
    if (editor.value !== notebook.cells[index].source) changed[index] = editor.value;
  });
  return changed;
}

async function runCell(index) {
  const request = {cell:index, sources:changedSources(), revision:notebook.revision};
  try { await streamRun(request); }
  catch (error) { clearInterval(running && running.clock); running = null; notice(error.message); }
}

async function runAll() {
  const request = {cell:null, sources:changedSources(), revision:notebook.revision};
  try { await streamRun(request); }
  catch (error) { clearInterval(running && running.clock); running = null; notice(error.message); }
}

async function reloadNotebook() {
  if (Object.keys(changedSources()).length && !confirm("Discard unsaved notebook edits and reload from disk?")) return;
  try { renderNotebook(await api("/api/reload", {method:"POST", body:"{}"})); }
  catch (error) { notice(error.message); }
}

async function saveChanges() {
  const request = {sources:changedSources(), revision:notebook.revision};
  try { renderNotebook(await api("/api/save", {method:"POST", body:JSON.stringify(request)})); }
  catch (error) { notice(error.message); }
}

async function updateInput(binding, value) {
  const drafts = changedSources();
  try { renderNotebook(await api("/api/input", {method:"POST", body:JSON.stringify({binding, value:Number(value)})}), drafts); }
  catch (error) { notice(error.message); }
}
"""
        + load
    )


STYLE = r"""
:root { color-scheme: light dark; --bg:#ffffff; --tint:#f4f4f2; --text:#1b1b1b; --muted:#6b6b6b; --line:#dcdcdc; --accent:#2a6db5; --danger:#b3261e; }
@media (prefers-color-scheme:dark) { :root { --bg:#121212; --tint:#1c1c1c; --text:#e6e6e6; --muted:#9a9a9a; --line:#333; --accent:#8ab8ef; --danger:#ff8a80; } }
* { box-sizing:border-box; }
[hidden] { display:none !important; }
html { background:var(--bg); }
body { margin:0; background:var(--bg); color:var(--text); font:17px/1.55 "Libertinus Serif","Linux Libertine O","Iowan Old Style","Palatino Linotype",Palatino,Charter,Georgia,serif; }
a { color:var(--accent); text-decoration-thickness:1px; text-underline-offset:2px; }
code,pre,textarea,.mono { font-family:ui-monospace,SFMono-Regular,Menlo,monospace; }
code { font-size:0.85em; }
nav { position:sticky; top:0; z-index:4; display:flex; gap:12px; align-items:baseline; padding:12px 32px; background:color-mix(in srgb,var(--bg) 94%,transparent); backdrop-filter:blur(8px); }
nav strong { flex:1; font-weight:400; font-style:italic; color:var(--muted); }
#notice { position:sticky; top:48px; z-index:3; margin:0 auto; width:min(1040px,calc(100% - 48px)); padding:10px 16px; background:var(--tint); color:var(--danger); font-size:15px; }
#contents { position:fixed; top:49px; bottom:29px; left:0; width:260px; overflow:auto; display:flex; flex-direction:column; gap:2px; padding:16px 12px; font-size:13px; line-height:1.4; background:var(--bg); border-right:1px solid var(--line); transform:translateX(-100%); transition:transform 160ms ease-out; }
#contents.open { transform:none; }
@media (prefers-reduced-motion:reduce) { #contents { transition:none; } }
#contents a { color:var(--muted); text-decoration:none; padding:2px 8px; border-radius:3px; }
#contents a.level-2 { padding-left:20px; }
#contents a.current { color:var(--accent); background:var(--tint); }
#contents a:hover { color:var(--text); }
section.cell { scroll-margin-top:64px; }
body.contents-open main { margin-left:calc(max(0px, (100% - 1320px) / 2) + 280px); }
button { border:1px solid var(--line); border-radius:4px; padding:3px 10px; background:transparent; color:var(--text); font:inherit; font-size:14px; cursor:pointer; }
button:hover { border-color:var(--text); }
main { width:min(1320px,calc(100% - 128px)); margin:40px auto 140px; counter-reset:sidenote; }
.cell { display:grid; grid-template-columns:180px minmax(0,2fr) minmax(0,1fr); column-gap:40px; margin:0 0 28px; }
.cell aside { text-align:right; font-size:14px; line-height:1.5; color:var(--muted); padding-top:2px; }
.cell aside code { display:block; color:var(--accent); font-size:13px; }
.cell aside em { display:block; }
.cell aside .tools { display:flex; justify-content:flex-end; gap:2px; margin-top:6px; }
button.icon { width:26px; height:26px; padding:5px; border:0; color:var(--muted); }
button.icon:hover { color:var(--text); background:var(--tint); }
button.icon svg { width:100%; height:100%; fill:currentColor; }
button.icon svg[fill=none] { fill:none; }
.markdown > div { position:relative; }
.sidenote-ref::after { counter-increment:sidenote; content:counter(sidenote); font-size:.7em; vertical-align:super; color:var(--accent); margin-left:1px; }
.sidenote { float:right; clear:right; width:50%; margin:0 calc(-50% - 40px) 10px 0; font-size:13.5px; line-height:1.45; color:var(--muted); }
.sidenote::before { content:counter(sidenote) " "; color:var(--accent); }
.math svg { height:1.15em; vertical-align:-0.25em; } .math.display { display:block; text-align:center; margin:12px 0; } .math.display svg { height:auto; max-width:100%; }
.math-source { color:var(--muted); }
footer.book { grid-column:1 / 4; margin-top:48px; padding-top:14px; border-top:1px solid var(--line); display:flex; justify-content:space-between; font-size:14px; color:var(--muted); }
#status { position:fixed; left:0; right:0; bottom:0; z-index:7; display:flex; gap:24px; align-items:center; padding:3px 32px; font-size:13px; color:color-mix(in srgb,var(--accent) 70%,var(--text)); background:color-mix(in srgb,var(--accent) 9%,var(--bg)); }
#status .middle { flex:1; }
#status .right { display:flex; align-items:center; gap:4px; }
#status .icon { display:inline-flex; width:24px; height:24px; padding:4px; color:inherit; border-radius:4px; }
#status .icon svg { width:100%; height:100%; } #status a.icon:hover,#status button.icon:hover { background:color-mix(in srgb,var(--accent) 16%,var(--bg)); }
#status span { margin-left:8px; } #status a { color:inherit; text-decoration:none; margin-right:6px; } #status a:hover { text-decoration:underline; }
#status .reveal { cursor:pointer; } #status .reveal:hover { text-decoration:underline; }
#terminal { position:fixed; left:0; right:0; bottom:29px; z-index:6; height:280px; display:flex; flex-direction:column; background:var(--bg); border-top:1px solid var(--line); }
#terminal .log { flex:1; overflow:auto; padding:10px 32px; }
#terminal .entry { margin:0 0 10px; } #terminal .prompt { color:var(--muted); }
#terminal .line { position:relative; display:flex; gap:10px; align-items:flex-start; padding:6px 32px; border-top:1px solid var(--line); font-family:ui-monospace,SFMono-Regular,Menlo,monospace; font-size:14px; }
#terminal .line > span { color:var(--accent); padding-top:6px; }
#terminal .line .editor { flex:1; background:transparent; } #terminal .line .editor pre,#terminal .line .editor textarea { padding:6px 0; min-height:0; }
#terminal .line .editor:focus-within { box-shadow:none; }
#terminal .candidates { position:absolute; left:52px; bottom:100%; margin:0 0 4px; padding:4px 0; list-style:none; min-width:180px; background:var(--bg); border:1px solid var(--line); border-radius:4px; box-shadow:0 8px 24px color-mix(in srgb,var(--text) 12%,transparent); font-family:ui-monospace,SFMono-Regular,Menlo,monospace; font-size:13px; }
#terminal .candidates li { padding:2px 12px; } #terminal .candidates li.selected { background:var(--tint); color:var(--accent); }
.pulse { display:inline-block; width:8px; height:8px; margin-right:6px; border-radius:50%; background:var(--accent); animation:pulse 1s ease-in-out infinite; vertical-align:middle; }
@keyframes pulse { 50% { opacity:.25; } }
@media (prefers-reduced-motion:reduce) { .pulse { animation:none; } }
.cell.running aside em { color:var(--accent); }
body.terminal-open main { margin-bottom:340px; }
#contents { z-index:5; }
.markdown h1 { font-size:30px; font-weight:600; line-height:1.2; margin:0 0 14px; letter-spacing:-0.01em; }
.markdown h2 { font-size:21px; font-weight:400; font-style:italic; color:var(--accent); margin:26px 0 8px; }
.markdown h3 { font-size:18px; font-weight:400; font-style:italic; margin:18px 0 6px; }
.markdown p { margin:0 0 12px; } .markdown ul { margin:0 0 12px; padding-left:22px; }
.editor { position:relative; border-radius:4px; background:var(--tint); }
.editor pre,.editor textarea { margin:0; padding:14px 18px; font-size:14px; line-height:1.55; white-space:pre-wrap; overflow-wrap:break-word; tab-size:2; }
.editor pre { min-height:48px; color:var(--text); pointer-events:none; }
.editor textarea { position:absolute; inset:0; width:100%; height:100%; border:0; border-radius:4px; background:transparent; color:transparent; caret-color:var(--text); resize:none; overflow:hidden; outline:none; }
.editor:focus-within { box-shadow:0 0 0 1px var(--line); }
.tk-keyword { color:var(--accent); } .tk-string { color:#3a7d44; } .tk-comment { color:var(--muted); font-style:italic; } .tk-builtin { font-weight:600; } .tk-number { color:#8a4b08; }
@media (prefers-color-scheme:dark) { .tk-string { color:#8fd19e; } .tk-number { color:#e0a96d; } }
.between { display:flex; justify-content:center; height:22px; margin:-8px 0 6px 220px; width:calc((100% - 220px) * 2 / 3 - 27px); opacity:.35; transition:opacity 120ms; }
.between:hover,.between:focus-within { opacity:1; }
.between button { width:22px; height:22px; padding:0; border-radius:50%; line-height:1; font-size:15px; color:var(--muted); }
@media (prefers-reduced-motion:reduce) { .between { transition:none; } }
.cell aside .name { cursor:text; } .cell aside .unnamed { color:var(--muted); font-style:italic; }
.cell aside input.rename { width:100%; text-align:right; font:13px ui-monospace,SFMono-Regular,Menlo,monospace; color:var(--accent); border:0; border-bottom:1px solid var(--line); background:transparent; outline:none; }
.markdown .preview { cursor:text; }
.markdown .preview > :first-child { margin-top:0; }
.markdown h1:first-child { line-height:1.1; margin-top:-4px; }
.output { padding:14px 2px 0; }
.output:empty { display:none; } pre { margin:0; white-space:pre-wrap; font-size:14px; line-height:1.5; }
.colour { display:flex; align-items:center; gap:10px; font-size:14px; }
.colour .swatch { width:22px; height:22px; border-radius:4px; }
.colour small { color:var(--muted); }
.colours { display:flex; height:32px; border-radius:4px; overflow:hidden; }
.colours .swatch { flex:1; min-width:2px; }
.provenance { display:flex; flex-direction:column; gap:2px; margin-top:8px; color:var(--muted); font-size:13px; }
.error { color:var(--danger); padding:12px 2px 0; }
.stale aside em { color:var(--accent); }
.distribution header { font-size:19px; } .distribution header small,.distribution footer { color:var(--muted); font-size:14px; }
.summary { display:flex; flex-wrap:wrap; gap:8px 24px; margin:6px 0 12px; font-size:15px; }
.view-tabs { display:flex; gap:4px; margin:0 0 12px; } .view-tabs button.selected { color:var(--accent); border-color:var(--accent); }
.distribution-panel { display:none; } .distribution-panel.selected { display:block; }
.bar-row { display:grid; grid-template-columns:110px 1fr 58px; align-items:center; gap:8px; margin:3px 0; }
.bar-row span { text-align:right; font-size:13px; overflow:hidden; text-overflow:ellipsis; }
.bar-row i { display:block; height:14px; min-width:1px; background:var(--accent); opacity:.85; }
.bar-row b { font-size:12px; font-weight:400; } .distribution footer { margin-top:8px; }
.boxplot { position:relative; height:64px; margin:16px 14px 0; } .boxplot i { position:absolute; display:block; }
.boxplot .whisker { top:31px; height:1.5px; background:var(--text); } .boxplot .whisker:before,.boxplot .whisker:after { content:""; position:absolute; top:-8px; width:1.5px; height:18px; background:var(--text); }
.boxplot .whisker:before { left:0; } .boxplot .whisker:after { right:0; } .boxplot .box { top:15px; height:34px; border:1.5px solid var(--accent); background:color-mix(in srgb,var(--accent) 18%,transparent); }
.boxplot .median { top:13px; width:2px; height:38px; background:var(--accent); } .box-labels { display:flex; justify-content:space-between; font-size:13px; }
.density { width:100%; height:180px; overflow:visible; } .density polygon { fill:color-mix(in srgb,var(--accent) 20%,transparent); } .density polyline { fill:none; stroke:var(--accent); stroke-width:1.5; vector-effect:non-scaling-stroke; }
.image-view { display:flex; gap:14px; align-items:start; } .image-view > div { position:relative; max-width:75%; }
.image-view img { max-width:100%; max-height:560px; display:block; }
.image-view canvas { position:absolute; inset:0; width:100%; height:100%; pointer-events:none; }
.image-view ul { list-style:none; padding:0; margin:0; font-size:14px; } .image-view li { margin:4px 0; }
.media video { width:100%; max-height:560px; background:#000; } .media audio { width:100%; }
.clips { display:flex; flex-wrap:wrap; gap:6px; margin-top:8px; }
.transcript { max-width:68ch; } .transcript audio,.transcript video { width:100%; max-height:420px; }
.transcript article { margin-top:10px; } .transcript footer { color:var(--muted); font-size:14px; }
.word { border:0; padding:1px 2px; background:transparent; font:inherit; } .word:hover,.word.active { color:var(--accent); }
.gallery { display:grid; grid-template-columns:repeat(auto-fit,minmax(180px,1fr)); gap:10px; }
.gallery .image-view > div { max-width:100%; }
.input { display:grid; grid-template-columns:140px 1fr 60px; align-items:center; gap:10px; font-size:15px; }
.input input[type=range] { accent-color:var(--accent); }
.input small { grid-column:2; color:var(--muted); }
@media (max-width:1100px) { main { width:calc(100% - 64px); } .cell { grid-template-columns:180px minmax(0,1fr); } .sidenote { float:none; display:block; width:auto; margin:6px 0; } }
@media (max-width:760px) { .cell { grid-template-columns:1fr; row-gap:6px; } .cell aside { text-align:left; } .cell aside code,.cell aside em { display:inline; margin-right:8px; } #status .right { display:none; } }
"""


# A gaussian in the accent blue, the one shape every monty value shares.
FAVICON = "data:image/svg+xml," + (
    "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'>"
    "<path d='M0 29 C 9 29 11 11 16 11 S 23 29 32 29 Z' fill='%23cfe1f7'/>"
    "<path d='M0 29 C 9 29 11 11 16 11 S 23 29 32 29' fill='none' stroke='%232a6db5' stroke-width='2.5' stroke-linecap='round'/>"
    "</svg>"
).replace("#", "%23").replace("'", "%27").replace("<", "%3C").replace(">", "%3E").replace(" ", "%20")


def notebook_page(static_data: dict | None = None) -> bytes:
    static = static_data is not None
    initial = ""
    if static:
        encoded = json.dumps(static_data).replace("</", "<\\/")
        initial = f"<script>window.__MONTY_STATIC__=true;window.__MONTY_DATA__={encoded}</script>"
    controls = (
        ""
        if static
        else '<button onclick="reloadNotebook()">Reload</button><button onclick="runAll()">Run all</button>'
    )
    html = f"""<!doctype html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>monty notebook</title><link rel="icon" href="{FAVICON}"><style>{STYLE}</style></head>
<body><nav><strong id="title">monty</strong><button id="contents-button" hidden onclick="toggleContents()">Contents</button>{controls}</nav><div id="notice" hidden></div><aside id="contents" hidden></aside><main id="notebook"></main>
<section id="terminal" hidden><div class="log"></div><div class="line"><span>&gt;</span><div class="editor"><pre class="highlight"> </pre><textarea rows="1" spellcheck="false" aria-label="Terminal"></textarea></div><ul class="candidates" hidden></ul></div></section>
<footer id="status"><span class="left"></span><span class="middle"></span><span class="right"></span></footer>
{initial}<script>{_frontend_script(static)}</script></body></html>"""
    return html.encode()


class NotebookServer(ThreadingHTTPServer):
    def __init__(self, address, session: NotebookSession):
        super().__init__(address, NotebookHandler)
        self.session = session
        self.artifacts = ArtifactStore()
        self.access_token = secrets.token_urlsafe(24)

    def artifact_url(self, artifact: Artifact) -> str:
        token = self.artifacts.register(artifact)
        return f"/artifact/{token}?token={self.access_token}"


def _byte_range(header: str, size: int) -> tuple[int, int]:
    """Parse one HTTP byte range and reject malformed or unsatisfiable ranges."""
    if not header.startswith("bytes=") or "," in header:
        raise ValueError("unsupported range")
    first, separator, last = header[6:].partition("-")
    if not separator or (not first and not last):
        raise ValueError("malformed range")
    if not first:
        suffix = int(last)
        if suffix <= 0 or size == 0:
            raise ValueError("invalid suffix range")
        return max(0, size - suffix), size - 1
    start = int(first)
    end = size - 1 if not last else min(int(last), size - 1)
    if start < 0 or start >= size or end < start:
        raise ValueError("unsatisfiable range")
    return start, end


class NotebookHandler(BaseHTTPRequestHandler):
    server: NotebookServer

    def log_message(self, format, *args):
        return

    def _authorized(self) -> bool:
        query = parse_qs(urlparse(self.path).query)
        supplied = self.headers.get("X-Monty-Token") or (query.get("token") or [None])[0]
        return secrets.compare_digest(supplied or "", self.server.access_token)

    def _stream_run(self, requested: set[int] | None) -> None:
        """One JSON line per event while the cells run, then the whole
        notebook, so the page can show each cell settle rather than wait
        for the last one."""
        session = self.server.session
        self.send_response(HTTPStatus.OK)
        self.send_header("Content-Type", "application/x-ndjson")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()

        def line(event: dict) -> None:
            self.wfile.write((json.dumps(event) + "\n").encode())
            self.wfile.flush()

        def on_plan(indexes):
            line({"plan": list(indexes)})

        def on_cell(index):
            line({"cell": session.cell_payload(index, self.server.artifact_url)})

        try:
            session.run(requested, on_plan=on_plan, on_cell=on_cell)
        except (KeyError, ValueError, RuntimeError) as error:
            line({"error": str(error)})
            return
        line({"notebook": self._payload()})

    def _json(self, value, status=HTTPStatus.OK):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _payload(self):
        return self.server.session.payload(self.server.artifact_url)

    def do_GET(self):
        parsed = urlparse(self.path)
        if not self._authorized():
            self.send_error(HTTPStatus.FORBIDDEN)
            return
        if parsed.path == "/":
            body = notebook_page()
            self.send_response(HTTPStatus.OK)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif parsed.path == "/api/notebook":
            self.server.session.refresh_if_changed()
            self._json(self._payload())
        elif parsed.path.startswith("/artifact/"):
            self._artifact(parsed.path.rsplit("/", 1)[-1])
        else:
            self.send_error(HTTPStatus.NOT_FOUND)

    def _artifact(self, token: str):
        artifact = self.server.artifacts.get(token)
        if artifact is None:
            self.send_error(HTTPStatus.NOT_FOUND)
            return
        path = Path(artifact.path)
        try:
            size = path.stat().st_size
            start, end = 0, size - 1
            status = HTTPStatus.OK
            header = self.headers.get("Range")
            if header:
                try:
                    start, end = _byte_range(header, size)
                except ValueError:
                    self.send_response(HTTPStatus.REQUESTED_RANGE_NOT_SATISFIABLE)
                    self.send_header("Content-Range", f"bytes */{size}")
                    self.end_headers()
                    return
                if size == 0:
                    self.send_error(HTTPStatus.REQUESTED_RANGE_NOT_SATISFIABLE)
                    return
                status = HTTPStatus.PARTIAL_CONTENT
            length = end - start + 1
            self.send_response(status)
            self.send_header("Content-Type", artifact.mime)
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Content-Length", str(length))
            if status == HTTPStatus.PARTIAL_CONTENT:
                self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
            self.end_headers()
            with path.open("rb") as handle:
                handle.seek(start)
                remaining = length
                while remaining:
                    chunk = handle.read(min(64 * 1024, remaining))
                    if not chunk:
                        break
                    self.wfile.write(chunk)
                    remaining -= len(chunk)
        except OSError:
            self.send_error(HTTPStatus.NOT_FOUND)

    def do_POST(self):
        if not self._authorized():
            self.send_error(HTTPStatus.FORBIDDEN)
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
            request = json.loads(self.rfile.read(length) or b"{}")
            path = urlparse(self.path).path
            if path == "/api/run":
                # Running adopts the editor's text in memory. The file
                # changes when the reader asks for it, and not before.
                self.server.session.adopt(
                    {int(index): source for index, source in request.get("sources", {}).items()},
                    request["revision"],
                )
                cell = request.get("cell")
                self._stream_run(None if cell is None else {int(cell)})
                return
            elif path == "/api/complete":
                self._json({"candidates": self.server.session.complete(str(request.get("text", "")), str(request.get("line", "")))})
                return
            elif path == "/api/input":
                self.server.session.set_input(request["binding"], request["value"])
            elif path == "/api/save":
                self.server.session.save_cells(
                    {int(index): source for index, source in request["sources"].items()},
                    request["revision"],
                )
            elif path == "/api/reload":
                self.server.session.refresh()
            elif path == "/api/reveal":
                _reveal(self.server.session.path)
                self._json({"ok": True})
                return
            elif path == "/api/eval":
                found = self.server.session.scratch(str(request.get("source", "")))
                self._json({
                    "outputs": [bundle.serializable(self.server.artifact_url) for bundle in found["outputs"]],
                    "error": found["error"],
                })
                return
            elif path == "/api/structure":
                inserted = self.server.session.restructure(
                    {int(index): source for index, source in request.get("sources", {}).items()},
                    request["revision"],
                    request["operation"],
                )
                payload = self._payload()
                payload["inserted"] = inserted
                self._json(payload)
                return
            else:
                self._json({"error": "not found"}, HTTPStatus.NOT_FOUND)
                return
            self._json(self._payload())
        except (KeyError, ValueError, RuntimeError) as error:
            self._json({"error": str(error)}, HTTPStatus.CONFLICT)


def _reveal(path: Path) -> None:
    """Show the file in the file manager, selected where the platform can."""
    import subprocess
    import sys

    target = str(path.resolve())
    if sys.platform == "darwin":
        subprocess.Popen(["open", "-R", target])
    elif sys.platform.startswith("win"):
        subprocess.Popen(["explorer", "/select,", target])
    else:
        subprocess.Popen(["xdg-open", str(path.resolve().parent)])


def _version() -> str:
    from importlib.metadata import PackageNotFoundError, version

    try:
        return version("monty-lang")
    except PackageNotFoundError:
        return "dev"


def serve_notebook(path: str | Path, *, open_browser: bool = True) -> None:
    session = NotebookSession(path)
    server = NotebookServer(("127.0.0.1", 0), session)
    host, port = server.server_address
    url = f"http://{host}:{port}/?token={server.access_token}"
    print(f"monty notebook: {url}")
    if open_browser:
        webbrowser.open(url)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print()
    finally:
        server.server_close()


def export_notebook(path: str | Path, output: str | Path | None = None) -> Path:
    session = NotebookSession(path)
    session.run()
    failed = next(
        (
            (cell, state)
            for cell, state in zip(session.document.cells, session.states)
            if state.status in {"error", "blocked"}
        ),
        None,
    )
    if failed is not None:
        cell, state = failed
        name = cell.name or str(cell.index)
        raise MontyError(
            f"cannot export: cell {name!r} is {state.status}",
            hint=state.error,
        )

    def data_url(artifact: Artifact) -> str:
        payload = b64encode(Path(artifact.path).read_bytes()).decode()
        return f"data:{artifact.mime};base64,{payload}"

    data = session.payload(data_url)
    destination = Path(output) if output else Path(path).with_suffix(".html")
    destination.write_bytes(notebook_page(data))
    return destination
