//! Drawing the screens.
//!
//! Colours are only the terminal's own: its default foreground and background, its 8 ANSI
//! colours, and bold, dim and reverse. Nothing sets an RGB value or a background, so the app
//! follows whatever palette the terminal uses.
//!
//! Lines are ASCII (`+-|`) unless Unicode box drawing is turned on (`--unicode`).

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Clear;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use std::cell::Cell;

use crate::anim::{Effect, ease_out, hash};
use crate::app::{App, Focus, Mode, Prompt, Row, Screen, TypeChoice, display_path};
use crate::model::{Item, Kind, Project, Status, Tally, ago, now};
use crate::picker::EntryKind;
use crate::remind;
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

/// The characters lines are drawn with.
struct Glyphs {
    /// Corners: top left, top right, bottom left, bottom right.
    corners: [char; 4],
    h: char,
    v: char,
    /// Where a separator meets the frame: left, right, top, bottom.
    joins: [char; 4],
    /// A selected card's box: corners, then horizontal.
    heavy: [char; 5],
    /// Tree guides: a line going on, a middle child, the last child.
    guide: &'static str,
    tee: &'static str,
    elbow: &'static str,
}

const ASCII: Glyphs = Glyphs {
    corners: ['+'; 4],
    h: '-',
    v: '|',
    joins: ['+'; 4],
    heavy: ['#', '#', '#', '#', '='],
    guide: "|  ",
    tee: "|- ",
    elbow: "`- ",
};

const UNICODE: Glyphs = Glyphs {
    corners: ['\u{250c}', '\u{2510}', '\u{2514}', '\u{2518}'],
    h: '\u{2500}',
    v: '\u{2502}',
    joins: ['\u{251c}', '\u{2524}', '\u{252c}', '\u{2534}'],
    heavy: ['\u{250f}', '\u{2513}', '\u{2517}', '\u{251b}', '\u{2501}'],
    guide: "\u{2502}  ",
    tee: "\u{251c}\u{2500} ",
    elbow: "\u{2514}\u{2500} ",
};

thread_local! {
    static USE_UNICODE: Cell<bool> = const { Cell::new(false) };
}

/// Draws lines with Unicode box characters instead of ASCII (on this thread).
pub fn set_unicode(on: bool) {
    USE_UNICODE.with(|u| u.set(on));
}

fn g() -> &'static Glyphs {
    if USE_UNICODE.with(|u| u.get()) {
        &UNICODE
    } else {
        &ASCII
    }
}

/// A horizontal rule `w` columns wide.
fn rule(w: usize) -> String {
    g().h.to_string().repeat(w)
}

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
        let msg = "Make the terminal larger (40x12 at least).";
        for (y, line) in wrap(msg, area.width as usize).iter().enumerate() {
            if y < area.height as usize {
                f.buffer_mut()
                    .set_stringn(0, y as u16, line, area.width as usize, PLAIN);
            }
        }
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
    box_chars(buf, r, MUTED, false);
    let max = r.width.saturating_sub(8) as usize;
    if !note.is_empty() && max >= 8 {
        buf.set_string(r.x + 3, r.y, format!(" {} ", fit(note, max - 2)), MUTED);
    }
}

/// A box around `r`; `heavy` for the selected card.
fn box_chars(buf: &mut Buffer, r: Rect, style: Style, heavy: bool) {
    if r.width < 2 || r.height < 2 {
        return;
    }
    let gl = g();
    let (corners, h, v) = if heavy {
        let [a, b, c, d, h] = gl.heavy;
        // ASCII keeps `|` sides on the selected card; Unicode uses heavy ones.
        let v = if h == '=' { gl.v } else { '\u{2503}' };
        ([a, b, c, d], h, v)
    } else {
        (gl.corners, gl.h, gl.v)
    };
    let (x1, y1) = (r.right() - 1, r.bottom() - 1);
    let hs: String = std::iter::repeat_n(h, (r.width - 2) as usize).collect();
    for (y, l, rr) in [(r.y, corners[0], corners[1]), (y1, corners[2], corners[3])] {
        buf.set_string(r.x, y, l.to_string(), style);
        buf.set_string(r.x + 1, y, &hs, style);
        buf.set_string(x1, y, rr.to_string(), style);
    }
    for y in r.y + 1..y1 {
        buf.set_string(r.x, y, v.to_string(), style);
        buf.set_string(x1, y, v.to_string(), style);
    }
}

/// A full-width `+-----+` across the frame at row `y`.
fn hsep(buf: &mut Buffer, r: Rect, y: u16) {
    let gl = g();
    buf.set_string(r.x, y, gl.joins[0].to_string(), MUTED);
    buf.set_string(r.x + 1, y, rule((r.width - 2) as usize), MUTED);
    buf.set_string(r.right() - 1, y, gl.joins[1].to_string(), MUTED);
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

/// A progress bar `w` cells wide, filled to `frac` (0 to 1). Unicode bars fill in eighths,
/// so a moving bar glides instead of jumping a cell at a time.
fn bar(frac: f64, w: usize) -> Vec<Span<'static>> {
    let frac = frac.clamp(0.0, 1.0);
    let green = Style::new().fg(Color::Green);
    let (filled, empty) = if USE_UNICODE.with(|u| u.get()) {
        const PARTS: [char; 7] = [
            '\u{258f}', '\u{258e}', '\u{258d}', '\u{258c}', '\u{258b}', '\u{258a}', '\u{2589}',
        ];
        let eighths = (frac * w as f64 * 8.0).round() as usize;
        let mut filled = "\u{2588}".repeat(eighths / 8);
        if !eighths.is_multiple_of(8) && eighths / 8 < w {
            filled.push(PARTS[eighths % 8 - 1]);
        }
        let used = filled.chars().count();
        (filled, "\u{2591}".repeat(w.saturating_sub(used)))
    } else {
        let full = (frac * w as f64).round() as usize;
        ("#".repeat(full), ".".repeat(w - full))
    };
    vec![Span::styled(filled, green), Span::styled(empty, MUTED)]
}

/// `[bar]  33%  1/3`, with the bar and the percentage at `shown` (moving towards the tally).
fn progress(t: &Tally, shown: f64, w: usize) -> Vec<Span<'static>> {
    let mut v = bar(shown, w);
    v.push(Span::styled(
        // Floored like `Tally::percent`, so 5/8 reads 62% everywhere.
        format!(" {:>3}%", (shown * 100.0 + 1e-9).floor() as usize),
        BOLD,
    ));
    v.push(Span::styled(format!("  {}/{}", t.done, t.total()), MUTED));
    v
}

fn frac(t: &Tally) -> f64 {
    if t.total() == 0 {
        0.0
    } else {
        t.done as f64 / t.total() as f64
    }
}

/// A band of `color` running across the row from left to right, `t` of the way.
fn sweep(buf: &mut Buffer, x0: u16, max_x: u16, y: u16, color: Color, t: f64) {
    let w = (max_x - x0) as f64;
    let band = 10.0;
    let head = -band + (w + band * 2.0) * t;
    for x in x0..max_x {
        let d = head - (x - x0) as f64;
        if (0.0..band).contains(&d) {
            let mut style = Style::new().fg(color).add_modifier(Modifier::REVERSED);
            if d < 1.0 {
                style = style.add_modifier(Modifier::BOLD);
            }
            buf[(x, y)].set_style(style);
        }
    }
}

/// Sparkles twinkling in the blank cells of a row, thinning out as `t` goes to 1.
fn sparkle(buf: &mut Buffer, x0: u16, max_x: u16, y: u16, t: f64, elapsed_ms: u64) {
    let chars: [&str; 4] = if USE_UNICODE.with(|u| u.get()) {
        ["\u{2726}", "\u{2727}", "\u{00b7}", "*"]
    } else {
        ["*", "+", ".", "'"]
    };
    const COLORS: [Color; 4] = [Color::Yellow, Color::Green, Color::Magenta, Color::Cyan];
    let frame = elapsed_ms / 70;
    let density = 4 + (t * 16.0) as u64;
    // Only in open space: a blank cell between blanks, never the gap between two words.
    let blank: Vec<bool> = (x0..max_x).map(|x| buf[(x, y)].symbol() == " ").collect();
    for x in x0..max_x {
        let i = (x - x0) as usize;
        let open = |j: Option<usize>| j.is_none_or(|j| blank.get(j).copied().unwrap_or(true));
        if !blank[i] || !open(i.checked_sub(1)) || !open(Some(i + 1)) {
            continue;
        }
        let h = hash(x as u64, y as u64, frame);
        if h.is_multiple_of(density) {
            let style = Style::new()
                .fg(COLORS[((h >> 8) % 4) as usize])
                .add_modifier(Modifier::BOLD);
            buf.set_string(x, y, chars[((h >> 16) % 4) as usize], style);
        }
    }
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
    let typed = app.anims.t(|e| matches!(e, Effect::Typewriter));
    let buf = f.buffer_mut();
    if let Some((msg, err)) = &app.message {
        let shown: String = match typed {
            Some(t) => {
                let n = (msg.chars().count() as f64 * t).ceil() as usize;
                msg.chars().take(n).collect()
            }
            None => msg.clone(),
        };
        put(
            buf,
            x,
            y,
            &[Span::styled(shown, if *err { ERROR } else { BOLD })],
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
                Prompt::Search => vec![Span::styled("Search: ", BOLD)],
                Prompt::Remind(_) => vec![
                    Span::styled("Remind at ", BOLD),
                    Span::styled("(in 2h, fri 9:00; empty removes)", MUTED),
                    Span::styled(": ", BOLD),
                ],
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
        // On start, the banner is drawn from left to right behind a bright edge.
        let reveal = app
            .anims
            .t(|e| matches!(e, Effect::Banner))
            .map(|t| (ease_out(t) * (BANNER[0].len() + 4) as f64) as usize);
        for (i, line) in BANNER.iter().enumerate() {
            for (col, ch) in line.chars().enumerate() {
                let style = match reveal {
                    Some(r) if col >= r => continue,
                    Some(r) if col + 2 >= r => {
                        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
                    }
                    _ => KEY,
                };
                buf.set_string(inner_x + col as u16, y + i as u16, ch.to_string(), style);
            }
        }
        put(buf, sx, y, &[stats_projects], inner_r);
        put(buf, sx, y + 1, &[stats_items], inner_r);
        let room = inner_r.saturating_sub(sx + 1) as usize;
        let mut p = vec![Span::raw(" ")];
        if room >= 22 {
            p.extend(progress(&total, frac(&total), (room - 14).min(20)));
        } else {
            p.extend(percent(&total));
        }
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
            let p = &app.projects[i];
            let shown = app.anims.bar_value(&p.id, None, frac(&p.tally()));
            let card = Rect::new(x, y, CARD_W, 7);
            draw_card(buf, card, p, i == app.current, shown);
            for fr in app.anims.frames(
                |e| matches!(e, Effect::Sparkle { project, item: None } if *project == p.id),
            ) {
                sparkle(
                    buf,
                    card.x + 1,
                    card.right() - 1,
                    card.y + 1,
                    fr.t,
                    fr.elapsed_ms,
                );
            }
        }
    }
    y += 7;
    hsep(buf, r, y);
    y += 1;

    // Items in progress, then open bugs, across every project.
    let (doing, bugs) = app.overview_list();
    let list_end = footer_y - 1;
    if y < list_end {
        let width = (inner_r - inner_x) as usize;
        let list_sel = (app.focus == Focus::List).then_some(app.list_sel);
        // Share the room: each section gets what it needs, bugs first in line for the rest.
        let room = (list_end - y) as usize;
        let want_doing = doing.len().max(1) + 1;
        let doing_room = if bugs.is_empty() {
            room
        } else {
            want_doing.min(room.saturating_sub(3).max(room / 2))
        };
        let sections = [
            (
                "IN PROGRESS",
                "Nothing in progress: press w on an item.",
                &doing,
                0,
                doing_room,
            ),
            (
                "OPEN BUGS",
                "No open bugs.",
                &bugs,
                doing.len(),
                room - doing_room,
            ),
        ];
        for (title, empty, entries, offset, room) in sections {
            if room == 0 {
                continue;
            }
            put(
                buf,
                inner_x,
                y,
                &[Span::styled(format!(" {title} ({})", entries.len()), BOLD)],
                inner_r,
            );
            let lines = room - 1;
            if entries.is_empty() && lines > 0 {
                put(
                    buf,
                    inner_x,
                    y + 1,
                    &[Span::styled(format!(" {empty}"), MUTED)],
                    inner_r,
                );
            }
            // Scroll so the selected entry stays in view.
            let local_sel = list_sel
                .filter(|s| *s >= offset && *s < offset + entries.len())
                .map(|s| s - offset);
            let first = local_sel.map_or(0, |s| (s + 1).saturating_sub(lines));
            for (k, &(pi, id)) in entries.iter().enumerate().skip(first).take(lines) {
                let row = y + 1 + (k - first) as u16;
                if lines > 1
                    && k + 1 - first == lines
                    && entries.len() > k + 1
                    && local_sel != Some(k)
                {
                    put(
                        buf,
                        inner_x,
                        row,
                        &[Span::styled(
                            format!(" … and {} more", entries.len() - k),
                            MUTED,
                        )],
                        inner_r,
                    );
                    break;
                }
                draw_list_row(
                    buf,
                    &app.projects[pi],
                    id,
                    inner_x,
                    inner_r,
                    row,
                    width,
                    local_sel == Some(k),
                );
            }
            y += room as u16;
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
            ("j/k", "items"),
            ("n", "new project"),
            ("r", "rename"),
            ("p", "folder"),
            ("x", "delete"),
            ("u", "undo"),
            ("t", "terminal"),
            ("tab", "next project"),
            ("?", "help"),
            ("q", "quit"),
        ],
    );
}

/// One line of the start screen's list: `#12 [BUG] title     Project   33%  1/3`.
#[allow(clippy::too_many_arguments)]
fn draw_list_row(
    buf: &mut Buffer,
    p: &Project,
    id: u64,
    x0: u16,
    max_x: u16,
    y: u16,
    width: usize,
    selected: bool,
) {
    let Some(item) = p.get(id) else { return };
    let style = |s: Style| if selected { PLAIN } else { s };
    let right_w = 12;
    let proj_w = (width / 4).clamp(10, 24);
    let id_txt = format!("#{}", item.id);
    // The project's column starts at `proj_x`; the title ends two columns before it.
    let proj_x = width.saturating_sub(right_w + proj_w + 2);
    let lead = 1 + id_txt.len() + 1 + 6 + if item.pinned { 2 } else { 0 };
    let title_w = proj_x.saturating_sub(lead + 2);
    if selected {
        buf.set_string(x0, y, " ".repeat((max_x - x0) as usize), PLAIN);
    }
    let mut spans = vec![
        Span::raw(" "),
        Span::styled(format!("{id_txt} "), style(MUTED)),
        Span::styled(
            format!("[{}]", item.kind.tag()),
            style(kind_style(item.kind)),
        ),
        Span::raw(" "),
    ];
    if item.pinned {
        spans.push(Span::styled("* ", style(BOLD)));
    }
    spans.push(Span::raw(fit(&item.title, title_w)));
    put(buf, x0, y, &spans, max_x);
    let px = x0 + proj_x as u16;
    put(
        buf,
        px,
        y,
        &[Span::styled(fit(&p.name, proj_w), style(MUTED))],
        max_x,
    );
    let t = p.tally_children(Some(item.id));
    let right = if t.total() > 0 {
        vec![
            Span::styled(format!("{:>3}%", t.percent()), style(BOLD)),
            Span::styled(format!("  {}/{}", t.done, t.total()), style(MUTED)),
        ]
    } else {
        vec![Span::styled(
            format!("{} {}", item.status.icon(), item.status.word()),
            style(MUTED),
        )]
    };
    let rw: usize = right.iter().map(|s| s.width()).sum();
    put(buf, max_x.saturating_sub(rw as u16 + 2), y, &right, max_x);
    if selected {
        buf.set_style(
            Rect::new(x0, y, max_x - x0, 1),
            Style::new().add_modifier(Modifier::REVERSED),
        );
    }
}

fn draw_card(buf: &mut Buffer, r: Rect, p: &Project, selected: bool, shown: f64) {
    if selected {
        box_chars(buf, r, BOLD, true);
    } else {
        box_chars(buf, r, MUTED, false);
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
    pct.extend(progress(&p.tally(), shown, 10));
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

    // Project tabs, with the open one kept in view, and the project's progress.
    let shown = app.anims.bar_value(&project.id, None, frac(&tally));
    let done = progress(&tally, shown, if inner_w >= 70 { 12 } else { 6 });
    let done_w = done.iter().map(|s| s.width()).sum::<usize>() as u16;
    let tabs_max = inner_r.saturating_sub(done_w + 3);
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
    put(buf, inner_r - done_w - 1, r.y + 1, &done, inner_r);
    for fr in app
        .anims
        .frames(|e| matches!(e, Effect::Sparkle { project: p, item: None } if *p == project.id))
    {
        sparkle(buf, inner_x, inner_r, r.y + 1, fr.t, fr.elapsed_ms);
    }
    hsep(buf, r, r.y + 2);
    hsep(buf, r, footer_y - 1);
    if details_w > 0 {
        let gl = g();
        buf.set_string(split, r.y + 2, gl.joins[2].to_string(), MUTED);
        buf.set_string(split, footer_y - 1, gl.joins[3].to_string(), MUTED);
        for y in r.y + 3..footer_y - 1 {
            buf.set_string(split, y, gl.v.to_string(), MUTED);
        }
    }
    let mut head = vec![Span::styled("TREE", BOLD)];
    if !app.filter.is_empty() {
        head.push(Span::styled("  search: ", MUTED));
        head.push(Span::styled(
            app.filter.clone(),
            Style::new().fg(Color::Yellow),
        ));
        head.push(Span::styled("  (esc clears)", MUTED));
    }
    if app.state.hide_done {
        let hidden = project
            .items
            .iter()
            .filter(|i| i.status == Status::Done)
            .count();
        head.push(Span::styled(format!("  {hidden} done hidden"), MUTED));
    }
    put(buf, inner_x + 1, r.y + 3, &head, split);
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
    if rows.is_empty() && !project.items.is_empty() {
        put(
            buf,
            inner_x + 1,
            top,
            &[Span::styled("Nothing matches.", MUTED)],
            split,
        );
    } else if rows.is_empty() {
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
    // When a project opens, its rows come in from the top.
    let cascade = app
        .anims
        .t(|e| matches!(e, Effect::Cascade { project: p } if *p == project.id))
        .map_or(usize::MAX, |t| (ease_out(t) * (height + 1) as f64) as usize);
    let mut row_y = Vec::new();
    for (k, row) in rows
        .iter()
        .skip(app.tree_scroll)
        .take(height.min(cascade))
        .enumerate()
    {
        let y = top + k as u16;
        let selected = Some(row.id) == app.selected;
        draw_tree_row(buf, project, row, inner_x, y, split, selected, &app.filter);
        row_y.push((row.id, y));
    }
    // Rows that just changed: a sweep of colour, or sparkles when all under it is done.
    for fr in app.anims.frames(|e| {
        matches!(e, Effect::Sweep { project: p, .. } | Effect::Sparkle { project: p, item: Some(_) }
            if *p == project.id)
    }) {
        let id = match fr.effect {
            Effect::Sweep { item, .. } => *item,
            Effect::Sparkle { item: Some(i), .. } => *i,
            _ => continue,
        };
        let Some(&(_, y)) = row_y.iter().find(|(r, _)| *r == id) else {
            continue;
        };
        match fr.effect {
            Effect::Sweep { color, .. } => sweep(buf, inner_x, split, y, *color, fr.t),
            // The row's own blanks are few, so the rows around it twinkle too.
            _ => {
                for sy in y.saturating_sub(1)..=(y + 1).min(footer_y - 2) {
                    sparkle(buf, inner_x, split, sy, fr.t, fr.elapsed_ms);
                }
            }
        }
    }
    if app.tree_scroll > 0 {
        buf.set_string(split - 1, top, "^", MUTED);
    }
    if app.tree_scroll + height < rows.len() {
        buf.set_string(split - 1, top + height as u16 - 1, "v", MUTED);
    }

    // The details of the selected item, or of the project.
    if details_w > 0 {
        let lines = match app.selected.and_then(|s| project.get(s)) {
            Some(item) => item_details(app, project, item, details_w as usize - 2),
            None => project_details(project, details_w as usize - 2),
        };
        for (k, line) in lines.iter().take(height).enumerate() {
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
            ("space", "done"),
            ("w", "doing"),
            ("/", "search"),
            ("H", "hide done"),
            ("u", "undo"),
            ("d", "del"),
            ("t", "terminal"),
            ("T", "type"),
            ("p", "pin"),
            ("r", "remind"),
            ("J/K", "move"),
            ("</>", "outdent/indent"),
            ("?", "help"),
            ("q", "quit"),
        ],
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_tree_row(
    buf: &mut Buffer,
    p: &Project,
    row: &Row,
    x0: u16,
    y: u16,
    max_x: u16,
    selected: bool,
    filter: &str,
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

    // The item's id, padded to the widest id so every row lines up.
    let id_w = p.next_id.saturating_sub(1).max(1).to_string().len() + 1;
    let id = format!("{:>id_w$} ", format!("#{}", item.id));
    let gl = g();
    let mut prefix = String::new();
    if row.depth > 0 {
        for guide in &row.guides {
            prefix.push_str(if *guide { gl.guide } else { "   " });
        }
        prefix.push_str(if row.last { gl.elbow } else { gl.tee });
    }
    let t = p.tally_children(Some(item.id));
    let ready = p.ready_to_close(item.id);
    let mut right = if t.total() > 0 {
        format!("{}/{}", t.done, t.total())
    } else {
        String::new()
    };
    if ready {
        right.push_str(" all done");
    }
    if item.collapsed && t.total() > 0 {
        right.push_str("  +");
    }
    // A reminder, left of the progress: when it comes, or that it went off.
    let reminder = remind::mark(item, now()).map(|m| {
        let style = if m == "@ due" {
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            MUTED
        };
        (m, style)
    });
    let rem_w = reminder
        .as_ref()
        .map_or(0, |(m, _)| m.width() + if right.is_empty() { 0 } else { 2 });
    let x = x0 + 1;
    let room = (max_x - x) as usize;
    let pin = if item.pinned { "* " } else { "" };
    let fixed = id.width() + prefix.width() + 4 + 6 + pin.len() + right.width() + rem_w + 2;
    let title = fit(&item.title, room.saturating_sub(fixed));

    let icon_style = if item.status == Status::Doing {
        BOLD
    } else {
        PLAIN
    };
    let mut spans = vec![
        Span::styled(id, style(MUTED)),
        Span::styled(prefix, style(MUTED)),
        Span::styled(format!("{} ", item.status.icon()), style(icon_style)),
        Span::styled(
            format!("[{}] ", item.kind.tag()),
            style(kind_style(item.kind)),
        ),
    ];
    if item.pinned {
        spans.push(Span::styled(
            pin,
            style(Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
        ));
    }
    spans.extend(highlight(&title, filter, style(PLAIN)));
    if selected {
        buf.set_string(x0, y, " ".repeat((max_x - x0) as usize), PLAIN);
    }
    put(buf, x, y, &spans, max_x);
    if let Some((m, s)) = reminder {
        let rx = max_x.saturating_sub((right.width() + rem_w) as u16 + 1);
        if rx > x {
            put(buf, rx, y, &[Span::styled(m, style(s))], max_x);
        }
    }
    if !right.is_empty() {
        let right_style = if ready {
            Style::new().fg(Color::Green)
        } else {
            MUTED
        };
        put(
            buf,
            max_x - right.width() as u16 - 1,
            y,
            &[Span::styled(right, style(right_style))],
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

/// The text with each match of the search underlined (any case).
fn highlight(text: &str, filter: &str, base: Style) -> Vec<Span<'static>> {
    let needle = filter.to_lowercase();
    if needle.is_empty() || needle.starts_with('#') {
        return vec![Span::styled(text.to_string(), base)];
    }
    // Work on chars so lowercasing never shifts byte offsets.
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let n: Vec<char> = needle.chars().collect();
    let mut out = Vec::new();
    let (mut i, mut start) = (0, 0);
    while i + n.len() <= lower.len() {
        if lower[i..i + n.len()] == n[..] {
            if start < i {
                out.push(Span::styled(
                    chars[start..i].iter().collect::<String>(),
                    base,
                ));
            }
            out.push(Span::styled(
                chars[i..i + n.len()].iter().collect::<String>(),
                base.add_modifier(Modifier::UNDERLINED | Modifier::BOLD),
            ));
            i += n.len();
            start = i;
        } else {
            i += 1;
        }
    }
    if start < chars.len() {
        out.push(Span::styled(
            chars[start..].iter().collect::<String>(),
            base,
        ));
    }
    out
}

fn field(name: &'static str, value: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![Span::styled(format!("  {name:<9}"), MUTED)];
    spans.extend(value);
    Line::from(spans)
}

fn tally_lines(t: &Tally, w: usize, shown: f64) -> Vec<Line<'static>> {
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
        Line::from(
            [
                vec![Span::raw("   ")],
                progress(t, shown, w.saturating_sub(18).min(16)),
            ]
            .concat(),
        ),
    ]
}

fn item_details(app: &App, p: &Project, item: &Item, w: usize) -> Vec<Line<'static>> {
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
        format!(" {}", rule(w.saturating_sub(1))),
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
    lines.push(field(
        "id",
        vec![
            Span::styled(format!("#{}", item.id), BOLD),
            Span::styled(
                if item.pinned { "  pinned" } else { "" },
                Style::new().fg(Color::Yellow),
            ),
        ],
    ));
    if let Some(t) = item.remind_at {
        let (note, s) = match remind::mark(item, now()) {
            _ if item.reminded => ("  sent", MUTED),
            Some(m) if m == "@ due" => ("  due", Style::new().fg(Color::Yellow)),
            _ => ("", MUTED),
        };
        lines.push(field(
            "remind",
            vec![Span::raw(remind::long(t)), Span::styled(note, s)],
        ));
    }
    // The way down from the top level, one ancestor per line.
    let ancestors = p.ancestors(item.id);
    if ancestors.is_empty() {
        lines.push(field("under", vec![Span::styled("top level", MUTED)]));
    }
    for (k, a) in ancestors.iter().enumerate() {
        let indent = " ".repeat(k * 2);
        let lead = if k == 0 { "under" } else { "" };
        lines.push(field(
            lead,
            vec![
                Span::styled(format!("{indent}#{} ", a.id), MUTED),
                tag(a.kind),
                Span::raw(format!(
                    " {}",
                    fit(&a.title, w.saturating_sub(20 + indent.len()))
                )),
            ],
        ));
    }
    // The date, and how long ago when there is room.
    let when = |t: chrono::DateTime<chrono::Local>| {
        let mut v = vec![Span::raw(t.format("%Y-%m-%d").to_string())];
        let ago = ago(t);
        if 11 + 10 + 2 + ago.len() <= w {
            v.push(Span::styled(format!("  {ago}"), MUTED));
        }
        v
    };
    lines.push(field("created", when(item.created)));
    lines.push(field("updated", when(item.updated)));
    if p.ready_to_close(item.id) {
        let green = Style::new().fg(Color::Green);
        lines.push(Line::default());
        lines.push(Line::styled("  Everything under it is done:", green));
        lines.push(Line::from(vec![
            Span::styled("  space", KEY),
            Span::styled(" closes it too.", green),
        ]));
    }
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
        let shown = app.anims.bar_value(&p.id, Some(item.id), frac(&kids));
        lines.extend(tally_lines(&kids, w, shown));
    }
    if item.parent.is_some() {
        lines.push(Line::default());
        lines.push(Line::styled("  SIBLINGS", MUTED));
        let sibs = p.tally_children(item.parent);
        let shown = item.parent.map_or(frac(&sibs), |par| {
            app.anims.bar_value(&p.id, Some(par), frac(&sibs))
        });
        lines.extend(tally_lines(&sibs, w, shown));
    }
    lines
}

fn project_details(p: &Project, w: usize) -> Vec<Line<'static>> {
    vec![
        Line::from(vec![
            Span::raw(" "),
            Span::styled(fit(&p.name, w - 1), BOLD),
        ]),
        Line::styled(format!(" {}", rule(w.saturating_sub(1))), MUTED),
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
            vec![
                Span::raw(p.updated.format("%Y-%m-%d %H:%M").to_string()),
                Span::styled(format!("  {}", ago(p.updated)), MUTED),
            ],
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
    box_chars(buf, r, BOLD, false);
    let mut t = vec![Span::raw(" ")];
    t.extend(title);
    t.push(Span::raw(" "));
    put(buf, r.x + 3, r.y, &t, r.right() - 1);
}

fn draw_help(f: &mut Frame, screen: Screen) {
    let keys: &[(&str, &str)] = match screen {
        Screen::Overview => &[
            ("enter", "open the project, or the item"),
            ("tab / h l", "select another project"),
            ("j k / arrows", "go through items in progress, bugs"),
            ("n", "new project (folder, then name)"),
            ("r", "rename the project"),
            ("p", "change the project's folder (browse)"),
            ("t", "open a terminal in the project's folder"),
            ("x", "delete the project"),
            ("u", "undo the last change"),
            ("q / ctrl+c", "quit"),
        ],
        Screen::Project => &[
            ("j k / arrows", "move the selection"),
            ("enter / h l", "fold or unfold sub-items"),
            ("a", "add an item after the selected one"),
            ("s", "add a sub-item (tab: change its type)"),
            ("e", "edit title and notes"),
            ("T", "change the type"),
            ("space", "mark done / not done"),
            ("w", "mark doing / not doing"),
            ("p", "pin / unpin (kit next picks it first)"),
            ("r", "remind me: a desktop notification at a time"),
            ("d", "delete the item and its sub-items"),
            ("u", "undo the last change"),
            ("J / K", "move down / up among siblings"),
            ("> / shift+right", "indent: under the item above"),
            ("< / shift+left", "outdent: next to its parent"),
            ("/", "search titles and notes (#12 finds an id)"),
            ("H", "hide / show done items"),
            ("t", "open a terminal in the project's folder"),
            ("tab / shift+tab", "next / previous project"),
            ("esc", "clear the search, or back to all projects"),
            ("q / ctrl+c", "quit"),
        ],
    };
    // Two columns when one would not fit the height and two fit the width.
    let area = f.area();
    let col_w: u16 = 62;
    let fits = area.height.saturating_sub(6) as usize;
    let cols = if keys.len() > fits && area.width >= col_w * 2 + 6 {
        2
    } else {
        1
    };
    let per_col = keys.len().div_ceil(cols);
    let r = centered(area, col_w * cols as u16 + 2, per_col as u16 + 4);
    popup(f, r, vec![Span::styled("help", BOLD)]);
    let buf = f.buffer_mut();
    let rows = (r.height.saturating_sub(4)) as usize;
    for (i, (k, what)) in keys.iter().enumerate() {
        let (col, row) = (i / per_col, i % per_col);
        if row >= rows {
            // No room even so: say how to see the rest.
            put(
                buf,
                r.x + 2,
                r.bottom() - 2,
                &[Span::styled(
                    "make the terminal taller to see every key",
                    MUTED,
                )],
                r.right() - 1,
            );
            continue;
        }
        put(
            buf,
            r.x + 2 + col as u16 * col_w,
            r.y + 2 + row as u16,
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
    buf.set_string(x, r.y + 4, rule(w), MUTED);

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
