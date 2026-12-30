# The 1.0 promise

A draft. It starts with Astac 1.0. Until then a version can still change how something works, and the release says so.

**A program that works in 1.0 keeps working, and keeps meaning the same, in every 1.x.**

## What that covers

1. **Programs.** One that the checker accepts is still accepted, and does the same with the same answers.
2. **What a person was told.** What an agent can touch, what it asks first and its limits are worked out the same way. An installed agent never gains anything because Astac was updated.
3. **Refusals.** A program refused because it breaks one of the three rules stays refused.
4. **Runs.** One that waits for an answer when Astac is updated can carry on after it.
5. **Apps.** What an app and Astac say to each other in [HOSTS.md](./HOSTS.md) stays. New things can be added next to it, so an app has to leave alone what it doesn't know.
6. **Rules and packages.** A person's rules mean the same, and a package's version never changes.

## What it doesn't cover

- **The words.** Error messages, explanations and the guide can get better. Don't read them with a program. `--json` is for that.
- **How fast it is,** and exactly how much a program can use before Astac stops it. A program well inside a limit stays inside it.
- **The layout.** `astac format` can change its mind about spaces, never about anything else.
- **What a model, website or app answers.**
- **Security holes.** If a program gets past one of the three rules, that is closed at once, even if a program relied on it. The release says what stopped working and why.
- **Anything called a draft.**

## How it's kept

`compat/` holds programs, what each one could do, and runs with every answer they got. `node tools/compat.mjs` goes through all of them with the build it's given. Files are only ever added there. A change that needs one of them changed can't go into a 1.x.

At 1.0, everything in `compat/` is what 1.0 does.

## When something has to go

It keeps working for all of 1.x, and `astac check` says what to write in its place. It can only be taken out in 2.0, and 2.0 has to be able to run 1.x programs as they were, because people have agents they can't rewrite.
