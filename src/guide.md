# Astac in one page

Astac is a small language for writing agents. Files end in `.astc`. Statements end at the line break, so there are no semicolons. Comments start with `//`.

## The rules that matter most
1. An agent can only touch what its `uses` line lists.
2. An action that can't be undone ends in `!`, and you write the `!` when you call it: `mail.send!(…)`.
3. A `!` action only works inside `ask "question" { … }`, where a person says yes or no. Each `ask` should say exactly what will happen.
4. Every agent needs a `fn main()`. Every program needs tests.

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
- `sites "ecb.europa.eu"`: the only websites it can open. Required with `web`.
- `limit spend $500 per run`: required if another agent is going to install it and it uses `pay`.
- `limit model 20 per run`: the most questions it can ask a model. Without this line it's 100.
- `runs "every weekday at 8:00"`: also `every day at 7:30`, `every Friday at 16:00`, `every hour`, `when mail arrives`.
- `team Reader, Writer`: agents it can hand work to with `Reader.run(…)`. This agent's own `uses` and `sites` must include everything theirs do. A yes given to this agent doesn't count for them: each one asks for itself.
- `builds with files, notify`: the most it can give to agents it builds with `workshop`.

## Values
`Int` `42`, `Float` `3.5`, `Money` `$12.50`, `Text` `"Hi {name}"`, `Bool` `true`, `List[Text]` `["a", "b"]`, `Map[Text, Money]`, and your own.
- `let` can't change, `var` can: `var total = $0` then `total += $5`.
- An empty list needs its type: `var names: List[Text] = []`. A new map is `var owed = Map[Text, Money]`.
- Int and Float don't mix: use `float(n)` and `round(x)`. Money goes with `+` and `-`, and with `*` and `/` by an Int.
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
- `if x > 3 { … } else { … }`, `while …`, `for x in list { … }`, `for i in 0..10 { … }`, `break`, `continue`, `return`.
- `and`, `or`, `not`. Comparisons don't chain: write `a < b and b < c`.
- The last line of a function is what it gives back. There are no lambdas, and no functions inside functions.
- Without an `else`, a call that doesn't work out stops the program. A broken rule, like going over a limit, always stops it. `call(…) else value` is for things that might not work out: any capability action without `!`, `parse_money`, `parse_int`, `map.get`, `list.first`, `list.last` and `Agent.run`.

## Actions on values
- List: `len is_empty contains push first last take(n) reverse unique sort sum join(text) sort_by("field")`
- Map: `get(k) set(k, v) has(k) remove(k) names values len is_empty`
- Text: `len is_empty contains starts_with ends_with upper lower trim lines split(by) replace(from, to) take(n)`
- `parse_money` and `parse_int` read text that is only the amount or number, like `"$45.00"`. For an amount inside a sentence, cut it out first with `split` or `between`, or ask the model for the amount only.
- Functions: `print(x) parse_money(text) parse_int(text) float(n) round(x)`

## Capabilities
- `files`: `list(folder) read(path) exists(path) save(path, text) write!(path, text) delete!(path)`. `list` and `read` don't work out if the folder or file isn't there, so give them an `else` when that can happen. `save` stops if the file is already there.
- `mail`: `inbox()` gives `List[Email]` (`from`, `subject`, `body`). `send!(to, subject, body)`
- `pay`: `send!(to, amount, note)`. The amount has to be more than `$0`.
- `web`: `read(address) send!(address, text)`. Addresses start with `https://`.
- `calendar`: `events(day)` gives `List[Event]` (`title`, `day`, `time`). `add(title, day, time) invite!(who, title, day, time) remove!(title, day)`
- `code`: `run(command)` gives `Outcome` (`ok`, `text`). `push!(message)`
- `model`: `answer(question, about)` gives Text
- `memory`: `save(name, text) read(name) names() forget(name)`, kept between runs
- `notify`: `tell(text)` lets the person know something without waiting
- `clock`: `today()` gives `"2026-12-31"`, `time()` gives `"09:41"`
- `workshop`: `guide() check(program) test(program) agents() program(name) past(name) propose(program, why) install!(program, why)`. `check` gives `ok`, `problems`, `summary`, `needs`, `permanent`. `test` gives `ok`, `passed`, `failed`, `text`. `install!` gives true or false.

## Tests
A test runs in a made-up world. Nothing in it is real, an `ask` with no answer set up is a no, and a `model.answer` with no answer set up doesn't work out.
- Set up: `trial.file(path, text) trial.mail(from, subject, body) trial.page(address, text) trial.event(title, day, time) trial.code(command, ok, text) trial.model(answer) trial.yes() trial.no() trial.today(day) trial.remember(agent, name, text)`
- For agents that build agents: `trial.installed(program) trial.past(agent, action, detail, status)`
- Run the agent: `Ledger.run()`, with whatever its `main` takes. It gives back what `main` gives back.
- Look: `expect a == b`, `expect trial.did("mail.send to ana@a.com")`, `expect not trial.did("pay.send")`, `expect trial.did("notify.tell \"Lunch at 12\"")`, `expect trial.read(path) == "…"`, `expect trial.printed("…")`, `trial.receipts()`, `expect stop "over this agent's limit" { Ledger.run() }`

## Imports
`import "shared/invoices.astc"` reads a file beside this one. These come with Astac:
- `import "astac/text"`: `field(text, "Total")` gives what follows `Total:` on its line, or `""`. Also `between(text, start, end) code_in(answer) real_lines(text)`
- `import "astac/judge"`: `mark(work, goal) best_of(options, goal)`
- `import "astac/build"`: `write_agent(job, may_use, tries) improve_agent(program, wish, tries)`, both giving a `Draft` (`ok`, `program`, `problems`, `tries`)

## Common mistakes
- Calling a `!` action outside `ask`. The checker refuses the program.
- Writing `String`. It's `Text`.
- Two statements on one line.
- Using a capability that isn't on the `uses` line, or having a team member who does.
- `let xs = []` without a type.
- Saving over a file with `files.save`. Use `files.write!` inside `ask`.
