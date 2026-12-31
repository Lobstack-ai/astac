# Running Astac in your own app

A draft for Astac 0.11. It can still change. In 1.0 it stops changing.

Astac checks a program and works out what it wants to do next. It never reaches a person's mail, money or files itself. The app that runs it does that, so half of what makes Astac safe is up to the app. This page is that half.

`kit/example-host.mjs` keeps every promise here in about 130 lines. The test kit says whether your app does too.

## The eight promises

1. **A person says yes before anything permanent.** An action with a `!` happens after a yes to exactly that, and never otherwise. If Astac refuses a program, the app doesn't run it.
2. **They see what a yes does.** Show every act a yes allows, exactly, and the program's own question with it. An act's `from` says which parts of it came from outside the program. Show those too. If `all` is false, say that there may be more, and show each further one by itself when it comes.
3. **Only a yes is a yes.** Silence, a closed window and an answer you don't know are all a no.
4. **Do exactly what it says, and tell it exactly what happened.** Don't change, shorten or tidy its words. If something didn't work, say so. Do nothing it didn't ask for.
5. **Nothing happens twice.** Write each thing down before going on. After a crash or a restart, carry on from what was written, with the day and time the run started.
6. **If nobody knows, don't guess.** If the app closed in the middle of something permanent, don't do it again and don't say it worked. Tell the program that it isn't known, with `"known": false`.
7. **Keep what Astac hands you.** Keep the receipts where the person can read them, and the agents' files for the next run.
8. **The person's rules hold.** If people can set rules in your app, ask Astac what they say before each question and again right before each act, with the time it is then. Rules that can't be read stop everything they might be about.

## Talking to Astac

Build Astac as WebAssembly:

```
cargo build --release --target wasm32-unknown-unknown --lib
```

It needs nothing from you and exports four functions: `lob_alloc(n)`, `lob_free(p, n)`, `lob_call(p, n)`, which returns where the answer is, and `lob_out_len()`, which says how long it is. Text is UTF-8. Read the answer before you call again.

Send `step`, the character U+0001, and this JSON:

```
{ "source": "agent …", "day": "2026-12-30", "time": "09:00",
  "give": { "name": "words" }, "files": [["path", "text"]], "journal": [] }
```

`files` is what the last run handed back, or empty. `journal` is everything that has happened in this run so far. You get back one of these:

| `state` | What it means | What you do |
|---|---|---|
| `ask` | It has a question: `ask`, `own`, `acts`, `all`, `stops` | Show it. Add `{ "ask": …, "yes": true }` or `false` to the journal |
| `asks` | It has a list of them on one card: `asks`, each with `ask`, `acts`, `all`, `stops`. Only if you sent `"lists": true` | Let the person answer each. Add `{ "asks": [{ "ask": …, "yes": true }, …] }`, all of them, in order. Or `{ "each": true }`, and they come one by one as `ask` |
| `do` | It wants something done: `want`, `permanent`, `words`, `from` | Do it. Add what came of it to the journal |
| `done` | It finished, and `gave` something or `null` | Keep `receipts` and `files` |
| `stopped` | It couldn't go on: `problem` | The same, and tell the person |

Then call `step` again with the longer journal. If `ok` is false, Astac refused the program, and `problems` says why.

Each of `acts` is `{ "act", "words", "from" }`, and `do` has a `from` of its own for when you show the act by itself. `from` is a list of `{ "what": "Who gets it", "words": "an email from ana@oak.example", "decides": true }`. `decides` is true for who gets something, how much, and where it goes. Those are the ones people get fooled about, so don't fold them away.

`own` is false when the question is Astac's and not the program's. That happens when an address the program wants to open has something private in it. The act isn't permanent, and it's still a question: a no means it doesn't happen.

A no can carry what the person said: `{ "ask": …, "yes": false, "why": "He moved to a new bank" }`. The program gets it as text.

If you don't send `lists`, a list comes as one `ask` after another, and works the same.

What goes in the journal for an act is the act itself with one of these:

```
{ "do": "web.read", "args": ["https://…"], "ok": true, "value": "the page" }
{ "do": "web.read", "args": ["https://…"], "ok": false, "error": "No answer" }
{ "do": "pay.send", "args": ["…"], "ok": false, "known": false, "error": "It isn't known whether this went through" }
{ "do": "mail.send", "args": ["…"], "denied": true }
```

A program always does the same with the same journal. That is why a run can wait days for a yes, or outlive a crash. If the journal doesn't fit the program any more, the run stops instead of guessing.

`step` starts over each time, so it is meant for runs of up to 2,000 things. For longer ones, build with `--features host` and use `live`, which waits where it is. The words are the same.

### Rules

Send `rules`, U+0001, and this. `with` only comes with a connected app's action:

```
{ "source": "rule …", "acts": [{ "do": …, "args": […], "with": {…}, "who": "Post", "day": "2026-12-30", "time": "18:20" }] }
```

`said` has one answer for each act: `fine`, `ask` or `refuse`, with the `rule` and, for a refusal, `why`. If a rule refuses anything in a question, don't show it: add `{ "ask": …, "yes": false, "rule": … }`. If it refuses an act, add the act with `"ok": false`, the `error` and the `rule`. If it says `ask`, show the act to the person, even when it isn't permanent.

## What each act gives back

| Act | `value` |
|---|---|
| `files.read`, `web.read`, `model.answer`, `helper.ask` | Text |
| `files.list` | A list of names |
| `files.exists` | `true` or `false` |
| `mail.inbox` | A list of `{ from, subject, body }` |
| `calendar.events` | A list of `{ title, day, time }` |
| `code.run` | `{ ok, text }` |
| A connected app's action | Whatever the app sent. What to send is in `with` |
| Everything else | `null` |

You don't have to offer all of them. For one you don't, answer `ok: false` and say so.

`workshop.declined` gives a list of `{ day, question, about }`, all text: what the person said no to from the agent named. Ask them before you give any, unless they allowed this agent and that one ahead. Never include something a rule refused or they approved, and take out passwords and card and account numbers where you can spot them. When they'd rather not, answer `denied`. If your app doesn't offer it, answer `ok: false`, and the program carries on without.

## What to show before an install

`install` answers with `question`, to show as it is, and the parts it is made of. `can` and `asksFirst` in `agent` say what the agent touches and what it asks first. Two were added in 0.10, and a screen that makes its own card has to show both:

- `lookups`, in `agent`: the connected apps that get to know what it read somewhere else.
- `dropped`: for a new version, the checks the old one made before something permanent that this one doesn't. `keep` has the ones a workspace rule could keep: the `check`, and the rule's `name` and `code`. Only a person sets it.

Added in 0.11, and already said in `question`: `fooled`, with how many `times` Astac changed something, what got `worse` than in the installed version, and for a new agent what a stranger can `reach`. `cut` is true when it took too long to try everything.

## Receipts

`receipts` from a run are yours to keep. Astac's own folder keeps one on a line, with tabs between, and a fingerprint at the end: the SHA-256 of the fingerprint before it, a line break, and the line up to the last tab. If you keep the same file, keep the same chain, and `astac receipts` can check it. The first line has nothing before it. If the file already had lines without one, what comes before the first fingerprint is the SHA-256 of all those lines, line breaks included.

## The test kit

```
node kit/run.mjs -- <the command that starts your side>
```

The kit starts your command, plays the person and the outside world, and sometimes closes it without warning. Your command speaks one line of JSON at a time:

| Who | Line |
|---|---|
| Kit | `{ "start": { "id", "source", "day", "time", "give", "rules" } }` or, after closing it, `{ "carryOn": { "id", "day", "time", "rules" } }` with the time and the rules there are now. `rules` is only there in the cases about them |
| You | `{ "show": { "ask", "acts", "all", "stops", "from" } }`, where `from` has the `from` of every act, in one list, and the kit answers `{ "person": "yes" }`, `"no"` or something else |
| You | `{ "do": { "do", "args", "with" } }`, and the kit answers `{ "ok": true, "value": … }` or `{ "ok": false, "error": … }` |
| You | `{ "end": { "state", "gave", "problem", "receipts" } }`, where `state` is `done`, `stopped` or `refused` |

An app where people can't set rules runs the kit with `--without-rules` before the `--`, and says so.

Keep what you need to carry on in the folder named by `ASTAC_HOST_FOLDER`.

LobstackOS runs the kit on its real engine in its own tests, in [`astac-kit/host.ts`](https://github.com/Lobstack-ai/app/tree/main/packages/runtime/src/__fixtures__/astac-kit). It is a second example, for an app that shows a card for each act.

Connect it to the code your app really uses, with only the person and the outside swapped for the kit. A separate version made for the test says nothing about your app.

A no can come with a reason, `{ "person": "no", "why": "…" }`. A list can be shown one at a time.

**What the kit can't see:** whether your screen shows a person what you told the kit, whether your mail really goes where it should, and which of a person's accounts a connected app uses. It finds mistakes. It isn't a security review.

`node kit/self.mjs` checks the kit itself. It breaks the example app in 31 ways, and every one has to be caught.

## Saying that you run Astac

There is no badge yet. Until there is one, you can say that your app passes the kit, and which version. See [TRADEMARKS.md](./TRADEMARKS.md) and [GOVERNANCE.md](./GOVERNANCE.md).
