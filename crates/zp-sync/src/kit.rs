//! The recovery kit as the sync layer sees it (`docs/spec/backup.md` §2).
//!
//! A kit holds the vault keys of every domain, wrapped under keys that only the
//! recovery key on paper gives, and the public key that backups are sealed to.
//! It belongs to the vault, not to one device: it travels with sync, next to
//! the key updates. This crate carries it without being able to open it.

use sha2::{Digest, Sha256};
use zp_crypto::{
    DeviceId, DeviceSigningKey, DomainId, KEY_TAG_LEN, PUBLIC_KEY_LEN, SignatureBytes, VaultId,
    WRAPPED_KEY_LEN,
};

use crate::hlc::MAX_PHYSICAL_MS;
use crate::{Registry, SyncError};

const LABEL_RECOVERY_KIT: &[u8] = b"zeropass/v1/recovery-kit\0";

/// Length of a kit's identifier.
pub const KIT_ID_LEN: usize = 16;

/// The most vault keys one kit may hold.
pub const MAX_KIT_KEYS: usize = 1024;

/// One vault key in a recovery kit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitKey {
    /// The domain of the key.
    pub domain: DomainId,
    /// The generation of the key.
    pub epoch: u32,
    /// Names the key without revealing it (`VaultKey::tag`).
    pub tag: [u8; KEY_TAG_LEN],
    /// The key, wrapped under the recovery key's key for the domain.
    pub wrapped_key: Vec<u8>,
}

/// The record of a recovery kit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryKit {
    /// Names this kit.
    pub kit_id: [u8; KIT_ID_LEN],
    /// The public key that backups are sealed to.
    pub kit_pk: [u8; PUBLIC_KEY_LEN],
    /// Which of two kits is the newer one: the time it was made, or one more
    /// than the kit it replaces if that is greater. A device whose clock is
    /// slow thus still replaces the kit it knows.
    pub serial: u64,
    /// When the kit was made by the clock of its maker, in milliseconds since
    /// the Unix epoch. For display.
    pub created_at_ms: u64,
    /// The device that made the kit.
    pub device_id: DeviceId,
    /// Every vault key the maker held. Within a domain, the key to write with
    /// comes last.
    pub keys: Vec<KitKey>,
    /// The maker's signature over the fields above.
    pub signature: SignatureBytes,
}

impl RecoveryKit {
    fn signing_message(&self, vault_id: &VaultId) -> Vec<u8> {
        let mut message = Vec::with_capacity(128 + self.keys.len() * (5 + KEY_TAG_LEN + 32));
        message.extend_from_slice(LABEL_RECOVERY_KIT);
        message.extend_from_slice(vault_id.as_bytes());
        message.extend_from_slice(&self.kit_id);
        message.extend_from_slice(&self.kit_pk);
        message.extend_from_slice(&self.serial.to_be_bytes());
        message.extend_from_slice(&self.created_at_ms.to_be_bytes());
        message.extend_from_slice(self.device_id.as_bytes());
        for key in &self.keys {
            message.push(key.domain.as_u8());
            message.extend_from_slice(&key.epoch.to_be_bytes());
            message.extend_from_slice(&key.tag);
            message.extend_from_slice(&Sha256::digest(&key.wrapped_key));
        }
        message
    }

    /// Signs the kit on behalf of its maker, `device_id`.
    pub fn sign(&mut self, vault_id: &VaultId, key: &DeviceSigningKey) {
        self.signature = key.sign(&self.signing_message(vault_id));
    }

    /// Checks the kit's shape and its signature against the registry.
    ///
    /// The kit of a device that has been revoked since still verifies: whether
    /// backups are made for it is another question ([`Self::is_usable`]).
    pub fn verify(&self, vault_id: &VaultId, registry: &Registry) -> Result<(), SyncError> {
        if self.keys.len() > MAX_KIT_KEYS {
            return Err(SyncError::MalformedRecoveryKit("too many keys"));
        }
        if !self.keys.iter().any(|key| key.domain == DomainId::Password) {
            return Err(SyncError::MalformedRecoveryKit(
                "the key of the password domain is missing",
            ));
        }
        for key in &self.keys {
            if key.epoch == 0 {
                return Err(SyncError::MalformedRecoveryKit(
                    "key generations start at 1",
                ));
            }
            if key.wrapped_key.len() != WRAPPED_KEY_LEN {
                return Err(SyncError::MalformedRecoveryKit(
                    "wrong length of a wrapped key",
                ));
            }
        }
        // Stored as a signed integer.
        if self.serial > i64::MAX as u64 || self.created_at_ms > i64::MAX as u64 {
            return Err(SyncError::MalformedRecoveryKit("the date is out of range"));
        }
        registry
            .sign_pk(&self.device_id)?
            .verify(&self.signing_message(vault_id), &self.signature)
            .map_err(|_| SyncError::BadSignature)
    }

    /// Whether backups may be made for this kit: not once its maker has been
    /// revoked. A stolen device could otherwise leave a kit behind that the
    /// remaining devices keep sealing their backups to.
    pub fn is_usable(&self, registry: &Registry) -> bool {
        registry.is_active(&self.device_id)
    }

    /// Whether this kit takes the place of `held`. Every device decides alike,
    /// in whatever order the kits arrive: the greatest serial wins.
    ///
    /// A revoked maker's kit with an impossible date counts for nothing.
    /// Otherwise such a device could use up the serials, and no kit made
    /// afterwards would ever be the newest.
    pub fn replaces(&self, held: &RecoveryKit, registry: &Registry) -> bool {
        if self.is_void(registry) {
            return false;
        }
        held.is_void(registry)
            || (self.serial, self.kit_id, self.signature)
                > (held.serial, held.kit_id, held.signature)
    }

    /// The serial of a kit made at `now_ms` in place of `held`.
    pub fn next_serial(now_ms: u64, held: Option<&RecoveryKit>, registry: &Registry) -> u64 {
        match held {
            Some(held) if !held.is_void(registry) => now_ms.max(held.serial.saturating_add(1)),
            _ => now_ms,
        }
    }

    fn is_void(&self, registry: &Registry) -> bool {
        self.serial >= MAX_PHYSICAL_MS && !self.is_usable(registry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeviceRecord, Revocation};

    const VAULT: VaultId = VaultId::from_bytes([7; 16]);

    struct Device {
        id: DeviceId,
        key: DeviceSigningKey,
    }

    fn device(n: u8) -> Device {
        Device {
            id: DeviceId::from_bytes([n; 16]),
            key: DeviceSigningKey::generate().unwrap(),
        }
    }

    /// A registry of `root` and `second`.
    fn registry(root: &Device, second: &Device) -> Registry {
        let record = DeviceRecord::root(&VAULT, root.id, &root.key, [1; 32], "root").unwrap();
        let mut registry = Registry::with_root(VAULT, record).unwrap();
        let second = DeviceRecord::introduce(
            &VAULT,
            root.id,
            &root.key,
            second.id,
            second.key.public_key(),
            [2; 32],
            "second",
        )
        .unwrap();
        registry.accept(second).unwrap();
        registry
    }

    fn kit_key(domain: DomainId) -> KitKey {
        KitKey {
            domain,
            epoch: 1,
            tag: [5; KEY_TAG_LEN],
            wrapped_key: vec![0xAB; WRAPPED_KEY_LEN],
        }
    }

    fn kit(by: &Device, serial: u64) -> RecoveryKit {
        let mut kit = RecoveryKit {
            kit_id: [3; KIT_ID_LEN],
            kit_pk: [4; 32],
            serial,
            created_at_ms: serial,
            device_id: by.id,
            keys: vec![kit_key(DomainId::Password), kit_key(DomainId::Totp)],
            signature: [0; 64],
        };
        kit.sign(&VAULT, &by.key);
        kit
    }

    #[test]
    fn a_signed_kit_verifies_and_every_field_is_covered() {
        let (a, b) = (device(1), device(2));
        let registry = registry(&a, &b);
        let good = kit(&a, 1000);
        good.verify(&VAULT, &registry).unwrap();

        let changes: [fn(&mut RecoveryKit); 11] = [
            |k| k.kit_id[0] ^= 1,
            |k| k.kit_pk[0] ^= 1,
            |k| k.serial += 1,
            |k| k.created_at_ms += 1,
            |k| k.device_id = DeviceId::from_bytes([2; 16]),
            |k| k.keys[1].domain = DomainId::Passkey,
            |k| k.keys[0].epoch = 2,
            |k| k.keys[0].tag[0] ^= 1,
            |k| k.keys[0].wrapped_key[0] ^= 1,
            |k| {
                k.keys.pop();
            },
            |k| k.signature[0] ^= 1,
        ];
        for (index, change) in changes.into_iter().enumerate() {
            let mut forged = good.clone();
            change(&mut forged);
            assert_eq!(
                forged.verify(&VAULT, &registry),
                Err(SyncError::BadSignature),
                "change {index}"
            );
        }
        assert_eq!(
            good.verify(&VaultId::from_bytes([8; 16]), &registry),
            Err(SyncError::BadSignature)
        );
    }

    #[test]
    fn strangers_and_malformed_kits_are_refused() {
        let (a, b, stranger) = (device(1), device(2), device(3));
        let registry = registry(&a, &b);
        assert_eq!(
            kit(&stranger, 1).verify(&VAULT, &registry),
            Err(SyncError::UnknownDevice(stranger.id))
        );
        let changes: [fn(&mut RecoveryKit); 5] = [
            |k| k.keys.retain(|key| key.domain != DomainId::Password),
            |k| k.keys[0].epoch = 0,
            |k| k.keys[0].wrapped_key.truncate(72),
            |k| k.serial = u64::MAX,
            |k| k.keys = vec![kit_key(DomainId::Password); MAX_KIT_KEYS + 1],
        ];
        for (index, change) in changes.into_iter().enumerate() {
            let mut malformed = kit(&a, 1);
            change(&mut malformed);
            malformed.sign(&VAULT, &a.key);
            assert!(
                matches!(
                    malformed.verify(&VAULT, &registry),
                    Err(SyncError::MalformedRecoveryKit(_))
                ),
                "change {index}"
            );
        }
    }

    #[test]
    fn the_newest_kit_wins_whoever_made_it() {
        let (a, b) = (device(1), device(2));
        let registry = registry(&a, &b);
        let (old, new) = (kit(&a, 10), kit(&b, 11));
        assert!(new.replaces(&old, &registry));
        assert!(!old.replaces(&new, &registry));
        assert!(!new.replaces(&new, &registry));
        // Equal serials: exactly one of the two wins.
        let tie = kit(&b, 10);
        assert_ne!(tie.replaces(&old, &registry), old.replaces(&tie, &registry));

        // A slow clock does not keep a new kit from being the newest.
        assert_eq!(RecoveryKit::next_serial(5, Some(&new), &registry), 12);
        assert_eq!(RecoveryKit::next_serial(50, Some(&new), &registry), 50);
        assert_eq!(RecoveryKit::next_serial(5, None, &registry), 5);
    }

    /// The older kit must not come back either: its paper may be long gone.
    #[test]
    fn a_revoked_makers_kit_is_not_used_but_stays_the_newest() {
        let (a, b) = (device(1), device(2));
        let mut registry = registry(&a, &b);
        let (old, newest) = (kit(&a, 10), kit(&b, 11));
        assert!(newest.is_usable(&registry));
        registry
            .accept_revocation(Revocation::sign(&VAULT, b.id, a.id, &a.key))
            .unwrap();
        assert!(!newest.is_usable(&registry));
        assert!(!old.replaces(&newest, &registry));
        newest.verify(&VAULT, &registry).unwrap();
    }

    #[test]
    fn a_revoked_device_cannot_use_up_the_serials() {
        let (a, b) = (device(1), device(2));
        let mut registry = registry(&a, &b);
        let greedy = kit(&b, i64::MAX as u64);
        greedy.verify(&VAULT, &registry).unwrap();
        registry
            .accept_revocation(Revocation::sign(&VAULT, b.id, a.id, &a.key))
            .unwrap();
        let serial = RecoveryKit::next_serial(1000, Some(&greedy), &registry);
        assert_eq!(serial, 1000);
        let next = kit(&a, serial);
        assert!(next.replaces(&greedy, &registry));
        assert!(!greedy.replaces(&next, &registry));
    }
}
