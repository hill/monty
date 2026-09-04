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
from .cells import CellAnalysis, analyze_cell, notebook_errors, parse_notebook
from .display import Artifact, RenderBundle, Slider, render
from .errors import MontyError
from .interp import Interpreter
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
            current_source = _read_source(self.path)
            if parse_notebook(current_source).revision != revision:
                raise RuntimeError("the notebook changed on disk; reload before saving")
            if any(line.startswith("<<<<<<<") for line in current_source.splitlines()):
                raise RuntimeError("resolve Git conflict markers before saving")
            updated = self._with_sources(sources)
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
                "source": cell.display_source,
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
    return (
        r"""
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
  });
}

function markdown(source) {
  return source.split("\n").map(line => {
    if (line.startsWith("### ")) return `<h3>${esc(line.slice(4))}</h3>`;
    if (line.startsWith("## ")) return `<h2>${esc(line.slice(3))}</h2>`;
    if (line.startsWith("# ")) return `<h1>${esc(line.slice(2))}</h1>`;
    if (!line.trim()) return "<div class=space></div>";
    return `<p>${esc(line)}</p>`;
  }).join("");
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
  document.title = `${data.name} — monty`;
  document.querySelector("#title").textContent = data.name;
  const root = document.querySelector("#notebook");
  root.innerHTML = data.cells.map(cell => {
    const label = cell.name ? `<span>${esc(cell.name)}</span>` : "";
    const source = Object.hasOwn(drafts, cell.index) ? drafts[cell.index] : cell.source;
    if (cell.kind === "markdown") {
      const editor = window.__MONTY_STATIC__ ? "" : `<details><summary>Edit Markdown</summary><textarea spellcheck=true>${esc(source)}</textarea><button onclick="saveChanges()">Save changes</button></details>`;
      return `<section class="cell markdown" data-cell=${cell.index}>${label}${markdown(source)}${editor}</section>`;
    }
    const outputs = cell.outputs.map(renderBundle).join("");
    const operations = cell.operations.length
      ? `<div class=provenance>${cell.operations.map(operation => `<span class="${operation.status}">${esc(operation.operation)} · ${esc(operation.status)} · ${esc(operation.provider)} · input ${esc(operation.input)}</span>`).join("")}</div>`
      : "";
    const controls = window.__MONTY_STATIC__ ? "" : `<button onclick="runCell(${cell.index})">Run</button><button onclick="saveChanges()">Save</button>`;
    return `<section class="cell code ${cell.status}" data-cell=${cell.index}><header>${label}<small>${cell.effectful ? "effectful" : "pure"} · ${cell.status}</small>${controls}</header><textarea spellcheck=false>${esc(source)}</textarea>${cell.error ? `<pre class=error>${esc(cell.error)}</pre>` : ""}<div class=output>${outputs}${operations}</div></section>`;
  }).join("");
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
  try { renderNotebook(await api("/api/run", {method:"POST", body:JSON.stringify(request)})); }
  catch (error) { alert(error.message); }
}

async function runAll() {
  const request = {cell:null, sources:changedSources(), revision:notebook.revision};
  try { renderNotebook(await api("/api/run", {method:"POST", body:JSON.stringify(request)})); }
  catch (error) { alert(error.message); }
}

async function reloadNotebook() {
  if (Object.keys(changedSources()).length && !confirm("Discard unsaved notebook edits and reload from disk?")) return;
  try { renderNotebook(await api("/api/reload", {method:"POST", body:"{}"})); }
  catch (error) { alert(error.message); }
}

async function saveChanges() {
  const request = {sources:changedSources(), revision:notebook.revision};
  try { renderNotebook(await api("/api/save", {method:"POST", body:JSON.stringify(request)})); }
  catch (error) { alert(error.message); }
}

async function updateInput(binding, value) {
  const drafts = changedSources();
  try { renderNotebook(await api("/api/input", {method:"POST", body:JSON.stringify({binding, value:Number(value)})}), drafts); }
  catch (error) { alert(error.message); }
}
"""
        + load
    )


STYLE = r"""
:root { color-scheme: light dark; --bg:#faf9f7; --panel:#fff; --text:#202124; --muted:#6c6f75; --line:#dedbd5; --accent:#6c5ce7; --danger:#c0392b; }
@media (prefers-color-scheme:dark) { :root { --bg:#171717; --panel:#222; --text:#eee; --muted:#aaa; --line:#3b3b3b; --accent:#a89cff; --danger:#ff7675; } }
* { box-sizing:border-box; }
body { margin:0; background:var(--bg); color:var(--text); font:15px/1.5 system-ui,sans-serif; }
nav { position:sticky; top:0; z-index:4; display:flex; gap:12px; align-items:center; padding:10px 24px; background:color-mix(in srgb,var(--bg) 92%,transparent); border-bottom:1px solid var(--line); backdrop-filter:blur(8px); }
nav strong { flex:1; } button { border:1px solid var(--line); border-radius:6px; padding:5px 10px; background:var(--panel); color:var(--text); cursor:pointer; }
main { width:min(940px,calc(100% - 32px)); margin:28px auto 100px; }
.cell { position:relative; margin:14px 0; }
.cell > span,.cell header span { color:var(--accent); font:12px ui-monospace,monospace; }
.markdown { padding:4px 18px; } .markdown h1 { font-size:32px; margin-bottom:6px; } .markdown p { margin:5px 0; } .space { height:8px; }
.markdown details { margin-top:10px; color:var(--muted); } .markdown details textarea { margin-top:6px; border:1px solid var(--line); border-radius:6px; color:var(--text); }
.markdown details button { margin-top:6px; }
.code { border:1px solid var(--line); border-radius:10px; background:var(--panel); overflow:hidden; }
.code header { display:flex; align-items:center; gap:10px; padding:7px 10px; border-bottom:1px solid var(--line); }
.code header small { color:var(--muted); margin-right:auto; }
textarea { display:block; width:100%; min-height:92px; resize:vertical; padding:14px 16px; border:0; background:transparent; color:var(--text); font:14px/1.55 ui-monospace,SFMono-Regular,Menlo,monospace; outline:none; field-sizing:content; }
.colour { display:flex; align-items:center; gap:10px; font:13px/1.5 ui-monospace,monospace; }
.colour .swatch { width:22px; height:22px; border-radius:5px; border:1px solid var(--line); }
.colour small { color:var(--muted); }
.colours { display:flex; height:32px; border-radius:5px; overflow:hidden; border:1px solid var(--line); }
.colours .swatch { flex:1; min-width:2px; }
.output { border-top:1px solid var(--line); padding:12px 16px; }
.output:empty { display:none; } pre { margin:0; white-space:pre-wrap; font:13px/1.5 ui-monospace,monospace; }
.provenance { display:flex; flex-wrap:wrap; gap:5px; margin-top:10px; } .provenance span { padding:2px 6px; border:1px solid var(--line); border-radius:99px; color:var(--muted); font:10px ui-monospace,monospace; }
.provenance span.computed { border-color:var(--accent); }
.error { color:var(--danger); border-top:1px solid var(--line); padding:12px 16px; }
.stale { opacity:.72; } .stale header { box-shadow:inset 4px 0 #e1a32c; }
.distribution header { font-weight:700; font-size:17px; } .distribution header small,.distribution footer { color:var(--muted); font-weight:400; }
.summary { display:flex; flex-wrap:wrap; gap:12px 24px; margin:8px 0 14px; }
.view-tabs { display:flex; gap:4px; margin:0 0 10px; } .view-tabs button.selected { color:var(--accent); border-color:var(--accent); }
.distribution-panel { display:none; } .distribution-panel.selected { display:block; }
.bar-row { display:grid; grid-template-columns:110px 1fr 58px; align-items:center; gap:8px; margin:3px 0; }
.bar-row span { text-align:right; font:12px ui-monospace,monospace; overflow:hidden; text-overflow:ellipsis; }
.bar-row i { display:block; height:15px; min-width:1px; background:var(--accent); border-radius:2px; }
.bar-row b { font-size:11px; } .distribution footer { margin-top:8px; font-size:11px; }
.boxplot { position:relative; height:64px; margin:16px 14px 0; } .boxplot i { position:absolute; display:block; }
.boxplot .whisker { top:31px; height:2px; background:var(--text); } .boxplot .whisker:before,.boxplot .whisker:after { content:""; position:absolute; top:-8px; width:2px; height:18px; background:var(--text); }
.boxplot .whisker:before { left:0; } .boxplot .whisker:after { right:0; } .boxplot .box { top:15px; height:34px; border:2px solid var(--accent); background:color-mix(in srgb,var(--accent) 18%,transparent); }
.boxplot .median { top:13px; width:3px; height:38px; background:var(--accent); } .box-labels { display:flex; justify-content:space-between; font:11px ui-monospace,monospace; }
.density { width:100%; height:180px; overflow:visible; } .density polygon { fill:color-mix(in srgb,var(--accent) 20%,transparent); } .density polyline { fill:none; stroke:var(--accent); stroke-width:2; vector-effect:non-scaling-stroke; }
.image-view { display:flex; gap:14px; align-items:start; } .image-view > div { position:relative; max-width:75%; }
.image-view img { max-width:100%; max-height:560px; display:block; border-radius:5px; }
.image-view canvas { position:absolute; inset:0; width:100%; height:100%; pointer-events:none; }
.image-view ul { list-style:none; padding:0; margin:0; } .image-view li { margin:4px 0; }
.media video { width:100%; max-height:560px; background:#000; } .media audio { width:100%; }
.clips { display:flex; flex-wrap:wrap; gap:6px; margin-top:8px; }
.transcript { max-width:70ch; font-size:17px; } .transcript audio,.transcript video { width:100%; max-height:420px; }
.transcript article { margin-top:10px; } .transcript footer { color:var(--muted); font-size:12px; }
.word { border:0; padding:1px 2px; background:transparent; font:inherit; } .word:hover,.word.active { color:var(--accent); }
.gallery { display:grid; grid-template-columns:repeat(auto-fit,minmax(180px,1fr)); gap:10px; }
.gallery .image-view > div { max-width:100%; }
.input { display:grid; grid-template-columns:140px 1fr 60px; align-items:center; gap:10px; }
.input small { grid-column:2; color:var(--muted); }
"""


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
<title>monty notebook</title><style>{STYLE}</style></head>
<body><nav><strong id="title">monty</strong>{controls}</nav><main id="notebook"></main>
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
                self.server.session.run(None if cell is None else {int(cell)})
            elif path == "/api/input":
                self.server.session.set_input(request["binding"], request["value"])
            elif path == "/api/save":
                self.server.session.save_cells(
                    {int(index): source for index, source in request["sources"].items()},
                    request["revision"],
                )
            elif path == "/api/reload":
                self.server.session.refresh()
            else:
                self._json({"error": "not found"}, HTTPStatus.NOT_FOUND)
                return
            self._json(self._payload())
        except (KeyError, ValueError, RuntimeError) as error:
            self._json({"error": str(error)}, HTTPStatus.CONFLICT)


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
