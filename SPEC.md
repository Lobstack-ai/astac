# Astac 0.2: the language of LobstackOS

Astac was called Lob until December 24, 2026.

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

On top of the three rules, an agent can declare `limit spend $500 per run`. The runtime refuses any payment that would go over the limit, even one a person approved.

## 2. Receipts

Every capability action is recorded: when it happened, which agent did it, what it did, and whether it was **Allowed** (nothing permanent), **You approved**, **Declined** or **Blocked**. `astac run` prints the receipts at the end, and `--receipts file.json` saves them. These are the same receipts the Lobstack app shows.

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

**Lines, not semicolons.** Each statement goes on its own line. Inside `( )` and `[ ]` a statement can span several lines.

**Built-in actions on values**

- On lists: `len`, `is_empty`, `contains`, `push`, `sum` and `join`.
- On text: `len`, `is_empty`, `contains`, `starts_with`, `ends_with`, `upper`, `lower`, `trim`, `lines` and `split`.
- Functions: `print(x)` and `parse_money(text)`.

## 4. Agents

```astac
agent Inbox {
  uses mail, files, clock
  fn main() { … }
}
```

An agent is a named program with a `uses` line, an optional spend limit, and a `fn main()` to start from. Its functions get the agent's capabilities unless they list fewer. A function can never list more than the agent was given.

**Two more lines an agent can have** (new in 0.2)

- `sites "ecb.europa.eu"` lists the only websites it can open. An agent that uses `web` must have this line, and any other site is refused before it starts.
- `runs "every weekday at 8:00"` says when it runs by itself. A run on a timer still stops at every `ask`.

**When something doesn't work** (new in 0.2). Put `else` after a call to say what to use instead: `let page = web.read(address) else ""`. It covers ordinary misses, such as a website that doesn't answer. It never covers a broken rule: a refused site or a payment over the limit still stops the program.

## 5. What LobstackOS provides (0.2)

| Capability | Actions |
|---|---|
| `files` | `list`, `read`, `exists`, `save` (makes a new file and never replaces one), `write!`, `delete!` |
| `mail` | `inbox() -> List[Email]`, `send!(to, subject, body)` |
| `pay` | `send!(to, amount, note)` |
| `clock` | `today()`, `time()` |
| `web` (0.2) | `read(address)`, `send!(address, text)`. Only the sites on the `sites` line |
| `calendar` (0.2) | `events(day)`, `add(title, day, time)`, `invite!(who, title, day, time)`, `remove!(title, day)` |
| `code` (0.2) | `run(command) -> Outcome`, `push!(message)`. An `Outcome` has `ok` and `text`. Runs in a sandbox with no network |
| `model` (0.2) | `answer(question, about)`. Asks the agent's model and gives back text. It can't take actions |

A program can only reach files inside the folder it was given (`--folder`). Paths like `../` and `/etc` are refused.

For now, every capability runs against that folder: the inbox is read from `mail/inbox/`, sent mail is written to `mail/sent/`, and payments are logged to `payments.txt`. Websites, events, code results and model answers are read from sample files in the same way. That makes every effect visible and safe to try. The real connectors plug in behind the same names later, and programs won't change.

## 6. Tools

```
astac check agent.astac                     check without running
astac run agent.astac --folder ./northwind  run it, asking on the terminal
astac run agent.astac --yes / --no          answer every ask, for scripted runs
astac run agent.astac --receipts out.json   save the receipts
```

Error messages say what's wrong in plain words, point at the exact spot, and suggest the fix:

```
error: Sending money can't be undone, so a person has to say yes first.
  --> no-ask.astac:5:5
  |
5 |     pay.send!("Fly.io", $240, "Invoice 4021")
  |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  = help: Put it inside ask: ask "…?" { pay.send!(…) }
```

## 7. Where Astac sits in LobstackOS

LobstackOS runs on a Linux kernel. The kernel and drivers stay in C and Rust, as they do on every modern system. Astac is the language for everything above that, which is the part that's actually Lobstack: agents, system services, connectors and automations. The checker turns Lobstack's approvals and receipts from an app feature into a guarantee that holds for every program on the machine.

## 8. What's next

Done since 0.1: it runs as WebAssembly in the Lobstack Code prototype, with syntax colouring, errors as you type and autocomplete. Web, calendar, code and model are in the language.

1. **0.3: tests in the file**, and structured asks: show the exact email or payment, and approve "this kind, up to $50, for a week".
2. **Real connectors** behind the same names: Gmail, Slack, Stripe, GitHub.
3. **Running other agents**, so Claude, Codex and Copilot run inside the same three rules.
4. **Packages and a formatter.**
