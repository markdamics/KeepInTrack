//! Snapshot tests of the screens, drawn from the demo projects with a fixed clock.
//!
//! `cargo test` compares each screen with its file in `src/snapshots/`. After a deliberate
//! change to the UI, `INSTA_UPDATE=always cargo test` (or `cargo insta review`) rewrites
//! them; read the diff before committing it. Paths print with `\` on Windows, so the
//! snapshots are checked on Unix only.

use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::app::{App, TEST_HOME};
use crate::demo::sample;
use crate::model::fix_now;
use crate::store::Store;

/// The demo projects in a folder of their own; the app opens in `start` (under home).
struct Fixture {
    root: PathBuf,
    app: App,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn fixture(name: &str, start: &str) -> Fixture {
    fix_now(Local.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap());
    crate::ui::set_unicode(false);
    let root = std::env::temp_dir().join(format!("kit-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    // Resolved, as the app resolves folders: on macOS the temp folder is behind a symlink.
    let root = crate::model::canonical(&root).unwrap();
    let home = root.join("home");
    TEST_HOME.with(|h| *h.borrow_mut() = Some(home.clone()));
    let mut store = Store::at(root.join("data")).unwrap();
    for p in sample(&home) {
        store.save(&p).unwrap();
    }
    let app = App::new(Store::at(root.join("data")).unwrap(), home.join(start)).unwrap();
    Fixture { root, app }
}

fn screen(app: &mut App, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    let buf = t.backend().buffer();
    (0..h)
        .map(|y| {
            let line: String = (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect();
            line.trim_end().to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn keys(app: &mut App, s: &str) {
    for c in s.chars() {
        press(app, KeyCode::Char(c));
    }
}

/// The project at `folder`, with `downs` rows selected below the first.
fn in_project(name: &str, folder: &str, downs: usize) -> Fixture {
    let mut f = fixture(name, folder);
    for _ in 0..downs {
        press(&mut f.app, KeyCode::Down);
    }
    f
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn overview() {
    let mut f = fixture("overview", "");
    insta::assert_snapshot!(screen(&mut f.app, 100, 30));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn overview_small() {
    let mut f = fixture("overview-small", "");
    insta::assert_snapshot!(screen(&mut f.app, 72, 20));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn overview_list_selected() {
    let mut f = fixture("overview-list", "");
    press(&mut f.app, KeyCode::Char('j'));
    press(&mut f.app, KeyCode::Char('j'));
    insta::assert_snapshot!(screen(&mut f.app, 100, 30));
    // Enter opens that item in its project.
    press(&mut f.app, KeyCode::Enter);
    insta::assert_snapshot!("overview_list_opened", screen(&mut f.app, 100, 26));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn project() {
    let mut f = in_project("project", "code/acme-store", 2);
    insta::assert_snapshot!(screen(&mut f.app, 100, 26));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn project_narrow() {
    let mut f = in_project("narrow", "code/acme-store", 0);
    insta::assert_snapshot!(screen(&mut f.app, 60, 18));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn project_unicode() {
    let mut f = in_project("unicode", "code/acme-store", 2);
    crate::ui::set_unicode(true);
    insta::assert_snapshot!(screen(&mut f.app, 100, 26));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn ready_to_close() {
    // Website's cart bug is still "doing", with both its tasks done.
    let mut f = in_project("ready", "code/website", 0);
    insta::assert_snapshot!(screen(&mut f.app, 100, 22));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn search() {
    let mut f = in_project("search", "code/acme-store", 0);
    press(&mut f.app, KeyCode::Char('/'));
    keys(&mut f.app, "test");
    insta::assert_snapshot!(screen(&mut f.app, 100, 22));
    press(&mut f.app, KeyCode::Enter);
    insta::assert_snapshot!("search_kept", screen(&mut f.app, 100, 22));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn hide_done() {
    let mut f = in_project("hide", "code/acme-store", 0);
    keys(&mut f.app, "H");
    insta::assert_snapshot!(screen(&mut f.app, 100, 22));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn help() {
    let mut f = in_project("help", "code/acme-store", 0);
    keys(&mut f.app, "?");
    insta::assert_snapshot!(screen(&mut f.app, 100, 30));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn edit_popup() {
    let mut f = in_project("edit", "code/acme-store", 0);
    keys(&mut f.app, "e");
    insta::assert_snapshot!(screen(&mut f.app, 100, 26));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn add_item_prompts() {
    let mut f = in_project("add", "code/acme-store", 1);
    keys(&mut f.app, "a");
    let footer = |app: &mut App| screen(app, 100, 26).lines().nth(24).unwrap().to_string();
    insta::assert_snapshot!("add_choose_type", footer(&mut f.app));
    keys(&mut f.app, "tWrite docs");
    insta::assert_snapshot!("add_title", footer(&mut f.app));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn new_project_dialog() {
    let mut f = fixture("new-project", "");
    keys(&mut f.app, "n");
    insta::assert_snapshot!(screen(&mut f.app, 100, 26));
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn too_small() {
    let mut f = fixture("tiny", "");
    insta::assert_snapshot!(screen(&mut f.app, 30, 8));
}

/// Undo, indent and outdent, through the keys.
#[test]
fn undo_indent_outdent() {
    let mut f = in_project("undo", "code/acme-store", 0);
    let app = &mut f.app;
    let top = |app: &App| -> Vec<u64> {
        app.project()
            .unwrap()
            .children(None)
            .map(|i| i.id)
            .collect()
    };
    let before = top(app);

    // The second top-level item (#5, Dark mode) goes under the first, then back out.
    let second = before[1];
    app.selected = Some(second);
    keys(app, ">");
    assert_eq!(
        app.project().unwrap().get(second).unwrap().parent,
        Some(before[0])
    );
    keys(app, "<");
    assert_eq!(app.project().unwrap().get(second).unwrap().parent, None);
    assert_eq!(top(app), before);

    // Delete it, then undo the delete.
    keys(app, "dy");
    assert!(app.project().unwrap().get(second).is_none());
    keys(app, "u");
    assert!(app.project().unwrap().get(second).is_some());
    assert_eq!(top(app), before);

    // The undo was saved, not only shown.
    let mut store = Store::at(f.root.join("data")).unwrap();
    let (projects, _) = store.load().unwrap();
    let acme = projects.iter().find(|p| p.name == "Acme Store").unwrap();
    assert!(acme.get(second).is_some());
}

/// A change saved by someone else (an agent, `kit add`) shows up and is never overwritten.
#[test]
fn picks_up_outside_changes() {
    let mut f = in_project("outside", "code/acme-store", 0);
    let data = f.root.join("data");
    let cwd: &Path = &f.root.join("home/code/acme-store");
    let mut agent = crate::cli::Ctx::open(Store::at(data).unwrap(), cwd.to_path_buf()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(10));
    let new = crate::cli::NewItem {
        kind: crate::model::Kind::Task,
        title: "Added by an agent".into(),
        under: None,
        notes: None,
    };
    let id = crate::cli::add(&mut agent, None, &new).unwrap();

    // The next key (or idle tick) reloads, and the app's own change keeps the agent's.
    press(&mut f.app, KeyCode::Char(' '));
    assert!(f.app.project().unwrap().get(id).is_some());
    let mut store = Store::at(f.root.join("data")).unwrap();
    let (projects, _) = store.load().unwrap();
    let acme = projects.iter().find(|p| p.name == "Acme Store").unwrap();
    assert!(acme.get(id).is_some());
}

// ---------------------------------------------------------------- animations
//
// The animation clock is stopped part-way, so each frame is the same on every run.

use std::time::{Duration, Instant};

use ratatui::style::{Color, Modifier};

/// A fixture with animations on and the clock stopped at `t0`.
fn animated(name: &str, folder: &str) -> (Fixture, Instant) {
    let t0 = Instant::now();
    crate::anim::fix_clock(t0);
    crate::anim::set_enabled(true);
    (fixture(name, folder), t0)
}

fn at(t0: Instant, ms: u64) {
    crate::anim::fix_clock(t0 + Duration::from_millis(ms));
}

fn buffer(app: &mut App, w: u16, h: u16) -> ratatui::buffer::Buffer {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    t.backend().buffer().clone()
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn banner_reveals_on_start() {
    let (mut f, t0) = animated("anim-banner", "");
    at(t0, 200);
    let top: Vec<String> = screen(&mut f.app, 100, 30)
        .lines()
        .take(7)
        .map(String::from)
        .collect();
    insta::assert_snapshot!(top.join("\n"));
    at(t0, 2000);
    assert!(!f.app.anims.active());
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn tree_cascades_in() {
    let (mut f, t0) = animated("anim-cascade", "code/acme-store");
    at(t0, 60);
    insta::assert_snapshot!(screen(&mut f.app, 100, 26));
}

#[test]
fn done_sweeps_the_row_and_moves_the_bar() {
    let (mut f, t0) = animated("anim-sweep", "code/acme-store");
    at(t0, 1000); // past the cascade
    // #4 "Add a regression test" is the third row below the first.
    for _ in 0..3 {
        press(&mut f.app, KeyCode::Down);
    }
    assert_eq!(f.app.selected, Some(4));
    press(&mut f.app, KeyCode::Char(' '));
    at(t0, 1000 + 150);
    let buf = buffer(&mut f.app, 100, 26);
    let row = 7; // frame, tabs, rule, TREE, then rows from line 4
    let green = (0..58).filter(|&x| {
        let c = &buf[(x, row)];
        c.fg == Color::Green && c.modifier.contains(Modifier::REVERSED)
    });
    assert!(green.count() >= 5, "no green band on the row");
    // The details' sibling bar is on its way from 1/3 to 2/3.
    let shown = f
        .app
        .anims
        .bar_value(&f.app.project().unwrap().id, Some(1), 2.0 / 3.0);
    assert!(shown > 1.0 / 3.0 && shown < 2.0 / 3.0, "{shown}");
    at(t0, 3000);
    assert!(!f.app.anims.active());
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn finishing_the_last_sub_item_sparkles() {
    let (mut f, t0) = animated("anim-sparkle", "code/acme-store");
    at(t0, 1000);
    // #2 is done; #3 and #4 are left under #1.
    f.app.selected = Some(3);
    press(&mut f.app, KeyCode::Char(' '));
    f.app.selected = Some(4);
    press(&mut f.app, KeyCode::Char(' '));
    at(t0, 1000 + 300);
    insta::assert_snapshot!(screen(&mut f.app, 100, 12));
}

#[test]
fn messages_type_out() {
    let (mut f, t0) = animated("anim-type", "code/acme-store");
    at(t0, 1000);
    press(&mut f.app, KeyCode::Char('u')); // "Nothing to undo."
    at(t0, 1000 + 110);
    let footer = screen(&mut f.app, 100, 26)
        .lines()
        .nth(24)
        .unwrap()
        .to_string();
    assert_eq!(footer.trim_matches(|c| c == '|' || c == ' '), "Nothing"); // 8 of 16 characters
}

#[test]
fn off_by_default_in_tests() {
    crate::anim::set_enabled(false);
    let mut f = fixture("anim-off", "code/acme-store");
    press(&mut f.app, KeyCode::Char(' '));
    assert!(!f.app.anims.active());
}

#[test]
#[cfg_attr(windows, ignore = "paths print with backslashes there")]
fn reminders() {
    let mut f = fixture("remind", "code/acme-store");
    let id = f.app.projects[f.app.current]
        .items
        .iter()
        .find(|i| i.title == "Add a regression test")
        .unwrap()
        .id;
    f.app.selected = Some(id);
    press(&mut f.app, KeyCode::Char('r'));
    keys(&mut f.app, "someday");
    press(&mut f.app, KeyCode::Enter); // refused: the prompt stays, with a message
    assert!(matches!(f.app.mode, crate::app::Mode::Input { .. }));
    for _ in 0.."someday".len() {
        press(&mut f.app, KeyCode::Backspace);
    }
    keys(&mut f.app, "today 15:30");
    insta::assert_snapshot!("remind_prompt", screen(&mut f.app, 100, 26));
    press(&mut f.app, KeyCode::Enter);
    insta::assert_snapshot!("remind_set", screen(&mut f.app, 100, 26));
    press(&mut f.app, KeyCode::Char('p')); // a change to undo later

    // At 15:31 the app sends it, once, and shows it.
    crate::remind::SENT.with(|s| s.borrow_mut().clear());
    fix_now(Local.with_ymd_and_hms(2026, 12, 1, 15, 31, 0).unwrap());
    f.app.sync();
    f.app.sync();
    let sent = crate::remind::SENT.with(|s| s.borrow().clone());
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].line(), format!("#{id} [TSK] Add a regression test"));
    insta::assert_snapshot!("remind_due", screen(&mut f.app, 100, 26));

    // Undoing the pin goes back to a copy from before it was sent: it is not sent again.
    press(&mut f.app, KeyCode::Char('u'));
    f.app.sync();
    let item = f.app.projects[f.app.current].get(id).unwrap();
    assert!(!item.pinned && item.remind_at.is_some());
    assert_eq!(crate::remind::SENT.with(|s| s.borrow().len()), 1);
}
