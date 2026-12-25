//! Backup files (`docs/spec/backup.md` §3–§6).
//!
//! A backup holds everything a new device needs besides the recovery key: the
//! recovery kit, the device registry, the key updates and every version of every
//! item, all as they are in the vault file, encrypted and signed. It is sealed to
//! the recovery kit's public key. Making one takes no secret, so it works while
//! the vault is locked.

use prost::Message;
use sha2::{Digest, Sha256};
use zp_crypto::{
    CryptoError, DeviceId, Domain, DomainId, HardwareKeyStore, Passkey, Password, RecoveryKey,
    Totp, VaultId, seal_backup,
};
use zp_sync::{
    KeyRecords, OpLog, Registry, decode_key_records, decode_ops, decode_registry,
    encode_key_records, encode_ops, encode_registry, encode_vector,
};

use crate::clock::Clock;
use crate::recovery::RecoveredKeys;
use crate::{CreateOptions, LeftOut, Place, Store, Vault, VaultError};

/// The first bytes of a backup file.
pub const MAGIC: &[u8; 8] = b"ZPBACKUP";
/// The format version this build writes and reads.
pub const FORMAT_VERSION: u8 = 1;

const HEADER_LEN: usize = MAGIC.len() + 1;

/// What is sealed in a backup file. The fields 4 to 6 are messages of
/// `docs/spec/sync.md`, encoded by `zp-sync`.
#[derive(Clone, PartialEq, Message)]
struct Contents {
    #[prost(bytes = "vec", tag = "1")]
    vault_id: Vec<u8>,
    #[prost(uint64, tag = "2")]
    created_at_ms: u64,
    /// The device that made the backup.
    #[prost(bytes = "vec", tag = "3")]
    device_id: Vec<u8>,
    #[prost(bytes = "vec", tag = "4")]
    devices: Vec<u8>,
    #[prost(bytes = "vec", tag = "5")]
    keys: Vec<u8>,
    #[prost(bytes = "vec", tag = "6")]
    ops: Vec<u8>,
}

/// A backup just made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    /// The whole file.
    pub file: Vec<u8>,
    /// What the vault held, for [`Vault::backup_state`].
    pub state: [u8; 32],
    /// How many versions are not in the backup because this device has not
    /// signed them yet: it wrote them before versions were signed and has not
    /// unlocked their domain since.
    pub left_out: usize,
}

/// What a backup file says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupInfo {
    /// The vault.
    pub vault_id: VaultId,
    /// When the backup was made, by the clock of its maker.
    pub created_at_ms: u64,
    /// The device that made it.
    pub device_id: DeviceId,
    /// That device's name.
    pub device_name: String,
}

/// What a backup would bring back of one domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DomainCheck {
    /// The domain.
    pub domain: DomainId,
    /// How many items the backup brings back.
    pub items: usize,
    /// How many it holds that would not be readable, and why.
    pub left_out: LeftOut,
}

impl Store {
    fn contents(&self) -> Result<(Contents, usize), VaultError> {
        // One view of the file: other processes may be writing to it.
        let tx = self.conn.unchecked_transaction()?;
        let registry = self.registry()?;
        let vector = self.version_vector()?;
        let mut ops = Vec::new();
        for record in registry.records() {
            let held = vector.get(&record.device_id);
            let mut after = 0;
            while after < held {
                let batch = self.ops_after(record.device_id, after, usize::MAX)?;
                let Some(last) = batch.last() else { break };
                after = last.body.seq;
                ops.extend(batch);
            }
        }
        let stored: i64 = tx.query_row(
            "SELECT (SELECT count(*) FROM items) + (SELECT count(*) FROM item_history)",
            [],
            |row| row.get(0),
        )?;
        let left_out = usize::try_from(stored)
            .unwrap_or(usize::MAX)
            .saturating_sub(ops.len());
        let contents = Contents {
            vault_id: self.vault_id().as_bytes().to_vec(),
            created_at_ms: self.now_ms(),
            device_id: self.device_id().as_bytes().to_vec(),
            devices: encode_registry(registry.records(), registry.revocations()),
            keys: encode_key_records(&self.key_records()?),
            ops: encode_ops(&ops),
        };
        tx.commit()?;
        Ok((contents, left_out))
    }

    /// Names what a backup would hold now. Cheap: reads no items.
    fn backup_state(&self) -> Result<[u8; 32], VaultError> {
        let registry = self.registry()?;
        let mut hash = Sha256::new();
        for part in [
            encode_vector(&self.version_vector()?),
            encode_registry(registry.records(), registry.revocations()),
            encode_key_records(&self.key_records()?),
        ] {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(&part);
        }
        Ok(hash.finalize().into())
    }
}

impl Vault {
    /// Makes a backup, sealed to the recovery kit. Needs no unlocked domain.
    ///
    /// Fails with [`VaultError::NoRecoveryKit`] without a kit, and with
    /// [`VaultError::RecoveryKitRevoked`] if its maker has been revoked.
    pub fn make_backup(&self) -> Result<Backup, VaultError> {
        let kit = self
            .store
            .recovery_kit()?
            .ok_or(VaultError::NoRecoveryKit)?;
        let registry = self.store.registry()?;
        kit.verify(&self.store.vault_id(), &registry)?;
        if !kit.is_usable(&registry) {
            return Err(VaultError::RecoveryKitRevoked);
        }
        // Taken first: a change in between then counts as not backed up yet.
        let state = self.store.backup_state()?;
        let (contents, left_out) = self.store.contents()?;
        let mut header = [0u8; HEADER_LEN];
        header[..MAGIC.len()].copy_from_slice(MAGIC);
        header[MAGIC.len()] = FORMAT_VERSION;
        let sealed = seal_backup(&kit.kit_pk, &header, &contents.encode_to_vec())?;
        let mut file = Vec::with_capacity(HEADER_LEN + sealed.len());
        file.extend_from_slice(&header);
        file.extend_from_slice(&sealed);
        Ok(Backup {
            file,
            state,
            left_out,
        })
    }

    /// Names what a backup made now would hold. If it equals
    /// [`Backup::state`] of the last backup, nothing has changed since.
    pub fn backup_state(&self) -> Result<[u8; 32], VaultError> {
        self.store.backup_state()
    }
}

/// A backup file opened with its recovery key.
#[derive(Debug)]
pub struct OpenBackup {
    info: BackupInfo,
    registry: Registry,
    records: KeyRecords,
    ops: Vec<u8>,
}

impl OpenBackup {
    /// Opens a backup file. Everything in it is checked against the device
    /// registry it brings along.
    ///
    /// Whoever could write the file may also have made it: a backup shows what
    /// it holds, not who made it. A device that was once a member of the vault
    /// could put false items in one (`docs/spec/backup.md` §8).
    pub fn open(file: &[u8], recovery_key: &RecoveryKey) -> Result<Self, VaultError> {
        let (header, sealed) = file
            .split_at_checked(HEADER_LEN)
            .ok_or(VaultError::NotABackup)?;
        let (magic, version) = header.split_at(MAGIC.len());
        if magic != MAGIC {
            return Err(VaultError::NotABackup);
        }
        if version != [FORMAT_VERSION] {
            return Err(VaultError::UnsupportedBackup(version[0]));
        }
        let key = recovery_key.backup_key()?;
        let contents = key.open(header, sealed).map_err(|error| match error {
            CryptoError::Decrypt
            | CryptoError::MalformedEnvelope
            | CryptoError::UnsupportedEnvelopeVersion(_) => VaultError::BackupNotOpened,
            other => VaultError::Crypto(other),
        })?;
        let contents = Contents::decode(contents.as_slice())
            .map_err(|_| VaultError::Corrupt("malformed backup"))?;
        let vault_id = VaultId::from_slice(&contents.vault_id)
            .ok_or(VaultError::Corrupt("malformed backup"))?;
        let device_id = DeviceId::from_slice(&contents.device_id)
            .ok_or(VaultError::Corrupt("malformed backup"))?;

        let (devices, revocations) = decode_registry(&contents.devices)?;
        let registry = Registry::from_trusted(vault_id, devices, revocations)?;
        let records = decode_key_records(&contents.keys)?;
        let kit = records.kit.as_ref().ok_or(VaultError::NoRecoveryKit)?;
        kit.verify(&vault_id, &registry)?;
        if kit.kit_pk != *key.public_bytes() {
            return Err(VaultError::Corrupt(
                "the backup holds the recovery kit of another key",
            ));
        }
        Ok(Self {
            info: BackupInfo {
                vault_id,
                created_at_ms: contents.created_at_ms,
                device_id,
                device_name: registry
                    .get(&device_id)
                    .map(|record| record.name.clone())
                    .ok_or(VaultError::Corrupt("malformed backup"))?,
            },
            registry,
            records,
            ops: contents.ops,
        })
    }

    /// Which vault it is of, and when and where it was made.
    pub fn info(&self) -> &BackupInfo {
        &self.info
    }

    /// Puts the content into a new vault file, which has no key slots yet.
    fn into_store(self, place: Place<'_>, clock: Clock) -> Result<Store, VaultError> {
        let mut store = Store::create_in(
            place,
            clock,
            Some((self.info.vault_id, self.info.device_id)),
        )?;
        store.write_registry(&self.registry)?;
        store.merge_key_records(self.records)?;
        store.apply(decode_ops(&self.ops)?)?;
        Ok(store)
    }

    /// Restores the backup into memory, opens every item, and tells how many of
    /// each domain it brings back. Nothing is kept.
    pub fn check(self, recovery_key: &RecoveryKey) -> Result<Vec<DomainCheck>, VaultError> {
        let mut store = self.into_store(Place::Memory, Clock::system())?;
        let keys = RecoveredKeys::open(&store, recovery_key)?.unlock(&mut store)?;
        let mut vault = Vault {
            store,
            keys,
            auto_lock: crate::AutoLock::default(),
        };
        let mut checks = Vec::new();
        for domain in DomainId::ALL {
            checks.extend(match domain {
                DomainId::Password => vault.check_domain::<Password>()?,
                DomainId::Totp => vault.check_domain::<Totp>()?,
                DomainId::Passkey => vault.check_domain::<Passkey>()?,
            });
        }
        Ok(checks)
    }

    /// Starts the vault anew on this device, in `place`: a new master password,
    /// a new device identity, every earlier device revoked, new vault keys (see
    /// [`Vault::recover`]). On failure, nothing is left behind.
    pub fn restore(
        self,
        place: Place<'_>,
        recovery_key: &RecoveryKey,
        new_master_password: &str,
        hardware: Option<&dyn HardwareKeyStore>,
        options: CreateOptions,
    ) -> Result<Vault, VaultError> {
        if let Place::File(path) = place
            && path.exists()
        {
            return Err(VaultError::AlreadyExists);
        }
        let result = Vault::recover_with(
            |clock| self.into_store(place, clock),
            recovery_key,
            new_master_password,
            hardware,
            options,
        );
        if result.is_err()
            && let Place::File(path) = place
        {
            let _ = std::fs::remove_file(path);
        }
        result
    }
}

impl Vault {
    /// How many items of domain `D` open, or `None` if there is nothing of it.
    fn check_domain<D: Domain>(&mut self) -> Result<Option<DomainCheck>, VaultError> {
        if !self.keys.is_unlocked(D::ID) {
            let items: i64 = self.store.conn.query_row(
                "SELECT count(*) FROM items WHERE domain = ?1 AND deleted = 0",
                [D::ID.as_u8()],
                |row| row.get(0),
            )?;
            // No key at all, but items: the kit does not cover the domain.
            return Ok((items > 0).then(|| DomainCheck {
                domain: D::ID,
                items: 0,
                left_out: LeftOut {
                    no_key: usize::try_from(items).unwrap_or(usize::MAX),
                    unknown_kind: 0,
                },
            }));
        }
        let ring = self.keys.get::<D>(self.store.now_ms())?;
        let (items, left_out) = self.store.list_readable_items(ring)?;
        // The audit log of the agent broker is no item of the user's.
        let items = items
            .iter()
            .filter(|(_, content)| !content.is_record())
            .count();
        Ok(Some(DomainCheck {
            domain: D::ID,
            items,
            left_out,
        }))
    }
}
