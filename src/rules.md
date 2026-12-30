# Writing rules for a workspace in Astac

Rules hold every agent written in Astac in one workspace. A person sets them. A rule can only make things stricter: it refuses something, or has the person asked first. There is no way to allow anything.

```astac
rule "No email outside the company after 6 pm" {
  on mail.send(to)
  refuse when not all_at(to, "northwind.co") and clock.time() >= "18:00"
}

rule "Only Ledger pays, and never more than $500" {
  on pay.send(to, amount)
  refuse when who != "Ledger"
  refuse when amount > $500
}

rule "Ask before the payroll folder is opened" {
  on files.read(path)
  ask when path.lower().starts_with("payroll/")
}

rule "Nothing goes in #general" {
  on app slack.post_message(with)
  refuse when (with.text("channel_id") else "") == "C024BE91L"
}

rule "Nobody runs code" {
  on code
  refuse always
}
```

- The name says what the rule is for, in the person's words. It must say the same as the lines under it.
- `on` comes first, once. It names one action, with your own names for what it takes, in order. Leave out the ones at the end you don't need. Or it names a whole capability, like `on pay`, which has nothing to look at but `who` and the clock.
- What a rule can be about: `files.list(folder) files.read(path) files.exists(path) files.save(path, text) files.write(path, text) files.delete(path) mail.inbox mail.send(to, subject, body) pay.send(to, amount, note) web.read(address) web.send(address, text) calendar.events(day) calendar.add(title, day, time) calendar.invite(guest, title, day, time) calendar.remove(title, day) code.run(command) code.push(message) model.answer(question, about) notify.tell(text)`.
- A connected app is `on app slack.post_message(with)`, or `on app stripe` for all of it. `with` is `Data`, so what's in it needs an `else`.
- Then one or more lines: `refuse when …`, `ask when …`, `refuse always` or `ask always`. The strictest one wins, across all the rules.
- Every rule can use `who`, the installed agent's name, and `clock.time()` (`"18:30"`), `clock.today()` (`"2026-12-31"`) and `clock.weekday()` (`"Monday"`). Times and days compare as text: `clock.time() >= "18:00" or clock.time() < "08:00"`.
- `all_at(to, "northwind.co")` is true when every address in `to` is at that domain, and `all_at_any(to, ["northwind.co", "oak.com"])` when each is at one of those. Don't use `ends_with` for this: several people can be written in one `to`.
- A path comes tidied, so `./pay//a.txt` is `pay/a.txt` and a folder has no `/` at its end. Capitals stay as they were, so compare with `path.lower()`.
- What people type varies, so compare with `.lower()`. A list helps: `["a.com", "b.com"].contains(x)`.
- A longer condition can go in a function of its own, `fn late() -> Bool uses clock { … }`. It can use the clock and nothing else.
- Text, money, lists, `and`, `or`, `not` and comparisons are as in the rest of Astac. Conditions don't chain, and Money is written `$500`.
- A rule that can't be worked out counts as a refusal.
- Only rules and functions go here: no agents, no apps, no tests.
