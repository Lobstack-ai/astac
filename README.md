<p align="center">
  <a href="https://www.lobstack.ai/docs/astac">
    <picture>
      <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/Lobstack-ai/astac/main/docs/banner-light.png">
      <img src="https://raw.githubusercontent.com/Lobstack-ai/astac/main/docs/banner-dark.png" alt="Astac. The language where agents have to ask." width="900">
    </picture>
  </a>
</p>

# Astac

The language of LobstackOS. An Astac program can't do anything that can't be undone (send email, move money, delete a file) until a person says yes, and everything it does leaves a receipt.

```
cargo build --release
./target/release/astac run examples/ledger.astc --folder examples/northwind
./target/release/astac test examples/agents/*.astc
./target/release/astac explain examples/agents/learner.astc
./target/release/astac help
cargo test
```

- `SPEC.md`: the language, its rules, and what's next.
- `src/guide.md`: the language on one page. `astac guide` prints it, and agents read it to write other agents.
- `examples/agents/`: seventeen agents with tests.
  - Everyday work: `triage`, `bills` (a list on one card), `month-end`, `newsroom` (a team), `price-watch`, `chaser`, `release-notes`.
  - Work in other apps: `unanswered` (Slack), `bug-details` (GitHub), `overdue` (Stripe), `notes-to-notion`, `bug-reports` (Linear).
  - Work with an agent outside the program: `announcer` (Claude writes, the program checks).
  - Agents that work on agents: `builder` makes them, `learner` improves itself, `coach` improves the others, `store-review` checks what people want to publish.
- `jobs/`: 60 jobs in plain words with hidden tests, to see which model writes the best Astac. `node tools/jobs.mjs --self` checks them. The twelve in `jobs/new/` were written after the guide, and `tools/models/` runs all of them on models from other companies.
- `examples/refused/`: programs the checker refuses on purpose, to show the rules.
- `HOSTS.md` and `kit/`: how to run Astac in your own app, a small app that does, and a test kit that says whether yours gets it right. Drafts.
- `PROMISE.md` and `compat/`: what 1.0 will promise, and the programs that hold us to it. `REVIEW.md` is for an outside security review.
- `editors/vscode/`: the VS Code extension. For other editors, `astac server` speaks the language server protocol.
- `std/`: the parts that come with Astac, written in Astac.
- `src/prelude.astc`: the capabilities LobstackOS gives every program.

## Where it stands

Version 0.11. The checker, the runtime, the receipts, the tests and the workshop all work, here and in the browser.

From the command line, mail, payments, websites, the calendar and code are files in the folder you give it, so every effect is safe to try. The model can be real: `--model "<command>"`. For everything else to be real, the program runs inside LobstackOS, which does each thing it asks for. See "Pretend and real" in `SPEC.md`.

To build the version for the browser, and the one that runs programs for real:

```
cargo build --release --target wasm32-unknown-unknown --lib && node tools/web-check.mjs && node tools/vscode.mjs && node tools/compat.mjs && node kit/self.mjs
cargo build --release --target wasm32-unknown-unknown --lib --features host && node tools/host-check.mjs
```

## Names

- Files end in `.astc`. Compressed game textures (ASTC) use the same ending, so an installer must ask before taking it over on a computer that already opens those.
- **Astac** is the language. **Astacor** is Lobstack's model. They are different things.

## Licence

[Apache-2.0](./LICENSE). The names are Lobstack's: see [TRADEMARKS.md](./TRADEMARKS.md). To help, start with [CONTRIBUTING.md](./CONTRIBUTING.md). Who decides, and how, is in [GOVERNANCE.md](./GOVERNANCE.md).
