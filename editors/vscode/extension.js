const { workspace } = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

function activate() {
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
}

function deactivate() {
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
