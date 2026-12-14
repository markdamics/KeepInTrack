# KeepInTrack

`kit`: a terminal to-do tree per project (Rust 2024, ratatui). One JSON file per project in
the data folder; no network, no accounts.

## Commands

```sh
make check        # fmt --check, clippy -D warnings, tests: run before calling work done
make test         # cargo test (unit tests + UI snapshot tests)
make snapshots    # accept changed UI snapshots (INSTA_UPDATE=always), then read the diff
make demo         # kit --demo: made-up projects in a throwaway folder
make screenshots  # PNGs for the README (needs Pillow)
```

Never point a test or a manual run at the real data folder: use `kit --demo`, or set
`KIT_DATA_DIR` to a temporary folder.

## Map

| File | What it holds |
|---|---|
| `src/main.rs` | arguments; runs a `cli` command, or the app loop (polls every 2s for outside changes) |
| `src/model.rs` | `Project`, `Item`, `Kind`, `Status`; tree operations (`reparent`, `next_item`, `to_markdown`); `now()` |
| `src/store.rs` | loading and saving files; refuses to overwrite a file changed by someone else (`Conflict`); `UiState` |
| `src/app.rs` | app state and every key; undo, search, hide done, sync with outside changes |
| `src/ui.rs` | drawing; ASCII or Unicode lines (`set_unicode`); progress bars; drawing the effects |
| `src/anim.rs` | animations: `Effect`s with a start and a length; `App::animate_change` picks them from a before/after diff |
| `src/cli.rs` | `kit list/add/done/...`; the operations shared with MCP; JSON shapes |
| `src/remind.rs` | reminders: reading times (`parse_when`), sending due ones once, the `--install` timer |
| `src/mcp.rs` | `kit mcp`: the same operations as MCP tools over stdio |
| `src/terminal.rs` | `t` on the start screen: picks and opens a terminal window, or a shell in place |
| `src/picker.rs`, `src/textarea.rs` | the folder browser and the text fields |
| `src/demo.rs` | the demo projects, also used by tests and screenshots |
| `src/ui_tests.rs` | snapshot tests of the screens (`src/snapshots/*.snap`) |
| `src/docs.rs` | dumps screens for `docs/render_screenshots.py` |

## Rules

- **Colours**: only the terminal's default colours, the 8 ANSI colours, and bold/dim/reverse/
  underline. Never an RGB value or a background colour: the app must follow any theme.
- **Lines**: draw through the `Glyphs` in `ui.rs` (`g()`, `rule()`, `box_chars`, `hsep`), never
  literal `+-|`, so `--unicode` keeps working.
- **Time**: call `model::now()`, not `Local::now()`, so tests can fix the clock.
- **Saving**: every change goes through `App::save` (app) or `Ctx::mutate` (cli/mcp); both
  handle `Conflict`. In the app, call `self.checkpoint("...")` before a change so `u` undoes it.
- **Animations**: under a second, never block a key, ANSI colours only, and nothing may
  depend on them having run. They are off in tests unless a test turns them on and fixes
  the clock (`anim::set_enabled`, `anim::fix_clock`; see the end of `ui_tests.rs`).
- **File format**: new fields on `Project`/`Item` need `#[serde(default)]`, so older files load.
- **UI changes**: update the snapshots and read the diff; update the help popup (`draw_help`),
  the footer hints, and the README's key table together.
- **Words**: user-facing text is short and plain ("Delete project 'x'? y/n"), no jargon.

## Using kit while working on kit

Track work in this repo with kit itself: `kit init` once here, then `kit next`,
`kit doing ID`, `kit note ID TEXT`, `kit done ID`. Or register the MCP server:
`claude mcp add kit -- kit mcp`.
