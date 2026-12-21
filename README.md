## It's Gitu! - A Git porcelain *outside* of Emacs
[![CI](https://github.com/altsem/gitu/actions/workflows/ci.yml/badge.svg)](https://github.com/altsem/gitu/actions/workflows/ci.yml)
[![codecov](https://codecov.io/gh/altsem/gitu/graph/badge.svg?token=5YWPU7GWFW)](https://codecov.io/gh/altsem/gitu)

A terminal user interface for Git. Inspired by Magit.

<img style="width: 720px" src="vhs/rec.gif"/>

### Features
Gitu aims to implement many of the core features of Magit over time.
It should be familiar to any previous Magit users.\
Here's a list of so-far supported features:
- **Staging/Unstaging** _(file, hunk, line)_ 
- **Showing** _(view commits / open EDITOR at line)_
- **Branching** _(checkout, checkout new)_
- **Committing** _(commit, amend, fixup)_
- **Fetching**
- **Logging** _(current, other)_
- **Pulling / Pushing** _to/from configured upstream/pushDefault_
- **Rebasing** _(elsewhere, abort, continue, autosquash, interactive, progress display)_
- **Resetting** _(soft, mixed, hard)_
- **Reverting** _(commit)_
- **Stashing** _(save, pop, apply, drop)_

During a rebase, the status view shows remaining actions, the stopped commit (`stop`),
rewritten commits (`done`), and the base commit (`onto`). Select a commit and press
`Enter` to inspect its diff.

### Keybinds
Keybinds try mimic Magit, while staying Vim-like.
Press `C-x C-c` (Ctrl+x, then Ctrl+c) to quit without confirmation. `q` and `Esc`
close menus or return from a log or diff view. From the status view, they ask for
confirmation before quitting; press `y` to quit or `n` / `Esc` to cancel.

`Shift-Tab` cycles through expanded content, collapsed sections, file names only,
hunk headings, and expanded content again.
A help-menu can be shown by pressing the `h` key, or by configuring `general.always_show_help.enabled = true`


<img style="width: 720px" src="vhs/help.png"/>

On macOS, interactive sessions select the most recently used ASCII-capable keyboard
layout at startup, after returning from an external editor, and when the terminal
reports that it has regained focus. The startup input source is restored on exit.
Focus changes require a terminal (and, if used, multiplexer) that forwards focus
notifications. `--print` does not change the input source.

### Single-repository mode

`gitu --single-repo` keeps the initial repository and leaves opening, closing,
and switching repository buffers to the host editor. Log, diff, and blame views
still work. Press `q` from the main view to exit this session.

### Configuration
When emlite launches Gitu, `GITU_EMLITE` supplies the path to the running emlite
executable for opening files and jumping to diff lines. When Gitu runs inside
emlite's terminal buffer on Unix, `GITU_EMLITE_VISIT_DIR` routes those file
visits to a code window in the existing editor.

The environment variables `VISUAL`, `EDITOR` or `GIT_EDITOR` (checked in this order) dictate which editor Gitu will open. This means that e. g. commit messages will be opened in the `GIT_EDITOR` by Git, but if the user wishes to do edits to the actual files in a different editor, `VISUAL` or `EDITOR` can be set accordingly.

Configuration is also loaded from:
- Linux:   `~/.config/gitu/config.toml`
- macOS:   `~/.config/gitu/config.toml`
- Windows: `%USERPROFILE%\AppData\Roaming\gitu\config.toml`

, refer to the [default configuration](src/default_config.toml).

### Installing Gitu
Follow the install instructions: [Installing Gitu](docs/installing.md)\
Or install from your package manager:

[![Packaging status](https://repology.org/badge/vertical-allrepos/gitu.svg)](https://repology.org/project/gitu/versions)

### Contributing
PRs are welcome!
This may help to get you started: [Development & Tooling](docs/dev-tooling.md)
