//! What must not cost the user anything: an operation cut off half way, a
//! wrong clock, a vault file put back from a copy or changed by someone else.

#![allow(clippy::unwrap_used, reason = "test helpers may panic")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use zp_crypto::{InsecureSoftwareKeyStore, KdfParams, Passkey, Password, Totp};
use zp_sync::{InMemoryError, SyncError, sync_in_memory};
use zp_vault::model::{Login, PasskeyCredential, SecureNote, TotpEntry};
use zp_vault::{
    Clock, CreateOptions, JoinIdentity, KdfChoice, MAX_ITEM_LEN, Store, Vault, VaultError,
};

const PASSWORD: &str = "a master password for the tests";
const PASSPHRASE: &str = "a passphrase for the export file";

fn options(name: &str) -> CreateOptions {
    CreateOptions {
        kdf: KdfChoice::Fixed(KdfParams::MINIMUM),
        clock: None,
        device_name: Some(name.to_owned()),
    }
}

fn login(title: &str) -> Login {
    Login::new(title, "alice@example.com", "pw")
}

fn totp(issuer: &str) -> TotpEntry {
    TotpEntry::new(issuer, "alice", vec![1; 20])
}

fn passkey(rp: &str) -> PasskeyCredential {
    PasskeyCredential {
        rp_id: rp.into(),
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
    _dir: tempfile::TempDir,
    path: PathBuf,
    hardware: InsecureSoftwareKeyStore,
    vault: Vault,
}

impl Device {
    /// Locks everything and unlocks it again, as after a restart.
    fn reopen(&mut self) {
        self.vault.lock_all();
        self.vault.unlock_password(PASSWORD).unwrap();
        self.vault.unlock_hardware::<Totp>(&self.hardware).unwrap();
        self.vault
            .unlock_hardware::<Passkey>(&self.hardware)
            .unwrap();
    }
}

fn found() -> Device {
    found_with(options("founder"))
}

fn found_with(options: CreateOptions) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.zpvault");
    let hardware = InsecureSoftwareKeyStore::generate().unwrap();
    let vault = Vault::create(&path, PASSWORD, Some(&hardware), options).unwrap();
    Device {
        _dir: dir,
        path,
        hardware,
        vault,
    }
}

/// Pairs a new device with `existing` and runs the first sync.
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
        _dir: dir,
        path,
        hardware,
        vault,
    }
}

/// Syncs two vault files the way the sync daemon does: without any key.
fn try_sync(a: &Path, b: &Path) -> Result<(), InMemoryError<VaultError, VaultError>> {
    let (mut store_a, mut store_b) = (Store::open(a).unwrap(), Store::open(b).unwrap());
    sync_in_memory(&mut store_a, &mut store_b).map(|_| ())
}

fn sync(a: &Path, b: &Path) {
    try_sync(a, b).unwrap();
}

fn titles(device: &mut Device) -> Vec<String> {
    device.reopen();
    let items = device.vault.list::<Password>().unwrap();
    let mut titles: Vec<_> = items
        .iter()
        .map(|(_, content)| content.title().to_owned())
        .collect();
    titles.sort();
    titles
}

/// Makes the vault file refuse a write, as a full disk would.
fn fail_on(path: &Path, table: &str, when: &str) -> impl FnOnce() + use<> {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(&format!(
        "CREATE TRIGGER fail BEFORE INSERT ON {table} WHEN {when}
         BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
    ))
    .unwrap();
    move || conn.execute_batch("DROP TRIGGER fail;").unwrap()
}

#[test]
fn a_revocation_cut_off_half_way_changes_nothing_and_can_be_repeated() {
    let mut a = found();
    let b = join(&mut a, "device B");
    let id = b.vault.device_id();

    // The keys of the last domain cannot be stored.
    let repair = fail_on(&a.path, "key_updates", "NEW.domain = 3");
    assert!(matches!(
        a.vault.revoke_device(id),
        Err(VaultError::Database(_))
    ));
    assert!(!a.vault.registry().unwrap().is_revoked(&id));
    let updates = || Store::open(&a.path).unwrap().key_updates().unwrap().len();
    assert_eq!(updates(), 0);

    repair();
    a.vault.revoke_device(id).unwrap();
    assert!(a.vault.registry().unwrap().is_revoked(&id));
    assert_eq!(updates(), 3);
    assert_eq!(a.vault.key_epoch::<Passkey>().unwrap(), 2);
}

#[test]
fn an_import_cut_off_half_way_leaves_nothing_behind() {
    let mut a = found();
    for n in 0..5 {
        a.vault.insert(login(&format!("login {n}"))).unwrap();
    }
    a.vault.insert(totp("Example")).unwrap();
    a.vault.insert(passkey("example.com")).unwrap();
    let (file, _) = a
        .vault
        .export_encrypted(PASSPHRASE, &KdfParams::MINIMUM)
        .unwrap();

    let mut b = found();
    // The passkey comes last.
    let repair = fail_on(&b.path, "items", "NEW.domain = 3");
    assert!(b.vault.import_encrypted(&file, PASSPHRASE).is_err());
    assert!(titles(&mut b).is_empty());
    assert!(b.vault.list::<Totp>().unwrap().is_empty());

    repair();
    let summary = b.vault.import_encrypted(&file, PASSPHRASE).unwrap();
    assert_eq!(summary.total(), 7);
    assert_eq!(titles(&mut b).len(), 5);
}

#[test]
fn a_device_whose_clock_was_ahead_syncs_during_and_after() {
    const YEAR_MS: u64 = 365 * 24 * 60 * 60 * 1000;
    let ahead = Arc::new(AtomicU64::new(YEAR_MS));
    let offset = Arc::clone(&ahead);
    let mut a = found_with(CreateOptions {
        clock: Some(Clock::from_fn(move || {
            Clock::system().now_ms() + offset.load(Ordering::SeqCst)
        })),
        ..options("wrong clock")
    });
    let mut b = join(&mut a, "device B");
    let id = a.vault.insert(login("while ahead")).unwrap();
    sync(&a.path, &b.path);
    assert_eq!(titles(&mut b), ["while ahead"]);

    // The user sets the clock right. Both go on writing, also on that item.
    ahead.store(0, Ordering::SeqCst);
    a.reopen();
    a.vault.insert(login("after")).unwrap();
    sync(&a.path, &b.path);
    b.reopen();
    b.vault.update(id, login("changed on B")).unwrap();
    sync(&a.path, &b.path);
    assert_eq!(titles(&mut a), ["after", "changed on B"]);
    a.vault.update(id, login("changed on A")).unwrap();
    sync(&a.path, &b.path);
    assert_eq!(titles(&mut b), ["after", "changed on A"]);

    // Neither clock has stayed in the future.
    let now_ms = Clock::system().now_ms();
    for path in [&a.path, &b.path] {
        let hlc: i64 = rusqlite::Connection::open(path)
            .unwrap()
            .query_row("SELECT hlc_max FROM sync_state", [], |row| row.get(0))
            .unwrap();
        assert!((hlc as u64) >> 16 <= now_ms);
    }
}

#[test]
fn a_vault_file_put_back_from_a_copy_is_noticed() {
    let mut a = found();
    let mut b = join(&mut a, "device B");
    a.vault.insert(login("one")).unwrap();
    sync(&a.path, &b.path);
    let copy = Store::open(&a.path).unwrap().image().unwrap();
    a.vault.insert(login("two")).unwrap();
    sync(&a.path, &b.path);

    let Device {
        _dir,
        path,
        hardware,
        vault,
    } = a;
    drop(vault);
    std::fs::write(&path, &copy).unwrap();
    let mut a = Device {
        _dir,
        vault: Vault::open(&path).unwrap(),
        path,
        hardware,
    };
    a.reopen();
    a.vault.insert(login("three")).unwrap();
    for _ in 0..2 {
        let (InMemoryError::A(error) | InMemoryError::B(error)) =
            try_sync(&a.path, &b.path).unwrap_err();
        assert!(
            matches!(
                error,
                VaultError::Sync(SyncError::ConflictingOp { device, seq: 2 })
                    if device == a.vault.device_id()
            ),
            "{error}"
        );
        a.vault.insert(login("four")).unwrap();
    }
    assert_eq!(titles(&mut b), ["one", "two"]);
}

#[test]
fn an_item_that_fits_no_sync_message_is_refused_when_it_is_saved() {
    let mut a = found();
    let mut b = join(&mut a, "device B");
    assert!(matches!(
        a.vault
            .insert(SecureNote::new("big", "x".repeat(MAX_ITEM_LEN))),
        Err(VaultError::ItemTooLarge { len }) if len > MAX_ITEM_LEN
    ));
    let small = a.vault.insert(SecureNote::new("note", "x")).unwrap();
    assert!(
        a.vault
            .update(small, SecureNote::new("note", "x".repeat(MAX_ITEM_LEN)))
            .is_err()
    );

    // The largest there are, more than fit one message or one read.
    let body = "x".repeat(MAX_ITEM_LEN - 100);
    for n in 0..12 {
        a.vault
            .insert(SecureNote::new(format!("large {n}"), body.as_str()))
            .unwrap();
    }
    sync(&a.path, &b.path);
    assert_eq!(titles(&mut b).len(), 13);
}

#[test]
fn a_deletion_someone_put_into_the_file_does_not_spread() {
    let mut a = found();
    let mut b = join(&mut a, "device B");
    a.vault.insert(login("one")).unwrap();
    sync(&a.path, &b.path);
    a.vault.lock_all();
    // Write access to the file, and no key.
    rusqlite::Connection::open(&a.path)
        .unwrap()
        .execute_batch(
            "INSERT INTO item_history SELECT
                 item_id, hlc, device_id, domain, deleted, wrapped_dek, ciphertext, seq,
                 key_epoch, signature FROM items;
             UPDATE items SET deleted = 1, wrapped_dek = NULL, ciphertext = NULL,
                 signature = NULL, hlc = hlc + 1, seq = seq + 1;
             UPDATE version_vector SET seq = seq + 1;",
        )
        .unwrap();
    a.reopen();
    sync(&a.path, &b.path);
    assert_eq!(titles(&mut b), ["one"]);
}
