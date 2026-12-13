//! Where KeepInTrack keeps its data: one JSON file per project in the KeepInTrack folder.
//!
//! The folder is `$KIT_DATA_DIR` if set, else `KeepInTrack` in the platform's data folder
//! (`~/.local/share/KeepInTrack` on Linux).
//!
//! Several writers can share the folder: the app, `kit` commands and agents (through
//! `kit mcp`). The store remembers when it last read or wrote each file, and refuses to
//! overwrite a file that changed since: the caller reloads and tries again, so no one's
//! edit is silently lost.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::model::Project;

/// What the app remembers between runs, apart from the projects.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UiState {
    /// The selected item of each project, by project id.
    #[serde(default)]
    pub selected: HashMap<String, u64>,
    #[serde(default)]
    pub hide_done: bool,
}

/// The error `save` gives when the file changed since this store last saw it.
#[derive(Debug)]
pub struct Conflict(pub PathBuf);

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} changed outside this kit", self.0.display())
    }
}

impl std::error::Error for Conflict {}

/// A file's modification time and size: if either moved, someone wrote it.
type Stamp = (SystemTime, u64);

fn stamp(m: &fs::Metadata) -> Option<Stamp> {
    Some((m.modified().ok()?, m.len()))
}

pub struct Store {
    dir: PathBuf,
    /// Each project file's modification time and size when this store last read or wrote it.
    seen: BTreeMap<PathBuf, Stamp>,
}

impl Store {
    pub fn open() -> Result<Store> {
        let dir = match std::env::var_os("KIT_DATA_DIR") {
            Some(d) => PathBuf::from(d),
            None => dirs::data_dir()
                .context("could not find this machine's data folder; set KIT_DATA_DIR")?
                .join("KeepInTrack"),
        };
        Store::at(dir)
    }

    pub fn at(dir: PathBuf) -> Result<Store> {
        let store = Store {
            dir,
            seen: BTreeMap::new(),
        };
        fs::create_dir_all(store.projects_dir())
            .with_context(|| format!("could not create {}", store.projects_dir().display()))?;
        Ok(store)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn projects_dir(&self) -> PathBuf {
        self.dir.join("projects")
    }

    fn file(&self, p: &Project) -> PathBuf {
        self.projects_dir().join(format!("{}.json", p.id))
    }

    /// The project files there now, with their modification times.
    fn scan(&self) -> Result<BTreeMap<PathBuf, Stamp>> {
        let mut out = BTreeMap::new();
        for entry in fs::read_dir(self.projects_dir())? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            if let Some(t) = entry.metadata().ok().as_ref().and_then(stamp) {
                out.insert(path, t);
            }
        }
        Ok(out)
    }

    /// Whether any project file was added, changed or removed since the last load or save.
    pub fn changed_on_disk(&self) -> bool {
        self.scan().is_ok_and(|now| now != self.seen)
    }

    /// Every project, most recently edited first. Unreadable files are reported, not fatal.
    pub fn load(&mut self) -> Result<(Vec<Project>, Vec<String>)> {
        let mut projects = Vec::new();
        let mut problems = Vec::new();
        let files = self.scan()?;
        for path in files.keys() {
            match fs::read_to_string(path)
                .map_err(anyhow::Error::from)
                .and_then(|s| serde_json::from_str::<Project>(&s).map_err(Into::into))
            {
                Ok(p) => projects.push(p),
                Err(e) => problems.push(format!("skipped {}: {e}", path.display())),
            }
        }
        self.seen = files;
        projects.sort_by_key(|p| std::cmp::Reverse(p.updated));
        Ok((projects, problems))
    }

    /// Writes the project through a temporary file, so a crash never leaves half a file.
    /// Fails with [`Conflict`] if the file changed since this store last read or wrote it.
    pub fn save(&mut self, p: &Project) -> Result<()> {
        let path = self.file(p);
        let on_disk = fs::metadata(&path).ok().as_ref().and_then(stamp);
        if on_disk != self.seen.get(&path).copied() {
            bail!(Conflict(path));
        }
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_string_pretty(p)? + "\n")
            .with_context(|| format!("could not write {}", tmp.display()))?;
        fs::rename(&tmp, &path).with_context(|| format!("could not write {}", path.display()))?;
        if let Some(t) = fs::metadata(&path).ok().as_ref().and_then(stamp) {
            self.seen.insert(path, t);
        }
        Ok(())
    }

    pub fn delete(&mut self, p: &Project) -> Result<()> {
        let path = self.file(p);
        if path.exists() {
            fs::remove_file(&path)
                .with_context(|| format!("could not delete {}", path.display()))?;
        }
        self.seen.remove(&path);
        Ok(())
    }

    fn state_file(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    /// The app's remembered state; empty when there is none or it cannot be read.
    pub fn load_state(&self) -> UiState {
        fs::read_to_string(self.state_file())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_state(&self, state: &UiState) -> Result<()> {
        fs::write(self.state_file(), serde_json::to_string_pretty(state)?)
            .with_context(|| format!("could not write {}", self.state_file().display()))
    }
}

/// Whether an error is a [`Conflict`].
pub fn is_conflict(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Conflict>().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("kit-test-{name}-{}", std::process::id()))
    }

    #[test]
    fn round_trip() {
        let dir = temp("rt");
        let mut store = Store::at(dir.clone()).unwrap();
        let mut p = Project::new("Round trip".into(), "/tmp".into());
        p.add_item(Kind::Bug, "x".into(), None, None);
        store.save(&p).unwrap();
        let (loaded, problems) = store.load().unwrap();
        assert!(problems.is_empty());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].items[0].title, "x");
        assert_eq!(loaded[0].path, PathBuf::from("/tmp"));
        store.delete(&p).unwrap();
        assert!(store.load().unwrap().0.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_to_overwrite_outside_changes() {
        let dir = temp("conflict");
        let mut a = Store::at(dir.clone()).unwrap();
        let mut p = Project::new("Shared".into(), "/tmp".into());
        a.save(&p).unwrap();

        // Another writer (say, `kit add` from an agent) changes the file.
        let mut b = Store::at(dir.clone()).unwrap();
        let (mut theirs, _) = b.load().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        theirs[0].add_item(Kind::Task, "from the agent".into(), None, None);
        b.save(&theirs[0]).unwrap();

        assert!(a.changed_on_disk());
        p.add_item(Kind::Task, "from the app".into(), None, None);
        let err = a.save(&p).unwrap_err();
        assert!(is_conflict(&err));

        // After a reload, saving works and keeps both.
        let (mut fresh, _) = a.load().unwrap();
        assert!(!a.changed_on_disk());
        fresh[0].add_item(Kind::Task, "from the app".into(), None, None);
        a.save(&fresh[0]).unwrap();
        let (last, _) = b.load().unwrap();
        assert_eq!(last[0].items.len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
