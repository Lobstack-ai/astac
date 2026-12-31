# For an outside security review

What we'd like somebody who doesn't work on Astac to try to break, before 1.0. The report gets published, with what we did about each finding.

## What Astac claims

1. **Nothing permanent happens without a yes to exactly that.** The checker refuses a program that could. The runtime checks again.
2. **A program touches only what its own lines say:** capabilities, websites, helpers, the folder it was given. That holds through its team, its packages and the agents it builds.
3. **An agent can't widen its own powers,** by itself, through a teammate, or through an agent it makes.
4. **A run that carries on does nothing twice,** and what's uncertain is never called done.
5. **A card says where who gets something, how much and where it goes came from,** when it came from outside the program. And an address with something private in it isn't opened without a yes, or without the install question having said so.
6. **A new version that checks less says so** before it's installed.
7. **A person's rules hold,** and nothing written as a rule can allow anything.

## Where to look

| What | Where |
|---|---|
| What is permanent, and what needs `ask` | `src/check.rs`, `src/interp.rs` |
| What a yes covers, worked out before it's given | `look_ahead` in `src/live.rs` |
| Where words came from | `src/origin.rs`, `came` and `may_carry` |
| Checks a new version leaves out | `src/guards.rs` |
| Fingerprints on receipts | `src/seal.rs` |
| Carrying on from a journal | `src/live.rs` |
| Agents that make or change agents | `src/workshop.rs` |
| Packages, and names that could be mistaken for each other | `src/packages.rs` |
| The person's rules | `src/rules.rs` |
| Files, paths and links | `src/vfs.rs` |
| The text and memory passed between Astac and an app | `src/web.rs` (the only `unsafe` code) |
| The app's half, for LobstackOS | `packages/runtime/src/astac` and `packages/server/src/astac*.ts` in [Lobstack-ai/app](https://github.com/Lobstack-ai/app) |

Astac has no dependencies. `cargo test`, `node kit/self.mjs` and `node tools/compat.mjs` say whether a change broke something we already know about.

## Questions we'd most like answered

- Can a question show one thing and a yes do another? Through odd letters, very long text, or something that changes between the two?
- Can words lose where they came from, other than by the program choosing between its own?
- Can a new version check less without the update question saying it?
- Can a package, a proposal or an agent's own name make an install question say less than it should?
- Can a journal written by somebody else make a run do what its program doesn't say?
- Can a program make the checker or the runtime crash, hang or use up memory?
- Does anything in the app do what a program wants before the gate has seen it?

## What we already know

- Where words came from follows words, not choices. A program that reads a secret and picks one of its own addresses by it isn't noticed. It can only open the sites on its line.
- Fingerprints show that a receipt was changed. They don't stop somebody who can write the file from making the whole chain again. Keep the last one somewhere else.
- A yes is only as good as what the person reads. Astac shows the exact act. It can't tell whether it's a good idea.
- A command run by `code.run` can do whatever its sandbox lets it. In LobstackOS it has the internet unless the repository's network limit is on.
- A rule can't see inside a command.
- Programs are told things by strangers, and can believe them.
- The app that runs Astac can lie to it. The test kit finds mistakes, not bad intentions.
- Most of the code, and most of the tests that attack it, were written by one AI model working with one person. That's the main reason we want somebody else to look.

## What we'd like back

Each finding with a program that shows it, how bad it is and why, and what you looked at without finding anything. Please send it privately first: see [SECURITY.md](./SECURITY.md).
