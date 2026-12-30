// Checks the build that runs programs for real, with an outside made up here.
//   cargo build --release --target wasm32-unknown-unknown --lib --features host && node tools/host-check.mjs
import { readFileSync } from "node:fs"
import assert from "node:assert/strict"

const module = new WebAssembly.Module(readFileSync(new URL("../target/wasm32-unknown-unknown/release/astacweb.wasm", import.meta.url)))
function live(input, answer) {
  let x
  const put = (s) => {
    const b = new TextEncoder().encode(s), p = x.lob_alloc(b.length)
    new Uint8Array(x.memory.buffer, p, b.length).set(b)
    return [p, b.length]
  }
  const get = (p, n) => JSON.parse(new TextDecoder().decode(new Uint8Array(x.memory.buffer, p, n)))
  const outside = (p, n) => {
    const [q, m] = put(JSON.stringify(answer(get(p, n))))
    return (BigInt(q) << 32n) | BigInt(m)
  }
  x = new WebAssembly.Instance(module, { astac: { outside } }).exports
  const [p, n] = put(`live\x01${JSON.stringify({ day: "2026-12-26", time: "09:00", give: {}, journal: [], files: [], ...input })}`)
  const end = get(x.lob_call(p, n), x.lob_out_len())
  return { end, mb: x.memory.buffer.byteLength / 1e6 }
}

// Five thousand things, and it costs the same at the end as at the start.
const many = `agent A {
  uses web
  sites "a.com"
  fn main() -> Int {
    var n = 0
    for i in 0..5000 { n += web.read("https://a.com/{i}").len() }
    n
  }
}`
let from = performance.now(), seen = 0
let r = live({ source: many }, (w) => (seen++, { ...w.want, ok: true, value: "x".repeat(4000) }))
const ms = Math.round(performance.now() - from)
assert.equal(r.end.gave, "20000000")
assert.equal(seen, 5000)
assert.ok(ms < 10_000, `${ms} ms`)
assert.ok(r.mb < 200, `${r.mb} MB`)

// Stopped part-way and started over from what was kept: nothing is asked for twice, and it ends the same.
const pays = `agent P {
  uses pay, memory, notify
  limit spend $100 per run
  fn main() -> Text {
    memory.save("n", (memory.read("n") else "") + "x")
    var said = ""
    for who in ["Figma", "Fly.io", "Linear"] {
      ask "Pay {who}?" { pay.send!(who, $10, "x")
        said += "paid {who} " } else { said += "left {who} " }
    }
    notify.tell(said)
    memory.read("n")
  }
}`
const reply = (w) => (w.state === "ask" ? { ask: w.ask, yes: !w.ask.includes("Fly") } : { ...w.want, ok: true, value: null })
const all = []
const whole = live({ source: pays }, (w) => { const a = reply(w); all.push(a); return a })
assert.equal(all.length, 6)
assert.equal(whole.end.gave, "x")
for (let k = 0; k <= all.length; k++) {
  const rest = []
  const again = live({ source: pays, journal: all.slice(0, k) }, (w) => { const a = reply(w); rest.push(a); return a })
  assert.deepEqual([...all.slice(0, k), ...rest], all, `from ${k}`)
  assert.equal(again.end.gave, "x")
}

// What the outside is told: only what's new, and the files only when they changed.
const told = []
live({ source: pays }, (w) => { told.push(w); return reply(w) })
assert.ok(told[0].files.some(([p]) => p.includes("notes")))
assert.equal(told[1].files, undefined)
assert.equal(told.flatMap((w) => w.receipts).length, new Set(told.flatMap((w) => w.receipts.map((x, i) => `${told.indexOf(w)}-${i}`))).size)

// A payment allowed ahead that depends on something read first must be decided the same way each time.
const ahead = `agent Q {
  uses pay, files
  limit spend $100 per run
  fn main() { ask "Pay?" { pay.send!(files.read("who.txt"), $5, "x") } }
}`
const files = [[".astac/allowed.txt", "Q\tFigma\t500\t10000\n"]]
const j = []
live({ source: ahead, files }, (w) => { const a = w.state === "ask" ? { ask: w.ask, yes: true } : { ...w.want, ok: true, value: w.want.do === "files.read" ? "Figma" : null }; j.push(a); return a })
const e = live({ source: ahead, files, journal: j }, () => assert.fail("asked again"))
assert.equal(e.end.state, "done", JSON.stringify(e.end))

// A connected app, started by a row: the outside is told which action, by the app's own names, and whether it's permanent.
const bugs = `app linear {
  fn search(query: Text, limit: Int) -> Data
  fn create!(title: Text, labels: List[Text], more: Map[Text, Int])
}
agent B {
  uses linear
  runs "when a row is added to Bugs"
  fn main(row: Data) {
    let n = linear.search(row.text("Title"), 5).list("issues").len()
    var more = Map[Text, Int]
    more.set("seen", n)
    ask "File it?" { linear.create!(row.text("Title"), ["bug"], more) }
  }
}`
const saw = []
const b = live({ source: bugs, give: { row: '{"Title":"It \\"broke\\""}' } }, (w) => {
  saw.push(w)
  if (w.state === "ask") return { ask: w.ask, yes: true }
  return { ...w.want, ok: true, value: w.want.do === "linear.search" ? { issues: [1, 2] } : null }
})
assert.equal(b.end.state, "done", JSON.stringify(b.end))
assert.deepEqual(saw.map((w) => w.permanent), [false, undefined, true])
assert.deepEqual(saw[0].want.with, { query: 'It "broke"', limit: 5 })
assert.deepEqual(saw[2].want.with, { title: 'It "broke"', labels: ["bug"], more: { seen: 2 } })
assert.deepEqual(saw[1].allows, ["create in Linear"])
assert.ok(saw[1].all && saw[1].acts.length === 1)

console.log(`The build that runs for real works. 5,000 actions: ${ms} ms, ${Math.round(r.mb)} MB.`)

// Trying a new version on kept runs, with the one question the record can't answer asked for real.
{
  const old = `agent R {\n  uses mail, model\n  fn main() { ask "Send?" { mail.send!("a@b.co", "Hi", model.answer("Say hi", "")) } }\n}`
  const entries = []
  live({ source: old }, (w) => { const a = w.state === "ask" ? { ask: w.ask, yes: true } : { ...w.want, ok: true, value: w.want.do === "model.answer" ? "Hello" : null }; entries.push(a); return a })
  const run = { source: old, day: "2026-12-26", time: "09:00", give: {}, files: [], journal: entries }
  let x, asked = []
  const put = (s) => { const b = new TextEncoder().encode(s), p = x.lob_alloc(b.length); new Uint8Array(x.memory.buffer, p, b.length).set(b); return [p, b.length] }
  const get = (p, n) => JSON.parse(new TextDecoder().decode(new Uint8Array(x.memory.buffer, p, n)))
  x = new WebAssembly.Instance(module, { astac: { outside: (p, n) => { asked.push(get(p, n)); const [q, m] = put(JSON.stringify("Hello")); return (BigInt(q) << 32n) | BigInt(m) } } }).exports
  const go = (source, ask) => { const [p, n] = put(`rehearse\x01${JSON.stringify({ source, runs: [run], ask })}`); return get(x.lob_call(p, n), x.lob_out_len()) }
  assert.equal(go(old, false).same, 1)
  assert.equal(go(old.replace("Say hi", "Greet them"), false).unknown, 1)
  const r = go(old.replace("Say hi", "Greet them"), true)
  assert.equal(r.same, 1, JSON.stringify(r))
  assert.deepEqual(asked.map((a) => [a.state, a.question]), [["model", "Greet them"]])
}

// A helper is asked by name, once each, and never one that isn't on the line.
const help = `agent H {\n  uses helper, files\n  helpers "Codex"\n  fn main() -> Text {\n    let who = files.read("who.txt") else "Codex"\n    helper.ask(who, "Fix it") else "nobody"\n  }\n}`
const askedOf = (who, back) => { const wants = []; const { end } = live({ source: help }, (w) => { wants.push(w.want.do); return w.want.do === "files.read" ? { ...w.want, ok: true, value: who } : { ...w.want, ...back } }); return [wants.filter((x) => x === "helper.ask").length, end] }
assert.deepEqual((([n, e]) => [n, e.gave])(askedOf("codex", { ok: true, value: "Fixed" })), [1, "Fixed"])
assert.equal(askedOf("Codex", { ok: false, error: "Codex is busy." })[1].gave, "nobody")
const [n, end] = askedOf("Payroll", { ok: true, value: "x" })
assert.ok(n === 0 && /isn't one of this agent's helpers/.test(end.stopped?.msg ?? end.problem?.msg ?? JSON.stringify(end)), JSON.stringify(end))
console.log("Helpers are asked by name.")
