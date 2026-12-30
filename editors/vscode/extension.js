// Astac in VS Code. Everything is worked out by Astac itself, built into this
// extension: nothing to install, nothing sent anywhere, and no program is run.
const vscode = require("vscode")

const LANGUAGE = { language: "astac" }
const enc = new TextEncoder(), dec = new TextDecoder()

let astac = null
async function load(context) {
  const bytes = await vscode.workspace.fs.readFile(vscode.Uri.joinPath(context.extensionUri, "astac.wasm"))
  const make = async () => (await WebAssembly.instantiate(bytes, {})).instance.exports
  let x = await make()
  astac = (...parts) => {
    const text = enc.encode(parts.join("\x01"))
    const p = x.lob_alloc(text.length)
    new Uint8Array(x.memory.buffer, p, text.length).set(text)
    const at = x.lob_call(p, text.length)
    const said = JSON.parse(dec.decode(new Uint8Array(x.memory.buffer, at, x.lob_out_len())))
    x.lob_free(p, text.length)
    return said
  }
}

// Astac counts bytes, and an editor counts letters.
const bytesTo = (doc, pos) => enc.encode(doc.getText(new vscode.Range(new vscode.Position(0, 0), pos))).length
const letter = (text, bytes) => dec.decode(enc.encode(text).subarray(0, bytes)).length
const ask = (doc, pos, what) => astac("editor", JSON.stringify({ ask: what, source: doc.getText(), at: bytesTo(doc, pos) }))
const rangeOf = (doc, from, to) => new vscode.Range(doc.positionAt(letter(doc.getText(), from)), doc.positionAt(letter(doc.getText(), to)))

/** The files it imports, and the ones those do, from beside it. Packages can also be where Astac keeps them. */
async function beside(doc) {
  const files = new Map()
  const folder = vscode.Uri.joinPath(doc.uri, "..")
  const read = async (path) => {
    for (const p of path.startsWith("packages/") ? [path, `.astac/${path}`] : [path]) {
      try { return dec.decode(await vscode.workspace.fs.readFile(vscode.Uri.joinPath(folder, p))) } catch { /* the next place, or Astac says it's missing */ }
    }
    return null
  }
  const todo = [doc.getText()]
  while (todo.length && files.size < 50) {
    for (const [, name] of todo.pop().matchAll(/^\s*import\s+"([^"]+)"/gm)) {
      const path = /@\d/.test(name) ? `packages/${name}.astc` : name
      if (files.has(path) || name.startsWith("astac/") || path.split("/").includes("..") || path.startsWith("/")) continue
      const text = await read(path)
      if (text === null) continue
      files.set(path, text)
      todo.push(text)
    }
  }
  return [...files].map(([p, t]) => `${p}\x02${t}`)
}

const name = (doc) => doc.uri.path.split("/").pop()

async function check(doc, found) {
  if (doc.languageId !== "astac") return
  const version = doc.version
  const rules = name(doc) === "rules.astc"
  const said = rules ? astac("rules", JSON.stringify({ source: doc.getText() })) : astac("check", doc.getText(), "", "", "", "", ...(await beside(doc)))
  if (doc.isClosed || doc.version !== version) return
  found.set(doc.uri, (said.problems ?? []).map((p) => {
    const mine = p.line > 0 && (p.file === "program.astc" || p.file === "rules.astc")
    const line = mine ? Math.min(p.line - 1, doc.lineCount - 1) : 0
    // Counted in whole letters, and some take two places in an editor.
    const text = [...doc.lineAt(line).text]
    const col = (n) => text.slice(0, n - 1).join("").length
    const range = mine ? new vscode.Range(line, col(p.col), line, Math.max(col(p.end), col(p.col) + 1)) : new vscode.Range(0, 0, 0, 0)
    const d = new vscode.Diagnostic(range, `${mine || !p.line ? "" : `In ${p.file}, line ${p.line}: `}${p.msg}${p.help ? `\n${p.help}` : ""}`, vscode.DiagnosticSeverity.Error)
    d.source = "Astac"
    return d
  }))
}

async function explain() {
  const doc = vscode.window.activeTextEditor?.document
  if (doc?.languageId !== "astac") return
  const said = astac("explain", doc.getText(), "", "", "", "", ...(await beside(doc)))
  const text = said.ok ? said.text || "There is no agent in this file." : "It has problems. Fix those first, and then Astac can say what it can do."
  const page = await vscode.workspace.openTextDocument({ content: text, language: "plaintext" })
  await vscode.window.showTextDocument(page, { viewColumn: vscode.ViewColumn.Beside, preview: true })
}

const KIND = { fn: "Function", agent: "Class", type: "Struct", enum: "Enum", capability: "Module", app: "Module", word: "Keyword" }

async function activate(context) {
  await load(context)
  const found = vscode.languages.createDiagnosticCollection("astac")
  const waiting = new Map()
  const soon = (doc) => {
    if (doc.languageId !== "astac") return
    const key = doc.uri.toString()
    clearTimeout(waiting.get(key))
    waiting.set(key, setTimeout(() => (waiting.delete(key), void check(doc, found)), 150))
  }
  context.subscriptions.push(
    found,
    vscode.workspace.onDidOpenTextDocument(soon),
    vscode.workspace.onDidChangeTextDocument((e) => soon(e.document)),
    // One it imports may have changed.
    vscode.workspace.onDidSaveTextDocument(() => vscode.workspace.textDocuments.forEach(soon)),
    vscode.workspace.onDidCloseTextDocument((d) => found.delete(d.uri)),
    vscode.commands.registerCommand("astac.explain", explain),
    vscode.languages.registerDocumentFormattingEditProvider(LANGUAGE, {
      provideDocumentFormattingEdits(doc) {
        const said = astac("format", doc.getText())
        return said.ok && said.source !== doc.getText() ? [vscode.TextEdit.replace(new vscode.Range(new vscode.Position(0, 0), doc.lineAt(doc.lineCount - 1).range.end), said.source)] : []
      },
    }),
    vscode.languages.registerHoverProvider(LANGUAGE, {
      provideHover(doc, pos) {
        const said = ask(doc, pos, "hover")
        return said.text ? new vscode.Hover(new vscode.MarkdownString(said.text), rangeOf(doc, said.from, said.to)) : null
      },
    }),
    vscode.languages.registerDefinitionProvider(LANGUAGE, {
      provideDefinition(doc, pos) {
        const said = ask(doc, pos, "where")
        return said.from == null ? null : new vscode.Location(doc.uri, rangeOf(doc, said.from, said.to))
      },
    }),
    vscode.languages.registerCompletionItemProvider(LANGUAGE, {
      provideCompletionItems(doc, pos) {
        return (ask(doc, pos, "next").next ?? []).map((k) => {
          const item = new vscode.CompletionItem(k.name, vscode.CompletionItemKind[KIND[k.kind] ?? "Text"])
          item.detail = k.line ?? ""
          item.documentation = new vscode.MarkdownString(k.about)
          return item
        })
      },
    }, "."),
  )
  vscode.workspace.textDocuments.forEach(soon)
}

module.exports = { activate, deactivate() {} }
