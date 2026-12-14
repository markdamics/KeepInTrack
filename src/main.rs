//! KeepInTrack: a terminal to-do tree for your projects. Run it as `kit`.

mod anim;
mod app;
mod cli;
mod demo;
mod mcp;
mod model;
mod picker;
mod remind;
mod store;
mod terminal;
mod textarea;
mod ui;

#[cfg(test)]
mod docs;
#[cfg(test)]
mod ui_tests;

use std::ffi::OsString;
use std::time::Duration;

use anyhow::{Result, bail};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyEventKind};

use app::App;
use store::Store;

const HELP: &str = "\
kit - keep in track of your projects' bugs, features and tasks

Usage: kit [--demo] [--unicode]     open the app
       kit COMMAND [ARGS]           see or change items without the app
       kit --help | --version | --data-dir

Run it from a project's folder to open that project, or from anywhere else
to see all your projects.

  --demo      try it out with made-up projects; nothing is saved, and
              your own projects are not touched
  --unicode   draw lines with box characters (or set KIT_UNICODE=1)
  --no-animations
              no moving bars, sweeps or sparkles (or set KIT_ANIMATIONS=0)

Data lives in one JSON file per project, in the KeepInTrack folder:
  $KIT_DATA_DIR if set, else ~/.local/share/KeepInTrack (on Linux).

Press ? in the app for its keys.
";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(cmd) = args.first().filter(|a| cli::COMMANDS.contains(&a.as_str())) {
        let cwd = std::env::current_dir()?;
        let cwd = model::canonical(&cwd).unwrap_or(cwd);
        return cli::run(cmd, &args[1..], Store::open()?, cwd);
    }

    let mut demo = None;
    let mut unicode = std::env::var("KIT_UNICODE").is_ok_and(|v| !v.is_empty() && v != "0");
    let mut animations = std::env::var("KIT_ANIMATIONS").map_or(true, |v| v != "0" && v != "off");
    for a in &args {
        match a.as_str() {
            "-demo" | "--demo" => demo = Some(demo::Demo::create()?),
            "--unicode" => unicode = true,
            "--ascii" => unicode = false,
            "--no-animations" => animations = false,
            "-h" | "--help" | "help" => {
                println!("{HELP}\n{}", cli::HELP);
                return Ok(());
            }
            "-V" | "--version" => {
                println!("kit {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--data-dir" => {
                println!("{}", Store::open()?.dir().display());
                return Ok(());
            }
            other => bail!("unknown argument '{other}'; see kit --help"),
        }
    }
    ui::set_unicode(unicode);
    anim::set_enabled(animations);

    // A shell opened from the app gets the real home folder, even in the demo.
    let home = std::env::var_os("HOME");
    let (store, cwd) = match &demo {
        Some(d) => {
            // The demo's folder stands in for the home folder, so its paths read ~/code/...
            // SAFETY: no other thread is running yet.
            unsafe { std::env::set_var("HOME", d.home()) };
            (Store::at(d.data())?, d.home())
        }
        None => {
            let cwd = std::env::current_dir()?;
            (Store::open()?, model::canonical(&cwd).unwrap_or(cwd))
        }
    };
    let mut app = App::new(store, cwd)?;

    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &mut app, home);
    ratatui::restore();
    let saved = if demo.is_some() {
        Ok(())
    } else {
        app.save_state()
    };
    if demo.is_some() {
        println!("That was the demo: nothing was saved. Run kit to track your own projects.");
    }
    result.and(saved)
}

/// How often to look for changes from agents and `kit` commands (and keep "edited 2
/// minutes ago" true).
const SYNC_EVERY: Duration = Duration::from_secs(2);
/// About 30 frames a second, only while an animation runs.
const FRAME: Duration = Duration::from_millis(33);

fn run(terminal: &mut DefaultTerminal, app: &mut App, home: Option<OsString>) -> Result<()> {
    let mut last_sync = std::time::Instant::now();
    while !app.quit {
        terminal.draw(|f| ui::draw(f, app))?;
        let animating = app.anims.active();
        if !animating {
            app.anims.prune();
        }
        let wait = if animating { FRAME } else { SYNC_EVERY };
        if event::poll(wait)? {
            if let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                app.on_key(key);
                if let Some(dir) = app.open_terminal.take() {
                    let home = home.as_deref();
                    app.message = match terminal::open_window(&dir, home) {
                        Some(Ok(name)) => {
                            let at = app::display_path(&dir);
                            Some((format!("Opened {name} in {at}"), false))
                        }
                        Some(Err(e)) => Some((e, true)),
                        None => terminal::shell_here(terminal, &dir, home)
                            .err()
                            .map(|e| (e, true)),
                    };
                    // A shell in place may have run `kit` commands.
                    app.sync();
                }
                last_sync = std::time::Instant::now();
            }
        } else if last_sync.elapsed() >= SYNC_EVERY {
            app.sync();
            last_sync = std::time::Instant::now();
        }
    }
    Ok(())
}
