# Lob

The language of LobstackOS. A Lob program can't do anything that can't be undone (send email, move money, delete a file) until a person says yes, and everything it does leaves a receipt.

```
cargo build --release
./target/release/lob run examples/hello.lob
./target/release/lob run examples/ledger.lob --folder examples/northwind
./target/release/lob check examples/refused/no-ask.lob
cargo test
```

- `SPEC.md`: the language, its three rules, and what's next.
- `examples/`: working programs (`hello`, `basics`, `ledger`, `inbox`, `pass-it-on`).
- `examples/refused/`: programs the checker refuses on purpose, to show the rules.
- `src/prelude.lob`: the capabilities LobstackOS gives every program, written in Lob.
