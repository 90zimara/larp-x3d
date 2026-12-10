# AGENTS.md

How to report problems and send changes to larp-dilih. This file is for people and for AI coding agents working
for them: follow it when you open an issue or a pull request.

larp-dilih is a compatibility layer that runs an Xbox Series title on Windows from files the player supplies.
**This repository holds no game files, and nothing you send may contain any**: no executables, archives, shaders,
tables or assets taken from the game, and no paid add-on unlocks.

## Before anything

- Read `README.md` (settings, troubleshooting), `docs/SWITCHES.md` (switches, building) and `ISSUES.md` (known
  problems with workarounds).
- Search the open and closed issues first. If yours is there, add your details to it instead of opening a new one.
- Use the newest release. Older versions are not fixed; say which version you run if you can't update.

## Opening an issue

One problem per issue. Give it a title that says what you see, e.g. "Water flickers at night with DLSS RR".

Include:

1. **Version**: the launcher's title bar or `BUILD.txt` (e.g. 1.3).
2. **Your PC**: graphics card and its memory, CPU, RAM, Windows version, display resolution and refresh rate.
3. **Your log and settings**: the easiest way is the launcher's **Save a bug report** button. It makes one zip on
   your Desktop with your newest log, your settings and your PC's details (your Windows user name removed, no saves
   or game files). Attach that zip. Without the button: the newest `larp-*.log` from the launcher's logs folder.
4. **What happens and when**: steps to make it happen, how often, and what you expected instead.
5. **A screenshot or short video** for anything you can see.
6. **What you already tried**: settings changed, switches added under Further switches, a fresh `cache` folder.

Please don't:

- paste a whole log into the text (attach it);
- edit the log or settings before sending them;
- post game files, save files from other people, or links to game downloads.

### For AI agents filing issues

- Line 1 of the log lists the switches the run started with. Read the launch settings from **line 1 only**; later
  lines that mention a switch name are messages, not settings.
- Quote the exact log lines that show the problem (with their timestamps), not a paraphrase.
- Don't guess a cause and state it as fact. Say what the log shows and what you think it means separately.

### Labels

Maintainers set labels. What they mean:

| Label | Meaning |
|---|---|
| `bug`, `enhancement`, `question` | the kind of issue (`question`: waiting for the reporter) |
| `area: rendering`, `area: shaders`, `area: input`, `area: audio`, `area: launcher`, `area: speed`, `area: memory` | where it is |
| `crash` | the game closes or the graphics card resets |
| `needs-game-test` | a fix exists or is planned, and it needs to be checked in game |
| `fixed-next` | fixed in the next release; the issue says the version and a workaround until then |

Issues are closed when the fix ships and is confirmed, or when the reporter doesn't answer a question for a while.

## Sending a pull request

`main` only receives each release's source, so **pull requests are not merged into it directly**. Maintainers
review your change, port it into the development branch with credit (CREDITS.md and the changelog name you and
your PR), and close the PR with a link to where it landed. A good PR makes that easy.

Every change from outside is checked before it is turned on for everyone:

1. it comes in **off by default**, behind its own switch;
2. a maintainer (or a second agent) reviews the code;
3. clippy and all tests pass (see below);
4. it is run in game with the switch on and off, with screenshots and logs.

Only then is it turned on by default. You can speed this up by doing the same checks yourself and writing down
the results.

### What a good pull request looks like

- **Small and about one thing.** Several unrelated fixes belong in several PRs.
- **Based on the newest release** (the newest tag), and rebased when a new one comes out.
- **Behind a switch**: a new behaviour reads a `LARP_*` environment variable (documented in `docs/SWITCHES.md`'s switch
  tables) and leaves the old path byte for byte when it is unset. Say what the default should be and why.
- **Game patches check what they patch.** A patch of the game's code or data names the game build it is for
  (1.0.2.1 today), checks the original bytes at the address before writing, and refuses with a log line if they
  differ. Never patch blind.
- **No game data in git**: no RVA tables copied out of the game beyond what the patch needs, no shader sources taken
  from the game, no assets. Replacement shaders are kept out of this repository; describe them in the PR instead.
- **Logs**: a state change logs one INFO line; something going wrong logs a WARN; nothing logs per frame.
- **No network access, telemetry, uploads, or paid add-on unlocks.**
- **Licence**: your code must be GPL-3.0-or-later compatible. Code from another project needs its licence and
  author named in the PR.
- **Files stay small**: `crates/larp-gpu/src/host.rs` is held under 640 KiB by the pre-commit check; put new code in
  new files.

### Checks to run before you open it

```powershell
scripts\check.ps1            # clippy with warnings as errors (-D warnings), then all tests
scripts\test-launcher.ps1    # when you touch the launcher
```

The pre-commit hook (`cargo xtask policy --staged`) rejects game data and oversized files; don't bypass it
(`--no-verify`).

### What to write in the PR

- **What it fixes or adds**, with the issue number if there is one.
- **The switch** and its suggested default.
- **How you tested it**: card, game build, settings, what you looked at, with screenshots or log lines from a run
  with the switch on and off. "Builds" is not enough for a change players see.
- **How to verify it**: what a maintainer should look at, where, and which log line shows it working.
- **Risks**: what could go wrong (picture, crashes, memory, other cards).
- **Credits**: anyone whose work it builds on.

### For AI agents writing pull requests

- Work on a branch. Never force-push someone else's branch. Stage files by name, not `git add -A`.
- Don't commit anything from the game's folder, caches, logs with personal paths, or secrets.
- Don't claim a change was tested in game unless it was; say "not run in game" when it wasn't.
- Keep the changelog entry plain: what the player sees, then the switch. No other games' or projects' names in the
  changelog (CREDITS.md is where sources are named).
- Run `scripts\check.ps1` and paste the summary (tests passed / failed) in the PR.
