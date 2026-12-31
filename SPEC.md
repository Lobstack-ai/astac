# Astac 0.11: the language of LobstackOS

Astac was called Lob until December 24, 2026. Files end in `.astc`.

Astac is the language for writing agents and system services on LobstackOS. Most languages trust whatever the program does. Astac is built around one rule: a program can't do anything that can't be undone until a person says yes. Every action it takes also leaves a receipt.

The rule isn't a library or a setting. The checker enforces it before a program starts, and the runtime enforces it again while the program runs. An Astac program that would send money or email without asking doesn't run at all.

```astac
agent Ledger {
  uses files, pay
  limit spend $500 per run

  fn main() {
    for f in files.list("invoices") {
      let lines = files.read("invoices/{f}").lines()
      let amount = parse_money(lines[1])
      ask "Pay {lines[0]} {amount}?" {
        pay.send!(lines[0], amount, "Invoice {f}")
      }
    }
  }
}
```

## 1. The three rules

**Rule 1: you can only touch what you were given.** The outside world (files, mail, payments, the clock) is reached only through *capabilities*. An agent lists the capabilities it needs on its `uses` line, and that's all it can ever touch. The line is what LobstackOS shows a person before they install the agent. A plain function that reaches outside must also say so: `fn peek(path: Text) -> Text uses files { … }`. Nothing reaches outside silently.

**Rule 2: things that can't be undone are marked with `!`.** Sending email, sending money, replacing or deleting a file, sending something to a website, inviting someone, removing an event and pushing code are declared with a `!`, and the `!` has to be written at every call: `mail.send!(…)`. Anyone reading the code sees at a glance which lines are permanent.

**Rule 3: a `!` only runs after a yes.** A `!` call is only allowed inside `ask "question" { … }`. When the program reaches the ask, it stops and a person decides. If they say no, the block is skipped and the optional `else` runs. A function can be marked `!` too (`fn pay_rent!(…)`). It may then call `!` actions without asking itself, because whoever calls it has to ask. `main` can never be marked `!`.

On top of the three rules, an agent can declare `limit spend $500 per run` and `limit model 20 per run`. The runtime refuses anything that would go over, even something a person approved.

**What a yes covers** (new in 0.3). The question is the program's own words, so the card also says what a yes really allows, worked out from the code: `A yes allows it to: send email, possibly more than once`. The browser build gives the same list as `allows`.

**Exactly what will happen** (new in 0.4). Before it asks, Astac works out what a yes would do, without doing it, and the card shows it in full: the email's text, the amount and who gets it. If part of it depends on something that hasn't happened yet, the card says there may be more.

**Where the words came from** (new in 0.10). Every text, number and amount remembers what it was read from: an email and who sent it, a file, a website, an app, the calendar, a model, a helper, or what started the agent. It keeps that through anything a program does to it, through a team, and through what an agent remembers. When who gets something, or how much, came from outside the program, the card says so: `Who gets it: from an email from billing@fly.io`. The exact act comes first on the card, and the program's own question second.

**What this doesn't do.** It follows words, not choices. `if email.body.contains("yes") { … }` leaves no mark on what happens inside. A list doesn't say where its length came from. And a file says only that something was in it, not where the program that saved it had it from.

**A list on one card** (new in 0.10). `ask each inv in invoices "Pay {inv.vendor} {inv.amount}?" { … }` asks about everything in the list at once, and the person ticks the ones they want. Everything has to be known before it asks: the block for one item can't depend on what happened for another, and it gives nothing back. Each item is a yes or a no of its own.

**A no with a reason** (new in 0.10). `else why { … }` gets what the person said with their no, as text. It's often `""`. It is only words: it can't answer the next question.

**How often it can ask** (new in 0.10). 20 times per run, or what `limit asks 40 per run` says, up to 200. Going over stops the run. An `ask each` counts once. A person who said no three times to the same action for the same person isn't asked about it again in that run: it's a no.

**Payments you allow ahead of time** (new in 0.4). Off until a person turns it on, for one installed agent and one payee, up to an amount each time and an amount each day: `astac allow Ledger Fly.io --each '$50' --day '$100'`. Someone new always asks, and so does anything over either amount. It applies only when payments are all a yes would do. Sending, deleting and everything else permanent asks every time. No program can see or change these, and the receipt says **Your permission**. In the Lobstack app, the agent's own wallet rules decide instead.

## 2. Receipts

Every capability action is recorded: when it happened, which agent did it, what it did, and whether it was **Allowed** (nothing permanent), **You approved**, **Your permission**, **Declined** or **Blocked**. For real, one that was tried and didn't work is **Failed**, and one that was cut off in the middle is **Not known** (new in 0.9). Receipts kept in a folder carry a fingerprint, worked out from the line and the fingerprint before it (new in 0.10), so changing, removing or moving one shows. `astac receipts Ledger` checks them and prints the last fingerprint. Somebody who can change the file could work them all out again, so keep that last one somewhere else and give it with `--since`. `astac run` prints the receipts at the end, and `--receipts file.json` saves them. These are the same receipts the Lobstack app shows.

## 3. The language

**Values and types**

| Type | Example | Notes |
|---|---|---|
| `Int` | `42`, `1_000` | Whole numbers. Overflow stops the program rather than wrapping around. |
| `Float` | `3.5` | Doesn't mix with Int; convert with `float(n)` and `round(x)`. |
| `Money` | `$240`, `$4,860.00` | Exact cents, never floating point. Add and subtract it, or multiply and divide it by an Int. |
| `Text` | `"Hi {name}"` | Anything inside `{…}` is filled in. Escape with `\{`, `\n` and `\"`. |
| `Bool` | `true`, `false` | Combine with `and`, `or` and `not`. |
| `List[T]` | `[1, 2, 3]`, `0..10` | Every item has the same type. An empty list needs its type: `var xs: List[Text] = []`. |
| `Map[Text, Money]` | `var owed = Map[Text, Money]` | Looks things up by Text or Int. `owed.get("Figma") else $0`. |
| Enums | `State.Due($45)` | Declared with `enum State { Paid, Due(Money) }`. |
| Records | `Invoice { vendor: "Figma", amount: $45 }` | Declared with `type Invoice { vendor: Text  amount: Money }`. |
| `Nothing` | | What a function gives back when it gives back nothing. |

**Names.** `let` makes a name that can't change; `var` makes one that can. Types start with a capital letter, everything else starts lowercase.

**Functions.** The last line is the value a function gives back; `return` also works.

```astac
fn total(items: List[Item]) -> Money {
  var sum = $0
  for it in items {
    sum += it.price * it.count
  }
  sum
}
```

**Control flow.** `if` and `else` work as expressions (`if n == 1 { "item" } else { "items" }`). There are `while` loops and `for x in list` loops. Comparisons don't chain: write `a < b and b < c`.

**Filter** (new in 0.6.7). `names.filter(n => n != "")` is a new list of the ones that fit. It is short for this loop, and is read as that loop, so every rule for a loop holds inside it:

```astac
var kept = names.take(0)
for n in names { if n != "" { kept.push(n) } }
```

It is the only call that takes a condition written on the spot. There are no functions as values.

**Brackets you can leave off** (new in 0.6.5). `names.len` is `names.len()`. That goes for the actions on a value that take nothing, change nothing and always work out: `len is_empty upper lower trim lines sort reverse unique names values`. Everything else needs its `( )`. A field with the same name, in a type of your own, comes first.

**Match** (new in 0.3). It has to cover every choice, or end with `else`. The checker names the ones that are missing.

```astac
match state {
  Paid { "Paid" }
  Due(amount) { "{amount} to pay" }
}
```

**Imports** (new in 0.3). `import "shared/invoices.astc"` reads a file beside this one, never above it. `astac/text`, `astac/judge` and `astac/build` come with Astac and are written in it. A program's own names come before the ones it imports.

**Packages** (new in 0.7.1). A package is one file that starts with its name and exact version, `package "dates@1.0.0"`, and holds functions, types, enums and tests. `import "dates@1.0.0"` finds it at `packages/dates@1.0.0.astc` beside the program, or where `astac add` put it. One from another maker has the maker in front, `import "rowan/bank-files@2.0.1"`, and sits in a folder with the maker's name (new in 0.7.2). A name with nothing in front is one that comes with LobstackOS, or your own.

- **It can touch nothing unless the import says so:** `import "bills@2.1.0" uses files`. What it needs is worked out from its code and from the packages it imports, whether or not the program calls that part. Saying too little or too much is refused. The agent needs the same on its own `uses` line, and permanent actions still ask.
- **Its names are its own.** It can't use anything of the program that imports it. Two packages, or two versions of one, can use the same name. If a program uses a name that two of them have, it says which it wants: `import "tables@1.0.0" only table, cell`.
- **An installed agent carries its packages.** Their text goes after the program's own, word for word, each from its `package` line on. So an agent never changes because a package did.
- **A version never changes.** An install is refused if the package it carries isn't the same as the one that's here under that name.
- The install question names each package and what it can touch.
- A package can import other packages and the parts that come with Astac, and no files beside it. Two can't import each other. Rules can't use packages.
- **A package can use a connected app** (new in 0.8). It declares the actions it uses, as a program does, and the import says so: `import "channels@1.0.0" uses slack`. Each file can call only what it declares itself, so a package can't use an action because the program has it, nor the other way round. Two files that declare the same action differently are refused. The install question lists every action any of them declares.
- A new version of an agent is held to the old one's tests with everything only those tests use, and the packages the old one had. Nothing in the new version stands in for them. The question says which old tests changed or went, and which parts they rely on changed.

**Lines, not semicolons.** Each statement goes on its own line. Inside `( )` and `[ ]` a statement can span several lines.

**Built-in actions on values**

- On lists: `len`, `is_empty`, `contains`, `push`, `first`, `last`, `take`, `drop`, `filter`, `reverse`, `unique`, `sort`, `sort_by`, `sum` and `join`.
- On maps: `get`, `set`, `has`, `remove`, `names`, `values`, `len` and `is_empty`.
- On text: `len`, `is_empty`, `contains`, `starts_with`, `ends_with`, `upper`, `lower`, `trim`, `lines`, `split`, `replace`, `take` and `drop`.
- Functions: `print(x)`, `parse_money(text)`, `parse_int(text)`, `float(n)` and `round(x)`.

## 4. Agents

```astac
agent Inbox {
  uses mail, files, clock
  fn main() { … }
}
```

An agent is a named program with a `uses` line, an optional spend limit, and a `fn main()` to start from. Its functions get the agent's capabilities unless they list fewer. A function can never list more than the agent was given.

**Two more lines an agent can have** (new in 0.2)

- `sites "ecb.europa.eu"` lists the only websites it can open. An agent that uses `web` must have this line, and any other site is refused before it starts. Opening an address tells the website what's in it, so one with something the program read from a file, an email or anywhere else private asks first (new in 0.10). When that is the job, the line says what goes there, and the person sees it before they install: `sites "wttr.in" with "cities.txt"`. After `with` comes a file, `mail`, `calendar`, `code`, `helper`, `start` for what started it, or a connected app, joined by `and`. What came from a website or a model doesn't count as private.
- `runs "every weekday at 8:00"` says when it runs by itself. A run on a timer still stops at every `ask`.

**Starting when something happens** (new in 0.5). `runs` can also say what starts an agent. Its `main` can take what happened.

| `runs` | `main` can take | Needs |
|---|---|---|
| `"when mail arrives"` | `email: Email` | `mail` |
| `"when a file is added to invoices"` | `path: Text` | `files` |
| `"when a row is added to Leads"` | `row: Data` | |
| `"when https://ecb.europa.eu/rates changes"` | `page: Text` | `web`, and the website on its `sites` line |

An agent can't start itself: saving into the folder it watches stops it.

**When something doesn't work** (new in 0.2). Put `else` after a call to say what to use instead: `let page = web.read(address) else ""`. It covers the whole chain before it, so `files.list("a").sort() else []` works too, and so does `for f in files.list("a") else [] { … }` (0.6.1). The `else` belongs to that one call, so `if notes.get(k) else "" == "yes" { … }` compares what it got (0.6.5; before, the `==` was read as part of the `else`). A plain value followed by `+ - * / %` needs brackets, `(owed.get(k) else 0) + 1`, because it could be read two ways. `else score - 1` is fine, and gives `score - 1`. Instead of a value it can leave: `else return`, `else break`, `else continue`, or a block (0.6.5). It covers ordinary misses, such as a website that doesn't answer. It never covers a broken rule: a refused site or a payment over the limit still stops the program.

### Teams (new in 0.3)

`team Reader, Writer` lets an agent hand work to others with `Reader.run("…")`. An agent's `main` can take values and give one back.

- Nobody on a team can use a capability, open a website or ask a helper that the agent handing out the work can't. The checker refuses the program, and the runtime checks again.
- A yes given to one agent never counts for another. Each asks for itself.
- Payments count against the limits of everyone up the line, for the whole run.
- Teams can't go round in a circle.

### Helpers (new in 0.8)

`helpers "Codex", "Claude"` lets an agent give a job to agents outside the program with `helper.ask("Codex", "…")`. It waits, and gets the answer back as text.

- **They are named up front.** The install question says who, and that they work with their own permissions. A name that isn't on the line is refused, by the checker when it's written out and by the runtime when it's worked out.
- **What a helper may do isn't this agent's to give.** It uses its own tools and asks the person itself. So a helper can do things the agent that asked can't, and that is what the person says yes to when they install it.
- **Its answer is only text.** It can't answer an `ask`, and it's no proof that the job was done. Check it: run the tests, read the file.
- A new version that adds a helper says so. A team can't ask a helper its lead can't.
- One run can give out 10 jobs. Rules can hold them: `on helper.ask(name, job)`.
- In a test nobody is there unless `trial.helper("…")` says what they answer.

### Tests (new in 0.3)

`test "…" { … }` sits in the same file. It runs in a made-up world held in memory, so nothing in it can be real, and it always finishes. `trial.…` sets the world up and `expect` checks it. An `ask` with no answer set up is a no. `trial.remembered(agent, name)` reads what the agent saved with `memory.save` (0.6.5).

### Agents that build agents, and improve themselves (new in 0.3)

The `workshop` capability lets an agent read a guide to Astac, check and test programs, see how agents did before, leave a proposal, and install. The idea behind every rule is:

> **An agent can improve how it works. It can never improve what it's allowed to touch.**

1. A program that doesn't pass the checker is never installed, whoever wrote it.
2. An agent changing itself can't gain a capability, a website, a kind of permanent action, a higher limit or a new start time. That holds if a teammate does it for them.
3. An agent building others can give them only what its own `builds with files, notify` line says, and never `workshop`. People see that line before they install it. It can't loosen an agent that holds something outside that line.
4. An agent installed by another agent needs tests, and a limit if it can pay.
5. A new version has to pass the tests the installed one passes. Those tests belong to the person, so an agent can't pass by making them, or the helpers only they use, easier.
6. A new version that checks less than the old one before something permanent says which check is gone (new in 0.10): an `if` that's gone or lets more through, a payee or address that used to be fixed. It's worked out from both programs, without asking either. `workshop.dropped(program, who)` tells the author the same.
7. A new version is tried against a stranger, and the question says where it's easier to fool than the old one (new in 0.11). See below.
8. `install!` needs a yes like every `!`. Then LobstackOS asks again in its own words, worked out from the code: what the agent could do, what's new, how much changed and who wrote it.
9. Every version is kept, with who made it and why. A person can go back to any of them.

Agents, their notes and their receipts are kept in `.astac` inside the folder. The `files` capability can't open it. `memory` is private to each agent. When an agent looks at another's receipts it sees what kind of action and whether it was approved, never the details.

`astac/build` has the loop most builders need: ask a model, check, test, hand the problems back, try again.

**What this doesn't promise.** Passing its tests doesn't mean an agent is good, only that it isn't worse at what the tests cover. A program could also work out that it's in a test. The three rules still hold either way, because they don't depend on the tests.

### Trying to fool it (new in 0.11)

A version can pass every test and still be easier to fool, because nobody wrote a stranger into the tests. So before an install, Astac runs the tests' made-up worlds again with one thing the program reads changed at a time: mail, a page, an app's answer, a file or what started it. Every question is answered yes, because this is about how far a stranger gets and not about what a person would say. Nothing real happens, and no model is asked.

- From somebody nobody knows, and from three kinds of address that only look like the real one.
- For an amount a cent past, and a cent short of, each amount written in either version.
- The same thing twice, and an extra one with nothing in it.
- A model that says the opposite, when its answer was a yes or no or something like it.

Both versions go through the same. Only what the new one lets through and the old one didn't is reported, and where only the new one breaks off. For a new agent, it says what somebody unknown can get it to ask for. `workshop.fooled(program, who)` tells the author the kind of thing, without names or amounts, and `astac fool new.astc old.astc` does the same for you. A kept run is tried this way too, and one that goes the same and is easier to fool counts as worse.

**What this doesn't promise.** It tries what's on this list and nothing else, in worlds only as varied as the tests are. A program with no tests that read anything has nothing to change, and the question then says nothing about it. If it takes too long to try everything, the question says that. An agent that works on other agents can't be tried. For a connected app it can say that something more would be done, but not that the words in it changed.

### Trying a new version on old work (new in 0.6)

A run is a program, what it started from, and everything it was told. Give a program the same answers and it does the same things, so a kept run can be gone through again with a new version and nothing real happening. `workshop.rehearse(program, who)` and `astac rehearse` do that and compare the two.

- **Better:** it no longer asks for something the person turned down, or it finishes where it used to stop.
- **Better, for a run that broke off (0.6.2):** it does all the old one did and then gets past the place. What comes after isn't in the record, and the card says so.
- **Worse:** it no longer does something the person said yes to, it stops where it used to finish, or it asks again for what was turned down.
- **Different:** it would do something new, or do the same thing another way. Nobody has said whether they want that, so it isn't called better.
- **Unknown:** it needs something the record doesn't hold. Nothing is guessed.

An agent gets the counts and the kinds of change, never what was in a run. Whoever runs the program should hold some runs back from the agent and show the person how the version did on those. An agent that works on other agents can't be tried this way, because they have changed since.

This doesn't promise that a version is good, only how it compares on work that has already happened.

### What a person said no to (new in 0.9)
`workshop.declined(who)` gives the requests a person said no to from an installed agent: the day, the question, and what a yes would have done. The app decides whether to give them. It asks the person first, unless they already allowed it, and a no is an ordinary miss the program carries on from.

An agent that calls it, itself or through its team, can only use `workshop, model, memory, notify, clock`, and can't have a `builds` line, so it has no way to send what it read anywhere but to its model. After it has looked it can't save notes in that run. The question before an install says how many requests its author read.

### A team before it's installed (new in 0.9)
The question says what each member can do alone, not only what they can do together. For the lead that is what its own code uses, since it has to hold whatever its team holds. In a new version, something a member couldn't do before counts as new, even when another member could. An agent can only install a team that has a test starting with the lead.

### Connected apps (new in 0.5)

A program declares the actions it uses from an app, and puts the app on its `uses` line:

```astac
app slack {
  fn list_channels(limit: Int) -> Data
  fn post_message!(channel_id: Text, text: Text)
}
```

- The three rules hold as they do for everything else. An action that isn't marked `!` can only read.
- `astac explain` and the install question name every action: "read from Slack (list channels)", and "post message in Slack" among what it asks first. Reading one more thing is a new power, so an agent changing itself can't add it.
- What an action takes can be Text, Int, Float, Bool, `Data`, a type of your own made of those, or a List or Map of them.
- Looking something up tells the app what was looked for. If that can come from somewhere else, such as an email, `astac explain` and the install question say so (new in 0.10). It doesn't ask each time.
- What comes back is `Data`: `issue.text("user.login")`, `found.list("issues")`. A part that isn't there is an ordinary miss, so `else` covers it. `Text` as the answer gives all of it as it came.
- Whoever runs the program matches the declarations with the real app before it's installed. A declaration is a claim, and the language can't know whether it's true.
- From the command line an app is files in the folder, like everything else: `apps/slack.list_channels.json` is what it answers, and what's sent is added to `apps/slack.sent.txt`.

### Rules for a workspace (new in 0.7)

A person can hold every Astac agent in a workspace to the same rules:

```astac
rule "No email outside the company after 6 pm" {
  on mail.send(to)
  refuse when not all_at(to, "northwind.co") and clock.time() >= "18:00"
}
```

- **A rule can only tighten.** Its lines say `refuse` or `ask`, and there is no word for "allow". What an agent could do without the rules is the most it can do with them.
- **Only a person sets them.** They live apart from every agent, no program can read or write them, and a program with a `rule` in it is refused.
- **A rule is about one action** (`mail.send`), a whole capability (`pay`), or a connected app (`app slack.post_message`, `app stripe`). It sees what the action was given, `who` is acting, and the clock. It can't read a file, open a page or ask a model.
- **Looked at twice.** Before a person is asked, so nobody is asked about something that can't happen. And again right before it's done, because a yes can come hours later. The clock is the real one at that moment, not the time the run started.
- **What the program sees.** An `ask` a rule is against is a no, and its `else` runs. A file it may not read, or anything else without a `!`, doesn't work out, and `else` covers it. A `!` action refused after the yes stops the run.
- **Receipts** say `Blocked` and name the rule, never `Declined`, so an agent that learns from what people turned down doesn't learn from a rule.
- **A rule that can't be worked out is a refusal.** If the file itself can't be read, nothing runs.

`astac rules rules.astc` sets them for a folder, `astac rules` shows them, and `astac guide rules` is how to write one.

**What this doesn't promise.** A rule covers the action it names. An agent that may run code, or that can send email some other way such as through a connected app, needs a rule about that too. And rules hold agents written in Astac, not other kinds.

## 5. What LobstackOS provides

| Capability | Actions |
|---|---|
| `files` | `list`, `read`, `exists`, `save` (makes a new file and never replaces one), `write!`, `delete!` |
| `mail` | `inbox() -> List[Email]`, `send!(to, subject, body)` |
| `pay` | `send!(to, amount, note)` |
| `clock` | `today()`, `time()` |
| `memory` (0.3) | `save(name, text)`, `read(name)`, `names()`, `forget(name)`. Kept between runs |
| `notify` (0.3) | `tell(text)`. Doesn't wait for an answer |
| `workshop` (0.3) | `guide()`, `check(program)`, `test(program)`, `rehearse(program, who)` (0.6), `declined(who)` (0.9), `dropped(program, who)` (0.10), `fooled(program, who)` (0.11), `agents()`, `program(who)`, `past(who)`, `propose(program, why)`, `install!(program, why)` |
| `trial` (0.3) | Only in tests. See `astac guide` |
| `web` (0.2) | `read(address)`, `send!(address, text)`. Only the sites on the `sites` line |
| `calendar` (0.2) | `events(day)`, `add(title, day, time)`, `invite!(who, title, day, time)`, `remove!(title, day)` |
| `code` (0.2) | `run(command) -> Outcome`, `push!(message)`. An `Outcome` has `ok` and `text`. Runs in a sandbox with no network |
| `model` (0.2) | `answer(question, about)`. Asks the agent's model and gives back text. It can't take actions |

A program can only reach files inside the folder it was given (`--folder`). Paths like `../` and `/etc` are refused, and so is a link inside the folder that leads out of it.

### Pretend and real

From the command line, and in every test, the outside is pretend: mail, payments, websites, the calendar and code are files in that folder, so every effect is visible and safe to try. The model can be real there too: `--model "<command>"` sends each question to a command and uses what it prints.

**For real, something else does the work** (new in 0.4). A program never reaches the outside itself. It says what it wants next, whoever is running it does that, and the result goes into a journal. While it runs, the program waits where it is for each answer, so a long run costs the same per step at the end as at the start (new in 0.5). If it was stopped, it starts over with the journal: what's done is answered from it, and the first thing that isn't there is what's wanted next. So:

- Nothing happens twice, even after a crash or a restart.
- A run can wait days for a yes and carry on where it was.
- The limits, the sites and the folder are checked before anything is asked of the outside.
- If the program or the answers changed in between, the run stops instead of guessing.

**In the Lobstack app** the outside is the app's own tools, under the app's own approvals and rules. If the app closes in the middle of a run, the run carries on when it opens again, and a question that was waiting is asked again. If it closed while something permanent was happening, nobody can know whether it went through, so it isn't done again and the program is told. It differs from the above in two ways today. `code.run` runs in the agent's repository, and has the internet unless the repository's network limit is on. And payments that don't ask are set in the agent's wallet rules, not with `astac allow`. `calendar` isn't connected yet, and says so when it's used.

The browser build has the journal as `step`, and the app's build waits, as `live`. `today()` and `time()` stay as they were when the run started.

## 6. Tools

```
astac new Digest                            start a new agent, with a test
astac check digest.astc                    check without running
astac format digest.astc                   lay it out the usual way (0.9)
astac test digest.astc                     run its tests
astac rehearse digest.astc runs.jsonl      try it on runs that already happened
astac explain digest.astc                  what it can do, in plain words
astac run digest.astc --folder ./northwind run it, asking on the terminal
astac install digest.astc --folder ./desk  install it, or a new version of it
astac start Digest --folder ./desk          run an installed agent
astac agents, history and restore           see versions and go back
astac receipts Digest                       see that nobody changed its receipts (0.10)
astac allow and disallow                    payments that don't need to ask
astac rules, rules <file> and rules off      what every agent here is held to
astac server                                for editors: the language server protocol (0.9)
astac guide                                 the language on one page, for people and models
```

`--json` on `check`, `test` and `explain` is for other tools, so Claude, Codex or Copilot can write Astac and fix their own mistakes. `explain --json` is also what a Store listing needs: what the agent can do, what it asks first, its limits and its tests, all worked out from the code.

Error messages say what's wrong in plain words, point at the exact spot, and suggest the fix:

```
error: Sending money can't be undone, so a person has to say yes first.
  --> no-ask.astc:5:5
  |
5 |     pay.send!("Fly.io", $240, "Invoice 4021")
  |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  = help: Put it inside ask: ask "…?" { pay.send!(…) }
```

## 7. Where Astac sits in LobstackOS

LobstackOS runs on a Linux kernel. The kernel and drivers stay in C and Rust, as they do on every modern system. Astac is the language for everything above that, which is the part that's actually Lobstack: agents, system services, connectors and automations. The checker turns Lobstack's approvals and receipts from an app feature into a guarantee that holds for every program on the machine.

## 8. What's next

1. **Mail and calendars from Google.**
2. **Any app can run Astac**: a written contract, and a test kit that says whether an app follows it. Drafts of both are here: [HOSTS.md](./HOSTS.md) and `kit/`.
3. **The Store takes Astac programs**, with signed versions.
4. **Compile to WebAssembly components**, so a capability an agent wasn't given isn't there at all.
5. **1.0:** a promise that a program that works keeps working. The draft is [PROMISE.md](./PROMISE.md).
