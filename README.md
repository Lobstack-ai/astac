# Astac

The language of LobstackOS. An Astac program can't do anything that can't be undone (send email, move money, delete a file) until a person says yes, and everything it does leaves a receipt.

```
cargo build --release
./target/release/astac run examples/ledger.astac --folder examples/northwind
./target/release/astac test examples/agents/*.astac
./target/release/astac explain examples/agents/learner.astac
./target/release/astac help
cargo test
```

- `SPEC.md`: the language, its rules, and what's next.
- `src/guide.md`: the language on one page. `astac guide` prints it, and agents read it to write other agents.
- `examples/agents/`: ten agents with tests.
  - Everyday work: `triage`, `month-end`, `newsroom` (a team), `price-watch`, `chaser`, `release-notes`.
  - Agents that work on agents: `builder` makes them, `learner` improves itself, `coach` improves the others, `store-review` checks what people want to publish.
- `examples/refused/`: programs the checker refuses on purpose, to show the rules.
- `std/`: the parts that come with Astac, written in Astac.
- `src/prelude.astac`: the capabilities LobstackOS gives every program.

## Where it stands

Version 0.3. The checker, the runtime, the receipts, the tests and the workshop all work, here and in the browser.

What it reaches is still pretend. Mail, payments, websites, the calendar and code all read and write files in the folder you give it, so every effect is safe to try. The model can be real: `--model "<command>"` sends questions to any command that reads standard input.

To build the version for the browser:

```
cargo build --release --target wasm32-unknown-unknown --lib
node tools/web-check.mjs
```

## Names

- Files end in `.astac`. ArcGIS Pro uses the same ending for map connections, so the Windows installer must not take it over when ArcGIS already has it.
- **Astac** is the language. **Astacor** is Lobstack's model. They are different things.

Copyright Lobstack Inc. Not open source yet.
