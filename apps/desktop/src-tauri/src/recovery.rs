//! Recovery and backups (ADR-0017, `docs/spec/ipc.md` §16): the recovery kit,
//! backup files, starting anew from one, and a forgotten master password.
//!
//! Backup files are chosen with the system's dialogs and read and written
//! here. They are sealed: neither this process nor the page can look into one
//! without the recovery key, which passes through as the user types it.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Manager};
use zeroize::Zeroizing;
use zp_client::vaultd::Start;
use zp_ipc::backup::{fetch_backup, send_backup};
use zp_ipc::proto::{self, request, response};

use crate::AppState;
use crate::backups::{EXTENSION, NewBackup, now_ms};
use crate::commands::{Status, blocking, hex, status_of};
use crate::error::{CommandError, CommandResult, domain_name};
use crate::transfer::{ask, file_name};

/// How long after the start the first backup may be made, so that opening
/// ZeroPass is not slowed down.
const FIRST_LOOK: Duration = Duration::from_secs(20);
/// How often it is looked whether a backup is due.
const LOOK_EVERY: Duration = Duration::from_secs(10 * 60);

/// The backup file the user chose to look into or restore.
#[derive(Default)]
pub(crate) struct ChosenBackup(Mutex<Option<Vec<u8>>>);

impl ChosenBackup {
    fn slot(&self) -> MutexGuard<'_, Option<Vec<u8>>> {
        self.0.lock().unwrap_or_else(|poison| poison.into_inner())
    }
}

fn unexpected() -> CommandError {
    CommandError::client("the vault daemon gave an unexpected answer")
}

/// The recovery kit of the vault.
#[derive(Serialize)]
pub(crate) struct Kit {
    created_ms: u64,
    device_name: String,
    this_device: bool,
    /// Whether it still opens backups: not if its maker was revoked.
    usable: bool,
}

/// Where backups go and how the last one stands.
#[derive(Serialize)]
pub(crate) struct BackupStatus {
    folder: Option<String>,
    /// Whether the folder can be reached now.
    there: bool,
    last_ms: Option<u64>,
    /// Whether the last one holds everything the vault holds now.
    up_to_date: bool,
    /// Whether the last good one is more than 30 days old.
    overdue: bool,
}

/// Whether the vault could be recovered, in one place (ADR-0017 §5).
#[derive(Serialize)]
pub(crate) struct Recovery {
    kit: Option<Kit>,
    earlier_kit: bool,
    not_covered: Vec<&'static str>,
    backup: BackupStatus,
}

/// What the daemon says about the recovery kit, and the identifiers of the
/// vault and of this device.
struct Asked {
    status: proto::RecoveryStatusReply,
    vault_id: String,
    device_id: Vec<u8>,
}

fn ask_daemon(state: &AppState, start: Start) -> CommandResult<Asked> {
    let vault = match state
        .daemon
        .call_with(start, request::Body::Status(proto::Status {}))?
    {
        response::Body::Status(status) if status.vault_exists => status,
        response::Body::Status(_) => return Err(CommandError::client("there is no vault yet")),
        _ => return Err(unexpected()),
    };
    let asked = request::Body::RecoveryStatus(proto::RecoveryStatus {});
    match state.daemon.call_with(start, asked)? {
        response::Body::RecoveryStatus(status) => Ok(Asked {
            status,
            vault_id: hex(&vault.vault_id),
            device_id: vault.device_id,
        }),
        _ => Err(unexpected()),
    }
}

fn status(state: &AppState) -> CommandResult<Recovery> {
    let asked = ask_daemon(state, Start::IfVaultExists)?;
    let record = state.backups.record();
    let backup = BackupStatus {
        folder: record
            .folder
            .as_ref()
            .map(|folder| folder.display().to_string()),
        there: record.folder_there(),
        last_ms: record.last_ms(),
        up_to_date: record.up_to_date(&asked.vault_id, &hex(&asked.status.backup_state)),
        overdue: record.overdue(now_ms()),
    };
    Ok(Recovery {
        kit: asked.status.kit.map(|kit| Kit {
            created_ms: kit.created_at_ms,
            this_device: kit.device_id == asked.device_id,
            device_name: kit.device_name,
            usable: kit.usable,
        }),
        earlier_kit: asked.status.earlier_kit,
        not_covered: asked
            .status
            .not_covered
            .iter()
            .filter_map(|&domain| domain_name(proto::Domain::try_from(domain).ok()?))
            .collect(),
        backup,
    })
}

/// Whether and how the vault could be recovered.
#[tauri::command]
pub(crate) async fn recovery_status(app: AppHandle) -> CommandResult<Recovery> {
    blocking(app, status).await
}

/// Lets the user choose the folder backups go to; `None` if they closed the
/// dialog.
#[tauri::command]
pub(crate) async fn backup_choose_folder(app: AppHandle) -> CommandResult<Option<Recovery>> {
    let handle = app.clone();
    blocking(app, move |state| {
        let Some(folder) = choose_folder(&handle)? else {
            return Ok(None);
        };
        keep_folder(state, Some(folder))?;
        status(state).map(Some)
    })
    .await
}

/// Makes no more backups. Those already made stay where they are.
#[tauri::command]
pub(crate) async fn backup_stop(app: AppHandle) -> CommandResult<Recovery> {
    blocking(app, |state| {
        keep_folder(state, None)?;
        status(state)
    })
    .await
}

fn keep_folder(state: &AppState, folder: Option<PathBuf>) -> CommandResult<()> {
    let mut record = state.backups.record();
    let mut changed = record.clone();
    changed.choose(folder);
    state.backups.save(&changed).map_err(|error| {
        CommandError::client(format!("the folder could not be remembered: {error}"))
    })?;
    *record = changed;
    Ok(())
}

/// A backup just written.
#[derive(Serialize)]
pub(crate) struct Written {
    path: String,
    /// Changes that are not in it: every domain has to be unlocked once.
    left_out: u32,
    recovery: Recovery,
}

/// Makes a backup now, in the chosen folder. The vault may be locked.
#[tauri::command]
pub(crate) async fn backup_now(app: AppHandle) -> CommandResult<Written> {
    blocking(app, |state| {
        let (path, left_out) = back_up(state, Start::IfVaultExists)?;
        Ok(Written {
            path: path.display().to_string(),
            left_out,
            recovery: status(state)?,
        })
    })
    .await
}

fn back_up(state: &AppState, start: Start) -> CommandResult<(PathBuf, u32)> {
    let asked = ask_daemon(state, start)?;
    let mut record = state.backups.record();
    if record.folder.is_none() {
        return Err(CommandError::client(
            "choose a folder for the backups first",
        ));
    }
    if !record.folder_there() {
        return Err(CommandError::client(
            "the backup folder cannot be reached: is the drive plugged in?",
        ));
    }
    let backup = fetch_backup(|body| state.daemon.call_with(start, body))?;
    let path = record
        .write(
            &NewBackup {
                vault_id: &asked.vault_id,
                file: &backup.file,
                state: &hex(&backup.state),
            },
            now_ms(),
        )
        .map_err(|error| CommandError::client(format!("cannot write the backup: {error}")))?;
    state.backups.save(&record).map_err(|error| {
        CommandError::client(format!(
            "the backup was written to {}, but not noted: {error}",
            path.display()
        ))
    })?;
    Ok((path, backup.left_out))
}

/// Makes a backup if one is due and something changed since the last. A
/// folder that is not there is no failure: its drive may be unplugged, and the
/// page tells how old the last backup is.
fn back_up_if_due(state: &AppState) -> CommandResult<()> {
    {
        let record = state.backups.record();
        if !record.folder_there() || !record.due(now_ms()) {
            return Ok(());
        }
    }
    // Not worth starting the daemon for.
    let asked = ask_daemon(state, Start::Never)?;
    let now = hex(&asked.status.backup_state);
    if now.is_empty() {
        // No kit, or one that is not used any more: the page says so.
        return Ok(());
    }
    {
        let mut record = state.backups.record();
        if record.up_to_date(&asked.vault_id, &now) {
            record.confirm(now_ms());
            return state
                .backups
                .save(&record)
                .map_err(|error| CommandError::client(error.to_string()));
        }
    }
    back_up(state, Start::Never).map(drop)
}

/// Starts the thread that makes the daily backup, for as long as the
/// application runs.
pub(crate) fn watch(app: AppHandle) {
    let log = |message: String| {
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            format!("zeropass: {message}\n").as_bytes(),
        );
    };
    let started = thread::Builder::new()
        .name("backups".to_owned())
        .spawn(move || {
            thread::sleep(FIRST_LOOK);
            loop {
                if let Err(error) = back_up_if_due(&app.state::<AppState>()) {
                    log(format!("no backup was made: {error}"));
                }
                thread::sleep(LOOK_EVERY);
            }
        });
    if let Err(error) = started {
        log(format!("backups are not made by themselves: {error}"));
    }
}

/// Lets the user choose a backup file and reads it. Gives its name, or `None`
/// if they closed the dialog.
#[tauri::command]
pub(crate) async fn backup_choose_file(app: AppHandle) -> CommandResult<Option<String>> {
    let handle = app.clone();
    blocking(app, move |state| {
        let Some(path) = choose_file(&handle)? else {
            return Ok(None);
        };
        let name = file_name(&path);
        let cannot_read =
            |error: std::io::Error| CommandError::client(format!("cannot read {name}: {error}"));
        if std::fs::metadata(&path).map_err(cannot_read)?.len() > proto::MAX_BACKUP {
            return Err(CommandError::client(format!(
                "{name} is too large for a backup"
            )));
        }
        let data = std::fs::read(&path).map_err(cannot_read)?;
        *state.chosen_backup.slot() = Some(data);
        Ok(Some(name))
    })
    .await
}

/// What a backup would bring back of one domain.
#[derive(Serialize)]
pub(crate) struct DomainContents {
    name: &'static str,
    items: u32,
    unreadable: u32,
    newer: u32,
}

/// What a backup file holds.
#[derive(Serialize)]
pub(crate) struct Contents {
    vault_id: String,
    created_ms: u64,
    device_name: String,
    domains: Vec<DomainContents>,
}

/// Hands the chosen file to the daemon, which opens it in a process of its
/// own. Each time anew: the daemon keeps it for a few minutes only.
fn send_chosen(state: &AppState) -> CommandResult<()> {
    let chosen = state.chosen_backup.slot();
    let data = chosen
        .as_ref()
        .ok_or_else(|| CommandError::client("choose a backup file first"))?;
    send_backup(data, |body| state.daemon.call_with(Start::Always, body))?;
    Ok(())
}

/// Opens the chosen backup with the recovery key and tells what it holds.
/// Nothing is restored.
#[tauri::command]
pub(crate) async fn backup_open(app: AppHandle, key: String) -> CommandResult<Contents> {
    let key = Zeroizing::new(key);
    blocking(app, move |state| {
        send_chosen(state)?;
        let open = request::Body::OpenBackup(proto::OpenBackup {
            recovery_key: key.as_str().to_owned(),
        });
        let response::Body::BackupContents(contents) =
            state.daemon.call_with(Start::Always, open)?
        else {
            return Err(unexpected());
        };
        Ok(Contents {
            vault_id: hex(&contents.vault_id),
            created_ms: contents.created_at_ms,
            device_name: contents.device_name,
            domains: contents
                .domains
                .iter()
                .filter_map(|entry| {
                    Some(DomainContents {
                        name: domain_name(proto::Domain::try_from(entry.domain).ok()?)?,
                        items: entry.items,
                        unreadable: entry.unreadable,
                        newer: entry.newer,
                    })
                })
                .collect(),
        })
    })
    .await
}

/// Starts the vault anew on this PC from the chosen backup. Without Windows
/// Hello the daemon refuses unless `without_hardware`, as for a new vault.
#[tauri::command]
pub(crate) async fn backup_restore(
    app: AppHandle,
    key: String,
    password: String,
    name: String,
    without_hardware: bool,
) -> CommandResult<Status> {
    let key = Zeroizing::new(key);
    let password = Zeroizing::new(password);
    blocking(app, move |state| {
        if state.daemon.vault().exists() {
            return Err(CommandError::client("a vault already exists"));
        }
        send_chosen(state)?;
        let restore = request::Body::RestoreBackup(proto::RestoreBackup {
            recovery_key: key.as_str().to_owned(),
            new_master_password: password.as_str().to_owned(),
            device_name: name,
            without_hardware,
        });
        let status = status_of(state.daemon.call_with_key_agent(Start::Always, restore)?)?;
        state.chosen_backup.slot().take();
        Ok(status)
    })
    .await
}

/// Forgets the chosen backup file.
#[tauri::command]
pub(crate) fn backup_forget(state: tauri::State<'_, AppState>) {
    state.chosen_backup.slot().take();
}

/// Sets a new master password with the recovery key. Nothing else changes.
#[tauri::command]
pub(crate) async fn reset_master_password(
    app: AppHandle,
    key: String,
    password: String,
) -> CommandResult<Status> {
    let key = Zeroizing::new(key);
    let password = Zeroizing::new(password);
    blocking(app, move |state| {
        status_of(state.daemon.call(request::Body::ResetMasterPassword(
            proto::ResetMasterPassword {
                recovery_key: key.as_str().to_owned(),
                new_master_password: password.as_str().to_owned(),
            },
        ))?)
    })
    .await
}

/// DEVELOPMENT BUILDS ONLY: the end-to-end tests cannot use the system's file
/// dialogs. With `ZEROPASS_E2E_BACKUPS` (a folder), this folder is "chosen",
/// and the last backup in it. Not compiled into release builds.
#[cfg(debug_assertions)]
fn end_to_end_folder() -> Option<PathBuf> {
    std::env::var_os("ZEROPASS_E2E_BACKUPS").map(PathBuf::from)
}

fn choose_folder(app: &AppHandle) -> CommandResult<Option<PathBuf>> {
    #[cfg(debug_assertions)]
    if let Some(folder) = end_to_end_folder() {
        return Ok(Some(folder));
    }
    ask(app, |dialog| {
        dialog
            .set_title("Choose a folder for the backups")
            .pick_folder()
    })
}

fn choose_file(app: &AppHandle) -> CommandResult<Option<PathBuf>> {
    #[cfg(debug_assertions)]
    if let Some(folder) = end_to_end_folder() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default();
        files.sort();
        return Ok(files.pop());
    }
    ask(app, |dialog| {
        dialog
            .set_title("Choose a ZeroPass backup")
            .add_filter("ZeroPass backup", &[EXTENSION])
            .add_filter("All files", &["*"])
            .pick_file()
    })
}
