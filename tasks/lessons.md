# Lessons

- **A limit is a sum, and sums can wrap.** Use checked math for money, and treat an amount too big to add as over the limit.
- **Joining a path isn't checking it.** Follow links before deciding whether a path is inside the folder.
- **Ask whether a rule holds one step removed.** "Can't upgrade itself" was true until a teammate did it.
- **The question is the program's words.** Anything a person relies on has to come from the code instead.
- **Fuzz for longer than the first clean run.** 1,500 broken programs found nothing, and 150,000 found a crash.
- **A guide is tested by someone who has only the guide.** A small model's first tries showed what was missing.
- **Never build a key by gluing names together.** `pay` + `false` was also the name of another function, and it hid a payment from the approval card.
- **The checker and the runtime must look names up the same way.** Where they could differ, refuse the program.
- **One door to the disk.** Only `files` checked for links, so `mail` walked past it. Now every read and write goes through the same check.
- **Have someone else attack it.** The author's own tests passed while 14 holes were open.
- **Brandon, Dec 26: files end in `.astc`, not `.astac`.** The language is still Astac. `.astac/` is only the hidden folder where agents and notes are kept.
- **A rule is about a thing, not a spelling.** `./pay/x` and `Slack.slack_post_message` walked past rules written for `pay/x` and `slack.post_message`. Tidy a name once, in the one place that judges it.
- **Judge again after every wait.** A yes can come hours after the question. Check the clock and the rules after it, not only before.
- **What a test says must match the real thing.** A missing folder was a miss in tests and an empty list in the app, so an agent's own test passed and the agent was wrong.
- **Try it where it will really run.** Builder's programs were right first time. Running them for real is what showed that a question with nobody there was quietly answered no.
- **Old tests bring their own world.** A new version could define the very function its old tests check with. Anything only the tests use, and anything the old program imported, is looked up apart from the new version.
- **Keep names the way the checker does.** The linker's flat list of local names let a package reach a program's enum. Scopes open and close in one way, everywhere.
- **Cap every list a stranger can grow.** A 160 KB program made a 450 MB error message.
