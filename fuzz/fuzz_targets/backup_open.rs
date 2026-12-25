//! Fuzzes opening a backup file.
//!
//! A backup may come from anywhere: the user picks the file. Nothing in it may
//! make the reader panic, and nothing that differs from a real backup may pass
//! for one unnoticed by the seal.
#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::fuzz_target;
use zp_crypto::{InsecureSoftwareKeyStore, KdfParams, RecoveryKey, seal_backup};
use zp_vault::backup::OpenBackup;
use zp_vault::model::{Login, TotpEntry};
use zp_vault::{CreateOptions, KdfChoice, Place, Vault};

const HEADER_LEN: usize = 9;

struct Real {
    key: RecoveryKey,
    kit_pk: [u8; 32],
    file: Vec<u8>,
    /// What is inside the seal of `file`.
    contents: Vec<u8>,
}

static REAL: LazyLock<Real> = LazyLock::new(|| {
    let hardware = InsecureSoftwareKeyStore::generate().expect("OS randomness");
    let options = CreateOptions {
        kdf: KdfChoice::Fixed(KdfParams::MINIMUM),
        clock: None,
        device_name: Some("PC".into()),
    };
    let mut vault = Vault::create_in(
        Place::Memory,
        "a master password",
        Some(&hardware),
        options,
    )
    .expect("a vault");
    vault
        .insert(Login::new("Bank", "alice", "pw"))
        .expect("a login");
    vault
        .insert(TotpEntry::new("Bank", "alice", vec![1; 20]))
        .expect("a TOTP entry");
    let key = vault.create_recovery_kit().expect("a kit");
    let file = vault.make_backup().expect("a backup").file;
    let backup_key = key.backup_key().expect("a key");
    let contents = backup_key
        .open(&file[..HEADER_LEN], &file[HEADER_LEN..])
        .expect("own backup opens")
        .to_vec();
    Real {
        kit_pk: *backup_key.public_bytes(),
        key,
        file,
        contents,
    }
});

/// Opens well-sealed but attacker-chosen contents and goes on as the app would.
fn open_contents(contents: &[u8]) {
    let header = &REAL.file[..HEADER_LEN];
    let mut file = header.to_vec();
    file.extend(seal_backup(&REAL.kit_pk, header, contents).expect("sealing cannot fail"));
    if let Ok(opened) = OpenBackup::open(&file, &REAL.key) {
        let _ = opened.info();
        let _ = opened.check(&REAL.key);
    }
}

fuzz_target!(|data: &[u8]| {
    // 1. Attacker-controlled bytes in place of a file, or behind the header.
    assert!(OpenBackup::open(data, &REAL.key).is_err());
    let mut headed = REAL.file[..HEADER_LEN].to_vec();
    headed.extend_from_slice(data);
    assert!(OpenBackup::open(&headed, &REAL.key).is_err());

    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    match mode % 3 {
        // 2. A real file with one byte changed never opens.
        0 => {
            if let Some((&flip, position)) = rest.split_first()
                && flip != 0
            {
                let mut file = REAL.file.clone();
                let index = position
                    .iter()
                    .fold(0usize, |sum, &byte| sum * 256 % file.len() + usize::from(byte))
                    % file.len();
                file[index] ^= flip;
                assert!(OpenBackup::open(&file, &REAL.key).is_err());
            }
        }
        // 3. Real contents, changed in places, under a valid seal: whoever knows
        // the public key can make that.
        1 => {
            let mut contents = REAL.contents.clone();
            for change in rest.chunks_exact(3) {
                let index = usize::from(u16::from_le_bytes([change[0], change[1]]));
                let index = index % contents.len();
                contents[index] ^= change[2];
            }
            open_contents(&contents);
        }
        // 4. Arbitrary contents under a valid seal.
        _ => open_contents(rest),
    }
});
