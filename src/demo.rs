//! `kit -demo`: the app with made-up projects, in a folder of its own that goes when it quits.
//!
//! The same projects make the documentation's screenshots (see `docs.rs`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Duration;
use chrono::TimeZone;

use crate::model::{Kind, Project, Status};
use crate::store::Store;

/// A demo's folder: `home/` holds the projects' folders, `data/` the app's data.
pub struct Demo {
    root: PathBuf,
}

impl Demo {
    pub fn create() -> Result<Demo> {
        let root = std::env::temp_dir().join(format!("kit-demo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let demo = Demo { root };
        let mut store = Store::at(demo.data())?;
        for p in sample(&demo.home()) {
            store
                .save(&p)
                .context("could not write the demo projects")?;
        }
        Ok(demo)
    }

    pub fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    pub fn data(&self) -> PathBuf {
        self.root.join("data")
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// (kind, title, status, notes, sub-items as (title, status))
type Spec<'a> = (Kind, &'a str, Status, &'a str, &'a [(&'a str, Status)]);

fn project(home: &Path, name: &str, folder: &str, days_ago: i64, items: &[Spec]) -> Project {
    use Status::*;
    let path = home.join(folder);
    let _ = std::fs::create_dir_all(&path); // a missing folder only shows as missing
    let mut p = Project::new(name.into(), path);
    for (kind, title, status, notes, subs) in items {
        let id = p.add_item(*kind, (*title).into(), None, None);
        p.edit_item(id, |i| {
            i.status = *status;
            i.notes = (*notes).into();
        });
        for (t, s) in *subs {
            let c = p.add_item(Kind::Task, (*t).into(), Some(id), None);
            p.edit_item(c, |i| i.status = *s);
        }
    }
    // Spread the dates out so they read like real use.
    let now = crate::model::now();
    p.created = now - Duration::days(days_ago + 40);
    for (n, i) in p.items.iter_mut().enumerate() {
        i.created = now - Duration::days(days_ago + 12 - (n as i64 % 9));
        i.updated = now - Duration::days(days_ago) - Duration::minutes(37 * n as i64 + 5);
        if i.status == Todo {
            i.updated = i.created;
        }
    }
    for i in p.items.iter_mut().filter(|i| i.title.starts_with("Export")) {
        i.collapsed = true; // shows the folded marker
    }
    for i in p
        .items
        .iter_mut()
        .filter(|i| i.title.starts_with("Product images"))
    {
        i.pinned = true; // shows the pin
    }
    for i in p
        .items
        .iter_mut()
        .filter(|i| i.title.starts_with("Upgrade to Node"))
    {
        // shows a reminder: tomorrow at 9:00
        let nine = (now + Duration::days(1)).date_naive().and_hms_opt(9, 0, 0);
        i.remind_at = nine.and_then(|t| chrono::Local.from_local_datetime(&t).earliest());
    }
    p.updated = now - Duration::days(days_ago) - Duration::seconds(20);
    p
}

pub fn sample(home: &Path) -> Vec<Project> {
    use Kind::*;
    use Status::*;
    vec![
        project(
            home,
            "Acme Store",
            "code/acme-store",
            0,
            &[
                (
                    Bug,
                    "Checkout fails with an expired coupon",
                    Doing,
                    "Only with coupons that expire today: the check compares dates in UTC.",
                    &[
                        ("Reproduce with a test coupon", Done),
                        ("Compare expiry in the shop's time zone", Doing),
                        ("Add a regression test", Todo),
                    ],
                ),
                (
                    Feature,
                    "Dark mode",
                    Doing,
                    "Follow the system theme by default.\nThe toggle lives in Settings > Appearance.",
                    &[
                        ("Define colour tokens", Done),
                        ("Theme toggle in settings", Doing),
                        ("Persist the choice across sessions", Todo),
                    ],
                ),
                (
                    Feature,
                    "Export orders to CSV",
                    Todo,
                    "",
                    &[("Pick the columns", Todo), ("Stream large exports", Todo)],
                ),
                (
                    Bug,
                    "Product images flicker on resize",
                    Todo,
                    "",
                    &[("Debounce the resize handler", Todo)],
                ),
                (
                    Chore,
                    "Upgrade to Node 22",
                    Todo,
                    "",
                    &[
                        ("Update the CI image", Done),
                        ("Check changelogs for breaking changes", Todo),
                    ],
                ),
                (Task, "Update README screenshots", Todo, "", &[]),
                (Task, "Set up CI", Done, "", &[]),
                (Note, "Ask Sam about the release date", Todo, "", &[]),
            ],
        ),
        project(
            home,
            "Mobile App",
            "code/mobile-app",
            2,
            &[
                (
                    Bug,
                    "Sync stalls on a flaky network",
                    Todo,
                    "",
                    &[
                        ("Add a retry with backoff", Todo),
                        ("Show an offline banner", Todo),
                    ],
                ),
                (Bug, "Push notifications arrive twice", Done, "", &[]),
                (
                    Feature,
                    "Offline mode",
                    Doing,
                    "",
                    &[
                        ("Cache the last 50 orders", Done),
                        ("Queue changes made offline", Doing),
                        ("Resolve conflicts on reconnect", Todo),
                    ],
                ),
                (
                    Feature,
                    "Sign in with Face ID",
                    Done,
                    "",
                    &[("Keychain storage", Done)],
                ),
                (Task, "Release 2.4 to TestFlight", Done, "", &[]),
                (Chore, "Remove the old analytics SDK", Done, "", &[]),
                (
                    Note,
                    "Store review guidelines changed in March",
                    Todo,
                    "",
                    &[],
                ),
            ],
        ),
        project(
            home,
            "Website",
            "code/website",
            9,
            &[
                (
                    Bug,
                    "Cart total rounds the wrong way",
                    Doing,
                    "",
                    &[("Use integer cents", Done), ("Fix the tax display", Done)],
                ),
                (
                    Feature,
                    "Search the blog",
                    Todo,
                    "",
                    &[("Index posts at build time", Todo)],
                ),
                (Task, "Write the pricing page", Done, "", &[]),
                (Task, "Compress hero images", Done, "", &[]),
                (Chore, "Renew the domain", Done, "", &[]),
            ],
        ),
        project(
            home,
            "Home Server",
            "homelab",
            22,
            &[
                (Chore, "Renew TLS certificates", Todo, "", &[]),
                (Chore, "Test restoring a backup", Todo, "", &[]),
                (Task, "Move Jellyfin to the new disk", Done, "", &[]),
                (Note, "UPS battery is from 2021", Todo, "", &[]),
            ],
        ),
    ]
}
