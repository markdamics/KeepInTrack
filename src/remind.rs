//! Reminders: a time on an item, and a desktop notification when it comes.
//!
//! Two things send them: the app, while it is open (it looks every two seconds), and
//! `kit remind --check`, which a timer installed by `kit remind --install` runs every
//! minute. Each marks the item as reminded and saves *before* notifying; the store refuses
//! a save over a file someone else changed, so when both run, only one of them notifies.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Weekday};

use crate::model::{Item, Kind, Project};

/// The time a day without one gets: `tomorrow` is tomorrow at 9:00.
const DEFAULT_HOUR: u32 = 9;

pub const EXAMPLES: &str = "in 2h, tomorrow 9:00, fri 14:00, 2026-12-20 14:00";

// ---------------------------------------------------------------- reading a time

/// Reads a time as people type it: `in 30m`, `2h`, `tomorrow 9am`, `fri 14:00`, `17:30`,
/// `2026-12-20 14:00`, or an RFC 3339 time. A time of day alone is today, or tomorrow
/// once it has passed.
pub fn parse_when(text: &str, now: DateTime<Local>) -> Result<DateTime<Local>, String> {
    let bad = || {
        format!(
            "Could not read '{}' as a time; try {EXAMPLES}.",
            text.trim()
        )
    };
    let s = text.trim().to_lowercase();
    if s.is_empty() {
        return Err(bad());
    }
    if let Ok(t) = DateTime::parse_from_rfc3339(text.trim()) {
        return Ok(t.with_timezone(&Local));
    }
    if let Some(d) = parse_duration(s.strip_prefix("in ").unwrap_or(&s)) {
        return Ok(now + d);
    }

    // `2026-12-20t14:00`, as RFC 3339 writes it without seconds.
    let s = match s.split_at_checked(10) {
        Some((d, rest))
            if rest.starts_with('t') && NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok() =>
        {
            format!("{d} {}", &rest[1..])
        }
        _ => s.clone(),
    };
    let words: Vec<&str> = s.split_whitespace().filter(|w| *w != "at").collect();
    let (day, time) = match words[..] {
        [one] => match parse_time(one) {
            Some(t) => (None, Some(t)),
            None => (Some(parse_day(one, now).ok_or_else(bad)?), None),
        },
        // "9 am", "tomorrow 9 pm"
        [t, ap @ ("am" | "pm")] => (None, Some(parse_time(&format!("{t}{ap}")).ok_or_else(bad)?)),
        [d, t, ap @ ("am" | "pm")] => (
            Some(parse_day(d, now).ok_or_else(bad)?),
            Some(parse_time(&format!("{t}{ap}")).ok_or_else(bad)?),
        ),
        [d, t] => (
            Some(parse_day(d, now).ok_or_else(bad)?),
            Some(parse_time(t).ok_or_else(bad)?),
        ),
        _ => return Err(bad()),
    };

    let today = now.date_naive();
    let at = |d: NaiveDate, t: NaiveTime| {
        Local
            .from_local_datetime(&d.and_time(t))
            .earliest()
            .ok_or_else(|| "That time does not exist here (the clocks change).".to_string())
    };
    let default_time = NaiveTime::from_hms_opt(DEFAULT_HOUR, 0, 0).expect("a valid time");
    let when = match (day, time) {
        (None, Some(t)) => {
            let today_at = at(today, t)?;
            if today_at > now {
                today_at
            } else {
                at(today + Duration::days(1), t)?
            }
        }
        (Some(Day::Date(d)), t) => at(d, t.unwrap_or(default_time))?,
        (Some(Day::Weekday(wd)), t) => {
            let t = t.unwrap_or(default_time);
            let ahead =
                (wd.num_days_from_monday() + 7 - today.weekday().num_days_from_monday()) % 7;
            let first = at(today + Duration::days(ahead.into()), t)?;
            if first > now {
                first
            } else {
                at(today + Duration::days(i64::from(ahead) + 7), t)?
            }
        }
        (None, None) => return Err(bad()),
    };
    if when <= now {
        return Err("That time has passed.".into());
    }
    Ok(when)
}

enum Day {
    Date(NaiveDate),
    Weekday(Weekday),
}

fn parse_day(w: &str, now: DateTime<Local>) -> Option<Day> {
    let today = now.date_naive();
    match w {
        "today" => return Some(Day::Date(today)),
        "tomorrow" | "tmr" | "tmrw" => return Some(Day::Date(today + Duration::days(1))),
        _ => {}
    }
    if let Ok(d) = NaiveDate::parse_from_str(w, "%Y-%m-%d") {
        return Some(Day::Date(d));
    }
    // "mon", "monday", "tues", ...
    const DAYS: [(&str, Weekday); 7] = [
        ("monday", Weekday::Mon),
        ("tuesday", Weekday::Tue),
        ("wednesday", Weekday::Wed),
        ("thursday", Weekday::Thu),
        ("friday", Weekday::Fri),
        ("saturday", Weekday::Sat),
        ("sunday", Weekday::Sun),
    ];
    DAYS.iter()
        .find(|(name, _)| w.len() >= 3 && name.starts_with(w))
        .map(|(_, wd)| Day::Weekday(*wd))
}

/// `9`, `9am`, `9:30`, `9:30pm`, `17:00`, `12am`.
fn parse_time(w: &str) -> Option<NaiveTime> {
    let (num, pm) = match (w.strip_suffix("am"), w.strip_suffix("pm")) {
        (Some(n), _) => (n, Some(false)),
        (_, Some(n)) => (n, Some(true)),
        _ => (w, None),
    };
    let (h, m) = match num.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        Some(_) => return None,
        None => (num.parse::<u32>().ok()?, 0),
    };
    let h = match pm {
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(true) => h % 12 + 12,
        Some(false) => h % 12,
        None => h,
    };
    NaiveTime::from_hms_opt(h, m, 0)
}

/// `30m`, `2h`, `1 day`, `3 weeks`, `90min`.
fn parse_duration(s: &str) -> Option<Duration> {
    let s = s.trim();
    let split = s.find(|c: char| !c.is_ascii_digit())?;
    let n: i64 = s[..split].parse().ok()?;
    let unit = s[split..].trim();
    let mins = match unit {
        "m" | "min" | "mins" | "minute" | "minutes" => 1,
        "h" | "hr" | "hrs" | "hour" | "hours" => 60,
        "d" | "day" | "days" => 60 * 24,
        "w" | "week" | "weeks" => 60 * 24 * 7,
        _ => return None,
    };
    (n > 0).then(|| Duration::minutes(n * mins))
}

// ---------------------------------------------------------------- showing a time

/// A reminder time, short: `14:00` today, `fri 14:00` this week, `20 dec 14:00` later.
pub fn short(t: DateTime<Local>, now: DateTime<Local>) -> String {
    let days = (t.date_naive() - now.date_naive()).num_days();
    let fmt = match days {
        0 => "%H:%M",
        1..=6 => "%a %H:%M",
        _ if t.year() == now.year() => "%-d %b %H:%M",
        _ => "%Y-%m-%d %H:%M",
    };
    t.format(fmt).to_string().to_lowercase()
}

/// `@ fri 14:00` for a reminder to come, `@ due` for one that went off on an open item.
pub fn mark(i: &Item, now: DateTime<Local>) -> Option<String> {
    let t = i.remind_at?;
    if i.status == crate::model::Status::Done {
        None
    } else if i.reminded || t <= now {
        Some("@ due".into())
    } else {
        Some(format!("@ {}", short(t, now)))
    }
}

/// A reminder time in full, as the details and `kit show` give it.
pub fn long(t: DateTime<Local>) -> String {
    t.format("%a %Y-%m-%d %H:%M").to_string()
}

// ---------------------------------------------------------------- sending

/// One notification to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub project: String,
    pub id: u64,
    pub kind: Kind,
    pub title: String,
}

impl Due {
    fn new(p: &Project, i: &Item) -> Due {
        Due {
            project: p.name.clone(),
            id: i.id,
            kind: i.kind,
            title: i.title.clone(),
        }
    }

    /// `#12 [BUG] Login fails`
    pub fn line(&self) -> String {
        format!("#{} [{}] {}", self.id, self.kind.tag(), self.title)
    }
}

/// Whether any of the project's reminders is due.
pub fn any_due(p: &Project, now: DateTime<Local>) -> bool {
    p.items.iter().any(|i| i.reminder_due(now))
}

/// Marks the project's due reminders as sent, and gives what to send. It leaves `updated`
/// alone: sending a reminder is not an edit.
pub fn take_due(p: &mut Project, now: DateTime<Local>) -> Vec<Due> {
    let mut out = Vec::new();
    for ix in 0..p.items.len() {
        if p.items[ix].reminder_due(now) {
            out.push(Due::new(p, &p.items[ix]));
            p.items[ix].reminded = true;
        }
    }
    out
}

#[cfg(test)]
thread_local! {
    /// What tests "sent", instead of real notifications.
    pub static SENT: std::cell::RefCell<Vec<Due>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Shows one desktop notification.
#[cfg(not(test))]
pub fn notify(d: &Due) -> Result<()> {
    notify_rust::Notification::new()
        .appname("kit")
        .summary(&format!("kit: {}", d.project))
        .body(&d.line())
        .show()
        .map(|_| ())
        .context("could not show a desktop notification")
}

/// In tests, notes what would have been sent.
#[cfg(test)]
pub fn notify(d: &Due) -> Result<()> {
    SENT.with(|s| s.borrow_mut().push(d.clone()));
    Ok(())
}

// ---------------------------------------------------------------- the timer

const UNIT: &str = "kit-remind";
const LAUNCHD_LABEL: &str = "com.keepintrack.remind";
const TASK_NAME: &str = "kit remind";

/// The command the timer runs: this kit, with the data folder it uses now.
fn this_kit() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("could not find the kit program")?;
    Ok(crate::model::canonical(&exe).unwrap_or(exe))
}

fn run(cmd: &mut Command) -> Result<()> {
    let out = cmd
        .output()
        .with_context(|| format!("could not run {:?}", cmd.get_program()))?;
    if !out.status.success() {
        bail!(
            "{:?} failed: {}",
            cmd.get_program(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Sets up a timer that runs `kit remind --check` every minute. Returns what it did.
pub fn install(data_dir: &std::path::Path) -> Result<String> {
    let kit = this_kit()?;
    if cfg!(target_os = "macos") {
        install_launchd(&kit, data_dir)
    } else if cfg!(windows) {
        install_schtasks(&kit, data_dir)
    } else {
        install_systemd(&kit, data_dir)
    }
}

pub fn uninstall() -> Result<String> {
    if cfg!(target_os = "macos") {
        let plist = launchd_plist()?;
        let _ = run(Command::new("launchctl").arg("unload").arg(&plist));
        if plist.exists() {
            std::fs::remove_file(&plist)?;
        }
        Ok(format!("Removed {}.", plist.display()))
    } else if cfg!(windows) {
        run(Command::new("schtasks").args(["/Delete", "/TN", TASK_NAME, "/F"]))?;
        Ok(format!("Removed the scheduled task '{TASK_NAME}'."))
    } else {
        let dir = systemd_dir()?;
        let _ = run(Command::new("systemctl").args([
            "--user",
            "disable",
            "--now",
            &format!("{UNIT}.timer"),
        ]));
        for ext in ["timer", "service"] {
            let f = dir.join(format!("{UNIT}.{ext}"));
            if f.exists() {
                std::fs::remove_file(&f)?;
            }
        }
        let _ = run(Command::new("systemctl").args(["--user", "daemon-reload"]));
        Ok("Removed the kit-remind timer.".into())
    }
}

fn systemd_dir() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("could not find this machine's config folder")?
        .join("systemd/user"))
}

/// systemd quotes: a path with spaces or quotes still works.
fn systemd_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn install_systemd(kit: &std::path::Path, data_dir: &std::path::Path) -> Result<String> {
    let has_systemd = Command::new("systemctl")
        .args(["--user", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    let line = format!("{} remind --check", kit.display());
    if !has_systemd {
        bail!(
            "no systemd here. Add this line with `crontab -e` instead:\n  \
             * * * * * KIT_DATA_DIR='{}' {line}",
            data_dir.display()
        );
    }
    let dir = systemd_dir()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("could not create {}", dir.display()))?;
    let service = format!(
        "[Unit]\nDescription=kit: send due reminders\n\n[Service]\nType=oneshot\n\
         Environment={}\nExecStart={} remind --check\n",
        systemd_quote(&format!("KIT_DATA_DIR={}", data_dir.display())),
        systemd_quote(&kit.to_string_lossy()),
    );
    let timer = "[Unit]\nDescription=kit: look for due reminders every minute\n\n\
                 [Timer]\nOnCalendar=*-*-* *:*:00\nAccuracySec=1s\nPersistent=true\n\n\
                 [Install]\nWantedBy=timers.target\n";
    std::fs::write(dir.join(format!("{UNIT}.service")), service)?;
    std::fs::write(dir.join(format!("{UNIT}.timer")), timer)?;
    run(Command::new("systemctl").args(["--user", "daemon-reload"]))?;
    run(Command::new("systemctl").args(["--user", "enable", "--now", &format!("{UNIT}.timer")]))?;
    Ok(format!(
        "Reminders are on: a systemd timer runs `{line}` every minute.\n\
         It lives in {}/{UNIT}.timer; kit remind --uninstall removes it.",
        crate::app::display_path(&dir)
    ))
}

fn launchd_plist() -> Result<PathBuf> {
    Ok(dirs::home_dir()
        .context("could not find the home folder")?
        .join(format!("Library/LaunchAgents/{LAUNCHD_LABEL}.plist")))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn install_launchd(kit: &std::path::Path, data_dir: &std::path::Path) -> Result<String> {
    let plist = launchd_plist()?;
    if let Some(dir) = plist.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let body = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LAUNCHD_LABEL}</string>
  <key>ProgramArguments</key>
  <array><string>{}</string><string>remind</string><string>--check</string></array>
  <key>EnvironmentVariables</key>
  <dict><key>KIT_DATA_DIR</key><string>{}</string></dict>
  <key>StartInterval</key><integer>60</integer>
  <key>RunAtLoad</key><true/>
</dict>
</plist>
"#,
        xml_escape(&kit.to_string_lossy()),
        xml_escape(&data_dir.to_string_lossy()),
    );
    let _ = run(Command::new("launchctl").arg("unload").arg(&plist));
    std::fs::write(&plist, body)?;
    run(Command::new("launchctl").args(["load", "-w"]).arg(&plist))?;
    Ok(format!(
        "Reminders are on: launchd runs `kit remind --check` every minute.\n\
         It lives in {}; kit remind --uninstall removes it.",
        crate::app::display_path(&plist)
    ))
}

fn install_schtasks(kit: &std::path::Path, data_dir: &std::path::Path) -> Result<String> {
    // The task cannot set an environment variable, so a non-default data folder would
    // be missed: say so rather than check the wrong folder.
    if std::env::var_os("KIT_DATA_DIR").is_some() {
        bail!(
            "KIT_DATA_DIR is set, and a scheduled task would not see it; \
             set it for your user account in Windows' settings first, then install again"
        );
    }
    let _ = data_dir;
    let tr = format!("\"{}\" remind --check", kit.display());
    run(Command::new("schtasks").args([
        "/Create", "/SC", "MINUTE", "/MO", "1", "/TN", TASK_NAME, "/TR", &tr, "/F",
    ]))?;
    Ok(format!(
        "Reminders are on: the scheduled task '{TASK_NAME}' runs `kit remind --check` \
         every minute.\nkit remind --uninstall removes it."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wednesday 2026-12-16 10:30.
    fn wed() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 16, 10, 30, 0).unwrap()
    }

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    #[test]
    fn reads_times() {
        let now = wed();
        let p = |s| parse_when(s, now);
        assert_eq!(p("in 30m").unwrap(), now + Duration::minutes(30));
        assert_eq!(p("2h").unwrap(), now + Duration::hours(2));
        assert_eq!(p("in 1 day").unwrap(), now + Duration::days(1));
        assert_eq!(p("3 weeks").unwrap(), now + Duration::weeks(3));
        assert_eq!(p("17:00").unwrap(), at(2026, 12, 16, 17, 0));
        assert_eq!(p("9:00").unwrap(), at(2026, 12, 17, 9, 0)); // passed: tomorrow
        assert_eq!(p("5pm").unwrap(), at(2026, 12, 16, 17, 0));
        assert_eq!(p("5 pm").unwrap(), at(2026, 12, 16, 17, 0));
        assert_eq!(p("12am").unwrap(), at(2026, 12, 17, 0, 0));
        assert_eq!(p("tomorrow").unwrap(), at(2026, 12, 17, 9, 0));
        assert_eq!(p("Tomorrow at 9:30pm").unwrap(), at(2026, 12, 17, 21, 30));
        assert_eq!(p("today 18:15").unwrap(), at(2026, 12, 16, 18, 15));
        assert_eq!(p("fri 14:00").unwrap(), at(2026, 12, 18, 14, 0));
        assert_eq!(p("monday").unwrap(), at(2026, 12, 21, 9, 0));
        assert_eq!(p("wed 11:00").unwrap(), at(2026, 12, 16, 11, 0)); // later today
        assert_eq!(p("wed 10:00").unwrap(), at(2026, 12, 23, 10, 0)); // next week
        assert_eq!(p("2026-12-20 14:00").unwrap(), at(2026, 12, 20, 14, 0));
        assert_eq!(p("2026-12-20T14:00").unwrap(), at(2026, 12, 20, 14, 0));
        assert_eq!(p("2027-01-02").unwrap(), at(2027, 1, 2, 9, 0));
        assert!(p("today").is_err()); // 9:00 has passed
        assert!(p("2026-12-01 9:00").unwrap_err().contains("passed"));
        for bad in ["", "soon", "25:00", "13pm", "in 0m", "fr 9", "tomorrow 9:5"] {
            assert!(p(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn shows_times() {
        let now = wed();
        assert_eq!(short(at(2026, 12, 16, 14, 0), now), "14:00");
        assert_eq!(short(at(2026, 12, 18, 9, 5), now), "fri 09:05");
        assert_eq!(short(at(2026, 12, 30, 9, 0), now), "30 dec 09:00");
        assert_eq!(short(at(2027, 1, 30, 9, 0), now), "2027-01-30 09:00");
    }

    #[test]
    fn takes_each_due_reminder_once() {
        let now = wed();
        let mut p = Project::new("Shop".into(), "/tmp".into());
        let a = p.add_item(Kind::Bug, "due".into(), None, None);
        let b = p.add_item(Kind::Task, "later".into(), None, None);
        let c = p.add_item(Kind::Task, "done already".into(), None, None);
        p.edit_item(a, |i| i.set_reminder(Some(now - Duration::minutes(1))));
        p.edit_item(b, |i| i.set_reminder(Some(now + Duration::minutes(1))));
        p.edit_item(c, |i| {
            i.set_reminder(Some(now - Duration::hours(1)));
            i.status = crate::model::Status::Done;
        });
        let updated = p.updated;
        assert!(any_due(&p, now));
        let due = take_due(&mut p, now);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].line(), "#1 [BUG] due");
        assert_eq!(due[0].project, "Shop");
        assert!(take_due(&mut p, now).is_empty());
        assert_eq!(p.updated, updated);
        // A new time notifies again.
        p.edit_item(a, |i| i.set_reminder(Some(now)));
        assert_eq!(take_due(&mut p, now).len(), 1);
    }
}
