# Security

## Reporting a vulnerability

Please report it privately, not in a public issue or pull request: **[Report a vulnerability](https://github.com/Lobstack-ai/astac/security/advisories/new)**. Include a program that shows it, if you can.

## What counts

Any program that gets past a rule:

- does something permanent that no person said yes to, or something other than what the question showed;
- reaches a file, website, app or capability it doesn't declare;
- goes over a limit;
- gives itself, or an agent it builds, more than it's allowed;
- hides what it does from `astac explain`, a receipt or an install question;
- crashes the checker, or makes it run forever.

## What doesn't

- **A program that does a bad job.** Passing the checker and its own tests doesn't make an agent good.
- **What a person says yes to.** The question shows the exact action. Whether to allow it is up to them.
- **What a website, app or model answers.** Programs are told things by strangers. The rules hold whatever they're told, but a program can still believe a lie.
- **The program running Astac.** The language says what it wants, and whoever runs it does the work. A mistake there belongs to that project. For the Lobstack app, report it [there](https://github.com/Lobstack-ai/app/security/advisories/new).
