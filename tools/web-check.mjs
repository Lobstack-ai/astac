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
const example = (n) => readFileSync(at(`examples/${n}.astac`), "utf8")

const files = { "invoices/a.txt": "Figma\n$45.00", "invoices/b.txt": "Fly.io\n$240.00" }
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
console.log("The browser build works.")
