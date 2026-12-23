const { fileURLToPath } = require("node:url");
const { Worker } = require("node:worker_threads");

const texts = new Map();
const asked = new Map();
let heard = Buffer.alloc(0);
let worker;

function work() {
  const { existsSync, statSync } = require("node:fs");
  const { dirname, join } = require("node:path");
  const { parentPort, workerData } = require("node:worker_threads");
  const prettier = require(workerData);
  const read = new Map();

  function ignoreFile(folder) {
    const file = join(folder, ".prettierignore");
    const above = dirname(folder);
    return existsSync(file) || above === folder ? file : ignoreFile(above);
  }

  async function format({ id, file, text }) {
    await prettier.clearConfigCache();
    const config = await prettier.resolveConfigFile(file);
    if (config) {
      const changed = statSync(config).mtimeMs;
      if ((read.get(config) ?? changed) !== changed) return { stale: true };
      read.set(config, changed);
    }
    const options = await prettier.resolveConfig(file, { editorconfig: true });
    const { ignored } = await prettier.getFileInfo(file, { ignorePath: ignoreFile(dirname(file)) });
    if (ignored) return { id, result: [] };
    const newText = await prettier.format(text, { ...options, filepath: file, endOfLine: "lf" });
    const lines = text.split("\n");
    const end = { line: lines.length - 1, character: lines.at(-1).length };
    return { id, result: [{ range: { start: { line: 0, character: 0 }, end }, newText }] };
  }

  parentPort.on("message", async (request) => {
    const answer = await format(request).catch((error) => ({
      id: request.id,
      error: { code: -32803, message: String(error.message ?? error).split("\n")[0] },
    }));
    parentPort.postMessage(answer);
  });
}

function start() {
  const started = new Worker(`(${work})()`, { eval: true, stdout: true, workerData: process.argv[1] });
  started.on("message", (answer) => {
    if (started !== worker) return;
    if (answer.stale) {
      started.terminate();
      start();
      asked.forEach((request) => worker.postMessage(request));
    } else {
      asked.delete(answer.id);
      say(answer);
    }
  });
  worker = started;
}

function say(message) {
  const body = JSON.stringify({ jsonrpc: "2.0", ...message });
  process.stdout.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
}

function hear({ id, method, params }) {
  const uri = params?.textDocument?.uri;
  switch (method) {
    case "initialize":
      return say({ id, result: { capabilities: { textDocumentSync: 1, documentFormattingProvider: true } } });
    case "textDocument/didOpen":
      return texts.set(uri, params.textDocument.text);
    case "textDocument/didChange":
      return texts.set(uri, params.contentChanges[0].text);
    case "textDocument/didClose":
      return texts.delete(uri);
    case "textDocument/formatting":
      asked.set(id, { id, file: fileURLToPath(uri), text: texts.get(uri) });
      return worker.postMessage(asked.get(id));
    case "shutdown":
      return say({ id, result: null });
    case "exit":
      process.exit();
  }
}

process.stdin.on("end", () => process.exit());
process.stdin.on("data", (piece) => {
  heard = Buffer.concat([heard, piece]);
  for (;;) {
    const head = heard.indexOf("\r\n\r\n");
    const end = head + 4 + Number(/\d+/.exec(heard.subarray(0, head)));
    if (head < 0 || heard.length < end) return;
    const message = JSON.parse(heard.subarray(head + 4, end));
    heard = heard.subarray(end);
    hear(message);
  }
});
start();
