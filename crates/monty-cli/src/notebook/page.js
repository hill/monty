"use strict";

const token = new URLSearchParams(location.search).get("token");
const $ = (selector, from = document) => from.querySelector(selector);
const all = (selector, from = document) => [...from.querySelectorAll(selector)];
const ESCAPES = {"&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;"};
const esc = value => String(value ?? "").replace(/[&<>"']/g, c => ESCAPES[c]);

let notebook;

// The server

async function send(path, body) {
  const headers = {"X-Monty-Token": token, "Content-Type": "application/json"};
  const options = body ? {method: "POST", headers, body: JSON.stringify(body)} : {headers};
  let response;
  try {
    response = await fetch(path, options);
  } catch {
    throw new Error("The notebook has stopped. Run monty notebook again and open the address it prints.");
  }
  if (!response.ok) throw new Error((await response.json()).error || response.statusText);
  return response;
}

const api = async (path, body) => (await send(path, body)).json();

function notice(message, actions = [], bad = true) {
  const bar = $("#notice");
  bar.replaceChildren();
  bar.hidden = !message;
  bar.classList.toggle("bad", bad);
  if (!message) return;
  const text = document.createElement("span");
  text.textContent = message;
  bar.append(text);
  for (const [label, act] of [...actions, ["Dismiss", () => {}]]) {
    const button = document.createElement("button");
    button.textContent = label;
    button.onclick = () => { notice(""); act(); };
    bar.append(button);
  }
}

const failed = error => notice(error.message);

// Source

const TOKEN = /(#[^\n]*)|("""(?:[^"]|"{1,2}(?!"))*(?:"{3,})?|"(?:\\[^]|\$\{[^}]*\}|[^"\\])*"?)|(\b\d[\w.]*)|([\p{L}_][\p{L}\p{N}_]*)|([^])/gu;
const KEYWORDS = new Set(WORDS.keywords);
const BUILTINS = new Set(WORDS.builtins);

function highlight(text) {
  let out = "";
  let before = "";
  for (const [whole, comment, string, number, word] of text.matchAll(TOKEN)) {
    const kind = comment ? "comment" : string ? "string" : number ? "number"
      : word && before !== "." && KEYWORDS.has(word) ? "keyword"
      : word && before !== "." && BUILTINS.has(word) ? "builtin" : "";
    out += kind ? `<span class="tk-${kind}">${esc(whole)}</span>` : esc(whole);
    before = whole;
  }
  // A last line with nothing on it has no height.
  return out + (text.endsWith("\n") || !text ? " " : "");
}

const editorHtml = (source, prose) =>
  `<div class="editor"><pre class="highlight" aria-hidden="true">${prose ? esc(source) + " " : highlight(source)}</pre>` +
  `<textarea spellcheck="${prose}" autocapitalize="off" aria-label="${prose ? "Text" : "Code"}">\n${esc(source)}</textarea></div>`;

function repaint(editor) {
  const prose = editor.closest(".markdown");
  editor.previousElementSibling.innerHTML = prose ? esc(editor.value) + " " : highlight(editor.value);
}

// Cells

const ICONS = {
  run: '<svg viewBox="0 0 16 16"><path d="M4 2.5v11l9-5.5z"/></svg>',
  delete: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M3 4.5h10M6.5 4.5v-2h3v2M4.5 4.5l.7 9h5.6l.7-9"/></svg>',
  text: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M3 3.5h10M8 3.5v10M6 13.5h4"/></svg>',
  code: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M5.5 4.5 2 8l3.5 3.5M10.5 4.5 14 8l-3.5 3.5"/></svg>',
  edit: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="m3 13 .7-3L11 2.7l2.3 2.3L6 12.3z"/></svg>',
  terminal: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="2" y="3" width="12" height="10" rx="1"/><path d="m5 6.5 2 1.5-2 1.5M8.5 10h3"/></svg>',
};
const icon = (name, label, act) =>
  `<button class="icon" title="${label}" aria-label="${label}" data-act="${act}">${ICONS[name]}</button>`;
const between = after =>
  `<div class="between"><button title="Add a cell" aria-label="Add a cell" data-act="insert" data-after="${after}">+</button></div>`;

const state = cell => {
  const took = cell.status === "ready" && cell.seconds >= 1 ? `${cell.seconds.toFixed(1)}s` : "";
  const waits = cell.effectful && cell.status === "stale" ? "waits for a run" : "";
  return [cell.status, took, waits].filter(Boolean).join(", ");
};

function cellHtml(cell) {
  const prose = cell.kind === "markdown";
  const name = cell.marked
    ? `<button class="name${cell.name ? "" : " unnamed"}" title="Rename" data-act="rename">${esc(cell.name || "unnamed")}</button>` : "";
  const switched = !cell.marked ? "" : prose ? icon("code", "Make this a code cell", "code") : icon("text", "Make this a text cell", "markdown");
  const first = prose ? icon("edit", "Edit text", "edit") : icon("run", "Run cell", "run");
  const tools = `<div class="tools">${first}${switched}${cell.marked ? icon("delete", "Delete cell", "delete") : ""}</div>`;
  const body = prose
    ? `<div class="preview">${cell.html}</div><div class="draft" hidden>${editorHtml(cell.source, true)}</div>`
    : `${editorHtml(cell.source, false)}<pre class="problem"${cell.error ? "" : " hidden"}>${esc(cell.error)}</pre><div class="output">${cell.html}</div>`;
  return `<section class="cell ${prose ? "markdown" : `code ${cell.status}`}" id="cell-${cell.index}" data-cell="${cell.index}">` +
    `<aside>${name}${prose ? "" : `<em>${esc(state(cell))}</em>`}${tools}</aside><div>${body}</div></section>${between(cell.index)}`;
}

const section = index => $(`#cell-${index}`);
const indexOf = element => Number(element.closest("[data-cell]").dataset.cell);

// Two renderings of the same distribution differ in the name of their tabs.
const same = (a, b) => a.outerHTML.replace(/name="v\d+"/g, "") === b.outerHTML.replace(/name="v\d+"/g, "");

// Puts new output in place piece by piece, so that a slider in a reader's
// hand, a chosen view and a playing recording all stay as they are.
function patchOutput(output, html) {
  const next = document.createElement("div");
  next.innerHTML = html;
  const news = [...next.children];
  const olds = [...output.children];
  news.forEach((fresh, i) => {
    const old = olds[i];
    if (!old) return output.append(fresh);
    const [a, b] = [$("input[data-binding]", old), $("input[data-binding]", fresh)];
    const slider = a && b && old.matches(".input") && ["binding", "default"].every(k => a.dataset[k] === b.dataset[k])
      && a.min === b.min && a.max === b.max && a.step === b.step;
    if (slider) {
      if (!moving.has(a.dataset.binding)) {
        a.value = b.value;
        $("output", old).textContent = $("output", fresh).textContent;
      }
      return;
    }
    if (same(old, fresh)) return;
    const views = all(".views", old).map(v => $(":checked", v)?.value);
    all(".views", fresh).forEach((v, n) => {
      const kept = views[n] && $(`[value="${views[n]}"]`, v);
      if (kept) kept.checked = true;
    });
    old.replaceWith(fresh);
  });
  olds.slice(news.length).forEach(old => old.remove());
}

function patch(cell) {
  const before = notebook.cells[cell.index];
  const at = section(cell.index);
  const editor = $("textarea", at);
  if (editor.value === before.source && editor.value !== cell.source) {
    editor.value = cell.source;
    repaint(editor);
  }
  notebook.cells[cell.index] = cell;
  if (cell.kind === "markdown") {
    if (before.html !== cell.html) $(".preview", at).innerHTML = cell.html;
    return;
  }
  at.className = `cell code ${cell.status}`;
  $("aside em", at).textContent = state(cell);
  const problem = $(".problem", at);
  problem.hidden = !cell.error;
  problem.textContent = cell.error || "";
  patchOutput($(".output", at), cell.html);
}

const shape = data => JSON.stringify(data.cells.map(c => [c.kind, c.name, c.marked]));

function render(data) {
  const kept = notebook && shape(notebook) === shape(data);
  if (kept) {
    data.cells.forEach(patch);
    notebook = data;
  } else {
    notebook = data;
    document.title = data.name;
    $("#title").textContent = data.name;
    const top = data.cells.length && data.cells[0].marked ? between("") : "";
    $("#notebook").innerHTML = top + data.cells.map(cellHtml).join("");
  }
  renderContents();
  renderStatus();
  if (data.structure_errors.length) notice(data.structure_errors.join("\n"));
}

// Contents

let watcher;

function renderContents() {
  const list = notebook.cells.flatMap(cell => (cell.headings || []).map(([level, text]) => ({index: cell.index, level, text})));
  const html = list.map(h => `<a class="level-${h.level}" href="#cell-${h.index}" data-target="${h.index}">${esc(h.text)}</a>`).join("");
  const contents = $("#contents");
  contents.hidden = $("#contents-button").hidden = !list.length;
  if (contents.innerHTML !== html) contents.innerHTML = html;
  watcher?.disconnect();
  watcher = new IntersectionObserver(entries => {
    const seen = entries.filter(e => e.isIntersecting).map(e => indexOf(e.target));
    if (!seen.length) return;
    const current = list.findLast(h => h.index <= Math.min(...seen));
    all("a", contents).forEach(a => a.classList.toggle("current", current != null && Number(a.dataset.target) === current.index));
  }, {rootMargin: "-10% 0px -70% 0px"});
  all("section.cell").forEach(s => watcher.observe(s));
}

function toggleContents() {
  const open = $("#contents").classList.toggle("open");
  document.body.classList.toggle("contents-open", open);
  $("#contents-button").setAttribute("aria-expanded", open);
}

// The status bar

let running = null;
let lastRun = null;

function sources() {
  const changed = {};
  for (const editor of all("[data-cell] textarea")) {
    if (editor.value !== notebook.cells[indexOf(editor)].source) changed[indexOf(editor)] = editor.value;
  }
  return changed;
}

const unsaved = () => notebook.unsaved || Object.keys(sources()).length > 0;

function renderStatus() {
  if (!notebook) return;
  const cells = notebook.cells.filter(cell => cell.kind === "code");
  const count = (...states) => cells.filter(cell => states.includes(cell.status)).length;
  const parts = [];
  if (running) {
    const seconds = ((performance.now() - running.started) / 1000).toFixed(1);
    parts.push(`running ${Math.min(running.done + 1, running.planned)} of ${running.planned}, ${seconds}s`);
  } else {
    if (lastRun) parts.push(`ran ${lastRun.planned} in ${lastRun.seconds.toFixed(1)}s`);
    if (count("stale")) parts.push(`${count("stale")} stale`);
    if (count("error")) parts.push(`${count("error")} failed`);
    if (count("blocked")) parts.push(`${count("blocked")} blocked`);
  }
  parts.push(unsaved() ? "unsaved" : "saved");
  $("#status .middle").textContent = parts.join(", ");
  $("#status .path").textContent = notebook.path;
  if (!$("#status .right").children.length) {
    $("#status .right").innerHTML = `<a href="${esc(notebook.vscode)}">VS Code</a>${icon("terminal", "Terminal", "terminal")}` +
      `<span class="version">monty ${esc(notebook.version)}</span>`;
  }
  const button = $("#run-all");
  button.disabled = false;
  button.textContent = running ? "Stop" : "Run all";
  button.dataset.act = running ? "stop" : "run-all";
}

// Runs

// Each line of a run's answer is one cell as it settles.
async function stream(path, body) {
  const reader = (await send(path, body)).body.getReader();
  const decoder = new TextDecoder();
  let held = "";
  const clock = setInterval(renderStatus, 100);
  try {
    for (;;) {
      const {value, done} = await reader.read();
      if (done) break;
      const lines = (held + decoder.decode(value, {stream: true})).split("\n");
      held = lines.pop();
      lines.filter(Boolean).forEach(line => take(JSON.parse(line)));
    }
  } catch {
    throw new Error("The notebook stopped during the run. Run monty notebook again and open the address it prints.");
  } finally {
    clearInterval(clock);
    running = null;
    renderStatus();
  }
}

function take(event) {
  if (event.plan) {
    running = {planned: event.plan.length, done: 0, started: performance.now()};
    for (const index of event.plan) {
      const at = section(index);
      if (!at) continue;
      at.className = "cell code running";
      $("aside em", at).textContent = "running";
    }
  } else if (event.cell) {
    if (section(event.cell.index)) patch(event.cell);
    if (running) running.done += 1;
  } else if (event.notebook) {
    if (running) lastRun = {planned: running.planned, seconds: (performance.now() - running.started) / 1000};
    running = null;
    render(event.notebook);
    if (event.error) notice(event.error);
  }
  renderStatus();
}

async function run(cells) {
  notice("");
  try {
    await stream("/api/run", {cells, sources: sources(), revision: notebook.revision});
  } catch (error) { failed(error); }
}

// Sliders on the move: the newest value goes out once the last has landed.
const moving = new Map();

async function slide(input) {
  const {binding} = input.dataset;
  const busy = moving.has(binding);
  moving.set(binding, Number(input.value));
  if (busy) return;
  try {
    for (let sent; sent !== moving.get(binding);) {
      sent = moving.get(binding);
      await stream("/api/input", {binding, value: sent});
    }
  } catch (error) { failed(error); }
  moving.delete(binding);
}

// Edits

async function save() {
  try {
    render(await api("/api/save", {sources: sources(), revision: notebook.revision}));
    notice("");
  } catch (error) { failed(error); }
}

// Tells the server of unsaved text, and marks the cells it leaves behind.
async function draft() {
  if (running || !Object.keys(sources()).length) return;
  try {
    render(await api("/api/draft", {sources: sources(), revision: notebook.revision}));
  } catch (error) { failed(error); }
}

async function structure(operation) {
  try {
    const data = await api("/api/structure", {sources: sources(), revision: notebook.revision, operation});
    render(data);
    if (data.inserted != null) $("textarea", section(data.inserted))?.focus();
  } catch (error) { failed(error); }
}

async function reload(sure) {
  if (!sure && unsaved()) {
    return notice("Reloading drops the edits you have not saved.", [["Reload", () => reload(true)]]);
  }
  try {
    const data = await api("/api/reload", {});
    notebook = null;
    render(data);
    notice("");
  } catch (error) { failed(error); }
}

function rename(index) {
  const label = $("aside .name", section(index));
  const current = notebook.cells[index].name || "";
  const input = document.createElement("input");
  input.value = current;
  input.className = "rename";
  input.setAttribute("aria-label", "Name");
  let settled = false;
  const finish = commit => {
    if (settled) return;
    settled = true;
    const name = input.value.trim();
    input.replaceWith(label);
    if (commit && name !== current) structure({op: "rename", index, name});
  };
  input.onkeydown = event => {
    if (event.key === "Enter" || event.key === "Escape") { event.preventDefault(); finish(event.key === "Enter"); }
  };
  input.onblur = () => finish(true);
  label.replaceWith(input);
  input.select();
}

function editText(index) {
  const at = section(index);
  $(".preview", at).hidden = true;
  $(".draft", at).hidden = false;
  $("textarea", at).focus();
}

async function leaveText(at) {
  const source = $("textarea", at).value;
  $(".preview", at).hidden = false;
  $(".draft", at).hidden = true;
  if (source === notebook.cells[indexOf(at)].source) return;
  try { $(".preview", at).innerHTML = (await api("/api/preview", {source})).html; } catch (error) { failed(error); }
  draft();
}

const ACTS = {
  contents: toggleContents,
  reload: () => reload(),
  "run-all": () => run(null),
  stop: () => api("/api/stop", {}).catch(failed),
  reveal: () => api("/api/reveal", {}).catch(failed),
  terminal: () => toggleTerminal(),
  run: button => run([indexOf(button)]),
  edit: button => editText(indexOf(button)),
  rename: button => rename(indexOf(button)),
  code: button => structure({op: "kind", index: indexOf(button), kind: "code"}),
  markdown: button => structure({op: "kind", index: indexOf(button), kind: "markdown"}),
  insert: button => structure({op: "insert", after: button.dataset.after === "" ? null : Number(button.dataset.after), kind: "code"}),
  delete: button => {
    const index = indexOf(button);
    const go = () => structure({op: "delete", index});
    if ($("textarea", section(index)).value.trim()) notice("Delete this cell?", [["Delete", go]], false);
    else go();
  },
};

// The terminal

const past = [];
let pastAt = 0;
let candidates = [];
let candidateAt = 0;

function toggleTerminal(open = $("#terminal").hidden) {
  $("#terminal").hidden = !open;
  document.body.classList.toggle("terminal-open", open);
  if (open) $("#terminal textarea").focus();
}

function setTerminal(text) {
  const input = $("#terminal textarea");
  input.value = text;
  repaint(input);
  input.setSelectionRange(text.length, text.length);
}

function showCandidates(found, at = 0) {
  candidates = found;
  candidateAt = at;
  const list = $("#terminal .candidates");
  list.innerHTML = found.map((name, i) => `<li class="${i === at ? "selected" : ""}">${esc(name)}</li>`).join("");
  list.hidden = found.length < 2;
  $(".selected", list)?.scrollIntoView({block: "nearest"});
}

function wordBefore(input) {
  const line = input.value.slice(0, input.selectionStart);
  return {line, text: line.match(/[\p{L}_][\p{L}\p{N}_]*$/u)?.[0] ?? ""};
}

function accept(name) {
  const input = $("#terminal textarea");
  const {line, text} = wordBefore(input);
  setTerminal(line.slice(0, line.length - text.length) + name + input.value.slice(input.selectionStart));
  showCandidates([]);
}

async function complete() {
  try {
    const found = (await api("/api/complete", wordBefore($("#terminal textarea")))).candidates;
    if (found.length === 1) accept(found[0]); else showCandidates(found);
  } catch (error) { failed(error); }
}

async function evaluate(source) {
  const log = $("#terminal .log");
  const entry = document.createElement("div");
  entry.className = "entry";
  entry.innerHTML = `<pre class="prompt">${highlight(source)}</pre><div class="output"></div>`;
  log.append(entry);
  log.scrollTop = log.scrollHeight;
  let html = "";
  try {
    const found = await api("/api/eval", {source});
    html = found.html + (found.error ? `<pre class="problem">${esc(found.error)}</pre>` : "");
  } catch (error) { html = `<pre class="problem">${esc(error.message)}</pre>`; }
  $(".output", entry).innerHTML = html;
  log.scrollTop = log.scrollHeight;
}

function terminalKey(event, input) {
  const open = candidates.length > 1;
  const take = act => { event.preventDefault(); act(); };
  if (event.key === "Escape") return take(() => open ? showCandidates([]) : toggleTerminal(false));
  if (event.key === "Tab") {
    const step = event.shiftKey ? candidates.length - 1 : 1;
    return take(() => open ? showCandidates(candidates, (candidateAt + step) % candidates.length) : complete());
  }
  if (event.key === "Enter" && !event.shiftKey) {
    return take(() => {
      if (open) return accept(candidates[candidateAt]);
      const source = input.value;
      if (!source.trim()) return;
      pastAt = past.push(source);
      setTerminal("");
      evaluate(source);
    });
  }
  if (event.key === "ArrowUp" && !open && pastAt > 0) return take(() => setTerminal(past[--pastAt]));
  if (event.key === "ArrowDown" && !open && pastAt < past.length) return take(() => setTerminal(past[++pastAt] || ""));
  if (open && event.key.length === 1) showCandidates([]);
}

// The keyboard and the mouse

function type(text) {
  // The one way to insert that a browser's undo knows about.
  document.execCommand("insertText", false, text);
}

function cellKey(event, editor) {
  const at = editor.closest("[data-cell]");
  const code = at.classList.contains("code");
  if (event.key === "Escape") {
    event.preventDefault();
    editor.blur();
  } else if (event.key === "Enter" && (event.shiftKey || event.metaKey || event.ctrlKey)) {
    event.preventDefault();
    if (code) run([indexOf(at)]); else editor.blur();
  } else if (event.key === "Tab" && !event.shiftKey && code) {
    event.preventDefault();
    type("  ");
  } else if (event.key === "Enter" && code) {
    const line = editor.value.slice(0, editor.selectionStart).split("\n").pop();
    event.preventDefault();
    type("\n" + line.match(/^ */)[0] + (/[{[(]\s*$/.test(line) ? "  " : ""));
  }
}

document.addEventListener("keydown", event => {
  const chord = event.metaKey || event.ctrlKey;
  if (chord && event.key === "j") { event.preventDefault(); return toggleTerminal(); }
  if (chord && event.key === "s") { event.preventDefault(); return save(); }
  if (!event.target.matches("textarea")) return;
  if (event.target.closest("#terminal")) terminalKey(event, event.target);
  else cellKey(event, event.target);
});

document.addEventListener("input", event => {
  if (event.target.matches(".editor textarea")) repaint(event.target);
  if (event.target.matches("input[data-binding]")) {
    $("output", event.target.closest(".input")).textContent = event.target.value;
    slide(event.target);
  }
  renderStatus();
});

document.addEventListener("focusout", event => {
  if (!event.target.matches("[data-cell] textarea")) return;
  const prose = event.target.closest(".markdown");
  // A press on Run or Save sends the text itself.
  if (event.relatedTarget?.closest("[data-act]") && !prose) return;
  if (prose) leaveText(prose); else draft();
});

document.addEventListener("click", event => {
  const act = event.target.closest("[data-act]");
  if (act) return ACTS[act.dataset.act](act);
  const name = event.target.closest(".candidates li");
  if (name) return accept(name.textContent);
  const seek = event.target.closest("[data-seek]");
  const media = seek && $("audio, video", seek.closest(".media"));
  if (media) { media.currentTime = Number(seek.dataset.seek); media.play(); }
});

document.addEventListener("dblclick", event => {
  const preview = event.target.closest(".preview");
  if (preview) editText(indexOf(preview));
});

// Media events do not bubble.
document.addEventListener("timeupdate", event => {
  const at = event.target.currentTime;
  for (const word of all(".words span", event.target.closest(".media") || document.body)) {
    word.classList.toggle("active", Number(word.dataset.seek) <= at && at < Number(word.dataset.until));
  }
}, true);

window.addEventListener("beforeunload", event => { if (notebook && unsaved()) event.preventDefault(); });

window.addEventListener("focus", async () => {
  if (!notebook || running) return;
  try {
    if (!(await api("/api/disk")).changed) return;
    if (unsaved()) notice("The file changed on disk.", [["Reload", () => reload(true)]]);
    else reload(true);
  } catch (error) { failed(error); }
});

api("/api/notebook").then(render).catch(failed);
