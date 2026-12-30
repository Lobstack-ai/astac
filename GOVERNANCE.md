# How Astac is run

Astac was made at Lobstack, and Lobstack looks after it today. This page says who decides, how to change the language, and what has to happen before that moves to a foundation of its own.

## Who decides

- **Brandon Crenshaw**, Lobstack's founder, has the last word for now.
- **Small fixes** are merged when the tests pass and a maintainer agrees.
- **Changes to the language** need a proposal first. See below.

As more people contribute regularly, they'll be asked to become maintainers, whoever they work for.

## Three rules that don't bend

1. A permanent action happens only after a person says yes to it.
2. A program can touch only what its own lines say.
3. An agent can improve how it works, never what it's allowed to touch.

A proposal that breaks one of these is turned down, however useful it is. The details of what counts are in [SPEC.md](./SPEC.md).

## Proposing a change to the language

Open an issue and say:

1. **What someone can't write today**, with the program they wish they could write.
2. **How it would look**, and what the error says when somebody gets it wrong.
3. **What it does to the three rules**, and to what people see before they install an agent.
4. **What stops working**, if anything.

It stays open for at least 14 days so others can answer. The decision and the reason are written in the issue.

## Versions

Until 1.0, a new version may change how something works, and the release says so. From 1.0 on, a program that works keeps working. [PROMISE.md](./PROMISE.md) says what that covers.

## The Astac Foundation

We plan to hand Astac to a non-profit of its own, the Astac Foundation. It would own the name, this repository and the spec, and no single company, Lobstack included, would control it.

It makes sense to form it once people outside Lobstack depend on Astac. We're waiting for three things:

- three people outside Lobstack who contribute regularly
- two organizations outside Lobstack that use it for real work
- a second app, not made by Lobstack, that runs Astac programs

This is a plan, not a promise about dates. Until then, the names are Lobstack's: see [TRADEMARKS.md](./TRADEMARKS.md).
