//! Screens for the documentation, drawn from made-up projects.
//!
//! `cargo test screenshots -- --ignored` writes one JSON dump per screen to `docs/screens/`;
//! `python3 docs/render_screenshots.py` turns them into PNGs in `docs/screenshots/`
//! (`make screenshots` does both).

use std::path::PathBuf;

use ratatui::Terminal;
use ratatui::backend::{Backend, TestBackend};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Modifier;
use serde_json::json;

use crate::app::App;
use crate::demo::sample;
use crate::store::Store;

const W: u16 = 100;
const H: u16 = 26;

/// One screen as rows of styled cells, plus where the cursor is, if shown.
fn dump(t: &mut Terminal<TestBackend>, app: &mut App, cursor: bool) -> serde_json::Value {
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    let pos = t.backend_mut().get_cursor_position().unwrap();
    let buf = t.backend().buffer();
    let rows: Vec<Vec<serde_json::Value>> = (0..H)
        .map(|y| {
            (0..W)
                .map(|x| {
                    let c = &buf[(x, y)];
                    json!({
                        "s": c.symbol(),
                        "fg": format!("{:?}", c.fg),
                        "b": c.modifier.contains(Modifier::BOLD),
                        "d": c.modifier.contains(Modifier::DIM),
                        "r": c.modifier.contains(Modifier::REVERSED),
                        "u": c.modifier.contains(Modifier::UNDERLINED),
                    })
                })
                .collect()
        })
        .collect();
    json!({ "width": W, "height": H, "cursor": if cursor { json!([pos.x, pos.y]) } else { json!(null) }, "rows": rows })
}

fn key(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn keys(app: &mut App, s: &str) {
    for c in s.chars() {
        key(app, KeyCode::Char(c));
    }
}

#[test]
#[ignore]
fn screenshots() {
    let tmp = std::env::temp_dir().join(format!("kit-docs-{}", std::process::id()));
    let home = tmp.join("home");
    // Paths then read as ~/code/..., whoever runs this.
    unsafe { std::env::set_var("HOME", &home) };
    let mut store = Store::at(tmp.join("data")).unwrap();
    for p in sample(&home) {
        store.save(&p).unwrap();
    }
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/screens");
    std::fs::create_dir_all(&out).unwrap();
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    let save = |name: &str, title: &str, v: serde_json::Value| {
        let mut v = v;
        v["title"] = json!(title);
        std::fs::write(out.join(format!("{name}.json")), v.to_string()).unwrap();
    };

    // Started outside any project: the start screen.
    let mut app = App::new(Store::at(tmp.join("data")).unwrap(), home.clone()).unwrap();
    save("overview", "kit  ~", dump(&mut t, &mut app, false));

    // Tracking a new folder.
    key(&mut app, KeyCode::Char('n'));
    save("new-project", "kit  ~", dump(&mut t, &mut app, true));
    key(&mut app, KeyCode::Esc);

    // Started in a project's folder: straight into it.
    let acme = home.join("code/acme-store");
    let mut app = App::new(Store::at(tmp.join("data")).unwrap(), acme.clone()).unwrap();
    for _ in 0..4 {
        key(&mut app, KeyCode::Down);
    }
    save(
        "project",
        "kit  ~/code/acme-store",
        dump(&mut t, &mut app, false),
    );

    key(&mut app, KeyCode::Char('a'));
    save(
        "add-item",
        "kit  ~/code/acme-store",
        dump(&mut t, &mut app, false),
    );
    key(&mut app, KeyCode::Esc);

    key(&mut app, KeyCode::Char('s'));
    keys(&mut app, "Add a keyboard shortcut");
    save(
        "add-subtask",
        "kit  ~/code/acme-store",
        dump(&mut t, &mut app, true),
    );
    key(&mut app, KeyCode::Esc);

    key(&mut app, KeyCode::Char('e'));
    key(&mut app, KeyCode::Tab);
    save(
        "edit",
        "kit  ~/code/acme-store",
        dump(&mut t, &mut app, true),
    );
    key(&mut app, KeyCode::Esc);

    key(&mut app, KeyCode::Char('?'));
    save(
        "help",
        "kit  ~/code/acme-store",
        dump(&mut t, &mut app, false),
    );

    std::fs::remove_dir_all(tmp).unwrap();
}
