const path = require("node:path");
const fs = require("node:fs");
const { spawn } = require("node:child_process");
const readline = require("node:readline");
const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");
const { parseCells, serializeCells, hasCellMarkers } = require("./serializer");

const NOTEBOOK_TYPE = "monty-notebook";
const RENDERER_ID = "monty-renderer";
const PROVENANCE_MIME = "application/vnd.monty.provenance+json";

let client;
let log;
const kernels = new Map();
const statusChanged = new vscode.EventEmitter();
// Files the user chose to keep as text for this session.
const keepAsText = new Set();

function config() {
  return vscode.workspace.getConfiguration("monty");
}

function workspaceFolder(uri) {
  return vscode.workspace.getWorkspaceFolder(uri)?.uri.fsPath || path.dirname(uri.fsPath);
}

function resolveCommand(setting, uri) {
  const folder = vscode.workspace.getWorkspaceFolder(uri) || vscode.workspace.workspaceFolders?.[0];
  const command = config().get(setting).replace(/\$\{workspaceFolder\}/g, folder?.uri.fsPath || "");
  // A checkout of Monty runs the binary it built, so a cloned repo works
  // before anything is on PATH.
  if (folder && command === "monty") {
    const built = path.join(folder.uri.fsPath, "target", "release", "monty");
    if (fs.existsSync(built)) return built;
  }
  return command;
}

function shellQuote(value) {
  return `'${value.replaceAll("'", `'\"'\"'`)}'`;
}

// Serializer: `.mt` text in, cells out, and back again.

class MontySerializer {
  deserializeNotebook(content) {
    const parsed = parseCells(new TextDecoder().decode(content));
    const cells = parsed.cells.map((cell) => {
      const data = new vscode.NotebookCellData(
        cell.kind === "markdown" ? vscode.NotebookCellKind.Markup : vscode.NotebookCellKind.Code,
        cell.value,
        cell.kind === "markdown" ? "markdown" : "monty",
      );
      data.metadata = { name: cell.name, preamble: cell.preamble, gap: cell.gap };
      return data;
    });
    const notebook = new vscode.NotebookData(cells);
    notebook.metadata = { newline: parsed.newline };
    return notebook;
  }

  serializeNotebook(data) {
    const cells = data.cells.map((cell) => ({
      kind: cell.kind === vscode.NotebookCellKind.Markup ? "markdown" : "code",
      value: cell.value,
      name: cell.metadata?.name || null,
      preamble: Boolean(cell.metadata?.preamble),
      gap: cell.metadata?.gap,
    }));
    return new TextEncoder().encode(serializeCells(cells, data.metadata?.newline || "\n"));
  }
}

function notebookSource(notebook) {
  const cells = notebook.getCells().map((cell) => ({
    kind: cell.kind === vscode.NotebookCellKind.Markup ? "markdown" : "code",
    value: cell.document.getText(),
    name: cell.metadata?.name || null,
    preamble: Boolean(cell.metadata?.preamble),
    gap: cell.metadata?.gap,
  }));
  return serializeCells(cells, notebook.metadata?.newline || "\n");
}

// Outputs: Monty render bundles become notebook output items.

function errorOutput(text) {
  const error = new Error(text);
  error.name = "monty";
  error.stack = text;
  return new vscode.NotebookCellOutput([vscode.NotebookCellOutputItem.error(error)]);
}

function cellOutputs(cell) {
  const outputs = [];
  for (const bundle of cell.outputs) {
    const text = String(bundle.data["text/plain"] ?? "");
    if (bundle.metadata?.stream === "stdout") {
      outputs.push(new vscode.NotebookCellOutput([vscode.NotebookCellOutputItem.stdout(`${text}\n`)]));
      continue;
    }
    const items = Object.entries(bundle.data)
      .filter(([mime]) => mime !== "text/plain")
      .map(([mime, value]) => vscode.NotebookCellOutputItem.json(value, mime));
    items.push(vscode.NotebookCellOutputItem.text(text, "text/plain"));
    outputs.push(new vscode.NotebookCellOutput(items));
  }
  if (cell.operations.length) {
    outputs.push(new vscode.NotebookCellOutput([
      vscode.NotebookCellOutputItem.json({ kind: "provenance", operations: cell.operations }, PROVENANCE_MIME),
    ]));
  }
  if (cell.error) outputs.push(errorOutput(cell.error));
  return outputs;
}

// Kernel: one `monty kernel` process per open notebook, driven over JSON lines.

class Kernel {
  constructor(notebook, controller) {
    this.notebook = notebook;
    this.controller = controller;
    this.process = null;
    this.pending = new Map();
    this.nextId = 1;
    this.order = 0;
    this.queue = Promise.resolve();
    this.executions = new Map();
    this.graph = null;
    this.stale = new Set();
  }

  start() {
    const uri = this.notebook.uri;
    const command = resolveCommand("command", uri);
    log.appendLine(`starting ${command} kernel ${uri.fsPath}`);
    const child = spawn(command, ["kernel", uri.fsPath], { cwd: workspaceFolder(uri), env: process.env });
    this.process = child;
    this.ready = new Promise((resolve, reject) => {
      this.resolveReady = resolve;
      this.rejectReady = reject;
    });
    this.ready.catch(() => {});
    child.on("error", (error) => {
      this.fail(new Error(`could not start ${command} (${error.message}). Set monty.command to the monty executable.`));
      this.process = null;
    });
    child.on("exit", (code, signal) => {
      log.appendLine(`kernel exited (${signal || code})`);
      this.fail(new Error(`the kernel exited (${signal || code}); see the Monty output channel`));
      if (this.process === child) this.process = null;
    });
    readline.createInterface({ input: child.stdout }).on("line", (line) => this.receive(line));
    readline.createInterface({ input: child.stderr }).on("line", (line) => log.appendLine(line));
  }

  fail(error) {
    this.rejectReady?.(error);
    for (const request of this.pending.values()) request.reject(error);
    this.pending.clear();
  }

  receive(line) {
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      log.appendLine(line);
      return;
    }
    if (message.event === "ready") {
      this.resolveReady?.(message);
      return;
    }
    const request = this.pending.get(message.id);
    if (!request) return;
    if (message.event) request.onEvent(message);
    else if (message.error) {
      this.pending.delete(message.id);
      request.reject(new Error(message.error));
    } else {
      this.pending.delete(message.id);
      request.resolve(message.result);
    }
  }

  async request(method, params, onEvent) {
    if (!this.process) this.start();
    await this.ready;
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject, onEvent });
      this.process.stdin.write(`${JSON.stringify({ id, method, params })}\n`);
    });
  }

  claim(cell) {
    if (cell.kind !== vscode.NotebookCellKind.Code) return null;
    if (!this.executions.has(cell.index)) {
      this.executions.set(cell.index, this.controller.createNotebookCellExecution(cell));
    }
    return this.executions.get(cell.index);
  }

  enqueue(method, params, indexes) {
    const run = this.queue.then(() => this.perform(method, params, indexes));
    this.queue = run.catch(() => {});
    return run;
  }

  execute(cells) {
    for (const cell of cells) this.claim(cell);
    return this.enqueue("run", { cells: cells.map((cell) => cell.index) }, cells.map((cell) => cell.index));
  }

  input(binding, value) {
    return this.enqueue("input", { binding, value }, []);
  }

  async perform(method, params, indexes) {
    const cells = this.notebook.getCells();
    const started = new Set();
    const begin = (index) => {
      const execution = cells[index] && this.claim(cells[index]);
      if (execution && !started.has(index)) {
        execution.start(Date.now());
        started.add(index);
      }
    };
    for (const index of indexes) begin(index);
    try {
      const result = await this.request(method, { ...params, source: notebookSource(this.notebook) }, (event) => {
        if (event.event === "plan") event.cells.forEach(begin);
        if (event.event === "cell") this.settle(event.cell);
      });
      if (result.cells.length !== cells.length) {
        throw new Error("a cell holds a line that starts a new one, `# %%`");
      }
      this.graph = result.cells.map((cell) => ({ definitions: cell.definitions, references: cell.references }));
      for (const index of started) this.finish(index, errorOutput("the cell did not run"), false);
    } catch (error) {
      for (const index of new Set([...indexes, ...started])) this.finish(index, errorOutput(error.message), false);
      vscode.window.showErrorMessage(`Monty: ${error.message}`);
    }
  }

  settle(payload) {
    const execution = this.executions.get(payload.index);
    if (!execution) return;
    execution.executionOrder = ++this.order;
    this.finish(payload.index, cellOutputs(payload), payload.status === "ready");
  }

  finish(index, outputs, success) {
    const execution = this.executions.get(index);
    if (!execution) return;
    this.executions.delete(index);
    this.stale.delete(index);
    try {
      execution.replaceOutput(outputs);
      execution.end(success, Date.now());
    } catch (error) {
      log.appendLine(`could not finish cell ${index}: ${error.message}`);
    }
    statusChanged.fire();
  }

  markStale(index) {
    if (!this.graph) return;
    const owners = new Map();
    const dependents = new Map(this.graph.map((_, cellIndex) => [cellIndex, new Set()]));
    this.graph.forEach((cell, cellIndex) => {
      for (const reference of cell.references) {
        if (owners.has(reference)) dependents.get(owners.get(reference)).add(cellIndex);
      }
      for (const definition of cell.definitions) owners.set(definition, cellIndex);
    });
    const pending = [index];
    while (pending.length) {
      const current = pending.pop();
      if (this.stale.has(current)) continue;
      this.stale.add(current);
      pending.push(...(dependents.get(current) || []));
    }
    statusChanged.fire();
  }

  structureChanged() {
    this.graph = null;
    this.stale.clear();
    statusChanged.fire();
  }

  dispose() {
    const child = this.process;
    this.process = null;
    this.fail(new Error("the kernel was stopped"));
    for (const index of [...this.executions.keys()]) this.finish(index, [], false);
    if (child) {
      try {
        child.stdin.write(`${JSON.stringify({ id: 0, method: "shutdown" })}\n`);
        child.stdin.end();
      } catch {
        // the process is already gone
      }
      setTimeout(() => child.kill(), 1000);
    }
  }

  // Past the queue, since the run it stops is at the head of it.
  interrupt() {
    if (this.process) this.request("interrupt", {}).catch((error) => log.appendLine(error.message));
  }

  restart() {
    this.dispose();
    this.order = 0;
    this.start();
  }
}

function kernelFor(notebook, controller) {
  const key = notebook.uri.toString();
  if (!kernels.has(key)) kernels.set(key, new Kernel(notebook, controller));
  return kernels.get(key);
}

// Opening: a `.mt` file with cells opens as a notebook, a plain script as text.

function isPlainMontyEditor(editor) {
  return editor && editor.document.languageId === "monty" && editor.document.uri.scheme === "file";
}

async function textTabFor(uri) {
  for (const group of vscode.window.tabGroups.all) {
    for (const tab of group.tabs) {
      if (tab.input instanceof vscode.TabInputText && tab.input.uri.toString() === uri.toString()) return tab;
    }
  }
  return null;
}

async function openAsNotebook(uri, viewColumn) {
  keepAsText.delete(uri.toString());
  const tab = await textTabFor(uri);
  if (tab) await vscode.window.tabGroups.close(tab);
  await vscode.commands.executeCommand("vscode.openWith", uri, NOTEBOOK_TYPE, viewColumn);
}

async function maybeOpenAsNotebook(editor) {
  if (!isPlainMontyEditor(editor) || !config().get("notebook.autoOpen")) return;
  const { document } = editor;
  if (document.isDirty || keepAsText.has(document.uri.toString())) return;
  if (!hasCellMarkers(document.getText())) return;
  await openAsNotebook(document.uri, editor.viewColumn);
}

function activeMontyUri() {
  const notebook = vscode.window.activeNotebookEditor?.notebook;
  if (notebook && notebook.notebookType === NOTEBOOK_TYPE) return notebook.uri;
  const editor = vscode.window.activeTextEditor;
  if (isPlainMontyEditor(editor)) return editor.document.uri;
  return null;
}

async function runMonty(subcommand) {
  const uri = activeMontyUri();
  if (!uri) {
    vscode.window.showErrorMessage("Open a Monty file first.");
    return;
  }
  if (!(await vscode.workspace.save(uri))) {
    vscode.window.showErrorMessage(`Save the Monty file before running ${subcommand}.`);
    return;
  }
  const terminal = vscode.window.createTerminal({ name: `Monty ${subcommand}`, cwd: workspaceFolder(uri) });
  terminal.show();
  terminal.sendText(`${shellQuote(resolveCommand("command", uri))} ${subcommand} ${shellQuote(uri.fsPath)}`);
}

async function nameCell(cell) {
  cell = cell || vscode.window.activeNotebookEditor?.notebook.cellAt(vscode.window.activeNotebookEditor.selection.start);
  if (!cell) return;
  const name = await vscode.window.showInputBox({
    prompt: "Cell name",
    value: cell.metadata?.name || "",
    validateInput: (value) => (value && !/^[A-Za-z0-9][A-Za-z0-9_.-]*$/.test(value) ? "Use letters, digits, dots, dashes and underscores" : null),
  });
  if (name === undefined) return;
  const edit = new vscode.WorkspaceEdit();
  edit.set(cell.notebook.uri, [vscode.NotebookEdit.updateCellMetadata(cell.index, { ...cell.metadata, name: name || null })]);
  await vscode.workspace.applyEdit(edit);
  statusChanged.fire();
}

function activate(context) {
  log = vscode.window.createOutputChannel("Monty");
  client = new LanguageClient(
    "monty",
    "monty language server",
    { command: resolveCommand("server.command", vscode.Uri.file("/")), args: config().get("server.args") },
    {
      documentSelector: [
        { scheme: "file", language: "monty" },
        { scheme: "vscode-notebook-cell", language: "monty" },
      ],
    },
  );
  client.start().catch((error) => log.appendLine(`language server: ${error.message}`));

  const controller = vscode.notebooks.createNotebookController("monty-kernel", NOTEBOOK_TYPE, "Monty");
  controller.supportedLanguages = ["monty"];
  controller.supportsExecutionOrder = true;
  controller.description = "Local monty kernel";
  controller.executeHandler = (cells, notebook) => kernelFor(notebook, controller).execute(cells);
  controller.interruptHandler = (notebook) => kernelFor(notebook, controller).interrupt();

  const messaging = vscode.notebooks.createRendererMessaging(RENDERER_ID);

  context.subscriptions.push(
    log,
    controller,
    vscode.workspace.registerNotebookSerializer(NOTEBOOK_TYPE, new MontySerializer(), { transientOutputs: true }),
    messaging.onDidReceiveMessage(({ editor, message }) => {
      if (message?.type === "input") kernelFor(editor.notebook, controller).input(message.binding, message.value);
    }),
    vscode.notebooks.registerNotebookCellStatusBarItemProvider(NOTEBOOK_TYPE, {
      onDidChangeCellStatusBarItems: statusChanged.event,
      provideCellStatusBarItems(cell) {
        const items = [];
        if (cell.metadata?.name) {
          const item = new vscode.NotebookCellStatusBarItem(`$(tag) ${cell.metadata.name}`, vscode.NotebookCellStatusBarAlignment.Left);
          item.command = { command: "monty.nameCell", title: "Rename cell", arguments: [cell] };
          item.tooltip = "Cell name";
          items.push(item);
        }
        const kernel = kernels.get(cell.notebook.uri.toString());
        if (kernel?.stale.has(cell.index) && cell.outputs.length) {
          const item = new vscode.NotebookCellStatusBarItem("$(history) stale", vscode.NotebookCellStatusBarAlignment.Right);
          item.tooltip = "An input to this cell changed since it ran";
          item.command = { command: "notebook.cell.execute", title: "Run", arguments: [{ ranges: [{ start: cell.index, end: cell.index + 1 }], document: cell.notebook.uri }] };
          items.push(item);
        }
        return items;
      },
    }),
    vscode.workspace.onDidOpenNotebookDocument((notebook) => {
      if (notebook.notebookType === NOTEBOOK_TYPE) {
        controller.updateNotebookAffinity(notebook, vscode.NotebookControllerAffinity.Preferred);
      }
    }),
    vscode.workspace.onDidCloseNotebookDocument((notebook) => {
      const key = notebook.uri.toString();
      kernels.get(key)?.dispose();
      kernels.delete(key);
    }),
    vscode.workspace.onDidChangeNotebookDocument((event) => {
      const kernel = kernels.get(event.notebook.uri.toString());
      if (!kernel) return;
      if (event.contentChanges.length) kernel.structureChanged();
      for (const change of event.cellChanges) if (change.document) kernel.markStale(change.cell.index);
    }),
    vscode.window.onDidChangeActiveTextEditor(maybeOpenAsNotebook),
    vscode.commands.registerCommand("monty.openAsNotebook", (uri) => {
      const target = uri instanceof vscode.Uri ? uri : activeMontyUri();
      if (target) openAsNotebook(target, vscode.window.activeTextEditor?.viewColumn);
    }),
    vscode.commands.registerCommand("monty.openAsText", async () => {
      const notebook = vscode.window.activeNotebookEditor?.notebook;
      if (!notebook) return;
      keepAsText.add(notebook.uri.toString());
      await vscode.commands.executeCommand("vscode.openWith", notebook.uri, "default");
    }),
    vscode.commands.registerCommand("monty.restartKernel", () => {
      const notebook = vscode.window.activeNotebookEditor?.notebook;
      if (notebook) kernelFor(notebook, controller).restart();
    }),
    vscode.commands.registerCommand("monty.nameCell", nameCell),
    vscode.commands.registerCommand("monty.openNotebook", () => runMonty("notebook")),
    vscode.commands.registerCommand("monty.exportNotebook", () => runMonty("export")),
  );
  maybeOpenAsNotebook(vscode.window.activeTextEditor);
}

function deactivate() {
  for (const kernel of kernels.values()) kernel.dispose();
  kernels.clear();
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
