//! `kit <command>`: reading and changing projects without the app, for scripts and agents.
//!
//! Every command works on the project whose folder holds the current folder, or on the one
//! named with `--project`. Changes reload, edit and save in one go, and start again if
//! someone else (the app, another agent) saved the same project in between.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Local};
use serde_json::{Value, json};

use crate::app::display_path;
use crate::model::{Item, Kind, Project, Status, now, project_for_dir};
use crate::remind::{self, Due};
use crate::store::{Store, is_conflict};

pub const COMMANDS: &[&str] = &[
    "projects", "init", "list", "ls", "show", "next", "add", "done", "doing", "todo", "edit",
    "note", "rm", "remind", "export", "mcp",
];

pub const HELP: &str = "\
Commands (they act on the project of the current folder, or the one given with -p):

  kit projects                       every project, with its progress
  kit init [NAME]                    track the current folder as a new project
  kit list [--open]                  the tree of items (--open: hide done ones)
  kit show ID                        one item: notes, where it sits, its sub-items
  kit next                           what to work on next (in progress, pinned, first open)
  kit add KIND TITLE... [--under ID] [--notes TEXT]
                                     add an item; KIND is bug, feature, task, chore or note
  kit done|doing|todo ID...          set the status
  kit edit ID [--title T] [--notes T] [--kind K] [--under ID | --top] [--pin | --unpin]
  kit note ID TEXT...                add a line to the item's notes
  kit rm ID                          delete the item and its sub-items
  kit remind ID WHEN...              a desktop notification at WHEN: in 2h, tomorrow 9:00,
                                     fri 14:00, 2026-12-20 14:00 (--clear removes it)
  kit remind                         every reminder, in all projects
  kit remind --install               send reminders even when the app is closed (a timer
                                     runs `kit remind --check` every minute; --uninstall)
  kit export [--json]                the project as Markdown (or JSON)
  kit mcp                            serve these as tools to an agent (MCP over stdio)

  -p, --project NAME   act on another project (its name, a unique start of it, or its id)
  --json               print JSON instead of text (list, show, next, projects, add)

IDs are the #numbers shown in the app; `12` and `#12` both work.";

/// The projects, loaded fresh, and where the command was run from.
pub struct Ctx {
    pub store: Store,
    pub projects: Vec<Project>,
    pub cwd: PathBuf,
}

impl Ctx {
    pub fn open(store: Store, cwd: PathBuf) -> Result<Ctx> {
        // Resolved like project folders are, or a symlinked folder would match nothing.
        let cwd = crate::model::canonical(&cwd).unwrap_or(cwd);
        let mut ctx = Ctx {
            store,
            projects: Vec::new(),
            cwd,
        };
        ctx.reload()?;
        Ok(ctx)
    }

    fn reload(&mut self) -> Result<()> {
        self.projects = self.store.load()?.0;
        Ok(())
    }

    /// The project named by `sel`, or the one for the current folder.
    pub fn project_ix(&self, sel: Option<&str>) -> Result<usize> {
        let Some(sel) = sel else {
            return project_for_dir(&self.projects, &self.cwd).ok_or_else(|| {
                anyhow!(
                    "no project tracks {}; run `kit init` here, or pass --project NAME",
                    display_path(&self.cwd)
                )
            });
        };
        let lower = sel.to_lowercase();
        if let Some(i) = self
            .projects
            .iter()
            .position(|p| p.id == sel || p.name.to_lowercase() == lower)
        {
            return Ok(i);
        }
        let starts: Vec<usize> = (0..self.projects.len())
            .filter(|&i| self.projects[i].name.to_lowercase().starts_with(&lower))
            .collect();
        match starts[..] {
            [i] => Ok(i),
            [] => bail!("no project called '{sel}'; see kit projects"),
            _ => bail!("'{sel}' could be more than one project; give more of its name"),
        }
    }

    pub fn project(&self, sel: Option<&str>) -> Result<&Project> {
        Ok(&self.projects[self.project_ix(sel)?])
    }

    /// Changes a project through `f` and saves it. If someone else saved it in between, it
    /// reloads and runs `f` again, so their change is kept.
    pub fn mutate<T>(
        &mut self,
        sel: Option<&str>,
        mut f: impl FnMut(&mut Project) -> Result<T>,
    ) -> Result<T> {
        for _ in 0..5 {
            let ix = self.project_ix(sel)?;
            let mut p = self.projects[ix].clone();
            let out = f(&mut p)?;
            match self.store.save(&p) {
                Ok(()) => {
                    self.projects[ix] = p;
                    return Ok(out);
                }
                Err(e) if is_conflict(&e) => self.reload()?,
                Err(e) => return Err(e),
            }
        }
        bail!("the project keeps changing under kit; try again")
    }

    /// Tracks a folder as a new project.
    pub fn init(&mut self, name: Option<String>, path: PathBuf) -> Result<&Project> {
        let path = crate::model::canonical(&path)
            .with_context(|| format!("no such folder: {}", path.display()))?;
        if let Some(p) = self.projects.iter().find(|p| p.path == path) {
            bail!("'{}' already tracks {}", p.name, display_path(&path));
        }
        let name = name.unwrap_or_else(|| {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "project".into())
        });
        let p = Project::new(name, path);
        self.store.save(&p)?;
        self.projects.insert(0, p);
        Ok(&self.projects[0])
    }
}

/// `12` or `#12`.
pub fn parse_id(s: &str) -> Result<u64> {
    s.trim()
        .trim_start_matches('#')
        .parse()
        .map_err(|_| anyhow!("'{s}' is not an item id (like 12 or #12)"))
}

pub fn get(p: &Project, id: u64) -> Result<&Item> {
    p.get(id)
        .ok_or_else(|| anyhow!("no item #{id} in '{}'; see kit list", p.name))
}

// ---------------------------------------------------------------- operations
//
// Shared by the commands and the MCP tools.

pub struct NewItem {
    pub kind: Kind,
    pub title: String,
    pub under: Option<u64>,
    pub notes: Option<String>,
}

pub fn add(ctx: &mut Ctx, sel: Option<&str>, new: &NewItem) -> Result<u64> {
    if new.title.trim().is_empty() {
        bail!("the item needs a title");
    }
    ctx.mutate(sel, |p| {
        if let Some(u) = new.under {
            get(p, u)?;
        }
        let id = p.add_item(new.kind, new.title.trim().to_string(), new.under, None);
        if let Some(n) = &new.notes {
            p.edit_item(id, |i| i.notes = n.trim_end().to_string());
        }
        Ok(id)
    })
}

/// Sets the status of each item. Returns the parents that this left with everything done.
pub fn set_status(ctx: &mut Ctx, sel: Option<&str>, ids: &[u64], s: Status) -> Result<Vec<u64>> {
    ctx.mutate(sel, |p| {
        for &id in ids {
            get(p, id)?;
        }
        let mut ready = Vec::new();
        for &id in ids {
            p.edit_item(id, |i| i.status = s);
            if let Some(par) = p.get(id).and_then(|i| i.parent)
                && p.ready_to_close(par)
                && !ready.contains(&par)
            {
                ready.push(par);
            }
        }
        Ok(ready)
    })
}

#[derive(Default)]
pub struct Changes {
    pub title: Option<String>,
    pub notes: Option<String>,
    pub kind: Option<Kind>,
    pub status: Option<Status>,
    pub pinned: Option<bool>,
    /// `Some(None)` moves it to the top level.
    pub under: Option<Option<u64>>,
    /// `Some(None)` clears the reminder.
    pub remind: Option<Option<DateTime<Local>>>,
}

pub fn edit(ctx: &mut Ctx, sel: Option<&str>, id: u64, c: &Changes) -> Result<()> {
    if c.title.as_ref().is_some_and(|t| t.trim().is_empty()) {
        bail!("the title cannot be empty");
    }
    ctx.mutate(sel, |p| {
        get(p, id)?;
        if let Some(under) = c.under {
            p.reparent(id, under, None).map_err(|e| anyhow!(e))?;
        }
        p.edit_item(id, |i| {
            if let Some(t) = &c.title {
                i.title = t.trim().to_string();
            }
            if let Some(n) = &c.notes {
                i.notes = n.trim_end().to_string();
            }
            if let Some(k) = c.kind {
                i.kind = k;
            }
            if let Some(s) = c.status {
                i.status = s;
            }
            if let Some(pin) = c.pinned {
                i.pinned = pin;
            }
            if let Some(at) = c.remind {
                i.set_reminder(at);
            }
        });
        Ok(())
    })
}

pub fn note(ctx: &mut Ctx, sel: Option<&str>, id: u64, text: &str) -> Result<()> {
    if text.trim().is_empty() {
        bail!("the note is empty");
    }
    ctx.mutate(sel, |p| {
        get(p, id)?;
        p.edit_item(id, |i| {
            if !i.notes.is_empty() {
                i.notes.push('\n');
            }
            i.notes.push_str(text.trim_end());
        });
        Ok(())
    })
}

/// Marks every due reminder, in every project, as sent, and sends them. Each project is
/// saved before its notifications go out, so a reminder is never sent twice, even with
/// the app open at the same time.
pub fn send_due_reminders(ctx: &mut Ctx) -> Result<Vec<Due>> {
    let at = now();
    let due: Vec<String> = ctx
        .projects
        .iter()
        .filter(|p| remind::any_due(p, at))
        .map(|p| p.id.clone())
        .collect();
    let mut sent = Vec::new();
    for id in due {
        // Gone since (deleted in the app): nothing to send.
        if ctx.project_ix(Some(&id)).is_err() {
            continue;
        }
        let taken = ctx.mutate(Some(&id), |p| Ok(remind::take_due(p, at)))?;
        for d in taken {
            remind::notify(&d)?;
            sent.push(d);
        }
    }
    Ok(sent)
}

pub fn remove(ctx: &mut Ctx, sel: Option<&str>, id: u64) -> Result<usize> {
    ctx.mutate(sel, |p| {
        get(p, id)?;
        Ok(p.delete_item(id))
    })
}

// ---------------------------------------------------------------- JSON

pub fn project_json(p: &Project) -> Value {
    let t = p.tally();
    json!({
        "id": p.id,
        "name": p.name,
        "path": p.path,
        "todo": t.todo, "doing": t.doing, "done": t.done,
        "updated": p.updated,
    })
}

pub fn item_json(p: &Project, i: &Item) -> Value {
    let t = p.tally_children(Some(i.id));
    let mut v = json!({
        "id": i.id,
        "kind": i.kind.word(),
        "status": i.status.word(),
        "title": i.title,
        "parent": i.parent,
        "pinned": i.pinned,
        "notes": i.notes,
        "remind_at": i.remind_at,
        "reminded": i.reminded,
        "created": i.created,
        "updated": i.updated,
    });
    if t.total() > 0 {
        v["subitems"] = json!({ "done": t.done, "total": t.total() });
    }
    v
}

pub fn list_json(p: &Project, open_only: bool) -> Value {
    let items: Vec<Value> = p
        .tree_order()
        .into_iter()
        .filter_map(|(id, depth)| {
            let i = p.get(id)?;
            if open_only && hidden_when_open(p, i) {
                return None;
            }
            let mut v = item_json(p, i);
            v["depth"] = json!(depth);
            Some(v)
        })
        .collect();
    json!({ "project": project_json(p), "items": items })
}

pub fn show_json(p: &Project, i: &Item) -> Value {
    let mut v = item_json(p, i);
    v["ancestors"] = p
        .ancestors(i.id)
        .iter()
        .map(|a| json!({ "id": a.id, "kind": a.kind.word(), "title": a.title }))
        .collect();
    v["children"] = p.children(Some(i.id)).map(|c| item_json(p, c)).collect();
    v["ready_to_close"] = json!(p.ready_to_close(i.id));
    v
}

/// A done item with nothing open under it.
fn hidden_when_open(p: &Project, i: &Item) -> bool {
    i.status == Status::Done
        && p.subtree(i.id)
            .iter()
            .filter_map(|d| p.get(*d))
            .all(|d| d.status == Status::Done)
}

// ---------------------------------------------------------------- text

fn item_line(p: &Project, i: &Item, depth: usize) -> String {
    let t = p.tally_children(Some(i.id));
    let mut progress = if t.total() > 0 {
        format!("  {}/{}", t.done, t.total())
    } else {
        String::new()
    };
    if let Some(m) = remind::mark(i, now()) {
        progress.push_str(&format!("  {m}"));
    }
    format!(
        "{:>5}  {}{} [{}] {}{}{}",
        format!("#{}", i.id),
        "  ".repeat(depth),
        i.status.icon(),
        i.kind.tag(),
        if i.pinned { "* " } else { "" },
        i.title,
        progress
    )
}

fn print_list(p: &Project, open_only: bool) {
    let t = p.tally();
    println!(
        "{}  {}  {}/{} done",
        p.name,
        display_path(&p.path),
        t.done,
        t.total()
    );
    let mut shown = 0;
    for (id, depth) in p.tree_order() {
        let Some(i) = p.get(id) else { continue };
        if open_only && hidden_when_open(p, i) {
            continue;
        }
        println!("{}", item_line(p, i, depth));
        shown += 1;
    }
    if shown == 0 {
        println!("  (no items; add one with: kit add task TITLE)");
    }
}

fn print_item(p: &Project, i: &Item) {
    println!("#{} [{}] {}", i.id, i.kind.tag(), i.title);
    let mut status = format!("status   {}", i.status.word());
    if i.pinned {
        status.push_str("  (pinned)");
    }
    println!("{status}");
    if let Some(t) = i.remind_at {
        let sent = if i.reminded { "  (sent)" } else { "" };
        println!("remind   {}{sent}", remind::long(t));
    }
    for (k, a) in p.ancestors(i.id).iter().enumerate() {
        let lead = if k == 0 { "under" } else { "" };
        println!(
            "{lead:<8} {}#{} [{}] {}",
            "  ".repeat(k),
            a.id,
            a.kind.tag(),
            a.title
        );
    }
    println!(
        "updated  {}  (created {})",
        i.updated.format("%Y-%m-%d %H:%M"),
        i.created.format("%Y-%m-%d")
    );
    if !i.notes.trim().is_empty() {
        println!();
        for l in i.notes.lines() {
            println!("  {l}");
        }
    }
    let kids: Vec<&Item> = p.children(Some(i.id)).collect();
    if !kids.is_empty() {
        println!();
        println!("sub-items:");
        for c in kids {
            println!("{}", item_line(p, c, 0));
        }
    }
    if p.ready_to_close(i.id) {
        println!();
        println!("Everything under it is done: kit done {} closes it.", i.id);
    }
}

// ---------------------------------------------------------------- arguments

/// Positional words and `--flags`, some with a value.
struct Args {
    words: Vec<String>,
    flags: HashMap<&'static str, Option<String>>,
}

const VALUE_FLAGS: &[(&str, &str)] = &[
    ("--project", "project"),
    ("-p", "project"),
    ("--under", "under"),
    ("--notes", "notes"),
    ("--title", "title"),
    ("--kind", "kind"),
];
const BOOL_FLAGS: &[&str] = &[
    "json",
    "open",
    "top",
    "pin",
    "unpin",
    "md",
    "clear",
    "check",
    "install",
    "uninstall",
];

impl Args {
    fn parse(raw: &[String]) -> Result<Args> {
        let mut words = Vec::new();
        let mut flags = HashMap::new();
        let mut it = raw.iter();
        while let Some(a) = it.next() {
            if a == "--" {
                words.extend(it.by_ref().cloned());
                break;
            }
            let (name, inline) = match a.split_once('=') {
                Some((n, v)) if n.starts_with("--") => (n, Some(v.to_string())),
                _ => (a.as_str(), None),
            };
            if let Some((_, key)) = VALUE_FLAGS.iter().find(|(f, _)| *f == name) {
                let v = match inline {
                    Some(v) => v,
                    None => it
                        .next()
                        .cloned()
                        .ok_or_else(|| anyhow!("{name} needs a value"))?,
                };
                flags.insert(*key, Some(v));
            } else if let Some(key) = name
                .strip_prefix("--")
                .and_then(|n| BOOL_FLAGS.iter().find(|f| **f == n))
            {
                flags.insert(*key, None);
            } else if name.starts_with('-') && name.len() > 1 && name.parse::<i64>().is_err() {
                bail!("unknown option '{name}'; see kit --help");
            } else {
                words.push(a.clone());
            }
        }
        Ok(Args { words, flags })
    }

    fn val(&self, k: &str) -> Option<&str> {
        self.flags.get(k).and_then(|v| v.as_deref())
    }

    fn has(&self, k: &str) -> bool {
        self.flags.contains_key(k)
    }

    fn word(&self, i: usize, what: &str) -> Result<&str> {
        self.words
            .get(i)
            .map(String::as_str)
            .ok_or_else(|| anyhow!("missing {what}; see kit --help"))
    }

    fn rest(&self, from: usize) -> String {
        self.words.get(from..).unwrap_or_default().join(" ")
    }
}

fn print_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

/// Runs `kit COMMAND ...`.
pub fn run(cmd: &str, raw: &[String], store: Store, cwd: PathBuf) -> Result<()> {
    if cmd == "mcp" {
        return crate::mcp::serve(store, cwd);
    }
    let a = Args::parse(raw)?;
    let json = a.has("json");
    let sel = a.val("project");
    let mut ctx = Ctx::open(store, cwd)?;
    match cmd {
        "projects" => {
            if json {
                print_json(&ctx.projects.iter().map(project_json).collect());
            } else if ctx.projects.is_empty() {
                println!("No projects yet: run kit init in a project's folder.");
            }
            if !json {
                for p in &ctx.projects {
                    let t = p.tally();
                    println!(
                        "{:<24} {:>4}/{:<4} done  {:>2} doing  {}",
                        p.name,
                        t.done,
                        t.total(),
                        t.doing,
                        display_path(&p.path)
                    );
                }
            }
        }
        "init" => {
            let name = (!a.words.is_empty()).then(|| a.rest(0));
            let cwd = ctx.cwd.clone();
            let p = ctx.init(name, cwd)?;
            println!("Tracking {} as '{}'.", display_path(&p.path), p.name);
        }
        "list" | "ls" => {
            let p = ctx.project(sel)?;
            if json {
                print_json(&list_json(p, a.has("open")));
            } else {
                print_list(p, a.has("open"));
            }
        }
        "show" => {
            let id = parse_id(a.word(0, "the item id")?)?;
            let p = ctx.project(sel)?;
            let i = get(p, id)?;
            if json {
                print_json(&show_json(p, i));
            } else {
                print_item(p, i);
            }
        }
        "next" => {
            let p = ctx.project(sel)?;
            match p.next_item() {
                Some(i) if json => print_json(&show_json(p, i)),
                Some(i) => print_item(p, i),
                None if json => println!("null"),
                None => println!("Nothing open in '{}'.", p.name),
            }
        }
        "add" => {
            let kind_word = a.word(0, "the kind (bug, feature, task, chore or note)")?;
            let kind = Kind::parse(kind_word).ok_or_else(|| {
                anyhow!("'{kind_word}' is not a kind: use bug, feature, task, chore or note")
            })?;
            let new = NewItem {
                kind,
                title: a.rest(1),
                under: a.val("under").map(parse_id).transpose()?,
                notes: a.val("notes").map(String::from),
            };
            let id = add(&mut ctx, sel, &new)?;
            if json {
                let p = ctx.project(sel)?;
                print_json(&item_json(p, get(p, id)?));
            } else {
                println!("Added #{id}.");
            }
        }
        "done" | "doing" | "todo" => {
            let status = Status::parse(cmd).unwrap_or(Status::Todo);
            if a.words.is_empty() {
                bail!("which item? kit {cmd} ID");
            }
            let ids = a
                .words
                .iter()
                .map(|w| parse_id(w))
                .collect::<Result<Vec<_>>>()?;
            let ready = set_status(&mut ctx, sel, &ids, status)?;
            let p = ctx.project(sel)?;
            for id in &ids {
                println!("#{id} is {}: {}", status.word(), get(p, *id)?.title);
            }
            for r in ready {
                let par = get(p, r)?;
                println!(
                    "Everything under #{r} '{}' is done now: kit done {r} closes it.",
                    par.title
                );
            }
        }
        "edit" => {
            let id = parse_id(a.word(0, "the item id")?)?;
            if a.has("pin") && a.has("unpin") || a.has("top") && a.has("under") {
                bail!("those options contradict each other");
            }
            let changes = Changes {
                title: a.val("title").map(String::from),
                notes: a.val("notes").map(String::from),
                kind: a
                    .val("kind")
                    .map(|k| Kind::parse(k).ok_or_else(|| anyhow!("'{k}' is not a kind")))
                    .transpose()?,
                status: None,
                pinned: if a.has("pin") {
                    Some(true)
                } else if a.has("unpin") {
                    Some(false)
                } else {
                    None
                },
                under: if a.has("top") {
                    Some(None)
                } else {
                    a.val("under").map(parse_id).transpose()?.map(Some)
                },
                remind: None,
            };
            edit(&mut ctx, sel, id, &changes)?;
            println!("Changed #{id}.");
        }
        "note" => {
            let id = parse_id(a.word(0, "the item id")?)?;
            note(&mut ctx, sel, id, &a.rest(1))?;
            println!("Added a note to #{id}.");
        }
        "rm" => {
            let id = parse_id(a.word(0, "the item id")?)?;
            let n = remove(&mut ctx, sel, id)?;
            match n {
                1 => println!("Deleted #{id}."),
                n => println!("Deleted #{id} and {} sub-items.", n - 1),
            }
        }
        "remind" => remind_cmd(&mut ctx, sel, &a)?,
        "export" => {
            let p = ctx.project(sel)?;
            if json {
                print_json(&list_json(p, false));
            } else {
                print!("{}", p.to_markdown());
            }
        }
        _ => bail!("unknown command '{cmd}'; see kit --help"),
    }
    Ok(())
}

fn remind_cmd(ctx: &mut Ctx, sel: Option<&str>, a: &Args) -> Result<()> {
    if a.has("install") {
        println!("{}", remind::install(ctx.store.dir())?);
        return Ok(());
    }
    if a.has("uninstall") {
        println!("{}", remind::uninstall()?);
        return Ok(());
    }
    if a.has("check") {
        for d in send_due_reminders(ctx)? {
            println!("Sent: {}: {}", d.project, d.line());
        }
        return Ok(());
    }
    let Some(first) = a.words.first() else {
        return print_reminders(ctx, a.has("json"));
    };
    let id = parse_id(first)?;
    let at = if a.has("clear") || a.rest(1).eq_ignore_ascii_case("off") {
        None
    } else {
        let when = a.rest(1);
        if when.is_empty() {
            bail!("when? kit remind {id} WHEN, like: {}", remind::EXAMPLES);
        }
        Some(remind::parse_when(&when, now()).map_err(|e| anyhow!(e))?)
    };
    let changes = Changes {
        remind: Some(at),
        ..Default::default()
    };
    edit(ctx, sel, id, &changes)?;
    match at {
        Some(t) => println!("Reminder set for #{id}: {}.", remind::long(t)),
        None => println!("No reminder on #{id} now."),
    }
    Ok(())
}

/// Every reminder in every project, soonest first; done items are left out.
fn print_reminders(ctx: &Ctx, json: bool) -> Result<()> {
    let at = now();
    let mut all: Vec<(&Project, &Item)> = ctx
        .projects
        .iter()
        .flat_map(|p| p.items.iter().map(move |i| (p, i)))
        .filter(|(_, i)| i.remind_at.is_some() && i.status != Status::Done)
        .collect();
    all.sort_by_key(|(_, i)| i.remind_at);
    if json {
        let v: Vec<Value> = all
            .iter()
            .map(|(p, i)| {
                let mut v = item_json(p, i);
                v["project"] = json!(p.name);
                v
            })
            .collect();
        print_json(&Value::Array(v));
        return Ok(());
    }
    if all.is_empty() {
        println!("No reminders. Set one with: kit remind ID tomorrow 9:00");
    }
    for (p, i) in all {
        let mark = remind::mark(i, at).unwrap_or_default();
        println!(
            "{:<16} {:<20} #{} [{}] {}",
            mark,
            p.name,
            i.id,
            i.kind.tag(),
            i.title
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(name: &str) -> (Ctx, PathBuf) {
        let root = std::env::temp_dir().join(format!("kit-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("code/app");
        std::fs::create_dir_all(folder.join("src")).unwrap();
        let store = Store::at(root.join("data")).unwrap();
        let mut c = Ctx::open(store, folder.join("src")).unwrap();
        c.init(Some("App".into()), folder).unwrap();
        (c, root)
    }

    fn new(kind: Kind, title: &str, under: Option<u64>) -> NewItem {
        NewItem {
            kind,
            title: title.into(),
            under,
            notes: None,
        }
    }

    #[test]
    fn agent_workflow() {
        let (mut c, root) = ctx("flow");
        // The project is found from a subfolder.
        assert_eq!(c.project(None).unwrap().name, "App");
        let bug = add(&mut c, None, &new(Kind::Bug, "Crash on start", None)).unwrap();
        let t1 = add(&mut c, None, &new(Kind::Task, "Reproduce", Some(bug))).unwrap();
        let t2 = add(&mut c, None, &new(Kind::Task, "Fix", Some(bug))).unwrap();
        assert_eq!(c.project(None).unwrap().next_item().unwrap().id, t1);

        set_status(&mut c, None, &[t1], Status::Doing).unwrap();
        assert_eq!(c.project(None).unwrap().next_item().unwrap().id, t1);
        note(&mut c, None, t1, "happens with an empty config").unwrap();
        let ready = set_status(&mut c, None, &[t1, t2], Status::Done).unwrap();
        assert_eq!(ready, vec![bug]);
        assert_eq!(c.project(None).unwrap().next_item().unwrap().id, bug);

        let p = c.project(None).unwrap();
        assert_eq!(get(p, t1).unwrap().notes, "happens with an empty config");
        let md = p.to_markdown();
        assert!(md.contains("- [ ] **BUG** Crash on start (#1)"), "{md}");
        assert!(md.contains("  - [x] **TSK** Reproduce (#2)"), "{md}");

        // Moving under itself is refused; to the top level works.
        let under_self = Changes {
            under: Some(Some(t1)),
            ..Default::default()
        };
        assert!(edit(&mut c, None, bug, &under_self).is_err());
        let to_top = Changes {
            under: Some(None),
            pinned: Some(true),
            ..Default::default()
        };
        edit(&mut c, None, t2, &to_top).unwrap();
        let p = c.project(None).unwrap();
        assert_eq!(get(p, t2).unwrap().parent, None);
        assert!(get(p, t2).unwrap().pinned);

        assert_eq!(remove(&mut c, None, bug).unwrap(), 2);
        assert!(get(c.project(None).unwrap(), 99).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn keeps_changes_made_in_between() {
        let (mut c, root) = ctx("race");
        let mut other = Ctx::open(Store::at(root.join("data")).unwrap(), c.cwd.clone()).unwrap();
        add(&mut other, None, &new(Kind::Task, "from the app", None)).unwrap();
        // `c` still holds the old projects; its save conflicts, reloads and retries.
        add(&mut c, None, &new(Kind::Task, "from the agent", None)).unwrap();
        let titles: Vec<String> = c
            .project(None)
            .unwrap()
            .items
            .iter()
            .map(|i| i.title.clone())
            .collect();
        assert_eq!(titles, vec!["from the app", "from the agent"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reminders_go_out_once() {
        let (mut c, root) = ctx("remind");
        let a = add(&mut c, None, &new(Kind::Bug, "Call the bank", None)).unwrap();
        let b = add(&mut c, None, &new(Kind::Task, "Later", None)).unwrap();
        let soon = |mins| Changes {
            remind: Some(Some(now() + chrono::Duration::minutes(mins))),
            ..Default::default()
        };
        edit(&mut c, None, a, &soon(-1)).unwrap();
        edit(&mut c, None, b, &soon(60)).unwrap();
        // Another kit (the app) with the old file: its take loses to ours.
        let mut other = Ctx::open(Store::at(root.join("data")).unwrap(), c.cwd.clone()).unwrap();

        let sent = send_due_reminders(&mut c).unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].line(), "#1 [BUG] Call the bank");
        assert!(send_due_reminders(&mut c).unwrap().is_empty());
        // The other one reloads on the conflict and finds nothing left to send.
        assert!(send_due_reminders(&mut other).unwrap().is_empty());
        assert_eq!(remind::SENT.with(|s| s.borrow().len()), 1);

        let p = c.project(None).unwrap();
        assert!(get(p, a).unwrap().reminded);
        assert_eq!(remind::mark(get(p, a).unwrap(), now()).unwrap(), "@ due");
        assert!(
            remind::mark(get(p, b).unwrap(), now())
                .unwrap()
                .starts_with("@ ")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn finds_projects_and_ids() {
        let (c, root) = ctx("find");
        assert_eq!(c.project(Some("app")).unwrap().name, "App");
        assert_eq!(c.project(Some("ap")).unwrap().name, "App");
        assert!(c.project(Some("zzz")).is_err());
        assert_eq!(parse_id("#12").unwrap(), 12);
        assert!(parse_id("x").is_err());
        let a =
            Args::parse(&["fix".into(), "--under=3".into(), "-p".into(), "App".into()]).unwrap();
        assert_eq!(a.val("under"), Some("3"));
        assert_eq!(a.val("project"), Some("App"));
        assert_eq!(a.words, vec!["fix"]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
