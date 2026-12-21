# Lob 0.1: the language of LobstackOS

Lob is the language for writing agents and system services on LobstackOS. Most languages trust whatever the program does. Lob is built around one rule: a program can't do anything that can't be undone until a person says yes. Every action it takes also leaves a receipt.

The rule isn't a library or a setting. The checker enforces it before a program starts, and the runtime enforces it again while the program runs. A Lob program that would send money or email without asking doesn't run at all.

```lob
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

**Rule 2: things that can't be undone are marked with `!`.** Sending email, sending money, replacing a file and deleting a file are declared with a `!`, and the `!` has to be written at every call: `mail.send!(…)`. Anyone reading the code sees at a glance which lines are permanent.

**Rule 3: a `!` only runs after a yes.** A `!` call is only allowed inside `ask "question" { … }`. When the program reaches the ask, it stops and a person decides. If they say no, the block is skipped and the optional `else` runs. A function can be marked `!` too (`fn pay_rent!(…)`). It may then call `!` actions without asking itself, because whoever calls it has to ask. `main` can never be marked `!`.

On top of the three rules, an agent can declare `limit spend $500 per run`. The runtime refuses any payment that would go over the limit, even one a person approved.

## 2. Receipts

Every capability action is recorded: when it happened, which agent did it, what it did, and whether it was **Allowed** (nothing permanent), **You approved**, **Declined** or **Blocked**. `lob run` prints the receipts at the end, and `--receipts file.json` saves them. These are the same receipts the Lobstack app shows.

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

```lob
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

```lob
agent Inbox {
  uses mail, files, clock
  fn main() { … }
}
```

An agent is a named program with a `uses` line, an optional spend limit, and a `fn main()` to start from. Its functions get the agent's capabilities unless they list fewer. A function can never list more than the agent was given.

## 5. What LobstackOS provides (0.1)

| Capability | Actions |
|---|---|
| `files` | `list`, `read`, `exists`, `save` (makes a new file and never replaces one), `write!`, `delete!` |
| `mail` | `inbox() -> List[Email]`, `send!(to, subject, body)` |
| `pay` | `send!(to, amount, note)` |
| `clock` | `today()`, `time()` |

A program can only reach files inside the folder it was given (`--folder`). Paths like `../` and `/etc` are refused.

In 0.1, `mail` and `pay` run against that folder: the inbox is read from `mail/inbox/`, sent mail is written to `mail/sent/`, and payments are logged to `payments.txt`. That makes every effect visible and safe to try. The real connectors plug in behind the same names later, and programs won't change.

## 6. Tools

```
lob check agent.lob                     check without running
lob run agent.lob --folder ./northwind  run it, asking on the terminal
lob run agent.lob --yes / --no          answer every ask, for scripted runs
lob run agent.lob --receipts out.json   save the receipts
```

Error messages say what's wrong in plain words, point at the exact spot, and suggest the fix:

```
error: Sending money can't be undone, so a person has to say yes first.
  --> no-ask.lob:5:5
  |
5 |     pay.send!("Fly.io", $240, "Invoice 4021")
  |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  = help: Put it inside ask: ask "…?" { pay.send!(…) }
```

## 7. Where Lob sits in LobstackOS

LobstackOS runs on a Linux kernel. The kernel and drivers stay in C and Rust, as they do on every modern system. Lob is the language for everything above that, which is the part that's actually Lobstack: agents, system services, connectors and automations. The checker turns Lobstack's approvals and receipts from an app feature into a guarantee that holds for every program on the machine.

## 8. What's next

1. **Compile to WebAssembly.** Every agent then runs in its own sandbox and can only reach what its `uses` line grants, enforced by the OS as well as the language.
2. **Results instead of stopping.** Add `Result` and `?`, so a failed read or a declined payment can be handled instead of ending the run.
3. **Real connectors as capabilities.** Gmail, Slack, Stripe, GitHub and calendar, declared the same way as `mail` and `pay`.
4. **Structured asks.** Show the exact email or payment in the approval card, and let a person approve "this kind, up to $50, for a week".
5. **Packages, a formatter, and editor support** (syntax colouring and errors as you type).
6. **Running other agents.** `run "claude-code" with files("repo")`, so Claude, Codex and Copilot run inside the same three rules.
