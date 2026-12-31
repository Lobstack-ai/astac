# Astac in one page

Astac is a small language for writing agents. Files end in `.astc`. Statements end at the line break, so there are no semicolons. Comments start with `//`.

## The rules that matter most
1. An agent can only touch what its `uses` line lists. Easy to forget: `clock` for today's date, `notify` to tell the person something, `model` for `model.answer` and `write_agent`. With `web`, it also needs a `sites` line that names each website.
2. An action that can't be undone ends in `!`, and you write the `!` when you call it: `mail.send!(…)`.
3. A `!` action only works inside `ask "question" { … }`, where a person says yes or no. Each `ask` should say exactly what will happen.
4. Only `!` actions need an `ask`. Anything else just happens, like `files.save` for a new file, `notify.tell` or `calendar.add`. An `ask` nobody answers is a no, so one you don't need means the work isn't done. The person can also set rules for every agent. An `ask` their rule is against is a no without asking, and anything else it's against doesn't work out.
5. "Save" and "make" a file mean `files.save`. Use `files.write!` only to change or replace a file that's already there.
6. Every agent needs a `fn main()`. Every program needs tests.

## A whole program
```astac
// Pays the invoices in a folder, after a yes for each one.
agent Ledger {
  uses files, pay
  limit spend $500 per run
  runs "every Friday at 16:00"

  fn main() {
    for f in files.list("invoices") {
      let lines = files.read("invoices/{f}").lines()
      let amount = parse_money(lines[1]) else $0
      ask "Pay {lines[0]} {amount}?" {
        pay.send!(lines[0], amount, "Invoice {f}")
      } else {
        print("Left {lines[0]} for later")
      }
    }
  }
}

test "pays only after a yes" {
  trial.file("invoices/a.txt", "Figma\n$45.00")
  trial.yes()
  Ledger.run()
  expect trial.did("pay.send $45.00 to Figma")
}
```

## Agent lines
- `uses files, mail`: what it can touch. Required for each capability it calls.
- `sites "ecb.europa.eu"`: the only websites it can open. Required with `web`. An address with something in it from a file, an email or an app asks the person every time, because it tells the website. When that's the job, say what goes there and it doesn't ask: `sites "wttr.in" with "cities.txt"`, or `with mail`, `calendar`, `code`, `helper`, `start` (what started it) or an app's name, joined by `and`. The person sees it before they install.
- `limit spend $500 per run`: required if another agent is going to install it and it uses `pay`.
- `limit model 20 per run`: the most questions it can ask a model. Without this line it's 100.
- `limit asks 40 per run`: the most times it can stop and ask the person. Without this line it's 20, and going over stops the run. For a list, `ask each` counts as one, so use that before a higher limit.
- `runs "every weekday at 8:00"`: when it starts by itself, always in quotes. Leave it out unless the job says when. Also `runs "every day at 7:30"`, `runs "every Friday at 16:00"`, `runs "every hour"`. Or when something happens, and then `main` can take what happened:
  - `runs "when mail arrives"` with `fn main(email: Email)`. Put `mail` on the `uses` line
  - `runs "when a file is added to invoices"` with `fn main(path: Text)`, like `"invoices/a.txt"`
  - `runs "when a row is added to Leads"`, a table in Lobstack, with `fn main(row: Data)`
  - `runs "when https://ecb.europa.eu/rates changes"`, a page on its `sites`, with `fn main(page: Text)`. Put `web` on the `uses` line

  It can't save into the folder that starts it. Going through what's already there is different: then `main` takes nothing, and calls `mail.inbox()` or `files.list(…)` itself.
- `team Reader, Writer`: agents it can hand work to with `Reader.run(…)`. This agent's own `uses` and `sites` must include everything theirs do. A yes given to this agent doesn't count for them: each one asks for itself. Use a team when one part reads what strangers write, such as mail or websites, and another part sends, pays or changes something: then what a stranger wrote reaches the part that can act only as the words you pass along, and the card still says where those came from. Give each one only what its part needs, and write a test that starts with the lead.
- `builds with files, notify`: the most it can give to agents it builds with `workshop`.

## Values
`Int` `42`, `Float` `3.5`, `Money` `$12.50`, `Text` `"Hi {name}"`, `Bool` `true`, `List[Text]` `["a", "b"]`, `Map[Text, Money]`, and your own.
- `let` can't change, `var` can: `var total = $0` then `total += $5`. Anything you set again later, or push to, needs `var`.
- An empty list needs its type: `var names: List[Text] = []`. A new map is `var owed = Map[Text, Money]`.
- Int and Float don't mix: use `float(n)` and `round(x)`. `7 / 2` is `3`, and `7 % 2` is `1`, what's left over. Money goes with `+` and `-`, and with `*` and `/` by an Int, where a part of a cent is dropped: `$10 / 3` is `$3.33`.
- `<` and `>` work on Text too, in the order of the alphabet. Days and times are Text, so that's how to compare them: `"2026-03-20" < "2026-04-01"`. There's no way to add days to a day.
- `if` and `match` can give a value: `let size = if n > 3 { "big" } else { "small" }`. `names[0] = "Ana"` changes a list made with `var`.
- Put values into text with `{…}`: `"Total: {total}"` gives `Total: $45.00`. Text joins with `+` and `+=`. `\n` is a new line. Write `\{` for a real brace. `"""…"""` is text exactly as written.
- `type Invoice { vendor: Text  amount: Money }` is made with `Invoice { vendor: "Figma", amount: $45 }`.
- `enum State { Paid, Due(Money) }` is made with `State.Paid` or `State.Due($45)`.

## Control
```astac
fn say(s: State) -> Text {
  match s {
    Paid { "Paid" }
    Due(amount) { "{amount} to pay" }
  }
}
```
- A `match` has to cover every choice, or end with `else { … }`. On Text, Int, Money or Bool it compares with plain values and needs the `else`.
- `ask each inv in invoices "Pay {inv.vendor} {inv.amount}?" { pay.send!(…) } else { … }` is one card for a whole list, and the person ticks the ones they want. Use it instead of an `ask` inside a `for`. The list has to be ready before it, and nothing for one item can depend on what happened for another. It gives nothing back.
- `ask "Send it?" { … } else why { … }`: `why` is what the person said with their no, as Text, and often `""`.
- After three times no to the same thing in one run, asking again is a no by itself.
- `if x > 3 { … } else { … }`, `while …`, `for x in list { … }`, `for f in files.list("a") else [] { … }`, `for i in 0..10 { … }` (0 to 9), `break`, `continue`, `return`.
- `and`, `or`, `not`. Comparisons don't chain: write `a < b and b < c`.
- The last line of a function is what it gives back. An `ask` with an `else` can be that line too: `ask "Go?" { …` then `"yes"` as the last line of each part. There are no functions inside functions.
- Without an `else`, a call that doesn't work out stops the program. A broken rule, like going over a limit, always stops it. After `else` comes a value to use instead, or a way out: `else return`, `else continue`, or `else { … }` with either on its last line. `call(…) else value` is for things that might not work out: any capability action without `!`, `parse_money`, `parse_int`, `map.get`, `list.first`, `list.last`, looking something up in `Data`, and `Agent.run`. It covers the whole chain before it: `files.list("a").sort() else []`. It belongs to that one call, so `if notes.get(k) else "" == "yes" { … }` compares what it got. Before `+ - * /`, put it in brackets: `(owed.get(k) else 0) + 1`. The value has to be of the same type, and there's no empty `Data`, so go on to the part you need first, or leave with `else return`.

## Actions on values
- List: `len is_empty contains push first last take(n) drop(n) reverse unique sort sum join(text) sort_by("field")`. `drop(1)` is everything after the first. `names.filter(n => n != "")` keeps the ones that fit. `push` changes the list. The others leave it alone and give back a new one, and sorting is lowest first.
- Map: `get(k) set(k, v) has(k) remove(k) names values len is_empty`. `names` comes in order of the alphabet, and `values` in the same order.
- Text: `len is_empty contains starts_with ends_with upper lower trim lines split(by) replace(from, to) take(n) drop(n)`
- Data, which is what an app sends: `text(name) int(name) float(name) bool(name) list(name) get(name) has(name) items() names() words()`. A name can go deeper: `issue.text("user.login")`. `list` and `items` give `List[Data]`, and `words` gives all of it as text. A part that isn't there doesn't work out, so use `else`: `issue.text("body") else ""`.
- `parse_money` and `parse_int` read text that is only the amount or number, like `"$45.00"`. To go the other way, `n * $0.01` is `n` cents. For an amount inside a sentence, cut it out first with `split` or `between`, or ask the model for the amount only.
- Functions: `print(x) parse_money(text) parse_int(text) float(n) round(x)`

## Capabilities
- `files`: `list(folder) read(path) exists(path) save(path, text) write!(path, text) delete!(path)`. `list` and `read` don't work out if the folder or file isn't there, so give them an `else` when that can happen. `save` stops if the file is already there.
- `mail`: `inbox()` gives `List[Email]` (`from`, `subject`, `body`). `send!(to, subject, body)`
- `pay`: `send!(to, amount, note)`. The amount has to be more than `$0`.
- `web`: `read(address) send!(address, text)`. Addresses start with `https://`.
- `calendar`: `events(day)` gives `List[Event]` (`title`, `day`, `time`). `add(title, day, time) invite!(who, title, day, time) remove!(title, day)`
- `code`: `run(command)` gives `Outcome` (`ok`, `text`). `push!(message)`
- `model`: `answer(question, about)` gives Text
- `helper`: `ask(who, job)` gives another agent in Lobstack a job, like Claude, Codex or Copilot, waits, and gives back its answer as Text. Put who on a line under `uses`: `helpers "Codex", "Claude"`. It can't see this program or its files, so say everything it needs in the job. It works with its own permissions and asks the person itself. It can be wrong or not there, so use an `else` and check what comes back before relying on it. 10 jobs per run at most.
- `memory`: `save(name, text) read(name) names() forget(name)`, kept between runs
- `notify`: `tell(text)` lets the person know something without waiting
- `clock`: `today()` gives `"2026-12-31"`, `time()` gives `"09:41"`, `weekday()` gives `"Monday"`
- Connected apps, like Slack, GitHub, Stripe, Notion and Linear: declare the actions you use at the top of the file, then put the app on the `uses` line.
```astac
app slack {
  fn list_channels(limit: Int) -> Data
  fn post_message!(channel_id: Text, text: Text)
}
```
  The names and what each one takes have to be the app's own, so look them up first (`describe_app` in Lobstack). Anything that isn't only reading needs `!`. Everything an action takes has to be given, so leave out what's optional when you declare it. A reading action gives back `Data`.
- `workshop`: `guide() check(program) test(program) agents() program(name) past(name) rehearse(program, name) dropped(program, name) fooled(program, name) declined(name) propose(program, why) install!(program, why)`. `check` gives `ok`, `problems`, `summary`, `needs`, `permanent`. `test` gives `ok`, `passed`, `failed`, `text`. `past` gives a list with `day`, `time`, `who`, `action`, `detail` and `status`, which is `Allowed`, `You approved`, `Declined`, `Blocked`, or `Stopped` for a run that broke off, with `detail` like `line 12`. For any other agent, `detail` is empty otherwise. `rehearse` tries a program on runs that agent already did, with nothing real happening, and gives `runs`, `same`, `better`, `worse`, `different`, `unknown`, `text`. It doesn't work out when no runs are kept. `dropped` gives, in words, every check an installed agent makes before something permanent that this program doesn't, and the person sees the same list. `fooled` changes what the tests hand a program the way a stranger could (another sender, an address that only looks right, an amount just past a line in the program, the same thing twice, an empty one, a model talked into the opposite) and gives, in words, where it gets further than the installed agent, or breaks off where that one doesn't. `declined` gives what the person said no to from an agent, a list with `day`, `question`, `about` and `why`, once they let this agent look. It doesn't work out when they'd rather not, so write `workshop.declined(name) else []`. An agent that calls it can only use `workshop, model, memory, notify, clock`, can't have a `builds` line, and can't save notes after it has looked. `install!` gives true or false.

## Tests
A test runs in a made-up world. Nothing in it is real, an `ask` with no answer set up is a no, and a `model.answer` or `helper.ask` with no answer set up doesn't work out.
- Set up: `trial.file(path, text) trial.mail(from, subject, body) trial.page(address, text) trial.event(title, day, time) trial.code(command, ok, text) trial.model(answer) trial.helper(answer) trial.app(action, answer) trial.yes() trial.no() trial.no_because(why) trial.today(day) trial.remember(agent, name, text)`
- What an app sends back is JSON in raw text: `trial.app("slack.list_channels", """{"channels": []}""")`. `trial.data(json)` makes Data to start an agent with a row. What was done reads like `trial.did("slack.post_message channel_id C1, text Hello")`.
- For agents that build agents: `trial.installed(program) trial.past(agent, action, detail, status) trial.rehearsal(better, worse, text) trial.declined(question, about)`
- Each `trial.yes()` or `trial.no()` answers one `ask`, in order, and one item of an `ask each`. `workshop.install!` takes two: LobstackOS asks once more, in its own words.
- The day is 2026-01-05 and the time 09:00. `trial.today(day)` changes the day. The time can't be changed.
- Each `X.run()` in a test is a run of its own: its limits start again, and what it saved is still there.
- Run the agent: `Ledger.run()`, with whatever its `main` takes, like `Urgent.run(Email { from: "ana@a.com", subject: "Hi", body: "" })`. It gives back what `main` gives back.
- In what was done, a new line is written as a space: `trial.did("notify.tell \"Acme owes $5 Bo owes $2")`.
- `trial.did` looks at how what was done starts, so `"pay.send $1.00 to An"` fits a payment to Ana too.
- Look: `expect a == b`, `expect trial.did("mail.send to ana@a.com")`, `expect not trial.did("pay.send")`, `expect trial.did("notify.tell \"Lunch at 12\"")`, `expect trial.read(path) == "…"`, `expect trial.remembered("Ledger", "last") == "…"`, `expect trial.did("files.save \"out.txt\"")`, `expect trial.did("calendar.add \"Lunch\", 2026-05-05 12:00")`, `expect trial.printed("…")`, `trial.receipts()`, `expect stop "over this agent's limit" { Ledger.run() }`

## Imports
`import "shared/invoices.astc"` reads a file beside this one. These come with Astac:
- `import "astac/text"`: `field(text, "Total")` gives what follows `Total:` on its line, or `""` if there's no such line. Also `between(text, start, end) code_in(answer) real_lines(text)`
- `import "astac/judge"`: `mark(work, goal) best_of(options, goal)`
- `import "astac/build"`: `write_agent(job, may_use, tries) improve_agent(program, wish, tries) improve_on_past(name, wish, tries)`, each giving a `Draft` (`ok`, `program`, `problems`, `tries`)

A package is shared code with a name and an exact version: `import "dates@1.0.0"`. The packages you can use are listed at the end of this page. If none are, there are none, so don't guess at one.
- Its functions are called by name: `add_days("2026-12-31", 1)`.
- One that touches something says so on the import: `import "bills@2.1.0" uses files`. Your agent needs the same on its own `uses` line. One with no `uses` on its import needs nothing on yours.
- If two packages have a function with the same name, take only what you need from one: `import "tables@1.0.0" only table, cell`. Your own functions come before a package's.
- To write one, start the file with `package "dates@1.0.0"`, then the functions, each with a `//` line above it that says what it does, and tests. It can't have an agent or import a file. One that uses a connected app declares the actions it uses, as a program does, and the import says so: `import "channels@1.0.0" uses slack`. The program declares only what it uses of that app itself.

## Common mistakes
- Leaving the quotes off `runs "every hour"`.
- Calling a `!` action outside `ask`. The checker refuses the program.
- Writing `String`. It's `Text`.
- `names.map(…)`, or any other function inside a call. Only `filter` works that way: `names.filter(n => n != "")`. For the rest, go through the list with `for`, and `push` onto a `var` list.
- An `ask` around something that isn't a `!` action.
- A program inside `"…"` in a test. Put it between `"""` and `"""`, so its `{` and `"` are left alone.
- Two statements on one line.
- Using a capability that isn't on the `uses` line, or having a team member who does.
- `let xs = []` without a type.
- Saving over a file with `files.save`. Use `files.write!` inside `ask`.
