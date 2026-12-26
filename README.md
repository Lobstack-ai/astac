# Astac

The language of LobstackOS. An Astac program can't do anything that can't be undone (send email, move money, delete a file) until a person says yes, and everything it does leaves a receipt.

```
cargo build --release
./target/release/astac run examples/hello.astac
./target/release/astac run examples/ledger.astac --folder examples/northwind
./target/release/astac check examples/refused/no-ask.astac
cargo test
```

- `SPEC.md`: the language, its three rules, and what's next.
- `examples/`: working programs (`hello`, `basics`, `ledger`, `inbox`, `pass-it-on`, `rates`, `planner`, `fixer`).
- `examples/refused/`: programs the checker refuses on purpose, to show the rules.
- `src/prelude.astac`: the capabilities LobstackOS gives every program, written in Astac.

## Where it stands

Version 0.2. It really runs: the checker, the runtime and the receipts all work, and it also builds to WebAssembly, which is how it runs inside the LobstackOS prototype.

What it reaches is still pretend. Mail, payments, websites, the calendar and code all read and write files in the folder you give it, so every effect is safe to try.

To build the version for the browser:

```
cargo build --release --target wasm32-unknown-unknown --lib
```

## Names

- Files end in `.astac`. ArcGIS Pro uses the same ending for map connections, so the Windows installer must not take it over when ArcGIS already has it.
- **Astac** is the language. **Astacor** is Lobstack's model. They are different things.

Copyright Lobstack Inc. Not open source yet.
