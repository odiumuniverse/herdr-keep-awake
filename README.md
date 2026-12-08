# herdr-keep-awake

[![CI](https://github.com/odiumuniverse/herdr-keep-awake/actions/workflows/ci.yml/badge.svg)](https://github.com/odiumuniverse/herdr-keep-awake/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
![Platform](https://img.shields.io/badge/platform-macos-lightgrey)
![Rust](https://img.shields.io/badge/rust-stable-orange?logo=rust)

Keeps your Mac awake while any [herdr](https://herdr.dev) agent is working.
The screen still dims, the screensaver still starts and the Mac still locks:
only system sleep waits until the agents are done.

Claude Code holds its own `caffeinate` while it answers. This plugin does the
same for every agent herdr detects (Claude Code, Codex, OpenCode, Gemini, Pi
and the rest), for background tasks herdr counts as work, and for whole
sessions with several agents at once.

## How it works

herdr runs one command, `herdr-keep-awake sync`, when its server starts and on
every agent status change, closed pane, tab or workspace. The command reads
`herdr agent list`:

- some agent is `working`: it starts `caffeinate -i -w <herdr server pid>`,
  unless one is already running;
- no agent is `working`: it stops that `caffeinate`.

`-i` blocks idle system sleep and leaves the display alone. `-w` ends the
assertion with the herdr server, so a stopped or crashed server never leaves
the Mac awake. Hooks that fire together take a lock and agree on one holder.
An agent waiting for your answer (`blocked`), finished (`done`) or `idle` lets
the Mac sleep.

## Requirements

- macOS
- herdr `>= 0.9.5`
- Rust toolchain at install time (`cargo build --release` runs during
  `herdr plugin install`)

## Install

```sh
herdr plugin install odiumuniverse/herdr-keep-awake
```

It starts holding at the next agent status change. To check it:

```sh
pmset -g assertions | grep -A1 caffeinate
herdr plugin log list --plugin odiumuniverse.keep-awake
```

## Notes and tradeoffs

- **Closing the lid still sleeps.** macOS ignores `caffeinate -i` for a closed
  lid without an external display. Keeping a closed laptop running takes
  `sudo pmset -a disablesleep 1`, which this plugin does not do.
- **Disabling the plugin** stops the hooks, not a hold already taken: it ends
  with the herdr server, or stop it with `kill` on the `caffeinate -i -w`
  process.
- **The status comes from herdr.** If herdr reports an agent as `working` by
  mistake, the Mac stays awake until the status changes.

## Development

```sh
cargo test     # 8 integration tests: the built binary, a stub herdr CLI and a stub caffeinate
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
```
