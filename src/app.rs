//! App state and what each key does.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::anim::{Anims, Effect};
use crate::model::{Kind, Project, Status, canonical, now, project_for_dir};
use crate::picker::{Outcome, Picker};
use crate::remind;
use crate::store::{Store, UiState, is_conflict};
use crate::textarea::TextArea;
use ratatui::style::Color;

/// How many steps `u` can undo.
const UNDO_DEPTH: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Overview,
    Project,
}

/// What a line typed in the bottom bar is for.
#[derive(Debug, Clone)]
pub enum Prompt {
    RenameProject,
    /// Filters the tree as it is typed.
    Search,
    NewItem {
        kind: Kind,
        parent: Option<u64>,
        after: Option<u64>,
    },
    /// When to send a notification about the item.
    Remind(u64),
}

#[derive(Debug, Clone, Copy)]
pub enum TypeChoice {
    NewItem {
        parent: Option<u64>,
        after: Option<u64>,
    },
    Change(u64),
}

#[derive(Debug, Clone, Copy)]
pub enum Confirm {
    DeleteProject,
    DeleteItem(u64),
}

#[derive(Debug, Clone)]
pub struct EditItem {
    pub id: u64,
    pub title: TextArea,
    pub notes: TextArea,
    pub on_notes: bool,
    /// First visible line of the notes, kept by the renderer.
    pub notes_scroll: usize,
}

/// The new-project dialog: the folder first, then the name.
#[derive(Debug, Clone)]
pub struct NewProject {
    pub folder: TextArea,
    pub name: TextArea,
    pub on_name: bool,
    /// Once the name is typed by hand, the folder no longer fills it in.
    pub name_edited: bool,
}

#[derive(Debug, Clone)]
pub enum Mode {
    Normal,
    Input { prompt: Prompt, field: TextArea },
    ChooseType(TypeChoice),
    Confirm(Confirm, String),
    Edit(EditItem),
    NewProject(NewProject),
    PickFolder(Picker, PickFor),
    Help,
}

/// Where a folder picked in the browser goes.
#[derive(Debug, Clone)]
pub enum PickFor {
    /// Back into the new-project dialog.
    NewProject(NewProject),
    /// The selected project's folder.
    ProjectPath,
}

/// One visible line of the tree.
#[derive(Debug, Clone)]
pub struct Row {
    pub id: u64,
    pub depth: usize,
    /// For each ancestor below the top level: whether a guide line continues past it.
    pub guides: Vec<bool>,
    pub last: bool,
}

/// Which part of the start screen has the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Cards,
    /// The list of items in progress and open bugs.
    List,
}

/// An item on the start screen's list: (project index, item id).
pub type Entry = (usize, u64);

/// A project as it was before a change, to go back to with `u`.
struct Undo {
    project: Project,
    what: String,
}

pub struct App {
    pub store: Store,
    pub projects: Vec<Project>,
    /// The selected project: the highlighted card, or the open tab.
    pub current: usize,
    pub screen: Screen,
    pub mode: Mode,
    pub selected: Option<u64>,
    pub tree_scroll: usize,
    pub card_scroll: usize,
    /// Shown in the bottom bar until the next key. The flag marks an error.
    pub message: Option<(String, bool)>,
    pub cwd: PathBuf,
    pub quit: bool,
    /// A folder to open a terminal in, which the main loop does (see `terminal.rs`).
    pub open_terminal: Option<PathBuf>,
    /// Remembered between runs: selections and whether done items are hidden.
    pub state: UiState,
    /// The tree shows only items matching this (and their ancestors), when not empty.
    pub filter: String,
    pub focus: Focus,
    /// The selected row of the start screen's list.
    pub list_sel: usize,
    undo: Vec<Undo>,
    /// The project as it was before the change being made, for the animations.
    before: Option<Project>,
    pub anims: Anims,
}

impl App {
    pub fn new(mut store: Store, cwd: PathBuf) -> anyhow::Result<App> {
        let cwd = canonical(&cwd).unwrap_or(cwd);
        let (projects, problems) = store.load()?;
        let state = store.load_state();
        let mut app = App {
            store,
            projects,
            current: 0,
            screen: Screen::Overview,
            mode: Mode::Normal,
            selected: None,
            tree_scroll: 0,
            card_scroll: 0,
            message: problems.first().map(|p| (p.clone(), true)),
            cwd,
            quit: false,
            open_terminal: None,
            state,
            filter: String::new(),
            focus: Focus::Cards,
            list_sel: 0,
            undo: Vec::new(),
            before: None,
            anims: Anims::default(),
        };
        if let Some(i) = project_for_dir(&app.projects, &app.cwd) {
            app.open_project(i);
        } else {
            app.anims.push(Effect::Banner, 700);
        }
        Ok(app)
    }

    pub fn project(&self) -> Option<&Project> {
        self.projects.get(self.current)
    }

    fn project_mut(&mut self) -> Option<&mut Project> {
        self.projects.get_mut(self.current)
    }

    /// The visible lines of the tree, after folding, the search and hiding done items.
    pub fn rows(&self) -> Vec<Row> {
        let mut out = Vec::new();
        if let Some(p) = self.project() {
            let keep = self.kept(p);
            let searching = !self.filter.is_empty();
            walk(p, None, 0, &[], &keep, searching, &mut out);
        }
        out
    }

    /// The items the tree shows: those that pass the search and the done filter, and the
    /// ancestors of those.
    fn kept(&self, p: &Project) -> HashSet<u64> {
        let needle = self.filter.to_lowercase();
        let by_id = needle.strip_prefix('#').and_then(|n| n.parse::<u64>().ok());
        let passes = |i: &crate::model::Item| {
            (!self.state.hide_done || i.status != Status::Done)
                && (needle.is_empty()
                    || by_id.map_or_else(
                        || {
                            i.title.to_lowercase().contains(&needle)
                                || i.notes.to_lowercase().contains(&needle)
                        },
                        |n| i.id == n,
                    ))
        };
        let mut keep = HashSet::new();
        for i in &p.items {
            if passes(i) {
                keep.insert(i.id);
                keep.extend(p.ancestors(i.id).iter().map(|a| a.id));
            }
        }
        keep
    }

    /// Writes the current project. A file changed by someone else is not overwritten:
    /// the projects are reloaded instead, and the change is dropped with a message.
    fn save(&mut self) {
        let before = self.before.take();
        let Some(p) = self.projects.get(self.current) else {
            return;
        };
        let saved = self.store.save(p);
        if saved.is_ok()
            && let Some(b) = before
        {
            self.animate_change(&b);
        }
        if let Err(e) = saved {
            if is_conflict(&e) {
                self.reload();
                self.message = Some((
                    "The project changed outside kit, so it was reloaded; do that again.".into(),
                    true,
                ));
            } else {
                self.message = Some((format!("{e:#}"), true));
            }
        }
    }

    /// Reloads the projects if their files changed outside the app (an agent, `kit add`,
    /// another kit). Called before each key and now and then while idle.
    pub fn sync(&mut self) {
        if self.store.changed_on_disk() {
            self.reload();
            // Only in plain browsing: in a prompt or dialog the message would hide it.
            if matches!(self.mode, Mode::Normal) {
                self.message = Some(("Reloaded: changed outside kit.".into(), false));
                self.anims.push(Effect::Typewriter, 220);
            }
        }
        self.send_reminders();
    }

    /// Sends the reminders whose time has come, in every project. Each project is saved
    /// before its notifications go out, so with `kit remind --check` running too, only one
    /// of them sends it.
    fn send_reminders(&mut self) {
        let at = now();
        let mut sent = Vec::new();
        for ix in 0..self.projects.len() {
            if !remind::any_due(&self.projects[ix], at) {
                continue;
            }
            let mut p = self.projects[ix].clone();
            let due = remind::take_due(&mut p, at);
            match self.store.save(&p) {
                Ok(()) => {
                    // Undoing to before this must not send them again.
                    for u in self.undo.iter_mut().filter(|u| u.project.id == p.id) {
                        for d in &due {
                            let at = p.get(d.id).and_then(|i| i.remind_at);
                            if let Some(i) = u.project.get_mut(d.id)
                                && i.remind_at == at
                            {
                                i.reminded = true;
                            }
                        }
                    }
                    self.projects[ix] = p;
                    sent.extend(due);
                }
                // Someone else saved it (maybe sending these): look again next time.
                Err(e) if is_conflict(&e) => {
                    self.reload();
                    break;
                }
                Err(e) => {
                    self.message = Some((format!("{e:#}"), true));
                    break;
                }
            }
        }
        let failed = sent.iter().map(remind::notify).find_map(Result::err);
        let Some(first) = sent.first() else { return };
        let msg = match (&failed, sent.len()) {
            (Some(e), _) => (format!("Reminder: {} ({e:#})", first.line()), true),
            (None, 1) => (format!("Reminder: {}", first.line()), false),
            (None, n) => (
                format!("Reminder: {} and {} more", first.line(), n - 1),
                false,
            ),
        };
        if matches!(self.mode, Mode::Normal) || failed.is_some() {
            self.message = Some(msg);
            self.anims.push(Effect::Typewriter, 220);
        }
    }

    fn reload(&mut self) {
        let current_id = self.project().map(|p| p.id.clone());
        match self.store.load() {
            Ok((projects, _)) => self.projects = projects,
            Err(e) => {
                self.message = Some((format!("{e:#}"), true));
                return;
            }
        }
        // Undoing to a state from before the outside change would throw that change away.
        self.undo.clear();
        match current_id.and_then(|id| self.projects.iter().position(|p| p.id == id)) {
            Some(i) => self.current = i,
            None => {
                self.current = 0;
                self.screen = Screen::Overview;
            }
        }
        if self.screen == Screen::Project {
            let ix = self.selected_index(&self.rows()).unwrap_or(0);
            self.fix_selection(ix);
        }
    }

    /// Starts the animations that show what changed since `before`: bars that move, a sweep
    /// across rows that changed, sparkles on what got finished.
    fn animate_change(&mut self, before: &Project) {
        let Some(after) = self.projects.get(self.current) else {
            return;
        };
        if after.id != before.id {
            return;
        }
        let pid = after.id.clone();
        let frac = |t: crate::model::Tally| {
            if t.total() == 0 {
                0.0
            } else {
                t.done as f64 / t.total() as f64
            }
        };
        let mut effects = Vec::new();
        let (b, a) = (before.tally(), after.tally());
        let mut bars = vec![(None, frac(b.clone()), frac(a.clone()))];
        if a.total() > 0 && a.done == a.total() && b.done != b.total() {
            effects.push((
                Effect::Sparkle {
                    project: pid.clone(),
                    item: None,
                },
                1100,
            ));
        }
        for item in &after.items {
            let id = item.id;
            let kids_now = after.tally_children(Some(id));
            let kids_then = before.tally_children(Some(id));
            if kids_now.total() > 0 || kids_then.total() > 0 {
                bars.push((Some(id), frac(kids_then), frac(kids_now)));
            }
            if after.ready_to_close(id) && !before.ready_to_close(id) {
                effects.push((
                    Effect::Sparkle {
                        project: pid.clone(),
                        item: Some(id),
                    },
                    1000,
                ));
            }
            let color = match before.get(id) {
                None => Some(Color::Cyan),
                Some(old) if old.status != item.status => Some(match item.status {
                    Status::Done => Color::Green,
                    Status::Doing => Color::Yellow,
                    Status::Todo => Color::Blue,
                }),
                Some(old)
                    if self.selected == Some(id)
                        && (old.title != item.title
                            || old.notes != item.notes
                            || old.kind != item.kind
                            || old.pinned != item.pinned
                            || old.parent != item.parent
                            || before.children(old.parent).position(|i| i.id == id)
                                != after.children(item.parent).position(|i| i.id == id)) =>
                {
                    Some(Color::Magenta)
                }
                _ => None,
            };
            if let Some(color) = color {
                effects.push((
                    Effect::Sweep {
                        project: pid.clone(),
                        item: id,
                        color,
                    },
                    420,
                ));
            }
        }
        for (item, from, to) in bars {
            self.anims.progress(&pid, item, from, to);
        }
        for (e, ms) in effects {
            self.anims.push(e, ms);
        }
    }

    /// Remembers the current project's state before a change, for `u`.
    fn checkpoint(&mut self, what: impl Into<String>) {
        if let Some(p) = self.project() {
            let project = p.clone();
            self.before = Some(project.clone());
            self.undo.push(Undo {
                project,
                what: what.into(),
            });
            if self.undo.len() > UNDO_DEPTH {
                self.undo.remove(0);
            }
        }
    }

    fn undo(&mut self) {
        let Some(u) = self.undo.pop() else {
            self.message = Some(("Nothing to undo.".into(), false));
            return;
        };
        let i = match self.projects.iter().position(|p| p.id == u.project.id) {
            Some(i) => {
                self.before = Some(self.projects[i].clone());
                self.projects[i] = u.project;
                i
            }
            None => {
                // A deleted project comes back.
                self.projects.insert(0, u.project);
                0
            }
        };
        self.current = i;
        self.save();
        if self.screen == Screen::Project {
            let ix = self.selected_index(&self.rows()).unwrap_or(0);
            self.fix_selection(ix);
        }
        self.message = Some((format!("Undone: {}", u.what), false));
    }

    /// Saves what is remembered between runs. Called when the app quits.
    pub fn save_state(&mut self) -> anyhow::Result<()> {
        self.remember_selection();
        self.state
            .selected
            .retain(|id, _| self.projects.iter().any(|p| &p.id == id));
        self.store.save_state(&self.state)
    }

    fn remember_selection(&mut self) {
        if self.screen == Screen::Project
            && let (Some(p), Some(sel)) = (self.project(), self.selected)
        {
            self.state.selected.insert(p.id.clone(), sel);
        }
    }

    fn open_project(&mut self, i: usize) {
        self.remember_selection();
        self.current = i;
        self.screen = Screen::Project;
        self.tree_scroll = 0;
        self.filter.clear();
        self.selected = self
            .project()
            .and_then(|p| self.state.selected.get(&p.id).copied());
        self.fix_selection(0);
        if let Some(p) = self.project() {
            let project = p.id.clone();
            self.anims.push(Effect::Cascade { project }, 260);
        }
    }

    /// Opens a project on one item, unfolding what hides it.
    fn open_item(&mut self, project: usize, id: u64) {
        self.open_project(project);
        let ancestors: Vec<u64> = self
            .project()
            .map(|p| p.ancestors(id).iter().map(|a| a.id).collect())
            .unwrap_or_default();
        let mut unfolded = false;
        for a in ancestors {
            if let Some(i) = self.project_mut().and_then(|p| p.get_mut(a))
                && i.collapsed
            {
                i.collapsed = false;
                unfolded = true;
            }
        }
        if unfolded {
            self.save();
        }
        self.selected = Some(id);
        self.fix_selection(0);
    }

    /// The start screen's list: items in progress, then open bugs, as (project, item).
    pub fn overview_list(&self) -> (Vec<Entry>, Vec<Entry>) {
        let mut doing = Vec::new();
        let mut bugs = Vec::new();
        for (pi, p) in self.projects.iter().enumerate() {
            for (id, _) in p.tree_order() {
                let Some(i) = p.get(id) else { continue };
                if i.status == Status::Doing {
                    doing.push((pi, id));
                } else if i.kind == Kind::Bug && i.status == Status::Todo {
                    bugs.push((pi, id));
                }
            }
        }
        (doing, bugs)
    }

    /// Keeps the selection on a visible row: a hidden item gives way to its visible ancestor,
    /// a missing one to the row at `fallback`.
    fn fix_selection(&mut self, fallback: usize) {
        let rows = self.rows();
        if rows.is_empty() {
            self.selected = None;
            return;
        }
        let mut sel = self.selected;
        while let Some(id) = sel {
            if rows.iter().any(|r| r.id == id) {
                self.selected = Some(id);
                return;
            }
            sel = self
                .project()
                .and_then(|p| p.get(id))
                .and_then(|i| i.parent);
        }
        self.selected = Some(rows[fallback.min(rows.len() - 1)].id);
    }

    fn selected_index(&self, rows: &[Row]) -> Option<usize> {
        self.selected
            .and_then(|s| rows.iter().position(|r| r.id == s))
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        self.message = None;
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit = true;
            return;
        }
        self.sync();
        self.handle(key);
        // Each key clears the message, so one here is new: type it out.
        if self.message.is_some() {
            self.anims.push(Effect::Typewriter, 220);
        }
        // A change that did not get saved leaves nothing to animate later.
        self.before = None;
    }

    fn handle(&mut self, key: KeyEvent) {
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => match self.screen {
                Screen::Overview => self.overview_key(key),
                Screen::Project => self.project_key(key),
            },
            Mode::Help => {}
            Mode::Input { prompt, field } => self.input_key(key, prompt, field),
            Mode::ChooseType(choice) => self.type_key(key, choice),
            Mode::Confirm(what, msg) => self.confirm_key(key, what, msg),
            Mode::Edit(edit) => self.edit_key(key, edit),
            Mode::NewProject(np) => self.new_project_key(key, np),
            Mode::PickFolder(picker, for_) => self.pick_key(key, picker, for_),
        }
    }

    fn overview_key(&mut self, key: KeyEvent) {
        let n = self.projects.len();
        let (doing, bugs) = self.overview_list();
        let list: Vec<(usize, u64)> = doing.into_iter().chain(bugs).collect();
        if self.focus == Focus::List && list.is_empty() {
            self.focus = Focus::Cards;
        }
        self.list_sel = self.list_sel.min(list.len().saturating_sub(1));
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Char('u') => self.undo(),
            KeyCode::Char('n') => {
                let folder = display_path(&self.cwd);
                self.mode = Mode::NewProject(NewProject {
                    name: TextArea::new(&folder_name(&folder), false),
                    folder: TextArea::new(&folder, false),
                    on_name: false,
                    name_edited: false,
                });
            }
            _ if n == 0 => {}
            KeyCode::Enter => match self.focus {
                Focus::Cards => self.open_project(self.current),
                Focus::List => {
                    if let Some(&(pi, id)) = list.get(self.list_sel) {
                        self.open_item(pi, id);
                    }
                }
            },
            KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => {
                self.focus = Focus::Cards;
                self.current = (self.current + 1) % n;
            }
            KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => {
                self.focus = Focus::Cards;
                self.current = (self.current + n - 1) % n;
            }
            KeyCode::Down | KeyCode::Char('j') if !list.is_empty() => match self.focus {
                Focus::Cards => {
                    self.focus = Focus::List;
                    self.list_sel = 0;
                }
                Focus::List => self.list_sel = (self.list_sel + 1).min(list.len() - 1),
            },
            KeyCode::Up | KeyCode::Char('k') if self.focus == Focus::List => {
                if self.list_sel == 0 {
                    self.focus = Focus::Cards;
                } else {
                    self.list_sel -= 1;
                }
            }
            KeyCode::Char('r') => {
                let name = self.projects[self.current].name.clone();
                self.mode = Mode::Input {
                    prompt: Prompt::RenameProject,
                    field: TextArea::new(&name, false),
                };
            }
            KeyCode::Char('p') => {
                let path = &self.projects[self.current].path;
                let start = if path.is_dir() {
                    path.clone()
                } else {
                    self.cwd.clone()
                };
                self.mode = Mode::PickFolder(Picker::new(&start), PickFor::ProjectPath);
            }
            KeyCode::Char('t') => self.ask_terminal(),
            KeyCode::Char('x') | KeyCode::Delete => {
                let p = &self.projects[self.current];
                let msg = format!(
                    "Delete project '{}' and its {} items? y/n (u undoes)",
                    p.name,
                    p.items.len()
                );
                self.mode = Mode::Confirm(Confirm::DeleteProject, msg);
            }
            _ => {}
        }
    }

    fn project_key(&mut self, key: KeyEvent) {
        let rows = self.rows();
        let ix = self.selected_index(&rows);
        let sel = self.selected;
        let n = self.projects.len();
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Esc if !self.filter.is_empty() => {
                self.filter.clear();
                self.fix_selection(0);
            }
            KeyCode::Esc => {
                self.remember_selection();
                self.screen = Screen::Overview;
                self.focus = Focus::Cards;
            }
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Char('u') => self.undo(),
            KeyCode::Char('/') => {
                self.mode = Mode::Input {
                    prompt: Prompt::Search,
                    field: TextArea::new(&self.filter, false),
                };
            }
            KeyCode::Char('H') => {
                self.state.hide_done = !self.state.hide_done;
                let ix = ix.unwrap_or(0);
                self.fix_selection(ix);
                if self.state.hide_done {
                    self.message = Some(("Done items hidden; H shows them.".into(), false));
                }
            }
            KeyCode::Char('t') => self.ask_terminal(),
            KeyCode::Tab if n > 1 => self.open_project((self.current + 1) % n),
            KeyCode::BackTab if n > 1 => self.open_project((self.current + n - 1) % n),
            KeyCode::Down | KeyCode::Char('j') => self.select_row(&rows, ix.map_or(0, |i| i + 1)),
            KeyCode::Up | KeyCode::Char('k') => {
                self.select_row(&rows, ix.map_or(0, |i| i.saturating_sub(1)))
            }
            KeyCode::PageDown => self.select_row(&rows, ix.map_or(0, |i| i + 10)),
            KeyCode::PageUp => self.select_row(&rows, ix.map_or(0, |i| i.saturating_sub(10))),
            KeyCode::Home | KeyCode::Char('g') => self.select_row(&rows, 0),
            KeyCode::End | KeyCode::Char('G') => self.select_row(&rows, usize::MAX),
            KeyCode::Char('a') => {
                let parent = sel
                    .and_then(|s| self.project().and_then(|p| p.get(s)))
                    .and_then(|i| i.parent);
                self.mode = Mode::ChooseType(TypeChoice::NewItem { parent, after: sel });
            }
            _ if sel.is_none() => {}
            _ => self.item_key(key, sel.unwrap()),
        }
    }

    /// Asks the main loop for a terminal in the selected project's folder.
    fn ask_terminal(&mut self) {
        let path = &self.projects[self.current].path;
        if path.is_dir() {
            self.open_terminal = Some(path.clone());
        } else {
            let msg = format!("No such folder: {}", display_path(path));
            self.message = Some((msg, true));
        }
    }

    /// Keys that act on the selected item.
    fn item_key(&mut self, key: KeyEvent, id: u64) {
        let Some(item) = self.project().and_then(|p| p.get(id)).cloned() else {
            return;
        };
        let has_children = self.project().is_some_and(|p| p.has_children(id));
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Char('>') | KeyCode::Right if key.code != KeyCode::Right || shift => {
                self.checkpoint(format!("indent '{}'", item.title));
                if self.project_mut().is_some_and(|p| p.indent(id)) {
                    self.save();
                } else {
                    self.undo.pop();
                    self.message = Some(("No item above it to go under.".into(), true));
                }
            }
            KeyCode::Char('<') | KeyCode::Left if key.code != KeyCode::Left || shift => {
                self.checkpoint(format!("outdent '{}'", item.title));
                if self.project_mut().is_some_and(|p| p.outdent(id)) {
                    self.save();
                } else {
                    self.undo.pop();
                    self.message = Some(("It is already at the top level.".into(), true));
                }
            }
            KeyCode::Char('p') => {
                self.checkpoint(format!("pin '{}'", item.title));
                if let Some(p) = self.project_mut() {
                    p.edit_item(id, |i| i.pinned = !i.pinned);
                    self.save();
                }
            }
            KeyCode::Enter if has_children => self.set_collapsed(id, !item.collapsed),
            KeyCode::Right | KeyCode::Char('l') if has_children => self.set_collapsed(id, false),
            KeyCode::Left | KeyCode::Char('h') => {
                if has_children && !item.collapsed {
                    self.set_collapsed(id, true);
                } else if item.parent.is_some() {
                    self.selected = item.parent;
                }
            }
            KeyCode::Char('s') => {
                self.mode = Mode::Input {
                    prompt: Prompt::NewItem {
                        kind: Kind::Task,
                        parent: Some(id),
                        after: None,
                    },
                    field: TextArea::new("", false),
                };
            }
            KeyCode::Char('e') => {
                self.mode = Mode::Edit(EditItem {
                    id,
                    title: TextArea::new(&item.title, false),
                    notes: TextArea::new(&item.notes, true),
                    on_notes: false,
                    notes_scroll: 0,
                });
            }
            KeyCode::Char('T') => self.mode = Mode::ChooseType(TypeChoice::Change(id)),
            KeyCode::Char('r') => {
                self.mode = Mode::Input {
                    prompt: Prompt::Remind(id),
                    field: TextArea::new(&remind_text(&item), false),
                };
            }
            KeyCode::Char(' ') => self.set_status(
                id,
                if item.status == Status::Done {
                    Status::Todo
                } else {
                    Status::Done
                },
            ),
            KeyCode::Char('w') => self.set_status(
                id,
                if item.status == Status::Doing {
                    Status::Todo
                } else {
                    Status::Doing
                },
            ),
            KeyCode::Char('d') | KeyCode::Delete => {
                let under = self.project().map_or(0, |p| p.subtree(id).len() - 1);
                let extra = match under {
                    0 => String::new(),
                    1 => " and its sub-item".into(),
                    n => format!(" and its {n} sub-items"),
                };
                let msg = format!(
                    "Delete [{}] '{}'{extra}? y/n (u undoes)",
                    item.kind.tag(),
                    item.title
                );
                self.mode = Mode::Confirm(Confirm::DeleteItem(id), msg);
            }
            KeyCode::Char('J') | KeyCode::Char('K') => {
                let up = key.code == KeyCode::Char('K');
                self.checkpoint(format!("move '{}'", item.title));
                if self.project_mut().is_some_and(|p| p.move_item(id, up)) {
                    self.save();
                } else {
                    self.undo.pop();
                }
            }
            _ => {}
        }
    }

    fn select_row(&mut self, rows: &[Row], ix: usize) {
        if let Some(r) = rows.get(ix.min(rows.len().saturating_sub(1))) {
            self.selected = Some(r.id);
        }
    }

    fn set_collapsed(&mut self, id: u64, collapsed: bool) {
        if let Some(i) = self.project_mut().and_then(|p| p.get_mut(id))
            && i.collapsed != collapsed
        {
            i.collapsed = collapsed;
            self.save();
        }
    }

    fn set_status(&mut self, id: u64, status: Status) {
        let Some(title) = self
            .project()
            .and_then(|p| p.get(id))
            .map(|i| i.title.clone())
        else {
            return;
        };
        self.checkpoint(format!("mark '{title}' {}", status.word()));
        let Some(p) = self.project_mut() else { return };
        p.edit_item(id, |i| i.status = status);
        let parent = p.get(id).and_then(|i| i.parent);
        let ready = parent
            .filter(|&par| status == Status::Done && p.ready_to_close(par))
            .and_then(|par| p.get(par))
            .map(|par| par.title.clone());
        self.save();
        if let Some(t) = ready {
            self.message = Some((
                format!("Everything under '{t}' is done: close it too?"),
                false,
            ));
        }
    }

    fn input_key(&mut self, key: KeyEvent, mut prompt: Prompt, mut field: TextArea) {
        if matches!(prompt, Prompt::Search) {
            match key.code {
                KeyCode::Esc => self.filter.clear(),
                KeyCode::Enter => {}
                _ => {
                    field.input(key);
                    self.filter = field.text().trim().to_string();
                    self.mode = Mode::Input { prompt, field };
                }
            }
            let ix = self.selected_index(&self.rows()).unwrap_or(0);
            self.fix_selection(ix);
            return;
        }
        match key.code {
            KeyCode::Esc => {}
            KeyCode::Enter => self.submit(prompt, field),
            KeyCode::Tab => {
                if let Prompt::NewItem { kind, .. } = &mut prompt {
                    *kind = kind.next();
                }
                self.mode = Mode::Input { prompt, field };
            }
            _ => {
                field.input(key);
                self.mode = Mode::Input { prompt, field };
            }
        }
    }

    /// Acts on a typed line. A line that is refused puts the prompt back, with a message.
    fn submit(&mut self, prompt: Prompt, field: TextArea) {
        let text = field.text().trim().to_string();
        let retry = |app: &mut App, msg: String, prompt: Prompt, field: TextArea| {
            app.message = Some((msg, true));
            app.mode = Mode::Input { prompt, field };
        };
        match prompt {
            Prompt::RenameProject | Prompt::NewItem { .. } if text.is_empty() => {
                retry(self, "It needs a name.".into(), prompt, field);
            }
            Prompt::Search => {}
            Prompt::RenameProject => {
                self.checkpoint("rename the project");
                if let Some(p) = self.project_mut() {
                    p.name = text;
                    p.touch();
                }
                self.save();
            }
            Prompt::NewItem {
                kind,
                parent,
                after,
            } => {
                self.checkpoint(format!("add '{text}'"));
                if let Some(p) = self.project_mut() {
                    let id = p.add_item(kind, text, parent, after);
                    self.selected = Some(id);
                    self.save();
                }
            }
            Prompt::Remind(id) => self.set_reminder(id, &text, prompt, field),
        }
    }

    /// Sets the reminder typed for an item; an empty line removes it.
    fn set_reminder(&mut self, id: u64, text: &str, prompt: Prompt, field: TextArea) {
        let Some(item) = self.project().and_then(|p| p.get(id)).cloned() else {
            return;
        };
        if text == remind_text(&item) && !text.is_empty() {
            return; // Unchanged.
        }
        let at = if text.is_empty() {
            if item.remind_at.is_none() {
                return;
            }
            None
        } else {
            match remind::parse_when(text, now()) {
                Ok(t) => Some(t),
                Err(msg) => {
                    self.message = Some((msg, true));
                    self.mode = Mode::Input { prompt, field };
                    return;
                }
            }
        };
        let what = if at.is_some() { "set" } else { "remove" };
        self.checkpoint(format!("{what} the reminder on '{}'", item.title));
        if let Some(p) = self.project_mut() {
            p.edit_item(id, |i| i.set_reminder(at));
            self.save();
        }
        if self.message.is_some() {
            return; // The save was refused; that message says why.
        }
        self.message = Some(match at {
            Some(t) => (format!("Reminder set for {}.", remind::long(t)), false),
            None => ("Reminder removed.".into(), false),
        });
    }

    fn new_project_key(&mut self, key: KeyEvent, mut np: NewProject) {
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Char('o') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                let start = self
                    .check_path(np.folder.text().trim(), None)
                    .unwrap_or(self.cwd.clone());
                self.mode = Mode::PickFolder(Picker::new(&start), PickFor::NewProject(np));
                return;
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                np.on_name = !np.on_name
            }
            KeyCode::Enter if !np.on_name => np.on_name = true,
            KeyCode::Enter => match self.check_path(np.folder.text().trim(), None) {
                Err(msg) => {
                    self.message = Some((msg, true));
                    np.on_name = false;
                }
                Ok(_) if np.name.text().trim().is_empty() => {
                    self.message = Some(("It needs a name.".into(), true));
                }
                Ok(path) => {
                    let p = Project::new(np.name.text().trim().to_string(), path);
                    self.projects.insert(0, p);
                    self.current = 0;
                    self.save();
                    self.open_project(0);
                    return;
                }
            },
            _ if np.on_name => {
                if np.name.input(key) {
                    np.name_edited = true;
                }
            }
            _ => {
                if np.folder.input(key) && !np.name_edited {
                    np.name = TextArea::new(&folder_name(&np.folder.text()), false);
                }
            }
        }
        self.mode = Mode::NewProject(np);
    }

    fn pick_key(&mut self, key: KeyEvent, mut picker: Picker, for_: PickFor) {
        let picked = match picker.key(key) {
            Outcome::Stay => None,
            Outcome::Cancel => {
                if let PickFor::NewProject(np) = for_ {
                    self.mode = Mode::NewProject(np);
                }
                return;
            }
            Outcome::Picked(path) => Some(path),
        };
        let Some(path) = picked else {
            self.mode = Mode::PickFolder(picker, for_);
            return;
        };
        match for_ {
            PickFor::NewProject(mut np) => {
                np.folder = TextArea::new(&display_path(&path), false);
                if !np.name_edited {
                    np.name = TextArea::new(&folder_name(&np.folder.text()), false);
                }
                np.on_name = true;
                self.mode = Mode::NewProject(np);
            }
            PickFor::ProjectPath => {
                match self.check_path(&path.to_string_lossy(), Some(self.current)) {
                    Ok(path) => {
                        self.checkpoint("change the project's folder");
                        if let Some(p) = self.project_mut() {
                            p.path = path;
                            p.touch();
                        }
                        self.save();
                    }
                    Err(msg) => {
                        self.message = Some((msg, true));
                        self.mode = Mode::PickFolder(picker, for_);
                    }
                }
            }
        }
    }

    /// Resolves a typed folder: `~` and relative paths are allowed, and no two projects share one.
    pub fn check_path(&self, text: &str, except: Option<usize>) -> Result<PathBuf, String> {
        if text.is_empty() {
            return Err("It needs a folder.".into());
        }
        let expanded = match text.strip_prefix('~') {
            Some(rest) => match home_dir() {
                Some(h) => h.join(rest.trim_start_matches('/')),
                None => PathBuf::from(text),
            },
            None => PathBuf::from(text),
        };
        let full = self.cwd.join(expanded);
        let path =
            canonical(&full).map_err(|_| format!("No such folder: {}", display_path(&full)))?;
        if !path.is_dir() {
            return Err(format!("Not a folder: {}", display_path(&path)));
        }
        if let Some((_, other)) = self
            .projects
            .iter()
            .enumerate()
            .find(|(i, p)| Some(*i) != except && p.path == path)
        {
            return Err(format!("'{}' already tracks that folder.", other.name));
        }
        Ok(path)
    }

    fn type_key(&mut self, key: KeyEvent, choice: TypeChoice) {
        let KeyCode::Char(c) = key.code else {
            if key.code != KeyCode::Esc {
                self.mode = Mode::ChooseType(choice);
            }
            return;
        };
        let Some(kind) = Kind::from_key(c) else {
            self.mode = Mode::ChooseType(choice);
            return;
        };
        match choice {
            TypeChoice::NewItem { parent, after } => {
                self.mode = Mode::Input {
                    prompt: Prompt::NewItem {
                        kind,
                        parent,
                        after,
                    },
                    field: TextArea::new("", false),
                };
            }
            TypeChoice::Change(id) => {
                self.checkpoint("change the type");
                if let Some(p) = self.project_mut() {
                    p.edit_item(id, |i| i.kind = kind);
                    self.save();
                }
            }
        }
    }

    fn confirm_key(&mut self, key: KeyEvent, what: Confirm, _msg: String) {
        if !matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y')) {
            return;
        }
        match what {
            Confirm::DeleteProject => {
                self.checkpoint(format!(
                    "delete project '{}'",
                    self.projects[self.current].name
                ));
                let p = self.projects.remove(self.current);
                if let Err(e) = self.store.delete(&p) {
                    self.message = Some((format!("{e:#}"), true));
                    self.projects.insert(self.current, p);
                    return;
                }
                self.current = self.current.min(self.projects.len().saturating_sub(1));
            }
            Confirm::DeleteItem(id) => {
                let title = self
                    .project()
                    .and_then(|p| p.get(id))
                    .map(|i| i.title.clone());
                self.checkpoint(format!("delete '{}'", title.unwrap_or_default()));
                let rows = self.rows();
                let ix = rows.iter().position(|r| r.id == id).unwrap_or(0);
                if let Some(p) = self.project_mut() {
                    p.delete_item(id);
                }
                self.save();
                self.selected = None;
                self.fix_selection(ix);
            }
        }
    }

    fn edit_key(&mut self, key: KeyEvent, mut edit: EditItem) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Char('s') if ctrl => {
                let title = edit.title.text().trim().to_string();
                if title.is_empty() {
                    self.message = Some(("It needs a title.".into(), true));
                } else {
                    let notes = edit.notes.text().trim_end().to_string();
                    self.checkpoint(format!("edit '{title}'"));
                    if let Some(p) = self.project_mut() {
                        p.edit_item(edit.id, |i| {
                            i.title = title;
                            i.notes = notes;
                        });
                    }
                    self.save();
                    return;
                }
            }
            KeyCode::Tab | KeyCode::BackTab => edit.on_notes = !edit.on_notes,
            KeyCode::Enter | KeyCode::Down if !edit.on_notes => edit.on_notes = true,
            KeyCode::Up if edit.on_notes && edit.notes.cursor().0 == 0 => edit.on_notes = false,
            _ if edit.on_notes => {
                edit.notes.input(key);
            }
            _ => {
                edit.title.input(key);
            }
        }
        self.mode = Mode::Edit(edit);
    }
}

/// The item's reminder as the reminder prompt starts with it.
fn remind_text(item: &crate::model::Item) -> String {
    item.remind_at
        .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

/// Adds the kept children of `parent` to the rows. A search shows matches inside folded
/// items too.
fn walk(
    p: &Project,
    parent: Option<u64>,
    depth: usize,
    guides: &[bool],
    keep: &HashSet<u64>,
    searching: bool,
    out: &mut Vec<Row>,
) {
    let kids: Vec<_> = p
        .children(parent)
        .filter(|k| keep.contains(&k.id))
        .collect();
    for (i, k) in kids.iter().enumerate() {
        let last = i + 1 == kids.len();
        out.push(Row {
            id: k.id,
            depth,
            guides: guides.to_vec(),
            last,
        });
        if !k.collapsed || searching {
            let mut g = guides.to_vec();
            if depth > 0 {
                g.push(!last);
            }
            walk(p, Some(k.id), depth + 1, &g, keep, searching, out);
        }
    }
}

/// The last part of a typed folder, as a project name: `~/code/my-app/` gives `my-app`
/// (and `C:\\code\\my-app` too).
fn folder_name(text: &str) -> String {
    let sep = |c: char| c == '/' || c == '\\';
    text.trim()
        .trim_end_matches(sep)
        .rsplit(sep)
        .next()
        .filter(|s| !s.is_empty() && *s != "~" && *s != "." && *s != "..")
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
thread_local! {
    /// The home folder for `display_path` in tests, so screens read `~/code/...` anywhere.
    pub static TEST_HOME: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(h) = TEST_HOME.with(|h| h.borrow().clone()) {
        return Some(h);
    }
    dirs::home_dir()
}

/// A path with the home folder shown as `~`.
pub fn display_path(path: &Path) -> String {
    if let Some(home) = home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~/{}", rest.display())
        };
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn type_text(app: &mut App, s: &str) {
        for c in s.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    #[test]
    fn new_project_dialog() {
        let root = std::env::temp_dir().join(format!("kit-np-{}", std::process::id()));
        let start = root.join("start-here");
        std::fs::create_dir_all(root.join("other/web-shop")).unwrap();
        std::fs::create_dir_all(&start).unwrap();
        let start = canonical(&start).unwrap();
        let mut app = App::new(Store::at(root.join("data")).unwrap(), start.clone()).unwrap();

        // Opens on the folder, with the current folder and its name filled in.
        press(&mut app, KeyCode::Char('n'));
        let Mode::NewProject(np) = &app.mode else {
            panic!("no dialog")
        };
        assert!(!np.on_name);
        assert_eq!(np.name.text(), "start-here");

        // Typing another folder renames, until the name is typed by hand.
        app.on_key(KeyCode::Char('u').into_ctrl());
        type_text(&mut app, "../other/web-shop");
        let Mode::NewProject(np) = &app.mode else {
            panic!()
        };
        assert_eq!(np.name.text(), "web-shop");

        // A folder that is not there keeps the dialog on the folder.
        type_text(&mut app, "x");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Enter);
        assert!(matches!(&app.mode, Mode::NewProject(np) if !np.on_name));
        press(&mut app, KeyCode::Backspace);

        press(&mut app, KeyCode::Enter); // to the name
        type_text(&mut app, " v2");
        app.on_key(KeyCode::Char('u').into_ctrl());
        type_text(&mut app, "Web Shop");
        press(&mut app, KeyCode::Enter); // create
        assert!(matches!(app.mode, Mode::Normal));
        assert_eq!(app.screen, Screen::Project);
        assert_eq!(app.projects[0].name, "Web Shop");
        assert_eq!(
            app.projects[0].path,
            canonical(&root.join("other/web-shop")).unwrap()
        );

        // The same folder again is refused.
        app.screen = Screen::Overview;
        press(&mut app, KeyCode::Char('n'));
        app.on_key(KeyCode::Char('u').into_ctrl());
        type_text(&mut app, "../other/web-shop");
        assert!(
            app.check_path("../other/web-shop", None)
                .unwrap_err()
                .contains("already tracks")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn t_opens_a_terminal_in_the_project_folder() {
        let root = std::env::temp_dir().join(format!("kit-sh-{}", std::process::id()));
        let folder = root.join("web-shop");
        std::fs::create_dir_all(&folder).unwrap();
        let folder = canonical(&folder).unwrap();
        let mut app = App::new(Store::at(root.join("data")).unwrap(), root.clone()).unwrap();
        app.projects
            .push(Project::new("Web Shop".into(), folder.clone()));

        press(&mut app, KeyCode::Char('t'));
        assert_eq!(app.open_terminal.take(), Some(folder.clone()));

        // Also from inside the project, where T changes the type instead.
        app.open_project(0);
        press(&mut app, KeyCode::Char('t'));
        assert_eq!(app.open_terminal.take(), Some(folder.clone()));
        assert!(matches!(app.mode, Mode::Normal));
        app.screen = Screen::Overview;

        // A folder that is gone says so, and opens nothing.
        std::fs::remove_dir_all(&folder).unwrap();
        press(&mut app, KeyCode::Char('t'));
        assert_eq!(app.open_terminal, None);
        assert!(matches!(&app.message, Some((m, true)) if m.starts_with("No such folder")));
        std::fs::remove_dir_all(root).unwrap();
    }

    trait Ctrl {
        fn into_ctrl(self) -> KeyEvent;
    }
    impl Ctrl for KeyCode {
        fn into_ctrl(self) -> KeyEvent {
            KeyEvent::new(self, KeyModifiers::CONTROL)
        }
    }

    #[test]
    fn names_from_folders() {
        assert_eq!(folder_name("~/code/my-app/"), "my-app");
        assert_eq!(folder_name("/srv/site"), "site");
        assert_eq!(folder_name("~"), "");
        assert_eq!(folder_name(".."), "");
        assert_eq!(folder_name(r"C:\code\my-app\"), "my-app");
    }
}
