# Astac 0.3

Goal: a bigger language, more agents, and agents that can build and improve agents without weakening the three rules.

- [x] Fix first: the spend limit could wrap around, links could leave the folder, endless recursion and unclosed text crashed it
- [x] Language: enum, match, maps, break and continue, imports, raw text, more actions on lists and text
- [x] Tests in the file, in a made-up world
- [x] Teams, memory, notify
- [x] Workshop: guide, check, test, past, propose, install!
- [x] Commands: new, test, explain, guide, install, start, agents, history, restore, --json, --model, --give
- [x] Ten agents with tests, three more refused programs
- [x] Browser build checked in Node, with the same input format as before
- [x] A small model writes Astac from the guide alone
- [x] Outside review of the safety rules
- [x] LobstackOS prototype shows `allows` and `asker` on the approval card
- [x] Real connectors

# Astac 0.4: real

- [x] Files end in `.astc`
- [x] A run whose outside is real: say what's wanted, get the result, carry on (`step`)
- [x] Cards show exactly what a yes does
- [x] Payments a person allows ahead of time
- [x] `runs` lines become schedules (`cron`)
- [x] Builder with a live model: 5 of 5 programs right the first time
- [x] Astac as an engine in the app
- [x] The new cards in the LobstackOS prototype

# Astac 0.5: real work

- [x] Long runs: 5,000 actions in a fifth of a second
- [x] A run carries on after the app closes, and nothing permanent happens twice
- [x] Connected apps, matched with the real app at install
- [x] Start on mail, a new file, a new row, a changed page
- [x] `web.send!` in the app
- [x] Five agents for five apps
- [x] Licence, contributing, security and trademark notes

## Not tried for real yet
- [ ] A Resend inbox with mail in it
- [ ] Stripe's own server: `overdue.astc` is written from its documentation
- [ ] `calendar` in the app

# Astac 0.6: agents that prove they got better

- [x] Try a new version on runs that already happened
- [x] Coach offers a version only if it did better, and worse on none
- [x] Coach improves three agents with a live model, each better on runs it never saw (Claude Sonnet, December 27, 2026: 4 of 4 unseen runs better for each, none worse)
- [x] 60 jobs with hidden tests, to see which model writes the best Astac (`jobs/`)
- [ ] The same 60 with models from other companies, and Astacor
