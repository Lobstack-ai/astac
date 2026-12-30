// Puts the VS Code extension together and tries it, with an editor made up here.
//   cargo build --release --target wasm32-unknown-unknown --lib && node tools/vscode.mjs
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import assert from "node:assert/strict"
import Module, { createRequire } from "node:module"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { fileURLToPath } from "node:url"

const at = fileURLToPath(new URL("../editors/vscode/", import.meta.url))
copyFileSync(new URL("../target/wasm32-unknown-unknown/release/astacweb.wasm", import.meta.url), `${at}astac.wasm`)
copyFileSync(new URL("../LICENSE", import.meta.url), `${at}LICENSE`)

const main = JSON.parse(readFileSync(`${at}package.json`, "utf8"))
JSON.parse(readFileSync(`${at}syntaxes/astac.tmLanguage.json`, "utf8"))
JSON.parse(readFileSync(`${at}language-configuration.json`, "utf8"))

class Position { constructor(line, character) { Object.assign(this, { line, character }) } }
class Range { constructor(a, b, c, d) { this.start = a instanceof Position ? a : new Position(a, b); this.end = a instanceof Position ? b : new Position(c, d) } }
const folder = mkdtempSync(join(tmpdir(), "astac-code-"))
const uri = (path) => ({ path, toString: () => `file://${path}` })
class Doc {
  constructor(name, text) { Object.assign(this, { uri: uri(join(folder, name)), text, languageId: "astac", version: 1, isClosed: false }) }
  get lines() { return this.text.split("\n") }
  get lineCount() { return this.lines.length }
  lineAt(n) { return { text: this.lines[n], range: new Range(n, 0, n, this.lines[n].length) } }
  offsetAt(p) { return this.lines.slice(0, p.line).reduce((n, l) => n + l.length + 1, 0) + p.character }
  positionAt(o) { const l = this.text.slice(0, o).split("\n"); return new Position(l.length - 1, l.at(-1).length) }
  getText(r) { return r ? this.text.slice(this.offsetAt(r.start), this.offsetAt(r.end)) : this.text }
}
const on = {}, does = {}, seen = new Map(), docs = []
const hook = (k) => (f) => ((on[k] = f), { dispose() {} })
const vscode = {
  Position, Range,
  Uri: { joinPath: (u, ...p) => uri(join(u.path, ...p)) },
  Diagnostic: class { constructor(range, message, severity) { Object.assign(this, { range, message, severity }) } },
  Hover: class { constructor(text, range) { Object.assign(this, { text, range }) } },
  MarkdownString: class { constructor(value) { this.value = value } },
  Location: class { constructor(u, range) { Object.assign(this, { uri: u, range }) } },
  CompletionItem: class { constructor(label, kind) { Object.assign(this, { label, kind }) } },
  TextEdit: { replace: (range, text) => ({ range, text }) },
  DiagnosticSeverity: { Error: 0 }, ViewColumn: { Beside: 2 },
  CompletionItemKind: { Function: 1, Class: 2, Struct: 3, Enum: 4, Module: 5, Keyword: 6, Text: 7 },
  workspace: {
    textDocuments: docs, fs: { readFile: async (u) => readFileSync(u.path) },
    onDidOpenTextDocument: hook("open"), onDidChangeTextDocument: hook("change"), onDidSaveTextDocument: hook("save"), onDidCloseTextDocument: hook("close"),
    openTextDocument: async (d) => ((does.page = d), d),
  },
  window: { activeTextEditor: null, showTextDocument: async () => {} },
  commands: { registerCommand: (n, f) => ((does[n] = f), {}) },
  languages: {
    createDiagnosticCollection: () => ({ set: (u, d) => seen.set(u.path, d), delete: (u) => seen.delete(u.path) }),
    registerDocumentFormattingEditProvider: (_, p) => ((does.format = p), {}), registerHoverProvider: (_, p) => ((does.hover = p), {}),
    registerDefinitionProvider: (_, p) => ((does.where = p), {}), registerCompletionItemProvider: (_, p) => ((does.next = p), {}),
  },
}
const load = Module._load
Module._load = (name, ...rest) => (name === "vscode" ? vscode : load(name, ...rest))
const wait = () => new Promise((r) => setTimeout(r, 400))
try {
  await createRequire(import.meta.url)(`${at}extension.js`).activate({ extensionUri: uri(at), subscriptions: [] })
  const show = async (name, text) => { const d = new Doc(name, text); docs.splice(0, 9, d); on.open(d); await wait(); return [d, seen.get(d.uri.path)] }

  let [d, wrong] = await show("a.astc", 'agent A {\n  uses mail\n  fn main() {\n    let a = "🦞" mail.send!("a@b.co", "Hi", "x")\n  }\n}\n')
  assert.equal(wrong.length, 1, JSON.stringify(wrong))
  ;[d, wrong] = await show("a.astc", 'agent A {\n  uses mail\n  fn main() {\n    print("🦞é" + nobody)\n  }\n}\n')
  assert.equal(d.getText(wrong[0].range), "nobody")

  writeFileSync(join(folder, "tax.astc"), "// Adds it.\nfn tax(m: Money) -> Money { m }\n")
  ;[d, wrong] = await show("b.astc", 'import "tax.astc"\nagent B {\n uses mail\n  fn main() {\n    print("{tax($5)}")\n    ask "🦞?" { mail.send!("a@b.co", "Hi", "x") }\n  }\n}\n')
  assert.deepEqual(wrong, [])
  const at2 = (s) => d.positionAt(d.text.indexOf(s) + s.length)
  assert.match(does.hover.provideHover(d, at2("mail.se")).text.value, /can't be undone/)
  assert.equal(d.getText(does.hover.provideHover(d, at2("mail.se")).range), "send")
  assert.deepEqual(does.next.provideCompletionItems(d, at2("mail.")).map((k) => k.label), ["inbox", "send!"])
  assert.equal(does.format.provideDocumentFormattingEdits(d)[0].text.split("\n")[2], "  uses mail")
  vscode.window.activeTextEditor = { document: d }
  await does["astac.explain"]()
  assert.match(does.page.content, /send email|Send email/i)

  ;[d, wrong] = await show("rules.astc", 'rule "No mail" {\n  on mail.send(to)\n  allow always\n}\n')
  assert.equal(wrong.length, 1)
  ;[d, wrong] = await show("c.astc", 'fn a() -> Int { 1 }\nfn b() -> Int { a() }\n')
  assert.equal(does.where.provideDefinition(d, at2("{ a")).range.start.line, 0)
} finally {
  rmSync(folder, { recursive: true, force: true })
}
console.log(`The VS Code extension works: ${main.version}.`)
