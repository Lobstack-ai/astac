# Contributing to Astac

Thanks for looking. Astac is licensed under [Apache-2.0](./LICENSE), and contributions come in under the same licence. Please also read the [code of conduct](./CODE_OF_CONDUCT.md). Security problems don't go in issues: see [SECURITY.md](./SECURITY.md).

## Before you start

- **Bugs and small fixes:** open a pull request.
- **Anything that changes the language:** open an issue first. [GOVERNANCE.md](./GOVERNANCE.md) says what goes in it. A language is easy to add to and hard to take away from.

## The rules a change can't break

1. A permanent action (`!`) happens only after a person says yes to it.
2. A program can touch only what its `uses`, `sites` and `limit` lines say.
3. An agent can improve how it works, never what it's allowed to touch.

The checker enforces these before a program runs and the runtime enforces them again. A change to one usually needs the same change to the other, and a test that fails without it. Programs that must be refused are in `examples/refused/`.

Two more things we hold to:

- **No dependencies.** `Cargo.toml` has none, so there is nothing to audit but this repository.
- **Plain words.** Error messages say what's wrong, point at the spot and suggest the fix. People who have never programmed read them.

## Checking your work

You need Rust 1.85 or later, and Node 22 for the browser checks.

```
cargo test
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown --lib && node tools/web-check.mjs
cargo build --release --target wasm32-unknown-unknown --lib --features host && node tools/host-check.mjs
```

If you add an action, add it to `src/guide.md` too. A test checks that the guide names every one.

## Sign-off

Sign off each commit with `git commit -s`. That certifies the [Developer Certificate of Origin](https://developercertificate.org/): you wrote the change, or have the right to submit it. There is no CLA.
