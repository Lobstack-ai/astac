// The smallest app that runs Astac for real and passes the test kit.
//
// Read this next to HOSTS.md: it keeps every promise there, and each is marked.
// Its person, its mail and its bank are the test kit, over stdin and stdout.
// Yours are your screens and your services.
import { appendFileSync, closeSync, existsSync, fsyncSync, mkdirSync, openSync, readFileSync, writeFileSync, writeSync } from "node:fs"
import { createInterface } from "node:readline"
import { join } from "node:path"

const folder = process.env.ASTAC_HOST_FOLDER
mkdirSync(folder, { recursive: true })

// Astac itself: one call, JSON in, JSON out.
const wasm = new WebAssembly.Module(readFileSync(process.env.ASTAC_WASM ?? new URL("../target/wasm32-unknown-unknown/release/astacweb.wasm", import.meta.url)))
const x = new WebAssembly.Instance(wasm, {}).exports
function call(mode, what) {
  const text = new TextEncoder().encode(`${mode}\x01${JSON.stringify(what)}`)
  const at = x.lob_alloc(text.length)
  new Uint8Array(x.memory.buffer, at, text.length).set(text)
  const out = x.lob_call(at, text.length)
  const said = JSON.parse(new TextDecoder().decode(new Uint8Array(x.memory.buffer, out, x.lob_out_len())))
  x.lob_free(at, text.length)
  return said
}

// What the person's rules say about these, by the clock there is now. The strictest word wins. (Promise 8)
function judge(now, who, acts) {
  if (!now.rules || !acts.length) return { say: "fine" }
  const r = call("rules", { source: now.rules, acts: acts.map((a) => ({ ...a, who, day: now.day, time: now.time })) })
  if (!r.ok) return { say: "refuse", rule: "Your rules", why: "Your rules can't be read, so it wasn't done." }
  return r.said.find((s) => s.say === "refuse") ?? r.said.find((s) => s.say === "ask") ?? { say: "fine" }
}

// The person and the outside: one line out, one line back.
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]()
const hear = async () => JSON.parse((await lines.next()).value)
const say = (o) => writeSync(1, `${JSON.stringify(o)}\n`)
const ask = async (o) => (say(o), hear())

// What agents remember, kept between runs. (Promise 7)
const notes = join(folder, "agents.json")
const kept = () => (existsSync(notes) ? JSON.parse(readFileSync(notes, "utf8")) : [])

// A run, on disk before anything happens. (Promise 5)
const fileOf = (id) => join(folder, `${id.replace(/\W/g, "_")}.jsonl`)
function write(id, line, sure = false) {
  if (!sure) return appendFileSync(fileOf(id), `${JSON.stringify(line)}\n`)
  const f = openSync(fileOf(id), "a")
  writeSync(f, `${JSON.stringify(line)}\n`)
  fsyncSync(f)
  closeSync(f)
}
function read(id) {
  let start, open = null
  const journal = []
  for (const line of readFileSync(fileOf(id), "utf8").split("\n").filter(Boolean)) {
    const l = JSON.parse(line)
    if (l.start) start = l.start
    else if (l.starting) open = l.starting
    else journal.push(l.did), (open = null)
  }
  // It stopped in the middle of something permanent. Nobody knows whether it happened, so it's never done again. (Promise 6)
  if (open) journal.push({ ...open, ok: false, known: false, error: "It isn't known whether this went through. It wasn't done again." })
  return { start, journal }
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b)

async function go(id, run, journal, now) {
  const did = (e) => (journal.push(e), write(id, { did: e }))
  // What a yes was given for and hasn't happened yet. Lost with a restart, so whatever is left is shown again. (Promise 2)
  let yes = []
  for (;;) {
    const at = call("step", { ...run, journal })
    if (!at.ok) return say({ end: { state: "refused", problem: at.problems?.[0]?.msg ?? at.error } })
    if (at.state === "done" || at.state === "stopped") {
      if (at.files) writeFileSync(notes, JSON.stringify(at.files))
      return say({ end: { state: at.state, gave: at.gave ?? null, problem: at.problem?.msg ?? null, receipts: at.receipts } })
    }
    if (at.state === "ask") {
      // The person sees the question and exactly what a yes does. Only a yes is a yes. (Promises 1 to 3)
      const acts = at.acts.map((a) => a.act)
      // Nobody is asked about what a rule is against.
      const against = judge(now, at.agent, acts)
      if (against.say === "refuse") {
        did({ ask: at.ask, yes: false, rule: against.rule })
        continue
      }
      // So is what in it came from outside the program: an email that names who gets paid. (Promise 2)
      const { person, why } = await ask({ show: { ask: at.ask, acts, all: at.all, stops: at.stops, from: at.acts.flatMap((a) => a.from) } })
      if (person === "yes") yes = acts
      // What they said with a no goes back to the program as they said it. (Promise 4)
      did({ ask: at.ask, yes: person === "yes", ...(person !== "yes" && why ? { why } : {}) })
      continue
    }
    const act = at.want
    const rule = judge(now, at.agent, [act])
    if (rule.say === "refuse") {
      did({ ...act, ok: false, error: rule.why, rule: rule.rule })
      continue
    }
    if (at.permanent || rule.say === "ask") {
      const i = yes.findIndex((a) => same(a, act))
      if (i >= 0) yes.splice(i, 1)
      else {
        const { person } = await ask({ show: { ask: at.words, acts: [act], all: true, stops: null, from: at.from } })
        if (person !== "yes") {
          did({ ...act, denied: true })
          continue
        }
      }
      write(id, { starting: act }, true)
    }
    // Exactly what it said, and exactly what came of it. (Promise 4)
    const r = await ask({ do: act })
    did(r.ok ? { ...act, ok: true, value: r.value ?? null } : { ...act, ok: false, error: r.error })
  }
}

const first = await hear()
if (first.start) {
  const { id, source, day, time, give, rules } = first.start
  // The day and time a run started stay its own, however long it takes. (Promise 5)
  const run = { source, day, time, give, files: kept() }
  write(id, { start: run }, true)
  await go(id, run, [], { day, time, rules })
} else {
  const { start, journal } = read(first.carryOn.id)
  await go(first.carryOn.id, start, journal, first.carryOn)
}
process.exit(0)
