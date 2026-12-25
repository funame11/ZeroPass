//! Recovering a vault with the recovery key on paper (`docs/spec/backup.md`
//! §5, §6).
//!
//! There is no server to fall back on. What the paper opens is the recovery
//! kit: the vault keys, wrapped under keys derived from the recovery key. The
//! kit is in every backup file and in the vault file of every device:
//!
//! * from a backup, the vault starts anew on a device ([`crate::backup`]);
//! * from a copy of a vault file likewise ([`Vault::recover`]);
//! * on a device whose vault file is there and whose master password is
//!   forgotten, a new one is set ([`Vault::reset_master_password`]).
//!
//! Vault files from before kits were synchronised have recovery slots instead,
//! which open that very file only.

use std::path::Path;

use zp_crypto::{
    CryptoError, Domain, DomainId, HardwareBound, HardwareKeyStore, Passkey, Password, RecoveryKey,
    Totp, VaultKey,
};
use zp_sync::{KitKey, RecoveryKit};

use crate::clock::Clock;
use crate::device::default_device_name;
use crate::keys::KeyRing;
use crate::keyslots::{PlainSlot, SlotKind};
use crate::vault::{Keys, check_master_password, new_password_slot};
use crate::{AutoLock, CreateOptions, KdfChoice, Store, Vault, VaultError};

fn wrong_key(error: CryptoError) -> VaultError {
    match error {
        CryptoError::Decrypt => VaultError::WrongRecoveryKey,
        other => VaultError::Crypto(other),
    }
}

/// The keys of one domain that the recovery key opened.
struct Opened<D: Domain> {
    /// The key for the slots of this device.
    base: VaultKey<D>,
    base_epoch: u32,
    /// The keys of the other generations, and any made in parallel.
    others: Vec<(u32, VaultKey<D>)>,
}

impl<D: Domain> Opened<D> {
    /// From the keys of a kit, if it covers the domain.
    fn from_kit(
        store: &Store,
        kit: &[KitKey],
        recovery_key: &RecoveryKey,
    ) -> Result<Option<Self>, VaultError> {
        let vault_id = store.vault_id();
        let kek = recovery_key.kek::<D>(&vault_id)?;
        let mut keys = kit
            .iter()
            .filter(|key| key.domain == D::ID)
            .map(|key| {
                let opened =
                    VaultKey::unwrap(&kek, &vault_id, &key.wrapped_key).map_err(wrong_key)?;
                Ok((key.epoch, opened))
            })
            .collect::<Result<Vec<_>, VaultError>>()?;
        // The key to write with comes last.
        Ok(keys.pop().map(|(base_epoch, base)| Self {
            base,
            base_epoch,
            others: keys,
        }))
    }

    /// From a recovery slot, the earlier form, if there is one for the domain.
    fn from_slot(store: &Store, recovery_key: &RecoveryKey) -> Result<Option<Self>, VaultError> {
        let Some(slot) = store.slot(D::ID, SlotKind::Recovery)? else {
            return Ok(None);
        };
        let vault_id = store.vault_id();
        let kek = recovery_key.kek::<D>(&vault_id)?;
        Ok(Some(Self {
            base: VaultKey::unwrap(&kek, &vault_id, &slot).map_err(wrong_key)?,
            base_epoch: store.slot_epoch(D::ID, SlotKind::Recovery)?,
            others: Vec::new(),
        }))
    }

    /// Links the other keys under the base key, as far as they are not reached
    /// from it anyway, and builds the ring.
    fn into_ring(self, store: &mut Store) -> Result<KeyRing<D>, VaultError> {
        let copy = |key: &VaultKey<D>| VaultKey::<D>::from_transfer_bytes(&key.to_transfer_bytes());
        let mut ring = store.key_ring(copy(&self.base), self.base_epoch)?;
        for (epoch, key) in &self.others {
            if !ring.holds(*epoch, key) {
                store.add_key_link(&self.base, self.base_epoch, key, *epoch)?;
                ring = store.key_ring(copy(&self.base), self.base_epoch)?;
            }
        }
        Ok(ring)
    }
}

/// Everything the recovery key opened in a vault file.
pub(crate) struct RecoveredKeys {
    password: Opened<Password>,
    totp: Option<Opened<Totp>>,
    passkey: Option<Opened<Passkey>>,
    /// The kit they came from; `None` for recovery slots.
    kit: Option<RecoveryKit>,
}

impl RecoveredKeys {
    /// Opens what `store` holds for `recovery_key`. Writes nothing.
    ///
    /// A kit is opened even if its maker has been revoked: whoever has the
    /// paper and the file has the content, and the user may have nothing else.
    pub(crate) fn open(store: &Store, recovery_key: &RecoveryKey) -> Result<Self, VaultError> {
        let kit = store.recovery_kit()?;
        if let Some(kit) = &kit
            && kit.kit_pk == *recovery_key.backup_key()?.public_bytes()
        {
            return Ok(Self {
                password: Opened::from_kit(store, &kit.keys, recovery_key)?
                    .ok_or(VaultError::Corrupt("malformed recovery kit"))?,
                totp: Opened::from_kit(store, &kit.keys, recovery_key)?,
                passkey: Opened::from_kit(store, &kit.keys, recovery_key)?,
                kit: Some(kit.clone()),
            });
        }
        let Some(password) = Opened::from_slot(store, recovery_key)? else {
            return Err(if kit.is_some() {
                VaultError::WrongRecoveryKey
            } else {
                VaultError::NoRecoveryKit
            });
        };
        Ok(Self {
            password,
            totp: Opened::from_slot(store, recovery_key)?,
            passkey: Opened::from_slot(store, recovery_key)?,
            kit: None,
        })
    }

    /// Unlocks every domain with these keys, for reading only: `store` is
    /// thrown away afterwards.
    pub(crate) fn unlock(self, store: &mut Store) -> Result<Keys, VaultError> {
        let now_ms = store.now_ms();
        let mut keys = Keys::default();
        keys.insert(self.password.into_ring(store)?, now_ms);
        if let Some(totp) = self.totp {
            keys.insert(totp.into_ring(store)?, now_ms);
        }
        if let Some(passkey) = self.passkey {
            keys.insert(passkey.into_ring(store)?, now_ms);
        }
        Ok(keys)
    }
}

fn check_new_password(new_master_password: &str, kdf: KdfChoice) -> Result<(), VaultError> {
    check_master_password(new_master_password)?;
    if let KdfChoice::Fixed(params) = kdf
        && !params.meets_minimum()
    {
        return Err(VaultError::WeakKdf);
    }
    Ok(())
}

/// Wraps a recovered domain for the key store of this device.
fn hardware_slot<D: HardwareBound>(
    store: &Store,
    opened: Option<&Opened<D>>,
    hardware: &dyn HardwareKeyStore,
) -> Result<Option<(DomainId, u32, Vec<u8>)>, VaultError> {
    opened
        .map(|opened| {
            let blob = opened
                .base
                .wrap_with_hardware(hardware, &store.vault_id())?;
            Ok((D::ID, opened.base_epoch, blob))
        })
        .transpose()
}

impl Vault {
    /// Starts the vault anew on this device from a copy of a vault file and its
    /// recovery key.
    ///
    /// Sets `new_master_password` and, if a hardware key store is given, re-wraps
    /// the TOTP and passkey vault keys for this device. Without one, only the
    /// password domain is restored; the other domains remain recoverable later on
    /// a device that has a hardware key store. The copy becomes a new device,
    /// every earlier device is revoked and the vault keys are replaced.
    ///
    /// The recovery key stays valid afterwards. Fails with
    /// [`VaultError::WrongRecoveryKey`] if the key does not match this vault and
    /// leaves the file untouched in that case.
    pub fn recover(
        path: &Path,
        recovery_key: &RecoveryKey,
        new_master_password: &str,
        hardware: Option<&dyn HardwareKeyStore>,
        options: CreateOptions,
    ) -> Result<Self, VaultError> {
        Self::recover_with(
            |clock| Store::open_with_clock(path, clock),
            recovery_key,
            new_master_password,
            hardware,
            options,
        )
    }

    /// Like [`Self::recover`], for a vault kept in memory: opens `image`
    /// ([`Self::image`]) and returns the recovered vault, still in memory.
    pub fn recover_image(
        image: &[u8],
        recovery_key: &RecoveryKey,
        new_master_password: &str,
        hardware: Option<&dyn HardwareKeyStore>,
        options: CreateOptions,
    ) -> Result<Self, VaultError> {
        Self::recover_with(
            |clock| Store::open_image(image, clock),
            recovery_key,
            new_master_password,
            hardware,
            options,
        )
    }

    pub(crate) fn recover_with(
        open: impl FnOnce(Clock) -> Result<Store, VaultError>,
        recovery_key: &RecoveryKey,
        new_master_password: &str,
        hardware: Option<&dyn HardwareKeyStore>,
        options: CreateOptions,
    ) -> Result<Self, VaultError> {
        check_new_password(new_master_password, options.kdf)?;
        let clock = options.clock.unwrap_or_else(Clock::system);
        let mut store = open(clock)?;

        // Everything is unwrapped and re-wrapped before the first write.
        let recovered = RecoveredKeys::open(&store, recovery_key)?;
        let password_slot = new_password_slot(
            &recovered.password.base,
            &store.vault_id(),
            new_master_password,
            options.kdf,
            recovered.password.base_epoch,
        )?;
        let mut hardware_slots = Vec::new();
        if let Some(hardware) = hardware {
            hardware_slots.extend(hardware_slot(&store, recovered.totp.as_ref(), hardware)?);
            hardware_slots.extend(hardware_slot(&store, recovered.passkey.as_ref(), hardware)?);
        } else {
            // Not to be made anew here: the kit still has their keys.
            let left: Vec<DomainId> = [
                recovered.totp.as_ref().map(|_| DomainId::Totp),
                recovered.passkey.as_ref().map(|_| DomainId::Passkey),
            ]
            .into_iter()
            .flatten()
            .collect();
            store.note_granted_elsewhere(&left)?;
        }
        let plain: Vec<PlainSlot<'_>> = hardware_slots
            .iter()
            .map(|(domain, epoch, blob)| PlainSlot {
                domain: *domain,
                kind: SlotKind::Hardware,
                epoch: *epoch,
                blob,
            })
            .collect();
        store.write_slots(Some(&password_slot), &plain)?;

        let now_ms = store.now_ms();
        let mut keys = Keys::default();
        keys.insert(recovered.password.into_ring(&mut store)?, now_ms);
        if hardware.is_some() {
            if let Some(totp) = recovered.totp {
                keys.insert(totp.into_ring(&mut store)?, now_ms);
            }
            if let Some(passkey) = recovered.passkey {
                keys.insert(passkey.into_ring(&mut store)?, now_ms);
            }
        }

        // The restored copy is a new device with its own identity.
        let device_name = options.device_name.unwrap_or_else(default_device_name);
        let signer = store.become_new_device(&device_name)?;
        store.add_device_key_slot(&signer, keys.get::<Password>(now_ms)?)?;
        if keys.is_unlocked(DomainId::Totp) {
            store.add_device_key_slot(&signer, keys.get::<Totp>(now_ms)?)?;
        }
        if keys.is_unlocked(DomainId::Passkey) {
            store.add_device_key_slot(&signer, keys.get::<Passkey>(now_ms)?)?;
        }
        let mut vault = Self {
            store,
            keys,
            auto_lock: AutoLock::default(),
        };
        // Every earlier device has just been revoked, so the keys they hold are
        // replaced like after any other revocation (`sync.md` §8).
        vault.rotate_key::<Password>()?;
        if vault.keys.is_unlocked(DomainId::Totp) {
            vault.rotate_key::<Totp>()?;
        }
        if vault.keys.is_unlocked(DomainId::Passkey) {
            vault.rotate_key::<Passkey>()?;
        }
        // The kit's maker is among the revoked devices. This device makes the
        // kit of the same recovery key anew, so that the paper stays good.
        if let Some(kit) = recovered.kit {
            vault.write_recovery_kit(recovery_key, &kit.keys)?;
        }
        Ok(vault)
    }

    /// Sets a new master password with the recovery key, on a device whose
    /// master password is forgotten. Nothing else changes: the device keeps its
    /// identity and its other domains, and no other device is revoked. The
    /// password domain is left unlocked.
    ///
    /// Not for a copy of another device's vault file: that would give two
    /// devices one identity. Such a copy is recovered ([`Self::recover`]).
    pub fn reset_master_password(
        &mut self,
        recovery_key: &RecoveryKey,
        new_master_password: &str,
        kdf: KdfChoice,
    ) -> Result<(), VaultError> {
        check_new_password(new_master_password, kdf)?;
        let opened = RecoveredKeys::open(&self.store, recovery_key)?.password;
        let slot = new_password_slot(
            &opened.base,
            &self.store.vault_id(),
            new_master_password,
            kdf,
            opened.base_epoch,
        )?;
        let ring = opened.into_ring(&mut self.store)?;
        // The keys of the kit must reach what this device has: its signing key.
        self.store.signer(&ring)?;
        self.store.write_slots(Some(&slot), &[])?;
        self.keys.insert(ring, self.store.now_ms());
        self.after_unlock::<Password>()
    }
}

#[cfg(test)]
mod tests {
    use zp_crypto::{InsecureSoftwareKeyStore, KdfParams};

    use super::*;
    use crate::Place;
    use crate::model::{Login, TotpEntry};

    const PASSWORD: &str = "the first master password";
    const NEW_PASSWORD: &str = "the password after recovery";

    fn options() -> CreateOptions {
        CreateOptions {
            kdf: KdfChoice::Fixed(KdfParams::MINIMUM),
            clock: None,
            device_name: None,
        }
    }

    /// Writes a kit as versions before `docs/spec/backup.md` did.
    fn earlier_kit(vault: &mut Vault) -> RecoveryKey {
        fn slot<D: Domain>(vault: &mut Vault, key: &RecoveryKey) -> (DomainId, u32, Vec<u8>) {
            let vault_id = vault.store.vault_id();
            let now_ms = vault.store.now_ms();
            let (epoch, base) = vault.keys.get::<D>(now_ms).unwrap().base();
            let kek = key.kek::<D>(&vault_id).unwrap();
            (D::ID, epoch, base.wrap(&kek, &vault_id).unwrap())
        }
        let key = RecoveryKey::generate().unwrap();
        for (domain, epoch, blob) in [
            slot::<Password>(vault, &key),
            slot::<Totp>(vault, &key),
            slot::<Passkey>(vault, &key),
        ] {
            let slot = PlainSlot {
                domain,
                kind: SlotKind::Recovery,
                epoch,
                blob: &blob,
            };
            vault.store.write_slots(None, &[slot]).unwrap();
        }
        key
    }

    #[test]
    fn a_kit_of_the_earlier_form_works_until_a_new_one_is_made() {
        let hardware = InsecureSoftwareKeyStore::generate().unwrap();
        let mut vault =
            Vault::create_in(Place::Memory, PASSWORD, Some(&hardware), options()).unwrap();
        vault.insert(Login::new("Bank", "alice", "pw")).unwrap();
        vault
            .insert(TotpEntry::new("Bank", "alice", vec![1; 20]))
            .unwrap();
        let old = earlier_kit(&mut vault);
        let status = vault.recovery_status().unwrap();
        assert!(status.earlier_kit && !status.can_back_up());
        assert!(vault.has_recovery_kit().unwrap());
        assert!(matches!(
            vault.make_backup(),
            Err(VaultError::NoRecoveryKit)
        ));
        let image = vault.image().unwrap();
        let recover = |image: &[u8], key: &RecoveryKey| {
            Vault::recover_image(image, key, NEW_PASSWORD, Some(&hardware), options())
        };

        // The old paper opens this file and stays good for it.
        let mut recovered = recover(&image, &old).unwrap();
        assert_eq!(recovered.list::<Totp>().unwrap().len(), 1);
        assert!(recovered.recovery_status().unwrap().earlier_kit);

        let new = vault.create_recovery_kit().unwrap();
        assert!(!vault.recovery_status().unwrap().earlier_kit);
        let image = vault.image().unwrap();
        assert!(matches!(
            recover(&image, &old),
            Err(VaultError::WrongRecoveryKey)
        ));
        let mut recovered = recover(&image, &new).unwrap();
        assert_eq!(recovered.list::<Totp>().unwrap().len(), 1);
    }
}
