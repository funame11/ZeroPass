//! The recovery kit of the vault and backup files (`docs/spec/backup.md`).

#![allow(clippy::unwrap_used, reason = "test helpers may panic")]

use std::path::{Path, PathBuf};

use zp_crypto::{
    DomainId, InsecureSoftwareKeyStore, KdfParams, Passkey, Password, RecoveryKey, Totp,
};
use zp_sync::{OpLog, sync_in_memory};
use zp_vault::backup::{DomainCheck, OpenBackup};
use zp_vault::model::{Login, PasskeyCredential, SecureNote, TotpEntry};
use zp_vault::{CreateOptions, JoinIdentity, KdfChoice, LeftOut, Place, Store, Vault, VaultError};

const PASSWORD: &str = "the first master password";
const NEW_PASSWORD: &str = "the password after recovery";

fn options(name: &str) -> CreateOptions {
    CreateOptions {
        kdf: KdfChoice::Fixed(KdfParams::MINIMUM),
        clock: None,
        device_name: Some(name.to_owned()),
    }
}

fn login(title: &str) -> Login {
    Login::new(title, "alice", "hunter2-hunter2")
}

fn totp(title: &str) -> TotpEntry {
    TotpEntry::new(title, "alice", vec![1; 20])
}

fn passkey() -> PasskeyCredential {
    PasskeyCredential {
        rp_id: "example.com".into(),
        rp_name: "Example".into(),
        user_handle: vec![1, 2, 3],
        user_name: "alice".into(),
        user_display_name: "Alice".into(),
        credential_id: vec![9; 16],
        private_key: vec![7; 48],
        cose_algorithm: -7,
    }
}

struct Device {
    dir: tempfile::TempDir,
    path: PathBuf,
    hardware: InsecureSoftwareKeyStore,
    vault: Vault,
}

impl Device {
    fn unlock(&mut self, password: &str) {
        self.vault.unlock_password(password).unwrap();
        self.vault.unlock_hardware::<Totp>(&self.hardware).unwrap();
        self.vault
            .unlock_hardware::<Passkey>(&self.hardware)
            .unwrap();
    }

    fn titles(&mut self) -> Vec<String> {
        titles(&mut self.vault)
    }
}

/// The titles of every item of every domain, sorted.
fn titles(vault: &mut Vault) -> Vec<String> {
    let mut titles = Vec::new();
    for (_, content) in vault.list::<Password>().unwrap() {
        titles.push(content.title().to_owned());
    }
    for (_, content) in vault.list::<Totp>().unwrap() {
        titles.push(content.title().to_owned());
    }
    for (_, content) in vault.list::<Passkey>().unwrap() {
        titles.push(content.title().to_owned());
    }
    titles.sort();
    titles
}

fn found(name: &str) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.zpvault");
    let hardware = InsecureSoftwareKeyStore::generate().unwrap();
    let vault = Vault::create(&path, PASSWORD, Some(&hardware), options(name)).unwrap();
    Device {
        dir,
        path,
        hardware,
        vault,
    }
}

/// A vault with something in every domain, also in its history.
fn filled() -> Device {
    let mut device = found("PC");
    let id = device.vault.insert(login("Old name")).unwrap();
    device.vault.update(id, login("Bank")).unwrap();
    device
        .vault
        .insert(SecureNote::new("Wi-Fi", "purple monkey"))
        .unwrap();
    device.vault.insert(totp("Bank code")).unwrap();
    device.vault.insert(passkey()).unwrap();
    device
}

fn join(existing: &mut Device, name: &str) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.zpvault");
    let hardware = InsecureSoftwareKeyStore::generate().unwrap();
    let identity = JoinIdentity::generate().unwrap();
    let grant = existing
        .vault
        .grant(
            identity.device_id(),
            identity.sign_pk(),
            *identity.channel_key().public_bytes(),
            name,
        )
        .unwrap();
    let vault = Vault::join(
        &path,
        identity,
        grant,
        PASSWORD,
        Some(&hardware),
        options(name),
    )
    .unwrap();
    sync(&existing.path, &path);
    Device {
        dir,
        path,
        hardware,
        vault,
    }
}

fn sync(a: &Path, b: &Path) {
    let (mut a, mut b) = (Store::open(a).unwrap(), Store::open(b).unwrap());
    sync_in_memory(&mut a, &mut b).unwrap();
}

/// Restores `file` on a device that has nothing but the file and the paper.
fn restore(file: &[u8], key: &RecoveryKey) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.zpvault");
    let hardware = InsecureSoftwareKeyStore::generate().unwrap();
    let vault = OpenBackup::open(file, key)
        .unwrap()
        .restore(
            Place::File(&path),
            key,
            NEW_PASSWORD,
            Some(&hardware),
            options("new PC"),
        )
        .unwrap();
    Device {
        dir,
        path,
        hardware,
        vault,
    }
}

/// What is written on the paper, typed in again.
fn paper(key: &RecoveryKey) -> RecoveryKey {
    RecoveryKey::from_code(&key.to_code()).unwrap()
}

#[test]
fn paper_and_backup_bring_everything_back() {
    let mut pc = filled();
    let key = pc.vault.create_recovery_kit().unwrap();
    let before = pc.titles();
    assert_eq!(before.len(), 4);
    // Making the backup takes no secret: the vault is locked.
    pc.vault.lock_all();
    let backup = pc.vault.make_backup().unwrap();
    assert_eq!(backup.left_out, 0);
    let (vault_id, old_device) = (pc.vault.vault_id(), pc.vault.device_id());
    drop(pc);

    let opened = OpenBackup::open(&backup.file, &paper(&key)).unwrap();
    assert_eq!(opened.info().vault_id, vault_id);
    assert_eq!(opened.info().device_name, "PC");

    let mut new = restore(&backup.file, &paper(&key));
    assert_eq!(new.titles(), before);
    assert_eq!(new.vault.vault_id(), vault_id);
    let registry = new.vault.registry().unwrap();
    assert!(registry.is_revoked(&old_device));
    assert!(registry.is_active(&new.vault.device_id()));
    // The history came along.
    let bank = new
        .vault
        .list::<Password>()
        .unwrap()
        .into_iter()
        .find(|(_, content)| content.title() == "Bank")
        .unwrap()
        .0;
    let history = new.vault.history::<Password>(bank).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].content.as_ref().unwrap().title(), "Old name");

    // It is a full vault: locked, opened again and written to.
    let path = new.path.clone();
    new.vault = Vault::open(&path).unwrap();
    assert!(matches!(
        new.vault.unlock_password(PASSWORD),
        Err(VaultError::WrongPassword)
    ));
    new.unlock(NEW_PASSWORD);
    new.vault.insert(totp("Later")).unwrap();
    assert_eq!(new.titles().len(), 5);
}

/// The paper still works after it was used, and for the new keys.
#[test]
fn the_paper_stays_good_after_a_restore() {
    let mut pc = filled();
    let key = pc.vault.create_recovery_kit().unwrap();
    let first = pc.vault.make_backup().unwrap();

    let mut second_life = restore(&first.file, &key);
    let status = second_life.vault.recovery_status().unwrap();
    assert!(status.can_back_up());
    assert_eq!(status.kit.unwrap().device_name, "new PC");
    assert!(status.not_covered.is_empty());
    second_life.vault.insert(login("Second life")).unwrap();
    let second = second_life.vault.make_backup().unwrap();

    let mut third_life = restore(&second.file, &key);
    assert_eq!(third_life.titles().len(), 5);
}

#[test]
fn a_backup_of_any_device_opens_with_the_one_paper() {
    let mut pc = filled();
    let mut phone = join(&mut pc, "phone");
    let key = pc.vault.create_recovery_kit().unwrap();
    // The phone has never seen the paper; it learns of the kit by syncing.
    assert!(matches!(
        phone.vault.make_backup(),
        Err(VaultError::NoRecoveryKit)
    ));
    sync(&pc.path, &phone.path);
    phone.vault.insert(login("From the phone")).unwrap();
    let status = phone.vault.recovery_status().unwrap();
    assert_eq!(status.kit.as_ref().unwrap().device_name, "PC");
    assert!(status.can_back_up() && status.not_covered.is_empty());
    let backup = phone.vault.make_backup().unwrap();

    let mut new = restore(&backup.file, &key);
    assert_eq!(new.titles().len(), 5);
}

/// The kit is older than the current keys; the key updates in the backup lead
/// from its keys to them.
#[test]
fn a_kit_from_before_a_revocation_still_opens_everything() {
    let mut pc = filled();
    let stolen = join(&mut pc, "stolen");
    let key = pc.vault.create_recovery_kit().unwrap();
    pc.vault.revoke_device(stolen.vault.device_id()).unwrap();
    pc.vault.insert(login("After the theft")).unwrap();
    pc.vault.insert(totp("After the theft")).unwrap();
    pc.vault.lock_all();
    pc.unlock(PASSWORD);
    assert!(pc.vault.recovery_status().unwrap().not_covered.is_empty());
    let backup = pc.vault.make_backup().unwrap();

    let mut new = restore(&backup.file, &key);
    assert_eq!(new.titles().len(), 6);
    assert!(
        new.vault
            .registry()
            .unwrap()
            .is_revoked(&stolen.vault.device_id())
    );
}

/// A device paired after a rotation has the old keys only as key links, which a
/// backup does not hold: the kit it makes has to carry them.
#[test]
fn a_kit_holds_the_keys_of_every_generation() {
    let mut pc = filled();
    let stolen = join(&mut pc, "stolen");
    pc.vault.revoke_device(stolen.vault.device_id()).unwrap();
    pc.vault.insert(login("Second generation")).unwrap();
    let mut late = join(&mut pc, "late");
    let key = late.vault.create_recovery_kit().unwrap();
    let backup = late.vault.make_backup().unwrap();

    let mut new = restore(&backup.file, &key);
    assert_eq!(new.titles(), pc.titles());
    new.vault.lock_all();
    new.unlock(NEW_PASSWORD);
    assert_eq!(new.titles().len(), 5);
}

#[test]
fn a_kit_of_a_revoked_device_is_not_used_and_no_older_one_comes_back() {
    let mut pc = filled();
    let mut stolen = join(&mut pc, "stolen");
    let mut spare = join(&mut pc, "spare");
    pc.vault.create_recovery_kit().unwrap();
    // The spare knows the first kit only.
    sync(&pc.path, &spare.path);
    sync(&pc.path, &stolen.path);
    stolen.vault.create_recovery_kit().unwrap();
    sync(&pc.path, &stolen.path);

    pc.vault.revoke_device(stolen.vault.device_id()).unwrap();
    let refused = |vault: &Vault| {
        assert!(!vault.recovery_status().unwrap().can_back_up());
        assert!(matches!(
            vault.make_backup(),
            Err(VaultError::RecoveryKitRevoked)
        ));
    };
    refused(&pc.vault);
    sync(&pc.path, &spare.path);
    refused(&pc.vault);
    refused(&spare.vault);

    // A new one replaces it everywhere.
    let key = spare.vault.create_recovery_kit().unwrap();
    sync(&pc.path, &spare.path);
    let backup = pc.vault.make_backup().unwrap();
    assert_eq!(restore(&backup.file, &key).titles().len(), 4);
}

#[test]
fn a_new_kit_ends_the_old_paper_on_every_device() {
    let mut pc = filled();
    let phone = join(&mut pc, "phone");
    let old = pc.vault.create_recovery_kit().unwrap();
    sync(&pc.path, &phone.path);
    let old_backup = phone.vault.make_backup().unwrap();
    let new = pc.vault.create_recovery_kit().unwrap();
    sync(&pc.path, &phone.path);

    let backup = phone.vault.make_backup().unwrap();
    assert!(matches!(
        OpenBackup::open(&backup.file, &old),
        Err(VaultError::BackupNotOpened)
    ));
    OpenBackup::open(&backup.file, &new).unwrap();
    // Backups from before keep opening with the paper of their time.
    OpenBackup::open(&old_backup.file, &old).unwrap();
    // The vault file itself, too, opens with the new paper only.
    let copy = phone.dir.path().join("copy.zpvault");
    std::fs::copy(&phone.path, &copy).unwrap();
    assert!(matches!(
        Vault::recover(&copy, &old, NEW_PASSWORD, None, options("x")),
        Err(VaultError::WrongRecoveryKey)
    ));
    Vault::recover(&copy, &new, NEW_PASSWORD, None, options("x")).unwrap();
}

#[test]
fn what_is_not_a_backup_or_was_changed_is_refused() {
    let mut pc = filled();
    let key = pc.vault.create_recovery_kit().unwrap();
    let file = pc.vault.make_backup().unwrap().file;
    let error = |file: &[u8]| OpenBackup::open(file, &key).unwrap_err();

    assert!(matches!(error(b""), VaultError::NotABackup));
    assert!(matches!(error(b"ZPBACKUP"), VaultError::NotABackup));
    assert!(matches!(
        error(b"just some text file"),
        VaultError::NotABackup
    ));
    assert!(matches!(error(&file[..40]), VaultError::BackupNotOpened));
    assert!(matches!(
        error(&file[..file.len() - 1]),
        VaultError::BackupNotOpened
    ));
    let mut newer = file.clone();
    newer[8] = 2;
    assert!(matches!(error(&newer), VaultError::UnsupportedBackup(2)));
    for index in [9, 41, 42, file.len() / 2, file.len() - 1] {
        let mut changed = file.clone();
        changed[index] ^= 1;
        assert!(
            matches!(error(&changed), VaultError::BackupNotOpened),
            "byte {index}"
        );
    }
    let stranger = RecoveryKey::generate().unwrap();
    assert!(matches!(
        OpenBackup::open(&file, &stranger),
        Err(VaultError::BackupNotOpened)
    ));
}

/// Someone who finds the file learns its size and nothing else.
#[test]
fn a_backup_file_shows_nothing_in_the_clear() {
    let mut pc = filled();
    pc.vault.create_recovery_kit().unwrap();
    let file = pc.vault.make_backup().unwrap().file;
    let again = pc.vault.make_backup().unwrap().file;
    assert_ne!(file[9..41], again[9..41], "a fresh key for every backup");
    let registry = pc.vault.registry().unwrap();
    let record = registry.get(&pc.vault.device_id()).unwrap();
    for needle in [
        pc.vault.vault_id().as_bytes().as_slice(),
        pc.vault.device_id().as_bytes(),
        record.signature.as_slice(),
        record.noise_pk.as_slice(),
    ] {
        assert!(!file.windows(needle.len()).any(|window| window == needle));
    }
}

/// Nothing in a backup helps to guess the master password or to pose as the
/// device: neither is in what the paper opens.
#[test]
fn a_restored_vault_has_no_secret_of_the_old_device() {
    let mut pc = filled();
    let key = pc.vault.create_recovery_kit().unwrap();
    let channel_key = *pc.vault.channel_key().unwrap().secret_bytes();
    let backup = pc.vault.make_backup().unwrap();
    let opened = key
        .backup_key()
        .unwrap()
        .open(&backup.file[..9], &backup.file[9..])
        .unwrap();
    assert!(!opened.windows(32).any(|window| window == channel_key));
    // The item ciphertexts are there as they are in the vault, not in the clear.
    assert!(!opened.windows(7).any(|window| window == b"hunter2"));
    assert!(!opened.windows(4).any(|window| window == b"Bank"));
}

#[test]
fn checking_a_backup_counts_what_would_come_back() {
    let mut pc = filled();
    let key = pc.vault.create_recovery_kit().unwrap();
    let deleted = pc.vault.insert(login("Deleted")).unwrap();
    pc.vault.delete::<Password>(deleted).unwrap();
    let file = pc.vault.make_backup().unwrap().file;
    let checks = OpenBackup::open(&file, &key).unwrap().check(&key).unwrap();
    let all = |domain, items| DomainCheck {
        domain,
        items,
        left_out: LeftOut::default(),
    };
    assert_eq!(
        checks,
        [
            all(DomainId::Password, 2),
            all(DomainId::Totp, 1),
            all(DomainId::Passkey, 1)
        ]
    );
}

#[test]
fn the_state_tells_whether_a_new_backup_is_due() {
    let mut pc = filled();
    pc.vault.create_recovery_kit().unwrap();
    let state = pc.vault.make_backup().unwrap().state;
    pc.vault.lock_all();
    pc.unlock(PASSWORD);
    assert_eq!(pc.vault.backup_state().unwrap(), state);
    pc.vault.insert(login("New")).unwrap();
    let changed = pc.vault.backup_state().unwrap();
    assert_ne!(changed, state);
    pc.vault.create_recovery_kit().unwrap();
    assert_ne!(pc.vault.backup_state().unwrap(), changed);
}

#[test]
fn a_failed_restore_leaves_nothing_behind() {
    let mut pc = filled();
    let key = pc.vault.create_recovery_kit().unwrap();
    let file = pc.vault.make_backup().unwrap().file;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.zpvault");
    let attempt = |password: &str, key: &RecoveryKey| {
        OpenBackup::open(&file, &paper(key)).unwrap().restore(
            Place::File(&path),
            key,
            password,
            None,
            options("x"),
        )
    };
    assert!(matches!(
        attempt("too short", &key),
        Err(VaultError::WeakPassword)
    ));
    assert!(!path.exists());
    // An existing file is not touched.
    std::fs::write(&path, b"precious").unwrap();
    assert!(matches!(
        attempt(NEW_PASSWORD, &key),
        Err(VaultError::AlreadyExists)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"precious");
}

#[test]
fn without_a_key_store_the_other_domains_wait_in_the_kit() {
    let mut pc = filled();
    let key = pc.vault.create_recovery_kit().unwrap();
    let file = pc.vault.make_backup().unwrap().file;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.zpvault");
    let mut vault = OpenBackup::open(&file, &key)
        .unwrap()
        .restore(
            Place::File(&path),
            &key,
            NEW_PASSWORD,
            None,
            options("old PC"),
        )
        .unwrap();
    assert_eq!(vault.list::<Password>().unwrap().len(), 2);
    assert!(!vault.has_domain(DomainId::Totp).unwrap());
    // Its own keys for the domain would not open what is there.
    let hardware = InsecureSoftwareKeyStore::generate().unwrap();
    assert!(matches!(
        vault.set_up_domain::<Totp>(&hardware),
        Err(VaultError::DomainElsewhere(DomainId::Totp))
    ));
    // A kit made here would lack the keys, so none is made; the one there is
    // still has them.
    assert!(matches!(
        vault.create_recovery_kit(),
        Err(VaultError::DomainElsewhere(DomainId::Totp))
    ));
    assert!(vault.recovery_status().unwrap().not_covered.is_empty());
    let backup = vault.make_backup().unwrap();

    let mut new = restore(&backup.file, &key);
    assert_eq!(new.titles().len(), 4);
}

/// Two devices that each made the TOTP domain on their own (ADR-0011 §3): the
/// kit of one does not hold the key of the other until it has been handed over.
#[test]
fn keys_that_the_kit_lacks_are_noticed() {
    let dir = tempfile::tempdir().unwrap();
    let hardware = InsecureSoftwareKeyStore::generate().unwrap();
    let path_a = dir.path().join("a.zpvault");
    let path_b = dir.path().join("b.zpvault");
    let mut a = Vault::create(&path_a, PASSWORD, None, options("a")).unwrap();
    let identity = JoinIdentity::generate().unwrap();
    let grant = a
        .grant(
            identity.device_id(),
            identity.sign_pk(),
            *identity.channel_key().public_bytes(),
            "b",
        )
        .unwrap();
    let mut b = Vault::join(&path_b, identity, grant, PASSWORD, None, options("b")).unwrap();
    a.set_up_domain::<Totp>(&hardware).unwrap();
    b.set_up_domain::<Totp>(&hardware).unwrap();
    a.insert(totp("a's")).unwrap();
    b.insert(totp("b's")).unwrap();
    a.create_recovery_kit().unwrap();
    assert!(a.recovery_status().unwrap().not_covered.is_empty());
    sync(&path_a, &path_b);

    // b's own key is not in a's kit: seen as soon as b unlocks the domain.
    b.lock_all();
    b.unlock_password(PASSWORD).unwrap();
    b.unlock_hardware::<Totp>(&hardware).unwrap();
    assert_eq!(b.recovery_status().unwrap().not_covered, [DomainId::Totp]);

    // a takes b's key in: now a lacks it in the kit as well, and makes a new one.
    let handed = b.hand_over_keys().unwrap();
    a.take_keys(b.vault_id(), &handed, &hardware).unwrap();
    assert_eq!(a.recovery_status().unwrap().not_covered, [DomainId::Totp]);
    let key = a.create_recovery_kit().unwrap();
    assert!(a.recovery_status().unwrap().not_covered.is_empty());
    let file = a.make_backup().unwrap().file;
    let checks = OpenBackup::open(&file, &key).unwrap().check(&key).unwrap();
    assert_eq!((checks[1].items, checks[1].left_out.no_key), (2, 0));
}

#[test]
fn a_domain_made_after_the_kit_is_not_covered() {
    let dir = tempfile::tempdir().unwrap();
    let hardware = InsecureSoftwareKeyStore::generate().unwrap();
    let mut vault =
        Vault::create(&dir.path().join("v.zpvault"), PASSWORD, None, options("PC")).unwrap();
    let key = vault.create_recovery_kit().unwrap();
    vault.set_up_domain::<Totp>(&hardware).unwrap();
    vault.insert(totp("Code")).unwrap();
    assert_eq!(
        vault.recovery_status().unwrap().not_covered,
        [DomainId::Totp]
    );
    // The check of a backup says the same.
    let file = vault.make_backup().unwrap().file;
    let checks = OpenBackup::open(&file, &key).unwrap().check(&key).unwrap();
    assert_eq!(checks[1].domain, DomainId::Totp);
    assert_eq!((checks[1].items, checks[1].left_out.no_key), (0, 1));
}

#[test]
fn a_forgotten_master_password_is_reset_without_starting_anew() {
    let mut pc = filled();
    let phone = join(&mut pc, "phone");
    let key = phone_kit(&mut pc, &phone);
    let (id, path) = (pc.vault.device_id(), pc.path.clone());
    pc.vault = Vault::open(&path).unwrap();
    assert!(matches!(
        pc.vault.reset_master_password(
            &RecoveryKey::generate().unwrap(),
            NEW_PASSWORD,
            KdfChoice::Fixed(KdfParams::MINIMUM)
        ),
        Err(VaultError::WrongRecoveryKey)
    ));
    pc.vault
        .reset_master_password(
            &paper(&key),
            NEW_PASSWORD,
            KdfChoice::Fixed(KdfParams::MINIMUM),
        )
        .unwrap();
    assert!(pc.vault.is_unlocked(DomainId::Password));
    assert_eq!(pc.vault.device_id(), id);

    pc.vault = Vault::open(&path).unwrap();
    assert!(pc.vault.unlock_password(PASSWORD).is_err());
    pc.unlock(NEW_PASSWORD);
    assert_eq!(pc.titles().len(), 4);
    // Still the same member: it writes and syncs on.
    pc.vault.insert(login("After the reset")).unwrap();
    sync(&pc.path, &phone.path);
    assert_eq!(phone.vault.registry().unwrap().active().count(), 2);
    assert_eq!(phone.vault.version_vector().unwrap().get(&id), 6);
}

/// A kit that a device paired later made, handed to `pc` by sync.
fn phone_kit(pc: &mut Device, phone: &Device) -> RecoveryKey {
    let mut vault = Vault::open(&phone.path).unwrap();
    vault.unlock_password(PASSWORD).unwrap();
    vault.unlock_hardware::<Totp>(&phone.hardware).unwrap();
    vault.unlock_hardware::<Passkey>(&phone.hardware).unwrap();
    let key = vault.create_recovery_kit().unwrap();
    sync(&pc.path, &phone.path);
    key
}

/// A thief of the paper cannot turn the synced record into a backup key either
/// way round: the record alone opens nothing.
#[test]
fn a_kit_record_cannot_be_changed_on_the_way() {
    let mut pc = filled();
    let phone = join(&mut pc, "phone");
    pc.vault.create_recovery_kit().unwrap();
    let mut records = pc.vault.key_records().unwrap();
    records.kit.as_mut().unwrap().kit_pk = [9; 32];
    let mut store = Store::open(&phone.path).unwrap();
    assert!(store.merge_key_records(records).is_err());
    assert!(store.recovery_kit().unwrap().is_none());
}
