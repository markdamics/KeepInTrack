//! Projects, items and the tree operations on them.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Bug,
    Feature,
    Task,
    Chore,
    Note,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Bug,
        Kind::Feature,
        Kind::Task,
        Kind::Chore,
        Kind::Note,
    ];

    pub fn tag(self) -> &'static str {
        match self {
            Kind::Bug => "BUG",
            Kind::Feature => "FTR",
            Kind::Task => "TSK",
            Kind::Chore => "CHR",
            Kind::Note => "NTE",
        }
    }

    /// The key that picks this kind in the "New:" prompt, and the rest of its word.
    pub fn key(self) -> (char, &'static str) {
        match self {
            Kind::Bug => ('b', "ug"),
            Kind::Feature => ('f', "eature"),
            Kind::Task => ('t', "ask"),
            Kind::Chore => ('c', "hore"),
            Kind::Note => ('n', "ote"),
        }
    }

    pub fn from_key(c: char) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key().0 == c)
    }

    pub fn next(self) -> Kind {
        let i = Kind::ALL.iter().position(|k| *k == self).unwrap_or(0);
        Kind::ALL[(i + 1) % Kind::ALL.len()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Todo,
    Doing,
    Done,
}

impl Status {
    pub fn icon(self) -> &'static str {
        match self {
            Status::Todo => "( )",
            Status::Doing => "(~)",
            Status::Done => "(x)",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Status::Todo => "todo",
            Status::Doing => "doing",
            Status::Done => "done",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    /// `None` for a top-level item.
    pub parent: Option<u64>,
    pub kind: Kind,
    pub title: String,
    pub status: Status,
    #[serde(default)]
    pub notes: String,
    pub created: DateTime<Local>,
    pub updated: DateTime<Local>,
    /// Whether its sub-items are hidden in the tree.
    #[serde(default)]
    pub collapsed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    pub todo: usize,
    pub doing: usize,
    pub done: usize,
}

impl Tally {
    pub fn total(&self) -> usize {
        self.todo + self.doing + self.done
    }

    pub fn percent(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.done * 100 / self.total()
        }
    }

    fn add(&mut self, s: Status) {
        match s {
            Status::Todo => self.todo += 1,
            Status::Doing => self.doing += 1,
            Status::Done => self.done += 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    /// Also the name of its file in the data folder.
    pub id: String,
    pub name: String,
    /// The project's folder on this machine.
    pub path: PathBuf,
    pub created: DateTime<Local>,
    pub updated: DateTime<Local>,
    #[serde(default = "first_id")]
    pub next_id: u64,
    /// Items in sibling order: the order among items with the same parent is their order here.
    #[serde(default)]
    pub items: Vec<Item>,
}

fn first_id() -> u64 {
    1
}

impl Project {
    pub fn new(name: String, path: PathBuf) -> Project {
        let now = Local::now();
        Project {
            id: format!("{}-{}", slug(&name), now.format("%Y%m%d%H%M%S%3f")),
            name,
            path,
            created: now,
            updated: now,
            next_id: 1,
            items: Vec::new(),
        }
    }

    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }

    pub fn children(&self, parent: Option<u64>) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(move |i| i.parent == parent)
    }

    pub fn has_children(&self, id: u64) -> bool {
        self.items.iter().any(|i| i.parent == Some(id))
    }

    /// Status counts of the direct sub-items of `parent`.
    pub fn tally_children(&self, parent: Option<u64>) -> Tally {
        let mut t = Tally::default();
        for i in self.children(parent) {
            t.add(i.status);
        }
        t
    }

    /// Status counts of every item in the project.
    pub fn tally(&self) -> Tally {
        let mut t = Tally::default();
        for i in &self.items {
            t.add(i.status);
        }
        t
    }

    pub fn count_kind(&self, kind: Kind) -> usize {
        self.items.iter().filter(|i| i.kind == kind).count()
    }

    /// The id and all its descendants.
    pub fn subtree(&self, id: u64) -> Vec<u64> {
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() {
            let p = out[i];
            out.extend(self.children(Some(p)).map(|c| c.id));
            i += 1;
        }
        out
    }

    pub fn touch(&mut self) {
        self.updated = Local::now();
    }

    /// Adds an item under `parent`, right after the sibling `after`, or last.
    pub fn add_item(
        &mut self,
        kind: Kind,
        title: String,
        parent: Option<u64>,
        after: Option<u64>,
    ) -> u64 {
        let now = Local::now();
        let id = self.next_id;
        self.next_id += 1;
        let item = Item {
            id,
            parent,
            kind,
            title,
            status: Status::Todo,
            notes: String::new(),
            created: now,
            updated: now,
            collapsed: false,
        };
        match after.and_then(|a| self.index_of(a)) {
            Some(ix) => self.items.insert(ix + 1, item),
            None => self.items.push(item),
        }
        if let Some(p) = parent.and_then(|p| self.get_mut(p)) {
            p.collapsed = false;
        }
        self.touch();
        id
    }

    /// Removes the item and everything under it. Returns how many items went.
    pub fn delete_item(&mut self, id: u64) -> usize {
        let gone = self.subtree(id);
        self.items.retain(|i| !gone.contains(&i.id));
        self.touch();
        gone.len()
    }

    /// Swaps the item with its previous (`up`) or next sibling. False when there is none.
    pub fn move_item(&mut self, id: u64, up: bool) -> bool {
        let Some(ix) = self.index_of(id) else {
            return false;
        };
        let parent = self.items[ix].parent;
        let other = if up {
            self.items[..ix].iter().rposition(|i| i.parent == parent)
        } else {
            self.items[ix + 1..]
                .iter()
                .position(|i| i.parent == parent)
                .map(|p| p + ix + 1)
        };
        match other {
            Some(o) => {
                self.items.swap(ix, o);
                self.touch();
                true
            }
            None => false,
        }
    }

    /// Changes an item through `f`, stamping it and the project as updated.
    pub fn edit_item(&mut self, id: u64, f: impl FnOnce(&mut Item)) {
        if let Some(item) = self.get_mut(id) {
            f(item);
            item.updated = Local::now();
            self.touch();
        }
    }
}

/// A file-name-safe form of a project name.
fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if s.is_empty() {
        "project".into()
    } else {
        s.chars().take(40).collect()
    }
}

/// The project whose folder is `dir` or the closest folder above it.
pub fn project_for_dir(projects: &[Project], dir: &Path) -> Option<usize> {
    projects
        .iter()
        .enumerate()
        .filter(|(_, p)| dir.starts_with(&p.path))
        .max_by_key(|(_, p)| p.path.components().count())
        .map(|(i, _)| i)
}

/// "just now", "5 minutes ago", "2 days ago", ...
pub fn ago(t: DateTime<Local>) -> String {
    let secs = (Local::now() - t).num_seconds().max(0);
    let (n, unit) = match secs {
        s if s < 60 => return "just now".into(),
        s if s < 3600 => (s / 60, "minute"),
        s if s < 86_400 => (s / 3600, "hour"),
        s if s < 86_400 * 14 => (s / 86_400, "day"),
        s if s < 86_400 * 60 => (s / (86_400 * 7), "week"),
        s if s < 86_400 * 365 => (s / (86_400 * 30), "month"),
        s => (s / (86_400 * 365), "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Project {
        let mut p = Project::new("My Project".into(), "/tmp/x".into());
        let a = p.add_item(Kind::Bug, "a".into(), None, None);
        p.add_item(Kind::Task, "a1".into(), Some(a), None);
        p.add_item(Kind::Task, "a2".into(), Some(a), None);
        p.add_item(Kind::Feature, "b".into(), None, None);
        p
    }

    #[test]
    fn moves_among_siblings_only() {
        let mut p = sample();
        // a2 (id 3) up past a1 (id 2), not past b.
        assert!(p.move_item(3, true));
        let kids: Vec<_> = p.children(Some(1)).map(|i| i.id).collect();
        assert_eq!(kids, vec![3, 2]);
        assert!(!p.move_item(3, true));
        // b (id 4) up past a (id 1).
        assert!(p.move_item(4, true));
        let top: Vec<_> = p.children(None).map(|i| i.id).collect();
        assert_eq!(top, vec![4, 1]);
    }

    #[test]
    fn delete_takes_subtree() {
        let mut p = sample();
        assert_eq!(p.delete_item(1), 3);
        assert_eq!(p.items.len(), 1);
    }

    #[test]
    fn add_after_sibling() {
        let mut p = sample();
        let n = p.add_item(Kind::Note, "after a".into(), None, Some(1));
        let top: Vec<_> = p.children(None).map(|i| i.id).collect();
        assert_eq!(top, vec![1, n, 4]);
    }

    #[test]
    fn finds_project_for_subfolder() {
        let a = Project::new("a".into(), "/home/u/code".into());
        let b = Project::new("b".into(), "/home/u/code/app".into());
        let ps = vec![a, b];
        assert_eq!(
            project_for_dir(&ps, Path::new("/home/u/code/app/src")),
            Some(1)
        );
        assert_eq!(project_for_dir(&ps, Path::new("/home/u/code/lib")), Some(0));
        assert_eq!(project_for_dir(&ps, Path::new("/home/u/codex")), None);
        assert_eq!(project_for_dir(&ps, Path::new("/home/u")), None);
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("My Project!"), "my-project");
        assert_eq!(slug("***"), "project");
    }
}
