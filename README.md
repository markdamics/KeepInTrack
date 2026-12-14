<div align="center">

<h1>KeepInTrack</h1>

<p><b>A to-do tree for every project, right in your terminal.</b></p>

[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-orange?logo=rust)](https://www.rust-lang.org)
[![Rust edition 2024](https://img.shields.io/badge/edition-2024-orange)](https://doc.rust-lang.org/edition-guide/rust-2024/)
[![TUI: ratatui](https://img.shields.io/badge/TUI-ratatui-blueviolet)](https://ratatui.rs)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)

<!-- Record docs/demo.gif with `vhs docs/demo.tape`, then swap it in for the screenshot below. -->
<img src="docs/screenshots/project_overview.png" alt="A project's tree of items and the details of the selected one" width="800">

</div>

No web app, no account, no sync service: just your projects' bugs, features and
tasks, living next to your code.

- **Tree of items**: bugs, features, tasks, chores and notes, each with notes and sub-items
- **Simple states**: *todo* → *doing* → *done*, plus pins for what matters most
- **Folder-aware**: run `kit` inside a repo and it opens that project
- **Search, hide done, undo**: `/`, `H` and `u` in the app
- **Scriptable and agent-ready**: `kit add`, `kit done 12`, `kit next --json`, and an MCP
  server so coding agents can work from the same list as you
- **Uses your terminal theme**: only default and ANSI colours, so it fits any theme
- **Plain JSON**: one file per project, easy to back up, read or sync

## Quick start

You need Rust 1.85 or newer ([rustup](https://rustup.rs) is the easiest way to get it).

```sh
git clone https://github.com/markdamics/KeepInTrack.git
cd KeepInTrack
cargo install --path .
kit --demo
```

`kit --demo` opens KeepInTrack with four made-up projects. Change anything you
like: the demo runs in a throwaway folder that is deleted when you quit, and
your own projects are never touched.

## Screenshots

| Start screen | Project view |
|---|---|
| ![The start screen with every project and the open bugs](docs/screenshots/start_page_0.3.1.png) | ![A project's tree of items and the details of the selected one](docs/screenshots/project_overview_0.3.1.png) |
| **Adding an item: pick its type** | **Tracking a folder as a new project** |
| ![Choosing the type of a new item](docs/screenshots/create_new_item_0.3.1.png) | ![The new project dialog](docs/screenshots/create_new_project_0.3.1.png) |

## Use

```sh
kit
```

- Run inside a project's folder (or any folder below it) to open that project.
- Run anywhere else for the start screen with every project. Press `n` there to
  track the current folder as a new project, or press `Ctrl+O` in that dialog to
  browse for another folder (arrows to move, Enter to open, Tab to pick, type to
  filter).
- Press `?` in the app for every key.

### Main keys

| Key | In a project |
|---|---|
| `j` `k` / arrows | move the selection |
| `Enter` / `h` `l` | fold or unfold sub-items |
| `a` / `s` | add an item / a sub-item |
| `e` | edit title and notes |
| `T` | change the type |
| `Space` | mark done / not done |
| `w` | mark doing / not doing |
| `p` | pin / unpin |
| `r` | remind me: a desktop notification at a time (`in 2h`, `fri 14:00`) |
| `/` | search titles and notes (`#12` finds an item by id) |
| `H` | hide / show done items |
| `t` | open a terminal in the project's folder (also on the start screen) |
| `u` | undo the last change |
| `J` / `K` | move down / up among siblings |
| `>` / `<` | indent under the item above / outdent next to its parent |
| `Tab` | next project |
| `Esc` | clear the search, or back to all projects |
| `?` | help |

On the start screen, `j` `k` go through the items in progress and the open bugs of every
project, and `Enter` opens one.

`t` opens a new terminal window in the project's folder: the terminal kit runs in if it
can tell, else `$TERMINAL`, else the first one it finds installed (`KIT_TERMINAL="kitty --single-instance"` picks one, with options).
With no desktop to open a window on, as over ssh, `t` opens your shell in place of kit
instead, and `exit` brings you back.

Every item has a number, like `#12`, that never changes. Use it to refer to the item in
commits (`Fixes kit#12`), in commands, or when talking to an agent.

Run `kit --unicode` (or set `KIT_UNICODE=1`) to draw lines with box characters instead of
ASCII.

Changes are animated, briefly and without getting in the way: a band of colour runs
across a row you mark done (green), doing (yellow) or add (cyan), progress bars glide to
their new value, and sparkles mark a parent whose sub-items are all done or a project at
100%. `kit --no-animations` (or `KIT_ANIMATIONS=0`) turns them off.

## Commands

Everything the app does to items also works from the shell, on the project of the current
folder (or `-p NAME`):

```sh
kit init                               # track this folder
kit add bug "Login fails on empty password" --notes "seen on staging"
kit add task "Reproduce" --under 1     # a sub-item of #1
kit doing 2                            # done, doing, todo
kit note 2 "only with SSO accounts"
kit list --open                        # the tree, without finished items
kit show 1                             # one item, its notes and sub-items
kit next                               # what to work on next
kit remind 2 tomorrow 9:00             # a desktop notification then
kit export > TODO.md                   # a Markdown checklist
```

`list`, `show`, `next`, `add` and `projects` take `--json`. See `kit --help` for the rest.
The app picks up changes made this way within two seconds, and never overwrites them.

## Reminders

Press `r` on an item (or run `kit remind ID WHEN`) to get a desktop notification about it.
Times read like `in 30m`, `in 2h`, `17:00`, `tomorrow 9am`, `fri 14:00` or
`2026-12-20 14:00`; an empty time removes the reminder. Items with one show `@ fri 14:00`,
and `@ due` once it has gone off; nothing is sent for items that are done.

The app sends reminders while it is open. To get them when it is closed, run once:

```sh
kit remind --install      # a timer runs `kit remind --check` every minute
kit remind --uninstall    # and removes it
```

That is a systemd user timer on Linux, a launchd agent on macOS and a scheduled task on
Windows. `kit remind` lists every reminder in all your projects.

## With coding agents

Agents can read and update the same list as you, so their work shows up in your tree.

**Claude Code and other MCP clients**: register kit's MCP server, which runs in the
project's folder:

```sh
claude mcp add kit -- kit mcp
```

The agent then gets tools such as `next_item`, `add_item`, `update_item` and `add_note`.

**Any agent with a shell** can use the commands above. A line like this in your
`CLAUDE.md` or `AGENTS.md` is enough:

```md
Track work with `kit` (see `kit --help`): start with `kit next`, mark items `kit doing ID`
and `kit done ID`, add sub-items for the steps of bigger work, and note findings with
`kit note ID TEXT`.
```

## Install details

`cargo install --path .` puts `kit` in `~/.cargo/bin`, which rustup adds to your
`PATH`.

<details>
<summary><b>Linux</b></summary>

To install into `~/.local/bin` instead:

```sh
cargo install --path . --root ~/.local
```

Make sure `~/.local/bin` is on your `PATH`.

</details>

<details>
<summary><b>macOS</b></summary>

```sh
cargo install --path .   # puts `kit` in ~/.cargo/bin
```

The `--root ~/.local` form from the Linux steps works too, but `~/.local/bin` is
not on the macOS `PATH` by default.

</details>

<details>
<summary><b>Windows</b></summary>

In PowerShell or Command Prompt:

```powershell
cargo install --path .   # puts kit.exe in %USERPROFILE%\.cargo\bin
```

Run `kit` in [Windows Terminal](https://aka.ms/terminal) for the best colours
and key handling; the old console window may not show everything correctly.

</details>

> [!NOTE]
> KeepInTrack is developed and tested on Linux. Its dependencies support macOS
> and Windows, but those platforms are not tested yet; please open an issue if
> something doesn't work.

## Data

All data lives in the `KeepInTrack` folder, one JSON file per project
(its name, its folder on this machine and its items):

| Platform | Folder |
|---|---|
| Linux | `~/.local/share/KeepInTrack/projects/` |
| macOS | `~/Library/Application Support/KeepInTrack/projects/` |
| Windows | `%APPDATA%\KeepInTrack\projects\` |
| Any | the folder in `$KIT_DATA_DIR` (`%KIT_DATA_DIR%` on Windows), if set |

`kit --data-dir` prints the folder in use.

## Contributing

Issues and pull requests are welcome. `kit --demo` is the easiest way to try a
change. `make check` runs what CI runs (format, clippy, tests); the tests include
snapshots of every screen, so `make snapshots` updates them after a UI change.
`make screenshots` remakes the PNGs in `docs/screenshots/` (it needs Pillow).
[CLAUDE.md](CLAUDE.md) has the project's map and rules, for people and agents alike.

## License

[MIT](LICENSE)
