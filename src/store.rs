//! Where KeepInTrack keeps its data: one JSON file per project in the KeepInTrack folder.
//!
//! The folder is `$KIT_DATA_DIR` if set, else `KeepInTrack` in the platform's data folder
//! (`~/.local/share/KeepInTrack` on Linux).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::model::Project;

pub struct Store {
    dir: PathBuf,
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
        let store = Store { dir };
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

    /// Every project, most recently edited first. Unreadable files are reported, not fatal.
    pub fn load(&self) -> Result<(Vec<Project>, Vec<String>)> {
        let mut projects = Vec::new();
        let mut problems = Vec::new();
        for entry in fs::read_dir(self.projects_dir())? {
            let path = entry?.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            match fs::read_to_string(&path)
                .map_err(anyhow::Error::from)
                .and_then(|s| serde_json::from_str::<Project>(&s).map_err(Into::into))
            {
                Ok(p) => projects.push(p),
                Err(e) => problems.push(format!("skipped {}: {e}", path.display())),
            }
        }
        projects.sort_by_key(|p| std::cmp::Reverse(p.updated));
        Ok((projects, problems))
    }

    /// Writes the project through a temporary file, so a crash never leaves half a file.
    pub fn save(&self, p: &Project) -> Result<()> {
        let path = self.file(p);
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(p)?)
            .with_context(|| format!("could not write {}", tmp.display()))?;
        fs::rename(&tmp, &path).with_context(|| format!("could not write {}", path.display()))?;
        Ok(())
    }

    pub fn delete(&self, p: &Project) -> Result<()> {
        let path = self.file(p);
        if path.exists() {
            fs::remove_file(&path)
                .with_context(|| format!("could not delete {}", path.display()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    #[test]
    fn round_trip() {
        let dir = std::env::temp_dir().join(format!("kit-test-{}", std::process::id()));
        let store = Store::at(dir.clone()).unwrap();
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
}
