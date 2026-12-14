//! `t` on the start screen: a new terminal window in a project's folder, or, with no
//! desktop to open one on (as over ssh), the user's shell in place of the app until it exits.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::{Command, Stdio};

use ratatui::DefaultTerminal;
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

/// Terminals looked for when nothing says which one to use, in this order.
const KNOWN: &[&str] = &[
    "x-terminal-emulator",
    "kitty",
    "alacritty",
    "wezterm",
    "ghostty",
    "foot",
    "konsole",
    "gnome-terminal",
    "kgx",
    "xfce4-terminal",
    "tilix",
    "terminator",
    "xterm",
];

/// Opens a terminal window in `dir`. `Some(Ok(name))` when one opened, `Some(Err(..))`
/// when it could not start, `None` when there is no window to open: use [`shell_here`].
/// `home` is passed on as `HOME` (the demo changes kit's own).
pub fn open_window(dir: &Path, home: Option<&OsStr>) -> Option<Result<String, String>> {
    let words = pick(|k| std::env::var(k).ok(), on_path)?;
    let (program, given) = words.split_first()?;
    let mut cmd = Command::new(program);
    cmd.args(given)
        .args(dir_args(program, dir))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(home) = home {
        cmd.env("HOME", home);
    }
    // Its own process group, so closing kit's terminal does not close the new one too.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let name = program_name(program).to_string();
    Some(match cmd.spawn() {
        Ok(mut child) => {
            // Reaped when it exits (many terminals hand the window over and exit at once).
            std::thread::spawn(move || child.wait());
            Ok(name)
        }
        Err(e) => Err(format!("Could not open {name}: {e}")),
    })
}

/// The terminal to run, as its words: `KIT_TERMINAL` if set; else, on a desktop, the
/// terminal kit runs in, `TERMINAL`, or the first known one installed.
fn pick(var: impl Fn(&str) -> Option<String>, found: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let words = |s: String| {
        let w: Vec<String> = s.split_whitespace().map(String::from).collect();
        (!w.is_empty()).then_some(w)
    };
    if let Some(w) = var("KIT_TERMINAL").and_then(words) {
        return Some(w);
    }
    if cfg!(target_os = "macos") {
        if var("SSH_CONNECTION").is_some() {
            return None;
        }
        let app = match var("TERM_PROGRAM").as_deref() {
            Some("iTerm.app") => "iTerm",
            _ => "Terminal",
        };
        return Some(vec!["open".into(), "-a".into(), app.into()]);
    }
    if cfg!(windows) {
        return Some(if found("wt") {
            vec!["wt".into()]
        } else {
            ["cmd", "/C", "start", "cmd"].map(String::from).to_vec()
        });
    }
    if var("DISPLAY").is_none() && var("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    if let Some(t) = current(&var).filter(|t| found(t)) {
        return Some(vec![t.into()]);
    }
    if let Some(w) = var("TERMINAL").and_then(words) {
        return Some(w);
    }
    KNOWN.iter().find(|t| found(t)).map(|t| vec![t.to_string()])
}

/// The terminal kit is running in, from the variables each one sets.
fn current(var: impl Fn(&str) -> Option<String>) -> Option<&'static str> {
    let by_var = [
        ("KITTY_WINDOW_ID", "kitty"),
        ("ALACRITTY_WINDOW_ID", "alacritty"),
        ("WEZTERM_PANE", "wezterm"),
        ("GHOSTTY_RESOURCES_DIR", "ghostty"),
        ("KONSOLE_VERSION", "konsole"),
        ("GNOME_TERMINAL_SCREEN", "gnome-terminal"),
        ("XTERM_VERSION", "xterm"),
    ];
    if let Some((_, t)) = by_var.iter().find(|(v, _)| var(v).is_some()) {
        return Some(t);
    }
    match var("TERM").as_deref() {
        Some("foot") => Some("foot"),
        _ => None,
    }
}

/// How a known terminal is told where to start. Others start in the folder they run in.
fn dir_args(program: &str, dir: &Path) -> Vec<OsString> {
    let joined = |flag: &str| {
        let mut s = OsString::from(flag);
        s.push(dir);
        vec![s]
    };
    let split = |flag: &str| vec![flag.into(), dir.into()];
    match program_name(program) {
        "kitty" => split("--directory"),
        "alacritty" => split("--working-directory"),
        "wezterm" => vec!["start".into(), "--cwd".into(), dir.into()],
        "konsole" => split("--workdir"),
        "ghostty" | "foot" | "gnome-terminal" | "kgx" | "xfce4-terminal" | "tilix"
        | "terminator" => joined("--working-directory="),
        "wt" | "wt.exe" => split("-d"),
        "open" => vec![dir.into()],
        _ => Vec::new(),
    }
}

/// `kitty` for `/usr/bin/kitty`.
fn program_name(program: &str) -> &str {
    Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(program)
}

/// Whether a program of that name is on `PATH`.
fn on_path(name: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&paths).any(|d| {
        let p = d.join(name);
        p.is_file() || (cfg!(windows) && p.with_extension("exe").is_file())
    })
}

/// Leaves the app's screen for the user's shell in `dir`; back to the app when it exits.
pub fn shell_here(
    terminal: &mut DefaultTerminal,
    dir: &Path,
    home: Option<&OsStr>,
) -> Result<(), String> {
    let shell = if cfg!(windows) {
        std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd".into())
    } else {
        std::env::var_os("SHELL").unwrap_or_else(|| "sh".into())
    };
    let _ = disable_raw_mode();
    let _ = execute!(std::io::stdout(), LeaveAlternateScreen);
    println!("{}\nType exit to go back to kit.", dir.display());
    let mut cmd = Command::new(&shell);
    cmd.current_dir(dir);
    if let Some(home) = home {
        cmd.env("HOME", home);
    }
    let status = cmd.status();
    let _ = execute!(std::io::stdout(), EnterAlternateScreen);
    let _ = enable_raw_mode();
    let _ = terminal.clear();
    match status {
        Ok(_) => Ok(()),
        Err(e) => Err(format!("Could not open {}: {e}", shell.to_string_lossy())),
    }
}

#[cfg(all(test, not(windows), not(target_os = "macos")))]
mod tests {
    use super::*;

    fn pick_with(vars: &[(&str, &str)], installed: &[&str]) -> Option<Vec<String>> {
        pick(
            |k| {
                vars.iter()
                    .find(|(v, _)| *v == k)
                    .map(|(_, val)| val.to_string())
            },
            |t| installed.contains(&t),
        )
    }

    #[test]
    fn picks_a_terminal() {
        let desk = ("WAYLAND_DISPLAY", "wayland-1");
        // No desktop: the shell in place.
        assert_eq!(pick_with(&[], &["kitty"]), None);
        // KIT_TERMINAL wins, with its own options, even without a desktop.
        assert_eq!(
            pick_with(&[("KIT_TERMINAL", "kitty -1")], &[]),
            Some(vec!["kitty".into(), "-1".into()])
        );
        // The terminal kit runs in, if installed; then TERMINAL; then a known one.
        let in_konsole = [desk, ("KONSOLE_VERSION", "240802"), ("TERMINAL", "foot")];
        assert_eq!(
            pick_with(&in_konsole, &["konsole", "kitty"]),
            Some(vec!["konsole".into()])
        );
        assert_eq!(
            pick_with(&in_konsole, &["kitty"]),
            Some(vec!["foot".into()])
        );
        assert_eq!(
            pick_with(&[desk], &["xterm", "kitty"]),
            Some(vec!["kitty".into()])
        );
        assert_eq!(pick_with(&[desk], &[]), None);
    }

    #[test]
    fn tells_the_terminal_its_folder() {
        let d = Path::new("/home/me/code/app");
        assert_eq!(
            dir_args("/usr/bin/kitty", d),
            ["--directory", "/home/me/code/app"].map(OsString::from)
        );
        assert_eq!(
            dir_args("foot", d),
            ["--working-directory=/home/me/code/app"].map(OsString::from)
        );
        assert!(dir_args("xterm", d).is_empty());
    }
}
