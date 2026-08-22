const path = require("node:path");
const { commands, window, workspace } = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

function shellQuote(value) {
  return `'${value.replaceAll("'", `'\"'\"'`)}'`;
}

async function runMonty(subcommand) {
  const editor = window.activeTextEditor;
  if (!editor || editor.document.languageId !== "monty") {
    window.showErrorMessage("Open a Monty file first.");
    return;
  }
  if (editor.document.isDirty && !(await editor.document.save())) {
    window.showErrorMessage("Save the Monty file before opening the notebook.");
    return;
  }
  const executable = workspace.getConfiguration("monty").get("command");
  const folder = workspace.getWorkspaceFolder(editor.document.uri);
  const terminal = window.createTerminal({
    name: `Monty ${subcommand}`,
    cwd: folder?.uri.fsPath || path.dirname(editor.document.uri.fsPath),
  });
  terminal.show();
  terminal.sendText(
    `${shellQuote(executable)} ${subcommand} ${shellQuote(editor.document.uri.fsPath)}`,
  );
}

function activate(context) {
  const cfg = workspace.getConfiguration("monty");
  const serverOptions = {
    command: cfg.get("server.command"),
    args: cfg.get("server.args"),
  };
  const clientOptions = {
    documentSelector: [{ scheme: "file", language: "monty" }],
  };
  client = new LanguageClient("monty", "monty language server", serverOptions, clientOptions);
  client.start();
  context.subscriptions.push(
    commands.registerCommand("monty.openNotebook", () => runMonty("notebook")),
    commands.registerCommand("monty.exportNotebook", () => runMonty("export")),
  );
}

function deactivate() {
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
