# AGENTS.md

Instructions for AI agents working in this repository.

## Required context for pinentry prompts

Before running any command that may invoke pinentry (`gpg`, `git` signing,
`ssh-add`, `pass`, …), run it through the wrapper and state the command and
its purpose:

```sh
scripts/pinentry-context --purpose "why this command runs" \
    [--conversation "conversation title"] -- <command>
```

This is compulsory in this project: the popup displays the command and
purpose, and users must be able to see what asked for their passphrase.
Attach the conversation title when one exists. If the wrapper is not
usable, set `PINENTRY_GPUI_AGENT_CMD`, `PINENTRY_GPUI_AGENT_PURPOSE` and
(optionally) `PINENTRY_GPUI_CONVERSATION` instead.

## Build and test

- Use `mise exec -- cargo …` for compiling commands (mbx build cache).
- `mise run test` runs the test suite.
- `mise run bundle` assembles the self-contained release tree.
- Never commit build output (`target/`, `dist/`, `packaging/aur/src|pkg`).
