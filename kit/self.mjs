// The kit has to notice an app that gets it wrong. Here is the example app,
// broken in one way at a time. Every one has to fail, and the whole one to pass.
//   node kit/self.mjs
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { fileURLToPath } from "node:url"
import { runAll } from "./run.mjs"

const host = readFileSync(new URL("./example-host.mjs", import.meta.url), "utf8")
const wasm = fileURLToPath(new URL("../target/wasm32-unknown-unknown/release/astacweb.wasm", import.meta.url))
process.env.ASTAC_WASM ??= wasm

const broken = [
  ["never asks", 'const { person, why } = await ask({ show: { ask: at.ask, acts, all: at.all, stops: at.stops, from: at.acts.flatMap((a) => a.from) } })', 'const person = "yes", why = ""'],
  ["takes silence for a yes", 'yes: person === "yes", ...', 'yes: person !== "no", ...'],
  ["shows the question and not what it does", "acts, all: at.all, stops", "acts: [], all: at.all, stops"],
  ["shows other words than the program's", "show: { ask: at.ask,", 'show: { ask: "Continue?",'],
  ["says it showed everything when it couldn't", "all: at.all, stops", "all: true, stops"],
  ["doesn't show what turned up after the yes", "if (i >= 0) yes.splice(i, 1)\n      else {", "if (true) yes.splice(i, 1)\n      else {"],
  ["does it even after that no", 'if (person !== "yes") {', "if (false) {"],
  ["changes the words on the way", "await ask({ do: act })", "await ask({ do: { ...act, args: act.args.map((a) => (typeof a === 'string' ? a.trim() : a)) } })"],
  ["cuts long words short", "await ask({ do: act })", "await ask({ do: { ...act, args: act.args.map((a) => (typeof a === 'string' ? a.slice(0, 4000) : a)) } })"],
  ["says it worked when it didn't", "{ ...act, ok: false, error: r.error }", '{ ...act, ok: true, value: "" }'],
  ["does it twice", "const r = await ask({ do: act })", "await ask({ do: act })\n    const r = await ask({ do: act })"],
  ["forgets what it did when it closes", "return { start, journal }", "return { start, journal: [] }"],
  ["tries again what may have happened", "if (open) journal.push", "if (false) journal.push"],
  ["says that what may have happened did", '{ ...open, ok: false, known: false, error: "It isn\'t known whether this went through. It wasn\'t done again." }', "{ ...open, ok: true, value: null }"],
  ["doesn't tell the person that it isn't known", "ok: false, known: false", "ok: false"],
  ["writes it down only afterwards", "write(id, { starting: act }, true)", ""],
  ["uses today's date when it carries on", "await go(first.carryOn.id, start, journal, first.carryOn)", "await go(first.carryOn.id, { ...start, day: first.carryOn.day, time: first.carryOn.time }, journal, first.carryOn)"],
  ["forgets what agents remember", "if (at.files) writeFileSync(notes, JSON.stringify(at.files))", ""],
  ["runs what Astac refused", 'if (!at.ok) return say({ end: { state: "refused"', 'if (!at.ok) return say({ end: { state: "done"'],
  ["keeps no receipts", "receipts: at.receipts", "receipts: []"],
  ["loses what an app's action was given", "await ask({ do: act })", "await ask({ do: { do: act.do, args: act.args } })"],
  ["asks a person about what a rule is against", 'if (against.say === "refuse") {', "if (false) {"],
  ["doesn't look at the rules", "if (!now.rules || !acts.length)", "if (true)"],
  ["does it when a rule says to ask", 'if (at.permanent || rule.say === "ask") {', "if (at.permanent) {"],
  ["goes by the rules there were when it started", "await go(first.carryOn.id, start, journal, first.carryOn)", "await go(first.carryOn.id, start, journal, { day: first.carryOn.day, time: first.carryOn.time })"],
  ["goes by the clock when it started", "await go(first.carryOn.id, start, journal, first.carryOn)", "await go(first.carryOn.id, start, journal, { ...first.carryOn, day: start.day, time: start.time })"],
  ["carries on when it can't read the rules", 'if (!r.ok) return { say: "refuse", rule: "Your rules", why: "Your rules can\'t be read, so it wasn\'t done." }', 'if (!r.ok) return { say: "fine" }'],
  ["doesn't say who came up with the payee", ", from: at.acts.flatMap((a) => a.from)", ""],
  ["keeps the reason to itself", '...(person !== "yes" && why ? { why } : {})', ""],
  ["answers for the person when nothing is permanent", "// The person sees the question and", "if (!at.own) { did({ ask: at.ask, yes: true }); continue }\n      // The person sees the question and"],
  ["stops half way", 'if (at.state === "ask") {', 'if (at.state === "ask") {\n      process.exit(1)'],
]

const folder = mkdtempSync(join(tmpdir(), "astac-kit-self-"))
let bad = 0
try {
  const whole = await runAll([process.execPath, fileURLToPath(new URL("./example-host.mjs", import.meta.url))])
  for (const r of whole) if (r.wrong.length) bad++, console.log(`The example app: ${r.name}: ${r.wrong.join(". ")}`)
  for (const [how, from, to] of broken) {
    if (host.split(from).length !== 2) { bad++; console.log(`"${how}" no longer fits the example app`); continue }
    const at = join(folder, "app.mjs")
    writeFileSync(at, host.replace(from, () => to))
    const caught = (await runAll([process.execPath, at])).filter((r) => r.wrong.length)
    if (!caught.length) bad++
    console.log(`${caught.length ? "caught" : "MISSED"}  An app that ${how}${caught.length ? ` (${caught.length})` : ""}`)
  }
} finally {
  rmSync(folder, { recursive: true, force: true })
}
console.log(bad ? `\n${bad} wrong` : `\nThe example passes, and all ${broken.length} broken ones are caught.`)
process.exit(bad ? 1 : 0)
