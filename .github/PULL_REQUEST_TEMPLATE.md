<!-- Please read AGENTS.md first. Pull requests are reviewed and ported into the development branch with credit, not
merged into main directly. Everything from outside comes in off by default until it has been checked in game. -->

## What it fixes or adds

<!-- One thing per PR. Issue number if there is one: Fixes #123 -->

## Switch and default

<!-- LARP_... ; what it does when unset (must be the old path); the default you suggest and why -->

## How you tested it

<!-- Card, game build, settings, what you looked at. Screenshots / log lines with the switch on and off.
     Say "not run in game" if it wasn't. -->

## How to verify it

<!-- What to look at, where, and which log line shows it working -->

## Risks

<!-- Picture, crashes, memory, other cards -->

## Checklist

- [ ] `scripts\check.ps1` passes (clippy `-D warnings` + tests); `scripts\test-launcher.ps1` if the launcher changed
- [ ] New behaviour is behind a `LARP_*` switch and documented in README.md
- [ ] Game patches name the game build and check the original bytes before writing
- [ ] No game files, game data, replacement shaders, secrets or personal paths in the diff
- [ ] No network access, telemetry, uploads or paid add-on unlocks
- [ ] Code from other projects is GPL-3.0-compatible and credited here

## Credits

<!-- Anyone whose work this builds on -->
