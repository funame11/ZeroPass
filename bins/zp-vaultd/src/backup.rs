//! Backup files on their way out of and into the vault (`docs/spec/ipc.md`
//! §16, `docs/spec/backup.md`).
//!
//! A backup may be longer than a message, so it moves in parts. Nothing here
//! is a secret: a backup is sealed to the recovery key, whichever way it goes.

use std::time::{Duration, Instant};

use zp_crypto::RecoveryKey;
use zp_ipc::proto::{self, BACKUP_CHUNK, ErrorCode, MAX_BACKUP, response};
use zp_vault::Vault;
use zp_vault::backup::OpenBackup;

use crate::convert::{self, bad_request, vault_error};
use crate::service::Reply;

/// How long a backup file is kept that no client asks about any more.
pub(crate) const KEEP_BACKUP: Duration = Duration::from_secs(10 * 60);

/// A backup just made, until a client has fetched it.
struct Outgoing {
    id: [u8; 16],
    file: Vec<u8>,
    used: Instant,
}

/// A backup file a client hands in.
struct Incoming {
    file: Vec<u8>,
    used: Instant,
}

/// At most one backup file each way.
#[derive(Default)]
pub(crate) struct Backups {
    outgoing: Option<Outgoing>,
    incoming: Option<Incoming>,
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The recovery key as a person typed it.
pub(crate) fn recovery_key(code: &str) -> Result<RecoveryKey, proto::Error> {
    RecoveryKey::from_code(code).map_err(|error| vault_error(error.into()))
}

pub(crate) fn nothing_handed_in() -> proto::Error {
    bad_request("no backup file was handed in, or it was too long ago")
}

fn too_long() -> proto::Error {
    proto::Error::new(
        ErrorCode::InvalidInput,
        format!(
            "a backup file can have at most {} MiB",
            MAX_BACKUP / (1024 * 1024)
        ),
    )
}

/// How the vault could be recovered.
pub(crate) fn recovery_status(vault: &Vault) -> Reply {
    let status = vault.recovery_status().map_err(vault_error)?;
    let backup_state = if status.can_back_up() {
        vault.backup_state().map_err(vault_error)?.to_vec()
    } else {
        Vec::new()
    };
    Ok(response::Body::RecoveryStatus(proto::RecoveryStatusReply {
        kit: status.kit.map(|kit| proto::RecoveryKitInfo {
            kit_id: kit.kit_id.to_vec(),
            created_at_ms: kit.created_at_ms,
            device_id: kit.device_id.as_bytes().to_vec(),
            device_name: kit.device_name,
            usable: kit.usable,
        }),
        earlier_kit: status.earlier_kit,
        not_covered: status
            .not_covered
            .into_iter()
            .map(|domain| convert::domain_to_proto(domain) as i32)
            .collect(),
        backup_state,
    }))
}

impl Backups {
    /// Drops what no client asked about for a while.
    pub(crate) fn tick(&mut self) {
        let stale = |used: Instant| used.elapsed() >= KEEP_BACKUP;
        if self.outgoing.as_ref().is_some_and(|out| stale(out.used)) {
            self.outgoing = None;
        }
        if self.incoming.as_ref().is_some_and(|file| stale(file.used)) {
            self.incoming = None;
        }
    }

    /// Makes a backup and keeps it for [`Self::read`]. An earlier one that was
    /// not fetched yet is dropped.
    pub(crate) fn make(&mut self, vault: &Vault) -> Reply {
        self.outgoing = None;
        let backup = vault.make_backup().map_err(vault_error)?;
        let length = backup.file.len() as u64;
        // One that could not be restored must not look like a backup.
        if length > MAX_BACKUP {
            return Err(too_long());
        }
        let mut id = [0; 16];
        zp_crypto::rng::fill(&mut id).map_err(|error| vault_error(error.into()))?;
        self.outgoing = Some(Outgoing {
            id,
            file: backup.file,
            used: Instant::now(),
        });
        Ok(response::Body::BackupMade(proto::BackupMade {
            backup_id: id.to_vec(),
            length,
            state: backup.state.to_vec(),
            left_out: count(backup.left_out),
        }))
    }

    /// Part of the backup just made. With its end, the backup is dropped.
    pub(crate) fn read(&mut self, request: &proto::ReadBackup) -> Reply {
        let gone = || bad_request("that backup is not kept any more; make a new one");
        let outgoing = self
            .outgoing
            .as_mut()
            .filter(|out| out.id.as_slice() == request.backup_id)
            .ok_or_else(gone)?;
        let rest = usize::try_from(request.offset)
            .ok()
            .and_then(|offset| outgoing.file.get(offset..))
            .ok_or_else(|| bad_request("the backup is not that long"))?;
        let data = rest[..rest.len().min(BACKUP_CHUNK)].to_vec();
        let end = data.len() == rest.len();
        outgoing.used = Instant::now();
        if end {
            self.outgoing = None;
        }
        Ok(response::Body::BackupData(proto::BackupData { data }))
    }

    /// Takes in part of a backup file.
    pub(crate) fn put(&mut self, request: proto::PutBackup) -> Reply {
        if request.data.len() > BACKUP_CHUNK {
            return Err(bad_request("that part of the backup is too long"));
        }
        if request.offset == 0 {
            self.incoming = Some(Incoming {
                file: Vec::new(),
                used: Instant::now(),
            });
        }
        let incoming = self.incoming.as_mut().ok_or_else(nothing_handed_in)?;
        let held = incoming.file.len() as u64;
        if request.offset != held {
            return Err(bad_request("the parts of the backup are out of order"));
        }
        if held + request.data.len() as u64 > MAX_BACKUP {
            self.incoming = None;
            return Err(too_long());
        }
        incoming.file.extend_from_slice(&request.data);
        incoming.used = Instant::now();
        Ok(response::Body::Done(proto::Done {}))
    }

    /// Opens the backup handed in. The file is kept, for another try.
    pub(crate) fn open(&mut self, key: &RecoveryKey) -> Result<OpenBackup, proto::Error> {
        let incoming = self.incoming.as_mut().ok_or_else(nothing_handed_in)?;
        incoming.used = Instant::now();
        OpenBackup::open(&incoming.file, key).map_err(vault_error)
    }

    /// Tells what the backup handed in would bring back.
    pub(crate) fn look_into(&mut self, request: &proto::OpenBackup) -> Reply {
        let key = recovery_key(&request.recovery_key)?;
        let opened = self.open(&key)?;
        let info = opened.info().clone();
        let domains = opened.check(&key).map_err(vault_error)?;
        Ok(response::Body::BackupContents(proto::BackupContents {
            vault_id: info.vault_id.as_bytes().to_vec(),
            created_at_ms: info.created_at_ms,
            device_id: info.device_id.as_bytes().to_vec(),
            device_name: info.device_name,
            domains: domains
                .into_iter()
                .map(|check| proto::BackupDomain {
                    domain: convert::domain_to_proto(check.domain) as i32,
                    items: count(check.items),
                    unreadable: count(check.left_out.no_key),
                    newer: count(check.left_out.unknown_kind),
                })
                .collect(),
        }))
    }

    pub(crate) fn forget_incoming(&mut self) {
        self.incoming = None;
    }
}
