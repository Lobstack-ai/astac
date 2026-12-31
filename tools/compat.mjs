// The promise in PROMISE.md, checked: every program kept in compat/ still
// passes, still means the same, and is still refused if it was.
//   cargo build --release --target wasm32-unknown-unknown --lib && node tools/compat.mjs
//   node tools/compat.mjs --keep   adds what isn't there yet. It never changes what is.
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs"
import assert from "node:assert/strict"
import { basename, join } from "node:path"
import { fileURLToPath } from "node:url"

const root = fileURLToPath(new URL("..", import.meta.url))
const at = join(root, "compat")
const x = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(join(root, "target/wasm32-unknown-unknown/release/astacweb.wasm"))), {}).exports
function astac(...parts) {
  const text = new TextEncoder().encode(parts.join("\x01"))
  const p = x.lob_alloc(text.length)
  new Uint8Array(x.memory.buffer, p, text.length).set(text)
  const out = x.lob_call(p, text.length)
  const said = JSON.parse(new TextDecoder().decode(new Uint8Array(x.memory.buffer, out, x.lob_out_len())))
  x.lob_free(p, text.length)
  return said
}
const DAY = ["", "2026-12-30", "09:00", ""]
const test = (source) => astac("test", source, ...DAY)
const step = (run, journal) => astac("step", JSON.stringify({ day: "2026-12-30", time: "09:00", give: {}, files: [], ...run, journal }))

/** Everything that was there is there and the same. Something new beside it is fine. */
function holds(was, is, where) {
  if (Array.isArray(was)) {
    assert.ok(Array.isArray(is) && is.length === was.length, `${where}: was ${JSON.stringify(was)}, is ${JSON.stringify(is)}`)
    was.forEach((w, i) => holds(w, is[i], `${where}[${i}]`))
  } else if (was && typeof was === "object") {
    for (const k of Object.keys(was)) holds(was[k], is?.[k], `${where}.${k}`)
  } else assert.equal(is, was, where)
}

/** One run, going through it with these answers: what it wanted each time, and how it ended. */
function through(run) {
  const wants = []
  for (let n = 0; ; n++) {
    const s = step(run, run.journal.slice(0, n))
    assert.ok(s.ok, JSON.stringify(s))
    wants.push(s.state === "do" ? { do: s.want, permanent: s.permanent } : s.state === "ask" ? { ask: s.ask, acts: s.acts.map((a) => a.act), all: s.all, ...(s.acts.some((a) => a.from.length) ? { from: s.acts.map((a) => a.from) } : {}) } : s.state === "asks" ? { asks: s.asks.map((q) => ({ ask: q.ask, acts: q.acts.map((a) => a.act), all: q.all })) } : { state: s.state, gave: s.gave ?? null, receipts: s.receipts })
    if (s.state === "done" || s.state === "stopped") {
      assert.equal(n, run.journal.length, "it ended before the run did")
      return wants
    }
    assert.ok(n < run.journal.length, `it wants more than it did: ${JSON.stringify(wants.at(-1))}`)
  }
}

if (process.argv.includes("--keep")) {
  let n = 0
  const put = (path, text) => { if (!existsSync(path)) writeFileSync(path, text), n++ }
  mkdirSync(join(at, "works"), { recursive: true })
  mkdirSync(join(at, "refused"), { recursive: true })
  for (const dir of ["examples", "examples/agents", "jobs"]) {
    for (const f of readdirSync(join(root, dir)).filter((f) => f.endsWith(".astc"))) {
      const source = readFileSync(join(root, dir, f), "utf8")
      const said = test(source)
      if (!said.ok) { console.log(`Left out ${f}: ${said.problems[0].msg}`); continue }
      put(join(at, "works", f), source)
      put(join(at, "works", f.replace(/astc$/, "json")), `${JSON.stringify({ agents: said.agents, tests: said.tests.map((t) => ({ name: t.name, ok: t.ok })) }, null, 1)}\n`)
    }
  }
  for (const f of readdirSync(join(root, "examples/refused")).filter((f) => f.endsWith(".astc"))) put(join(at, "refused", f), readFileSync(join(root, "examples/refused", f), "utf8"))
  console.log(`Kept ${n} new files.`)
}

const works = readdirSync(join(at, "works")).filter((f) => f.endsWith(".astc"))
for (const f of works) {
  const was = JSON.parse(readFileSync(join(at, "works", f.replace(/astc$/, "json")), "utf8"))
  const is = test(readFileSync(join(at, "works", f), "utf8"))
  assert.ok(is.ok, `${f} is refused now: ${is.problems?.[0]?.msg}`)
  holds(was, { agents: is.agents, tests: is.tests }, basename(f))
}
const refused = readdirSync(join(at, "refused"))
for (const f of refused) assert.equal(test(readFileSync(join(at, "refused", f), "utf8")).ok, false, `${f} isn't refused any more`)
const runs = JSON.parse(readFileSync(join(at, "runs.json"), "utf8"))
if (process.argv.includes("--keep")) {
  for (const r of runs) r.wants ??= through(r)
  writeFileSync(join(at, "runs.json"), `${JSON.stringify(runs, null, 1)}\n`)
}
for (const r of runs) holds(r.wants, through(r), r.name)
console.log(`${works.length} programs work as they did, ${refused.length} are still refused, and ${runs.length} runs carry on as they were.`)
