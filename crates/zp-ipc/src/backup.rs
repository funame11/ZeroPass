//! Moving backup files between a client and the vault daemon in parts
//! (`docs/spec/ipc.md` §16). For every client alike: `call` makes one request.

use crate::IpcError;
use crate::proto::{self, BACKUP_CHUNK, request, response};

/// A backup as the daemon made it, ready to be written to a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedBackup {
    /// The whole file.
    pub file: Vec<u8>,
    /// What the vault held, to compare with
    /// [`proto::RecoveryStatusReply::backup_state`] later.
    pub state: Vec<u8>,
    /// How many versions of items are not in it
    /// ([`proto::BackupMade::left_out`]).
    pub left_out: u32,
}

fn unexpected<E: From<IpcError>>() -> E {
    IpcError::Protocol("unexpected answer about a backup").into()
}

/// Has the daemon make a backup and fetches it.
pub fn fetch_backup<E: From<IpcError>>(
    mut call: impl FnMut(request::Body) -> Result<response::Body, E>,
) -> Result<FetchedBackup, E> {
    let made = match call(request::Body::MakeBackup(proto::MakeBackup {}))? {
        response::Body::BackupMade(made) => made,
        _ => return Err(unexpected()),
    };
    let mut file = Vec::new();
    while (file.len() as u64) < made.length {
        let read = request::Body::ReadBackup(proto::ReadBackup {
            backup_id: made.backup_id.clone(),
            offset: file.len() as u64,
        });
        match call(read)? {
            response::Body::BackupData(part) if !part.data.is_empty() => {
                file.extend_from_slice(&part.data);
            }
            _ => return Err(unexpected()),
        }
    }
    if file.len() as u64 != made.length {
        return Err(unexpected());
    }
    Ok(FetchedBackup {
        file,
        state: made.state,
        left_out: made.left_out,
    })
}

/// Hands a backup file to the daemon, for `OpenBackup` and `RestoreBackup`.
pub fn send_backup<E: From<IpcError>>(
    file: &[u8],
    mut call: impl FnMut(request::Body) -> Result<response::Body, E>,
) -> Result<(), E> {
    let mut offset = 0;
    loop {
        let part = &file[offset..file.len().min(offset + BACKUP_CHUNK)];
        call(request::Body::PutBackup(proto::PutBackup {
            offset: offset as u64,
            data: part.to_vec(),
        }))?;
        offset += part.len();
        if offset == file.len() {
            return Ok(());
        }
    }
}
