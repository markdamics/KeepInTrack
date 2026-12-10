//! App state and what each key does.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::model::{Kind, Project, Status, project_for_dir};
use crate::picker::{Outcome, Picker};
use crate::store::Store;
use crate::textarea::TextArea;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Overview,
    Project,
}

/// What a line typed in the bottom bar is for.
#[derive(Debug, Clone)]
pub enum Prompt {
    RenameProject,
    NewItem {
        kind: Kind,
        parent: Option<u64>,
        after: Option<u64>,
    },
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
    /// The 1-based position of a top-level item; `None` for sub-items.
    pub number: Option<usize>,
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
    remembered: HashMap<String, u64>,
}

impl App {
    pub fn new(store: Store, cwd: PathBuf) -> anyhow::Result<App> {
        let (projects, problems) = store.load()?;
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
            remembered: HashMap::new(),
        };
        if let Some(i) = project_for_dir(&app.projects, &app.cwd) {
            app.open_project(i);
        }
        Ok(app)
    }

    pub fn project(&self) -> Option<&Project> {
        self.projects.get(self.current)
    }

    fn project_mut(&mut self) -> Option<&mut Project> {
        self.projects.get_mut(self.current)
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut out = Vec::new();
        if let Some(p) = self.project() {
            walk(p, None, 0, &[], &mut out);
        }
        out
    }

    fn save(&mut self) {
        if let Some(p) = self.projects.get(self.current)
            && let Err(e) = self.store.save(p)
        {
            self.message = Some((format!("{e:#}"), true));
        }
    }

    fn open_project(&mut self, i: usize) {
        if let Some(p) = self.project()
            && let Some(sel) = self.selected
        {
            self.remembered.insert(p.id.clone(), sel);
        }
        self.current = i;
        self.screen = Screen::Project;
        self.tree_scroll = 0;
        self.selected = self
            .project()
            .and_then(|p| self.remembered.get(&p.id).copied());
        self.fix_selection(0);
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
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.mode = Mode::Help,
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
            KeyCode::Enter => self.open_project(self.current),
            KeyCode::Tab
            | KeyCode::Right
            | KeyCode::Char('l')
            | KeyCode::Down
            | KeyCode::Char('j') => {
                self.current = (self.current + 1) % n;
            }
            KeyCode::BackTab
            | KeyCode::Left
            | KeyCode::Char('h')
            | KeyCode::Up
            | KeyCode::Char('k') => {
                self.current = (self.current + n - 1) % n;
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
            KeyCode::Char('x') | KeyCode::Delete => {
                let p = &self.projects[self.current];
                let msg = format!(
                    "Delete project '{}' and its {} items? y/n",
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
            KeyCode::Esc => {
                self.screen = Screen::Overview;
                if let (Some(s), Some(p)) = (sel, self.project()) {
                    self.remembered.insert(p.id.clone(), s);
                }
            }
            KeyCode::Char('?') => self.mode = Mode::Help,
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

    /// Keys that act on the selected item.
    fn item_key(&mut self, key: KeyEvent, id: u64) {
        let Some(item) = self.project().and_then(|p| p.get(id)).cloned() else {
            return;
        };
        let has_children = self.project().is_some_and(|p| p.has_children(id));
        match key.code {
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
            KeyCode::Char('t') => self.mode = Mode::ChooseType(TypeChoice::Change(id)),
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
                let msg = format!("Delete [{}] '{}'{extra}? y/n", item.kind.tag(), item.title);
                self.mode = Mode::Confirm(Confirm::DeleteItem(id), msg);
            }
            KeyCode::Char('J') | KeyCode::Char('K') => {
                let up = key.code == KeyCode::Char('K');
                if self.project_mut().is_some_and(|p| p.move_item(id, up)) {
                    self.save();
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
        if let Some(p) = self.project_mut() {
            p.edit_item(id, |i| i.status = status);
            self.save();
        }
    }

    fn input_key(&mut self, key: KeyEvent, mut prompt: Prompt, mut field: TextArea) {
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
            Prompt::RenameProject => {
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
                if let Some(p) = self.project_mut() {
                    let id = p.add_item(kind, text, parent, after);
                    self.selected = Some(id);
                    self.save();
                }
            }
        }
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
            Some(rest) => match dirs::home_dir() {
                Some(h) => h.join(rest.trim_start_matches('/')),
                None => PathBuf::from(text),
            },
            None => PathBuf::from(text),
        };
        let full = self.cwd.join(expanded);
        let path = full
            .canonicalize()
            .map_err(|_| format!("No such folder: {}", display_path(&full)))?;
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
                let p = self.projects.remove(self.current);
                if let Err(e) = self.store.delete(&p) {
                    self.message = Some((format!("{e:#}"), true));
                    self.projects.insert(self.current, p);
                    return;
                }
                self.current = self.current.min(self.projects.len().saturating_sub(1));
            }
            Confirm::DeleteItem(id) => {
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

fn walk(p: &Project, parent: Option<u64>, depth: usize, guides: &[bool], out: &mut Vec<Row>) {
    let kids: Vec<_> = p.children(parent).collect();
    for (i, k) in kids.iter().enumerate() {
        let last = i + 1 == kids.len();
        out.push(Row {
            id: k.id,
            depth,
            guides: guides.to_vec(),
            last,
            number: (depth == 0).then_some(i + 1),
        });
        if !k.collapsed {
            let mut g = guides.to_vec();
            if depth > 0 {
                g.push(!last);
            }
            walk(p, Some(k.id), depth + 1, &g, out);
        }
    }
}

/// The last part of a typed folder, as a project name: `~/code/my-app/` gives `my-app`.
fn folder_name(text: &str) -> String {
    text.trim()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty() && *s != "~" && *s != "." && *s != "..")
        .unwrap_or_default()
        .to_string()
}

/// A path with the home folder shown as `~`.
pub fn display_path(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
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
        let start = start.canonicalize().unwrap();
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
            root.join("other/web-shop").canonicalize().unwrap()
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
    }
}
