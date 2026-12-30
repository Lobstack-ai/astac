// Checks the browser build the way LobstackOS uses it.
//   cargo build --release --target wasm32-unknown-unknown --lib && node tools/web-check.mjs
import { readFileSync } from "node:fs"
import assert from "node:assert/strict"

const at = (p) => new URL(`../${p}`, import.meta.url)
const { instance } = await WebAssembly.instantiate(readFileSync(at("target/wasm32-unknown-unknown/release/astacweb.wasm")))
const { memory, lob_alloc, lob_free, lob_call, lob_out_len } = instance.exports
function astac(mode, src, answers = "", agent = "", files = {}) {
  const input = new TextEncoder().encode([mode, src, answers, "2026-12-26", "09:41", agent, ...Object.entries(files).map(([k, v]) => `${k}\x02${v}`)].join("\x01"))
  const p = lob_alloc(input.length)
  new Uint8Array(memory.buffer, p, input.length).set(input)
  const out = lob_call(p, input.length)
  const text = new TextDecoder().decode(new Uint8Array(memory.buffer, out, lob_out_len()))
  lob_free(p, input.length)
  return JSON.parse(text)
}
function call(mode, obj) {
  const input = new TextEncoder().encode(`${mode}\x01${JSON.stringify(obj)}`)
  const p = lob_alloc(input.length)
  new Uint8Array(memory.buffer, p, input.length).set(input)
  const out = lob_call(p, input.length)
  const text = new TextDecoder().decode(new Uint8Array(memory.buffer, out, lob_out_len()))
  lob_free(p, input.length)
  return JSON.parse(text)
}
const example = (n) => readFileSync(at(`examples/${n}.astc`), "utf8")

const files = { "invoices/a.txt": "Figma\n$45.00", "invoices/b.txt": "Fly.io\n$240.00" }
const source0 = `agent R {\n  uses notify\n  fn main(who: Text) { notify.tell(who) }\n}`
let r = astac("run", example("ledger"), "", "", files)
assert.equal(r.waiting, "Pay Figma $45.00?")
assert.equal(r.asker, "Ledger")
assert.deepEqual(r.allows, ["send money"])
r = astac("run", example("ledger"), "yn", "", files)
assert.equal(r.waiting, null)
assert.equal(r.stopped, null)
assert.ok(r.files.some(([p, t]) => p === "payments.txt" && t.includes("Figma") && !t.includes("Fly.io")))

r = astac("check", example("refused/no-ask"))
assert.equal(r.ok, false)
assert.equal(r.problems[0].line, 5)
assert.equal(astac("check", example("ledger")).agents[0].limit, "$500.00")
assert.deepEqual(astac("check", source0).agents[0].needs, ["who"])
assert.match(astac("explain", example("ledger")).text, /Asks first, every time: send money/)
assert.match(astac("guide", "").guide, /Astac in one page/)

for (const n of ["builder", "coach", "learner", "newsroom", "store-review", "triage", "chaser", "month-end", "price-watch", "release-notes"]) {
  const t = astac("test", example(`agents/${n}`))
  assert.ok(t.ok && t.tests.length > 0 && t.tests.every((x) => x.ok), `${n}: ${JSON.stringify(t)}`)
}
r = astac("run", example("agents/newsroom"), "", "", { "give:topic": "The Euro" })
assert.match(r.gave, /Neither website answered/)
assert.match(astac("run", example("agents/newsroom")).problems[0].msg, /needs topic/)

// The deepest things Astac allows have to fit in the browser's stack.
assert.match(astac("run", "fn f(n: Int) -> Int { f(n + 1) }\nfn main() { print(f(1)) }").stopped.msg, /calls itself too many times/)
const inside = `${"if true { ".repeat(24)}g(n + 1)${" } else { 0 }".repeat(24)}`
assert.match(astac("run", `fn g(n: Int) -> Int { ${inside} }\nfn main() { print(g(1)) }`).stopped.msg, /calls itself too many times/)
assert.match(astac("check", `fn main() { print(${"(".repeat(9999)}1) }`).problems[0].msg, /nested too deeply/)
assert.equal(astac("check", `fn main() { print(${"(".repeat(50)}1${"+1".repeat(390)}${")".repeat(50)}) }`).ok, true)

// One step at a time, with a real outside.
const source = `agent R {
  uses mail
  runs "every Friday at 16:00"
  fn main(who: Text) {
    for e in mail.inbox() {
      ask "Reply to {e.from}?" { mail.send!(e.from, "Hi {who}", e.body) }
    }
  }
}
test "t" { R.run("x") }`
const base = { source, day: "2026-12-26", time: "09:00", give: { who: "Ana" }, files: [] }
let journal = []
const next = () => call("step", { ...base, journal })
let n = next()
assert.deepEqual([n.state, n.want], ["do", { do: "mail.inbox", args: [] }])
journal.push({ ...n.want, ok: true, value: [{ from: "a@a.com", subject: "s", body: "odd \x01\x02 \u{1F600} \"text\"" }] })
n = next()
assert.equal(n.state, "ask")
assert.deepEqual(n.acts[0].act, { do: "mail.send", args: ["a@a.com", "Hi Ana", "odd \x01\x02 \u{1F600} \"text\""] })
assert.equal(n.all, true)
journal.push({ ask: n.ask, yes: true })
n = next()
assert.equal(n.permanent, true)
journal.push({ ...n.want, ok: true, value: null })
assert.equal(next().state, "done")
let i = call("install", { source, files: [], by: "Builder", why: "Because", day: "2026-12-26" })
assert.ok(i.new && /Install a new agent, R, built by Builder/.test(i.question))
assert.equal(i.agent.cron, "0 16 * * 5")
assert.equal(i.files.length, 0)
i = call("install", { source, files: [], by: "You", why: "x", day: "2026-12-26", install: true })
assert.ok(i.files.some(([p]) => p === ".astac/agents/R/v1.astc"))
assert.equal(call("install", { source: source.replace("ask \"Reply to {e.from}?\" { mail", "if true { mail"), files: [] }).ok, false)
// Packages: found among what LobstackOS keeps, carried inside the agent, and run from there with nothing else around.
const dates = 'package "dates@1.0.0"\n// Dates.\n\n// The day after.\nfn next(day: Text) -> Text { "{day}+1" }\n'
const shelf = [[".astac/packages/dates@1.0.0.astc", dates]]
const uses = 'import "dates@1.0.0"\nagent P {\n  uses clock\n  fn main() { print(next(clock.today())) }\n}\ntest "t" { P.run()\n expect trial.printed("2026-01-05+1") }\n'
assert.match(call("install", { source: uses, files: [] }).problems[0].msg, /isn't here/)
i = call("install", { source: uses, files: shelf, by: "Smith", why: "x", day: "2026-12-26" })
assert.match(i.question, /built with dates 1\.0\.0, which can't touch anything itself/)
assert.deepEqual(i.agent.packages, [{ name: "dates@1.0.0", uses: [], asksFirst: [] }])
n = call("step", { source: i.source, day: "2026-12-26", time: "09:00", give: {}, files: [], journal: [{ do: "clock.today", args: [], ok: true, value: "2026-12-26" }] })
assert.deepEqual([n.state, n.out], ["done", ["2026-12-26+1"]], JSON.stringify(n))
assert.equal(call("install", { source: i.source.replace("+1", "+2"), files: shelf }).ok, false)
assert.equal(astac("check", uses, "", "", { "packages/dates@1.0.0.astc": dates }).ok, true, "beside the file")
assert.equal(astac("check", uses, "", "", { ".astac/packages/dates@1.0.0.astc": dates }).ok, true)
console.log("The browser build works.")

// What the Store says about something, read from its code.
const agentOf = (uses, body, tests) => `agent P {\n  uses ${uses}\n  fn main() {\n${body}\n  }\n}\n${tests}`
const one = agentOf("clock, notify", "notify.tell(clock.today())", 'test "says it" { P.run() }\n')
const two = agentOf("clock, notify, mail", 'notify.tell(clock.today())\n ask "Send to a@b.co?" { mail.send!("a@b.co", "Hi", "x") }', 'test "says more" { trial.no()\n P.run() }\n')
let l = call("listing", { source: one, files: [] })
assert.deepEqual([l.ok, l.kind, l.id, l.tests, l.more, l.held], [true, "agent", "P", 1, [], null], JSON.stringify(l))
l = call("listing", { source: two, files: [], old: one })
assert.ok(l.ok && l.more.some((m) => /send email/i.test(m)), JSON.stringify(l))
assert.deepEqual(l.held.tests, ["says it"])
assert.equal(call("listing", { source: one.replace("agent P", "agent Q").replace("P.run", "Q.run"), files: [], old: one }).ok, false, "another agent isn't a new version")
const pack = 'package "rowan/post@1.0.0"\n// Post.\n\n// Sends it.\nfn post!(to: Text) uses mail { mail.send!(to, "Hi", "x") }\n'
l = call("listing", { source: pack, files: [] })
assert.deepEqual([l.kind, l.id, l.uses, l.asksFirst, l.source], ["package", "rowan/post@1.0.0", ["mail"], ["send email"], pack.trimEnd()], JSON.stringify(l))
l = call("listing", { source: pack.replace("1.0.0", "1.1.0").replace("uses mail {", 'uses mail, files { files.save("a", "b")\n '), files: [], old: pack })
assert.deepEqual(l.more, ["read files and save new ones"], JSON.stringify(l))
assert.equal(call("listing", { source: 'import "rowan/post@1.0.0" uses mail\n' + one, files: [] }).ok, false)
assert.equal(call("listing", { source: 'import "rowan/post@1.0.0" uses mail\n' + one, files: [[".astac/packages/rowan/post@1.0.0.astc", pack]] }).agent.packages[0].name, "rowan/post@1.0.0")
console.log("What the Store says is right.")
l = call("listing", { source: 'package "rowan/post@1.0.0"\nfn a( {\n', files: [], old: pack })
assert.ok(!l.ok && l.problems[0].line === 2, JSON.stringify(l))
