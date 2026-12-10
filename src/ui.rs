//! Drawing the screens.
//!
//! Colours are only the terminal's own: its default foreground and background, its 8 ANSI
//! colours, and bold, dim and reverse. Nothing sets an RGB value or a background, so the app
//! follows whatever palette the terminal uses.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Clear;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{App, Mode, Prompt, Row, Screen, TypeChoice, display_path};
use crate::model::{Item, Kind, Project, Status, Tally, ago};
use crate::picker::EntryKind;
use crate::textarea::TextArea;

const MUTED: Style = Style::new().add_modifier(Modifier::DIM);
const BOLD: Style = Style::new().add_modifier(Modifier::BOLD);
const PLAIN: Style = Style::new();
const KEY: Style = Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD);
const ERROR: Style = Style::new().fg(Color::Red).add_modifier(Modifier::BOLD);

const BANNER: [&str; 5] = [
    r"   _  _______ _____ ____ ___ _   _ _____ ____      _    ____ _  __",
    r"  | |/ / ____| ____|  _ \_ _| \ | |_   _|  _ \    / \  / ___| |/ /",
    r"  | ' /|  _| |  _| | |_) | ||  \| | | | | |_) |  / _ \| |   | ' / ",
    r"  | . \| |___| |___|  __/| || |\  | | | |  _ <  / ___ \ |___| . \ ",
    r"  |_|\_\_____|_____|_|  |___|_| \_| |_| |_| \_\/_/   \_\____|_|\_\",
];
const CARD_W: u16 = 31;

fn kind_style(k: Kind) -> Style {
    let c = match k {
        Kind::Bug => Color::Red,
        Kind::Feature => Color::Cyan,
        Kind::Task => Color::Green,
        Kind::Chore => Color::Yellow,
        Kind::Note => Color::Magenta,
    };
    Style::new().fg(c).add_modifier(Modifier::BOLD)
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    if area.width < 40 || area.height < 12 {
        f.buffer_mut().set_stringn(
            0,
            0,
            "Make the terminal larger (40x12 at least).",
            area.width as usize,
            PLAIN,
        );
        return;
    }
    match app.screen {
        Screen::Overview => draw_overview(f, app),
        Screen::Project => draw_project(f, app),
    }
    match &app.mode {
        Mode::Help => draw_help(f, app.screen),
        Mode::Edit(_) => draw_edit(f, app),
        Mode::NewProject(_) => draw_new_project(f, app),
        Mode::PickFolder(..) => draw_picker(f, app),
        _ => {}
    }
}

// ---------------------------------------------------------------- chrome

/// The outer frame, with an optional muted note in its top border: `+-- ~/code/shop ---+`.
fn frame_box(buf: &mut Buffer, r: Rect, note: &str) {
    box_chars(buf, r, MUTED, '+', '-', '|');
    let max = r.width.saturating_sub(8) as usize;
    if !note.is_empty() && max >= 8 {
        buf.set_string(r.x + 3, r.y, format!(" {} ", fit(note, max - 2)), MUTED);
    }
}

fn box_chars(buf: &mut Buffer, r: Rect, style: Style, corner: char, h: char, v: char) {
    if r.width < 2 || r.height < 2 {
        return;
    }
    let (x1, y1) = (r.right() - 1, r.bottom() - 1);
    let hs: String = std::iter::repeat_n(h, (r.width - 2) as usize).collect();
    let c = corner.to_string();
    for y in [r.y, y1] {
        buf.set_string(r.x, y, &c, style);
        buf.set_string(r.x + 1, y, &hs, style);
        buf.set_string(x1, y, &c, style);
    }
    for y in r.y + 1..y1 {
        buf.set_string(r.x, y, v.to_string(), style);
        buf.set_string(x1, y, v.to_string(), style);
    }
}

/// A full-width `+-----+` across the frame at row `y`.
fn hsep(buf: &mut Buffer, r: Rect, y: u16) {
    buf.set_string(r.x, y, "+", MUTED);
    buf.set_string(r.x + 1, y, "-".repeat((r.width - 2) as usize), MUTED);
    buf.set_string(r.right() - 1, y, "+", MUTED);
}

/// Writes spans from `x`, clipped at `max_x`. Returns where it stopped.
fn put(buf: &mut Buffer, x: u16, y: u16, spans: &[Span], max_x: u16) -> u16 {
    let mut x = x;
    for s in spans {
        if x >= max_x {
            break;
        }
        let (nx, _) = buf.set_stringn(x, y, &s.content, (max_x - x) as usize, s.style);
        x = nx;
    }
    x
}

/// Cuts `s` to `w` columns, ending in `…` when cut.
fn fit(s: &str, w: usize) -> String {
    if s.width() <= w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if used + cw + 1 > w {
            break;
        }
        out.push(c);
        used += cw;
    }
    out.push('…');
    out
}

/// Word-wraps `s` to `w` columns; long words are split.
fn wrap(s: &str, w: usize) -> Vec<String> {
    let w = w.max(1);
    let mut out = Vec::new();
    for para in s.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let mut word = word.to_string();
            loop {
                let sep = if line.is_empty() { 0 } else { 1 };
                if line.width() + sep + word.width() <= w {
                    if sep == 1 {
                        line.push(' ');
                    }
                    line.push_str(&word);
                    break;
                }
                if !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                    continue;
                }
                // A word longer than the line: split it.
                let mut head = String::new();
                let mut rest = word.chars();
                for c in rest.by_ref() {
                    if head.width() + c.width().unwrap_or(0) > w {
                        let mut tail: String = c.to_string();
                        tail.extend(rest.by_ref());
                        out.push(head);
                        word = tail;
                        head = String::new();
                        break;
                    }
                    head.push(c);
                }
                if !head.is_empty() {
                    line = head;
                    break;
                }
            }
        }
        out.push(line);
    }
    out
}

fn tag(k: Kind) -> Span<'static> {
    Span::styled(format!("[{}]", k.tag()), kind_style(k))
}

fn percent(t: &Tally) -> Vec<Span<'static>> {
    vec![
        Span::styled(format!("{:>3}%", t.percent()), BOLD),
        Span::styled(format!("  {}/{} done", t.done, t.total()), MUTED),
    ]
}

fn hints(keys: &[(&'static str, &'static str)]) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    for (i, (k, what)) in keys.iter().enumerate() {
        if i > 0 {
            out.push(Span::raw("  "));
        }
        out.push(Span::styled(*k, KEY));
        out.push(Span::styled(format!(" {what}"), MUTED));
    }
    out
}

/// The bottom bar: a message, a prompt, or the screen's keys.
fn draw_footer(
    f: &mut Frame,
    app: &App,
    x: u16,
    y: u16,
    max_x: u16,
    keys: &[(&'static str, &'static str)],
) {
    let buf = f.buffer_mut();
    if let Some((msg, err)) = &app.message {
        put(
            buf,
            x,
            y,
            &[Span::styled(msg.clone(), if *err { ERROR } else { BOLD })],
            max_x,
        );
        if !matches!(app.mode, Mode::Input { .. }) {
            return;
        }
    }
    match &app.mode {
        Mode::Input { prompt, field } => {
            let mut spans = match prompt {
                Prompt::RenameProject => vec![Span::styled("Rename to: ", BOLD)],
                Prompt::NewItem { kind, parent, .. } => {
                    let mut s = vec![Span::styled("New ", BOLD), tag(*kind)];
                    let parent = parent.and_then(|p| app.project().and_then(|pr| pr.get(p)));
                    match parent {
                        Some(p) => s.push(Span::styled(
                            format!(" under '{}': ", fit(&p.title, 24)),
                            BOLD,
                        )),
                        None => s.push(Span::styled(": ", BOLD)),
                    }
                    s
                }
            };
            if app.message.is_some() {
                return; // The message holds the bar for this one draw; the prompt is still on.
            }
            let start = spans.iter().map(|s| s.width()).sum::<usize>() as u16;
            let avail = (max_x.saturating_sub(x + start + 1)) as usize;
            let text = field.text();
            let before: String = text.chars().take(field.cursor().1).collect();
            // Scroll a long line so the cursor stays in view.
            let skip = before.width().saturating_sub(avail);
            let shown: String = skip_cols(&text, skip);
            spans.push(Span::styled(shown, BOLD));
            put(buf, x, y, &spans, max_x);
            let cx = x + start + (before.width() - skip) as u16;
            f.set_cursor_position(Position::new(cx.min(max_x - 1), y));
        }
        Mode::ChooseType(choice) => {
            let mut spans = vec![Span::styled(
                if matches!(choice, TypeChoice::Change(_)) {
                    "Type: "
                } else {
                    "New: "
                },
                BOLD,
            )];
            for k in Kind::ALL {
                let (c, rest) = k.key();
                spans.push(Span::styled(format!("[{c}]"), kind_style(k)));
                spans.push(Span::raw(format!("{rest}  ")));
            }
            spans.push(Span::styled("esc=cancel", MUTED));
            put(buf, x, y, &spans, max_x);
        }
        Mode::Confirm(_, msg) => {
            put(buf, x, y, &[Span::styled(msg.clone(), ERROR)], max_x);
        }
        _ => {
            // Drop hints from the middle until the rest fits; help and quit always stay.
            let mut keys = keys.to_vec();
            let width = |k: &[(&'static str, &'static str)]| {
                hints(k).iter().map(|s| s.width()).sum::<usize>()
            };
            while keys.len() > 2 && width(&keys) > (max_x - x) as usize {
                keys.remove(keys.len() - 3);
            }
            put(buf, x, y, &hints(&keys), max_x);
        }
    }
}

fn skip_cols(s: &str, cols: usize) -> String {
    let mut used = 0;
    s.chars()
        .skip_while(|c| {
            if used >= cols {
                return false;
            }
            used += c.width().unwrap_or(0);
            true
        })
        .collect()
}

// ---------------------------------------------------------------- overview

fn draw_overview(f: &mut Frame, app: &mut App) {
    let r = f.area();
    let (inner_x, inner_r) = (r.x + 1, r.right() - 1);
    let footer_y = r.bottom() - 2;
    let total = app.projects.iter().fold(Tally::default(), |mut t, p| {
        let pt = p.tally();
        t.todo += pt.todo;
        t.doing += pt.doing;
        t.done += pt.done;
        t
    });
    let n = app.projects.len();

    let buf = f.buffer_mut();
    frame_box(buf, r, "");

    // Banner, or one line of it on a small screen.
    let big = r.height >= 26 && r.width >= 92;
    let mut y = r.y + 1;
    let stats_projects = Span::styled(
        format!("{n} project{}", if n == 1 { "" } else { "s" }),
        BOLD,
    );
    let stats_items = Span::styled(
        format!(
            "{} item{}",
            total.total(),
            if total.total() == 1 { "" } else { "s" }
        ),
        MUTED,
    );
    if big {
        let sx = inner_x + BANNER[0].len() as u16 + 4;
        for (i, line) in BANNER.iter().enumerate() {
            buf.set_string(inner_x, y + i as u16, line, KEY);
        }
        put(buf, sx, y, &[stats_projects], inner_r);
        put(buf, sx, y + 1, &[stats_items], inner_r);
        let mut p = vec![Span::raw(" ")];
        p.extend(percent(&total));
        put(buf, sx, y + 3, &p, inner_r);
        y += 5;
    } else {
        let mut s = vec![
            Span::styled(" KEEPINTRACK   ", KEY),
            stats_projects,
            Span::raw("  "),
            stats_items,
            Span::raw("  "),
        ];
        s.extend(percent(&total));
        put(buf, inner_x, y, &s, inner_r);
        y += 1;
    }
    hsep(buf, r, y);
    y += 1;

    // Project cards.
    let fits = ((inner_r - inner_x).saturating_sub(1) / (CARD_W + 1)).max(1) as usize;
    if app.current < app.card_scroll {
        app.card_scroll = app.current;
    } else if app.current >= app.card_scroll + fits {
        app.card_scroll = app.current + 1 - fits;
    }
    app.card_scroll = app.card_scroll.min(n.saturating_sub(fits));
    let mut label = vec![Span::styled(" PROJECTS", BOLD)];
    if n > fits {
        label.push(Span::styled(
            format!(
                "   {}-{} of {n}",
                app.card_scroll + 1,
                (app.card_scroll + fits).min(n)
            ),
            MUTED,
        ));
    }
    put(buf, inner_x, y, &label, inner_r);
    y += 1;
    if n == 0 {
        let cwd = display_path(&app.cwd);
        put(
            buf,
            inner_x,
            y + 1,
            &[Span::styled(" No projects yet.", BOLD)],
            inner_r,
        );
        put(
            buf,
            inner_x,
            y + 3,
            &[
                Span::raw(" Press "),
                Span::styled("n", KEY),
                Span::raw(format!(" to track this folder: {cwd}")),
            ],
            inner_r,
        );
    } else {
        for (slot, i) in (app.card_scroll..n.min(app.card_scroll + fits)).enumerate() {
            let x = inner_x + 1 + slot as u16 * (CARD_W + 1);
            draw_card(
                buf,
                Rect::new(x, y, CARD_W, 7),
                &app.projects[i],
                i == app.current,
            );
        }
    }
    y += 7;
    hsep(buf, r, y);
    y += 1;

    // Open bugs across every project.
    let bugs: Vec<(&Project, &Item)> = app
        .projects
        .iter()
        .flat_map(|p| {
            p.items
                .iter()
                .filter(|i| i.kind == Kind::Bug && i.status != Status::Done)
                .map(move |i| (p, i))
        })
        .collect();
    let list_end = footer_y - 1;
    if y < list_end {
        put(
            buf,
            inner_x,
            y,
            &[Span::styled(format!(" OPEN BUGS ({})", bugs.len()), BOLD)],
            inner_r,
        );
        y += 1;
        let room = (list_end - y) as usize;
        let width = (inner_r - inner_x) as usize;
        let right_w = 12;
        let proj_w = (width / 4).clamp(10, 24);
        let title_w = width.saturating_sub(right_w + proj_w + 10);
        if bugs.is_empty() && room > 0 {
            put(
                buf,
                inner_x,
                y,
                &[Span::styled(" No open bugs.", MUTED)],
                inner_r,
            );
        }
        for (k, (p, bug)) in bugs.iter().enumerate().take(room) {
            let row = y + k as u16;
            if k + 1 == room && bugs.len() > room {
                put(
                    buf,
                    inner_x,
                    row,
                    &[Span::styled(
                        format!(" … and {} more", bugs.len() - k),
                        MUTED,
                    )],
                    inner_r,
                );
                break;
            }
            put(
                buf,
                inner_x,
                row,
                &[
                    Span::raw(" "),
                    tag(Kind::Bug),
                    Span::raw(" "),
                    Span::raw(fit(&bug.title, title_w)),
                ],
                inner_r,
            );
            let px = inner_x + (8 + title_w + 2) as u16;
            put(
                buf,
                px,
                row,
                &[Span::styled(fit(&p.name, proj_w), MUTED)],
                inner_r,
            );
            let t = p.tally_children(Some(bug.id));
            let right = if t.total() > 0 {
                vec![
                    Span::styled(format!("{:>3}%", t.percent()), BOLD),
                    Span::styled(format!("  {}/{}", t.done, t.total()), MUTED),
                ]
            } else {
                vec![Span::styled(
                    format!("{} {}", bug.status.icon(), bug.status.word()),
                    MUTED,
                )]
            };
            let rw: usize = right.iter().map(|s| s.width()).sum();
            put(
                buf,
                inner_r.saturating_sub(rw as u16 + 4),
                row,
                &right,
                inner_r,
            );
        }
    }

    hsep(buf, r, footer_y - 1);
    draw_footer(
        f,
        app,
        inner_x + 1,
        footer_y,
        inner_r,
        &[
            ("enter", "open"),
            ("n", "new project"),
            ("r", "rename"),
            ("p", "folder"),
            ("x", "delete"),
            ("tab", "next project"),
            ("?", "help"),
            ("q", "quit"),
        ],
    );
}

fn draw_card(buf: &mut Buffer, r: Rect, p: &Project, selected: bool) {
    if selected {
        box_chars(buf, r, BOLD, '#', '=', '|');
    } else {
        box_chars(buf, r, MUTED, '+', '-', '|');
    }
    let (x, max_x) = (r.x + 2, r.right() - 1);
    let w = (max_x - x) as usize;
    let name = format!("{}{}", if selected { "> " } else { "  " }, p.name);
    put(buf, x, r.y + 1, &[Span::styled(fit(&name, w), BOLD)], max_x);

    // Item counts per kind, wrapped over two lines.
    let mut line = 0;
    let mut cx = x;
    if p.items.is_empty() {
        put(
            buf,
            x,
            r.y + 2,
            &[Span::styled("no items yet", MUTED)],
            max_x,
        );
    }
    for k in Kind::ALL {
        let c = p.count_kind(k);
        if c == 0 {
            continue;
        }
        let chip = [
            Span::styled(format!("[{} ", k.tag()), kind_style(k)),
            Span::styled(c.to_string(), BOLD),
            Span::styled("]", kind_style(k)),
        ];
        let cw = chip.iter().map(|s| s.width()).sum::<usize>() as u16;
        if cx + cw > max_x {
            line += 1;
            cx = x;
            if line > 1 {
                break;
            }
        }
        cx = put(buf, cx, r.y + 2 + line, &chip, max_x) + 1;
    }
    let mut pct = vec![Span::raw(" ")];
    pct.extend(percent(&p.tally()));
    put(buf, x, r.y + 4, &pct, max_x);
    put(
        buf,
        x,
        r.y + 5,
        &[Span::styled(format!(" edited {}", ago(p.updated)), MUTED)],
        max_x,
    );
}

// ---------------------------------------------------------------- project view

fn draw_project(f: &mut Frame, app: &mut App) {
    let r = f.area();
    let Some(project) = app.project() else {
        return;
    };
    let (inner_x, inner_r) = (r.x + 1, r.right() - 1);
    let inner_w = inner_r - inner_x;
    let footer_y = r.bottom() - 2;
    let details_w = if inner_w >= 70 {
        (inner_w * 2 / 5).clamp(32, 60)
    } else {
        0
    };
    let split = inner_r - details_w - if details_w > 0 { 1 } else { 0 };
    let missing = if project.path.is_dir() {
        ""
    } else {
        "  (folder missing)"
    };
    let note = format!("{}{missing}", display_path(&project.path));
    let tally = project.tally();

    let buf = f.buffer_mut();
    frame_box(buf, r, &note);

    // Project tabs, with the open one kept in view.
    let done = format!("{}/{} done", tally.done, tally.total());
    let tabs_max = inner_r.saturating_sub(done.len() as u16 + 3);
    let names: Vec<String> = app
        .projects
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i == app.current {
                format!("[{}]", fit(&p.name, 24))
            } else {
                fit(&p.name, 24)
            }
        })
        .collect();
    let mut first = 0;
    while first < app.current
        && names[first..=app.current]
            .iter()
            .map(|s| s.width() + 2)
            .sum::<usize>()
            > (tabs_max - inner_x - 1) as usize
    {
        first += 1;
    }
    let mut x = inner_x + 1;
    for (i, name) in names.iter().enumerate().skip(first) {
        let style = if i == app.current { BOLD } else { PLAIN };
        x = put(
            buf,
            x,
            r.y + 1,
            &[Span::styled(name.clone(), style), Span::raw("  ")],
            tabs_max,
        );
    }
    put(
        buf,
        inner_r - done.len() as u16 - 1,
        r.y + 1,
        &[Span::styled(done, MUTED)],
        inner_r,
    );
    hsep(buf, r, r.y + 2);
    hsep(buf, r, footer_y - 1);
    if details_w > 0 {
        buf.set_string(split, r.y + 2, "+", MUTED);
        buf.set_string(split, footer_y - 1, "+", MUTED);
        for y in r.y + 3..footer_y - 1 {
            buf.set_string(split, y, "|", MUTED);
        }
    }
    put(
        buf,
        inner_x + 1,
        r.y + 3,
        &[Span::styled("TREE", BOLD)],
        split,
    );
    if details_w > 0 {
        put(
            buf,
            split + 2,
            r.y + 3,
            &[Span::styled("DETAILS", BOLD)],
            inner_r,
        );
    }

    // The tree.
    let rows = app.rows();
    let top = r.y + 4;
    let height = (footer_y - 1 - top) as usize;
    let sel_ix = app
        .selected
        .and_then(|s| rows.iter().position(|r| r.id == s));
    if let Some(ix) = sel_ix {
        if ix < app.tree_scroll {
            app.tree_scroll = ix;
        } else if ix >= app.tree_scroll + height {
            app.tree_scroll = ix + 1 - height;
        }
    }
    app.tree_scroll = app.tree_scroll.min(rows.len().saturating_sub(height));
    let project = &app.projects[app.current];
    let buf = f.buffer_mut();
    if rows.is_empty() {
        put(
            buf,
            inner_x + 1,
            top,
            &[Span::styled("No items yet.", MUTED)],
            split,
        );
        put(
            buf,
            inner_x + 1,
            top + 1,
            &[
                Span::raw("Press "),
                Span::styled("a", KEY),
                Span::raw(" to add one."),
            ],
            split,
        );
    }
    for (k, row) in rows.iter().skip(app.tree_scroll).take(height).enumerate() {
        let y = top + k as u16;
        let selected = Some(row.id) == app.selected;
        draw_tree_row(buf, project, row, inner_x, y, split, selected);
    }
    if app.tree_scroll > 0 {
        buf.set_string(split - 2, top, "^", MUTED);
    }
    if app.tree_scroll + height < rows.len() {
        buf.set_string(split - 2, top + height as u16 - 1, "v", MUTED);
    }

    // The details of the selected item, or of the project.
    if details_w > 0 {
        let lines = match app.selected.and_then(|s| project.get(s)) {
            Some(item) => item_details(project, item, details_w as usize - 2),
            None => project_details(project, details_w as usize - 2),
        };
        for (k, line) in lines.iter().take(height + 1).enumerate() {
            put(buf, split + 1, r.y + 4 + k as u16, &line.spans, inner_r);
        }
    }

    draw_footer(
        f,
        app,
        inner_x + 1,
        footer_y,
        inner_r,
        &[
            ("a", "add"),
            ("s", "sub-item"),
            ("e", "edit"),
            ("t", "type"),
            ("space", "done"),
            ("w", "doing"),
            ("d", "del"),
            ("J/K", "move"),
            ("?", "help"),
            ("q", "quit"),
        ],
    );
}

fn draw_tree_row(
    buf: &mut Buffer,
    p: &Project,
    row: &Row,
    x0: u16,
    y: u16,
    max_x: u16,
    selected: bool,
) {
    let Some(item) = p.get(row.id) else { return };
    let done = item.status == Status::Done;
    // On the selected row everything is plain, then reversed as a whole.
    let style = |s: Style| {
        if selected {
            PLAIN
        } else if done {
            MUTED
        } else {
            s
        }
    };

    // Pad to the widest top-level number, so every row lines up.
    let num_w = p.children(None).count().to_string().len();
    let mut prefix = match row.number {
        Some(n) => format!("{n:>num_w$}. "),
        None => " ".repeat(num_w + 2),
    };
    if row.depth > 0 {
        for g in &row.guides {
            prefix.push_str(if *g { "|  " } else { "   " });
        }
        prefix.push_str(if row.last { "`- " } else { "|- " });
    }
    let t = p.tally_children(Some(item.id));
    let mut right = if t.total() > 0 {
        format!("{}/{}", t.done, t.total())
    } else {
        String::new()
    };
    if item.collapsed && t.total() > 0 {
        right.push_str("  +");
    }
    let x = x0 + 1;
    let room = (max_x - x) as usize;
    let fixed = prefix.width() + 4 + 6 + right.width() + 2;
    let title = fit(&item.title, room.saturating_sub(fixed));

    let icon_style = if item.status == Status::Doing {
        BOLD
    } else {
        PLAIN
    };
    let spans = [
        Span::styled(prefix, style(MUTED)),
        Span::styled(format!("{} ", item.status.icon()), style(icon_style)),
        Span::styled(
            format!("[{}] ", item.kind.tag()),
            style(kind_style(item.kind)),
        ),
        Span::styled(title, style(PLAIN)),
    ];
    if selected {
        buf.set_string(x0, y, " ".repeat((max_x - x0) as usize), PLAIN);
    }
    put(buf, x, y, &spans, max_x);
    if !right.is_empty() {
        put(
            buf,
            max_x - right.width() as u16 - 1,
            y,
            &[Span::styled(right, style(MUTED))],
            max_x,
        );
    }
    if selected {
        buf.set_style(
            Rect::new(x0, y, max_x - x0, 1),
            Style::new().add_modifier(Modifier::REVERSED),
        );
    }
}

fn field(name: &'static str, value: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![Span::styled(format!("  {name:<9}"), MUTED)];
    spans.extend(value);
    Line::from(spans)
}

fn tally_lines(t: &Tally, w: usize) -> Vec<Line<'static>> {
    let (done, doing, todo) = if w >= 36 {
        (" done", " doing", " todo")
    } else {
        ("", "", "")
    };
    vec![
        Line::from(vec![
            Span::raw("   (x) "),
            Span::raw(format!("{}{done}  ", t.done)),
            Span::styled("(~)", BOLD),
            Span::raw(format!(" {}{doing}  ( ) {}{todo}", t.doing, t.todo)),
        ]),
        Line::from([vec![Span::raw("   ")], percent(t)].concat()),
    ]
}

fn item_details(p: &Project, item: &Item, w: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (i, part) in wrap(&item.title, w.saturating_sub(8))
        .into_iter()
        .enumerate()
    {
        let lead = if i == 0 {
            vec![Span::raw(" "), tag(item.kind), Span::raw("  ")]
        } else {
            vec![Span::raw("        ")]
        };
        lines.push(Line::from([lead, vec![Span::styled(part, BOLD)]].concat()));
    }
    lines.push(Line::styled(
        format!(" {}", "-".repeat(w.saturating_sub(1))),
        MUTED,
    ));
    let bracket = item.status.icon().replace('(', "[").replace(')', "]");
    lines.push(field(
        "status",
        vec![
            Span::styled(format!("{bracket} "), BOLD),
            Span::raw(item.status.word()),
        ],
    ));
    let parent = match item.parent.and_then(|id| p.get(id)) {
        Some(par) => vec![
            tag(par.kind),
            Span::raw(format!(" {}", fit(&par.title, w.saturating_sub(18)))),
        ],
        None => vec![Span::raw("none (top level)")],
    };
    lines.push(field("parent", parent));
    lines.push(field(
        "created",
        vec![Span::raw(item.created.format("%Y-%m-%d").to_string())],
    ));
    lines.push(field(
        "updated",
        vec![Span::raw(item.updated.format("%Y-%m-%d %H:%M").to_string())],
    ));
    lines.push(Line::default());
    lines.push(Line::styled("  NOTES", MUTED));
    if item.notes.trim().is_empty() {
        lines.push(Line::from(vec![
            Span::styled("   none yet: press ", MUTED),
            Span::styled("e", KEY),
            Span::styled(" to add", MUTED),
        ]));
    } else {
        for l in wrap(&item.notes, w.saturating_sub(4)) {
            lines.push(Line::raw(format!("   {l}")));
        }
    }
    let kids = p.tally_children(Some(item.id));
    if kids.total() > 0 {
        lines.push(Line::default());
        lines.push(Line::styled("  TASKS", MUTED));
        lines.extend(tally_lines(&kids, w));
    }
    if item.parent.is_some() {
        lines.push(Line::default());
        lines.push(Line::styled("  SIBLINGS", MUTED));
        lines.extend(tally_lines(&p.tally_children(item.parent), w));
    }
    lines
}

fn project_details(p: &Project, w: usize) -> Vec<Line<'static>> {
    vec![
        Line::from(vec![
            Span::raw(" "),
            Span::styled(fit(&p.name, w - 1), BOLD),
        ]),
        Line::styled(format!(" {}", "-".repeat(w.saturating_sub(1))), MUTED),
        field(
            "folder",
            vec![Span::raw(fit(&display_path(&p.path), w.saturating_sub(12)))],
        ),
        field(
            "created",
            vec![Span::raw(p.created.format("%Y-%m-%d").to_string())],
        ),
        field(
            "updated",
            vec![Span::raw(p.updated.format("%Y-%m-%d %H:%M").to_string())],
        ),
    ]
}

// ---------------------------------------------------------------- popups

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(4));
    let h = h.min(area.height.saturating_sub(2));
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

fn popup(f: &mut Frame, r: Rect, title: Vec<Span<'static>>) {
    f.render_widget(Clear, r);
    let buf = f.buffer_mut();
    box_chars(buf, r, BOLD, '+', '-', '|');
    let mut t = vec![Span::raw(" ")];
    t.extend(title);
    t.push(Span::raw(" "));
    put(buf, r.x + 3, r.y, &t, r.right() - 1);
}

fn draw_help(f: &mut Frame, screen: Screen) {
    let keys: &[(&str, &str)] = match screen {
        Screen::Overview => &[
            ("enter", "open the selected project"),
            ("tab / arrows", "select another project"),
            ("n", "new project (folder, then name)"),
            ("r", "rename the project"),
            ("p", "change the project's folder (browse)"),
            ("x", "delete the project"),
            ("q / ctrl+c", "quit"),
        ],
        Screen::Project => &[
            ("j k / arrows", "move the selection"),
            ("enter / h l", "fold or unfold sub-items"),
            ("a", "add an item after the selected one"),
            ("s", "add a sub-item (tab: change its type)"),
            ("e", "edit title and notes"),
            ("t", "change the type"),
            ("space", "mark done / not done"),
            ("w", "mark doing / not doing"),
            ("d", "delete the item and its sub-items"),
            ("J / K", "move down / up among siblings"),
            ("tab / shift+tab", "next / previous project"),
            ("esc", "back to all projects"),
            ("q / ctrl+c", "quit"),
        ],
    };
    let r = centered(f.area(), 60, keys.len() as u16 + 4);
    popup(f, r, vec![Span::styled("help", BOLD)]);
    let buf = f.buffer_mut();
    for (i, (k, what)) in keys.iter().enumerate() {
        put(
            buf,
            r.x + 2,
            r.y + 2 + i as u16,
            &[Span::styled(format!("{k:<17}"), KEY), Span::raw(*what)],
            r.right() - 1,
        );
    }
}

/// A one-line field, scrolled so the cursor stays in view. Returns where the cursor goes.
fn line_field(buf: &mut Buffer, x: u16, y: u16, max_x: u16, field: &TextArea) -> Position {
    let w = (max_x - x) as usize;
    let text = field.text();
    let before: String = text.chars().take(field.cursor().1).collect();
    let skip = before.width().saturating_sub(w.saturating_sub(1));
    put(buf, x, y, &[Span::raw(skip_cols(&text, skip))], max_x);
    Position::new(x + (before.width() - skip) as u16, y)
}

fn draw_new_project(f: &mut Frame, app: &App) {
    let Mode::NewProject(np) = &app.mode else {
        return;
    };
    let r = centered(f.area(), 72, 12);
    popup(f, r, vec![Span::styled("new project", BOLD)]);
    let (x, max_x) = (r.x + 2, r.right() - 2);
    let w = (max_x - x) as usize;
    let label = |on: bool| if on { BOLD } else { MUTED };
    // The folder is checked as it is typed.
    let check = match app.check_path(np.folder.text().trim(), None) {
        Ok(path) => Span::styled(
            format!("\u{2713} {}", fit(&display_path(&path), w - 2)),
            Style::new().fg(Color::Green),
        ),
        Err(msg) => Span::styled(
            format!("\u{2717} {}", fit(&msg, w - 2)),
            Style::new().fg(Color::Red),
        ),
    };
    let buf = f.buffer_mut();

    put(
        buf,
        x,
        r.y + 2,
        &[Span::styled("Folder", label(!np.on_name))],
        max_x,
    );
    let folder_cursor = line_field(buf, x, r.y + 3, max_x, &np.folder);
    put(buf, x, r.y + 4, &[check], max_x);

    put(
        buf,
        x,
        r.y + 6,
        &[Span::styled("Name", label(np.on_name))],
        max_x,
    );
    let name_cursor = line_field(buf, x, r.y + 7, max_x, &np.name);
    if !np.name_edited && !np.name.text().is_empty() {
        put(
            buf,
            x,
            r.y + 8,
            &[Span::styled("from the folder's name", MUTED)],
            max_x,
        );
    }

    let enter = if np.on_name { "create" } else { "next" };
    let foot = hints(&[
        ("enter", enter),
        ("tab", "switch field"),
        ("ctrl+o", "browse"),
        ("esc", "cancel"),
    ]);
    put(buf, x, r.bottom() - 2, &foot, max_x);
    if let Some((msg, _)) = &app.message {
        put(
            buf,
            x,
            r.bottom() - 2,
            &[Span::styled(msg.clone(), ERROR)],
            max_x,
        );
    }
    f.set_cursor_position(if np.on_name {
        name_cursor
    } else {
        folder_cursor
    });
}

/// Cuts `s` from the left to `w` columns, keeping its end: `…/code/shop`.
fn fit_left(s: &str, w: usize) -> String {
    if s.width() <= w {
        return s.to_string();
    }
    let mut tail: Vec<char> = Vec::new();
    let mut used = 1;
    for c in s.chars().rev() {
        let cw = c.width().unwrap_or(0);
        if used + cw > w {
            break;
        }
        tail.push(c);
        used += cw;
    }
    format!("…{}", tail.into_iter().rev().collect::<String>())
}

fn draw_picker(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let tracked: Vec<(std::path::PathBuf, String)> = app
        .projects
        .iter()
        .map(|p| (p.path.clone(), p.name.clone()))
        .collect();
    let message = app.message.clone();
    let Mode::PickFolder(picker, _) = &mut app.mode else {
        return;
    };
    let r = centered(area, 76, area.height.saturating_sub(4).min(24));
    popup(f, r, vec![Span::styled("choose a folder", BOLD)]);
    let (x, max_x) = (r.x + 2, r.right() - 2);
    let w = (max_x - x) as usize;
    let buf = f.buffer_mut();

    put(
        buf,
        x,
        r.y + 2,
        &[Span::styled(fit_left(&display_path(&picker.dir), w), BOLD)],
        max_x,
    );
    let mut cursor = None;
    if picker.filter.is_empty() {
        put(
            buf,
            x,
            r.y + 3,
            &[Span::styled(
                "type to filter   ~ home   / top   . hidden folders",
                MUTED,
            )],
            max_x,
        );
    } else {
        let label = "filter: ";
        put(
            buf,
            x,
            r.y + 3,
            &[
                Span::styled(label, MUTED),
                Span::styled(picker.filter.clone(), BOLD),
            ],
            max_x,
        );
        cursor = Some(Position::new(
            (x + (label.len() + picker.filter.width()) as u16).min(max_x),
            r.y + 3,
        ));
    }
    buf.set_string(x, r.y + 4, "-".repeat(w), MUTED);

    // The rows, scrolled to keep the selection in view.
    let top = r.y + 5;
    let height = (r.bottom() - 3).saturating_sub(top) as usize;
    if picker.selected < picker.scroll {
        picker.scroll = picker.selected;
    } else if picker.selected >= picker.scroll + height {
        picker.scroll = picker.selected + 1 - height;
    }
    for (k, e) in picker
        .entries
        .iter()
        .enumerate()
        .skip(picker.scroll)
        .take(height)
    {
        let y = top + (k - picker.scroll) as u16;
        let selected = k == picker.selected;
        let (left, style) = match e.kind {
            EntryKind::UseThis => (
                "\u{2713} use this folder".to_string(),
                Style::new().fg(Color::Green).add_modifier(Modifier::BOLD),
            ),
            EntryKind::Parent => ("../".to_string(), MUTED),
            EntryKind::Folder => (format!("{}/", e.name), PLAIN),
        };
        let mut right = Vec::new();
        if e.kind != EntryKind::Parent {
            if let Some((_, name)) = tracked.iter().find(|(p, _)| *p == e.path) {
                right.push(Span::styled(
                    format!("tracked: {}", fit(name, 20)),
                    Style::new().fg(Color::Cyan),
                ));
            }
            if e.git {
                if !right.is_empty() {
                    right.push(Span::raw("  "));
                }
                right.push(Span::styled("git", MUTED));
            }
        }
        let rw: usize = right.iter().map(|s| s.width()).sum();
        if selected {
            buf.set_string(x - 1, y, " ".repeat(w + 2), PLAIN);
        }
        let style = if selected { PLAIN } else { style };
        put(
            buf,
            x,
            y,
            &[Span::styled(fit(&left, w.saturating_sub(rw + 2)), style)],
            max_x,
        );
        if !right.is_empty() {
            let right: Vec<Span> = right
                .into_iter()
                .map(|s| if selected { Span::raw(s.content) } else { s })
                .collect();
            put(buf, max_x - rw as u16, y, &right, max_x);
        }
        if selected {
            buf.set_style(
                Rect::new(x - 1, y, w as u16 + 2, 1),
                Style::new().add_modifier(Modifier::REVERSED),
            );
        }
    }
    let shown = picker.entries.len();
    if let Some(err) = &picker.error {
        put(
            buf,
            x,
            top + shown as u16,
            &[Span::styled(err.clone(), ERROR)],
            max_x,
        );
    } else if picker.folder_count() == 0 && height > shown {
        let what = if picker.filter.is_empty() {
            "no folders here"
        } else {
            "no folder matches"
        };
        put(
            buf,
            x,
            top + shown as u16,
            &[Span::styled(what, MUTED)],
            max_x,
        );
    }

    let foot = hints(&[
        ("enter", "open"),
        ("tab", "pick"),
        ("\u{2190}", "up"),
        ("esc", "cancel"),
    ]);
    put(buf, x, r.bottom() - 2, &foot, max_x);
    if let Some((msg, _)) = &message {
        put(
            buf,
            x,
            r.bottom() - 2,
            &[Span::styled(msg.clone(), ERROR)],
            max_x,
        );
    }
    if let Some(c) = cursor {
        f.set_cursor_position(c);
    }
}

fn draw_edit(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let kind = match &app.mode {
        Mode::Edit(e) => app.project().and_then(|p| p.get(e.id)).map(|i| i.kind),
        _ => None,
    };
    let Mode::Edit(edit) = &mut app.mode else {
        return;
    };
    let r = centered(area, 72, 18);
    let mut title = vec![Span::styled("edit ", BOLD)];
    if let Some(k) = kind {
        title.push(tag(k));
    }
    popup(f, r, title);
    let (x, max_x) = (r.x + 2, r.right() - 2);
    let w = (max_x - x) as usize;
    let label = |on: bool| if on { BOLD } else { MUTED };
    let buf = f.buffer_mut();

    put(
        buf,
        x,
        r.y + 2,
        &[Span::styled("Title", label(!edit.on_notes))],
        max_x,
    );
    let title_cursor = line_field(buf, x, r.y + 3, max_x, &edit.title);

    put(
        buf,
        x,
        r.y + 5,
        &[Span::styled("Notes", label(edit.on_notes))],
        max_x,
    );
    let notes_top = r.y + 6;
    let notes_h = (r.bottom() - 3).saturating_sub(notes_top) as usize;
    // Wrap by width, tracking where the cursor lands.
    let (crow, ccol) = edit.notes.cursor();
    let mut visual: Vec<String> = Vec::new();
    let mut cursor = (0usize, 0usize);
    for (i, line) in edit.notes.lines().iter().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let chunks: Vec<String> = if chars.is_empty() {
            vec![String::new()]
        } else {
            chars.chunks(w.max(1)).map(|c| c.iter().collect()).collect()
        };
        if i == crow {
            let r = (ccol / w.max(1)).min(chunks.len() - 1);
            let before: String = chars[r * w.max(1)..ccol].iter().collect();
            cursor = (visual.len() + r, before.width());
        }
        visual.extend(chunks);
    }
    if cursor.0 < edit.notes_scroll {
        edit.notes_scroll = cursor.0;
    } else if cursor.0 >= edit.notes_scroll + notes_h {
        edit.notes_scroll = cursor.0 + 1 - notes_h;
    }
    for (k, l) in visual
        .iter()
        .skip(edit.notes_scroll)
        .take(notes_h)
        .enumerate()
    {
        put(
            buf,
            x,
            notes_top + k as u16,
            &[Span::raw(l.clone())],
            max_x + 1,
        );
    }
    let notes_cursor = Position::new(
        x + cursor.1 as u16,
        notes_top + (cursor.0 - edit.notes_scroll) as u16,
    );

    let foot = hints(&[
        ("tab", "switch field"),
        ("ctrl+s", "save"),
        ("esc", "cancel"),
    ]);
    put(buf, x, r.bottom() - 2, &foot, max_x);
    if let Some((msg, _)) = &app.message {
        put(
            buf,
            x,
            r.bottom() - 2,
            &[Span::styled(msg.clone(), ERROR)],
            max_x,
        );
    }
    f.set_cursor_position(if edit.on_notes {
        notes_cursor
    } else {
        title_cursor
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_and_wraps() {
        assert_eq!(fit("hello world", 8), "hello w…");
        assert_eq!(fit("hi", 8), "hi");
        assert_eq!(wrap("one two three", 7), vec!["one two", "three"]);
        assert_eq!(wrap("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        assert_eq!(wrap("a\n\nb", 4), vec!["a", "", "b"]);
    }
}

#[cfg(test)]
mod snapshots {
    //! `cargo test snapshot -- --ignored --nocapture` prints the screens drawn from sample data.

    use std::path::PathBuf;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use crate::app::App;
    use crate::model::{Kind, Project, Status};
    use crate::store::Store;

    fn sample(dir: &std::path::Path) -> Store {
        let store = Store::at(dir.join("data")).unwrap();
        let mut p = Project::new("My Project".into(), dir.join("my"));
        let b = p.add_item(
            Kind::Bug,
            "Login crashes on empty password".into(),
            None,
            None,
        );
        for (t, s) in [
            ("Reproduce on staging", Status::Done),
            ("Add null check in auth handler", Status::Doing),
            ("Write regression test", Status::Todo),
        ] {
            let id = p.add_item(Kind::Task, t.into(), Some(b), None);
            p.edit_item(id, |i| i.status = s);
        }
        let f = p.add_item(Kind::Feature, "Dark mode".into(), None, None);
        p.edit_item(f, |i| {
            i.status = Status::Doing;
            i.notes = "Follow the system theme by default.\nToggle lives in settings.".into()
        });
        for (t, s) in [
            ("Define colour tokens", Status::Done),
            ("Theme toggle in settings", Status::Doing),
            ("Persist choice across sessions", Status::Todo),
        ] {
            let id = p.add_item(Kind::Task, t.into(), Some(f), None);
            p.edit_item(id, |i| i.status = s);
        }
        let e = p.add_item(Kind::Feature, "Export to CSV".into(), None, None);
        p.add_item(Kind::Task, "Pick columns".into(), Some(e), None);
        p.add_item(Kind::Task, "Write file".into(), Some(e), None);
        p.edit_item(e, |i| i.collapsed = true);
        p.add_item(Kind::Task, "Update README screenshots".into(), None, None);
        let c = p.add_item(Kind::Chore, "Bump dependencies".into(), None, None);
        p.add_item(Kind::Task, "Run cargo update".into(), Some(c), None);
        let ci = p.add_item(Kind::Task, "Set up CI".into(), None, None);
        p.edit_item(ci, |i| i.status = Status::Done);
        p.add_item(
            Kind::Note,
            "Ask Sam about the release date".into(),
            None,
            None,
        );
        std::fs::create_dir_all(&p.path).unwrap();
        store.save(&p).unwrap();
        let mut w = Project::new("Website".into(), dir.join("web"));
        w.add_item(
            Kind::Bug,
            "Cart total rounds the wrong way".into(),
            None,
            None,
        );
        w.updated -= chrono::Duration::days(2);
        store.save(&w).unwrap();
        store
    }

    fn screen(app: &mut App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| super::draw(f, app)).unwrap();
        let buf = t.backend().buffer();
        (0..h)
            .map(|y| {
                (0..w)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn key(app: &mut App, c: KeyCode) {
        app.on_key(KeyEvent::new(c, KeyModifiers::NONE));
    }

    #[test]
    #[ignore]
    fn snapshot() {
        let dir = std::env::temp_dir().join(format!("kit-snap-{}", std::process::id()));
        let store = sample(&dir);
        // Started outside any project: the overview.
        let mut app = App::new(store, PathBuf::from("/")).unwrap();
        println!("{}\n", screen(&mut app, 100, 26));
        key(&mut app, KeyCode::Char('n'));
        println!("{}\n", screen(&mut app, 100, 26));
        key(&mut app, KeyCode::Char('x'));
        println!("{}\n", screen(&mut app, 100, 26));
        key(&mut app, KeyCode::Backspace);
        app.on_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
        key(&mut app, KeyCode::Char('t'));
        key(&mut app, KeyCode::Char('m'));
        println!("{}\n", screen(&mut app, 100, 26));
        key(&mut app, KeyCode::Esc);
        key(&mut app, KeyCode::Esc);
        key(&mut app, KeyCode::Esc);
        // Started inside a project's folder: its view.
        let store = Store::at(dir.join("data")).unwrap();
        let mut app = App::new(store, dir.join("my")).unwrap();
        println!("{}\n", screen(&mut app, 80, 24));
        key(&mut app, KeyCode::Esc);
        println!("{}\n", screen(&mut app, 80, 24));
        key(&mut app, KeyCode::Enter);
        for _ in 0..6 {
            key(&mut app, KeyCode::Down);
        }
        println!("{}\n", screen(&mut app, 100, 26));
        key(&mut app, KeyCode::Up);
        key(&mut app, KeyCode::Up);
        key(&mut app, KeyCode::Char('a'));
        println!(
            "{}\n",
            screen(&mut app, 100, 26)
                .lines()
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .join("\n")
        );
        key(&mut app, KeyCode::Esc);
        key(&mut app, KeyCode::Char('s'));
        for c in "Add keyboard shortcut".chars() {
            key(&mut app, KeyCode::Char(c));
        }
        println!(
            "{}\n",
            screen(&mut app, 100, 26)
                .lines()
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .join("\n")
        );
        key(&mut app, KeyCode::Enter);
        key(&mut app, KeyCode::Char('e'));
        println!("{}\n", screen(&mut app, 100, 26));
        key(&mut app, KeyCode::Esc);
        key(&mut app, KeyCode::Char('?'));
        println!("{}\n", screen(&mut app, 100, 26));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
