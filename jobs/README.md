# Who writes good Astac?

60 jobs in plain words, each with tests the writer never sees. They show which model should write agents, and which parts of the language and its guide trip a writer up.

Each file is one job: the comment on top is the job, then an answer that works, then the hidden tests.

```
cargo build --release
node tools/jobs.mjs --self                      are the jobs themselves sound?
node tools/jobs.mjs --model "<command>"         ask a model
node tools/jobs.mjs --answers <folder>          mark answers already written
```

A writer gets `astac guide` and the job, and nothing else. **Right first time** means its first answer passed every hidden test. After that a model can be told what the checker and its own tests said, but never what the hidden tests are.

**These jobs are public, so a model may have been trained on them.** Treat a high mark from a model released after them with care, and never use them as practice for Astacor.

## Marks, December 26, 2026

Each model wrote all 60 in one sitting from the guide, with no checker and no second try. One run each, so a job or two either way means little.

| Writer | Right first time | Checked, with its own tests |
|---|---:|---:|
| Claude Opus | 60 of 60 | 60 |
| Claude Sonnet | 59 of 60 | 58 |
| Claude Haiku, new guide | 56 of 60 | 58 |
| Claude Haiku, first guide | 47 of 60 | 48 |

What the first round changed:

- The guide showed some `runs` lines without their quotes, and Haiku copied that ten times. It shows the quotes everywhere now.
- `for f in files.list("a") else [] { … }` works, and an `else` covers the whole chain before it: `files.list("a").sort() else []`.
- `field(text, "Total:")` works with or without the colon.
- Two answers were marked wrong for skipping a payment that would go over the limit. They were right, so the job's test was fixed.

The first three rows are marked with these changes in the language. Before them, Opus had 60, Sonnet 58 and Haiku 46. The language and the guide were improved on these same jobs, so new jobs would be a fairer test of the new guide.

Not tried yet: models from other companies, and Astacor.
