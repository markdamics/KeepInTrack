//! KeepInTrack: a terminal to-do tree for your projects. Run it as `kit`.

mod app;
mod demo;
mod model;
mod picker;
mod store;
mod textarea;
mod ui;

#[cfg(test)]
mod docs;

use std::time::Duration;

use anyhow::{Result, bail};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyEventKind};

use app::App;
use store::Store;

const HELP: &str = "\
kit - keep in track of your projects' bugs, features and tasks

Usage: kit [-demo | --help | --version | --data-dir]

Run it from a project's folder to open that project, or from anywhere else
to see all your projects.

  -demo, --demo  try it out with made-up projects; nothing is saved, and
                 your own projects are not touched

Data lives in one JSON file per project, in the KeepInTrack folder:
  $KIT_DATA_DIR if set, else ~/.local/share/KeepInTrack (on Linux).

Press ? in the app for its keys.";

fn main() -> Result<()> {
    let mut demo = None;
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("-demo" | "--demo") => demo = Some(demo::Demo::create()?),
        Some("-h" | "--help") => {
            println!("{HELP}");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("kit {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--data-dir") => {
            println!("{}", Store::open()?.dir().display());
            return Ok(());
        }
        Some(other) => bail!("unknown argument '{other}'; see kit --help"),
    }

    let (store, cwd) = match &demo {
        Some(d) => {
            // The demo's folder stands in for the home folder, so its paths read ~/code/...
            // SAFETY: no other thread is running yet.
            unsafe { std::env::set_var("HOME", d.home()) };
            (Store::at(d.data())?, d.home())
        }
        None => {
            let cwd = std::env::current_dir()?;
            (Store::open()?, cwd.canonicalize().unwrap_or(cwd))
        }
    };
    let mut app = App::new(store, cwd)?;

    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &mut app);
    ratatui::restore();
    if demo.is_some() {
        println!("That was the demo: nothing was saved. Run kit to track your own projects.");
    }
    result
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    while !app.quit {
        terminal.draw(|f| ui::draw(f, app))?;
        // Wake now and then so "edited 2 minutes ago" stays true.
        if event::poll(Duration::from_secs(30))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            app.on_key(key);
        }
    }
    Ok(())
}
