# Contributing to Meridian

Thanks for helping. Meridian is young: the most useful contributions are bug
reports with steps to reproduce, measurements from real hardware, and small,
focused fixes.

## Getting started

1. Read [README.md](README.md) for what Meridian does and how to run it.
2. Read [AGENTS.md](AGENTS.md): build and test commands, the code map, and
   the rules every change follows. It is written for AI agents, but it is
   the shortest accurate guide for people too.
3. Look at the open issues; `P0` and `P1` labels mark the most important
   work. [STABILIZATION.md](STABILIZATION.md) lists what is still broken.

## Making a change

- Fork, create a branch, and open a pull request against `main`. `main` only
  accepts pull requests; they are merged with a merge commit.
- One topic per pull request. Keep it small.
- `cargo test --all` and `cargo clippy --all-targets` must pass.
- In the description, say what you tested and how, and what you could not
  test (with the command that would verify it).
- Performance-sensitive changes include before/after numbers (see the
  scripts in `scripts/`).

## Using AI

You are welcome to use AI tools (Claude Code, Codex, Copilot, Cursor, or any
other) to write code, tests or docs for Meridian. The repository is set up for
it:

- **[AGENTS.md](AGENTS.md)** holds the instructions agents read: commands,
  architecture, rules. Most tools pick it up automatically.
- **[CLAUDE.md](CLAUDE.md)** points Claude Code to the same file.
- The compositor has test hooks an agent can drive without a person at the
  screen: synthetic input and screenshots over the IPC socket, statistics,
  and scripts that print PASS/FAIL. See "Build and test" in AGENTS.md.

What we ask:

- **You are the author.** You submit it, so you have read it, you understand
  it, and you can answer questions about it in review.
- **Run it.** AI output that was never built or tested will be closed. Say
  in the pull request what you ran.
- **Say that AI was used**, in the pull request description (one line is
  enough, for example "Written with Claude Code; reviewed and tested by me").
  A `Co-Authored-By` line in the commit is fine too.
- **No copied code.** Agents sometimes reproduce code from other projects.
  Meridian is MIT OR Apache-2.0 and must not contain code from GPL projects
  such as COSMIC or niri; see [REFERENCE.md](REFERENCE.md).
- **Keep it small.** Large AI-generated rewrites are hard to review and will
  be asked to split up.
- Do not paste secrets, private logs or other people's data into an AI tool
  when working on Meridian issues.

## Reporting bugs

Include your hardware (GPU, monitors), how you started Meridian (login manager,
TTY, or nested), and the logs: `~/.local/state/meridian/session.log` and any
`panic-*.log` next to it. `meridian-doctor` prints a PASS/FAIL check of the
session's services that is useful to attach.

## License

Meridian is licensed under either of the Apache License, Version 2.0
([LICENSE-APACHE](LICENSE-APACHE)) or the MIT license
([LICENSE-MIT](LICENSE-MIT)), at your option.

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in Meridian by you, as defined in the Apache-2.0
license, shall be dual licensed as above, without any additional terms or
conditions.
