//! The keys around a backup file (`docs/spec/backup.md` §2, §3).
//!
//! A recovery key also yields an X25519 key pair. Backups are sealed to its
//! public half, which every device of the vault knows, so a device seals one
//! without holding any secret, even while its vault is locked. Only the
//! recovery key on paper opens it:
//!
//! ```text
//! kit_sk = HKDF-SHA256(salt = "", ikm = RK, info = "zeropass/v1/kit-seal")
//! kit_pk = X25519(kit_sk, base point)
//! sealed = the seal of `sealed.rs` to kit_pk, info = "zeropass/v1/backup"
//! ```
//!
//! `RK` is 32 random bytes made for one kit, so the derivation needs no salt.
//! It cannot take the vault identifier as one: that is inside the sealed part,
//! and a new device has nothing but the file and the paper.

use core::fmt;

use zeroize::Zeroizing;

use crate::kdf::hkdf_sha256;
use crate::keywrap::RecoveryKey;
use crate::sealed::{open_with, seal_with};
use crate::secret::{KEY_LEN, VaultKey};
use crate::{CryptoError, Domain, PUBLIC_KEY_LEN, VaultId};

const INFO_KIT_SEAL: &[u8] = b"zeropass/v1/kit-seal";
const INFO_BACKUP: &[u8] = b"zeropass/v1/backup";
const INFO_KEY_TAG: &[u8] = b"zeropass/v1/key-tag";

/// Length of a [key tag](VaultKey::tag).
pub const KEY_TAG_LEN: usize = 8;

/// The key pair of a recovery kit: opens the backups sealed to it.
pub struct BackupKey {
    secret: x25519_dalek::StaticSecret,
    public: [u8; PUBLIC_KEY_LEN],
}

impl RecoveryKey {
    /// Derives the key pair that backups are sealed to.
    pub fn backup_key(&self) -> Result<BackupKey, CryptoError> {
        let mut secret = Zeroizing::new([0u8; KEY_LEN]);
        hkdf_sha256(&[], self.0.expose(), INFO_KIT_SEAL, secret.as_mut_slice())?;
        let secret = x25519_dalek::StaticSecret::from(*secret);
        Ok(BackupKey {
            public: x25519_dalek::PublicKey::from(&secret).to_bytes(),
            secret,
        })
    }
}

impl BackupKey {
    /// The public half, which the recovery kit's record carries.
    pub fn public_bytes(&self) -> &[u8; PUBLIC_KEY_LEN] {
        &self.public
    }

    /// Opens what [`seal_backup`] sealed to this key with the same `header`.
    /// The wrong key, another header and a modified file all fail the same way.
    pub fn open(&self, header: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        open_with(INFO_BACKUP, &self.secret, &self.public, header, sealed)
    }
}

impl fmt::Debug for BackupKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BackupKey(<redacted>)")
    }
}

/// Seals the content of a backup to the recovery kit with the public key
/// `kit_pk`, bound to `header` (the start of the file).
pub fn seal_backup(
    kit_pk: &[u8; PUBLIC_KEY_LEN],
    header: &[u8],
    content: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    seal_with(INFO_BACKUP, kit_pk, header, content)
}

impl<D: Domain> VaultKey<D> {
    /// A short name for this key that says nothing about it: tells whether a
    /// recovery kit holds a key without opening the kit.
    ///
    /// `HKDF-SHA256(salt = vault_id, ikm = VK, info = "zeropass/v1/key-tag" ‖ 0x00 ‖ domain, 8)`
    pub fn tag(&self, vault_id: &VaultId) -> Result<[u8; KEY_TAG_LEN], CryptoError> {
        let mut info = [0u8; INFO_KEY_TAG.len() + 2];
        info[..INFO_KEY_TAG.len()].copy_from_slice(INFO_KEY_TAG);
        info[INFO_KEY_TAG.len() + 1] = D::ID.as_u8();
        let mut tag = [0u8; KEY_TAG_LEN];
        hkdf_sha256(vault_id.as_bytes(), self.expose(), &info, &mut tag)?;
        Ok(tag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::SecretBytes;
    use crate::{Password, SealingKey, Totp, seal_to};

    const HEADER: &[u8] = b"ZPBACKUP\x01";

    fn recovery_key(byte: impl Fn(usize) -> u8) -> RecoveryKey {
        let mut bytes = SecretBytes::zeroed(true);
        for (index, out) in bytes.expose_mut().iter_mut().enumerate() {
            *out = byte(index);
        }
        RecoveryKey(bytes)
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// The vectors of `docs/spec/backup.md` §7, made with another
    /// implementation (Node.js `crypto`, with HChaCha20 written out).
    #[test]
    fn known_answers() {
        let key = recovery_key(|index| index as u8).backup_key().unwrap();
        assert_eq!(
            key.public_bytes().as_slice(),
            hex("872e7bbf1556352fcdb13f07b726e1cdc2134f3e1a0badb1b97c1ffb91b9444e")
        );
        let sealed = hex(
            "132c442be010fbd57e72603328aa76e71fccc1503aae219327d14d9c9993f472\
             01242424242424242424242424242424242424242424242424\
             bde809f528baa5d6a0d0a3aa6d2cd6df75cef4c14f4bd2ebf5f418e89f1606285bb5ef",
        );
        assert_eq!(
            key.open(HEADER, &sealed).unwrap().as_slice(),
            b"what a backup holds"
        );

        let vault_key = VaultKey::<Totp>::from_transfer_bytes(&[7; 32]);
        let tag = vault_key.tag(&VaultId::from_bytes([1; 16])).unwrap();
        assert_eq!(tag.as_slice(), hex("a6943810de137d88"));
    }

    #[test]
    fn only_the_recovery_key_opens_a_backup() {
        let key = recovery_key(|_| 1).backup_key().unwrap();
        let sealed = seal_backup(key.public_bytes(), HEADER, b"content").unwrap();
        assert_eq!(key.open(HEADER, &sealed).unwrap().as_slice(), b"content");

        let other = recovery_key(|_| 2).backup_key().unwrap();
        assert_eq!(
            other.open(HEADER, &sealed).unwrap_err(),
            CryptoError::Decrypt
        );
        assert_eq!(
            key.open(b"ZPBACKUP\x02", &sealed).unwrap_err(),
            CryptoError::Decrypt
        );
        for index in [0, PUBLIC_KEY_LEN + 1, sealed.len() - 1] {
            let mut changed = sealed.clone();
            changed[index] ^= 1;
            assert_eq!(
                key.open(HEADER, &changed).unwrap_err(),
                CryptoError::Decrypt,
                "byte {index}"
            );
        }
        for length in [0, 31, 32, 60] {
            assert!(key.open(HEADER, &sealed[..length]).is_err());
        }
        assert_eq!(format!("{key:?}"), "BackupKey(<redacted>)");
    }

    /// A seal made between the processes of a device is not a backup.
    #[test]
    fn a_seal_for_another_purpose_does_not_open() {
        let key = recovery_key(|_| 3).backup_key().unwrap();
        let local = seal_to(key.public_bytes(), HEADER, b"secret").unwrap();
        assert_eq!(key.open(HEADER, &local).unwrap_err(), CryptoError::Decrypt);
        let receiver = SealingKey::generate().unwrap();
        let backup = seal_backup(receiver.public_bytes(), HEADER, b"secret").unwrap();
        assert!(receiver.open(HEADER, &backup).is_err());
    }

    #[test]
    fn tags_tell_keys_vaults_and_domains_apart() {
        let (a, b) = (VaultId::from_bytes([1; 16]), VaultId::from_bytes([2; 16]));
        let key = VaultKey::<Password>::from_transfer_bytes(&[7; 32]);
        let tag = key.tag(&a).unwrap();
        assert_eq!(tag, key.tag(&a).unwrap());
        assert_ne!(tag, key.tag(&b).unwrap());
        let other = VaultKey::<Password>::from_transfer_bytes(&[8; 32]);
        assert_ne!(tag, other.tag(&a).unwrap());
        let totp = VaultKey::<Totp>::from_transfer_bytes(&[7; 32]);
        assert_ne!(tag, totp.tag(&a).unwrap());
    }
}
