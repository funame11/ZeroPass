//! The folder backups go to (ADR-0017 §3, `docs/spec/backup.md` §4).
//!
//! The vault daemon seals a backup and cannot reach any folder; this program
//! writes it. Which folder, and which files in it are ours, is kept in a
//! small file of settings. That file is outside the vault's directory on
//! purpose: the daemon can write there, and must not choose where this
//! program, which is not in a sandbox, puts files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The file extension of a backup.
pub(crate) const EXTENSION: &str = "zpbackup";
/// How many backups are kept in the folder.
const KEEP: usize = 3;
/// How often a backup is made by itself, at most.
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// How old the last good backup may be before the user is told.
const OVERDUE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// What is remembered about the backups of one vault.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Record {
    /// Where backups go, if the user chose a folder.
    pub(crate) folder: Option<PathBuf>,
    /// The vault the files below are of.
    vault_id: String,
    /// The names of the backups written to the folder, the newest last. Only
    /// these are ever removed.
    files: Vec<String>,
    /// When the last one was written, in milliseconds since 1970.
    written_ms: u64,
    /// When the last one was last known to hold everything.
    current_ms: u64,
    /// What it holds (`RecoveryStatusReply::backup_state`).
    state: String,
}

/// A backup to be written.
pub(crate) struct NewBackup<'a> {
    pub(crate) vault_id: &'a str,
    pub(crate) file: &'a [u8],
    pub(crate) state: &'a str,
}

/// Whether `name` is the name of a file in the folder itself, and of a backup.
fn plain(name: &str) -> bool {
    let path = Path::new(name);
    path.file_name().is_some_and(|file| file == name)
        && path
            .extension()
            .is_some_and(|extension| extension == EXTENSION)
}

impl Record {
    /// When the last backup was written; `None` if there is none.
    pub(crate) fn last_ms(&self) -> Option<u64> {
        (self.written_ms != 0).then_some(self.written_ms)
    }

    /// Whether the folder is there: a USB drive may be unplugged.
    pub(crate) fn folder_there(&self) -> bool {
        self.folder.as_ref().is_some_and(|folder| folder.is_dir())
    }

    /// Whether the last backup is of `vault_id`, holds what `state` names and
    /// is still in the folder.
    pub(crate) fn up_to_date(&self, vault_id: &str, state: &str) -> bool {
        self.vault_id == vault_id
            && self.state == state
            && !state.is_empty()
            && match (&self.folder, self.files.last()) {
                (Some(folder), Some(file)) => folder.join(file).is_file(),
                _ => false,
            }
    }

    /// Whether a day has passed since backups were last looked after (or the
    /// clock was set back).
    pub(crate) fn due(&self, now_ms: u64) -> bool {
        now_ms < self.current_ms
            || now_ms - self.current_ms >= u64::try_from(EVERY.as_millis()).unwrap_or(u64::MAX)
    }

    /// Whether the last good backup is so old that the user should know.
    pub(crate) fn overdue(&self, now_ms: u64) -> bool {
        let limit = u64::try_from(OVERDUE.as_millis()).unwrap_or(u64::MAX);
        self.folder.is_some() && now_ms.saturating_sub(self.current_ms) >= limit
    }

    /// The last backup was found to hold everything still.
    pub(crate) fn confirm(&mut self, now_ms: u64) {
        self.current_ms = now_ms;
    }

    /// Sends backups to `folder` from now on. What was written elsewhere stays
    /// there and is no longer looked after.
    pub(crate) fn choose(&mut self, folder: Option<PathBuf>) {
        if self.folder != folder {
            *self = Self {
                folder,
                ..Self::default()
            };
        }
    }

    /// Writes a backup to the folder and removes the oldest of ours beyond the
    /// last [`KEEP`]. Gives the new file's path.
    pub(crate) fn write(&mut self, backup: &NewBackup<'_>, now_ms: u64) -> io::Result<PathBuf> {
        let folder = self
            .folder
            .clone()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no folder was chosen"))?;
        // Backups of a vault that was here before are not ours to remove.
        if self.vault_id != backup.vault_id {
            self.files.clear();
            self.vault_id = backup.vault_id.to_owned();
        }
        let path = free_name(&folder, now_ms)?;
        zp_client::backup::write_file(&path, backup.file)?;
        if let Some(name) = path.file_name() {
            self.files.push(name.to_string_lossy().into_owned());
        }
        self.written_ms = now_ms;
        self.current_ms = now_ms;
        self.state = backup.state.to_owned();
        while self.files.len() > KEEP {
            let oldest = self.files.remove(0);
            if plain(&oldest) {
                // Gone already, or in use: either way it is not kept account of.
                let _ = fs::remove_file(folder.join(oldest));
            }
        }
        Ok(path)
    }
}

/// A name of a new file in `folder`, by the time: no file is ever replaced,
/// also none that another device wrote to the same folder.
fn free_name(folder: &Path, now_ms: u64) -> io::Result<PathBuf> {
    // `2026-12-26 15:30 UTC` as `2026-12-26-1530`.
    let time: String = zp_client::utc(now_ms)
        .trim_end_matches(" UTC")
        .replace(' ', "-")
        .replace(':', "");
    for attempt in 1..100 {
        let name = match attempt {
            1 => format!("zeropass-{time}.{EXTENSION}"),
            _ => format!("zeropass-{time}-{attempt}.{EXTENSION}"),
        };
        let path = folder.join(name);
        if !path.exists() {
            return Ok(path);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "the folder has too many backups of this minute",
    ))
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The settings file for the backups of `vault`: beside the vault's directory,
/// not in it.
fn settings_path(vault: &Path) -> Option<PathBuf> {
    let vault = std::path::absolute(vault).ok()?;
    let mut name = vault.file_stem()?.to_owned();
    name.push(".backups.json");
    Some(vault.parent()?.parent()?.join(name))
}

/// The backups of the vault this application shows. The lock is held while a
/// backup is made: the one that is due and the one the user asks for do not
/// cross.
pub(crate) struct Backups {
    path: Option<PathBuf>,
    record: Mutex<Record>,
}

impl Backups {
    /// Reads what is remembered. A file that cannot be read counts as none:
    /// the user chooses the folder again.
    pub(crate) fn of(vault: &Path) -> Self {
        let path = settings_path(vault);
        let record = path
            .as_ref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        Self {
            path,
            record: Mutex::new(record),
        }
    }

    pub(crate) fn record(&self) -> MutexGuard<'_, Record> {
        self.record
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Remembers `record` for the next start.
    pub(crate) fn save(&self, record: &Record) -> io::Result<()> {
        let path = self.path.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "there is no place to remember the folder: the vault is not in a directory of its own",
            )
        })?;
        let data = serde_json::to_vec_pretty(record).map_err(io::Error::other)?;
        zp_client::backup::write_file(path, &data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60 * 1000;
    const START: u64 = 1_800_000_000_000;

    fn backup<'a>(vault_id: &'a str, state: &'a str) -> NewBackup<'a> {
        NewBackup {
            vault_id,
            file: b"sealed",
            state,
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_last_three_of_ours_are_kept_and_nothing_else_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("zeropass-2020-01-01-0000.zpbackup"), "old").unwrap();
        let mut record = Record::default();
        assert!(record.write(&backup("v", "a"), START).is_err());
        record.choose(Some(dir.path().to_path_buf()));
        for day in 0..5 {
            record
                .write(&backup("v", &format!("state {day}")), START + day * DAY)
                .unwrap();
        }
        let found = names(dir.path());
        assert_eq!(found.len(), 4, "{found:?}");
        assert_eq!(found[0], "zeropass-2020-01-01-0000.zpbackup");
        assert_eq!(record.last_ms(), Some(START + 4 * DAY));
        // Two in one minute do not replace each other.
        let first = record.write(&backup("v", "x"), START + 9 * DAY).unwrap();
        let second = record.write(&backup("v", "y"), START + 9 * DAY).unwrap();
        assert_ne!(first, second);
        assert!(first.is_file() && second.is_file());
    }

    #[test]
    fn the_backups_of_an_earlier_vault_stay() {
        let dir = tempfile::tempdir().unwrap();
        let mut record = Record::default();
        record.choose(Some(dir.path().to_path_buf()));
        for day in 0..3 {
            record
                .write(&backup("old", "s"), START + day * DAY)
                .unwrap();
        }
        for day in 3..8 {
            record
                .write(&backup("new", "s"), START + day * DAY)
                .unwrap();
        }
        assert_eq!(names(dir.path()).len(), 3 + KEEP);
    }

    #[test]
    fn a_record_that_was_tampered_with_removes_nothing_outside() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("backups");
        fs::create_dir(&folder).unwrap();
        let outside = dir.path().join("mine.zpbackup");
        fs::write(&outside, "mine").unwrap();
        fs::write(folder.join("letter.txt"), "mine").unwrap();
        let mut record = Record {
            folder: Some(folder.clone()),
            vault_id: "v".into(),
            files: vec![
                "../mine.zpbackup".into(),
                outside.display().to_string(),
                "letter.txt".into(),
            ],
            ..Record::default()
        };
        for day in 0..4 {
            record.write(&backup("v", "s"), START + day * DAY).unwrap();
        }
        assert!(outside.is_file());
        assert!(folder.join("letter.txt").is_file());
    }

    #[test]
    fn a_backup_is_due_once_a_day_and_overdue_after_a_month() {
        let dir = tempfile::tempdir().unwrap();
        let mut record = Record::default();
        assert!(!record.overdue(START), "no folder, nothing to be late");
        record.choose(Some(dir.path().to_path_buf()));
        assert!(record.due(START) && record.overdue(START));
        let path = record.write(&backup("v", "s"), START).unwrap();
        assert!(record.up_to_date("v", "s"));
        assert!(!record.up_to_date("v", "t") && !record.up_to_date("w", "s"));
        assert!(!record.due(START + DAY - 1) && record.due(START + DAY));
        assert!(record.due(START - 1), "the clock was set back");
        // Nothing changed for weeks: the backup is as good as new.
        record.confirm(START + 29 * DAY);
        assert!(!record.overdue(START + 31 * DAY));
        assert!(record.overdue(START + 59 * DAY));
        assert_eq!(record.last_ms(), Some(START));
        // Deleted by hand: not up to date any more.
        fs::remove_file(path).unwrap();
        assert!(!record.up_to_date("v", "s"));
        // Choosing the same folder forgets nothing, another one all.
        record.choose(Some(dir.path().to_path_buf()));
        assert!(record.last_ms().is_some());
        record.choose(None);
        assert_eq!(record, Record::default());
    }

    #[test]
    fn settings_are_kept_outside_the_vaults_directory() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("Vault").join("vault.zpvault");
        fs::create_dir(vault.parent().unwrap()).unwrap();
        let backups = Backups::of(&vault);
        let mut record = backups.record();
        record.choose(Some(dir.path().to_path_buf()));
        backups.save(&record).unwrap();
        assert!(dir.path().join("vault.backups.json").is_file());
        assert_eq!(*Backups::of(&vault).record(), *record);
        assert_eq!(names(vault.parent().unwrap()), Vec::<String>::new());
        fs::write(dir.path().join("vault.backups.json"), "not json").unwrap();
        assert_eq!(*Backups::of(&vault).record(), Record::default());
    }
}
