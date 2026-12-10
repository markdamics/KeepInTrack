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
- **Simple states**: *todo* → *doing* → *done*
- **Folder-aware**: run `kit` inside a repo and it opens that project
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
| ![The start screen with every project and the open bugs](docs/screenshots/start_page.png) | ![A project's tree of items and the details of the selected one](docs/screenshots/project_overview.png) |
| **Adding an item: pick its type** | **Tracking a folder as a new project** |
| ![Choosing the type of a new item](docs/screenshots/create_new_item.png) | ![The new project dialog](docs/screenshots/create_new_project.png) |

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
| `Space` | mark done / not done |
| `w` | mark doing / not doing |
| `J` / `K` | move down / up among siblings |
| `Tab` | next project |
| `Esc` | back to all projects |
| `?` | help |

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
change or take screenshots.

## License

[MIT](LICENSE)
