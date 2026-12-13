//! A folder browser: walk the folders with the keyboard and pick one.

use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// The first row: picks the folder being shown.
    UseThis,
    Parent,
    Folder,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub kind: EntryKind,
    pub name: String,
    pub path: PathBuf,
    /// Holds a `.git`, so it is likely a project.
    pub git: bool,
}

pub enum Outcome {
    Stay,
    Cancel,
    Picked(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Picker {
    pub dir: PathBuf,
    /// The rows shown: the special rows, then the folders that match the filter.
    pub entries: Vec<Entry>,
    pub selected: usize,
    /// First row in view, kept by the renderer.
    pub scroll: usize,
    pub filter: String,
    /// Set when the folder could not be read.
    pub error: Option<String>,
    folders: Vec<Entry>,
}

impl Picker {
    pub fn new(dir: &Path) -> Picker {
        let mut p = Picker {
            dir: PathBuf::new(),
            entries: Vec::new(),
            selected: 0,
            scroll: 0,
            filter: String::new(),
            error: None,
            folders: Vec::new(),
        };
        p.enter(dir);
        p
    }

    /// Shows `dir`, with "use this folder" selected.
    fn enter(&mut self, dir: &Path) {
        self.dir = crate::model::canonical(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.filter.clear();
        self.selected = 0;
        self.scroll = 0;
        self.load();
    }

    fn load(&mut self) {
        self.error = None;
        self.folders.clear();
        match std::fs::read_dir(&self.dir) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let path = e.path();
                    if !path.is_dir() {
                        continue; // also follows links to folders
                    }
                    let name = e.file_name().to_string_lossy().into_owned();
                    let git = path.join(".git").exists();
                    self.folders.push(Entry {
                        kind: EntryKind::Folder,
                        name,
                        path,
                        git,
                    });
                }
                self.folders.sort_by_key(|e| e.name.to_lowercase());
            }
            Err(e) => self.error = Some(format!("Can't read this folder: {e}")),
        }
        self.refilter();
    }

    /// Rebuilds the rows. Hidden folders show only when the filter starts with a dot.
    fn refilter(&mut self) {
        let f = self.filter.to_lowercase();
        let mut rows = vec![Entry {
            kind: EntryKind::UseThis,
            name: String::new(),
            path: self.dir.clone(),
            git: self.dir.join(".git").exists(),
        }];
        if let Some(parent) = self.dir.parent() {
            rows.push(Entry {
                kind: EntryKind::Parent,
                name: "..".into(),
                path: parent.to_path_buf(),
                git: false,
            });
        }
        let specials = rows.len();
        let mut matches: Vec<&Entry> = self
            .folders
            .iter()
            .filter(|e| {
                (!e.name.starts_with('.') || f.starts_with('.'))
                    && e.name.to_lowercase().contains(&f)
            })
            .collect();
        // Names that start with the filter come first.
        matches.sort_by_key(|e| !e.name.to_lowercase().starts_with(&f));
        rows.extend(matches.into_iter().cloned());
        self.entries = rows;
        self.selected = if f.is_empty() || self.entries.len() == specials {
            0
        } else {
            specials
        };
    }

    pub fn folder_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.kind == EntryKind::Folder)
            .count()
    }

    fn up(&mut self) {
        let from = self
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
            self.enter(&parent);
            if let Some(i) = self
                .entries
                .iter()
                .position(|e| Some(&e.name) == from.as_ref())
            {
                self.selected = i;
            }
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Outcome {
        let last = self.entries.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc if !self.filter.is_empty() => {
                self.filter.clear();
                self.refilter();
            }
            KeyCode::Esc => return Outcome::Cancel,
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(last),
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(10),
            KeyCode::PageDown => self.selected = (self.selected + 10).min(last),
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = last,
            KeyCode::Enter | KeyCode::Right => {
                let Some(e) = self.entries.get(self.selected).cloned() else {
                    return Outcome::Stay;
                };
                match e.kind {
                    EntryKind::UseThis if key.code == KeyCode::Enter => {
                        return Outcome::Picked(e.path);
                    }
                    EntryKind::UseThis => {}
                    EntryKind::Parent => self.up(),
                    EntryKind::Folder => self.enter(&e.path),
                }
            }
            KeyCode::Tab => {
                if let Some(e) = self.entries.get(self.selected) {
                    return Outcome::Picked(e.path.clone());
                }
            }
            KeyCode::Left => self.up(),
            KeyCode::Backspace if self.filter.is_empty() => self.up(),
            KeyCode::Backspace => {
                self.filter.pop();
                self.refilter();
            }
            KeyCode::Char('~') if self.filter.is_empty() => {
                if let Some(home) = dirs::home_dir() {
                    self.enter(&home);
                }
            }
            KeyCode::Char('/') if self.filter.is_empty() => self.enter(Path::new("/")),
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.filter.push(c);
                self.refilter();
            }
            _ => {}
        }
        Outcome::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(p: &mut Picker, code: KeyCode) -> Outcome {
        p.key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn browses_filters_and_picks() {
        let root = std::env::temp_dir().join(format!("kit-pick-{}", std::process::id()));
        for d in ["Alpha/inner", "beta/.git", "gamma", ".hidden"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("file.txt"), "").unwrap();
        let root = crate::model::canonical(&root).unwrap();
        let mut p = Picker::new(&root);
        let names: Vec<_> = p.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["", "..", "Alpha", "beta", "gamma"]);
        assert!(p.entries[3].git);

        // Filter, then go in with Enter, and back up to where we were.
        for c in "alp".chars() {
            press(&mut p, KeyCode::Char(c));
        }
        assert_eq!(p.entries[p.selected].name, "Alpha");
        press(&mut p, KeyCode::Enter);
        assert_eq!(p.dir, root.join("Alpha"));
        press(&mut p, KeyCode::Backspace);
        assert_eq!(p.dir, root);
        assert_eq!(p.entries[p.selected].name, "Alpha");

        // A leading dot shows hidden folders.
        press(&mut p, KeyCode::Char('.'));
        assert!(p.entries.iter().any(|e| e.name == ".hidden"));
        press(&mut p, KeyCode::Esc); // clears the filter
        assert!(p.filter.is_empty());

        // Tab picks the highlighted folder; Enter on the first row picks the folder shown.
        press(&mut p, KeyCode::Down);
        press(&mut p, KeyCode::Down);
        assert!(
            matches!(press(&mut p, KeyCode::Tab), Outcome::Picked(x) if x == root.join("Alpha"))
        );
        press(&mut p, KeyCode::Home);
        assert!(matches!(press(&mut p, KeyCode::Enter), Outcome::Picked(x) if x == root));
        assert!(matches!(press(&mut p, KeyCode::Esc), Outcome::Cancel));
        std::fs::remove_dir_all(root).unwrap();
    }
}
