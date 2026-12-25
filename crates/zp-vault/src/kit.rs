//! The recovery kit's record in the vault file (`docs/spec/backup.md` §2):
//! storing it, making one, and telling whether it still opens everything.

use rusqlite::{Connection, OptionalExtension, params};
use zp_crypto::{DeviceId, Domain, DomainId, KEY_TAG_LEN, Passkey, Password, RecoveryKey, Totp};
use zp_sync::{
    KIT_ID_LEN, KeyRecords, KitKey, RecoveryKit, decode_key_records, encode_key_records,
};

use crate::keys::KeyRing;
use crate::keyslots::SlotKind;
use crate::store::{get_meta, set_meta};
use crate::{Store, Vault, VaultError};

/// The kit found not to hold every key of a domain: its identifier. One entry
/// per domain, written when the domain is unlocked, for a process that does
/// not have its keys.
const META_KIT_GAP: [&str; 3] = ["kit_gap_password", "kit_gap_totp", "kit_gap_passkey"];

fn gap_entry(domain: DomainId) -> &'static str {
    META_KIT_GAP[usize::from(domain.as_u8()) - 1]
}

/// What is known of the newest recovery kit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitInfo {
    /// Names the kit.
    pub kit_id: [u8; KIT_ID_LEN],
    /// When it was made, by its maker's clock.
    pub created_at_ms: u64,
    /// The device that made it.
    pub device_id: DeviceId,
    /// That device's name.
    pub device_name: String,
    /// Whether backups are made for it: not once its maker has been revoked.
    pub usable: bool,
}

/// How the vault could be recovered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryStatus {
    /// The newest recovery kit.
    pub kit: Option<KitInfo>,
    /// Whether this vault file has a recovery kit of the earlier form, which
    /// opens only copies of this very file.
    pub earlier_kit: bool,
    /// The domains the kit does not hold every key of. A new kit has to be made
    /// to cover them.
    pub not_covered: Vec<DomainId>,
}

impl RecoveryStatus {
    /// Whether backups can be made now.
    pub fn can_back_up(&self) -> bool {
        self.kit.as_ref().is_some_and(|kit| kit.usable)
    }
}

/// Stores `kit` in place of any other, which is overwritten.
pub(crate) fn put_recovery_kit(conn: &Connection, kit: &RecoveryKit) -> Result<(), VaultError> {
    let record = encode_key_records(&KeyRecords {
        updates: Vec::new(),
        kit: Some(kit.clone()),
    });
    conn.execute(
        "INSERT INTO recovery_kit (id, record) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET record = excluded.record",
        params![record],
    )?;
    Ok(())
}

impl Store {
    /// The newest recovery kit held, whether or not its maker is still in good
    /// standing.
    pub fn recovery_kit(&self) -> Result<Option<RecoveryKit>, VaultError> {
        let record: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT record FROM recovery_kit WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        let Some(record) = record else {
            return Ok(None);
        };
        decode_key_records(&record)
            .ok()
            .and_then(|records| records.kit)
            .map(Some)
            .ok_or(VaultError::Corrupt("malformed recovery kit"))
    }

    /// Stores a kit just made, and removes the kit of the earlier form.
    pub(crate) fn install_recovery_kit(&mut self, kit: &RecoveryKit) -> Result<(), VaultError> {
        let tx = self.conn.transaction()?;
        put_recovery_kit(&tx, kit)?;
        tx.execute(
            "DELETE FROM key_slots WHERE kind = ?1",
            params![SlotKind::Recovery as u8],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Records whether the kit holds every key of the unlocked domain `D`. It
    /// lacks some if two devices made the domain on their own (ADR-0011 §3).
    pub(crate) fn note_kit_coverage<D: Domain>(&self, ring: &KeyRing<D>) -> Result<(), VaultError> {
        // A damaged kit must not keep the user from unlocking.
        let kit = match self.recovery_kit() {
            Ok(Some(kit)) => kit,
            Ok(None) | Err(VaultError::Corrupt(_)) => return Ok(()),
            Err(error) => return Err(error),
        };
        let tags: Vec<[u8; KEY_TAG_LEN]> = kit
            .keys
            .iter()
            .filter(|key| key.domain == D::ID)
            .map(|key| key.tag)
            .collect();
        let entry = gap_entry(D::ID);
        let noted = get_meta(&self.conn, entry)?.is_some_and(|id| id == kit.kit_id);
        let gap = !self.leads_to_all(ring, &tags)?;
        if gap && !noted {
            set_meta(&self.conn, entry, &kit.kit_id)?;
        } else if noted && !gap {
            self.conn
                .execute("DELETE FROM meta WHERE key = ?1", params![entry])?;
        }
        Ok(())
    }
}

/// The keys of one domain as a kit holds them.
pub(crate) fn kit_keys<D: Domain>(
    ring: &KeyRing<D>,
    recovery_key: &RecoveryKey,
    vault_id: &zp_crypto::VaultId,
) -> Result<Vec<KitKey>, VaultError> {
    let kek = recovery_key.kek::<D>(vault_id)?;
    ring.export()
        .into_iter()
        .map(|(epoch, key)| {
            let key = zp_crypto::VaultKey::<D>::from_transfer_bytes(&key);
            Ok(KitKey {
                domain: D::ID,
                epoch,
                tag: key.tag(vault_id)?,
                wrapped_key: key.wrap(&kek, vault_id)?,
            })
        })
        .collect()
}

impl Vault {
    /// Whether a recovery kit exists that still counts: of the vault, or of
    /// this vault file alone (the earlier form).
    pub fn has_recovery_kit(&self) -> Result<bool, VaultError> {
        let status = self.recovery_status()?;
        Ok(status.can_back_up() || status.earlier_kit)
    }

    /// How the vault could be recovered. Needs no unlocked domain; what a
    /// domain's keys tell is as of its last unlock.
    pub fn recovery_status(&self) -> Result<RecoveryStatus, VaultError> {
        let store = &self.store;
        let mut status = RecoveryStatus {
            kit: None,
            earlier_kit: store
                .slot(DomainId::Password, SlotKind::Recovery)?
                .is_some(),
            not_covered: Vec::new(),
        };
        let Some(kit) = store.recovery_kit()? else {
            return Ok(status);
        };
        for domain in DomainId::ALL {
            let in_use = self.has_domain(domain)? || self.domain_elsewhere(domain)?;
            let held = kit.keys.iter().any(|key| key.domain == domain);
            let gap = get_meta(&store.conn, gap_entry(domain))?.is_some_and(|id| id == kit.kit_id);
            if in_use && (!held || gap) {
                status.not_covered.push(domain);
            }
        }
        let registry = store.registry()?;
        status.kit = Some(KitInfo {
            kit_id: kit.kit_id,
            created_at_ms: kit.created_at_ms,
            device_id: kit.device_id,
            device_name: registry
                .get(&kit.device_id)
                .map(|record| record.name.clone())
                .unwrap_or_default(),
            usable: kit.is_usable(&registry),
        });
        Ok(status)
    }

    /// Makes a recovery kit for the vault and returns the recovery key for the
    /// user to write down. It is shown once and stored nowhere.
    ///
    /// Every domain of the vault must be unlocked, so making a kit takes the
    /// master password *and* hardware verification. Fails with
    /// [`VaultError::DomainElsewhere`] if another device has a domain this one
    /// lacks: that device has to make the kit. The new kit replaces the previous
    /// one on every device as they sync: the old recovery key stops working.
    pub fn create_recovery_kit(&mut self) -> Result<RecoveryKey, VaultError> {
        self.enforce_auto_lock();
        if let Some(domain) = self.domains_at_risk()?.first() {
            return Err(VaultError::DomainElsewhere(*domain));
        }
        // All or nothing: refused unless every domain is unlocked.
        for domain in DomainId::ALL {
            if self.has_domain(domain)? && !self.keys.is_unlocked(domain) {
                return Err(VaultError::Locked(domain));
            }
        }
        let recovery_key = RecoveryKey::generate()?;
        self.write_recovery_kit(&recovery_key, &[])?;
        Ok(recovery_key)
    }

    /// Makes and stores the kit of `recovery_key` with the keys of the unlocked
    /// domains. The other domains keep the keys that `previous`, a kit of the
    /// same recovery key, holds.
    pub(crate) fn write_recovery_kit(
        &mut self,
        recovery_key: &RecoveryKey,
        previous: &[KitKey],
    ) -> Result<(), VaultError> {
        let vault_id = self.store.vault_id();
        let mut keys = Vec::new();
        for domain in DomainId::ALL {
            if !self.keys.is_unlocked(domain) {
                keys.extend(previous.iter().filter(|key| key.domain == domain).cloned());
                continue;
            }
            keys.extend(match domain {
                DomainId::Password => self.kit_keys_of::<Password>(recovery_key)?,
                DomainId::Totp => self.kit_keys_of::<Totp>(recovery_key)?,
                DomainId::Passkey => self.kit_keys_of::<Passkey>(recovery_key)?,
            });
        }
        let signer = self
            .signer_from::<Password>()?
            .ok_or(VaultError::Locked(DomainId::Password))?;
        let registry = self.store.registry()?;
        let now_ms = self.store.now_ms();
        let held = self.store.recovery_kit()?;
        let mut kit = RecoveryKit {
            kit_id: zp_crypto::rng::array()?,
            kit_pk: *recovery_key.backup_key()?.public_bytes(),
            serial: RecoveryKit::next_serial(now_ms, held.as_ref(), &registry),
            created_at_ms: now_ms,
            device_id: self.store.device_id(),
            keys,
            signature: [0; 64],
        };
        kit.sign(&vault_id, &signer);
        // What other devices would refuse is not to be found out from them.
        kit.verify(&vault_id, &registry)?;
        self.store.install_recovery_kit(&kit)
    }

    fn kit_keys_of<D: Domain>(
        &mut self,
        recovery_key: &RecoveryKey,
    ) -> Result<Vec<KitKey>, VaultError> {
        let vault_id = self.store.vault_id();
        let ring = Self::key::<D>(&mut self.keys, &self.store, &self.auto_lock)?;
        kit_keys(ring, recovery_key, &vault_id)
    }
}
